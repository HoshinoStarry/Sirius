use crate::config::AppConfig;
use crate::db::{AccountRow, Db};
use crate::server::helpers::auth::{
    ensure_takeover_totp_secret, generate_takeover_totp_at,
    has_effective_static_takeover_password, list_user_devices, make_jwt, register_account,
    revoke_all_user_devices, revoke_user_device, seed_default_user_data, TAKEOVER_TOTP_PERIOD_SECS,
};
use crate::server::helpers::password::hash_password;
use crate::server::helpers::game_ops::{
    chart_live_rate, grant_things, now_micros, rate_grade, refresh_daily_limits, send_inbox_mail,
    total_of_live_rates, unlock_all_music_for_user,
};
use crate::server::helpers::user_hash::hash_id;
use crate::server::routes::core_routes::AppState;
use anyhow::Result;
use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64URL, Engine as _};
use chrono::Utc;
use crc32fast::hash as crc32_hash;
use flate2::write::DeflateEncoder;
use flate2::Compression;
use rand::RngCore;
use serde::Deserialize;
use serde_json::{json, Value as JsonValue};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::Write;
use std::path::PathBuf;

pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/_sod/users", get(list_users).post(create_user))
        .route(
            "/_sod/users/unlock-all-music-all",
            post(unlock_all_music_all_users),
        )
        .route("/_sod/users/broadcast-mail", post(broadcast_mail))
        .route("/_sod/users/import", post(import_user))
        .route(
            "/_sod/users/:id",
            get(get_user_detail).patch(patch_user).delete(delete_user),
        )
        .route("/_sod/users/:id/update", post(patch_user))
        .route("/_sod/users/:id/quick-action", post(quick_action))
        .route(
            "/_sod/users/:id/unlock-all-music",
            post(unlock_all_music_user),
        )
        .route("/_sod/users/:id/takeover-code", get(get_user_takeover_code))
        .route(
            "/_sod/users/:id/takeover-password",
            post(post_user_takeover_password),
        )
        .route("/_sod/users/:id/devices", get(get_user_devices_admin))
        .route(
            "/_sod/users/:id/devices/:device_id/revoke",
            post(post_revoke_user_device_admin),
        )
        .route(
            "/_sod/users/:id/devices/revoke-all",
            post(post_revoke_all_user_devices_admin),
        )
        .route("/_sod/users/:id/inbox", get(list_user_inbox))
        .route("/_sod/users/:id/mail", post(send_user_mail))
        .route(
            "/_sod/users/:id/inbox/:inbox_id",
            delete(delete_user_inbox),
        )
        .route(
            "/_sod/users/:id/objects/:type_name",
            get(list_user_objects_admin).post(upsert_user_object_admin),
        )
        .route(
            "/_sod/users/:id/objects/:type_name/:row_id",
            delete(delete_user_object_admin),
        )
        .route("/_sod/users/:id/export", get(export_user_http))
        .route("/_sod/users/:id/export-to-disk", post(export_user_to_disk))
        .route("/_sod/export/all", get(export_all_http))
        .route("/_sod/export/all-to-disk", post(export_all_to_disk))
        .route("/_sod/exports", get(list_exports))
        .route(
            "/_sod/exports/:filename",
            get(download_export_file).delete(delete_export_file),
        )
        .with_state(state)
}

pub fn build_zip_archive(entries: &[(&str, &[u8])]) -> Result<Vec<u8>> {
    struct CdRecord {
        name: Vec<u8>,
        crc: u32,
        comp_size: u32,
        uncomp_size: u32,
        lh_offset: u32,
    }

    let mut out = Vec::new();
    let mut cd_records = Vec::with_capacity(entries.len());

    for (name, data) in entries {
        let name_bytes = name.as_bytes();
        let crc = crc32_hash(data);
        let mut encoder = DeflateEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(data)?;
        let compressed = encoder.finish()?;

        let lh_offset = out.len() as u32;
        let comp_size = compressed.len() as u32;
        let uncomp_size = data.len() as u32;
        let name_len = name_bytes.len() as u16;

        // Local File Header (30 bytes + filename)
        out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes()); // version needed (2.0)
        out.extend_from_slice(&0x0800u16.to_le_bytes()); // UTF-8 filename flag
        out.extend_from_slice(&8u16.to_le_bytes()); // method 8 (DEFLATE)
        out.extend_from_slice(&0u16.to_le_bytes()); // mod time
        out.extend_from_slice(&0x5421u16.to_le_bytes()); // mod date
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&comp_size.to_le_bytes());
        out.extend_from_slice(&uncomp_size.to_le_bytes());
        out.extend_from_slice(&name_len.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // extra len
        out.extend_from_slice(name_bytes);
        out.extend_from_slice(&compressed);

        cd_records.push(CdRecord {
            name: name_bytes.to_vec(),
            crc,
            comp_size,
            uncomp_size,
            lh_offset,
        });
    }

    let cd_offset = out.len() as u32;
    for rec in &cd_records {
        let name_len = rec.name.len() as u16;
        out.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes()); // version made by
        out.extend_from_slice(&20u16.to_le_bytes()); // version needed
        out.extend_from_slice(&0x0800u16.to_le_bytes()); // UTF-8 flag
        out.extend_from_slice(&8u16.to_le_bytes()); // DEFLATE
        out.extend_from_slice(&0u16.to_le_bytes()); // mod time
        out.extend_from_slice(&0x5421u16.to_le_bytes()); // mod date
        out.extend_from_slice(&rec.crc.to_le_bytes());
        out.extend_from_slice(&rec.comp_size.to_le_bytes());
        out.extend_from_slice(&rec.uncomp_size.to_le_bytes());
        out.extend_from_slice(&name_len.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // extra len
        out.extend_from_slice(&0u16.to_le_bytes()); // comment len
        out.extend_from_slice(&0u16.to_le_bytes()); // disk number
        out.extend_from_slice(&0u16.to_le_bytes()); // internal attrs
        out.extend_from_slice(&0u32.to_le_bytes()); // external attrs
        out.extend_from_slice(&rec.lh_offset.to_le_bytes());
        out.extend_from_slice(&rec.name);
    }

    let cd_size = (out.len() as u32) - cd_offset;
    let count = cd_records.len() as u16;

    // End of Central Directory (22 bytes)
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());

    Ok(out)
}

fn err_resp(status: StatusCode, msg: impl Into<String>) -> Response {
    (
        status,
        Json(json!({ "ok": false, "error": msg.into() })),
    )
        .into_response()
}

fn sanitize_filename(name: &str) -> Option<String> {
    if name.is_empty()
        || name.contains('/')
        || name.contains('\\')
        || name.contains("..")
        || name.contains('\0')
    {
        return None;
    }
    Some(name.to_string())
}

fn is_inbox_claimed(ib: &JsonValue) -> bool {
    ib.get("hasReceived")
        .and_then(|v| v.as_bool())
        .or_else(|| ib.get("isReceived").and_then(|v| v.as_bool()))
        .unwrap_or(false)
}

pub(crate) fn build_user_summary(db: &Db, acct: &AccountRow) -> JsonValue {
    let uid = acct.user_id;
    let hash_user_id = db
        .get_hash_id_for_user(uid)
        .ok()
        .flatten()
        .unwrap_or_else(|| hash_id(uid));
    let user = db
        .get_user_object(uid, "User", uid)
        .ok()
        .flatten()
        .unwrap_or_else(|| json!({}));
    let profile = db
        .get_user_object(uid, "UserProfile", uid)
        .ok()
        .flatten()
        .unwrap_or_else(|| json!({}));
    let currency = db
        .get_user_object(uid, "Currency", uid)
        .ok()
        .flatten()
        .unwrap_or_else(|| json!({}));
    let counts_vec = db.list_user_object_counts(uid).unwrap_or_default();
    let counts_map: HashMap<String, i64> = counts_vec.into_iter().collect();
    let inboxes = db.get_user_objects(uid, "Inbox").unwrap_or_default();
    let unclaimed = inboxes.iter().filter(|ib| !is_inbox_claimed(ib)).count() as i64;
    let lives = db.get_user_objects(uid, "Live").unwrap_or_default();
    let ap_count = lives
        .iter()
        .filter(|l| l.get("clearLamp").and_then(|v| v.as_i64()).unwrap_or(0) >= 6)
        .count() as i64;
    let fc_count = lives
        .iter()
        .filter(|l| l.get("clearLamp").and_then(|v| v.as_i64()).unwrap_or(0) >= 2)
        .count() as i64;
    let clear_count = lives
        .iter()
        .filter(|l| l.get("clearLamp").and_then(|v| v.as_i64()).unwrap_or(0) >= 1)
        .count() as i64;
    let total_plays: i64 = lives
        .iter()
        .map(|l| l.get("timesCompleted").and_then(|v| v.as_i64()).unwrap_or(0))
        .sum();
    let friends_count = db.list_user_friends(uid).map(|v| v.len() as i64).unwrap_or(0);
    let circle_info = crate::server::player_portal::build_user_circle_info(db, uid);
    let circle_id = circle_info
        .as_ref()
        .and_then(|c| c.get("circle_id").and_then(|v| v.as_str()).map(str::to_string));
    let circle_name = circle_info
        .as_ref()
        .and_then(|c| c.get("name").and_then(|v| v.as_str()).map(str::to_string));
    let (ban_level, warned_until) = db.resolve_account_ban(acct);
    let bound_web_user_id = db.get_binding_owner(uid).ok().flatten();
    let bound_web_username = bound_web_user_id
        .and_then(|wid| db.get_web_user_by_id(wid).ok().flatten())
        .map(|wu| wu.username);

    json!({
        "user_id": uid,
        "hash_user_id": hash_user_id,
        "name": profile.get("name").and_then(|v| v.as_str()).unwrap_or("Actor"),
        "introduction": profile.get("introduction").and_then(|v| v.as_str()).unwrap_or(""),
        "platform": acct.platform,
        "player_rank": user.get("playerRank").and_then(|v| v.as_i64()).unwrap_or(1),
        "current_rank_point": user.get("currentRankPoint").and_then(|v| v.as_i64()).unwrap_or(0),
        "player_rank_limit": user.get("playerRankLimit").and_then(|v| v.as_i64()).unwrap_or(50),
        "current_stamina": user.get("currentStamina").and_then(|v| v.as_i64()).unwrap_or(0),
        "player_rate": profile.get("playerRate").and_then(|v| v.as_f64()).unwrap_or(0.0),
        "league_class": profile.get("leagueClass").and_then(|v| v.as_i64()).unwrap_or(0),
        "main_character_master_id": profile.get("mainCharacterMasterId").and_then(|v| v.as_i64()),
        "coin": currency.get("coin").or_else(|| user.get("coin")).and_then(|v| v.as_i64()).unwrap_or(0),
        "free_jewel": currency.get("freeJewel").or_else(|| user.get("freeJewel")).and_then(|v| v.as_i64()).unwrap_or(0),
        "paid_jewel": currency.get("paidJewel").or_else(|| user.get("paidJewel")).and_then(|v| v.as_i64()).unwrap_or(0),
        "ban_level": ban_level,
        "warned_until": warned_until,
        "tutorial_status": user.get("tutorialStatus").and_then(|v| v.as_i64()).unwrap_or(0),
        "registered_at": acct.registered_at,
        "last_login_at": acct.last_login_at,
        "friends_count": friends_count,
        "circle_id": circle_id,
        "circle_name": circle_name,
        "bound_web_user_id": bound_web_user_id,
        "bound_web_username": bound_web_username,
        "score_stats": {
            "ap_count": ap_count,
            "fc_count": fc_count,
            "clear_count": clear_count,
            "played_charts": lives.len(),
            "total_plays": total_plays,
        },
        "counts": {
            "characters": counts_map.get("Character").copied().unwrap_or(0),
            "character_bases": counts_map.get("CharacterBase").copied().unwrap_or(0),
            "posters": counts_map.get("Poster").copied().unwrap_or(0),
            "accessories": counts_map.get("Accessory").copied().unwrap_or(0),
            "costumes": counts_map.get("Costume").copied().unwrap_or(0),
            "musics": counts_map.get("Music").copied().unwrap_or(0),
            "music_videos": counts_map.get("MusicVideo").copied().unwrap_or(0),
            "items": counts_map.get("Item").copied().unwrap_or(0),
            "parties": counts_map.get("Party").copied().unwrap_or(0),
            "lives": counts_map.get("Live").copied().unwrap_or(0),
            "missions": counts_map.get("Mission").copied().unwrap_or(0),
            "inbox_unclaimed": unclaimed,
            "inbox_total": inboxes.len() as i64,
        }
    })
}

pub(crate) fn build_user_export_bundle(db: &Db, uid: i64) -> Result<Option<JsonValue>> {
    let Some(acct) = db.get_account_by_id(uid)? else {
        return Ok(None);
    };
    let hash_user_id = db
        .get_hash_id_for_user(uid)?
        .unwrap_or_else(|| hash_id(uid));
    let objects = db.get_all_user_objects_grouped(uid)?;
    let kv = db.list_user_kv(uid)?;
    let friends = db.list_user_friends(uid)?;
    let circles = db.list_user_circles(uid)?;

    Ok(Some(json!({
        "format": "sod_user_export_v1",
        "exported_at": Utc::now().to_rfc3339(),
        "account": {
            "user_id": acct.user_id,
            "hash_user_id": hash_user_id,
            "platform": acct.platform,
            "ban_level": acct.ban_level,
            "warned_until": acct.warned_until,
            "registered_at": acct.registered_at,
            "last_login_at": acct.last_login_at,
            "credential": acct.credential,
        },
        "kv": kv,
        "friends": friends,
        "circles": circles,
        "objects": objects,
    })))
}

pub(crate) fn build_user_zip_bytes(bundle: &JsonValue) -> Result<Vec<u8>> {
    let mut owned_files: Vec<(String, Vec<u8>)> = Vec::new();
    let exported_at = bundle
        .get("exported_at")
        .cloned()
        .unwrap_or_else(|| json!(Utc::now().to_rfc3339()));
    let manifest = json!({
        "format": "sod_user_export_v1",
        "exported_at": exported_at,
        "account": bundle.get("account").cloned().unwrap_or_else(|| json!({})),
    });
    owned_files.push((
        "manifest.json".to_string(),
        serde_json::to_vec_pretty(&manifest)?,
    ));
    owned_files.push((
        "account.json".to_string(),
        serde_json::to_vec_pretty(&bundle.get("account").cloned().unwrap_or_else(|| json!({})))?,
    ));
    owned_files.push((
        "kv.json".to_string(),
        serde_json::to_vec_pretty(&bundle.get("kv").cloned().unwrap_or_else(|| json!({})))?,
    ));
    owned_files.push((
        "friends.json".to_string(),
        serde_json::to_vec_pretty(&bundle.get("friends").cloned().unwrap_or_else(|| json!([])))?,
    ));
    owned_files.push((
        "circles.json".to_string(),
        serde_json::to_vec_pretty(&bundle.get("circles").cloned().unwrap_or_else(|| json!([])))?,
    ));
    if let Some(objs) = bundle.get("objects").and_then(|v| v.as_object()) {
        for (type_name, rows) in objs {
            let safe_type: String = type_name
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
                .collect();
            if safe_type.is_empty() {
                continue;
            }
            owned_files.push((
                format!("objects/{safe_type}.json"),
                serde_json::to_vec_pretty(rows)?,
            ));
        }
    }
    let refs: Vec<(&str, &[u8])> = owned_files
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_slice()))
        .collect();
    build_zip_archive(&refs)
}

async fn list_users(State(st): State<AppState>) -> Json<JsonValue> {
    let accounts = st.db.list_accounts().unwrap_or_default();
    let users: Vec<JsonValue> = accounts
        .iter()
        .map(|a| build_user_summary(&st.db, a))
        .collect();
    Json(json!({ "ok": true, "users": users }))
}

#[derive(Deserialize)]
struct CreateUserReq {
    name: Option<String>,
}

async fn create_user(
    State(st): State<AppState>,
    body: Option<Json<CreateUserReq>>,
) -> Response {
    let cfg = st.config.read().await.clone();
    let name = body
        .and_then(|b| b.0.name)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Actor".to_string());
    match register_account(&st.db, &cfg, &name) {
        Ok((uid, _token)) => {
            if cfg.unlock_all_music {
                let _ = unlock_all_music_for_user(&st.db, &st.masterdata, uid, true, true).await;
            }
            st.logs.info("admin", format!("新建账号 userId={uid}, name={name}"));
            let acct = st.db.get_account_by_id(uid).ok().flatten();
            let user_json = acct
                .as_ref()
                .map(|a| build_user_summary(&st.db, a))
                .unwrap_or_else(|| json!({ "user_id": uid, "name": name }));
            Json(json!({ "ok": true, "user": user_json })).into_response()
        }
        Err(e) => err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

async fn get_user_detail(State(st): State<AppState>, Path(uid): Path<i64>) -> Response {
    let Ok(Some(acct)) = st.db.get_account_by_id(uid) else {
        return err_resp(StatusCode::NOT_FOUND, format!("user {uid} not found"));
    };
    let summary = build_user_summary(&st.db, &acct);
    let counts_vec = st.db.list_user_object_counts(uid).unwrap_or_default();
    let type_counts: Vec<JsonValue> = counts_vec
        .into_iter()
        .map(|(type_name, count)| json!({ "type_name": type_name, "count": count }))
        .collect();
    let user_obj = st
        .db
        .get_user_object(uid, "User", uid)
        .ok()
        .flatten()
        .unwrap_or_else(|| json!({}));
    let profile_obj = st
        .db
        .get_user_object(uid, "UserProfile", uid)
        .ok()
        .flatten()
        .unwrap_or_else(|| json!({}));
    let currency_obj = st
        .db
        .get_user_object(uid, "Currency", uid)
        .ok()
        .flatten()
        .unwrap_or_else(|| json!({}));
    let scores = crate::server::player_portal::build_scores_for_user(&st, uid, None).await;
    let score_stats = crate::server::player_portal::build_score_breakdown(&st, uid).await;
    let parties = crate::server::player_portal::build_enriched_parties(&st, uid).await;
    let top_characters = crate::server::player_portal::build_top_characters(&st, uid, 12).await;
    let friends = crate::server::player_portal::build_user_friends_enriched(&st.db, uid);
    let circle = crate::server::player_portal::build_user_circle_info(&st.db, uid);
    let master_totals = crate::server::player_portal::build_master_totals(&st).await;
    let bound_web_user = st
        .db
        .get_binding_owner(uid)
        .ok()
        .flatten()
        .and_then(|wid| st.db.get_web_user_by_id(wid).ok().flatten())
        .map(|wu| {
            json!({
                "web_user_id": wu.web_user_id,
                "username": wu.username,
                "display_name": wu.display_name,
                "role": wu.role,
            })
        });
    let allow_third_party_read = st
        .db
        .get_user_kv(uid, "allow_third_party_read")
        .ok()
        .flatten()
        .as_deref()
        == Some("1");
    let third_party_scopes: Vec<String> = st
        .db
        .get_user_kv(uid, "third_party_scopes")
        .ok()
        .flatten()
        .unwrap_or_default()
        .split(',')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();

    Json(json!({
        "ok": true,
        "summary": summary,
        "type_counts": type_counts,
        "user": user_obj,
        "profile": profile_obj,
        "currency": currency_obj,
        "scores": scores,
        "score_stats": score_stats,
        "parties": parties,
        "top_characters": top_characters,
        "friends": friends,
        "circle": circle,
        "master_totals": master_totals,
        "bound_web_user": bound_web_user,
        "privacy": {
            "allow_third_party_read": allow_third_party_read,
            "scopes": third_party_scopes,
        },
    }))
    .into_response()
}

#[derive(Deserialize, Default)]
struct PatchUserReq {
    name: Option<String>,
    introduction: Option<String>,
    player_rank: Option<i64>,
    current_rank_point: Option<i64>,
    player_rank_limit: Option<i64>,
    current_stamina: Option<i64>,
    tutorial_status: Option<i64>,
    ban_level: Option<i64>,
    warned_until: Option<JsonValue>,
    coin: Option<i64>,
    free_jewel: Option<i64>,
    paid_jewel: Option<i64>,
}

async fn patch_user(
    State(st): State<AppState>,
    Path(uid): Path<i64>,
    Json(req): Json<PatchUserReq>,
) -> Response {
    let Ok(Some(acct)) = st.db.get_account_by_id(uid) else {
        return err_resp(StatusCode::NOT_FOUND, format!("user {uid} not found"));
    };

    let effective_ban_level = req.ban_level.unwrap_or(acct.ban_level);
    let update_ban = req.ban_level.is_some() || req.warned_until.is_some();
    let effective_warned_until: Option<i64> = if effective_ban_level != 1 && effective_ban_level != 2 {
        None
    } else if let Some(ref raw) = req.warned_until {
        if raw.is_null() {
            None
        } else {
            raw.as_i64().filter(|&v| v > 0)
        }
    } else {
        acct.warned_until
    };

    if let Some(mut user) = st.db.get_user_object(uid, "User", uid).ok().flatten() {
        let now = now_micros();
        if let Some(m) = user.as_object_mut() {
            if let Some(v) = req.player_rank {
                m.insert("playerRank".to_string(), json!(v.max(1)));
            }
            if let Some(v) = req.current_rank_point {
                m.insert("currentRankPoint".to_string(), json!(v.max(0)));
            }
            if let Some(v) = req.player_rank_limit {
                m.insert("playerRankLimit".to_string(), json!(v.max(1)));
            }
            if let Some(v) = req.current_stamina {
                m.insert("currentStamina".to_string(), json!(v.max(0)));
                m.insert("maxStaminaRestoredAt".to_string(), json!(now));
            }
            if let Some(v) = req.tutorial_status {
                m.insert("tutorialStatus".to_string(), json!(v));
            }
            if let Some(v) = req.ban_level {
                m.insert("banLevel".to_string(), json!(v));
            }
            if let Some(v) = req.coin {
                m.insert("coin".to_string(), json!(v.max(0)));
            }
            if let Some(v) = req.free_jewel {
                m.insert("freeJewel".to_string(), json!(v.max(0)));
            }
            if let Some(v) = req.paid_jewel {
                m.insert("paidJewel".to_string(), json!(v.max(0)));
            }
        }
        let _ = st.db.upsert_user_object(uid, "User", uid, &user);
    }

    if update_ban {
        let _ = st
            .db
            .set_account_ban(uid, effective_ban_level, effective_warned_until);
    }

    if req.name.is_some() || req.introduction.is_some() {
        if let Some(mut prof) = st
            .db
            .get_user_object(uid, "UserProfile", uid)
            .ok()
            .flatten()
        {
            if let Some(m) = prof.as_object_mut() {
                if let Some(ref name) = req.name {
                    let trimmed = name.trim();
                    if !trimmed.is_empty() {
                        m.insert("name".to_string(), json!(trimmed));
                    }
                }
                if let Some(ref intro) = req.introduction {
                    m.insert("introduction".to_string(), json!(intro));
                }
            }
            let _ = st.db.upsert_user_object(uid, "UserProfile", uid, &prof);
        }
    }

    if req.coin.is_some() || req.free_jewel.is_some() || req.paid_jewel.is_some() {
        let mut cur = st
            .db
            .get_user_object(uid, "Currency", uid)
            .ok()
            .flatten()
            .unwrap_or_else(|| json!({ "id": uid, "userId": uid, "coin": 0, "freeJewel": 0, "paidJewel": 0 }));
        if let Some(m) = cur.as_object_mut() {
            if let Some(v) = req.coin {
                m.insert("coin".to_string(), json!(v.max(0)));
            }
            if let Some(v) = req.free_jewel {
                m.insert("freeJewel".to_string(), json!(v.max(0)));
            }
            if let Some(v) = req.paid_jewel {
                m.insert("paidJewel".to_string(), json!(v.max(0)));
            }
        }
        let _ = st.db.upsert_user_object(uid, "Currency", uid, &cur);
    }

    let acct = st.db.get_account_by_id(uid).ok().flatten();
    let summary = acct
        .as_ref()
        .map(|a| build_user_summary(&st.db, a))
        .unwrap_or_else(|| json!({}));
    st.notify_online_account_maintenance(uid, "管理员已在后台更新您的账号数据，请返回标题画面重新加载。")
        .await;
    st.logs.info("admin", format!("更新用户数据 userId={uid}"));
    Json(json!({ "ok": true, "summary": summary })).into_response()
}

async fn delete_user(State(st): State<AppState>, Path(uid): Path<i64>) -> Response {
    match st.db.delete_account_completely(uid) {
        Ok(true) => {
            st.notify_online_account_maintenance(uid, "您的账号已被管理员移除，请返回标题画面。")
                .await;
            st.logs.info("admin", format!("已删除账号 userId={uid}"));
            Json(json!({ "ok": true })).into_response()
        }
        Ok(false) => err_resp(StatusCode::NOT_FOUND, format!("user {uid} not found")),
        Err(e) => err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

#[derive(Deserialize)]
struct QuickActionReq {
    action: String,
}

async fn quick_action(
    State(st): State<AppState>,
    Path(uid): Path<i64>,
    Json(req): Json<QuickActionReq>,
) -> Response {
    let Ok(Some(_)) = st.db.get_account_by_id(uid) else {
        return err_resp(StatusCode::NOT_FOUND, format!("user {uid} not found"));
    };
    let cfg = st.config.read().await.clone();

    let extra: JsonValue = match req.action.as_str() {
        "max_currency" => {
            let mut cur = st
                .db
                .get_user_object(uid, "Currency", uid)
                .ok()
                .flatten()
                .unwrap_or_else(|| json!({ "id": uid, "userId": uid }));
            if let Some(m) = cur.as_object_mut() {
                m.insert("coin".to_string(), json!(99_999_999));
                m.insert("freeJewel".to_string(), json!(999_999));
                m.insert("paidJewel".to_string(), json!(99_999));
            }
            let _ = st.db.upsert_user_object(uid, "Currency", uid, &cur);
            if let Some(mut user) = st.db.get_user_object(uid, "User", uid).ok().flatten() {
                if let Some(m) = user.as_object_mut() {
                    m.insert("coin".to_string(), json!(99_999_999));
                    m.insert("freeJewel".to_string(), json!(999_999));
                    m.insert("paidJewel".to_string(), json!(99_999));
                }
                let _ = st.db.upsert_user_object(uid, "User", uid, &user);
            }
            json!({ "message": "已设置满货币" })
        }
        "refill_stamina" => {
            if let Some(mut user) = st.db.get_user_object(uid, "User", uid).ok().flatten() {
                if let Some(m) = user.as_object_mut() {
                    m.insert("currentStamina".to_string(), json!(999));
                    m.insert("maxStaminaRestoredAt".to_string(), json!(now_micros()));
                }
                let _ = st.db.upsert_user_object(uid, "User", uid, &user);
            }
            json!({ "message": "已补满体力至 999" })
        }
        "grant_music_tickets" => {
            let _ = grant_things(&st.db, &st.masterdata, uid, &[(1, 130001, 100_000)]).await;
            json!({ "message": "已赠送 100000 曲目兑换券 (130001)" })
        }
        "unlock_all_music" => match unlock_all_music_for_user(&st.db, &st.masterdata, uid, true, true).await {
            Ok(report) => json!({ "report": report, "message": format!("曲目全解完成：新增 {} 首，升级 {} 首，共 {} 首", report.added, report.updated, report.total_music) }),
            Err(e) => return err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
        },
        "unlock_all_characters" => {
            let cm_table = st.masterdata.get_table("CharacterMaster").await;
            if cm_table.is_empty() {
                json!({ "added": 0, "message": "MasterData 尚未加载，请先同步资源或登录一次游戏" })
            } else {
                let existing = st.db.get_user_objects(uid, "Character").unwrap_or_default();
                let owned: HashSet<i64> = existing
                    .iter()
                    .filter_map(|c| c.get("characterMasterId").and_then(|v| v.as_i64()))
                    .collect();
                let mut missing = Vec::new();
                for cm in &cm_table {
                    let cid = cm.get("id").and_then(|v| v.as_i64()).unwrap_or(0);
                    if cid > 0 && !owned.contains(&cid) {
                        missing.push((2i64, cid, 1i64));
                    }
                }
                let added = missing.len();
                if !missing.is_empty() {
                    let _ = grant_things(&st.db, &st.masterdata, uid, &missing).await;
                }
                json!({ "added": added, "message": format!("已解锁新增 {added} 位角色") })
            }
        }
        "complete_tutorial" => {
            if let Some(mut user) = st.db.get_user_object(uid, "User", uid).ok().flatten() {
                if let Some(m) = user.as_object_mut() {
                    m.insert("tutorialStatus".to_string(), json!(99));
                }
                let _ = st.db.upsert_user_object(uid, "User", uid, &user);
            }
            json!({ "message": "已将教程状态设为已完成 (99)" })
        }
        "refresh_daily" => {
            let rows = st.db.get_user_objects(uid, "DailyLimit").unwrap_or_default();
            let now = now_micros();
            for mut row in rows {
                if let Some(m) = row.as_object_mut() {
                    m.insert("autoPlayTimes".to_string(), json!(0));
                    m.insert("dailyLessonTimes".to_string(), json!(0));
                    m.insert("musicCourseFreeChallengeTimes".to_string(), json!(0));
                    m.insert("lastRefreshedAt".to_string(), json!(now));
                }
                let rid = row.get("id").and_then(|v| v.as_i64()).unwrap_or(1);
                let _ = st.db.upsert_user_object(uid, "DailyLimit", rid, &row);
            }
            let _ = refresh_daily_limits(&st.db, uid);
            json!({ "message": "已重置每日次数限制" })
        }
        "reset_account" => {
            let name = st
                .db
                .get_user_object(uid, "UserProfile", uid)
                .ok()
                .flatten()
                .and_then(|p| {
                    p.get("name")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string())
                })
                .unwrap_or_else(|| "Actor".to_string());
            if let Err(e) = st.db.delete_user_all_objects(uid) {
                return err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
            }
            if let Err(e) = seed_default_user_data(&st.db, uid, &name, cfg.grant_music_tickets) {
                return err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
            }
            if cfg.unlock_all_music {
                let _ = unlock_all_music_for_user(&st.db, &st.masterdata, uid, true, true).await;
            }
            json!({ "message": "已重置账号数据为初始状态（保留 UID 与登录凭据）" })
        }
        "max_all_characters" => {
            let updated = max_characters_for_user(&st.db, uid);
            json!({ "updated": updated, "message": format!("已将 {updated} 位角色提升至满级/满觉醒/满开花/满Sense") })
        }
        "max_all_posters" => {
            let updated = max_posters_for_user(&st.db, uid);
            json!({ "updated": updated, "message": format!("已将 {updated} 张海报提升至满级/满突破") })
        }
        "max_all_accessories" => {
            let updated = max_accessories_for_user(&st.db, uid);
            json!({ "updated": updated, "message": format!("已将 {updated} 件饰品提升至满级") })
        }
        "grant_all_cosmetics" => {
            let added = grant_all_cosmetics_for_user(&st.db, &st.masterdata, uid).await;
            json!({ "added": added, "message": format!("已发放缺失外观道具 {added} 件") })
        }
        "reset_daily_and_cooldowns" => {
            let now = now_micros();
            let rows = st.db.get_user_objects(uid, "DailyLimit").unwrap_or_default();
            for mut row in rows {
                if let Some(m) = row.as_object_mut() {
                    m.insert("autoPlayTimes".to_string(), json!(0));
                    m.insert("dailyLessonTimes".to_string(), json!(0));
                    m.insert("musicCourseFreeChallengeTimes".to_string(), json!(0));
                    m.insert("lastRefreshedAt".to_string(), json!(now));
                }
                let rid = row.get("id").and_then(|v| v.as_i64()).unwrap_or(1);
                let _ = st.db.upsert_user_object(uid, "DailyLimit", rid, &row);
            }
            let _ = refresh_daily_limits(&st.db, uid);
            if let Some(mut user) = st.db.get_user_object(uid, "User", uid).ok().flatten() {
                if let Some(m) = user.as_object_mut() {
                    m.insert("staminaRecoverTimesWithJewel".to_string(), json!(0));
                    m.insert(
                        "circleUsageRestrictionsEndTime".to_string(),
                        json!(-62_135_596_800_000_000i64),
                    );
                }
                let _ = st.db.upsert_user_object(uid, "User", uid, &user);
            }
            let _ = st.db.delete_user_kv(uid, "active_live");
            let gachas = st.masterdata.get_table("GachaMaster").await;
            for g in gachas {
                let gid = g.get("id").and_then(|v| v.as_i64()).unwrap_or(0);
                if gid > 0 {
                    if let Ok(Some(mut gs)) = st.db.get_gacha_user_state(uid, gid) {
                        gs.daily_free_used_at = 0;
                        gs.updated_at = now;
                        let _ = st.db.upsert_gacha_user_state(&gs);
                    }
                }
            }
            json!({ "message": "已重置每日次数、体力恢复次数与抽卡/社团冷却" })
        }
        "recalc_player_rate" => {
            let (player_rate, total_sp, updated_lives) =
                recalc_player_rate_for_user(&st.db, &st.masterdata, uid).await;
            json!({
                "player_rate": player_rate,
                "total_sp_count": total_sp,
                "updated_lives": updated_lives,
                "message": format!("重算完成：PlayerRate={player_rate:.2}，SP={total_sp}（更新 {updated_lives} 条成绩）"),
            })
        }
        other => return err_resp(StatusCode::BAD_REQUEST, format!("unknown action: {other}")),
    };

    st.logs
        .info("admin", format!("执行快捷维护 userId={uid}, action={}", req.action));
    let summary = st
        .db
        .get_account_by_id(uid)
        .ok()
        .flatten()
        .map(|a| build_user_summary(&st.db, &a))
        .unwrap_or_else(|| json!({}));
    st.notify_online_account_maintenance(
        uid,
        &format!("管理员已对您的账号执行维护操作（{}），请返回标题画面重新加载。", req.action),
    )
    .await;
    Json(json!({ "ok": true, "summary": summary, "result": extra })).into_response()
}

#[derive(Deserialize)]
struct UnlockMusicReq {
    #[serde(default = "default_true_val")]
    unlock_difficulties: bool,
    #[serde(default = "default_true_val")]
    unlock_videos: bool,
}

fn default_true_val() -> bool {
    true
}

async fn unlock_all_music_user(
    State(st): State<AppState>,
    Path(uid): Path<i64>,
    body: Option<Json<UnlockMusicReq>>,
) -> Response {
    let Ok(Some(_)) = st.db.get_account_by_id(uid) else {
        return err_resp(StatusCode::NOT_FOUND, format!("user {uid} not found"));
    };
    let req = body.map(|b| b.0).unwrap_or(UnlockMusicReq {
        unlock_difficulties: true,
        unlock_videos: true,
    });
    match unlock_all_music_for_user(
        &st.db,
        &st.masterdata,
        uid,
        req.unlock_difficulties,
        req.unlock_videos,
    )
    .await
    {
        Ok(report) => {
            st.notify_online_account_maintenance(uid, "管理员已为您解锁曲库，请返回标题画面重新加载。")
                .await;
            st.logs.info(
                "admin",
                format!(
                    "乐曲全解 userId={uid}: added={}, updated={}, total={}, source={}",
                    report.added, report.updated, report.total_music, report.source
                ),
            );
            Json(json!({ "ok": true, "report": report })).into_response()
        }
        Err(e) => err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

pub(crate) fn set_user_takeover_password(
    db: &Db,
    uid: i64,
    custom_pw: Option<&str>,
) -> Result<String, String> {
    let raw_pw = match custom_pw.map(str::trim).filter(|s| !s.is_empty()) {
        Some(s) => {
            if !(8..=16).contains(&s.len()) || !s.bytes().all(|b| b.is_ascii_alphanumeric()) {
                return Err("password must be 8-16 ASCII alphanumeric characters".to_string());
            }
            s.to_string()
        }
        None => crate::assets::unity_ab::generate_takeover_password_token(),
    };
    let hashed = hash_password(&raw_pw).map_err(|e| e.to_string())?;
    db.set_user_kv(uid, "takeover_pw", &hashed)
        .map_err(|e| e.to_string())?;
    db.set_user_kv(uid, "takeover_pw_source", "web")
        .map_err(|e| e.to_string())?;
    let obj = json!({ "id": uid, "userId": uid });
    db.upsert_user_object(uid, "ConnectWithPassword", uid, &obj)
        .map_err(|e| e.to_string())?;
    Ok(raw_pw)
}

async fn get_user_takeover_code(State(st): State<AppState>, Path(uid): Path<i64>) -> Response {
    let Ok(Some(_)) = st.db.get_account_by_id(uid) else {
        return err_resp(StatusCode::NOT_FOUND, format!("user {uid} not found"));
    };
    let secret = match ensure_takeover_totp_secret(&st.db, uid) {
        Ok(s) => s,
        Err(e) => return err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    };
    let (totp_code, remaining_seconds, expires_at) =
        generate_takeover_totp_at(&secret, uid, Utc::now().timestamp());
    let has_static_password = has_effective_static_takeover_password(&st.db, uid);
    Json(json!({
        "ok": true,
        "user_id": uid,
        "linkage_code": hash_id(uid),
        "totp_code": totp_code,
        "period_seconds": TAKEOVER_TOTP_PERIOD_SECS,
        "remaining_seconds": remaining_seconds,
        "expires_at": expires_at,
        "has_static_password": has_static_password,
    }))
    .into_response()
}

#[derive(Deserialize, Default)]
struct SetTakeoverPwReq {
    #[serde(default)]
    password: Option<String>,
}

async fn post_user_takeover_password(
    State(st): State<AppState>,
    Path(uid): Path<i64>,
    body: Option<Json<SetTakeoverPwReq>>,
) -> Response {
    let Ok(Some(_)) = st.db.get_account_by_id(uid) else {
        return err_resp(StatusCode::NOT_FOUND, format!("user {uid} not found"));
    };
    let custom = body.and_then(|b| b.0.password);
    let static_password = match set_user_takeover_password(&st.db, uid, custom.as_deref()) {
        Ok(pw) => pw,
        Err(msg) => return err_resp(StatusCode::BAD_REQUEST, msg),
    };
    let secret = match ensure_takeover_totp_secret(&st.db, uid) {
        Ok(s) => s,
        Err(e) => return err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    };
    let (totp_code, remaining_seconds, expires_at) =
        generate_takeover_totp_at(&secret, uid, Utc::now().timestamp());
    st.notify_online_account_maintenance(uid, "您的引继密码已被管理员更新，请返回标题画面刷新。")
        .await;
    st.logs
        .info("admin", format!("管理员已重置/生成账号 UID {uid} 的固定引继密码"));
    Json(json!({
        "ok": true,
        "user_id": uid,
        "linkage_code": hash_id(uid),
        "static_password": static_password,
        "totp_code": totp_code,
        "period_seconds": TAKEOVER_TOTP_PERIOD_SECS,
        "remaining_seconds": remaining_seconds,
        "expires_at": expires_at,
        "has_static_password": true,
    }))
    .into_response()
}

async fn get_user_devices_admin(
    State(st): State<AppState>,
    Path(uid): Path<i64>,
) -> Response {
    if st.db.get_account_by_id(uid).ok().flatten().is_none() {
        return err_resp(StatusCode::NOT_FOUND, format!("user {uid} not found"));
    }
    let devices = list_user_devices(&st.db, uid);
    Json(json!({
        "ok": true,
        "user_id": uid,
        "devices": devices,
    }))
    .into_response()
}

async fn post_revoke_user_device_admin(
    State(st): State<AppState>,
    Path((uid, device_id)): Path<(i64, String)>,
) -> Response {
    if st.db.get_account_by_id(uid).ok().flatten().is_none() {
        return err_resp(StatusCode::NOT_FOUND, format!("user {uid} not found"));
    }
    match revoke_user_device(&st.db, uid, &device_id) {
        Ok(true) => {
            st.logs.info(
                "admin",
                format!("管理员已将 UID {uid} 的设备 {device_id} 注销下线"),
            );
            Json(json!({
                "ok": true,
                "devices": list_user_devices(&st.db, uid),
            }))
            .into_response()
        }
        Ok(false) => err_resp(StatusCode::NOT_FOUND, "device not found"),
        Err(e) => err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

async fn post_revoke_all_user_devices_admin(
    State(st): State<AppState>,
    Path(uid): Path<i64>,
) -> Response {
    if st.db.get_account_by_id(uid).ok().flatten().is_none() {
        return err_resp(StatusCode::NOT_FOUND, format!("user {uid} not found"));
    }
    match revoke_all_user_devices(&st.db, uid) {
        Ok(count) => {
            st.logs.info(
                "admin",
                format!("管理员已将 UID {uid} 全部设备下线 ({count} 台)"),
            );
            Json(json!({
                "ok": true,
                "revoked_count": count,
                "devices": list_user_devices(&st.db, uid),
            }))
            .into_response()
        }
        Err(e) => err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

async fn unlock_all_music_all_users(
    State(st): State<AppState>,
    body: Option<Json<UnlockMusicReq>>,
) -> Response {
    let req = body.map(|b| b.0).unwrap_or(UnlockMusicReq {
        unlock_difficulties: true,
        unlock_videos: true,
    });
    let uids = st.db.list_account_ids().unwrap_or_default();
    let mut results = Vec::new();
    let mut total_added = 0usize;
    let mut total_updated = 0usize;
    for uid in uids {
        if let Ok(report) = unlock_all_music_for_user(
            &st.db,
            &st.masterdata,
            uid,
            req.unlock_difficulties,
            req.unlock_videos,
        )
        .await
        {
            total_added += report.added;
            total_updated += report.updated;
            st.notify_online_account_maintenance(uid, "全局曲库已更新，请返回标题画面重新加载。")
                .await;
            results.push(json!({ "user_id": uid, "report": report }));
        }
    }
    st.logs.info(
        "admin",
        format!(
            "全局乐曲全解完成: {} 个账号, 新增 {}, 升级 {}",
            results.len(),
            total_added,
            total_updated
        ),
    );
    Json(json!({
        "ok": true,
        "account_count": results.len(),
        "total_added": total_added,
        "total_updated": total_updated,
        "results": results,
    }))
    .into_response()
}

async fn list_user_inbox(State(st): State<AppState>, Path(uid): Path<i64>) -> Response {
    let Ok(Some(_)) = st.db.get_account_by_id(uid) else {
        return err_resp(StatusCode::NOT_FOUND, format!("user {uid} not found"));
    };
    let mut rows = st.db.get_user_objects(uid, "Inbox").unwrap_or_default();
    rows.sort_by(|a, b| {
        let sa = a.get("sentAt").and_then(|v| v.as_i64()).unwrap_or(0);
        let sb = b.get("sentAt").and_then(|v| v.as_i64()).unwrap_or(0);
        sb.cmp(&sa)
    });
    Json(json!({ "ok": true, "items": rows })).into_response()
}

#[derive(Deserialize, Clone)]
struct MailAttachment {
    thing_type: i64,
    #[serde(default)]
    thing_id: i64,
    #[serde(default = "default_qty")]
    quantity: i64,
}

fn default_qty() -> i64 {
    1
}

#[derive(Deserialize)]
struct SendMailReq {
    #[serde(default)]
    items: Vec<MailAttachment>,
    thing_type: Option<i64>,
    thing_id: Option<i64>,
    quantity: Option<i64>,
    title: Option<String>,
    description: Option<String>,
    #[serde(default = "default_expire_days")]
    expire_days: i64,
    #[serde(default)]
    direct: bool,
}

fn default_expire_days() -> i64 {
    30
}

fn collect_mail_items(req: &SendMailReq) -> Vec<(i64, i64, i64)> {
    let mut out = Vec::new();
    for it in &req.items {
        if it.quantity > 0 {
            out.push((it.thing_type, it.thing_id, it.quantity));
        }
    }
    if out.is_empty() {
        if let Some(tt) = req.thing_type {
            let qty = req.quantity.unwrap_or(1);
            if qty > 0 {
                out.push((tt, req.thing_id.unwrap_or(0), qty));
            }
        }
    }
    out
}

async fn send_user_mail(
    State(st): State<AppState>,
    Path(uid): Path<i64>,
    Json(req): Json<SendMailReq>,
) -> Response {
    let Ok(Some(_)) = st.db.get_account_by_id(uid) else {
        return err_resp(StatusCode::NOT_FOUND, format!("user {uid} not found"));
    };
    let items = collect_mail_items(&req);
    if items.is_empty() {
        return err_resp(StatusCode::BAD_REQUEST, "no valid gift items specified");
    }
    if req.direct {
        match grant_things(&st.db, &st.masterdata, uid, &items).await {
            Ok(_) => {
                st.notify_online_account_maintenance(uid, "管理员已为您直发礼物道具，请返回标题画面重新加载。")
                    .await;
                st.logs.info(
                    "admin",
                    format!("直接发放礼品给 userId={uid}，共 {} 项", items.len()),
                );
                Json(json!({ "ok": true, "direct": true, "sent_count": items.len() })).into_response()
            }
            Err(e) => err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
        }
    } else {
        match send_inbox_mail(
            &st.db,
            uid,
            &items,
            req.title.as_deref(),
            req.description.as_deref(),
            req.expire_days,
        ) {
            Ok(created) => {
                st.notify_online_account_maintenance(uid, "您收到新的系统礼物邮件，请返回标题画面查收。")
                    .await;
                st.logs.info(
                    "admin",
                    format!("发送邮件礼品给 userId={uid}，共 {} 封", created.len()),
                );
                Json(json!({ "ok": true, "sent_count": created.len(), "created": created }))
                    .into_response()
            }
            Err(e) => err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
        }
    }
}

async fn broadcast_mail(
    State(st): State<AppState>,
    Json(req): Json<SendMailReq>,
) -> Response {
    let items = collect_mail_items(&req);
    if items.is_empty() {
        return err_resp(StatusCode::BAD_REQUEST, "no valid gift items specified");
    }
    let uids = st.db.list_account_ids().unwrap_or_default();
    let mut sent_count = 0usize;
    for uid in &uids {
        if req.direct {
            if grant_things(&st.db, &st.masterdata, *uid, &items)
                .await
                .is_ok()
            {
                sent_count += items.len();
                st.notify_online_account_maintenance(*uid, "全服直发福利已到账，请返回标题画面重新加载。")
                    .await;
            }
        } else if let Ok(created) = send_inbox_mail(
            &st.db,
            *uid,
            &items,
            req.title.as_deref(),
            req.description.as_deref(),
            req.expire_days,
        ) {
            sent_count += created.len();
            st.notify_online_account_maintenance(*uid, "全服礼物邮件已发送，请返回标题画面查收。")
                .await;
        }
    }
    st.logs.info(
        "admin",
        format!(
            "全服发放礼品邮件：目标 {} 个账号，共发送 {} 项",
            uids.len(),
            sent_count
        ),
    );
    Json(json!({
        "ok": true,
        "recipient_count": uids.len(),
        "sent_count": sent_count,
    }))
    .into_response()
}

async fn delete_user_inbox(
    State(st): State<AppState>,
    Path((uid, inbox_id)): Path<(i64, i64)>,
) -> Response {
    match st.db.delete_user_object(uid, "Inbox", inbox_id) {
        Ok(_) => {
            st.notify_online_account_maintenance(uid, "管理员已更新您的礼物箱数据，请返回标题画面重新加载。")
                .await;
            Json(json!({ "ok": true })).into_response()
        }
        Err(e) => err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

async fn list_user_objects_admin(
    State(st): State<AppState>,
    Path((uid, type_name)): Path<(i64, String)>,
) -> Response {
    let Ok(Some(_)) = st.db.get_account_by_id(uid) else {
        return err_resp(StatusCode::NOT_FOUND, format!("user {uid} not found"));
    };
    let rows = st.db.get_user_objects(uid, &type_name).unwrap_or_default();
    Json(json!({ "ok": true, "type_name": type_name, "rows": rows })).into_response()
}

async fn upsert_user_object_admin(
    State(st): State<AppState>,
    Path((uid, type_name)): Path<(i64, String)>,
    Json(mut row): Json<JsonValue>,
) -> Response {
    let Ok(Some(_)) = st.db.get_account_by_id(uid) else {
        return err_resp(StatusCode::NOT_FOUND, format!("user {uid} not found"));
    };
    let is_acct = matches!(
        type_name.as_str(),
        "User"
            | "UserProfile"
            | "HomeDisplayPreference"
            | "UserPreference"
            | "UserBonus"
            | "Currency"
            | "Restriction"
            | "Notification"
    );
    let row_id = if is_acct {
        uid
    } else {
        match row.get("id").and_then(|v| v.as_i64()) {
            Some(id) if id > 0 => id,
            _ => st.db.next_user_object_id(uid, &type_name).unwrap_or(1),
        }
    };
    if let Some(m) = row.as_object_mut() {
        m.insert("userId".to_string(), json!(uid));
        m.insert("id".to_string(), json!(row_id));
    }
    match st.db.upsert_user_object(uid, &type_name, row_id, &row) {
        Ok(_) => {
            st.notify_online_account_maintenance(
                uid,
                &format!("管理员已修改您的账号数据（{type_name}），请返回标题画面重新加载。"),
            )
            .await;
            Json(json!({ "ok": true, "row_id": row_id, "row": row })).into_response()
        }
        Err(e) => err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

async fn delete_user_object_admin(
    State(st): State<AppState>,
    Path((uid, type_name, row_id)): Path<(i64, String, i64)>,
) -> Response {
    match st.db.delete_user_object(uid, &type_name, row_id) {
        Ok(_) => {
            st.notify_online_account_maintenance(
                uid,
                &format!("管理员已移除您的账号数据（{type_name}），请返回标题画面重新加载。"),
            )
            .await;
            Json(json!({ "ok": true })).into_response()
        }
        Err(e) => err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

#[derive(Deserialize)]
struct ExportFormatQuery {
    #[serde(default = "default_export_format")]
    format: String,
}

fn default_export_format() -> String {
    "json".to_string()
}

fn file_download_response(filename: &str, mime: &'static str, bytes: Vec<u8>) -> Response {
    let mut headers = HeaderMap::new();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(mime));
    if let Ok(cd) = HeaderValue::from_str(&format!("attachment; filename=\"{filename}\"")) {
        headers.insert(header::CONTENT_DISPOSITION, cd);
    }
    (StatusCode::OK, headers, bytes).into_response()
}

async fn export_user_http(
    State(st): State<AppState>,
    Path(uid): Path<i64>,
    Query(q): Query<ExportFormatQuery>,
) -> Response {
    let Ok(Some(bundle)) = build_user_export_bundle(&st.db, uid) else {
        return err_resp(StatusCode::NOT_FOUND, format!("user {uid} not found"));
    };
    match q.format.as_str() {
        "zip" => match build_user_zip_bytes(&bundle) {
            Ok(bytes) => file_download_response(
                &format!("sod_user_{uid}.zip"),
                "application/zip",
                bytes,
            ),
            Err(e) => err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
        },
        _ => match serde_json::to_vec_pretty(&bundle) {
            Ok(bytes) => file_download_response(
                &format!("sod_user_{uid}.json"),
                "application/json; charset=utf-8",
                bytes,
            ),
            Err(e) => err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
        },
    }
}

#[derive(Deserialize)]
struct ExportDiskReq {
    #[serde(default = "default_export_format")]
    format: String,
}

async fn export_user_to_disk(
    State(st): State<AppState>,
    Path(uid): Path<i64>,
    body: Option<Json<ExportDiskReq>>,
) -> Response {
    let Ok(Some(bundle)) = build_user_export_bundle(&st.db, uid) else {
        return err_resp(StatusCode::NOT_FOUND, format!("user {uid} not found"));
    };
    let fmt = body
        .map(|b| b.0.format)
        .unwrap_or_else(default_export_format);
    let ts = Utc::now().format("%Y%m%d_%H%M%S");
    let exports_dir = st.config.read().await.exports_dir();
    if let Err(e) = std::fs::create_dir_all(&exports_dir) {
        return err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
    }

    let (filename, mime, bytes) = match fmt.as_str() {
        "zip" => match build_user_zip_bytes(&bundle) {
            Ok(b) => (format!("sod_user_{uid}_{ts}.zip"), "application/zip", b),
            Err(e) => return err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
        },
        _ => match serde_json::to_vec_pretty(&bundle) {
            Ok(b) => (format!("sod_user_{uid}_{ts}.json"), "application/json", b),
            Err(e) => return err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
        },
    };
    let full_path = exports_dir.join(&filename);
    if let Err(e) = std::fs::write(&full_path, &bytes) {
        return err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
    }
    st.logs
        .info("admin", format!("导出用户存档 userId={uid} -> {filename}"));
    Json(json!({
        "ok": true,
        "filename": filename,
        "path": full_path.to_string_lossy(),
        "size_bytes": bytes.len(),
        "mime_type": mime,
    }))
    .into_response()
}

fn generate_all_export_bytes(
    st: &AppState,
    format: &str,
    exports_dir: &PathBuf,
) -> Result<(String, &'static str, Vec<u8>)> {
    let ts = Utc::now().format("%Y%m%d_%H%M%S");
    let uids = st.db.list_account_ids().unwrap_or_default();

    match format {
        "sqlite" | "db" => {
            let tmp_path = exports_dir.join(format!(".tmp_snapshot_{}.db", now_micros()));
            st.db.snapshot_sqlite_to_path(&tmp_path)?;
            let bytes = std::fs::read(&tmp_path)?;
            let _ = std::fs::remove_file(&tmp_path);
            Ok((
                format!("sod_full_{ts}.db"),
                "application/octet-stream",
                bytes,
            ))
        }
        "zip" => {
            let mut user_files: Vec<(String, Vec<u8>)> = Vec::new();
            for uid in &uids {
                if let Some(bundle) = build_user_export_bundle(&st.db, *uid)? {
                    user_files.push((
                        format!("users/{uid}.json"),
                        serde_json::to_vec_pretty(&bundle)?,
                    ));
                }
            }
            let tmp_path = exports_dir.join(format!(".tmp_snapshot_{}.db", now_micros()));
            st.db.snapshot_sqlite_to_path(&tmp_path)?;
            let db_bytes = std::fs::read(&tmp_path)?;
            let _ = std::fs::remove_file(&tmp_path);

            let manifest = serde_json::to_vec_pretty(&json!({
                "format": "sod_full_export_v1",
                "exported_at": Utc::now().to_rfc3339(),
                "user_ids": uids,
                "includes_sqlite": true,
            }))?;

            let mut entries: Vec<(&str, &[u8])> = Vec::new();
            entries.push(("manifest.json", manifest.as_slice()));
            for (name, bytes) in &user_files {
                entries.push((name.as_str(), bytes.as_slice()));
            }
            entries.push(("sod.db", db_bytes.as_slice()));
            let zip_bytes = build_zip_archive(&entries)?;
            Ok((format!("sod_full_{ts}.zip"), "application/zip", zip_bytes))
        }
        _ => {
            let mut users = Vec::new();
            for uid in &uids {
                if let Some(bundle) = build_user_export_bundle(&st.db, *uid)? {
                    users.push(bundle);
                }
            }
            let full = json!({
                "format": "sod_full_export_v1",
                "exported_at": Utc::now().to_rfc3339(),
                "users": users,
            });
            let bytes = serde_json::to_vec_pretty(&full)?;
            Ok((
                format!("sod_full_{ts}.json"),
                "application/json; charset=utf-8",
                bytes,
            ))
        }
    }
}

async fn export_all_http(
    State(st): State<AppState>,
    Query(q): Query<ExportFormatQuery>,
) -> Response {
    let exports_dir = st.config.read().await.exports_dir();
    let _ = std::fs::create_dir_all(&exports_dir);
    match generate_all_export_bytes(&st, &q.format, &exports_dir) {
        Ok((filename, mime, bytes)) => file_download_response(&filename, mime, bytes),
        Err(e) => err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

async fn export_all_to_disk(
    State(st): State<AppState>,
    body: Option<Json<ExportDiskReq>>,
) -> Response {
    let fmt = body
        .map(|b| b.0.format)
        .unwrap_or_else(default_export_format);
    let exports_dir = st.config.read().await.exports_dir();
    if let Err(e) = std::fs::create_dir_all(&exports_dir) {
        return err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
    }
    match generate_all_export_bytes(&st, &fmt, &exports_dir) {
        Ok((filename, mime, bytes)) => {
            let full_path = exports_dir.join(&filename);
            if let Err(e) = std::fs::write(&full_path, &bytes) {
                return err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
            }
            st.logs.info("admin", format!("导出全库备份 -> {filename}"));
            Json(json!({
                "ok": true,
                "filename": filename,
                "path": full_path.to_string_lossy(),
                "size_bytes": bytes.len(),
                "mime_type": mime,
            }))
            .into_response()
        }
        Err(e) => err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

async fn list_exports(State(st): State<AppState>) -> Json<JsonValue> {
    let exports_dir = st.config.read().await.exports_dir();
    let mut files = Vec::new();
    if let Ok(rd) = std::fs::read_dir(&exports_dir) {
        for entry in rd.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with('.') {
                continue;
            }
            if let Ok(meta) = entry.metadata() {
                if meta.is_file() {
                    let modified = meta
                        .modified()
                        .ok()
                        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                        .map(|d| d.as_secs() as i64)
                        .unwrap_or(0);
                    files.push(json!({
                        "filename": name,
                        "path": entry.path().to_string_lossy(),
                        "size_bytes": meta.len(),
                        "modified_at": modified,
                    }));
                }
            }
        }
    }
    files.sort_by(|a, b| {
        let ma = a.get("modified_at").and_then(|v| v.as_i64()).unwrap_or(0);
        let mb = b.get("modified_at").and_then(|v| v.as_i64()).unwrap_or(0);
        mb.cmp(&ma)
    });
    Json(json!({ "ok": true, "files": files }))
}

async fn download_export_file(
    State(st): State<AppState>,
    Path(filename): Path<String>,
) -> Response {
    let Some(safe) = sanitize_filename(&filename) else {
        return err_resp(StatusCode::BAD_REQUEST, "invalid filename");
    };
    let path = st.config.read().await.exports_dir().join(&safe);
    match tokio::fs::read(&path).await {
        Ok(bytes) => {
            let mime = if safe.ends_with(".json") {
                "application/json; charset=utf-8"
            } else if safe.ends_with(".zip") {
                "application/zip"
            } else {
                "application/octet-stream"
            };
            file_download_response(&safe, mime, bytes)
        }
        Err(_) => err_resp(StatusCode::NOT_FOUND, "export file not found"),
    }
}

async fn delete_export_file(
    State(st): State<AppState>,
    Path(filename): Path<String>,
) -> Response {
    let Some(safe) = sanitize_filename(&filename) else {
        return err_resp(StatusCode::BAD_REQUEST, "invalid filename");
    };
    let path = st.config.read().await.exports_dir().join(&safe);
    match std::fs::remove_file(&path) {
        Ok(_) => Json(json!({ "ok": true })).into_response(),
        Err(_) => err_resp(StatusCode::NOT_FOUND, "export file not found"),
    }
}

#[derive(Deserialize)]
struct ImportQuery {
    #[serde(default = "default_import_mode")]
    mode: String,
    target_user_id: Option<i64>,
}

fn default_import_mode() -> String {
    "new".to_string()
}

fn extract_save_bundle_parts(
    payload: &JsonValue,
    require_non_empty_objects: bool,
) -> std::result::Result<
    (
        JsonValue,
        BTreeMap<String, Vec<JsonValue>>,
        BTreeMap<String, String>,
    ),
    String,
> {
    // Accept either single user export (`objects` object), or full export (`users[0]`)
    let bundle = if payload.get("objects").is_some() {
        payload.clone()
    } else if let Some(first_user) = payload
        .get("users")
        .and_then(|v| v.as_array())
        .and_then(|a| a.first())
    {
        first_user.clone()
    } else {
        return Err("missing 'objects' map in import JSON".to_string());
    };

    let Some(objs_raw) = bundle.get("objects").and_then(|v| v.as_object()) else {
        return Err("'objects' must be a JSON object".to_string());
    };

    let mut objects: BTreeMap<String, Vec<JsonValue>> = BTreeMap::new();
    for (type_name, val) in objs_raw {
        if let Some(arr) = val.as_array() {
            objects.insert(type_name.clone(), arr.clone());
        }
    }
    if require_non_empty_objects && objects.is_empty() {
        return Err("import JSON 'objects' cannot be empty".to_string());
    }

    let mut kv: BTreeMap<String, String> = BTreeMap::new();
    if let Some(kv_obj) = bundle.get("kv").and_then(|v| v.as_object()) {
        for (k, v) in kv_obj {
            if let Some(s) = v.as_str() {
                kv.insert(k.clone(), s.to_string());
            } else {
                kv.insert(k.clone(), v.to_string());
            }
        }
    }

    Ok((bundle, objects, kv))
}

pub(crate) fn validate_save_json_for_import(save_json: &JsonValue) -> std::result::Result<(), String> {
    extract_save_bundle_parts(save_json, true).map(|_| ())
}

fn create_new_account_from_bundle(
    db: &Db,
    cfg: &AppConfig,
    bundle: &JsonValue,
) -> anyhow::Result<i64> {
    let mut cred_bytes = [0u8; 24];
    rand::thread_rng().fill_bytes(&mut cred_bytes);
    let cred = B64URL.encode(cred_bytes);
    let platform = bundle
        .get("account")
        .and_then(|a| a.get("platform"))
        .and_then(|v| v.as_str())
        .unwrap_or("Android");
    let ban_level = bundle
        .get("account")
        .and_then(|a| a.get("ban_level"))
        .and_then(|v| v.as_i64())
        .unwrap_or(0);
    let warned_until = bundle
        .get("account")
        .and_then(|a| a.get("warned_until"))
        .and_then(|v| v.as_i64())
        .filter(|&v| v > 0);
    let now = Utc::now().timestamp();
    let new_uid = db.create_account_with_meta(&cred, platform, ban_level, now, 0)?;
    if (ban_level == 1 || ban_level == 2) && warned_until.is_some() {
        let _ = db.set_account_ban(new_uid, ban_level, warned_until);
    }
    let _ = db.add_hash_user_id(&hash_id(new_uid), new_uid);
    let tok = make_jwt(new_uid, &cfg.jwt_secret);
    let _ = db.update_account_token(new_uid, &tok);
    Ok(new_uid)
}

pub(crate) fn import_save_json_to_new_game_account(
    db: &Db,
    cfg: &AppConfig,
    save_json: &JsonValue,
) -> anyhow::Result<i64> {
    let (bundle, objects, mut kv) =
        extract_save_bundle_parts(save_json, true).map_err(|msg| anyhow::anyhow!(msg))?;
    // Generate a fresh TOTP secret for the newly imported game account instead of reusing source's
    kv.remove("takeover_totp_secret");
    let uid = create_new_account_from_bundle(db, cfg, &bundle)?;
    db.replace_user_data_from_bundle(uid, &objects, &kv)?;
    Ok(uid)
}

async fn import_user(
    State(st): State<AppState>,
    Query(q): Query<ImportQuery>,
    Json(payload): Json<JsonValue>,
) -> Response {
    let (bundle, objects, kv) = match extract_save_bundle_parts(&payload, false) {
        Ok(parts) => parts,
        Err(msg) => return err_resp(StatusCode::BAD_REQUEST, msg),
    };

    let cfg = st.config.read().await.clone();
    let uid = if q.mode == "overwrite" {
        let Some(target) = q.target_user_id else {
            return err_resp(
                StatusCode::BAD_REQUEST,
                "target_user_id is required when mode=overwrite",
            );
        };
        if st.db.get_account_by_id(target).ok().flatten().is_none() {
            return err_resp(StatusCode::NOT_FOUND, format!("target user {target} not found"));
        }
        target
    } else {
        match create_new_account_from_bundle(&st.db, &cfg, &bundle) {
            Ok(id) => id,
            Err(e) => return err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
        }
    };

    if let Err(e) = st.db.replace_user_data_from_bundle(uid, &objects, &kv) {
        return err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
    }
    if cfg.unlock_all_music {
        let _ = unlock_all_music_for_user(&st.db, &st.masterdata, uid, true, true).await;
    }

    let summary = st
        .db
        .get_account_by_id(uid)
        .ok()
        .flatten()
        .map(|a| build_user_summary(&st.db, &a))
        .unwrap_or_else(|| json!({ "user_id": uid }));
    if q.mode == "overwrite" {
        st.notify_online_account_maintenance(uid, "您的游戏存档已在 Web 端覆写导入，请返回标题画面重新加载。")
            .await;
    }
    st.logs.info(
        "admin",
        format!("导入用户存档 mode={} -> userId={uid}", q.mode),
    );
    Json(json!({
        "ok": true,
        "mode": q.mode,
        "user_id": uid,
        "summary": summary,
    }))
    .into_response()
}

pub(crate) fn max_characters_for_user(db: &Db, uid: i64) -> usize {
    let chars = db.get_user_objects(uid, "Character").unwrap_or_default();
    let mut batch = Vec::with_capacity(chars.len());
    for mut ch in chars {
        let rid = ch.get("id").and_then(|v| v.as_i64()).unwrap_or(0);
        if rid <= 0 {
            continue;
        }
        if let Some(m) = ch.as_object_mut() {
            m.insert("level".to_string(), json!(80));
            m.insert("currentExperience".to_string(), json!(0));
            m.insert("awakeningPhase".to_string(), json!(2));
            m.insert("talentStage".to_string(), json!(5));
            m.insert("senseLevel".to_string(), json!(5));
            m.insert("releasedEpisodeOrder".to_string(), json!(2));
            m.insert("readEpisodeOrder".to_string(), json!(2));
        }
        batch.push(("Character".to_string(), rid, ch));
    }
    let count = batch.len();
    if !batch.is_empty() {
        let _ = db.upsert_user_objects_batch(uid, &batch);
    }
    count
}

pub(crate) fn max_posters_for_user(db: &Db, uid: i64) -> usize {
    let posters = db.get_user_objects(uid, "Poster").unwrap_or_default();
    let mut batch = Vec::with_capacity(posters.len());
    for mut p in posters {
        let rid = p.get("id").and_then(|v| v.as_i64()).unwrap_or(0);
        if rid <= 0 {
            continue;
        }
        if let Some(m) = p.as_object_mut() {
            m.insert("level".to_string(), json!(50));
            m.insert("breakthroughPhase".to_string(), json!(4));
            m.insert("releasedPosterStory".to_string(), json!(2));
            m.insert("releasedEpisode".to_string(), json!(2));
        }
        batch.push(("Poster".to_string(), rid, p));
    }
    let count = batch.len();
    if !batch.is_empty() {
        let _ = db.upsert_user_objects_batch(uid, &batch);
    }
    count
}

pub(crate) fn max_accessories_for_user(db: &Db, uid: i64) -> usize {
    let accs = db.get_user_objects(uid, "Accessory").unwrap_or_default();
    let mut batch = Vec::with_capacity(accs.len());
    for mut a in accs {
        let rid = a.get("id").and_then(|v| v.as_i64()).unwrap_or(0);
        if rid <= 0 {
            continue;
        }
        if let Some(m) = a.as_object_mut() {
            m.insert("level".to_string(), json!(50));
        }
        batch.push(("Accessory".to_string(), rid, a));
    }
    let count = batch.len();
    if !batch.is_empty() {
        let _ = db.upsert_user_objects_batch(uid, &batch);
    }
    count
}

pub(crate) fn max_enhance_for_user(db: &Db, uid: i64) -> (usize, usize, usize) {
    (
        max_characters_for_user(db, uid),
        max_posters_for_user(db, uid),
        max_accessories_for_user(db, uid),
    )
}

async fn grant_all_cosmetics_for_user(
    db: &Db,
    masterdata: &crate::assets::masterdata::MasterDataStore,
    uid: i64,
) -> usize {
    const SIMPLE_TABLES: &[(&str, i64, &str, &str)] = &[
        ("CostumeMaster", 5, "Costume", "costumeMasterId"),
        ("TrophyMaster", 6, "Trophy", "trophyMasterId"),
        ("NameplateMaster", 8, "Nameplate", "namePlateMasterId"),
        ("DecorationMaster", 16, "Decoration", "decorationMasterId"),
        ("AlbumThemeMaster", 17, "AlbumTheme", "albumThemeMasterId"),
    ];
    const COLLECTION_TABLES: &[(&str, i64, &str, &str)] = &[
        ("StampMaster", 7, "Stamp", "stampMasterIds"),
        ("NameColorMaster", 9, "NameColor", "nameColorMasterIds"),
        ("BombMaster", 10, "Bomb", "bombMasterIds"),
        ("NoteMaster", 11, "Note", "noteMasterIds"),
        ("NameBaseColorMaster", 18, "NameBaseColor", "nameBaseColorMasterIds"),
        ("IconFrameMaster", 19, "IconFrame", "iconFrameMasterIds"),
        ("HomeSkinMaster", 20, "HomeSkin", "homeSkinMasterIds"),
    ];

    let mut things: Vec<(i64, i64, i64)> = Vec::new();
    for &(master_tbl, thing_type, user_type, col) in SIMPLE_TABLES {
        let owned: HashSet<i64> = db
            .get_user_objects(uid, user_type)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|r| r.get(col).and_then(|v| v.as_i64()))
            .collect();
        for row in masterdata.get_table(master_tbl).await {
            let mid = row.get("id").and_then(|v| v.as_i64()).unwrap_or(0);
            if mid > 0 && !owned.contains(&mid) {
                things.push((thing_type, mid, 1));
            }
        }
    }

    for &(master_tbl, thing_type, user_type, arr_col) in COLLECTION_TABLES {
        let owned: HashSet<i64> = db
            .get_user_objects(uid, user_type)
            .unwrap_or_default()
            .into_iter()
            .flat_map(|r| {
                r.get(arr_col)
                    .and_then(|v| v.as_array())
                    .cloned()
                    .unwrap_or_default()
            })
            .filter_map(|v| v.as_i64())
            .collect();
        for row in masterdata.get_table(master_tbl).await {
            let mid = row.get("id").and_then(|v| v.as_i64()).unwrap_or(0);
            if mid > 0 && !owned.contains(&mid) {
                things.push((thing_type, mid, 1));
            }
        }
    }

    let added = things.len();
    if !things.is_empty() {
        let _ = grant_things(db, masterdata, uid, &things).await;
    }
    added
}

async fn recalc_player_rate_for_user(
    db: &Db,
    masterdata: &crate::assets::masterdata::MasterDataStore,
    uid: i64,
) -> (f64, i64, usize) {
    let live_master = masterdata.get_table("LiveMaster").await;
    let music_master = masterdata.get_table("MusicMaster").await;
    let lives = db.get_user_objects(uid, "Live").unwrap_or_default();

    let mut rates = Vec::with_capacity(lives.len());
    let mut updated_batch = Vec::new();
    for mut row in lives {
        let lmid = row.get("liveMasterId").and_then(|v| v.as_i64()).unwrap_or(0);
        let ach = row
            .get("achievementRate")
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0);
        let clear_lamp = row.get("clearLamp").and_then(|v| v.as_i64()).unwrap_or(0);
        let prev_nr = row
            .get("notationRate")
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0);
        let new_nr = if clear_lamp > 0 && lmid > 0 {
            chart_live_rate(&live_master, &music_master, lmid, ach).unwrap_or(prev_nr)
        } else {
            prev_nr
        };
        rates.push(new_nr);
        let new_grade = rate_grade(ach);
        let old_grade = row.get("rateGrade").and_then(|v| v.as_i64()).unwrap_or(-1);
        if (new_nr - prev_nr).abs() > 1e-6 || new_grade != old_grade {
            let rid = row.get("id").and_then(|v| v.as_i64()).unwrap_or(lmid);
            if let Some(m) = row.as_object_mut() {
                m.insert("notationRate".to_string(), json!(new_nr));
                m.insert("rateGrade".to_string(), json!(new_grade));
            }
            updated_batch.push(("Live".to_string(), rid, row));
        }
    }
    let updated_lives = updated_batch.len();
    if !updated_batch.is_empty() {
        let _ = db.upsert_user_objects_batch(uid, &updated_batch);
    }

    let player_rate = total_of_live_rates(rates);
    let sp_rows = db.get_user_objects(uid, "SpRate").unwrap_or_default();
    let total_sp: i64 = sp_rows
        .iter()
        .filter_map(|r| r.get("point").and_then(|v| v.as_i64()))
        .sum();
    if let Ok(Some(mut prof)) = db.get_user_object(uid, "UserProfile", uid) {
        if let Some(m) = prof.as_object_mut() {
            m.insert("playerRate".to_string(), json!(player_rate));
            m.insert("totalSpCount".to_string(), json!(total_sp));
        }
        let _ = db.upsert_user_object(uid, "UserProfile", uid, &prof);
    }
    (player_rate, total_sp, updated_lives)
}
