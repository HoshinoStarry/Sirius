use crate::assets::masterdata::MasterDataStore;
use crate::config::AppConfig;
use crate::db::{CustomEventProgressRecord, CustomEventRecord, Db};
use crate::server::helpers::msgpack_wire::{data_object_wire, to_wire_model};
use crate::server::helpers::schema::Schema;
use anyhow::Result;
use chrono::{DateTime, Duration, FixedOffset, Timelike, Utc};
use rand::Rng;
use rmpv::Value as MpValue;
use serde::Serialize;
use serde_json::{json, Value as JsonValue};
use std::collections::{BTreeSet, HashMap, HashSet};

const MICRO: i64 = 1_000_000;
const UNBOUNDED_INBOX_LIMIT_MICROS: i64 = 4_102_444_800_000_000; // 2100-01-01T00:00:00Z

pub fn now_micros() -> i64 {
    Utc::now().timestamp_micros()
}

pub fn most_recent_reset_micros(now_m: i64) -> i64 {
    let jst = FixedOffset::east_opt(9 * 3600).unwrap();
    let secs = now_m.div_euclid(MICRO);
    let dt = chrono::DateTime::from_timestamp(secs, 0)
        .unwrap_or_else(Utc::now)
        .with_timezone(&jst);
    let mut boundary = dt
        .date_naive()
        .and_hms_opt(5, 0, 0)
        .unwrap()
        .and_local_timezone(jst)
        .unwrap();
    if dt.hour() < 5 {
        boundary -= Duration::days(1);
    }
    boundary.timestamp() * MICRO
}

/// Assemble full IDataObject[] for GET /api/data/user
pub fn user_data_array(db: &Db, user_id: i64) -> Result<Vec<MpValue>> {
    let schema = Schema::get();
    let mut pairs: Vec<(i64, &String)> = schema
        .unions
        .iter()
        .map(|(name, key)| (*key, name))
        .collect();
    pairs.sort_by_key(|(k, _)| *k);

    let mut out = Vec::new();
    for (_union_key, type_name) in pairs {
        let rows = db.get_user_objects(user_id, type_name)?;
        for row in rows {
            if type_name == "GameHint" {
                let page_cat = row
                    .get("pageCategory")
                    .or_else(|| row.get("page_category"))
                    .and_then(|v| v.as_i64())
                    .unwrap_or(0);
                if page_cat <= 0 {
                    continue;
                }
            }
            if let Some(wire) = data_object_wire(type_name, &row, schema) {
                out.push(wire);
            }
        }
    }
    Ok(out)
}

pub enum PresentSpec<'a> {
    All(&'a str),
    Ids(&'a str, Vec<i64>),
}

pub fn build_present(db: &Db, user_id: i64, specs: &[PresentSpec<'_>]) -> Result<Vec<MpValue>> {
    let schema = Schema::get();
    let mut out = Vec::new();
    for spec in specs {
        match spec {
            PresentSpec::All(type_name) => {
                for row in db.get_user_objects(user_id, type_name)? {
                    if let Some(wire) = data_object_wire(type_name, &row, schema) {
                        out.push(wire);
                    }
                }
            }
            PresentSpec::Ids(type_name, ids) => {
                let set: HashSet<i64> = ids.iter().copied().collect();
                for row in db.get_user_objects(user_id, type_name)? {
                    let rid = row.get("id").and_then(|v| v.as_i64()).unwrap_or(0);
                    if set.contains(&rid) {
                        if let Some(wire) = data_object_wire(type_name, &row, schema) {
                            out.push(wire);
                        }
                    }
                }
            }
        }
    }
    Ok(out)
}

pub fn refresh_daily_limits(db: &Db, user_id: i64) -> Result<()> {
    let now = now_micros();
    let reset = most_recent_reset_micros(now);
    let rows = db.get_user_objects(user_id, "DailyLimit")?;
    for mut row in rows {
        let last = row
            .get("lastRefreshedAt")
            .and_then(|v| v.as_i64())
            .unwrap_or(0);
        if last < reset {
            if let Some(m) = row.as_object_mut() {
                m.insert("autoPlayTimes".to_string(), json!(0));
                m.insert("dailyLessonTimes".to_string(), json!(0));
                m.insert("musicCourseFreeChallengeTimes".to_string(), json!(0));
                m.insert("lastRefreshedAt".to_string(), json!(now));
            }
            let rid = row.get("id").and_then(|v| v.as_i64()).unwrap_or(1);
            db.upsert_user_object(user_id, "DailyLimit", rid, &row)?;
        }
    }
    Ok(())
}

pub async fn ensure_default_music(
    db: &Db,
    masterdata: &MasterDataStore,
    user_id: i64,
) -> Result<()> {
    let music_master = masterdata.get_table("MusicMaster").await;
    if music_master.is_empty() {
        return Ok(());
    }
    let existing = db.get_user_objects(user_id, "Music")?;
    let owned_ids: HashSet<i64> = existing
        .iter()
        .filter_map(|r| r.get("musicMasterId").and_then(|v| v.as_i64()))
        .collect();
    let mut next_id = existing
        .iter()
        .filter_map(|r| r.get("id").and_then(|v| v.as_i64()))
        .max()
        .unwrap_or(0)
        + 1;

    let mut to_insert = Vec::new();
    for m in &music_master {
        let mid = m.get("id").and_then(|v| v.as_i64()).unwrap_or(0);
        let cond = m
            .get("unlock_condition_type")
            .and_then(|v| v.as_i64())
            .unwrap_or(0);
        let invisible = m
            .get("invisible")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        if cond == 1 && !invisible && mid != 9999 && mid > 0 && !owned_ids.contains(&mid) {
            to_insert.push((
                "Music".to_string(),
                next_id,
                json!({
                    "id": next_id,
                    "userId": user_id,
                    "musicMasterId": mid,
                    "stellaReleased": false,
                    "vocalVersion": 0,
                    "olivierReleaseStatus": 0,
                    "isPossession": true
                }),
            ));
            next_id += 1;
        }
    }
    if !to_insert.is_empty() {
        db.upsert_user_objects_batch(user_id, &to_insert)?;
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize)]
pub struct UnlockAllMusicReport {
    pub added: usize,
    pub updated: usize,
    pub total_music: usize,
    pub videos_added: usize,
    pub source: String,
}

/// Unlock all songs (and optionally Stella/Olivier difficulties + MusicVideos) for a user.
pub async fn unlock_all_music_for_user(
    db: &Db,
    masterdata: &MasterDataStore,
    user_id: i64,
    unlock_difficulties: bool,
    unlock_videos: bool,
) -> Result<UnlockAllMusicReport> {
    let music_master = masterdata.get_table("MusicMaster").await;
    let live_master = masterdata.get_table("LiveMaster").await;

    let mut has_olivier_by_music: HashSet<i64> = HashSet::new();
    let live_table_available = !live_master.is_empty();
    for lm in &live_master {
        let mid = lm
            .get("music_master_id")
            .and_then(|v| v.as_i64())
            .unwrap_or(0);
        let diff = lm.get("difficulty").and_then(|v| v.as_i64()).unwrap_or(0);
        if mid > 0 && diff == 5 {
            has_olivier_by_music.insert(mid);
        }
    }

    let mut target_ids: BTreeSet<i64> = BTreeSet::new();
    let mut source = "masterdata".to_string();
    for m in &music_master {
        let mid = m.get("id").and_then(|v| v.as_i64()).unwrap_or(0);
        let invisible = m
            .get("invisible")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        if mid > 0 && mid != 9999 && !invisible {
            target_ids.insert(mid);
        }
    }

    if target_ids.is_empty() {
        let indexed = db.list_indexed_music_ids()?;
        if !indexed.is_empty() {
            source = "notations_index".to_string();
            for mid in indexed {
                target_ids.insert(mid);
            }
        } else {
            source = "empty".to_string();
        }
    }

    for ch in db.list_custom_charts().unwrap_or_default() {
        if ch.enabled && ch.music_id > 0 {
            target_ids.insert(ch.music_id);
            if source == "empty" {
                source = "custom_charts".to_string();
            }
        }
    }

    let existing = db.get_user_objects(user_id, "Music")?;
    let mut existing_by_mid: HashMap<i64, JsonValue> = HashMap::new();
    let mut next_id = existing
        .iter()
        .filter_map(|r| r.get("id").and_then(|v| v.as_i64()))
        .max()
        .unwrap_or(0)
        + 1;
    for row in existing {
        if let Some(mid) = row.get("musicMasterId").and_then(|v| v.as_i64()) {
            existing_by_mid.insert(mid, row);
        }
    }
    for mid in existing_by_mid.keys() {
        target_ids.insert(*mid);
    }

    let mut batch: Vec<(String, i64, JsonValue)> = Vec::new();
    let mut added = 0usize;
    let mut updated = 0usize;

    for mid in &target_ids {
        let has_olivier = !live_table_available || has_olivier_by_music.contains(mid);
        let target_olivier = if unlock_difficulties && has_olivier {
            3i64
        } else {
            0i64
        };

        if let Some(mut row) = existing_by_mid.remove(mid) {
            let rid = row.get("id").and_then(|v| v.as_i64()).unwrap_or(next_id);
            let old_poss = row
                .get("isPossession")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let old_stella = row
                .get("stellaReleased")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let old_olivier = row
                .get("olivierReleaseStatus")
                .and_then(|v| v.as_i64())
                .unwrap_or(0);

            let new_stella = old_stella || unlock_difficulties;
            let new_olivier = if unlock_difficulties && has_olivier {
                3
            } else {
                old_olivier
            };

            if !old_poss || new_stella != old_stella || new_olivier != old_olivier {
                if let Some(m) = row.as_object_mut() {
                    m.insert("isPossession".to_string(), json!(true));
                    m.insert("stellaReleased".to_string(), json!(new_stella));
                    m.insert("olivierReleaseStatus".to_string(), json!(new_olivier));
                }
                batch.push(("Music".to_string(), rid, row));
                updated += 1;
            }
        } else {
            let rid = next_id;
            next_id += 1;
            batch.push((
                "Music".to_string(),
                rid,
                json!({
                    "id": rid,
                    "userId": user_id,
                    "musicMasterId": mid,
                    "stellaReleased": unlock_difficulties,
                    "vocalVersion": 0,
                    "olivierReleaseStatus": target_olivier,
                    "isPossession": true
                }),
            ));
            added += 1;
        }
    }

    let mut videos_added = 0usize;
    if unlock_videos {
        let mv_master = masterdata.get_table("MusicVideoMaster").await;
        if !mv_master.is_empty() {
            let existing_mvs = db.get_user_objects(user_id, "MusicVideo")?;
            let owned_mvs: HashSet<i64> = existing_mvs
                .iter()
                .filter_map(|r| {
                    r.get("musicVideoMasterId")
                        .or_else(|| r.get("music_video_master_id"))
                        .and_then(|v| v.as_i64())
                })
                .collect();
            let mut next_mv_id = existing_mvs
                .iter()
                .filter_map(|r| r.get("id").and_then(|v| v.as_i64()))
                .max()
                .unwrap_or(0)
                + 1;
            for mv in &mv_master {
                let mvid = mv.get("id").and_then(|v| v.as_i64()).unwrap_or(0);
                if mvid > 0 && !owned_mvs.contains(&mvid) {
                    batch.push((
                        "MusicVideo".to_string(),
                        next_mv_id,
                        json!({
                            "id": next_mv_id,
                            "userId": user_id,
                            "musicVideoMasterId": mvid
                        }),
                    ));
                    next_mv_id += 1;
                    videos_added += 1;
                }
            }
        }
    }

    if !batch.is_empty() {
        db.upsert_user_objects_batch(user_id, &batch)?;
    }

    Ok(UnlockAllMusicReport {
        added,
        updated,
        total_music: target_ids.len(),
        videos_added,
        source,
    })
}

pub fn ensure_music_bookmarked(db: &Db, uid: i64, music_id: i64) -> Result<()> {
    if music_id <= 0 {
        return Ok(());
    }
    let bookmarks = db.get_user_objects(uid, "MusicBookmark").unwrap_or_default();
    if let Some(mut existing) = bookmarks.into_iter().find(|b| {
        b.get("musicMasterId")
            .or_else(|| b.get("music_master_id"))
            .and_then(|v| v.as_i64())
            == Some(music_id)
    }) {
        let rid = existing.get("id").and_then(|v| v.as_i64()).unwrap_or(1);
        let old_flag = existing
            .get("musicBookmarkFlag")
            .or_else(|| existing.get("music_bookmark_flag"))
            .and_then(|v| v.as_i64())
            .unwrap_or(0);
        let new_flag = old_flag | 1;
        if let Some(m) = existing.as_object_mut() {
            m.insert("musicBookmarkFlag".to_string(), json!(new_flag));
        }
        db.upsert_user_object(uid, "MusicBookmark", rid, &existing)?;
    } else {
        let rid = db.next_user_object_id(uid, "MusicBookmark")?;
        db.upsert_user_object(
            uid,
            "MusicBookmark",
            rid,
            &json!({
                "id": rid,
                "userId": uid,
                "musicMasterId": music_id,
                "musicBookmarkFlag": 1
            }),
        )?;
    }
    Ok(())
}

pub fn remove_music_bookmark_bit1(db: &Db, uid: i64, music_id: i64) -> Result<()> {
    if music_id <= 0 {
        return Ok(());
    }
    let bookmarks = db.get_user_objects(uid, "MusicBookmark").unwrap_or_default();
    if let Some(mut existing) = bookmarks.into_iter().find(|b| {
        b.get("musicMasterId")
            .or_else(|| b.get("music_master_id"))
            .and_then(|v| v.as_i64())
            == Some(music_id)
    }) {
        let rid = existing.get("id").and_then(|v| v.as_i64()).unwrap_or(0);
        if rid <= 0 {
            return Ok(());
        }
        let old_flag = existing
            .get("musicBookmarkFlag")
            .or_else(|| existing.get("music_bookmark_flag"))
            .and_then(|v| v.as_i64())
            .unwrap_or(1);
        let new_flag = old_flag & !1;
        if new_flag == 0 {
            let _ = db.delete_user_object(uid, "MusicBookmark", rid)?;
        } else {
            if let Some(m) = existing.as_object_mut() {
                m.insert("musicBookmarkFlag".to_string(), json!(new_flag));
            }
            db.upsert_user_object(uid, "MusicBookmark", rid, &existing)?;
        }
    }
    Ok(())
}

pub fn send_inbox_mail(
    db: &Db,
    user_id: i64,
    items: &[(i64, i64, i64)],
    title: Option<&str>,
    description: Option<&str>,
    expire_days: i64,
) -> Result<Vec<JsonValue>> {
    let existing = db.get_user_objects(user_id, "Inbox")?;
    let mut next_id = existing
        .iter()
        .filter_map(|r| r.get("id").and_then(|v| v.as_i64()))
        .max()
        .unwrap_or(500_000_000)
        .max(500_000_000)
        + 1;
    let now = now_micros();
    let is_limited = expire_days > 0;
    let limit_at = if is_limited {
        now + expire_days * 86_400 * MICRO
    } else {
        UNBOUNDED_INBOX_LIMIT_MICROS
    };
    let clean_title = title.map(str::trim).filter(|s| !s.is_empty());
    let clean_desc = description.map(str::trim).filter(|s| !s.is_empty());

    let mut created = Vec::with_capacity(items.len());
    let mut batch = Vec::with_capacity(items.len());
    for &(thing_type, thing_id, quantity) in items {
        if quantity <= 0 {
            continue;
        }
        let rid = next_id;
        next_id += 1;
        let obj = json!({
            "id": rid,
            "userId": user_id,
            "thingType": thing_type,
            "thingId": thing_id,
            "thingQuantity": quantity,
            "isTimeLimited": is_limited,
            "hasReceived": false,
            "checked": false,
            "title": clean_title,
            "description": clean_desc,
            "sentAt": now,
            "receivedAt": JsonValue::Null,
            "receiveLimitAt": limit_at,
        });
        created.push(obj.clone());
        batch.push(("Inbox".to_string(), rid, obj));
    }
    if !batch.is_empty() {
        db.upsert_user_objects_batch(user_id, &batch)?;
    }
    Ok(created)
}

pub fn is_event_active(ev: &CustomEventRecord) -> bool {
    if !ev.enabled {
        return false;
    }
    let now = Utc::now();
    let start_ok = DateTime::parse_from_rfc3339(&ev.start_date)
        .map(|dt| now >= dt.with_timezone(&Utc))
        .unwrap_or(true);
    let end_ok = DateTime::parse_from_rfc3339(&ev.end_date)
        .map(|dt| now <= dt.with_timezone(&Utc))
        .unwrap_or(true);
    start_ok && end_ok
}

pub fn sync_active_custom_events_for_user(db: &Db, user_id: i64) -> Result<()> {
    let events = db.list_custom_events()?;
    let active: Vec<_> = events.into_iter().filter(is_event_active).collect();
    if active.is_empty() {
        return Ok(());
    }
    let existing = db.get_user_objects(user_id, "Event")?;
    let mut by_eid: HashMap<i64, JsonValue> = HashMap::new();
    for row in existing {
        if let Some(eid) = row.get("eventMasterId").and_then(|v| v.as_i64()) {
            by_eid.insert(eid, row);
        }
    }
    let now = now_micros();
    for ev in active {
        if !by_eid.contains_key(&ev.event_id) {
            let pts = db
                .get_event_progress(ev.event_id, user_id)?
                .map(|p| p.points)
                .unwrap_or(0);
            let row = json!({
                "id": ev.event_id,
                "userId": user_id,
                "eventMasterId": ev.event_id,
                "totalAcquiredPoint": pts,
                "acquiredPointUpdatedDate": now,
                "lastRank": 1,
                "readTips": false,
                "loginDays": 1,
            });
            db.upsert_user_object(user_id, "Event", ev.event_id, &row)?;
        }
    }
    Ok(())
}

pub fn award_custom_event_points(
    db: &Db,
    user_id: i64,
    event_id: i64,
    delta_points: i64,
) -> Result<(i64, usize)> {
    let Some(ev) = db.get_custom_event(event_id)? else {
        return Ok((0, 0));
    };
    let mut prog = db
        .get_event_progress(event_id, user_id)?
        .unwrap_or(CustomEventProgressRecord {
            event_id,
            user_id,
            points: 0,
            claimed_tiers_json: "[]".to_string(),
            updated_at: 0,
        });
    prog.points = (prog.points + delta_points).max(0);
    prog.updated_at = now_micros();

    let mut claimed: Vec<i64> =
        serde_json::from_str(&prog.claimed_tiers_json).unwrap_or_default();
    let tiers: Vec<JsonValue> =
        serde_json::from_str(&ev.point_rewards_json).unwrap_or_default();

    let mut newly_sent = 0usize;
    let mail_title = format!("[活动奖励] {}", ev.name);
    for (idx, tier) in tiers.iter().enumerate() {
        let tier_id = tier
            .get("id")
            .and_then(|v| v.as_i64())
            .unwrap_or((idx + 1) as i64);
        let req_pts = tier
            .get("required_point")
            .and_then(|v| v.as_i64())
            .unwrap_or(0);
        if req_pts > 0 && prog.points >= req_pts && !claimed.contains(&tier_id) {
            let tt = tier.get("thing_type").and_then(|v| v.as_i64()).unwrap_or(13);
            let ti = tier.get("thing_id").and_then(|v| v.as_i64()).unwrap_or(0);
            let tq = tier
                .get("thing_quantity")
                .and_then(|v| v.as_i64())
                .unwrap_or(1);
            let desc = format!("达成活动「{}」积分里程碑 ({req_pts} pt) 奖励！", ev.name);
            let created =
                send_inbox_mail(db, user_id, &[(tt, ti, tq)], Some(&mail_title), Some(&desc), 30)?;
            newly_sent += created.len();
            claimed.push(tier_id);
        }
    }

    prog.claimed_tiers_json = serde_json::to_string(&claimed)?;
    db.upsert_event_progress(&prog)?;

    let mut event_obj = db
        .get_user_object(user_id, "Event", event_id)?
        .unwrap_or_else(|| {
            json!({
                "id": event_id,
                "userId": user_id,
                "eventMasterId": event_id,
                "totalAcquiredPoint": 0,
                "acquiredPointUpdatedDate": prog.updated_at,
                "lastRank": 1,
                "readTips": false,
                "loginDays": 1,
            })
        });
    if let Some(m) = event_obj.as_object_mut() {
        m.insert("totalAcquiredPoint".to_string(), json!(prog.points));
        m.insert(
            "acquiredPointUpdatedDate".to_string(),
            json!(prog.updated_at),
        );
    }
    db.upsert_user_object(user_id, "Event", event_id, &event_obj)?;

    Ok((prog.points, newly_sent))
}

pub fn process_live_custom_events(
    db: &Db,
    user_id: i64,
    music_master_id: i64,
    score: i64,
    stamina_used: i64,
) -> Result<Vec<(i64, i64, usize)>> {
    let events = db.list_custom_events()?;
    let mut results = Vec::new();
    for ev in events {
        if !is_event_active(&ev) {
            continue;
        }
        let featured: Vec<i64> =
            serde_json::from_str(&ev.featured_music_ids_json).unwrap_or_default();
        let base_pts = ((score / 1000).max(50) + stamina_used.max(1) * 20) as f64;
        let featured_mult = if !featured.is_empty() && featured.contains(&music_master_id) {
            1.5
        } else {
            1.0
        };
        let pts = (base_pts * ev.point_multiplier.max(0.1) * featured_mult).round() as i64;
        if let Ok((total_pts, rewards_sent)) =
            award_custom_event_points(db, user_id, ev.event_id, pts.max(1))
        {
            results.push((ev.event_id, total_pts, rewards_sent));
        }
    }
    Ok(results)
}

pub async fn max_stamina_for_rank(masterdata: &MasterDataStore, rank: i64) -> i64 {
    let table = masterdata.get_table("PlayerRankMaster").await;
    for row in table {
        if row.get("rank").and_then(|v| v.as_i64()) == Some(rank) {
            return row.get("max_stamina").and_then(|v| v.as_i64()).unwrap_or(100);
        }
    }
    100
}

pub fn effective_stamina(
    current: i64,
    restored_at: i64,
    max_st: i64,
    recovery_secs: i64,
    now: i64,
) -> i64 {
    if current >= max_st {
        return current;
    }
    let interval = recovery_secs.max(1) * MICRO;
    if now >= restored_at {
        return max_st;
    }
    let missing = (restored_at - now + interval - 1) / interval;
    (max_st - missing).max(0)
}

pub fn calc_restored_at(current: i64, max_st: i64, recovery_secs: i64, now: i64) -> i64 {
    if current >= max_st {
        return now;
    }
    now + (max_st - current) * recovery_secs.max(1) * MICRO
}

pub async fn adjust_stamina(
    db: &Db,
    masterdata: &MasterDataStore,
    cfg: &AppConfig,
    user_id: i64,
    delta: i64,
    allow_overflow: bool,
) -> Result<bool> {
    let Some(mut user) = db.get_user_object(user_id, "User", user_id)? else {
        return Ok(false);
    };
    let rank = user
        .get("playerRank")
        .and_then(|v| v.as_i64())
        .unwrap_or(1);
    let max_st = max_stamina_for_rank(masterdata, rank).await;
    let cur = user
        .get("currentStamina")
        .and_then(|v| v.as_i64())
        .unwrap_or(max_st);
    let restored_at = user
        .get("maxStaminaRestoredAt")
        .and_then(|v| v.as_i64())
        .unwrap_or(0);
    let now = now_micros();
    let eff = effective_stamina(cur, restored_at, max_st, cfg.stamina_recovery_seconds, now);
    let next = eff + delta;
    if next < 0 {
        return Ok(false);
    }
    let clamped = if !allow_overflow && delta > 0 {
        next.min(max_st)
    } else {
        next
    };
    let next_restored = calc_restored_at(clamped, max_st, cfg.stamina_recovery_seconds, now);
    if let Some(m) = user.as_object_mut() {
        m.insert("currentStamina".to_string(), json!(clamped));
        m.insert("maxStaminaRestoredAt".to_string(), json!(next_restored));
    }
    db.upsert_user_object(user_id, "User", user_id, &user)?;
    Ok(true)
}

pub async fn grant_rank_xp(
    db: &Db,
    masterdata: &MasterDataStore,
    cfg: &AppConfig,
    user_id: i64,
    xp: i64,
) -> Result<(i64, i64, i64, i64)> {
    let Some(mut user) = db.get_user_object(user_id, "User", user_id)? else {
        return Ok((1, 1, 0, 0));
    };
    let mut rank = user
        .get("playerRank")
        .and_then(|v| v.as_i64())
        .unwrap_or(1);
    let mut pts = user
        .get("currentRankPoint")
        .and_then(|v| v.as_i64())
        .unwrap_or(0)
        + xp.max(0);
    let before_rank = rank;
    let before_pts = user
        .get("currentRankPoint")
        .and_then(|v| v.as_i64())
        .unwrap_or(0);

    let ranks = masterdata.get_table("PlayerRankMaster").await;
    let mut rank_cap = user
        .get("playerRankLimit")
        .and_then(|v| v.as_i64())
        .unwrap_or(999);
    if rank_cap <= 0 {
        rank_cap = 999;
    }

    let mut gained_stamina = 0i64;
    while rank < rank_cap {
        let req = ranks
            .iter()
            .find(|r| r.get("rank").and_then(|v| v.as_i64()) == Some(rank))
            .and_then(|r| r.get("required_exp").and_then(|v| v.as_i64()))
            .unwrap_or(0);
        if req <= 0 || pts < req {
            break;
        }
        pts -= req;
        rank += 1;
        gained_stamina += max_stamina_for_rank(masterdata, rank).await;
    }

    if let Some(m) = user.as_object_mut() {
        m.insert("playerRank".to_string(), json!(rank));
        m.insert("currentRankPoint".to_string(), json!(pts));
    }
    db.upsert_user_object(user_id, "User", user_id, &user)?;
    if gained_stamina > 0 {
        let _ = adjust_stamina(db, masterdata, cfg, user_id, gained_stamina, true).await;
    }
    Ok((before_rank, rank, before_pts, pts))
}

fn grant_simple_possession(
    db: &Db,
    user_id: i64,
    type_name: &str,
    master_col: &str,
    thing_id: i64,
    updated_types: &mut HashSet<String>,
) -> Result<()> {
    let existing = db.get_user_objects(user_id, type_name)?;
    if existing
        .iter()
        .any(|r| r.get(master_col).and_then(|v| v.as_i64()) == Some(thing_id))
    {
        return Ok(());
    }
    let rid = db.next_user_object_id(user_id, type_name)?;
    let mut obj = json!({
        "id": rid,
        "userId": user_id,
    });
    if let Some(m) = obj.as_object_mut() {
        m.insert(master_col.to_string(), json!(thing_id));
        if type_name == "Trophy" {
            m.insert("trophyGroupMasterId".to_string(), json!(0));
            m.insert("currentOrder".to_string(), json!(1));
        }
    }
    db.upsert_user_object(user_id, type_name, rid, &obj)?;
    updated_types.insert(type_name.to_string());
    Ok(())
}

fn grant_collection_item(
    db: &Db,
    user_id: i64,
    type_name: &str,
    array_col: &str,
    thing_id: i64,
    updated_types: &mut HashSet<String>,
) -> Result<()> {
    let mut row = db
        .get_user_object(user_id, type_name, user_id)?
        .or_else(|| db.get_user_objects(user_id, type_name).ok()?.into_iter().next())
        .unwrap_or_else(|| {
            let mut base = json!({
                "id": user_id,
                "userId": user_id,
            });
            if type_name == "Stamp" {
                base.as_object_mut()
                    .unwrap()
                    .insert("favoriteStampMasterIds".to_string(), json!([]));
            }
            base
        });
    let rid = row.get("id").and_then(|v| v.as_i64()).unwrap_or(user_id);
    if let Some(m) = row.as_object_mut() {
        let arr = m
            .entry(array_col.to_string())
            .or_insert_with(|| json!([]))
            .as_array_mut();
        if let Some(list) = arr {
            if !list.iter().any(|v| v.as_i64() == Some(thing_id)) {
                list.push(json!(thing_id));
            }
        }
        m.insert("userId".to_string(), json!(user_id));
        m.entry("id".to_string()).or_insert_with(|| json!(rid));
    }
    db.upsert_user_object(user_id, type_name, rid, &row)?;
    updated_types.insert(type_name.to_string());
    Ok(())
}

/// Grant items/currencies/characters/posters/musics etc. Returns ReceivedThing wire array.
pub async fn grant_things(
    db: &Db,
    masterdata: &MasterDataStore,
    user_id: i64,
    things: &[(i64, i64, i64)], // (thing_type, thing_id, quantity)
) -> Result<(Vec<MpValue>, HashSet<String>)> {
    let mut updated_types = HashSet::new();
    let mut received = Vec::new();
    let schema = Schema::get();

    for &(thing_type, thing_id, qty) in things {
        if qty <= 0 {
            continue;
        }
        match thing_type {
            // Item = 1
            1 => {
                let items = db.get_user_objects(user_id, "Item")?;
                if let Some(mut existing) = items
                    .into_iter()
                    .find(|i| i.get("itemMasterId").and_then(|v| v.as_i64()) == Some(thing_id))
                {
                    let rid = existing.get("id").and_then(|v| v.as_i64()).unwrap_or(1);
                    let cur = existing.get("stock").and_then(|v| v.as_i64()).unwrap_or(0);
                    existing
                        .as_object_mut()
                        .unwrap()
                        .insert("stock".to_string(), json!(cur + qty));
                    db.upsert_user_object(user_id, "Item", rid, &existing)?;
                } else {
                    let rid = db.next_user_object_id(user_id, "Item")?;
                    db.upsert_user_object(
                        user_id,
                        "Item",
                        rid,
                        &json!({
                            "id": rid,
                            "userId": user_id,
                            "itemMasterId": thing_id,
                            "stock": qty
                        }),
                    )?;
                }
                updated_types.insert("Item".to_string());
            }
            // Character = 2
            2 => {
                for _ in 0..qty.max(1) {
                    let chars = db.get_user_objects(user_id, "Character")?;
                    let exists = chars.iter().any(|c| {
                        c.get("characterMasterId").and_then(|v| v.as_i64()) == Some(thing_id)
                    });
                    if exists {
                        let _ = grant_duplicate_piece(
                            db,
                            masterdata,
                            user_id,
                            thing_id,
                            &mut updated_types,
                        )
                        .await;
                    } else {
                        let cm_table = masterdata.get_table("CharacterMaster").await;
                        let cm_row = cm_table
                            .iter()
                            .find(|c| c.get("id").and_then(|v| v.as_i64()) == Some(thing_id));
                        let base_id = cm_row
                            .and_then(|c| c.get("character_base_master_id").and_then(|v| v.as_i64()))
                            .unwrap_or(thing_id / 1000);
                        let bases = db.get_user_objects(user_id, "CharacterBase")?;
                        let base_row_id = if let Some(existing_base) = bases.iter().find(|b| {
                            b.get("characterBaseMasterId").and_then(|v| v.as_i64()) == Some(base_id)
                        }) {
                            existing_base.get("id").and_then(|v| v.as_i64()).unwrap_or(1)
                        } else {
                            let bid = db.next_user_object_id(user_id, "CharacterBase")?;
                            db.upsert_user_object(
                                user_id,
                                "CharacterBase",
                                bid,
                                &json!({
                                    "id": bid,
                                    "userId": user_id,
                                    "characterBaseMasterId": base_id,
                                    "costumeMasterId": 0,
                                    "keyMissionLevel": 0,
                                    "portalCharacterId": thing_id,
                                    "portalDisplayAwakeningStatus": false,
                                    "starRank": 0,
                                    "totalStarPoint": 0
                                }),
                            )?;
                            updated_types.insert("CharacterBase".to_string());
                            bid
                        };
                        let cid = db.next_user_object_id(user_id, "Character")?;
                        db.upsert_user_object(
                            user_id,
                            "Character",
                            cid,
                            &json!({
                                "id": cid,
                                "userId": user_id,
                                "characterBaseId": base_row_id,
                                "characterMasterId": thing_id,
                                "level": 1,
                                "currentExperience": 0,
                                "awakeningPhase": 0,
                                "talentStage": 0,
                                "senseLevel": 1,
                                "secondaryCharacterBaseId": JsonValue::Null,
                                "secondarySenseLevel": 0,
                                "releasedEpisodeOrder": 0,
                                "readEpisodeOrder": 0,
                                "displayAwakeningStatus": false,
                                "selectionType": 1,
                                "isFavorite": false
                            }),
                        )?;
                        updated_types.insert("Character".to_string());
                    }
                }
            }
            // Poster = 3
            3 => {
                for _ in 0..qty.max(1) {
                    let rid = db.next_user_object_id(user_id, "Poster")?;
                    db.upsert_user_object(
                        user_id,
                        "Poster",
                        rid,
                        &json!({
                            "id": rid,
                            "userId": user_id,
                            "posterMasterId": thing_id,
                            "level": 1,
                            "breakthroughPhase": 0,
                            "isFavorite": false,
                            "releasedPosterStory": 0,
                            "useAlternativeImage": false,
                            "acquiredAt": now_micros()
                        }),
                    )?;
                }
                updated_types.insert("Poster".to_string());
            }
            // Accessory = 4
            4 => {
                for _ in 0..qty.max(1) {
                    let rid = db.next_user_object_id(user_id, "Accessory")?;
                    db.upsert_user_object(
                        user_id,
                        "Accessory",
                        rid,
                        &json!({
                            "id": rid,
                            "userId": user_id,
                            "accessoryMasterId": thing_id,
                            "level": 1,
                            "locked": false,
                            "accessoryEffects": [],
                            "referenceCounting": 0,
                            "isFavorite": false
                        }),
                    )?;
                }
                updated_types.insert("Accessory".to_string());
            }
            // Costume = 5
            5 => {
                grant_simple_possession(
                    db,
                    user_id,
                    "Costume",
                    "costumeMasterId",
                    thing_id,
                    &mut updated_types,
                )?;
            }
            // Trophy = 6
            6 => {
                grant_simple_possession(
                    db,
                    user_id,
                    "Trophy",
                    "trophyMasterId",
                    thing_id,
                    &mut updated_types,
                )?;
            }
            // Stamp = 7
            7 => {
                grant_collection_item(
                    db,
                    user_id,
                    "Stamp",
                    "stampMasterIds",
                    thing_id,
                    &mut updated_types,
                )?;
            }
            // Nameplate = 8
            8 => {
                grant_simple_possession(
                    db,
                    user_id,
                    "Nameplate",
                    "namePlateMasterId",
                    thing_id,
                    &mut updated_types,
                )?;
            }
            // NameColor = 9
            9 => {
                grant_collection_item(
                    db,
                    user_id,
                    "NameColor",
                    "nameColorMasterIds",
                    thing_id,
                    &mut updated_types,
                )?;
            }
            // Bomb = 10
            10 => {
                grant_collection_item(
                    db,
                    user_id,
                    "Bomb",
                    "bombMasterIds",
                    thing_id,
                    &mut updated_types,
                )?;
            }
            // Note = 11
            11 => {
                grant_collection_item(
                    db,
                    user_id,
                    "Note",
                    "noteMasterIds",
                    thing_id,
                    &mut updated_types,
                )?;
            }
            // Coin = 12
            12 => {
                let mut cur = db
                    .get_user_object(user_id, "Currency", user_id)?
                    .unwrap_or_else(|| json!({ "id": user_id, "userId": user_id, "coin": 0, "freeJewel": 0, "paidJewel": 0 }));
                let prev = cur.get("coin").and_then(|v| v.as_i64()).unwrap_or(0);
                let next_val = prev + qty;
                cur.as_object_mut()
                    .unwrap()
                    .insert("coin".to_string(), json!(next_val));
                db.upsert_user_object(user_id, "Currency", user_id, &cur)?;
                if let Some(mut user) = db.get_user_object(user_id, "User", user_id)? {
                    if let Some(m) = user.as_object_mut() {
                        m.insert("coin".to_string(), json!(next_val));
                    }
                    db.upsert_user_object(user_id, "User", user_id, &user)?;
                    updated_types.insert("User".to_string());
                }
                updated_types.insert("Currency".to_string());
            }
            // Jewel = 13
            13 => {
                let mut cur = db
                    .get_user_object(user_id, "Currency", user_id)?
                    .unwrap_or_else(|| json!({ "id": user_id, "userId": user_id, "coin": 0, "freeJewel": 0, "paidJewel": 0 }));
                let prev = cur.get("freeJewel").and_then(|v| v.as_i64()).unwrap_or(0);
                let next_val = prev + qty;
                cur.as_object_mut()
                    .unwrap()
                    .insert("freeJewel".to_string(), json!(next_val));
                db.upsert_user_object(user_id, "Currency", user_id, &cur)?;
                if let Some(mut user) = db.get_user_object(user_id, "User", user_id)? {
                    if let Some(m) = user.as_object_mut() {
                        m.insert("freeJewel".to_string(), json!(next_val));
                    }
                    db.upsert_user_object(user_id, "User", user_id, &user)?;
                    updated_types.insert("User".to_string());
                }
                updated_types.insert("Currency".to_string());
            }
            // Music = 14
            14 => {
                let musics = db.get_user_objects(user_id, "Music")?;
                if let Some(mut existing) = musics
                    .into_iter()
                    .find(|m| m.get("musicMasterId").and_then(|v| v.as_i64()) == Some(thing_id))
                {
                    if !existing
                        .get("isPossession")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false)
                    {
                        let rid = existing.get("id").and_then(|v| v.as_i64()).unwrap_or(1);
                        existing
                            .as_object_mut()
                            .unwrap()
                            .insert("isPossession".to_string(), json!(true));
                        db.upsert_user_object(user_id, "Music", rid, &existing)?;
                        updated_types.insert("Music".to_string());
                    }
                } else {
                    let rid = db.next_user_object_id(user_id, "Music")?;
                    db.upsert_user_object(
                        user_id,
                        "Music",
                        rid,
                        &json!({
                            "id": rid,
                            "userId": user_id,
                            "musicMasterId": thing_id,
                            "stellaReleased": false,
                            "vocalVersion": 0,
                            "olivierReleaseStatus": 0,
                            "isPossession": true
                        }),
                    )?;
                    updated_types.insert("Music".to_string());
                }
            }
            // Stamina = 15
            15 => {
                if let Some(mut user) = db.get_user_object(user_id, "User", user_id)? {
                    let rank = user
                        .get("playerRank")
                        .and_then(|v| v.as_i64())
                        .unwrap_or(1);
                    let max_st = max_stamina_for_rank(masterdata, rank).await;
                    let cur = user
                        .get("currentStamina")
                        .and_then(|v| v.as_i64())
                        .unwrap_or(max_st);
                    let restored_at = user
                        .get("maxStaminaRestoredAt")
                        .and_then(|v| v.as_i64())
                        .unwrap_or(0);
                    let now = now_micros();
                    let eff = effective_stamina(cur, restored_at, max_st, 300, now);
                    let next = eff + qty;
                    let next_restored = calc_restored_at(next, max_st, 300, now);
                    if let Some(m) = user.as_object_mut() {
                        m.insert("currentStamina".to_string(), json!(next));
                        m.insert("maxStaminaRestoredAt".to_string(), json!(next_restored));
                    }
                    db.upsert_user_object(user_id, "User", user_id, &user)?;
                    updated_types.insert("User".to_string());
                }
            }
            // Decoration = 16
            16 => {
                grant_simple_possession(
                    db,
                    user_id,
                    "Decoration",
                    "decorationMasterId",
                    thing_id,
                    &mut updated_types,
                )?;
            }
            // AlbumTheme = 17
            17 => {
                grant_simple_possession(
                    db,
                    user_id,
                    "AlbumTheme",
                    "albumThemeMasterId",
                    thing_id,
                    &mut updated_types,
                )?;
            }
            // NameBaseColor = 18
            18 => {
                grant_collection_item(
                    db,
                    user_id,
                    "NameBaseColor",
                    "nameBaseColorMasterIds",
                    thing_id,
                    &mut updated_types,
                )?;
            }
            // IconFrame = 19
            19 => {
                grant_collection_item(
                    db,
                    user_id,
                    "IconFrame",
                    "iconFrameMasterIds",
                    thing_id,
                    &mut updated_types,
                )?;
            }
            // HomeSkin = 20
            20 => {
                grant_collection_item(
                    db,
                    user_id,
                    "HomeSkin",
                    "homeSkinMasterIds",
                    thing_id,
                    &mut updated_types,
                )?;
            }
            _ => {}
        }

        let rt = to_wire_model(
            "ReceivedThing",
            &json!({
                "type": thing_type,
                "id_": if matches!(thing_type, 12 | 13 | 15) && thing_id == 0 {
                    JsonValue::Null
                } else {
                    json!(thing_id)
                },
                "quantity": qty,
                "original_type": JsonValue::Null,
                "original_id": JsonValue::Null,
                "after_phase": JsonValue::Null,
                "sent_inbox": false
            }),
            schema,
        );
        received.push(rt);
    }

    Ok((received, updated_types))
}

async fn grant_duplicate_piece(
    db: &Db,
    masterdata: &MasterDataStore,
    user_id: i64,
    char_master_id: i64,
    updated_types: &mut HashSet<String>,
) -> Result<()> {
    let pieces = masterdata.get_table("CharacterPieceMaster").await;
    let piece_id = pieces
        .iter()
        .find(|p| p.get("character_master_id").and_then(|v| v.as_i64()) == Some(char_master_id))
        .and_then(|p| p.get("item_master_id").and_then(|v| v.as_i64()))
        .unwrap_or(110001);
    let items = db.get_user_objects(user_id, "Item")?;
    if let Some(mut existing) = items
        .into_iter()
        .find(|i| i.get("itemMasterId").and_then(|v| v.as_i64()) == Some(piece_id))
    {
        let rid = existing.get("id").and_then(|v| v.as_i64()).unwrap_or(1);
        let cur = existing.get("stock").and_then(|v| v.as_i64()).unwrap_or(0);
        existing
            .as_object_mut()
            .unwrap()
            .insert("stock".to_string(), json!(cur + 10));
        db.upsert_user_object(user_id, "Item", rid, &existing)?;
    } else {
        let rid = db.next_user_object_id(user_id, "Item")?;
        db.upsert_user_object(
            user_id,
            "Item",
            rid,
            &json!({
                "id": rid,
                "userId": user_id,
                "itemMasterId": piece_id,
                "stock": 10
            }),
        )?;
    }
    updated_types.insert("Item".to_string());
    Ok(())
}

pub fn pay_item(db: &Db, user_id: i64, item_master_id: i64, amount: i64) -> Result<bool> {
    if amount <= 0 {
        return Ok(true);
    }
    let items = db.get_user_objects(user_id, "Item")?;
    let Some(mut item) = items
        .into_iter()
        .find(|i| i.get("itemMasterId").and_then(|v| v.as_i64()) == Some(item_master_id))
    else {
        return Ok(false);
    };
    let cur = item.get("stock").and_then(|v| v.as_i64()).unwrap_or(0);
    if cur < amount {
        return Ok(false);
    }
    let rid = item.get("id").and_then(|v| v.as_i64()).unwrap_or(1);
    item.as_object_mut()
        .unwrap()
        .insert("stock".to_string(), json!(cur - amount));
    db.upsert_user_object(user_id, "Item", rid, &item)?;
    Ok(true)
}

pub fn pay_coin(db: &Db, user_id: i64, amount: i64) -> Result<bool> {
    if amount <= 0 {
        return Ok(true);
    }
    let Some(mut cur) = db.get_user_object(user_id, "Currency", user_id)? else {
        return Ok(false);
    };
    let coin = cur.get("coin").and_then(|v| v.as_i64()).unwrap_or(0);
    if coin < amount {
        return Ok(false);
    }
    cur.as_object_mut()
        .unwrap()
        .insert("coin".to_string(), json!(coin - amount));
    db.upsert_user_object(user_id, "Currency", user_id, &cur)?;
    Ok(true)
}

pub fn pay_jewel(db: &Db, user_id: i64, amount: i64) -> Result<bool> {
    if amount <= 0 {
        return Ok(true);
    }
    let Some(mut cur) = db.get_user_object(user_id, "Currency", user_id)? else {
        return Ok(false);
    };
    let free = cur.get("freeJewel").and_then(|v| v.as_i64()).unwrap_or(0);
    let paid = cur.get("paidJewel").and_then(|v| v.as_i64()).unwrap_or(0);
    if free + paid < amount {
        return Ok(false);
    }
    let use_free = free.min(amount);
    let use_paid = amount - use_free;
    let m = cur.as_object_mut().unwrap();
    m.insert("freeJewel".to_string(), json!(free - use_free));
    m.insert("paidJewel".to_string(), json!(paid - use_paid));
    db.upsert_user_object(user_id, "Currency", user_id, &cur)?;
    Ok(true)
}

// ---- Live scoring & hash verification (exact port of helpers/score.py & helpers/live_result.py) ----

fn chain_ok(blocks: &[JsonValue], fields: &[&str]) -> bool {
    let mut running: i64 = 0;
    for b in blocks {
        for f in fields {
            running += b.get(*f).and_then(|v| v.as_i64()).unwrap_or(0);
        }
        let h = b.get("hash").and_then(|v| v.as_i64()).unwrap_or(-1);
        if h != running {
            return false;
        }
    }
    true
}

pub fn verify_score_blocks(payload: &JsonValue) -> bool {
    let base = payload
        .get("base_score_blocks")
        .and_then(|v| v.as_array())
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let sense = payload
        .get("sense_score_blocks")
        .and_then(|v| v.as_array())
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let star_act = payload
        .get("star_act_score_blocks")
        .and_then(|v| v.as_array())
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let multi = payload
        .get("multi_live_additional_score_blocks")
        .and_then(|v| v.as_array())
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    chain_ok(base, &["score", "life", "note_id", "timing_type", "combo"])
        && chain_ok(
            sense,
            &["score", "life", "time_event_second", "sense_id", "combo"],
        )
        && chain_ok(star_act, &["score", "life", "time_event_second", "combo"])
        && chain_ok(multi, &["score", "life", "time_event_second", "combo"])
}

pub fn play_totals(payload: &JsonValue) -> (i64, bool, i32) {
    let mut score = 0i64;
    for key in [
        "base_score_blocks",
        "sense_score_blocks",
        "star_act_score_blocks",
        "multi_live_additional_score_blocks",
    ] {
        if let Some(arr) = payload.get(key).and_then(|v| v.as_array()) {
            for b in arr {
                score += b.get("score").and_then(|v| v.as_i64()).unwrap_or(0);
            }
        }
    }
    let base = payload
        .get("base_score_blocks")
        .and_then(|v| v.as_array())
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let cleared = base
        .last()
        .and_then(|b| b.get("life").and_then(|v| v.as_i64()))
        .unwrap_or(0)
        > 0;
    let max_combo = base
        .iter()
        .filter_map(|b| b.get("combo").and_then(|v| v.as_i64()))
        .max()
        .unwrap_or(0) as i32;
    (score, cleared, max_combo)
}

pub fn achievement_rate(base_blocks: &[JsonValue]) -> f64 {
    if base_blocks.is_empty() {
        return 0.0;
    }
    let sum: f64 = base_blocks
        .iter()
        .map(|b| {
            match b.get("timing_type").and_then(|v| v.as_i64()).unwrap_or(0) {
                3 => 50.0,  // GOOD
                4 => 80.0,  // GREAT
                5 => 100.0, // PERFECT
                6 => 101.0, // PERFECT_STAR
                _ => 0.0,
            }
        })
        .sum();
    sum / base_blocks.len() as f64
}

pub fn rate_grade(rate: f64) -> i64 {
    if rate > 101.0 {
        return 0;
    }
    const THRESHOLDS: &[(f64, i64)] = &[
        (100.95, 9), // SSS
        (100.75, 8), // SSPlus
        (100.5, 7),  // SS
        (100.25, 6), // SPlus
        (100.0, 5),  // S
        (98.0, 4),   // APlus
        (95.0, 3),   // A
        (90.0, 2),   // B
        (80.0, 1),   // C
    ];
    for &(t, g) in THRESHOLDS {
        if rate >= t {
            return g;
        }
    }
    0
}

pub fn clear_lamp(is_cleared: bool, base_blocks: &[JsonValue]) -> i64 {
    if !is_cleared {
        return 0;
    }
    let mut broken = false;
    let mut imperfect = false;
    let mut prev_combo = 0i64;
    for b in base_blocks {
        let timing = b.get("timing_type").and_then(|v| v.as_i64()).unwrap_or(0);
        let combo = b.get("combo").and_then(|v| v.as_i64()).unwrap_or(0);
        if timing < 3 || combo < prev_combo {
            broken = true;
        }
        if timing < 5 {
            imperfect = true;
        }
        prev_combo = combo;
    }
    if broken {
        1 // Clear
    } else if imperfect {
        2 // FullCombo
    } else {
        6 // AllPerfect
    }
}

pub fn non_perfect_star_count(base_blocks: &[JsonValue]) -> usize {
    base_blocks
        .iter()
        .filter(|b| b.get("timing_type").and_then(|v| v.as_i64()).unwrap_or(0) != 6)
        .count()
}

pub fn live_rate_for_level(level: i64, rate: f64) -> f64 {
    const ADJUSTMENTS: &[(f64, f64)] = &[
        (101.00, 6.05),
        (100.95, 6.00),
        (100.75, 4.50),
        (100.50, 3.00),
        (100.25, 2.25),
        (100.00, 1.50),
        (99.00, 0.75),
        (98.00, 0.00),
        (97.50, -1.00),
    ];
    let adj = if rate >= ADJUSTMENTS[0].0 {
        ADJUSTMENTS[0].1
    } else if rate <= ADJUSTMENTS[ADJUSTMENTS.len() - 1].0 {
        ADJUSTMENTS[ADJUSTMENTS.len() - 1].1
    } else {
        let mut found = ADJUSTMENTS[ADJUSTMENTS.len() - 1].1;
        for w in ADJUSTMENTS.windows(2) {
            let (hi_r, hi_a) = w[0];
            let (lo_r, lo_a) = w[1];
            if lo_r <= rate && rate <= hi_r {
                found = lo_a + (rate - lo_r) / (hi_r - lo_r) * (hi_a - lo_a);
                break;
            }
        }
        found
    };
    ((level as f64 + adj) * 100.0).floor() / 100.0
}

fn rated_chart<'a>(
    live_master: &'a [JsonValue],
    music_master: &[JsonValue],
    live_master_id: i64,
) -> Option<&'a JsonValue> {
    let lm = live_master
        .iter()
        .find(|r| r.get("id").and_then(|v| v.as_i64()) == Some(live_master_id))?;
    let diff = lm.get("difficulty").and_then(|v| v.as_i64()).unwrap_or(0);
    if diff > 4 {
        return None;
    }
    let music_id = lm
        .get("music_master_id")
        .and_then(|v| v.as_i64())
        .unwrap_or(0);
    if let Some(mm) = music_master
        .iter()
        .find(|m| m.get("id").and_then(|v| v.as_i64()) == Some(music_id))
    {
        if mm
            .get("is_long_version")
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
        {
            return None;
        }
    }
    Some(lm)
}

pub fn chart_live_rate(
    live_master: &[JsonValue],
    music_master: &[JsonValue],
    live_master_id: i64,
    rate: f64,
) -> Option<f64> {
    let lm = rated_chart(live_master, music_master, live_master_id)?;
    let level = lm.get("level").and_then(|v| v.as_i64()).unwrap_or(0);
    Some(live_rate_for_level(level, rate))
}

pub fn chart_live_rate_result(
    live_master: &[JsonValue],
    music_master: &[JsonValue],
    live_master_id: i64,
    this_rate: f64,
    prev_rate: f64,
) -> (f64, f64) {
    let Some(this_lr) = chart_live_rate(live_master, music_master, live_master_id, this_rate) else {
        return (0.0, 0.0);
    };
    let best_ever = if prev_rate > 0.0 {
        chart_live_rate(live_master, music_master, live_master_id, prev_rate).unwrap_or(0.0)
    } else {
        0.0
    };
    (best_ever, this_lr)
}

pub fn total_of_live_rates<I: IntoIterator<Item = f64>>(rates: I) -> f64 {
    let mut vals: Vec<f64> = rates.into_iter().filter(|r| *r > 0.0).collect();
    vals.sort_by(|a, b| b.total_cmp(a));
    let sum: f64 = vals.into_iter().take(30).sum();
    (sum * 100.0).round() / 100.0
}

pub fn olivier_sp_rate_points(
    live_master: &[JsonValue],
    live_master_id: i64,
    rate: f64,
    clear_lamp: i64,
    loss_count: usize,
) -> Option<i64> {
    const SP_RATE_BASE: &[(f64, [i64; 10])] = &[
        (100.95, [60, 70, 80, 90, 100, 110, 120, 130, 140, 150]),
        (100.90, [59, 69, 79, 89, 99, 109, 118, 128, 138, 148]),
        (100.85, [58, 68, 78, 88, 98, 108, 116, 126, 136, 146]),
        (100.80, [57, 67, 77, 87, 97, 106, 114, 124, 134, 144]),
        (100.75, [56, 66, 76, 86, 96, 104, 112, 122, 132, 142]),
        (100.70, [55, 65, 75, 85, 94, 102, 110, 120, 130, 140]),
        (100.60, [54, 64, 74, 84, 92, 100, 108, 118, 128, 138]),
        (100.50, [53, 63, 73, 82, 90, 98, 106, 116, 126, 135]),
        (100.40, [52, 62, 72, 80, 88, 96, 104, 114, 124, 132]),
        (100.30, [51, 61, 70, 78, 86, 94, 102, 112, 121, 129]),
        (100.20, [50, 60, 68, 76, 84, 92, 100, 110, 118, 126]),
        (100.10, [49, 58, 66, 74, 82, 90, 98, 107, 115, 123]),
        (100.00, [48, 56, 64, 72, 80, 88, 96, 104, 112, 120]),
        (99.00, [43, 50, 57, 64, 71, 78, 85, 92, 99, 106]),
        (98.00, [41, 48, 55, 62, 68, 75, 82, 89, 96, 102]),
        (97.00, [36, 42, 48, 54, 59, 65, 71, 77, 83, 88]),
        (96.00, [34, 40, 46, 52, 56, 62, 68, 74, 80, 84]),
        (95.00, [32, 38, 44, 50, 53, 59, 65, 71, 77, 81]),
        (94.00, [27, 32, 37, 42, 44, 49, 54, 59, 64, 67]),
        (93.00, [25, 30, 35, 40, 42, 46, 51, 56, 61, 64]),
        (92.00, [23, 28, 33, 38, 40, 43, 48, 53, 58, 61]),
        (91.00, [21, 26, 31, 36, 38, 40, 45, 50, 55, 58]),
        (90.00, [19, 24, 29, 34, 36, 38, 42, 47, 52, 55]),
        (89.00, [14, 18, 22, 26, 27, 28, 31, 35, 39, 41]),
        (80.00, [5, 6, 7, 8, 9, 10, 11, 12, 13, 14]),
    ];
    const LOSS_THRESHOLDS: &[usize] = &[10, 30, 50, 75, 100];

    let lm = live_master
        .iter()
        .find(|r| r.get("id").and_then(|v| v.as_i64()) == Some(live_master_id))?;
    if lm.get("difficulty").and_then(|v| v.as_i64()) != Some(5) {
        return None;
    }
    let level = lm.get("level").and_then(|v| v.as_i64()).unwrap_or(0);
    let stella_lv = level - 100;
    if !(1..=10).contains(&stella_lv) {
        return None;
    }
    let col = (stella_lv - 1) as usize;
    let base = SP_RATE_BASE
        .iter()
        .find(|(t, _)| rate >= *t)
        .map(|(_, pts)| pts[col])
        .unwrap_or(0);
    let mut bonus = if clear_lamp >= 6 {
        3
    } else if clear_lamp >= 2 {
        2
    } else {
        0
    };
    bonus += LOSS_THRESHOLDS
        .iter()
        .filter(|t| loss_count <= **t)
        .count() as i64;
    Some(base + bonus)
}

pub async fn build_live_unit(
    db: &Db,
    masterdata: &MasterDataStore,
    user_id: i64,
    party_id: i64,
    live_master_id: i64,
) -> Result<(JsonValue, i64)> {
    let parties = db.get_user_objects(user_id, "Party")?;
    let party = parties
        .iter()
        .find(|p| p.get("id").and_then(|v| v.as_i64()) == Some(party_id))
        .or_else(|| parties.first())
        .cloned()
        .unwrap_or_else(|| json!({"id": party_id, "leaderPosition": 1}));

    let pid = party.get("id").and_then(|v| v.as_i64()).unwrap_or(party_id);
    let leader_pos = party
        .get("leaderPosition")
        .and_then(|v| v.as_i64())
        .unwrap_or(1);

    let slots = db.get_user_objects(user_id, "PartySlot")?;
    let chars = db.get_user_objects(user_id, "Character")?;
    let char_bases = db.get_user_objects(user_id, "CharacterBase")?;
    let cm_table = masterdata.get_table("CharacterMaster").await;
    let sense_table = masterdata.get_table("SenseMaster").await;
    let star_act_table = masterdata.get_table("StarActMaster").await;
    let star_cond_table = masterdata.get_table("StarActConditionMaster").await;
    let live_table = masterdata.get_table("LiveMaster").await;

    let mut party_slots: Vec<JsonValue> = slots
        .into_iter()
        .filter(|s| {
            s.get("partyId")
                .or_else(|| s.get("uPartyId"))
                .and_then(|v| v.as_i64())
                == Some(pid)
        })
        .collect();
    party_slots.sort_by_key(|s| s.get("position").and_then(|v| v.as_i64()).unwrap_or(0));

    let mut actors_map = serde_json::Map::new();
    let mut possible_senses = Vec::new();
    let mut star_act = json!({
        "score_factor": 0,
        "actor_id": 0,
        "branch_condition": 0,
        "effect_branches": []
    });
    let mut star_act_light_count = 5i64;
    let mut total_status = 0i64;

    for slot in &party_slots {
        let pos = slot.get("position").and_then(|v| v.as_i64()).unwrap_or(1);
        let u_char_id = slot
            .get("characterId")
            .or_else(|| slot.get("uCharacterId"))
            .and_then(|v| v.as_i64())
            .unwrap_or(0);
        if let Some(ch) = chars
            .iter()
            .find(|c| c.get("id").and_then(|v| v.as_i64()) == Some(u_char_id))
        {
            let cm_id = ch
                .get("characterMasterId")
                .and_then(|v| v.as_i64())
                .unwrap_or(0);
            let cm = cm_table
                .iter()
                .find(|m| m.get("id").and_then(|v| v.as_i64()) == Some(cm_id));
            let u_cb_id = ch
                .get("characterBaseId")
                .and_then(|v| v.as_i64())
                .unwrap_or(0);
            let base_id = char_bases
                .iter()
                .find(|b| b.get("id").and_then(|v| v.as_i64()) == Some(u_cb_id))
                .and_then(|b| b.get("characterBaseMasterId").and_then(|v| v.as_i64()))
                .or_else(|| {
                    cm.and_then(|m| m.get("character_base_master_id").and_then(|v| v.as_i64()))
                })
                .unwrap_or(101);
            let sec_cb_master_id = ch
                .get("secondaryCharacterBaseId")
                .and_then(|v| v.as_i64())
                .and_then(|sec_id| {
                    char_bases
                        .iter()
                        .find(|b| b.get("id").and_then(|v| v.as_i64()) == Some(sec_id))
                        .and_then(|b| b.get("characterBaseMasterId").and_then(|v| v.as_i64()))
                });

            let min_st = cm.and_then(|m| m.get("min_level_status"));
            let lv = ch.get("level").and_then(|v| v.as_i64()).unwrap_or(1);
            let mult = 100 + (lv - 1) * 3;
            let vocal = min_st
                .and_then(|s| s.get("vocal").and_then(|v| v.as_i64()))
                .unwrap_or(500)
                * mult
                / 100;
            let expr = min_st
                .and_then(|s| s.get("expression").and_then(|v| v.as_i64()))
                .unwrap_or(500)
                * mult
                / 100;
            let conc = min_st
                .and_then(|s| s.get("concentration").and_then(|v| v.as_i64()))
                .unwrap_or(500)
                * mult
                / 100;
            let tot = vocal + expr + conc;
            total_status += tot;

            let st = json!({
                "concentration": conc,
                "expression": expr,
                "vocal": vocal,
                "total_status": tot
            });
            actors_map.insert(
                pos.to_string(),
                json!({
                    "id_": u_char_id,
                    "character_base_master_id": base_id,
                    "character_master_id": cm_id,
                    "awakening_phase": ch.get("awakeningPhase").and_then(|v| v.as_i64()).unwrap_or(0),
                    "talent_stage": ch.get("talentStage").and_then(|v| v.as_i64()).unwrap_or(0),
                    "position": pos,
                    "sense_level": ch.get("senseLevel").and_then(|v| v.as_i64()).unwrap_or(1),
                    "base_status": st,
                    "current_status": st,
                    "display_awakening_status": ch.get("displayAwakeningStatus").and_then(|v| v.as_bool()).unwrap_or(false),
                    "secondary_character_base_master_id": sec_cb_master_id.map(JsonValue::from).unwrap_or(JsonValue::Null),
                    "secondary_sense_level": ch.get("secondarySenseLevel").and_then(|v| v.as_i64()).unwrap_or(0),
                    "selection_type": ch.get("selectionType").and_then(|v| v.as_i64()).unwrap_or(1)
                }),
            );

            if let Some(sense_id) = cm.and_then(|m| m.get("sense_master_id").and_then(|v| v.as_i64())) {
                if let Some(sm) = sense_table
                    .iter()
                    .find(|s| s.get("id").and_then(|v| v.as_i64()) == Some(sense_id))
                {
                    let sense_type = sm.get("type").and_then(|v| v.as_i64()).unwrap_or(1);
                    let light_cnt = sm.get("light_count").and_then(|v| v.as_i64()).unwrap_or(1).max(0) as usize;
                    let lights: Vec<i64> = std::iter::repeat_n(sense_type, light_cnt).collect();
                    possible_senses.push(json!({
                        "id_": u_char_id * 100,
                        "actor_id": u_char_id,
                        "cool_time": sm.get("cool_time").and_then(|v| v.as_i64()).unwrap_or(20),
                        "sense_type": sense_type,
                        "acquirable_lights": lights,
                        "pre_sense_effect": [],
                        "sense_effect": {
                            "score_factor": sm.get("acquirable_score_percent").and_then(|v| v.as_i64()).unwrap_or(100),
                            "principal": 0,
                            "branch_condition": sm.get("branch_condition1").and_then(|v| v.as_i64()).unwrap_or(0),
                            "effect_branches": []
                        },
                        "poster_effect": [],
                        "accessory_effect": [],
                        "combination_sense_id": [],
                        "sense_master_id": sense_id,
                        "original_actor_id": u_char_id
                    }));
                }
            }

            if pos == leader_pos {
                if let Some(sa_id) = cm.and_then(|m| m.get("star_act_master_id").and_then(|v| v.as_i64())) {
                    if let Some(sam) = star_act_table
                        .iter()
                        .find(|s| s.get("id").and_then(|v| v.as_i64()) == Some(sa_id))
                    {
                        star_act = json!({
                            "score_factor": sam.get("acquirable_score_percent").and_then(|v| v.as_i64()).unwrap_or(300),
                            "actor_id": u_char_id,
                            "branch_condition": sam.get("branch_condition1").and_then(|v| v.as_i64()).unwrap_or(0),
                            "effect_branches": []
                        });
                        if let Some(cond_id) = sam.get("star_act_condition_master_id").and_then(|v| v.as_i64()) {
                            if let Some(cond) = star_cond_table
                                .iter()
                                .find(|c| c.get("id").and_then(|v| v.as_i64()) == Some(cond_id))
                            {
                                let sum_lights = ["free_light", "support_light", "control_light", "amplification_light", "special_light"]
                                    .iter()
                                    .map(|k| cond.get(k).and_then(|v| v.as_i64()).unwrap_or(0))
                                    .sum::<i64>();
                                if sum_lights > 0 {
                                    star_act_light_count = sum_lights;
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    let mut is_first_olivier = false;
    if let Some(lm) = live_table
        .iter()
        .find(|l| l.get("id").and_then(|v| v.as_i64()) == Some(live_master_id))
    {
        if lm.get("difficulty").and_then(|v| v.as_i64()) == Some(5) {
            if let Some(mm_id) = lm.get("music_master_id").and_then(|v| v.as_i64()) {
                let musics = db.get_user_objects(user_id, "Music").unwrap_or_default();
                is_first_olivier = musics.iter().any(|m| {
                    m.get("musicMasterId").and_then(|v| v.as_i64()) == Some(mm_id)
                        && m.get("olivierReleaseStatus").and_then(|v| v.as_i64()) == Some(2)
                });
            }
        }
    }

    let live_id = rand::thread_rng().gen_range(100_000_000..999_999_999);
    let unit = json!({
        "actors": JsonValue::Object(actors_map),
        "time_events": json!({}),
        "possible_senses": possible_senses,
        "start_effects": [],
        "star_act": star_act,
        "total_status": total_status.max(3000),
        "star_act_sense_light_count": star_act_light_count,
        "max_principal": 0,
        "is_first_play_olivier": is_first_olivier,
        "base_score_percentage": 0,
        "base_score_difficulty_auto_coefficient": 0.95,
        "u_active_live_id": live_id
    });
    Ok((unit, live_id))
}

pub fn lookup_master_by_id(table: &[JsonValue], id: i64) -> Option<&JsonValue> {
    table
        .iter()
        .find(|r| r.get("id").and_then(|v| v.as_i64()) == Some(id))
}

pub fn _unused_placeholder(_map: HashMap<String, i64>) {}
