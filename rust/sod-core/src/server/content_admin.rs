use crate::db::{CustomChartDetailRecord, CustomChartRecord, CustomEventRecord};
use crate::server::helpers::crypto::{decrypt_notation, encrypt_notation};
use crate::server::helpers::game_ops::{
    award_custom_event_points, ensure_music_bookmarked, is_event_active, now_micros,
    send_inbox_mail, unlock_all_music_for_user,
};
use crate::server::routes::core_routes::AppState;
use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, patch, post};
use axum::{Json, Router};
use base64::{engine::general_purpose::STANDARD as B64_STD, Engine as _};
use chrono::{Duration, Utc};
use serde::Deserialize;
use serde_json::{json, Value as JsonValue};
use std::collections::HashSet;

pub fn router(state: AppState) -> Router {
    Router::new()
        .route(
            "/_sod/custom-charts",
            get(list_custom_charts)
                .post(upsert_custom_chart)
                .layer(DefaultBodyLimit::max(40 * 1024 * 1024)),
        )
        .route("/_sod/custom-charts/:id/preview", get(preview_custom_chart))
        .route("/_sod/custom-charts/:id/raw", get(raw_custom_chart))
        .route("/_sod/custom-charts/:id/audio", get(audio_custom_chart))
        .route(
            "/_sod/custom-charts/:id/convert-audio",
            post(reconvert_custom_chart_audio),
        )
        .route("/_sod/custom-charts/:id/download", get(download_custom_chart))
        .route("/_sod/custom-charts/:id/approve", post(approve_custom_chart))
        .route("/_sod/custom-charts/:id/reject", post(reject_custom_chart))
        .route("/_sod/custom-charts/:id/toggle", patch(toggle_custom_chart))
        .route("/_sod/custom-charts/:id", delete(delete_custom_chart))
        .route("/_sod/custom-events", get(list_custom_events).post(upsert_custom_event))
        .route("/_sod/custom-events/:event_id/toggle", patch(toggle_custom_event))
        .route("/_sod/custom-events/:event_id", delete(delete_custom_event))
        .route(
            "/_sod/custom-events/:event_id/leaderboard",
            get(event_leaderboard),
        )
        .route(
            "/_sod/custom-events/:event_id/grant-points",
            post(event_grant_points),
        )
        .route(
            "/_sod/custom-events/:event_id/distribute-ranking",
            post(event_distribute_ranking),
        )
        .with_state(state)
}

fn err_resp(status: StatusCode, msg: impl Into<String>) -> Response {
    (
        status,
        Json(json!({ "ok": false, "error": msg.into() })),
    )
        .into_response()
}

fn sanitize_chart_filename(name: &str, difficulty: i64) -> String {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return format!("{difficulty}.enc");
    }
    let clean: String = trimmed
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-' || *c == '.')
        .collect();
    if clean.is_empty() || clean.contains("..") {
        format!("{difficulty}.enc")
    } else if clean.ends_with(".enc") {
        clean
    } else {
        format!("{clean}.enc")
    }
}

async fn bump_master_and_rebuild(st: &AppState) {
    let cfg_now = {
        let mut cfg = st.config.write().await;
        cfg.master_data_publish_timestamp = Utc::now().timestamp();
        let _ = cfg.save();
        cfg.clone()
    };
    let _ = st.masterdata.rebuild_with_overlays(&st.db).await;
    let _ = st
        .catalog
        .rebuild_custom_catalog_overlays(&cfg_now, &st.db)
        .await;
}

pub(crate) fn sanitize_audio_filename(raw: &str) -> String {
    let fname = std::path::Path::new(raw.trim())
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("audio.wav");
    let clean: String = fname
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-' || *c == '.')
        .collect();
    if clean.is_empty() || clean.contains("..") {
        "audio.wav".to_string()
    } else {
        clean
    }
}

pub(crate) fn audio_mime_for_path(path: &str) -> &'static str {
    let lower = path.to_ascii_lowercase();
    if lower.ends_with(".mp3") {
        "audio/mpeg"
    } else if lower.ends_with(".wav") {
        "audio/wav"
    } else if lower.ends_with(".ogg") {
        "audio/ogg"
    } else if lower.ends_with(".flac") {
        "audio/flac"
    } else if lower.ends_with(".m4a") || lower.ends_with(".aac") {
        "audio/mp4"
    } else {
        "application/octet-stream"
    }
}

pub(crate) async fn process_chart_audio_conversion(
    st: &AppState,
    chart_id: i64,
    music_id: i64,
    audio_bytes: &[u8],
    audio_filename: &str,
) -> (String, String) {
    let (charts_dir, custom_cmd, ugc_cfg) = {
        let cfg = st.config.read().await;
        (
            cfg.custom_charts_dir(),
            cfg.criware_converter_cmd.clone(),
            cfg.ugc_storage.clone(),
        )
    };
    let audio_dir = charts_dir.join("audio");
    if let Err(e) = std::fs::create_dir_all(&audio_dir) {
        let msg = e.to_string();
        let _ = st
            .db
            .update_custom_chart_audio(chart_id, "", "", "", "failed", &msg);
        return ("failed".to_string(), msg);
    }
    let safe_name = sanitize_audio_filename(audio_filename);
    let audio_fname = format!("chart_{chart_id}_{safe_name}");
    let src_path = audio_dir.join(&audio_fname);
    if let Err(e) = std::fs::write(&src_path, audio_bytes) {
        let msg = e.to_string();
        let _ = st
            .db
            .update_custom_chart_audio(chart_id, "", "", "", "failed", &msg);
        return ("failed".to_string(), msg);
    }
    crate::assets::ugc_storage::ugc_put_bytes_bg(
        ugc_cfg.clone(),
        format!("custom_charts/audio/{audio_fname}"),
        audio_bytes.to_vec(),
        None,
    );
    let src_str = src_path.to_string_lossy().to_string();
    let out_dir = charts_dir.join("criware").join(chart_id.to_string());
    let src_clone = src_path.clone();
    let conv_res = tokio::task::spawn_blocking(move || {
        crate::assets::criware_audio::convert_audio_to_criware(
            &src_clone,
            &out_dir,
            music_id,
            &custom_cmd,
        )
    })
    .await;

    match conv_res {
        Ok(Ok(res)) => {
            if let Ok(acb_bytes) = tokio::fs::read(&res.acb_path).await {
                if let Some(fname) = std::path::Path::new(&res.acb_path).file_name().and_then(|s| s.to_str()) {
                    crate::assets::ugc_storage::ugc_put_bytes_bg(
                        ugc_cfg.clone(),
                        format!("custom_charts/criware/{chart_id}/{fname}"),
                        acb_bytes,
                        Some("application/octet-stream"),
                    );
                }
            }
            if let Ok(awb_bytes) = tokio::fs::read(&res.awb_path).await {
                if let Some(fname) = std::path::Path::new(&res.awb_path).file_name().and_then(|s| s.to_str()) {
                    crate::assets::ugc_storage::ugc_put_bytes_bg(
                        ugc_cfg.clone(),
                        format!("custom_charts/criware/{chart_id}/{fname}"),
                        awb_bytes,
                        Some("application/octet-stream"),
                    );
                }
            }
            let _ = st.db.update_custom_chart_audio(
                chart_id,
                &src_str,
                &res.acb_path,
                &res.awb_path,
                "converted",
                "",
            );
            ("converted".to_string(), String::new())
        }
        Ok(Err(e)) => {
            let msg = e.to_string();
            let _ = st
                .db
                .update_custom_chart_audio(chart_id, &src_str, "", "", "failed", &msg);
            ("failed".to_string(), msg)
        }
        Err(e) => {
            let msg = e.to_string();
            let _ = st
                .db
                .update_custom_chart_audio(chart_id, &src_str, "", "", "failed", &msg);
            ("failed".to_string(), msg)
        }
    }
}

pub(crate) fn chart_raw_csv_response(rec: &CustomChartDetailRecord) -> Response {
    let Ok(enc) = std::fs::read(&rec.file_path) else {
        return err_resp(StatusCode::NOT_FOUND, "chart file missing on disk");
    };
    match decrypt_notation(&enc) {
        Ok(plain) => {
            let mut headers = HeaderMap::new();
            headers.insert(
                header::CONTENT_TYPE,
                HeaderValue::from_static("text/csv; charset=utf-8"),
            );
            headers.insert(
                header::ACCESS_CONTROL_ALLOW_ORIGIN,
                HeaderValue::from_static("*"),
            );
            (StatusCode::OK, headers, plain).into_response()
        }
        Err(e) => err_resp(StatusCode::INTERNAL_SERVER_ERROR, format!("decrypt failed: {e}")),
    }
}

pub(crate) fn chart_audio_download_response(
    rec: &CustomChartDetailRecord,
    kind: &str,
) -> Response {
    let path_str = match kind.trim().to_ascii_lowercase().as_str() {
        "acb" => &rec.audio_acb_path,
        "awb" => &rec.audio_awb_path,
        _ => &rec.audio_source_path,
    };
    if path_str.trim().is_empty() {
        return err_resp(StatusCode::NOT_FOUND, "chart audio not available");
    }
    let Ok(bytes) = std::fs::read(path_str) else {
        return err_resp(StatusCode::NOT_FOUND, "audio file missing on disk");
    };
    let mime = audio_mime_for_path(path_str);
    let fname = std::path::Path::new(path_str)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("audio.bin");
    let mut headers = HeaderMap::new();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(mime));
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_ORIGIN,
        HeaderValue::from_static("*"),
    );
    if let Ok(cd) = HeaderValue::from_str(&format!("inline; filename=\"{fname}\"")) {
        headers.insert(header::CONTENT_DISPOSITION, cd);
    }
    (StatusCode::OK, headers, bytes).into_response()
}

#[derive(Deserialize, Default)]
struct ListChartsQuery {
    #[serde(default)]
    author_web_user_id: Option<i64>,
}

async fn list_custom_charts(
    State(st): State<AppState>,
    Query(q): Query<ListChartsQuery>,
) -> Json<JsonValue> {
    let charts = st
        .db
        .list_custom_charts_with_meta(None, q.author_web_user_id)
        .unwrap_or_default();
    let list: Vec<JsonValue> = charts
        .into_iter()
        .map(|c| {
            let size_bytes = std::fs::metadata(&c.file_path)
                .map(|m| m.len())
                .unwrap_or(0);
            json!({
                "id": c.id,
                "music_id": c.music_id,
                "difficulty": c.difficulty,
                "filename": c.filename,
                "title": c.title,
                "composer": c.composer,
                "lyric_writer": c.lyric_writer,
                "arranger": c.arranger,
                "level": c.level,
                "note_count": c.note_count,
                "enabled": c.enabled,
                "author_web_user_id": c.author_web_user_id,
                "author_name": c.author_name,
                "approval_status": c.approval_status,
                "audio_status": c.audio_status,
                "audio_error": c.audio_error,
                "has_audio": !c.audio_source_path.is_empty() || c.audio_status == "converted",
                "has_acb": !c.audio_acb_path.is_empty() && std::path::Path::new(&c.audio_acb_path).is_file(),
                "has_awb": !c.audio_awb_path.is_empty() && std::path::Path::new(&c.audio_awb_path).is_file(),
                "size_bytes": size_bytes,
                "created_at": c.created_at,
                "updated_at": c.updated_at,
                "notation_url": format!("/production/Notations/{}/{}", c.music_id, c.filename),
            })
        })
        .collect();
    Json(json!({ "ok": true, "charts": list }))
}

pub(crate) async fn allocate_custom_music_id(st: &AppState) -> i64 {
    let mut occupied: HashSet<i64> = st
        .masterdata
        .get_table("MusicMaster")
        .await
        .into_iter()
        .filter_map(|r| r.get("id").and_then(|v| v.as_i64()))
        .collect();
    for ch in st.db.list_custom_charts().unwrap_or_default() {
        occupied.insert(ch.music_id);
    }
    let max_occupied = occupied.iter().copied().max().unwrap_or(0);
    let mut candidate = max_occupied.saturating_add(1).max(20001);
    while occupied.contains(&candidate) {
        candidate += 1;
    }
    candidate
}

pub(crate) async fn is_music_id_taken(st: &AppState, music_id: i64) -> bool {
    if st
        .masterdata
        .get_table("MusicMaster")
        .await
        .iter()
        .any(|r| r.get("id").and_then(|v| v.as_i64()) == Some(music_id))
    {
        return true;
    }
    st.db
        .list_custom_charts()
        .unwrap_or_default()
        .into_iter()
        .any(|c| c.music_id == music_id)
}

pub(crate) fn decode_chart_cover_image(raw_b64: &str) -> Result<(&'static str, Vec<u8>), String> {
    let mut s = raw_b64.trim();
    if let Some(rest) = s.strip_prefix("data:") {
        if let Some((_, payload)) = rest.split_once(";base64,") {
            s = payload.trim();
        }
    }
    let bytes = B64_STD
        .decode(s)
        .map_err(|e| format!("invalid cover_base64: {e}"))?;
    const MAX_COVER_BYTES: usize = 10 * 1024 * 1024;
    if bytes.is_empty() || bytes.len() > MAX_COVER_BYTES {
        return Err("cover image must be between 1 B and 10 MB".to_string());
    }
    let filename = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        "cover.png"
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        "cover.jpg"
    } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        "cover.webp"
    } else {
        return Err("cover image must be PNG, JPEG, or WebP".to_string());
    };
    Ok((filename, bytes))
}

pub(crate) fn write_chart_cover_image(
    charts_dir: &std::path::Path,
    cover_filename: &str,
    cover_bytes: &[u8],
) -> Result<std::path::PathBuf, String> {
    std::fs::create_dir_all(charts_dir).map_err(|e| e.to_string())?;
    for stale in ["cover.png", "cover.jpg", "cover.webp"] {
        let p = charts_dir.join(stale);
        if p.exists() {
            let _ = std::fs::remove_file(&p);
        }
    }
    let out_path = charts_dir.join(cover_filename);
    std::fs::write(&out_path, cover_bytes).map_err(|e| e.to_string())?;
    Ok(out_path)
}

#[derive(Deserialize)]
pub(crate) struct ChartDifficultyInput {
    #[serde(default = "default_diff")]
    pub(crate) difficulty: i64,
    #[serde(default = "default_level")]
    pub(crate) level: i64,
    #[serde(default)]
    pub(crate) filename: String,
    #[serde(default)]
    pub(crate) note_count: i64,
    #[serde(default)]
    pub(crate) content: Option<String>,
    #[serde(default)]
    pub(crate) chart_text: Option<String>,
    #[serde(default)]
    pub(crate) chart_base64: Option<String>,
    #[serde(default)]
    pub(crate) is_encrypted_base64: bool,
    #[serde(default)]
    pub(crate) already_encrypted: bool,
}

#[derive(Deserialize)]
struct UpsertCustomChartReq {
    #[serde(default)]
    music_id: i64,
    #[serde(default = "default_diff")]
    difficulty: i64,
    #[serde(default)]
    filename: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    composer: String,
    #[serde(default)]
    lyric_writer: String,
    #[serde(default)]
    arranger: String,
    #[serde(default = "default_level")]
    level: i64,
    #[serde(default)]
    note_count: i64,
    #[serde(default = "default_true_flag")]
    enabled: bool,
    #[serde(default)]
    chart_text: Option<String>,
    #[serde(default)]
    chart_base64: Option<String>,
    #[serde(default)]
    already_encrypted: bool,
    #[serde(default = "default_true_flag")]
    auto_unlock: bool,
    #[serde(default)]
    music_override_json: Option<JsonValue>,
    #[serde(default)]
    live_override_json: Option<JsonValue>,
    #[serde(default)]
    charts: Vec<ChartDifficultyInput>,
    #[serde(default)]
    audio_base64: Option<String>,
    #[serde(default)]
    audio_filename: Option<String>,
    #[serde(default)]
    cover_base64: Option<String>,
    #[serde(default)]
    #[allow(dead_code)]
    cover_filename: Option<String>,
}

fn default_diff() -> i64 {
    4
}
fn default_level() -> i64 {
    28
}
fn default_true_flag() -> bool {
    true
}

async fn upsert_custom_chart(
    State(st): State<AppState>,
    Json(req): Json<UpsertCustomChartReq>,
) -> Response {
    let entries: Vec<ChartDifficultyInput> = if !req.charts.is_empty() {
        req.charts
    } else {
        vec![ChartDifficultyInput {
            difficulty: req.difficulty,
            level: req.level,
            filename: req.filename.clone(),
            note_count: req.note_count,
            content: None,
            chart_text: req.chart_text.clone(),
            chart_base64: req.chart_base64.clone(),
            is_encrypted_base64: false,
            already_encrypted: req.already_encrypted,
        }]
    };
    if entries.is_empty() {
        return err_resp(StatusCode::BAD_REQUEST, "at least one chart is required");
    }

    let music_id = if req.music_id <= 0 {
        allocate_custom_music_id(&st).await
    } else {
        if is_music_id_taken(&st, req.music_id).await {
            return err_resp(
                StatusCode::CONFLICT,
                format!("music_id {} already exists", req.music_id),
            );
        }
        req.music_id
    };
    let parsed_cover = match req
        .cover_base64
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(raw) => match decode_chart_cover_image(raw) {
            Ok(v) => Some(v),
            Err(msg) => return err_resp(StatusCode::BAD_REQUEST, msg),
        },
        None => None,
    };

    struct PreparedEntry {
        difficulty: i64,
        level: i64,
        filename: String,
        note_count: i64,
        encrypted: Vec<u8>,
    }

    let mut seen_diffs: HashSet<i64> = HashSet::new();
    let mut prepared: Vec<PreparedEntry> = Vec::with_capacity(entries.len());
    for entry in entries {
        if !(1..=5).contains(&entry.difficulty) {
            return err_resp(StatusCode::BAD_REQUEST, "difficulty must be between 1 and 5");
        }
        if !seen_diffs.insert(entry.difficulty) {
            return err_resp(
                StatusCode::BAD_REQUEST,
                format!("duplicate difficulty {}", entry.difficulty),
            );
        }
        let is_enc = entry.already_encrypted || entry.is_encrypted_base64;
        let plain_or_b64 = entry
            .chart_base64
            .as_deref()
            .filter(|_| is_enc)
            .or(entry.chart_text.as_deref())
            .or(entry.content.as_deref())
            .or(entry.chart_base64.as_deref())
            .unwrap_or("");
        if plain_or_b64.trim().is_empty() {
            return err_resp(
                StatusCode::BAD_REQUEST,
                format!("chart content is required for difficulty {}", entry.difficulty),
            );
        }
        let encrypted = if is_enc {
            match B64_STD.decode(plain_or_b64.trim()) {
                Ok(b) => b,
                Err(e) => {
                    return err_resp(StatusCode::BAD_REQUEST, format!("invalid chart_base64: {e}"));
                }
            }
        } else {
            match encrypt_notation(plain_or_b64.as_bytes()) {
                Ok(enc) => enc,
                Err(e) => return err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
            }
        };
        let note_count = if entry.note_count > 0 {
            entry.note_count
        } else if !is_enc {
            plain_or_b64
                .lines()
                .filter(|l| {
                    let s = l.trim();
                    !s.is_empty() && !s.starts_with('#')
                })
                .count() as i64
        } else {
            0
        };
        let filename = sanitize_chart_filename(&entry.filename, entry.difficulty);
        prepared.push(PreparedEntry {
            difficulty: entry.difficulty,
            level: entry.level,
            filename,
            note_count,
            encrypted,
        });
    }

    let (charts_dir, ugc_cfg) = {
        let cfg = st.config.read().await;
        (
            cfg.custom_charts_dir().join(music_id.to_string()),
            cfg.ugc_storage.clone(),
        )
    };
    if let Err(e) = std::fs::create_dir_all(&charts_dir) {
        return err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
    }
    let has_cover = if let Some((cover_fname, cover_bytes)) = parsed_cover {
        if let Err(e) = write_chart_cover_image(&charts_dir, cover_fname, &cover_bytes) {
            return err_resp(StatusCode::INTERNAL_SERVER_ERROR, e);
        }
        crate::assets::ugc_storage::ugc_put_bytes_bg(
            ugc_cfg.clone(),
            format!("custom_charts/{music_id}/{cover_fname}"),
            cover_bytes.to_vec(),
            None,
        );
        true
    } else {
        false
    };

    let now = now_micros();
    let title = if req.title.trim().is_empty() {
        format!("Custom Track #{music_id}")
    } else {
        req.title.trim().to_string()
    };
    let music_ov = req
        .music_override_json
        .map(|v| v.to_string())
        .unwrap_or_else(|| "{}".to_string());
    let live_ov = req
        .live_override_json
        .map(|v| v.to_string())
        .unwrap_or_else(|| "{}".to_string());

    let mut chart_ids: Vec<i64> = Vec::with_capacity(prepared.len());
    let mut first_filename = String::new();
    let mut total_size = 0usize;
    let mut first_diff = req.difficulty;
    for entry in &prepared {
        let file_path = charts_dir.join(&entry.filename);
        if let Err(e) = std::fs::write(&file_path, &entry.encrypted) {
            return err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
        }
        crate::assets::ugc_storage::ugc_put_bytes_bg(
            ugc_cfg.clone(),
            format!("custom_charts/{music_id}/{}", entry.filename),
            entry.encrypted.clone(),
            Some("application/octet-stream"),
        );
        if first_filename.is_empty() {
            first_filename = entry.filename.clone();
            first_diff = entry.difficulty;
        }
        total_size += entry.encrypted.len();
        let rec = CustomChartRecord {
            id: 0,
            music_id,
            difficulty: entry.difficulty,
            filename: entry.filename.clone(),
            title: title.clone(),
            composer: req.composer.trim().to_string(),
            lyric_writer: req.lyric_writer.trim().to_string(),
            arranger: req.arranger.trim().to_string(),
            level: entry.level,
            note_count: entry.note_count,
            enabled: req.enabled,
            file_path: file_path.to_string_lossy().to_string(),
            music_override_json: music_ov.clone(),
            live_override_json: live_ov.clone(),
            created_at: now,
            updated_at: now,
        };
        let id = match st.db.upsert_custom_chart(&rec) {
            Ok(id) => id,
            Err(e) => return err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
        };
        chart_ids.push(id);
    }
    let first_id = chart_ids[0];

    let mut audio_status = "none".to_string();
    let mut audio_error = String::new();
    if let Some(ref audio_b64) = req.audio_base64 {
        let trimmed_b64 = audio_b64.trim();
        if !trimmed_b64.is_empty() {
            match B64_STD.decode(trimmed_b64) {
                Ok(audio_bytes) => {
                    let fname = req.audio_filename.as_deref().unwrap_or("audio.wav");
                    (audio_status, audio_error) =
                        process_chart_audio_conversion(&st, first_id, music_id, &audio_bytes, fname)
                            .await;
                    if let Ok(Some(src_rec)) = st.db.get_custom_chart_detail(first_id) {
                        for &other_id in chart_ids.iter().skip(1) {
                            let _ = st.db.update_custom_chart_audio(
                                other_id,
                                &src_rec.audio_source_path,
                                &src_rec.audio_acb_path,
                                &src_rec.audio_awb_path,
                                &src_rec.audio_status,
                                &src_rec.audio_error,
                            );
                        }
                    }
                }
                Err(e) => {
                    audio_status = "failed".to_string();
                    audio_error = format!("invalid audio_base64: {e}");
                    for &cid in &chart_ids {
                        let _ = st.db.update_custom_chart_audio(
                            cid,
                            "",
                            "",
                            "",
                            &audio_status,
                            &audio_error,
                        );
                    }
                }
            }
        }
    }

    {
        let cfg_now = st.config.read().await;
        crate::assets::custom_bundles::invalidate_custom_bundle_cache(&cfg_now, music_id);
    }

    bump_master_and_rebuild(&st).await;

    if req.auto_unlock && req.enabled {
        let uids = st.db.list_account_ids().unwrap_or_default();
        for uid in uids {
            let _ = unlock_all_music_for_user(&st.db, &st.masterdata, uid, true, false).await;
            let _ = ensure_music_bookmarked(&st.db, uid, music_id);
        }
    }

    st.logs.info(
        "admin",
        format!(
            "已下发自制曲目 musicId={}, charts={} (first=#{first_id}), size={} B, cover={has_cover}, audio={audio_status}",
            music_id,
            chart_ids.len(),
            total_size
        ),
    );
    Json(json!({
        "ok": true,
        "id": first_id,
        "ids": chart_ids,
        "chart_count": chart_ids.len(),
        "music_id": music_id,
        "difficulty": first_diff,
        "filename": first_filename,
        "size_bytes": total_size,
        "has_cover": has_cover,
        "audio_status": audio_status,
        "audio_error": audio_error,
        "has_audio": audio_status == "converted",
        "has_acb": audio_status == "converted",
        "has_awb": audio_status == "converted",
        "notation_url": format!("/production/Notations/{}/{}", music_id, first_filename),
    }))
    .into_response()
}

async fn preview_custom_chart(State(st): State<AppState>, Path(id): Path<i64>) -> Response {
    let Ok(Some(rec)) = st.db.get_custom_chart(id) else {
        return err_resp(StatusCode::NOT_FOUND, "custom chart not found");
    };
    let Ok(enc) = tokio::fs::read(&rec.file_path).await else {
        return err_resp(StatusCode::NOT_FOUND, "chart file missing on disk");
    };
    match decrypt_notation(&enc) {
        Ok(plain) => {
            let text = String::from_utf8_lossy(&plain).to_string();
            Json(json!({
                "ok": true,
                "id": id,
                "size_bytes": enc.len(),
                "plain_bytes": plain.len(),
                "text": text,
            }))
            .into_response()
        }
        Err(e) => err_resp(StatusCode::INTERNAL_SERVER_ERROR, format!("decrypt failed: {e}")),
    }
}

async fn download_custom_chart(State(st): State<AppState>, Path(id): Path<i64>) -> Response {
    let Ok(Some(rec)) = st.db.get_custom_chart(id) else {
        return err_resp(StatusCode::NOT_FOUND, "custom chart not found");
    };
    let Ok(bytes) = tokio::fs::read(&rec.file_path).await else {
        return err_resp(StatusCode::NOT_FOUND, "chart file missing on disk");
    };
    let mut headers = HeaderMap::new();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/octet-stream"),
    );
    if let Ok(cd) = HeaderValue::from_str(&format!(
        "attachment; filename=\"{}_{}\"",
        rec.music_id, rec.filename
    )) {
        headers.insert(header::CONTENT_DISPOSITION, cd);
    }
    (StatusCode::OK, headers, bytes).into_response()
}

#[derive(Deserialize)]
struct ToggleReq {
    enabled: bool,
}

async fn toggle_custom_chart(
    State(st): State<AppState>,
    Path(id): Path<i64>,
    Json(req): Json<ToggleReq>,
) -> Response {
    match st.db.set_custom_chart_enabled(id, req.enabled, now_micros()) {
        Ok(true) => {
            bump_master_and_rebuild(&st).await;
            Json(json!({ "ok": true, "enabled": req.enabled })).into_response()
        }
        Ok(false) => err_resp(StatusCode::NOT_FOUND, "custom chart not found"),
        Err(e) => err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

async fn raw_custom_chart(State(st): State<AppState>, Path(id): Path<i64>) -> Response {
    let Ok(Some(rec)) = st.db.get_custom_chart_detail(id) else {
        return err_resp(StatusCode::NOT_FOUND, "custom chart not found");
    };
    chart_raw_csv_response(&rec)
}

#[derive(Deserialize)]
struct ChartAudioQuery {
    #[serde(default = "default_audio_kind")]
    kind: String,
}

fn default_audio_kind() -> String {
    "source".to_string()
}

async fn audio_custom_chart(
    State(st): State<AppState>,
    Path(id): Path<i64>,
    Query(q): Query<ChartAudioQuery>,
) -> Response {
    let Ok(Some(rec)) = st.db.get_custom_chart_detail(id) else {
        return err_resp(StatusCode::NOT_FOUND, "custom chart not found");
    };
    chart_audio_download_response(&rec, &q.kind)
}

async fn reconvert_custom_chart_audio(
    State(st): State<AppState>,
    Path(id): Path<i64>,
) -> Response {
    let Ok(Some(rec)) = st.db.get_custom_chart_detail(id) else {
        return err_resp(StatusCode::NOT_FOUND, "custom chart not found");
    };
    if rec.audio_source_path.trim().is_empty()
        || !std::path::Path::new(&rec.audio_source_path).is_file()
    {
        return err_resp(StatusCode::BAD_REQUEST, "no source audio file stored for this chart");
    }
    let (charts_dir, custom_cmd) = {
        let cfg = st.config.read().await;
        (cfg.custom_charts_dir(), cfg.criware_converter_cmd.clone())
    };
    let src_path = std::path::PathBuf::from(&rec.audio_source_path);
    let out_dir = charts_dir.join("criware").join(id.to_string());
    let music_id = rec.music_id;
    let conv_res = tokio::task::spawn_blocking(move || {
        crate::assets::criware_audio::convert_audio_to_criware(
            &src_path,
            &out_dir,
            music_id,
            &custom_cmd,
        )
    })
    .await;

    match conv_res {
        Ok(Ok(res)) => {
            let _ = st.db.update_custom_chart_audio(
                id,
                &rec.audio_source_path,
                &res.acb_path,
                &res.awb_path,
                "converted",
                "",
            );
            {
                let cfg_now = st.config.read().await;
                if let Ok(acb_bytes) = tokio::fs::read(&res.acb_path).await {
                    if let Some(fname) = std::path::Path::new(&res.acb_path).file_name().and_then(|s| s.to_str()) {
                        crate::assets::ugc_storage::ugc_put_bytes_bg(
                            cfg_now.ugc_storage.clone(),
                            format!("custom_charts/criware/{id}/{fname}"),
                            acb_bytes,
                            Some("application/octet-stream"),
                        );
                    }
                }
                if let Ok(awb_bytes) = tokio::fs::read(&res.awb_path).await {
                    if let Some(fname) = std::path::Path::new(&res.awb_path).file_name().and_then(|s| s.to_str()) {
                        crate::assets::ugc_storage::ugc_put_bytes_bg(
                            cfg_now.ugc_storage.clone(),
                            format!("custom_charts/criware/{id}/{fname}"),
                            awb_bytes,
                            Some("application/octet-stream"),
                        );
                    }
                }
                crate::assets::custom_bundles::invalidate_custom_bundle_cache(&cfg_now, music_id);
            }
            bump_master_and_rebuild(&st).await;
            Json(json!({
                "ok": true,
                "id": id,
                "audio_status": "converted",
                "audio_error": "",
                "has_acb": std::path::Path::new(&res.acb_path).is_file(),
                "has_awb": std::path::Path::new(&res.awb_path).is_file(),
                "encoder": res.encoder,
            }))
            .into_response()
        }
        Ok(Err(e)) => {
            let msg = e.to_string();
            let _ = st.db.update_custom_chart_audio(
                id,
                &rec.audio_source_path,
                "",
                "",
                "failed",
                &msg,
            );
            Json(json!({
                "ok": false,
                "id": id,
                "audio_status": "failed",
                "audio_error": msg,
            }))
            .into_response()
        }
        Err(e) => err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

#[derive(Deserialize, Default)]
struct ApproveChartReq {
    #[serde(default)]
    force: bool,
}

async fn approve_custom_chart(
    State(st): State<AppState>,
    Path(id): Path<i64>,
    body: Option<Json<ApproveChartReq>>,
) -> Response {
    let force = body.map(|b| b.0.force).unwrap_or(false);
    let Ok(Some(rec)) = st.db.get_custom_chart_detail(id) else {
        return err_resp(StatusCode::NOT_FOUND, "custom chart not found");
    };
    if rec.audio_status == "failed" && !force {
        return err_resp(
            StatusCode::BAD_REQUEST,
            "chart audio conversion failed; pass force=true to approve anyway",
        );
    }
    match st
        .db
        .set_custom_chart_approval(id, "approved", true, now_micros())
    {
        Ok(true) => {
            bump_master_and_rebuild(&st).await;
            st.logs.info("admin", format!("已过审自制谱 #{id}"));
            Json(json!({
                "ok": true,
                "id": id,
                "approval_status": "approved",
                "enabled": true,
            }))
            .into_response()
        }
        Ok(false) => err_resp(StatusCode::NOT_FOUND, "custom chart not found"),
        Err(e) => err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

async fn reject_custom_chart(State(st): State<AppState>, Path(id): Path<i64>) -> Response {
    match st
        .db
        .set_custom_chart_approval(id, "rejected", false, now_micros())
    {
        Ok(true) => {
            bump_master_and_rebuild(&st).await;
            st.logs.info("admin", format!("已驳回自制谱 #{id}"));
            Json(json!({
                "ok": true,
                "id": id,
                "approval_status": "rejected",
                "enabled": false,
            }))
            .into_response()
        }
        Ok(false) => err_resp(StatusCode::NOT_FOUND, "custom chart not found"),
        Err(e) => err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

async fn delete_custom_chart(State(st): State<AppState>, Path(id): Path<i64>) -> Response {
    match st.db.delete_custom_chart(id) {
        Ok(Some(rec)) => {
            let _ = std::fs::remove_file(&rec.file_path);
            bump_master_and_rebuild(&st).await;
            st.logs.info("admin", format!("已删除自制谱 #{id} ({})", rec.filename));
            Json(json!({ "ok": true })).into_response()
        }
        Ok(None) => err_resp(StatusCode::NOT_FOUND, "custom chart not found"),
        Err(e) => err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

// ---- Custom Events ----

async fn list_custom_events(State(st): State<AppState>) -> Json<JsonValue> {
    let events = st.db.list_custom_events().unwrap_or_default();
    let list: Vec<JsonValue> = events
        .into_iter()
        .map(|ev| {
            let active = is_event_active(&ev);
            let participants = st
                .db
                .list_event_leaderboard(ev.event_id)
                .map(|v| v.len())
                .unwrap_or(0);
            let featured: JsonValue =
                serde_json::from_str(&ev.featured_music_ids_json).unwrap_or_else(|_| json!([]));
            let point_rewards: JsonValue =
                serde_json::from_str(&ev.point_rewards_json).unwrap_or_else(|_| json!([]));
            let ranking_rewards: JsonValue =
                serde_json::from_str(&ev.ranking_rewards_json).unwrap_or_else(|_| json!([]));
            json!({
                "event_id": ev.event_id,
                "name": ev.name,
                "description": ev.description,
                "event_type": ev.event_type,
                "start_date": ev.start_date,
                "end_date": ev.end_date,
                "enabled": ev.enabled,
                "is_active": active,
                "bonus_attribute": ev.bonus_attribute,
                "point_multiplier": ev.point_multiplier,
                "featured_music_ids": featured,
                "point_rewards": point_rewards,
                "ranking_rewards": ranking_rewards,
                "participant_count": participants,
                "created_at": ev.created_at,
                "updated_at": ev.updated_at,
            })
        })
        .collect();
    Json(json!({ "ok": true, "events": list }))
}

#[derive(Deserialize)]
struct UpsertCustomEventReq {
    event_id: Option<i64>,
    name: String,
    #[serde(default)]
    description: String,
    #[serde(default = "default_event_type")]
    event_type: i64,
    #[serde(default)]
    start_date: Option<String>,
    #[serde(default)]
    end_date: Option<String>,
    #[serde(default = "default_duration_days")]
    duration_days: i64,
    #[serde(default = "default_true_flag")]
    enabled: bool,
    #[serde(default)]
    bonus_attribute: i64,
    #[serde(default = "default_mult")]
    point_multiplier: f64,
    #[serde(default)]
    featured_music_ids: Vec<i64>,
    #[serde(default)]
    point_rewards: Vec<JsonValue>,
    #[serde(default)]
    ranking_rewards: Vec<JsonValue>,
    #[serde(default)]
    master_override_json: Option<JsonValue>,
}

fn default_event_type() -> i64 {
    20
}
fn default_duration_days() -> i64 {
    14
}
fn default_mult() -> f64 {
    1.0
}

async fn upsert_custom_event(
    State(st): State<AppState>,
    Json(req): Json<UpsertCustomEventReq>,
) -> Response {
    let trimmed_name = req.name.trim();
    if trimmed_name.is_empty() {
        return err_resp(StatusCode::BAD_REQUEST, "event name is required");
    }
    let event_id = match req.event_id {
        Some(id) if id > 0 => id,
        _ => st.db.next_custom_event_id().unwrap_or(900_001),
    };
    let now_dt = Utc::now();
    let start_date = req
        .start_date
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| (now_dt - Duration::minutes(1)).to_rfc3339());
    let end_date = req
        .end_date
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| (now_dt + Duration::days(req.duration_days.max(1))).to_rfc3339());
    let now = now_micros();
    let created_at = st
        .db
        .get_custom_event(event_id)
        .ok()
        .flatten()
        .map(|e| e.created_at)
        .unwrap_or(now);

    let ev = CustomEventRecord {
        event_id,
        name: trimmed_name.to_string(),
        description: req.description.trim().to_string(),
        event_type: req.event_type,
        start_date,
        end_date,
        enabled: req.enabled,
        bonus_attribute: req.bonus_attribute,
        point_multiplier: req.point_multiplier.max(0.1),
        featured_music_ids_json: json!(req.featured_music_ids).to_string(),
        point_rewards_json: json!(req.point_rewards).to_string(),
        ranking_rewards_json: json!(req.ranking_rewards).to_string(),
        master_override_json: req
            .master_override_json
            .map(|v| v.to_string())
            .unwrap_or_else(|| "{}".to_string()),
        created_at,
        updated_at: now,
    };

    if let Err(e) = st.db.upsert_custom_event(&ev) {
        return err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
    }
    bump_master_and_rebuild(&st).await;
    st.logs
        .info("admin", format!("已保存自定义活动 #{event_id}: {}", ev.name));
    Json(json!({ "ok": true, "event_id": event_id, "event": ev })).into_response()
}

async fn toggle_custom_event(
    State(st): State<AppState>,
    Path(event_id): Path<i64>,
    Json(req): Json<ToggleReq>,
) -> Response {
    match st.db.set_custom_event_enabled(event_id, req.enabled, now_micros()) {
        Ok(true) => {
            bump_master_and_rebuild(&st).await;
            Json(json!({ "ok": true, "enabled": req.enabled })).into_response()
        }
        Ok(false) => err_resp(StatusCode::NOT_FOUND, "custom event not found"),
        Err(e) => err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

async fn delete_custom_event(
    State(st): State<AppState>,
    Path(event_id): Path<i64>,
) -> Response {
    match st.db.delete_custom_event(event_id) {
        Ok(true) => {
            bump_master_and_rebuild(&st).await;
            st.logs.info("admin", format!("已删除自定义活动 #{event_id}"));
            Json(json!({ "ok": true })).into_response()
        }
        Ok(false) => err_resp(StatusCode::NOT_FOUND, "custom event not found"),
        Err(e) => err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

async fn event_leaderboard(
    State(st): State<AppState>,
    Path(event_id): Path<i64>,
) -> Response {
    let Some(ev) = st.db.get_custom_event(event_id).ok().flatten() else {
        return err_resp(StatusCode::NOT_FOUND, "custom event not found");
    };
    let rows = st.db.list_event_leaderboard(event_id).unwrap_or_default();
    let entries: Vec<JsonValue> = rows
        .into_iter()
        .enumerate()
        .map(|(idx, r)| {
            let name = st
                .db
                .get_user_object(r.user_id, "UserProfile", r.user_id)
                .ok()
                .flatten()
                .and_then(|p| p.get("name").and_then(|v| v.as_str()).map(|s| s.to_string()))
                .unwrap_or_else(|| format!("UID {}", r.user_id));
            let claimed: JsonValue =
                serde_json::from_str(&r.claimed_tiers_json).unwrap_or_else(|_| json!([]));
            json!({
                "rank": idx + 1,
                "user_id": r.user_id,
                "name": name,
                "points": r.points,
                "claimed_tiers": claimed,
                "updated_at": r.updated_at,
            })
        })
        .collect();
    Json(json!({
        "ok": true,
        "event_id": event_id,
        "event_name": ev.name,
        "leaderboard": entries,
    }))
    .into_response()
}

#[derive(Deserialize)]
struct GrantEventPointsReq {
    user_id: i64,
    points: i64,
}

async fn event_grant_points(
    State(st): State<AppState>,
    Path(event_id): Path<i64>,
    Json(req): Json<GrantEventPointsReq>,
) -> Response {
    if st.db.get_account_by_id(req.user_id).ok().flatten().is_none() {
        return err_resp(StatusCode::NOT_FOUND, format!("user {} not found", req.user_id));
    }
    match award_custom_event_points(&st.db, req.user_id, event_id, req.points) {
        Ok((total_points, rewards_sent)) => Json(json!({
            "ok": true,
            "event_id": event_id,
            "user_id": req.user_id,
            "total_points": total_points,
            "rewards_sent": rewards_sent,
        }))
        .into_response(),
        Err(e) => err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

async fn event_distribute_ranking(
    State(st): State<AppState>,
    Path(event_id): Path<i64>,
) -> Response {
    let Some(ev) = st.db.get_custom_event(event_id).ok().flatten() else {
        return err_resp(StatusCode::NOT_FOUND, "custom event not found");
    };
    let ranking_tiers: Vec<JsonValue> =
        serde_json::from_str(&ev.ranking_rewards_json).unwrap_or_default();
    if ranking_tiers.is_empty() {
        return err_resp(
            StatusCode::BAD_REQUEST,
            "no ranking_rewards configured for this event",
        );
    }
    let board = st.db.list_event_leaderboard(event_id).unwrap_or_default();
    let mut recipient_count = 0usize;
    let mut mail_count = 0usize;
    let title = format!("[排名结算] {}", ev.name);

    for (idx, entry) in board.iter().enumerate() {
        let rank = (idx + 1) as i64;
        for tier in &ranking_tiers {
            let hi = tier
                .get("target_highest_rank")
                .and_then(|v| v.as_i64())
                .unwrap_or(1);
            let lo = tier
                .get("target_lowest_rank")
                .and_then(|v| v.as_i64())
                .unwrap_or(999_999);
            if rank >= hi && rank <= lo {
                let mut items = Vec::new();
                if let Some(rewards) = tier.get("rewards").and_then(|v| v.as_array()) {
                    for r in rewards {
                        let tt = r.get("thing_type").and_then(|v| v.as_i64()).unwrap_or(13);
                        let ti = r.get("thing_id").and_then(|v| v.as_i64()).unwrap_or(0);
                        let tq = r
                            .get("thing_quantity")
                            .and_then(|v| v.as_i64())
                            .unwrap_or(1);
                        if tq > 0 {
                            items.push((tt, ti, tq));
                        }
                    }
                }
                if !items.is_empty() {
                    let desc = format!("活动「{}」第 {rank} 名排行结算奖励！", ev.name);
                    if let Ok(created) = send_inbox_mail(
                        &st.db,
                        entry.user_id,
                        &items,
                        Some(&title),
                        Some(&desc),
                        30,
                    ) {
                        if !created.is_empty() {
                            recipient_count += 1;
                            mail_count += created.len();
                        }
                    }
                }
            }
        }
    }

    st.logs.info(
        "admin",
        format!(
            "已结算活动 #{} 排行奖励：{} 人收到 {} 封邮件",
            event_id, recipient_count, mail_count
        ),
    );
    Json(json!({
        "ok": true,
        "recipient_count": recipient_count,
        "mail_count": mail_count,
    }))
    .into_response()
}
