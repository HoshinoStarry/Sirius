use crate::assets::remote_storage::read_unpacked_bytes;
use crate::assets::streamer::AssetStreamer;
use crate::config::AppConfig;
use crate::db::{Db, MasterdataPatchRecord};
use crate::log_bus::LogBus;
use crate::server::helpers::msgpack_wire::to_wire_model;
use crate::server::helpers::schema::Schema;
use anyhow::Result;
use chrono::{DateTime, NaiveDateTime};
use rmpv::Value as MpValue;
use serde_json::Value as JsonValue;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::sync::RwLock;

const SERVICE_END_BOUNDARIES: [i64; 2] = [1790658000, 1790690400];
const PERMANENT_END: &str = "2100-01-01T00:00:00+00:00";
const LZ4_BLOCK_EXT: i8 = 99;
const COMPRESS_MIN: usize = 64;
const MAX_CACHED_TABLES: usize = if cfg!(target_os = "ios") { 6 } else { 32 };

fn is_overlay_table(name: &str) -> bool {
    matches!(
        name,
        "MusicMaster"
            | "LiveMaster"
            | "MusicVocalVersionMaster"
            | "EventMaster"
            | "StoryEventMaster"
            | "StoryEventBonusCharacterBaseMaster"
    )
}

fn sort_rows_by_id(rows: &mut [JsonValue]) {
    if rows.len() > 1
        && rows
            .iter()
            .all(|r| r.get("id").and_then(|v| v.as_i64()).is_some())
    {
        rows.sort_by_key(|r| r.get("id").and_then(|v| v.as_i64()).unwrap_or(i64::MAX));
    }
}

pub fn normalize_live_level(difficulty: i64, level: i64) -> i64 {
    if difficulty == 5 {
        if (101..=110).contains(&level) {
            level
        } else if (1..=10).contains(&level) {
            100 + level
        } else if level >= 25 {
            (101 + (level - 25)).clamp(101, 110)
        } else {
            101
        }
    } else {
        level.max(1)
    }
}

fn custom_chart_released_at(created_at: i64) -> String {
    let raw_secs = if created_at > 10_000_000_000_000 {
        created_at / 1_000_000
    } else if created_at > 10_000_000_000 {
        created_at / 1_000
    } else {
        created_at
    };
    let max_secs = chrono::Utc::now().timestamp() - 60;
    let secs = raw_secs.min(max_secs);
    if secs >= 1_700_000_000 {
        if let Some(dt) = DateTime::from_timestamp(secs, 0) {
            return dt.to_rfc3339();
        }
    }
    "2026-10-01T00:00:00+00:00".to_string()
}

#[derive(Clone)]
pub struct MasterDataStore {
    masterdata_dir: PathBuf,
    blob_path: PathBuf,
    tables: Arc<RwLock<BTreeMap<String, Vec<JsonValue>>>>,
    db: Arc<RwLock<Option<Db>>>,
    logs: LogBus,
}

impl MasterDataStore {
    pub fn new(data_dir: &Path, logs: LogBus) -> Self {
        let masterdata_dir = data_dir.join("masterdata");
        let _ = std::fs::create_dir_all(&masterdata_dir);
        let blob_path = data_dir.join("mastermemory.db");
        Self {
            masterdata_dir,
            blob_path,
            tables: Arc::new(RwLock::new(BTreeMap::new())),
            db: Arc::new(RwLock::new(None)),
            logs,
        }
    }

    pub async fn attach_db(&self, db: Db) {
        *self.db.write().await = Some(db);
    }

    pub fn blob_path(&self) -> &Path {
        &self.blob_path
    }

    fn read_disk_table(masterdata_dir: &Path, table_name: &str) -> Option<Vec<JsonValue>> {
        let p = masterdata_dir.join(format!("{table_name}.json"));
        if !p.is_file() {
            return None;
        }
        let txt = std::fs::read_to_string(&p).ok()?;
        let mut rows: Vec<JsonValue> = serde_json::from_str(&txt).ok()?;
        extend_service_end_dates(&mut rows);
        Some(rows)
    }

    fn count_disk_tables(&self) -> usize {
        let schema = Schema::get();
        schema
            .master_tables
            .keys()
            .filter(|t| self.masterdata_dir.join(format!("{t}.json")).is_file())
            .count()
    }

    pub async fn load_from_disk(&self) -> Result<usize> {
        let count = self.count_disk_tables();
        if count > 0 {
            self.logs
                .info("assets", format!("已就绪 {count} 张 MasterData 表 (按需加载)"));
        }
        Ok(count)
    }

    pub async fn ensure_blob_file(&self, db: &Db, streamer: &AssetStreamer) -> Result<Option<PathBuf>> {
        if self.blob_path.is_file() && std::fs::metadata(&self.blob_path)?.len() > 0 {
            return Ok(Some(self.blob_path.clone()));
        }

        // Check if JSON tables already exist on disk; if not, fetch from indexed mastermemory zip
        let has_json = std::fs::read_dir(&self.masterdata_dir)?
            .filter_map(Result::ok)
            .any(|e| e.path().extension().and_then(|s| s.to_str()) == Some("json"));

        if !has_json {
            let Some(sample) = db.find_first_by_category("masterdata", "shared")? else {
                return Ok(None);
            };
            self.logs.info(
                "assets",
                format!("正在流式下载并解压 MasterData 包 {}...", sample.zip_name),
            );
            // Download the mastermemory zip once into memory (only ~2.7 MB) or stream per-entry
            if sample.source_kind == "local" {
                let data = std::fs::read(&sample.zip_location)?;
                unpack_master_zip_bytes(&data, &self.masterdata_dir)?;
            } else {
                let mirror = streamer.current_github_mirror().await;
                let primary = crate::assets::indexer::apply_mirror(&sample.zip_location, &mirror);
                let client = reqwest::Client::builder()
                    .connect_timeout(std::time::Duration::from_secs(15))
                    .timeout(std::time::Duration::from_secs(120))
                    .build()?;
                let resp = match client
                    .get(&primary)
                    .header("User-Agent", "Sirius")
                    .send()
                    .await
                    .and_then(|r| r.error_for_status())
                {
                    Ok(r) => r,
                    Err(e) if primary != sample.zip_location => {
                        self.logs.warn(
                            "assets",
                            format!("镜像拉取 MasterData 失败({e})，自动回退直连 GitHub"),
                        );
                        client
                            .get(&sample.zip_location)
                            .header("User-Agent", "Sirius")
                            .send()
                            .await?
                            .error_for_status()?
                    }
                    Err(e) => return Err(e.into()),
                };
                let data = resp.bytes().await?;
                unpack_master_zip_bytes(&data, &self.masterdata_dir)?;
            }
        }

        let _ = self.apply_custom_overlays(db).await;
        if self.table_count().await == 0 {
            return Ok(None);
        }

        let schema = Schema::get();
        let masterdata_dir = self.masterdata_dir.clone();
        let overlays: BTreeMap<String, Vec<JsonValue>> = {
            let guard = self.tables.read().await;
            guard
                .iter()
                .filter(|(k, _)| is_overlay_table(k))
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect()
        };
        let patches_by_table = group_patches_by_table(db);

        let blob_path = self.blob_path.clone();
        tokio::task::spawn_blocking(move || -> Result<()> {
            let blob = pack_mastermemory_from_disk_with_patches(
                &masterdata_dir,
                &overlays,
                &patches_by_table,
                schema,
            )?;
            let tmp = blob_path.with_extension("db.part");
            std::fs::write(&tmp, &blob)?;
            std::fs::rename(&tmp, &blob_path)?;
            Ok(())
        })
        .await??;

        self.logs.info(
            "assets",
            format!("已构建 MasterMemory 数据包 ({})", self.blob_path.display()),
        );
        Ok(Some(self.blob_path.clone()))
    }

    pub async fn ensure_blob_from_unpacked(&self, cfg: &AppConfig) -> Result<Option<PathBuf>> {
        if self.blob_path.is_file() && std::fs::metadata(&self.blob_path)?.len() > 0 {
            return Ok(Some(self.blob_path.clone()));
        }
        let candidates: [&[&str]; 3] = [
            &["master-data", "production", "mastermemory.db"],
            &["mastermemory.db"],
            &["masterdata", "mastermemory.db"],
        ];
        for parts in candidates {
            if let Some(bytes) = read_unpacked_bytes(cfg, parts).await {
                if !bytes.is_empty() {
                    if let Some(parent) = self.blob_path.parent() {
                        let _ = std::fs::create_dir_all(parent);
                    }
                    let tmp = self.blob_path.with_extension("db.part");
                    std::fs::write(&tmp, &bytes)?;
                    std::fs::rename(&tmp, &self.blob_path)?;
                    self.logs.info(
                        "assets",
                        format!(
                            "已从 unpacked 存储加载 MasterMemory 数据包 ({})",
                            parts.join("/")
                        ),
                    );
                    return Ok(Some(self.blob_path.clone()));
                }
            }
        }
        Ok(None)
    }

    pub async fn get_table(&self, name: &str) -> Vec<JsonValue> {
        if let Some(rows) = self.tables.read().await.get(name) {
            return rows.clone();
        }
        let dir = self.masterdata_dir.clone();
        let tname = name.to_string();
        let db_opt = self.db.read().await.clone();
        let loaded = tokio::task::spawn_blocking(move || {
            let mut rows = Self::read_disk_table(&dir, &tname);
            if let Some(ref db) = db_opt {
                if let Ok(patches) = db.list_masterdata_patches(Some(&tname)) {
                    if !patches.is_empty() {
                        let vec_rows = rows.get_or_insert_with(Vec::new);
                        apply_patches_to_rows(vec_rows, &patches);
                    }
                }
            }
            rows
        })
        .await
        .ok()
        .flatten();
        let Some(rows) = loaded else {
            return Vec::new();
        };
        let mut cache = self.tables.write().await;
        if cache.len() >= MAX_CACHED_TABLES && !cache.contains_key(name) {
            if let Some(evict_key) = cache.keys().find(|k| !is_overlay_table(k)).cloned() {
                cache.remove(&evict_key);
            }
        }
        cache.insert(name.to_string(), rows.clone());
        rows
    }

    pub async fn list_table_names(&self) -> Vec<String> {
        let mut names = std::collections::BTreeSet::new();
        let schema = Schema::get();
        for k in schema.master_tables.keys() {
            if self.masterdata_dir.join(format!("{k}.json")).is_file() {
                names.insert(k.clone());
            }
        }
        if let Ok(entries) = std::fs::read_dir(&self.masterdata_dir) {
            for e in entries.flatten() {
                let p = e.path();
                if p.extension().and_then(|s| s.to_str()) == Some("json") {
                    if let Some(stem) = p.file_stem().and_then(|s| s.to_str()) {
                        names.insert(stem.to_string());
                    }
                }
            }
        }
        for k in self.tables.read().await.keys() {
            names.insert(k.clone());
        }
        names.into_iter().collect()
    }

    pub async fn search_table(&self, table: &str, query: &str, limit: usize) -> Vec<JsonValue> {
        let rows = self.get_table(table).await;
        let max_items = if limit == 0 { 50 } else { limit };
        let q = query.trim().to_lowercase();
        if q.is_empty() {
            return rows.into_iter().take(max_items).collect();
        }
        rows.into_iter()
            .filter(|row| row.to_string().to_lowercase().contains(&q))
            .take(max_items)
            .collect()
    }

    pub async fn table_count(&self) -> usize {
        self.tables.read().await.len().max(self.count_disk_tables())
    }

    pub fn has_disk_tables(&self) -> bool {
        self.count_disk_tables() > 0
    }

    pub async fn clear_cache(&self) {
        self.tables.write().await.clear();
        let _ = std::fs::remove_file(&self.blob_path);
        if self.masterdata_dir.exists() {
            let _ = std::fs::remove_dir_all(&self.masterdata_dir);
            let _ = std::fs::create_dir_all(&self.masterdata_dir);
        }
    }

    /// Merge enabled custom charts, custom events, and masterdata patches into MasterData tables.
    pub async fn apply_custom_overlays(&self, db: &Db) -> Result<usize> {
        *self.db.write().await = Some(db.clone());
        let enabled_charts = db.list_approved_enabled_custom_charts().unwrap_or_default();
        let events = db.list_custom_events().unwrap_or_default();
        let enabled_events: Vec<_> = events.into_iter().filter(|e| e.enabled).collect();
        let all_patches = db.list_masterdata_patches(None).unwrap_or_default();
        if enabled_charts.is_empty() && enabled_events.is_empty() && all_patches.is_empty() {
            return Ok(0);
        }

        let mut tables = self.tables.write().await;
        // Drop non-overlay cached tables so subsequent get_table reads pick up fresh patches from disk + DB.
        let drop_keys: Vec<String> = tables
            .keys()
            .filter(|k| !is_overlay_table(k))
            .cloned()
            .collect();
        for k in drop_keys {
            tables.remove(&k);
        }
        let mut applied = 0usize;

        if !enabled_charts.is_empty() {
            if !tables.contains_key("MusicMaster") {
                let rows = Self::read_disk_table(&self.masterdata_dir, "MusicMaster")
                    .unwrap_or_default();
                tables.insert("MusicMaster".to_string(), rows);
            }
            let music_rows = tables.entry("MusicMaster".to_string()).or_default();
            let mut chart_first_vocals: Vec<(i64, JsonValue)> = Vec::new();
            for ch in &enabled_charts {
                let default_singer = if !ch.composer.is_empty() {
                    ch.composer.clone()
                } else {
                    "Custom".to_string()
                };
                let default_name = if ch.title.is_empty() {
                    format!("Music {}", ch.music_id)
                } else {
                    ch.title.clone()
                };
                let default_vocal = serde_json::json!({
                    "id": ch.music_id * 100 + 1,
                    "music_master_id": ch.music_id,
                    "vocal_version": 1,
                    "singer": default_singer,
                    "name": default_name,
                    "music_time_second": 120,
                    "sample_start_seconds": 0.0,
                    "sample_end_seconds": 30.0,
                    "music_video_type": 0,
                    "characters": []
                });
                let mut row = if let Some(existing) = music_rows
                    .iter()
                    .find(|r| r.get("id").and_then(|v| v.as_i64()) == Some(ch.music_id))
                    .cloned()
                {
                    existing
                } else {
                    serde_json::json!({
                        "id": ch.music_id,
                        "name": ch.title,
                        "description": "Custom Chart",
                        "reward_rule_master_id": 1,
                        "pronounce_name": ch.title,
                        "lyric_writer": ch.lyric_writer,
                        "composer": ch.composer,
                        "arranger": ch.arranger,
                        "unlock_text": serde_json::Value::Null,
                        "is_long_version": false,
                        "released_at": custom_chart_released_at(ch.created_at),
                        "stamina_consumption": 0,
                        "music_time_second": 120,
                        "invisible": false,
                        "sample_start_seconds": 0.0,
                        "sample_end_seconds": 30.0,
                        "delay_seconds": 0.0,
                        "vocal_versions": [default_vocal.clone()],
                        "unlock_condition_type": 1,
                        "unlock_condition_value": serde_json::Value::Null,
                        "music_video_type": 0,
                        "music_cover_type": 1,
                        "story_event_master_id": serde_json::Value::Null,
                        "story_master_id": serde_json::Value::Null,
                        "event_master_id": serde_json::Value::Null
                    })
                };
                if let Some(m) = row.as_object_mut() {
                    m.insert("id".to_string(), serde_json::json!(ch.music_id));
                    if !ch.title.is_empty() {
                        m.insert("name".to_string(), serde_json::json!(ch.title));
                    }
                    if !ch.composer.is_empty() {
                        m.insert("composer".to_string(), serde_json::json!(ch.composer));
                    }
                    if !ch.lyric_writer.is_empty() {
                        m.insert("lyric_writer".to_string(), serde_json::json!(ch.lyric_writer));
                    }
                    if !ch.arranger.is_empty() {
                        m.insert("arranger".to_string(), serde_json::json!(ch.arranger));
                    }
                    m.insert("invisible".to_string(), serde_json::json!(false));
                    m.insert("unlock_condition_type".to_string(), serde_json::json!(1));
                    if let Ok(JsonValue::Object(ov)) =
                        serde_json::from_str::<JsonValue>(&ch.music_override_json)
                    {
                        for (k, v) in ov {
                            m.insert(k, v);
                        }
                    }
                    let needs_vocal = m
                        .get("vocal_versions")
                        .and_then(|v| v.as_array())
                        .map(|a| a.is_empty())
                        .unwrap_or(true);
                    if needs_vocal {
                        m.insert(
                            "vocal_versions".to_string(),
                            serde_json::json!([default_vocal.clone()]),
                        );
                    }
                }
                let first_vocal = row
                    .get("vocal_versions")
                    .and_then(|v| v.as_array())
                    .and_then(|a| a.first())
                    .cloned()
                    .unwrap_or(default_vocal);
                chart_first_vocals.push((ch.music_id, first_vocal));
                if let Some(pos) = music_rows
                    .iter()
                    .position(|r| r.get("id").and_then(|v| v.as_i64()) == Some(ch.music_id))
                {
                    music_rows[pos] = row;
                } else {
                    music_rows.push(row);
                }
                applied += 1;
            }
            sort_rows_by_id(music_rows);

            if !tables.contains_key("MusicVocalVersionMaster") {
                let rows = Self::read_disk_table(&self.masterdata_dir, "MusicVocalVersionMaster")
                    .unwrap_or_default();
                tables.insert("MusicVocalVersionMaster".to_string(), rows);
            }
            let vocal_rows = tables
                .entry("MusicVocalVersionMaster".to_string())
                .or_default();
            for (music_id, first_vocal) in chart_first_vocals {
                let has_entry = vocal_rows.iter().any(|r| {
                    r.get("music_master_id").and_then(|v| v.as_i64()) == Some(music_id)
                });
                if !has_entry {
                    vocal_rows.push(first_vocal);
                }
            }
            sort_rows_by_id(vocal_rows);

            if !tables.contains_key("LiveMaster") {
                let rows = Self::read_disk_table(&self.masterdata_dir, "LiveMaster")
                    .unwrap_or_default();
                tables.insert("LiveMaster".to_string(), rows);
            }
            let live_rows = tables.entry("LiveMaster".to_string()).or_default();
            for ch in &enabled_charts {
                let synthetic_live_id = ch.music_id * 100 + ch.difficulty;
                let norm_level = normalize_live_level(ch.difficulty, ch.level);
                let pos_opt = live_rows.iter().position(|r| {
                    r.get("music_master_id").and_then(|v| v.as_i64()) == Some(ch.music_id)
                        && r.get("difficulty").and_then(|v| v.as_i64()) == Some(ch.difficulty)
                });
                let mut row = pos_opt
                    .map(|p| live_rows[p].clone())
                    .unwrap_or_else(|| {
                        serde_json::json!({
                            "id": synthetic_live_id,
                            "difficulty": ch.difficulty,
                            "music_master_id": ch.music_id,
                            "level": norm_level,
                            "note_count": ch.note_count,
                            "unlock_condition": 0,
                            "unlock_value": serde_json::Value::Null,
                            "start_date": "2024-01-01T00:00:00+00:00",
                            "end_date": "2100-01-01T00:00:00+00:00"
                        })
                    });
                if let Some(m) = row.as_object_mut() {
                    m.insert("music_master_id".to_string(), serde_json::json!(ch.music_id));
                    m.insert("difficulty".to_string(), serde_json::json!(ch.difficulty));
                    m.insert("level".to_string(), serde_json::json!(norm_level));
                    if ch.note_count > 0 {
                        m.insert("note_count".to_string(), serde_json::json!(ch.note_count));
                    }
                    m.insert("unlock_condition".to_string(), serde_json::json!(0));
                    if let Ok(JsonValue::Object(ov)) =
                        serde_json::from_str::<JsonValue>(&ch.live_override_json)
                    {
                        for (k, v) in ov {
                            m.insert(k, v);
                        }
                    }
                    let final_diff = m
                        .get("difficulty")
                        .and_then(|v| v.as_i64())
                        .unwrap_or(ch.difficulty);
                    let final_level = m
                        .get("level")
                        .and_then(|v| v.as_i64())
                        .unwrap_or(norm_level);
                    m.insert(
                        "level".to_string(),
                        serde_json::json!(normalize_live_level(final_diff, final_level)),
                    );
                }
                if let Some(pos) = pos_opt {
                    live_rows[pos] = row;
                } else {
                    live_rows.push(row);
                }
            }
            sort_rows_by_id(live_rows);
        }

        if !enabled_events.is_empty() {
            let mut story_entries: Vec<JsonValue> = Vec::new();
            if !tables.contains_key("EventMaster") {
                let rows = Self::read_disk_table(&self.masterdata_dir, "EventMaster")
                    .unwrap_or_default();
                tables.insert("EventMaster".to_string(), rows);
            }
            let event_rows = tables.entry("EventMaster".to_string()).or_default();
            for ev in &enabled_events {
                let point_rewards: JsonValue =
                    serde_json::from_str(&ev.point_rewards_json).unwrap_or_else(|_| serde_json::json!([]));
                let ranking_rewards: JsonValue =
                    serde_json::from_str(&ev.ranking_rewards_json).unwrap_or_else(|_| serde_json::json!([]));
                let bonus_attr = if ev.bonus_attribute > 0 {
                    serde_json::json!(ev.bonus_attribute)
                } else {
                    serde_json::Value::Null
                };
                let mut row = serde_json::json!({
                    "id": ev.event_id,
                    "event_type": ev.event_type,
                    "start_date": ev.start_date,
                    "end_date": ev.end_date,
                    "force_end_date": ev.end_date,
                    "name": ev.name,
                    "is_aside_live_button": false,
                    "event_point_item_master_id": serde_json::Value::Null,
                    "bonus_attribute": bonus_attr.clone(),
                    "bonus_category_master_id10": serde_json::Value::Null,
                    "bonus_category_master_id20": serde_json::Value::Null,
                    "bonuses": [],
                    "point_rewards": point_rewards,
                    "ranking_rewards": ranking_rewards,
                    "exchange_shop_master_id": serde_json::Value::Null,
                    "aside_live_button_type": 0,
                    "secondary_bonus_attribute": serde_json::Value::Null
                });
                if let Some(m) = row.as_object_mut() {
                    if let Ok(JsonValue::Object(ov)) =
                        serde_json::from_str::<JsonValue>(&ev.master_override_json)
                    {
                        for (k, v) in ov {
                            m.insert(k, v);
                        }
                    }
                }
                if let Some(pos) = event_rows
                    .iter()
                    .position(|r| r.get("id").and_then(|v| v.as_i64()) == Some(ev.event_id))
                {
                    event_rows[pos] = row;
                } else {
                    event_rows.push(row);
                }

                if ev.event_type == 20 {
                    story_entries.push(serde_json::json!({
                        "id": ev.event_id,
                        "category": 1,
                        "bonus_attribute": bonus_attr,
                        "title": ev.name,
                        "exchange_shop_master_id": 0,
                        "event_point_item_master_id": 0,
                        "start_date": ev.start_date,
                        "end_date": ev.end_date,
                        "force_end_date": ev.end_date,
                        "bonus_category_master_id10": serde_json::Value::Null,
                        "bonus_category_master_id20": serde_json::Value::Null,
                        "secondary_bonus_attribute": serde_json::Value::Null
                    }));
                }
                applied += 1;
            }
            sort_rows_by_id(event_rows);
            if !story_entries.is_empty() {
                if !tables.contains_key("StoryEventMaster") {
                    let rows = Self::read_disk_table(&self.masterdata_dir, "StoryEventMaster")
                        .unwrap_or_default();
                    tables.insert("StoryEventMaster".to_string(), rows);
                }
                let mut story_sids = Vec::with_capacity(story_entries.len());
                let story_rows = tables.entry("StoryEventMaster".to_string()).or_default();
                for sr in story_entries {
                    let sid = sr.get("id").and_then(|v| v.as_i64()).unwrap_or(0);
                    if sid > 0 {
                        story_sids.push(sid);
                    }
                    if let Some(pos) = story_rows
                        .iter()
                        .position(|r| r.get("id").and_then(|v| v.as_i64()) == Some(sid))
                    {
                        story_rows[pos] = sr;
                    } else {
                        story_rows.push(sr);
                    }
                }
                sort_rows_by_id(story_rows);

                if !tables.contains_key("StoryEventBonusCharacterBaseMaster") {
                    let rows = Self::read_disk_table(
                        &self.masterdata_dir,
                        "StoryEventBonusCharacterBaseMaster",
                    )
                    .unwrap_or_default();
                    tables.insert("StoryEventBonusCharacterBaseMaster".to_string(), rows);
                }
                let bonus_rows = tables
                    .entry("StoryEventBonusCharacterBaseMaster".to_string())
                    .or_default();
                for sid in story_sids {
                    let has_bonus = bonus_rows.iter().any(|r| {
                        r.get("story_event_master_id").and_then(|v| v.as_i64()) == Some(sid)
                    });
                    if !has_bonus {
                        bonus_rows.push(serde_json::json!({
                            "id": sid * 100 + 1,
                            "story_event_master_id": sid,
                            "bonus_target_type": 2,
                            "bonus_target_id": 101
                        }));
                    }
                }
                sort_rows_by_id(bonus_rows);
            }
        }

        let patches_by_table = group_patches_by_table(db);
        for (tbl_name, patches) in &patches_by_table {
            if is_overlay_table(tbl_name) {
                if !tables.contains_key(tbl_name) {
                    let rows = Self::read_disk_table(&self.masterdata_dir, tbl_name)
                        .unwrap_or_default();
                    tables.insert(tbl_name.clone(), rows);
                }
                if let Some(rows) = tables.get_mut(tbl_name) {
                    apply_patches_to_rows(rows, patches);
                    applied += patches.len();
                }
            } else {
                applied += patches.len();
            }
        }

        Ok(applied)
    }

    pub async fn rebuild_with_overlays(&self, db: &Db) -> Result<bool> {
        *self.db.write().await = Some(db.clone());
        self.tables.write().await.clear();
        let _ = self.apply_custom_overlays(db).await?;
        if self.table_count().await == 0 {
            return Ok(false);
        }
        let schema = Schema::get();
        let masterdata_dir = self.masterdata_dir.clone();
        let overlays: BTreeMap<String, Vec<JsonValue>> = {
            let guard = self.tables.read().await;
            guard
                .iter()
                .filter(|(k, _)| is_overlay_table(k))
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect()
        };
        let patches_by_table = group_patches_by_table(db);
        let blob_path = self.blob_path.clone();
        tokio::task::spawn_blocking(move || -> Result<()> {
            let blob = pack_mastermemory_from_disk_with_patches(
                &masterdata_dir,
                &overlays,
                &patches_by_table,
                schema,
            )?;
            let tmp = blob_path.with_extension("db.part");
            std::fs::write(&tmp, &blob)?;
            std::fs::rename(&tmp, &blob_path)?;
            Ok(())
        })
        .await??;
        Ok(true)
    }
}

fn merge_json_patch(target: &mut JsonValue, patch: &JsonValue) {
    match (target, patch) {
        (JsonValue::Object(t_map), JsonValue::Object(p_map)) => {
            for (k, v) in p_map {
                if let Some(existing) = t_map.get_mut(k) {
                    if existing.is_object() && v.is_object() {
                        merge_json_patch(existing, v);
                    } else {
                        *existing = v.clone();
                    }
                } else {
                    t_map.insert(k.clone(), v.clone());
                }
            }
        }
        (t, p) => *t = p.clone(),
    }
}

fn apply_patches_to_rows(rows: &mut Vec<JsonValue>, patches: &[MasterdataPatchRecord]) {
    for p in patches {
        let Ok(patch_val) = serde_json::from_str::<JsonValue>(&p.patch_json) else {
            continue;
        };
        if !patch_val.is_object() {
            continue;
        }
        if let Some(existing) = rows
            .iter_mut()
            .find(|r| r.get("id").and_then(|v| v.as_i64()) == Some(p.row_id))
        {
            merge_json_patch(existing, &patch_val);
        } else {
            let mut new_row = serde_json::json!({ "id": p.row_id });
            merge_json_patch(&mut new_row, &patch_val);
            rows.push(new_row);
        }
    }
    sort_rows_by_id(rows);
}

fn group_patches_by_table(db: &Db) -> BTreeMap<String, Vec<MasterdataPatchRecord>> {
    let mut map: BTreeMap<String, Vec<MasterdataPatchRecord>> = BTreeMap::new();
    for p in db.list_masterdata_patches(None).unwrap_or_default() {
        map.entry(p.table_name.clone()).or_default().push(p);
    }
    map
}

pub fn unpack_master_zip_bytes(zip_bytes: &[u8], out_dir: &Path) -> Result<usize> {
    std::fs::create_dir_all(out_dir)?;
    let cursor = std::io::Cursor::new(zip_bytes);
    let file_len = zip_bytes.len() as u64;
    let tail_start = file_len.saturating_sub(65557);
    let eocd = crate::assets::zip_parser::parse_eocd(&zip_bytes[tail_start as usize..], tail_start)?;
    let cd = &zip_bytes[eocd.cd_offset as usize..(eocd.cd_offset + eocd.cd_size) as usize];
    let entries = crate::assets::zip_parser::parse_central_directory(cd)?;
    let mut count = 0usize;
    let _ = cursor;

    for e in entries {
        if !e.filename.to_ascii_lowercase().ends_with(".json") {
            continue;
        }
        let base_name = Path::new(&e.filename)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(&e.filename);
        let lh = crate::assets::zip_parser::parse_local_header(&zip_bytes[e.lh_offset as usize..])?;
        let start = e.lh_offset as usize + lh.data_offset_in_slice;
        let comp_slice = &zip_bytes[start..start + e.comp_size as usize];
        let raw = match e.method {
            0 => comp_slice.to_vec(),
            8 => {
                use std::io::Read;
                let mut dec = flate2::read::DeflateDecoder::new(comp_slice);
                let mut buf = Vec::with_capacity(e.uncomp_size as usize);
                dec.read_to_end(&mut buf)?;
                buf
            }
            _ => continue,
        };
        std::fs::write(out_dir.join(base_name), raw)?;
        count += 1;
    }

    fix_character_stats(out_dir)?;
    Ok(count)
}

/// Exact port of scripts/download_masterdata.py `_fix_character_stats`.
pub fn fix_character_stats(out_dir: &Path) -> Result<usize> {
    let path = out_dir.join("CharacterMaster.json");
    if !path.is_file() {
        return Ok(0);
    }
    let txt = std::fs::read_to_string(&path)?;
    let mut rows: Vec<JsonValue> = serde_json::from_str(&txt)?;
    let mut fixed = 0usize;
    for row in &mut rows {
        if let Some(status) = row.get_mut("min_level_status").and_then(|v| v.as_object_mut()) {
            if let (Some(vocal), Some(conc)) = (status.get("vocal").cloned(), status.get("concentration").cloned()) {
                status.insert("vocal".to_string(), conc);
                status.insert("concentration".to_string(), vocal);
                fixed += 1;
            }
        }
    }
    std::fs::write(&path, serde_json::to_string_pretty(&rows)?)?;
    Ok(fixed)
}

fn is_service_end_boundary(s: &str) -> bool {
    let normalized = if s.ends_with('Z') {
        s.replacen('Z', "+00:00", 1)
    } else {
        s.to_string()
    };
    if let Ok(dt) = DateTime::parse_from_rfc3339(&normalized) {
        return SERVICE_END_BOUNDARIES.contains(&dt.timestamp());
    }
    if let Ok(ndt) = NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S") {
        let ts = ndt.and_utc().timestamp();
        return SERVICE_END_BOUNDARIES.contains(&ts);
    }
    false
}

fn walk_extend_dates(val: &mut JsonValue) {
    match val {
        JsonValue::Array(arr) => {
            for item in arr {
                walk_extend_dates(item);
            }
        }
        JsonValue::Object(map) => {
            for (k, v) in map.iter_mut() {
                if let Some(s) = v.as_str() {
                    if k.contains("end") && is_service_end_boundary(s) {
                        *v = JsonValue::String(PERMANENT_END.to_string());
                    }
                } else if v.is_array() || v.is_object() {
                    walk_extend_dates(v);
                }
            }
        }
        _ => {}
    }
}

pub fn extend_service_end_dates(rows: &mut [JsonValue]) {
    for row in rows {
        walk_extend_dates(row);
    }
}

fn encode_table_blob(
    table_alias: &str,
    rows: &[JsonValue],
    schema: &Schema,
) -> Result<Vec<u8>> {
    let model_name = schema
        .master_tables
        .get(table_alias)
        .map(String::as_str)
        .unwrap_or(table_alias);
    let mut row_refs: Vec<&JsonValue> = rows.iter().collect();
    if row_refs.len() > 1
        && row_refs
            .iter()
            .all(|r| r.get("id").and_then(|v| v.as_i64()).is_some())
    {
        row_refs.sort_by_key(|r| r.get("id").and_then(|v| v.as_i64()).unwrap_or(i64::MAX));
    }
    let wire_rows: Vec<MpValue> = row_refs
        .iter()
        .map(|r| to_wire_model(model_name, r, schema))
        .collect();
    let mut raw = Vec::new();
    rmpv::encode::write_value(&mut raw, &MpValue::Array(wire_rows))?;

    if raw.len() >= COMPRESS_MIN {
        let mut len_buf = Vec::new();
        rmpv::encode::write_value(&mut len_buf, &MpValue::from(raw.len() as u64))?;
        let compressed = lz4_flex::block::compress(&raw);
        let mut payload = len_buf;
        payload.extend_from_slice(&compressed);
        let mut ext_buf = Vec::new();
        rmpv::encode::write_value(&mut ext_buf, &MpValue::Ext(LZ4_BLOCK_EXT, payload))?;
        Ok(ext_buf)
    } else {
        Ok(raw)
    }
}

pub fn pack_mastermemory_from_disk(
    masterdata_dir: &Path,
    overlay_tables: &BTreeMap<String, Vec<JsonValue>>,
    schema: &Schema,
) -> Result<Vec<u8>> {
    pack_mastermemory_from_disk_with_patches(masterdata_dir, overlay_tables, &BTreeMap::new(), schema)
}

pub fn pack_mastermemory_from_disk_with_patches(
    masterdata_dir: &Path,
    overlay_tables: &BTreeMap<String, Vec<JsonValue>>,
    patches_by_table: &BTreeMap<String, Vec<MasterdataPatchRecord>>,
    schema: &Schema,
) -> Result<Vec<u8>> {
    let mut header_entries: Vec<(MpValue, MpValue)> = Vec::new();
    let mut parts: Vec<u8> = Vec::new();
    let mut offset: usize = 0;

    for table_alias in schema.master_tables.keys() {
        let blob = if let Some(rows) = overlay_tables.get(table_alias) {
            encode_table_blob(table_alias, rows, schema)?
        } else if let Some(mut rows) = MasterDataStore::read_disk_table(masterdata_dir, table_alias) {
            if let Some(patches) = patches_by_table.get(table_alias) {
                apply_patches_to_rows(&mut rows, patches);
            }
            encode_table_blob(table_alias, &rows, schema)?
        } else if let Some(patches) = patches_by_table.get(table_alias) {
            let mut rows = Vec::new();
            apply_patches_to_rows(&mut rows, patches);
            encode_table_blob(table_alias, &rows, schema)?
        } else {
            continue;
        };

        header_entries.push((
            MpValue::String(table_alias.clone().into()),
            MpValue::Array(vec![
                MpValue::from(offset as u64),
                MpValue::from(blob.len() as u64),
            ]),
        ));
        offset += blob.len();
        parts.extend_from_slice(&blob);
    }

    let mut out = Vec::with_capacity(1024 + parts.len());
    rmpv::encode::write_value(&mut out, &MpValue::Map(header_entries))?;
    out.extend_from_slice(&parts);
    Ok(out)
}

pub fn pack_mastermemory(
    tables: &BTreeMap<String, Vec<JsonValue>>,
    schema: &Schema,
) -> Result<Vec<u8>> {
    let mut header_entries: Vec<(MpValue, MpValue)> = Vec::new();
    let mut parts: Vec<u8> = Vec::new();
    let mut offset: usize = 0;

    for (table_alias, rows) in tables {
        let blob = encode_table_blob(table_alias, rows, schema)?;
        header_entries.push((
            MpValue::String(table_alias.clone().into()),
            MpValue::Array(vec![
                MpValue::from(offset as u64),
                MpValue::from(blob.len() as u64),
            ]),
        ));
        offset += blob.len();
        parts.extend_from_slice(&blob);
    }

    let mut out = Vec::with_capacity(1024 + parts.len());
    rmpv::encode::write_value(&mut out, &MpValue::Map(header_entries))?;
    out.extend_from_slice(&parts);
    Ok(out)
}
