use crate::db::{
    AnnouncementRecord, CdkeyRecord, LoginBonusRecord, WebShopOfferRecord,
};
use crate::server::helpers::email_auth::normalize_and_validate_email;
use crate::server::helpers::game_ops::{now_micros, send_inbox_mail};
use crate::server::helpers::password::hash_password;
use crate::server::helpers::sensitive_words::{
    load_external_words_preview, parse_wordlist_text, resolve_wordlist_path, SensitiveWordFilter,
};
use crate::server::admin::AdminAuthInfo;
use crate::server::routes::core_routes::AppState;
use axum::extract::{DefaultBodyLimit, Extension, Path, Query, Request, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use base64::{engine::general_purpose::STANDARD as B64_STD, Engine as _};
use chrono::Utc;
use flate2::write::GzEncoder;
use flate2::Compression;
use rand::Rng;
use serde::Deserialize;
use serde_json::{json, Value as JsonValue};
use std::collections::{BTreeMap, HashMap};
use std::io::Write;

pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/_sod/remote-forward/test", post(test_remote_forward))
        .route("/_sod/assets/storage/test", post(test_asset_storage))
        .route(
            "/_sod/announcements",
            get(list_announcements).post(upsert_announcement),
        )
        .route("/_sod/announcements/:id", delete(delete_announcement))
        .route("/_sod/announcements/:id/toggle", post(toggle_announcement))
        .route("/_sod/announcements/:id/pin", post(pin_announcement))
        .route(
            "/_sod/login-bonuses",
            get(list_login_bonuses).post(upsert_login_bonus),
        )
        .route("/_sod/login-bonuses/:id", delete(delete_login_bonus))
        .route("/_sod/cdkeys", get(list_cdkeys).post(upsert_cdkey))
        .route("/_sod/cdkeys/:code", delete(delete_cdkey))
        .route(
            "/_sod/web-shop",
            get(list_web_shop_offers).post(upsert_web_shop_offer),
        )
        .route("/_sod/web-shop/:id", delete(delete_web_shop_offer))
        .route(
            "/_sod/static-media",
            get(list_static_media)
                .post(upload_static_media)
                .layer(DefaultBodyLimit::max(32 * 1024 * 1024)),
        )
        .route("/_sod/static-media/:name", delete(delete_static_media))
        .route("/_sod/sensitive-words", get(get_sensitive_words))
        .route("/_sod/sensitive-words/words", post(mutate_sensitive_words))
        .route(
            "/_sod/sensitive-words/import-file",
            post(import_sensitive_words_file).layer(DefaultBodyLimit::max(16 * 1024 * 1024)),
        )
        .route(
            "/_sod/sensitive-words/export-file",
            get(export_sensitive_words_file),
        )
        .route("/_sod/sensitive-words/test", post(test_sensitive_words))
        .route("/_sod/sensitive-words/reload", post(reload_sensitive_words))
        .route(
            "/_sod/sensitive-words/sync-github",
            post(sync_sensitive_words_github),
        )
        .route("/_sod/web-users", get(list_web_users))
        .route(
            "/_sod/web-users/:id/toggle-disable",
            post(toggle_disable_web_user),
        )
        .route(
            "/_sod/web-users/:id/reset-password",
            post(reset_web_user_password),
        )
        .route("/_sod/web-users/:id/role", post(set_web_user_role))
        .route("/_sod/web-users/:id/email", post(set_web_user_email))
        .route(
            "/_sod/web-users/:id/bindings/:game_user_id",
            delete(unbind_web_user_game_account),
        )
        .route(
            "/_sod/developers/applications",
            get(list_developer_applications),
        )
        .route(
            "/_sod/developers/applications/:id/approve",
            post(approve_developer_application),
        )
        .route(
            "/_sod/developers/applications/:id/reject",
            post(reject_developer_application),
        )
        .route(
            "/_sod/developers/applications/:id/revoke",
            post(revoke_developer_application),
        )
        .route("/_sod/developers/keys", get(list_developer_keys))
        .route(
            "/_sod/developers/keys/:key_id",
            delete(revoke_developer_key_admin),
        )
        .route("/_sod/realtime/rooms", get(list_realtime_rooms))
        .route("/_sod/realtime/rooms/:hall_id", delete(close_realtime_room))
        .route("/_sod/circles", get(list_circles))
        .route("/_sod/circles/:id/chats", get(list_circle_chats))
        .route(
            "/_sod/circles/:id/chats/:chat_id",
            delete(delete_circle_chat),
        )
        .route("/_sod/leagues/:id/settle", post(settle_league))
        .route("/_sod/masterdata/tables", get(list_masterdata_tables))
        .route("/_sod/masterdata/table/:name", get(query_masterdata_table))
        .route(
            "/_sod/masterdata/patches",
            get(list_masterdata_patches).post(upsert_masterdata_patch),
        )
        .route(
            "/_sod/masterdata/patches/:table/:row_id",
            delete(delete_masterdata_patch),
        )
        .route("/_sod/client-packages", get(get_client_packages_status))
        .route(
            "/_sod/client-packages/upload",
            post(upload_client_package).layer(DefaultBodyLimit::disable()),
        )
        .route("/_sod/client-packages/patch", post(trigger_client_patch))
        .route(
            "/_sod/client-packages/:platform",
            delete(delete_client_package),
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

fn sanitize_media_filename(raw: &str) -> Option<String> {
    let base = raw
        .trim()
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("")
        .trim();
    if base.is_empty() || base.contains("..") || base.contains('\0') {
        return None;
    }
    let clean: String = base
        .chars()
        .map(|c| {
            if c.is_control()
                || matches!(c, '/' | '\\' | '<' | '>' | ':' | '"' | '|' | '?' | '*')
                || c.is_whitespace()
            {
                '_'
            } else {
                c
            }
        })
        .collect();
    let trimmed = clean.trim_start_matches('.').to_string();
    if trimmed.is_empty() || trimmed.ends_with(".gz") {
        None
    } else {
        Some(trimmed)
    }
}

fn parse_rewards_field(val: Option<&JsonValue>) -> String {
    match val {
        Some(JsonValue::Array(arr)) => serde_json::to_string(arr).unwrap_or_else(|_| "[]".into()),
        Some(JsonValue::String(s)) => {
            if serde_json::from_str::<JsonValue>(s).is_ok() {
                s.clone()
            } else {
                "[]".to_string()
            }
        }
        _ => "[]".to_string(),
    }
}

fn generate_random_cdkey() -> String {
    const CHARS: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
    let mut rng = rand::thread_rng();
    let code: String = (0..10)
        .map(|_| CHARS[rng.gen_range(0..CHARS.len())] as char)
        .collect();
    format!("SOD-{code}")
}

fn user_display_name(st: &AppState, user_id: i64) -> String {
    st.db
        .get_user_object(user_id, "UserProfile", user_id)
        .ok()
        .flatten()
        .and_then(|p| p.get("name").and_then(|v| v.as_str()).map(str::to_string))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| format!("UID {user_id}"))
}

// ---- Remote Forward Connectivity Test ----

#[derive(Deserialize)]
struct TestRemoteForwardReq {
    api_url: String,
    #[serde(default = "default_true_flag")]
    allow_insecure_tls: bool,
}

fn default_true_flag() -> bool {
    true
}

async fn test_remote_forward(Json(req): Json<TestRemoteForwardReq>) -> Json<JsonValue> {
    let base = req.api_url.trim().trim_end_matches('/');
    if base.is_empty() || (!base.starts_with("http://") && !base.starts_with("https://")) {
        return Json(json!({
            "ok": false,
            "latency_ms": 0,
            "status": 0,
            "error": "api_url must start with http:// or https://",
        }));
    }

    let client = match reqwest::Client::builder()
        .danger_accept_invalid_certs(req.allow_insecure_tls)
        .connect_timeout(std::time::Duration::from_secs(4))
        .timeout(std::time::Duration::from_secs(6))
        .build()
    {
        Ok(c) => c,
        Err(e) => {
            return Json(json!({
                "ok": false,
                "latency_ms": 0,
                "status": 0,
                "error": e.to_string(),
            }));
        }
    };

    let ping_url = format!("{base}/api/Environment/Ping");
    let t0 = std::time::Instant::now();
    let res = match client.get(&ping_url).send().await {
        Ok(resp) if resp.status() == reqwest::StatusCode::NOT_FOUND => {
            client.get(format!("{base}/")).send().await
        }
        other => other,
    };
    let latency_ms = t0.elapsed().as_millis() as u64;

    match res {
        Ok(resp) => {
            let status = resp.status().as_u16();
            let ok = resp.status().is_success() || resp.status().is_redirection();
            if ok {
                Json(json!({
                    "ok": true,
                    "latency_ms": latency_ms,
                    "status": status,
                }))
            } else {
                Json(json!({
                    "ok": false,
                    "latency_ms": latency_ms,
                    "status": status,
                    "error": format!("HTTP {status}"),
                }))
            }
        }
        Err(e) => Json(json!({
            "ok": false,
            "latency_ms": latency_ms,
            "status": 0,
            "error": e.to_string(),
        })),
    }
}

async fn test_asset_storage(
    State(st): State<AppState>,
    Json(payload): Json<JsonValue>,
) -> Response {
    let kind = payload
        .get("kind")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();

    match kind.as_str() {
        "local" => {
            let fallback_dir = st.config.read().await.local_assets_dir.clone();
            let dir = payload
                .get("local_assets_dir")
                .and_then(|v| v.as_str())
                .unwrap_or(&fallback_dir);
            Json(crate::assets::remote_storage::test_local_assets_dir(dir)).into_response()
        }
        "webdav" => {
            let existing = st.config.read().await.webdav_assets.clone();
            let mut wd: crate::config::WebDavAssetConfig = match payload.get("webdav_assets") {
                Some(v) => match serde_json::from_value(v.clone()) {
                    Ok(c) => c,
                    Err(e) => {
                        return err_resp(
                            StatusCode::BAD_REQUEST,
                            format!("invalid webdav_assets: {e}"),
                        )
                    }
                },
                None => existing.clone(),
            };
            if wd.password.trim().is_empty() || wd.password == "***" {
                wd.password = existing.password;
            }
            Json(crate::assets::remote_storage::test_webdav_config(&wd).await).into_response()
        }
        "s3" => {
            let existing = st.config.read().await.s3_assets.clone();
            let mut s3: crate::config::S3AssetConfig = match payload.get("s3_assets") {
                Some(v) => match serde_json::from_value(v.clone()) {
                    Ok(c) => c,
                    Err(e) => {
                        return err_resp(StatusCode::BAD_REQUEST, format!("invalid s3_assets: {e}"))
                    }
                },
                None => existing.clone(),
            };
            if s3.secret_access_key.trim().is_empty() || s3.secret_access_key == "***" {
                s3.secret_access_key = existing.secret_access_key;
            }
            Json(crate::assets::remote_storage::test_s3_config(&s3).await).into_response()
        }
        _ => err_resp(
            StatusCode::BAD_REQUEST,
            "kind must be 'local', 'webdav', or 's3'",
        ),
    }
}

// ---- Announcements CRUD ----

fn announcement_to_json(a: &AnnouncementRecord) -> JsonValue {
    json!({
        "id": a.id,
        "title": a.title,
        "body": a.body,
        "content": a.body,
        "banner_path": a.banner_path,
        "category": a.notification_category,
        "notification_tab_category": a.notification_tab_category,
        "notification_category": a.notification_category,
        "is_confirmation": a.is_confirmation,
        "sort_order": a.sort_order,
        "enabled": a.enabled,
        "posting_at": a.posting_at,
        "last_updated_at": a.last_updated_at,
        "start_at": a.start_at,
        "end_at": a.end_at,
        "created_at": a.created_at,
        "updated_at": a.updated_at,
    })
}

async fn list_announcements(State(st): State<AppState>) -> Json<JsonValue> {
    let items: Vec<JsonValue> = st
        .db
        .list_announcements(false)
        .unwrap_or_default()
        .iter()
        .map(announcement_to_json)
        .collect();
    Json(json!({ "ok": true, "announcements": items }))
}

async fn upsert_announcement(
    State(st): State<AppState>,
    Json(payload): Json<JsonValue>,
) -> Response {
    let title = payload
        .get("title")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or("");
    if title.is_empty() {
        return err_resp(StatusCode::BAD_REQUEST, "title is required");
    }
    let id = payload.get("id").and_then(|v| v.as_i64()).unwrap_or(0);
    let existing = if id > 0 {
        st.db.get_announcement(id).ok().flatten()
    } else {
        None
    };
    let now = now_micros();
    let now_iso = Utc::now().to_rfc3339();
    let body = payload
        .get("body")
        .or_else(|| payload.get("content"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let category = payload
        .get("notification_category")
        .or_else(|| payload.get("category"))
        .and_then(|v| v.as_i64())
        .unwrap_or(1);
    let tab_category = payload
        .get("notification_tab_category")
        .and_then(|v| v.as_i64())
        .unwrap_or(1);
    let rec = AnnouncementRecord {
        id,
        title: title.to_string(),
        body,
        banner_path: payload
            .get("banner_path")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        notification_tab_category: tab_category,
        notification_category: category,
        is_confirmation: payload
            .get("is_confirmation")
            .and_then(|v| v.as_bool())
            .unwrap_or(false),
        sort_order: payload
            .get("sort_order")
            .and_then(|v| v.as_i64())
            .unwrap_or(0),
        enabled: payload
            .get("enabled")
            .and_then(|v| v.as_bool())
            .unwrap_or(true),
        posting_at: payload
            .get("posting_at")
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
            .map(str::to_string)
            .or_else(|| existing.as_ref().map(|e| e.posting_at.clone()))
            .unwrap_or_else(|| now_iso.clone()),
        last_updated_at: now_iso,
        start_at: payload
            .get("start_at")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        end_at: payload
            .get("end_at")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        created_at: existing.as_ref().map(|e| e.created_at).unwrap_or(now),
        updated_at: now,
    };
    match st.db.upsert_announcement(&rec) {
        Ok(saved_id) => {
            st.logs
                .info("admin", format!("已保存公告 #{saved_id}: {}", rec.title));
            let saved = st.db.get_announcement(saved_id).ok().flatten();
            Json(json!({
                "ok": true,
                "id": saved_id,
                "announcement": saved.as_ref().map(announcement_to_json),
            }))
            .into_response()
        }
        Err(e) => err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

async fn delete_announcement(State(st): State<AppState>, Path(id): Path<i64>) -> Response {
    match st.db.delete_announcement(id) {
        Ok(true) => {
            st.logs.info("admin", format!("已删除公告 #{id}"));
            Json(json!({ "ok": true })).into_response()
        }
        Ok(false) => err_resp(StatusCode::NOT_FOUND, "announcement not found"),
        Err(e) => err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

async fn toggle_announcement(State(st): State<AppState>, Path(id): Path<i64>) -> Response {
    let Ok(Some(mut rec)) = st.db.get_announcement(id) else {
        return err_resp(StatusCode::NOT_FOUND, "announcement not found");
    };
    rec.enabled = !rec.enabled;
    rec.updated_at = now_micros();
    rec.last_updated_at = Utc::now().to_rfc3339();
    match st.db.upsert_announcement(&rec) {
        Ok(_) => {
            st.logs.info(
                "admin",
                format!("已切换公告 #{id} 状态 -> enabled={}", rec.enabled),
            );
            Json(json!({ "ok": true, "announcement": announcement_to_json(&rec) })).into_response()
        }
        Err(e) => err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

async fn pin_announcement(State(st): State<AppState>, Path(id): Path<i64>) -> Response {
    let Ok(Some(mut rec)) = st.db.get_announcement(id) else {
        return err_resp(StatusCode::NOT_FOUND, "announcement not found");
    };
    rec.sort_order = if rec.sort_order < 0 { 0 } else { -100 };
    rec.updated_at = now_micros();
    rec.last_updated_at = Utc::now().to_rfc3339();
    match st.db.upsert_announcement(&rec) {
        Ok(_) => {
            st.logs.info(
                "admin",
                format!("已更新公告 #{id} 置顶排序 -> {}", rec.sort_order),
            );
            Json(json!({ "ok": true, "announcement": announcement_to_json(&rec) })).into_response()
        }
        Err(e) => err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

// ---- Login Bonuses CRUD ----

fn login_bonus_to_json(lb: &LoginBonusRecord) -> JsonValue {
    let details: JsonValue =
        serde_json::from_str(&lb.details_json).unwrap_or_else(|_| json!([]));
    json!({
        "id": lb.login_bonus_id,
        "login_bonus_id": lb.login_bonus_id,
        "title": lb.title,
        "bonus_type": lb.bonus_type,
        "layout_type": lb.layout_type,
        "start_date": lb.start_date,
        "end_date": lb.end_date,
        "message_template": lb.message_template,
        "background_image_path": lb.background_image_path,
        "cardboard_image_path": lb.cardboard_image_path,
        "logo_image_path": lb.logo_image_path,
        "total_days": lb.total_days,
        "is_loop": lb.is_loop,
        "sort_order": lb.sort_order,
        "details": details,
        "rewards": details,
        "navigation_spine_id": lb.navigation_spine_id,
        "voice_asset_id": lb.voice_asset_id,
        "send_to_inbox": lb.send_to_inbox,
        "enabled": lb.enabled,
        "created_at": lb.created_at,
        "updated_at": lb.updated_at,
    })
}

async fn list_login_bonuses(State(st): State<AppState>) -> Json<JsonValue> {
    let items: Vec<JsonValue> = st
        .db
        .list_login_bonuses(false)
        .unwrap_or_default()
        .iter()
        .map(login_bonus_to_json)
        .collect();
    Json(json!({ "ok": true, "login_bonuses": items }))
}

async fn upsert_login_bonus(
    State(st): State<AppState>,
    Json(payload): Json<JsonValue>,
) -> Response {
    let title = payload
        .get("title")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or("");
    if title.is_empty() {
        return err_resp(StatusCode::BAD_REQUEST, "title is required");
    }
    let id = payload
        .get("login_bonus_id")
        .or_else(|| payload.get("id"))
        .and_then(|v| v.as_i64())
        .unwrap_or(0);
    let existing = if id > 0 {
        st.db.get_login_bonus(id).ok().flatten()
    } else {
        None
    };
    let details_json = parse_rewards_field(
        payload
            .get("details")
            .or_else(|| payload.get("rewards"))
            .or_else(|| payload.get("details_json")),
    );
    let details_len = serde_json::from_str::<Vec<JsonValue>>(&details_json)
        .map(|v| v.len() as i64)
        .unwrap_or(7)
        .max(1);
    let now = now_micros();
    let rec = LoginBonusRecord {
        login_bonus_id: id,
        title: title.to_string(),
        bonus_type: payload
            .get("bonus_type")
            .and_then(|v| v.as_i64())
            .unwrap_or(1),
        layout_type: payload
            .get("layout_type")
            .and_then(|v| v.as_i64())
            .unwrap_or(1),
        start_date: payload
            .get("start_date")
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
            .map(str::to_string)
            .or_else(|| existing.as_ref().map(|e| e.start_date.clone()))
            .unwrap_or_else(|| Utc::now().to_rfc3339()),
        end_date: payload
            .get("end_date")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        message_template: payload
            .get("message_template")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        background_image_path: payload
            .get("background_image_path")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        cardboard_image_path: payload
            .get("cardboard_image_path")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        logo_image_path: payload
            .get("logo_image_path")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        total_days: payload
            .get("total_days")
            .and_then(|v| v.as_i64())
            .unwrap_or(details_len),
        is_loop: payload
            .get("is_loop")
            .and_then(|v| v.as_bool())
            .unwrap_or(true),
        sort_order: payload
            .get("sort_order")
            .and_then(|v| v.as_i64())
            .unwrap_or(0),
        details_json,
        navigation_spine_id: payload
            .get("navigation_spine_id")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        voice_asset_id: payload
            .get("voice_asset_id")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        send_to_inbox: payload
            .get("send_to_inbox")
            .and_then(|v| v.as_bool())
            .unwrap_or(false),
        enabled: payload
            .get("enabled")
            .and_then(|v| v.as_bool())
            .unwrap_or(true),
        created_at: existing.as_ref().map(|e| e.created_at).unwrap_or(now),
        updated_at: now,
    };
    match st.db.upsert_login_bonus(&rec) {
        Ok(saved_id) => {
            st.logs
                .info("admin", format!("已保存签到活动 #{saved_id}: {}", rec.title));
            let saved = st.db.get_login_bonus(saved_id).ok().flatten();
            Json(json!({
                "ok": true,
                "id": saved_id,
                "login_bonus_id": saved_id,
                "login_bonus": saved.as_ref().map(login_bonus_to_json),
            }))
            .into_response()
        }
        Err(e) => err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

async fn delete_login_bonus(State(st): State<AppState>, Path(id): Path<i64>) -> Response {
    match st.db.delete_login_bonus(id) {
        Ok(true) => {
            st.logs.info("admin", format!("已删除签到活动 #{id}"));
            Json(json!({ "ok": true })).into_response()
        }
        Ok(false) => err_resp(StatusCode::NOT_FOUND, "login bonus not found"),
        Err(e) => err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

// ---- CDKeys CRUD ----

fn cdkey_to_json(c: &CdkeyRecord) -> JsonValue {
    let rewards: JsonValue =
        serde_json::from_str(&c.rewards_json).unwrap_or_else(|_| json!([]));
    json!({
        "code": c.code,
        "title": c.title,
        "description": c.description,
        "rewards": rewards,
        "max_uses": c.max_uses,
        "used_count": c.used_count,
        "per_user_limit": c.per_user_limit,
        "expires_at": c.expires_at,
        "enabled": c.enabled,
        "created_at": c.created_at,
        "updated_at": c.updated_at,
    })
}

async fn list_cdkeys(State(st): State<AppState>) -> Json<JsonValue> {
    let items: Vec<JsonValue> = st
        .db
        .list_cdkeys()
        .unwrap_or_default()
        .iter()
        .map(cdkey_to_json)
        .collect();
    Json(json!({ "ok": true, "cdkeys": items }))
}

async fn upsert_cdkey(State(st): State<AppState>, Json(payload): Json<JsonValue>) -> Response {
    let raw_code = payload
        .get("code")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or("");
    let code = if raw_code.is_empty() {
        generate_random_cdkey()
    } else {
        raw_code.to_string()
    };
    let existing = st.db.get_cdkey(&code).ok().flatten();
    let now = now_micros();
    let rewards_json = parse_rewards_field(
        payload
            .get("rewards")
            .or_else(|| payload.get("rewards_json")),
    );
    let rec = CdkeyRecord {
        code: code.clone(),
        title: payload
            .get("title")
            .and_then(|v| v.as_str())
            .unwrap_or("Gift")
            .trim()
            .to_string(),
        description: payload
            .get("description")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string(),
        rewards_json,
        max_uses: payload
            .get("max_uses")
            .and_then(|v| v.as_i64())
            .unwrap_or(100),
        used_count: existing.as_ref().map(|e| e.used_count).unwrap_or(0),
        per_user_limit: payload
            .get("per_user_limit")
            .and_then(|v| v.as_i64())
            .unwrap_or(1),
        expires_at: payload
            .get("expires_at")
            .and_then(|v| v.as_i64())
            .unwrap_or(0),
        enabled: payload
            .get("enabled")
            .and_then(|v| v.as_bool())
            .unwrap_or(true),
        created_at: existing.as_ref().map(|e| e.created_at).unwrap_or(now),
        updated_at: now,
    };
    match st.db.upsert_cdkey(&rec) {
        Ok(()) => {
            st.logs.info("admin", format!("已保存兑换码: {code}"));
            Json(json!({
                "ok": true,
                "code": code,
                "cdkey": cdkey_to_json(&rec),
            }))
            .into_response()
        }
        Err(e) => err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

async fn delete_cdkey(State(st): State<AppState>, Path(code): Path<String>) -> Response {
    match st.db.delete_cdkey(code.trim()) {
        Ok(true) => {
            st.logs.info("admin", format!("已删除兑换码: {code}"));
            Json(json!({ "ok": true })).into_response()
        }
        Ok(false) => err_resp(StatusCode::NOT_FOUND, "cdkey not found"),
        Err(e) => err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

// ---- Web Shop Offers CRUD ----

fn web_shop_offer_to_json(o: &WebShopOfferRecord) -> JsonValue {
    let rewards: JsonValue =
        serde_json::from_str(&o.rewards_json).unwrap_or_else(|_| json!([]));
    json!({
        "id": o.offer_id,
        "offer_id": o.offer_id,
        "title": o.title,
        "description": o.description,
        "category": o.category,
        "price_label": o.price_label,
        "jewel_shop_item_master_id": o.jewel_shop_item_master_id,
        "rewards": rewards,
        "max_claims": o.max_claims_per_user,
        "max_claims_per_user": o.max_claims_per_user,
        "enabled": o.enabled,
        "sort_order": o.sort_order,
        "created_at": o.created_at,
        "updated_at": o.updated_at,
    })
}

async fn list_web_shop_offers(State(st): State<AppState>) -> Json<JsonValue> {
    let items: Vec<JsonValue> = st
        .db
        .list_web_shop_offers(false)
        .unwrap_or_default()
        .iter()
        .map(web_shop_offer_to_json)
        .collect();
    Json(json!({ "ok": true, "offers": items }))
}

async fn upsert_web_shop_offer(
    State(st): State<AppState>,
    Json(payload): Json<JsonValue>,
) -> Response {
    let title = payload
        .get("title")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or("");
    if title.is_empty() {
        return err_resp(StatusCode::BAD_REQUEST, "title is required");
    }
    let id = payload
        .get("offer_id")
        .or_else(|| payload.get("id"))
        .and_then(|v| v.as_i64())
        .unwrap_or(0);
    let existing = if id > 0 {
        st.db.get_web_shop_offer(id).ok().flatten()
    } else {
        None
    };
    let now = now_micros();
    let rewards_json = parse_rewards_field(
        payload
            .get("rewards")
            .or_else(|| payload.get("rewards_json")),
    );
    let max_claims = payload
        .get("max_claims_per_user")
        .or_else(|| payload.get("max_claims"))
        .and_then(|v| v.as_i64())
        .unwrap_or(1);
    let rec = WebShopOfferRecord {
        offer_id: id,
        title: title.to_string(),
        description: payload
            .get("description")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        category: payload
            .get("category")
            .and_then(|v| v.as_str())
            .unwrap_or("general")
            .to_string(),
        price_label: payload
            .get("price_label")
            .and_then(|v| v.as_str())
            .unwrap_or("Free")
            .to_string(),
        jewel_shop_item_master_id: payload
            .get("jewel_shop_item_master_id")
            .and_then(|v| v.as_i64())
            .unwrap_or(0),
        rewards_json,
        max_claims_per_user: max_claims,
        enabled: payload
            .get("enabled")
            .and_then(|v| v.as_bool())
            .unwrap_or(true),
        sort_order: payload
            .get("sort_order")
            .and_then(|v| v.as_i64())
            .unwrap_or(0),
        created_at: existing.as_ref().map(|e| e.created_at).unwrap_or(now),
        updated_at: now,
    };
    match st.db.upsert_web_shop_offer(&rec) {
        Ok(saved_id) => {
            st.logs
                .info("admin", format!("已保存 WebShop 商品 #{saved_id}: {}", rec.title));
            let saved = st.db.get_web_shop_offer(saved_id).ok().flatten();
            Json(json!({
                "ok": true,
                "id": saved_id,
                "offer_id": saved_id,
                "offer": saved.as_ref().map(web_shop_offer_to_json),
            }))
            .into_response()
        }
        Err(e) => err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

async fn delete_web_shop_offer(State(st): State<AppState>, Path(id): Path<i64>) -> Response {
    match st.db.delete_web_shop_offer(id) {
        Ok(true) => {
            st.logs.info("admin", format!("已删除 WebShop 商品 #{id}"));
            Json(json!({ "ok": true })).into_response()
        }
        Ok(false) => err_resp(StatusCode::NOT_FOUND, "offer not found"),
        Err(e) => err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

// ---- Static Media Upload/Delete ----

async fn list_static_media(State(st): State<AppState>) -> Json<JsonValue> {
    let dir = st.config.read().await.static_uploads_dir();
    let mut files = Vec::new();
    if let Ok(rd) = std::fs::read_dir(&dir) {
        for entry in rd.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            let lower = name.to_ascii_lowercase();
            if name.starts_with('.') || lower.ends_with(".gz") || lower.ends_with(".astc") {
                continue;
            }
            if let Ok(meta) = entry.metadata() {
                if meta.is_file() {
                    let has_gz = dir.join(format!("{name}.gz")).is_file();
                    let modified = meta
                        .modified()
                        .ok()
                        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                        .map(|d| d.as_secs() as i64)
                        .unwrap_or(0);
                    files.push(json!({
                        "name": name,
                        "size": meta.len(),
                        "size_bytes": meta.len(),
                        "has_gz": has_gz,
                        "url": format!("/static/{name}"),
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

#[derive(Deserialize)]
struct UploadStaticMediaReq {
    name: String,
    data_base64: String,
}

async fn upload_static_media(
    State(st): State<AppState>,
    Json(req): Json<UploadStaticMediaReq>,
) -> Response {
    let Some(safe_name) = sanitize_media_filename(&req.name) else {
        return err_resp(StatusCode::BAD_REQUEST, "invalid file name");
    };
    let raw = match B64_STD.decode(req.data_base64.trim()) {
        Ok(b) => b,
        Err(e) => return err_resp(StatusCode::BAD_REQUEST, format!("invalid base64: {e}")),
    };
    let (dir, ugc_cfg) = {
        let cfg = st.config.read().await;
        (cfg.static_uploads_dir(), cfg.ugc_storage.clone())
    };
    if let Err(e) = std::fs::create_dir_all(&dir) {
        return err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
    }
    let raw_path = dir.join(&safe_name);
    if let Err(e) = std::fs::write(&raw_path, &raw) {
        return err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
    }
    crate::assets::ugc_storage::ugc_put_bytes_bg(
        ugc_cfg.clone(),
        format!("static_uploads/{safe_name}"),
        raw.clone(),
        None,
    );
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    if let Err(e) = encoder.write_all(&raw) {
        return err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
    }
    let gz_bytes = match encoder.finish() {
        Ok(b) => b,
        Err(e) => return err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    };
    let gz_name = format!("{safe_name}.gz");
    let gz_path = dir.join(&gz_name);
    if let Err(e) = std::fs::write(&gz_path, &gz_bytes) {
        return err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
    }
    crate::assets::ugc_storage::ugc_put_bytes_bg(
        ugc_cfg.clone(),
        format!("static_uploads/{gz_name}"),
        gz_bytes.clone(),
        Some("application/octet-stream"),
    );

    // Pre-encode companion <stem>.astc.gz for official iOS/Android StaticImageLoader
    let lower_name = safe_name.to_ascii_lowercase();
    let stem = [".png", ".jpg", ".jpeg", ".webp"]
        .iter()
        .find_map(|ext| lower_name.strip_suffix(ext).map(|_| &safe_name[..safe_name.len() - ext.len()]));
    let mut astc_gz_size: usize = 0;
    if let Some(stem) = stem {
        match crate::assets::astc_encode::encode_image_bytes_to_astc_gz(&raw, 1024) {
            Ok(astc_gz) => {
                astc_gz_size = astc_gz.len();
                let astc_name = format!("{stem}.astc.gz");
                let astc_path = dir.join(&astc_name);
                if let Err(e) = std::fs::write(&astc_path, &astc_gz) {
                    st.logs.warn("admin", format!("写入 {stem}.astc.gz 失败: {e}"));
                } else {
                    crate::assets::ugc_storage::ugc_put_bytes_bg(
                        ugc_cfg.clone(),
                        format!("static_uploads/{astc_name}"),
                        astc_gz,
                        Some("application/octet-stream"),
                    );
                }
            }
            Err(e) => {
                st.logs.warn("admin", format!("预编码 {safe_name} 为 ASTC 6x6 失败: {e}"));
            }
        }
    }

    st.logs.info(
        "admin",
        format!(
            "已上传静态资源 {} ({} B, gz={} B, astc.gz={} B)",
            safe_name,
            raw.len(),
            gz_bytes.len(),
            astc_gz_size
        ),
    );
    Json(json!({
        "ok": true,
        "name": safe_name,
        "size_bytes": raw.len(),
        "gz_size_bytes": gz_bytes.len(),
        "astc_gz_size_bytes": astc_gz_size,
        "url": format!("/static/{safe_name}"),
    }))
    .into_response()
}

async fn delete_static_media(State(st): State<AppState>, Path(name): Path<String>) -> Response {
    let Some(safe_name) = sanitize_media_filename(&name) else {
        return err_resp(StatusCode::BAD_REQUEST, "invalid file name");
    };
    let (dir, ugc_cfg) = {
        let cfg = st.config.read().await;
        (cfg.static_uploads_dir(), cfg.ugc_storage.clone())
    };
    let raw_path = dir.join(&safe_name);
    let gz_path = dir.join(format!("{safe_name}.gz"));
    if !raw_path.is_file() && !gz_path.is_file() && !ugc_cfg.enabled {
        return err_resp(StatusCode::NOT_FOUND, "static media file not found");
    }
    let _ = std::fs::remove_file(&raw_path);
    let _ = std::fs::remove_file(&gz_path);
    crate::assets::ugc_storage::ugc_delete_bg(
        ugc_cfg.clone(),
        format!("static_uploads/{safe_name}"),
    );
    crate::assets::ugc_storage::ugc_delete_bg(
        ugc_cfg.clone(),
        format!("static_uploads/{safe_name}.gz"),
    );
    let lower_name = safe_name.to_ascii_lowercase();
    for ext in [".png", ".jpg", ".jpeg", ".webp"] {
        if lower_name.ends_with(ext) && safe_name.len() > ext.len() {
            let stem = &safe_name[..safe_name.len() - ext.len()];
            let _ = std::fs::remove_file(dir.join(format!("{stem}.astc.gz")));
            let _ = std::fs::remove_file(dir.join(format!("{stem}.astc")));
            crate::assets::ugc_storage::ugc_delete_bg(
                ugc_cfg.clone(),
                format!("static_uploads/{stem}.astc.gz"),
            );
            crate::assets::ugc_storage::ugc_delete_bg(
                ugc_cfg,
                format!("static_uploads/{stem}.astc"),
            );
            break;
        }
    }
    st.logs.info("admin", format!("已删除静态资源 {safe_name}"));
    Json(json!({ "ok": true })).into_response()
}

// ---- Web Users & Bindings Management ----

async fn list_web_users(State(st): State<AppState>) -> Json<JsonValue> {
    let users = st.db.list_web_users().unwrap_or_default();
    let out: Vec<JsonValue> = users
        .into_iter()
        .map(|u| {
            let bindings = st
                .db
                .list_web_user_bindings(u.web_user_id)
                .unwrap_or_default();
            let enriched_bindings: Vec<JsonValue> = bindings
                .into_iter()
                .map(|b| {
                    let gname = user_display_name(&st, b.game_user_id);
                    json!({
                        "game_user_id": b.game_user_id,
                        "name": gname,
                        "bound_at": b.bound_at,
                        "is_active": u.active_game_user_id == Some(b.game_user_id),
                    })
                })
                .collect();
            json!({
                "web_user_id": u.web_user_id,
                "username": u.username,
                "display_name": u.display_name,
                "email": u.email,
                "email_verified": u.email_verified_at > 0,
                "disabled": u.disabled,
                "active_game_user_id": u.active_game_user_id,
                "role": u.role,
                "created_at": u.created_at,
                "updated_at": u.updated_at,
                "bindings": enriched_bindings,
            })
        })
        .collect();
    Json(json!({ "ok": true, "web_users": out }))
}

#[derive(Deserialize, Default)]
struct ToggleDisableReq {
    disabled: Option<bool>,
}

fn active_admin_count(st: &AppState) -> usize {
    st.db
        .list_web_users()
        .unwrap_or_default()
        .into_iter()
        .filter(|u| u.role == "admin" && !u.disabled)
        .count()
}

async fn toggle_disable_web_user(
    State(st): State<AppState>,
    auth: Option<Extension<AdminAuthInfo>>,
    Path(id): Path<i64>,
    body: Option<Json<ToggleDisableReq>>,
) -> Response {
    let Ok(Some(u)) = st.db.get_web_user_by_id(id) else {
        return err_resp(StatusCode::NOT_FOUND, "web user not found");
    };
    let next_disabled = body
        .and_then(|b| b.0.disabled)
        .unwrap_or(!u.disabled);
    if next_disabled {
        if auth
            .as_ref()
            .and_then(|Extension(a)| a.caller_web_user_id())
            == Some(id)
        {
            return err_resp(
                StatusCode::BAD_REQUEST,
                "cannot disable your own account",
            );
        }
        if u.role == "admin" && !u.disabled && active_admin_count(&st) <= 1 {
            return err_resp(
                StatusCode::BAD_REQUEST,
                "at least one active admin is required",
            );
        }
    }
    match st
        .db
        .set_web_user_disabled(id, next_disabled, now_micros())
    {
        Ok(true) => {
            st.logs.info(
                "admin",
                format!("Web账号 #{id} ({}) disabled={next_disabled}", u.username),
            );
            Json(json!({
                "ok": true,
                "web_user_id": id,
                "disabled": next_disabled,
            }))
            .into_response()
        }
        Ok(false) => err_resp(StatusCode::NOT_FOUND, "web user not found"),
        Err(e) => err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

#[derive(Deserialize)]
struct ResetWebPasswordReq {
    password: String,
}

async fn reset_web_user_password(
    State(st): State<AppState>,
    Path(id): Path<i64>,
    Json(req): Json<ResetWebPasswordReq>,
) -> Response {
    let pw = req.password.trim();
    if pw.len() < 4 {
        return err_resp(
            StatusCode::BAD_REQUEST,
            "password must be at least 4 characters",
        );
    }
    let Ok(Some(u)) = st.db.get_web_user_by_id(id) else {
        return err_resp(StatusCode::NOT_FOUND, "web user not found");
    };
    let hashed = match hash_password(pw) {
        Ok(h) => h,
        Err(e) => return err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    };
    match st
        .db
        .update_web_user_password(id, &hashed, now_micros())
    {
        Ok(true) => {
            st.logs
                .info("admin", format!("已重置 Web 账号 #{} ({}) 密码", id, u.username));
            Json(json!({ "ok": true })).into_response()
        }
        Ok(false) => err_resp(StatusCode::NOT_FOUND, "web user not found"),
        Err(e) => err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

async fn unbind_web_user_game_account(
    State(st): State<AppState>,
    Path((id, game_user_id)): Path<(i64, i64)>,
) -> Response {
    match st
        .db
        .unbind_web_user_game_account(id, game_user_id, now_micros())
    {
        Ok(true) => {
            st.logs.info(
                "admin",
                format!("已解除 Web 账号 #{id} 对游戏账号 #{game_user_id} 的绑定"),
            );
            Json(json!({ "ok": true })).into_response()
        }
        Ok(false) => err_resp(StatusCode::NOT_FOUND, "binding not found"),
        Err(e) => err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

#[derive(Deserialize)]
struct SetWebUserRoleReq {
    role: String,
}

async fn set_web_user_role(
    State(st): State<AppState>,
    auth: Option<Extension<AdminAuthInfo>>,
    Path(id): Path<i64>,
    Json(req): Json<SetWebUserRoleReq>,
) -> Response {
    let role = req.role.trim().to_ascii_lowercase();
    if role != "admin" && role != "player" {
        return err_resp(StatusCode::BAD_REQUEST, "role must be 'admin' or 'player'");
    }
    let Ok(Some(target)) = st.db.get_web_user_by_id(id) else {
        return err_resp(StatusCode::NOT_FOUND, "web user not found");
    };
    if role != "admin" {
        if auth
            .as_ref()
            .and_then(|Extension(a)| a.caller_web_user_id())
            == Some(id)
        {
            return err_resp(
                StatusCode::BAD_REQUEST,
                "cannot remove your own admin role",
            );
        }
        if target.role == "admin" && !target.disabled && active_admin_count(&st) <= 1 {
            return err_resp(
                StatusCode::BAD_REQUEST,
                "at least one active admin is required",
            );
        }
    }
    match st.db.set_web_user_role(id, &role) {
        Ok(true) => {
            st.logs
                .info("admin", format!("已设置 Web 账号 #{id} 角色为 {role}"));
            Json(json!({ "ok": true, "web_user_id": id, "role": role })).into_response()
        }
        Ok(false) => err_resp(StatusCode::NOT_FOUND, "web user not found"),
        Err(e) => err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

#[derive(Deserialize)]
struct SetWebUserEmailReq {
    email: String,
}

async fn set_web_user_email(
    State(st): State<AppState>,
    Path(id): Path<i64>,
    Json(req): Json<SetWebUserEmailReq>,
) -> Response {
    let Ok(Some(u)) = st.db.get_web_user_by_id(id) else {
        return err_resp(StatusCode::NOT_FOUND, "web user not found");
    };
    let raw = req.email.trim();
    let now_us = now_micros();
    if raw.is_empty() {
        match st.db.update_web_user_email(id, "", "", 0, now_us) {
            Ok(true) => {
                st.logs.info(
                    "admin",
                    format!("已解除 Web 账号 #{id} ({}) 的绑定邮箱", u.username),
                );
                return Json(json!({
                    "ok": true,
                    "web_user_id": id,
                    "email": "",
                    "email_verified": false,
                }))
                .into_response();
            }
            Ok(false) => return err_resp(StatusCode::NOT_FOUND, "web user not found"),
            Err(e) => return err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
        }
    }

    let cfg = st.config.read().await.clone();
    let (norm, canon) =
        match normalize_and_validate_email(raw, &cfg.email_verification.allowed_domains) {
            Ok(v) => v,
            Err(msg) => return err_resp(StatusCode::BAD_REQUEST, msg),
        };
    if let Ok(Some(other)) = st.db.get_web_user_by_canonical_email(&canon) {
        if other.web_user_id != id {
            return err_resp(StatusCode::CONFLICT, "this email address is already bound");
        }
    }
    match st
        .db
        .update_web_user_email(id, &norm, &canon, now_us, now_us)
    {
        Ok(true) => {
            st.logs.info(
                "admin",
                format!("已设置 Web 账号 #{id} ({}) 绑定邮箱为 {norm}", u.username),
            );
            Json(json!({
                "ok": true,
                "web_user_id": id,
                "email": norm,
                "email_verified": true,
            }))
            .into_response()
        }
        Ok(false) => err_resp(StatusCode::NOT_FOUND, "web user not found"),
        Err(e) => err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

// ---- Developer Applications & Keys Admin ----

async fn list_developer_applications(State(st): State<AppState>) -> Json<JsonValue> {
    let apps = st.db.list_developer_applications(None).unwrap_or_default();
    let list: Vec<JsonValue> = apps
        .into_iter()
        .map(|a| {
            let wu = st.db.get_web_user_by_id(a.web_user_id).ok().flatten();
            json!({
                "id": a.id,
                "web_user_id": a.web_user_id,
                "username": wu.as_ref().map(|u| u.username.as_str()).unwrap_or(""),
                "display_name": wu.as_ref().map(|u| u.display_name.as_str()).unwrap_or(""),
                "app_name": a.app_name,
                "description": a.description,
                "contact": a.contact,
                "requested_scopes": a.requested_scopes,
                "status": a.status,
                "review_note": a.review_note,
                "rate_limit_per_min": a.rate_limit_per_min,
                "created_at": a.created_at,
                "reviewed_at": a.reviewed_at,
            })
        })
        .collect();
    Json(json!({ "ok": true, "applications": list }))
}

#[derive(Deserialize, Default)]
struct ReviewDeveloperAppReq {
    #[serde(default)]
    review_note: String,
    scopes: Option<String>,
    rate_limit_per_min: Option<i64>,
}

async fn review_developer_app_with_status(
    st: &AppState,
    id: i64,
    status: &str,
    req: ReviewDeveloperAppReq,
) -> Response {
    let clean_scopes = req
        .scopes
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let clean_rate = req.rate_limit_per_min.filter(|&r| r > 0);
    match st.db.review_developer_application(
        id,
        status,
        req.review_note.trim(),
        clean_scopes.as_deref(),
        clean_rate,
        now_micros(),
    ) {
        Ok(true) => {
            st.logs.info(
                "admin",
                format!("开发者申请 #{id} 状态更新为 {status}"),
            );
            let updated = st.db.get_developer_application(id).ok().flatten();
            Json(json!({
                "ok": true,
                "id": id,
                "status": status,
                "application": updated,
            }))
            .into_response()
        }
        Ok(false) => err_resp(StatusCode::NOT_FOUND, "developer application not found"),
        Err(e) => err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

async fn approve_developer_application(
    State(st): State<AppState>,
    Path(id): Path<i64>,
    body: Option<Json<ReviewDeveloperAppReq>>,
) -> Response {
    review_developer_app_with_status(&st, id, "approved", body.map(|b| b.0).unwrap_or_default())
        .await
}

async fn reject_developer_application(
    State(st): State<AppState>,
    Path(id): Path<i64>,
    body: Option<Json<ReviewDeveloperAppReq>>,
) -> Response {
    review_developer_app_with_status(&st, id, "rejected", body.map(|b| b.0).unwrap_or_default())
        .await
}

async fn revoke_developer_application(
    State(st): State<AppState>,
    Path(id): Path<i64>,
    body: Option<Json<ReviewDeveloperAppReq>>,
) -> Response {
    review_developer_app_with_status(&st, id, "revoked", body.map(|b| b.0).unwrap_or_default())
        .await
}

async fn list_developer_keys(State(st): State<AppState>) -> Json<JsonValue> {
    let keys = st.db.list_developer_api_keys(None).unwrap_or_default();
    let list: Vec<JsonValue> = keys
        .into_iter()
        .map(|k| {
            let wu = st.db.get_web_user_by_id(k.web_user_id).ok().flatten();
            let app = st.db.get_developer_application(k.app_id).ok().flatten();
            json!({
                "key_id": k.key_id,
                "web_user_id": k.web_user_id,
                "username": wu.as_ref().map(|u| u.username.as_str()).unwrap_or(""),
                "app_id": k.app_id,
                "app_name": app.as_ref().map(|a| a.app_name.as_str()).unwrap_or(""),
                "name": k.name,
                "key_prefix": k.key_prefix,
                "scopes": k.scopes,
                "enabled": k.enabled,
                "rate_limit_per_min": k.rate_limit_per_min,
                "request_count": k.request_count,
                "last_used_at": k.last_used_at,
                "created_at": k.created_at,
            })
        })
        .collect();
    Json(json!({ "ok": true, "keys": list }))
}

async fn revoke_developer_key_admin(
    State(st): State<AppState>,
    Path(key_id): Path<i64>,
) -> Response {
    match st.db.revoke_developer_api_key(key_id, None) {
        Ok(true) => {
            st.logs
                .info("admin", format!("已吊销开发者 API Key #{key_id}"));
            Json(json!({ "ok": true })).into_response()
        }
        Ok(false) => err_resp(StatusCode::NOT_FOUND, "developer api key not found"),
        Err(e) => err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

// ---- Realtime & Community Moderation ----

async fn list_realtime_rooms(State(st): State<AppState>) -> Json<JsonValue> {
    let snapshots = st.realtime.read().await.list_rooms_snapshot();
    let db_rooms = st.db.list_multi_rooms(false).unwrap_or_default();

    let mut seen: HashMap<String, JsonValue> = HashMap::new();
    for s in snapshots {
        let host_name = user_display_name(&st, s.host_user_id);
        let hall_id_val = s
            .hall_id
            .parse::<i64>()
            .map(JsonValue::from)
            .unwrap_or_else(|_| JsonValue::String(s.hall_id.clone()));
        seen.insert(
            s.hall_id.clone(),
            json!({
                "hall_id": hall_id_val,
                "room_id": s.hall_id,
                "key_code": s.key_code,
                "hall_type": s.hall_type,
                "live_setting_master_id": s.live_setting_master_id,
                "host_user_id": s.host_user_id,
                "host_name": host_name,
                "is_public": s.is_public,
                "status": s.status,
                "selected_music_id": s.selected_music_id,
                "member_count": s.member_count,
                "max_members": 4,
                "members": s.members,
            }),
        );
    }

    for r in db_rooms {
        if seen.contains_key(&r.room_id) {
            continue;
        }
        let members = st.db.list_multi_room_members(&r.room_id).unwrap_or_default();
        let host_name = user_display_name(&st, r.host_user_id);
        let hall_id_val = r
            .room_id
            .parse::<i64>()
            .map(JsonValue::from)
            .unwrap_or_else(|_| JsonValue::String(r.room_id.clone()));
        seen.insert(
            r.room_id.clone(),
            json!({
                "hall_id": hall_id_val,
                "room_id": r.room_id,
                "key_code": r.key_code,
                "hall_type": r.hall_type,
                "live_setting_master_id": r.live_setting_master_id,
                "host_user_id": r.host_user_id,
                "host_name": host_name,
                "is_public": r.is_public,
                "status": r.status,
                "selected_music_id": r.selected_music_id,
                "member_count": members.len(),
                "max_members": 4,
                "members": members,
            }),
        );
    }

    let rooms: Vec<JsonValue> = seen.into_values().collect();
    Json(json!({ "ok": true, "rooms": rooms }))
}

async fn close_realtime_room(
    State(st): State<AppState>,
    Path(hall_id): Path<String>,
) -> Json<JsonValue> {
    let closed_rt = st.realtime.write().await.force_close_room(&hall_id);
    let closed_db = st.db.delete_multi_room(&hall_id).unwrap_or(false);
    st.logs.info(
        "admin",
        format!("强制关闭 Realtime 房间 hall_id={hall_id} (rt={closed_rt}, db={closed_db})"),
    );
    Json(json!({
        "ok": true,
        "hall_id": hall_id,
        "closed": closed_rt || closed_db,
    }))
}

pub(crate) fn collect_circles_from_db(st: &AppState) -> Vec<JsonValue> {
    let uids = st.db.list_account_ids().unwrap_or_default();
    struct CircleAcc {
        data: JsonValue,
        member_count: usize,
    }
    let mut map: BTreeMap<String, CircleAcc> = BTreeMap::new();
    for uid in uids {
        for c in st.db.list_user_circles(uid).unwrap_or_default() {
            let cid = c
                .get("circle_id")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            if cid.is_empty() {
                continue;
            }
            let data = c.get("data").cloned().unwrap_or_else(|| json!({}));
            let entry = map.entry(cid).or_insert_with(|| CircleAcc {
                data,
                member_count: 0,
            });
            entry.member_count += 1;
        }
    }

    map.into_iter()
        .map(|(cid, acc)| {
            let cid_val = cid
                .parse::<i64>()
                .map(JsonValue::from)
                .unwrap_or_else(|_| JsonValue::String(cid.clone()));
            let name = acc
                .data
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let desc = acc
                .data
                .get("description")
                .or_else(|| acc.data.get("introduction"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            json!({
                "circle_id": cid_val,
                "id": cid_val,
                "circle_id_str": cid,
                "name": if name.is_empty() { format!("Circle #{cid}") } else { name },
                "description": desc,
                "member_count": acc.member_count,
                "data": acc.data,
            })
        })
        .collect()
}

async fn list_circles(State(st): State<AppState>) -> Json<JsonValue> {
    let circles = collect_circles_from_db(&st);
    Json(json!({ "ok": true, "circles": circles }))
}

async fn list_circle_chats(
    State(st): State<AppState>,
    Path(circle_id): Path<String>,
) -> Json<JsonValue> {
    let chats: Vec<JsonValue> = st
        .db
        .list_circle_chats(&circle_id, 200)
        .unwrap_or_default()
        .into_iter()
        .map(|c| {
            let sender_name = user_display_name(&st, c.user_id);
            json!({
                "chat_id": c.chat_id,
                "id": c.chat_id,
                "circle_id": c.circle_id,
                "user_id": c.user_id,
                "sender_name": sender_name,
                "chat_type": c.chat_type,
                "message": c.message,
                "content": c.message,
                "stamp_master_id": c.stamp_master_id,
                "created_at": c.created_at,
            })
        })
        .collect();
    Json(json!({ "ok": true, "chats": chats }))
}

async fn delete_circle_chat(
    State(st): State<AppState>,
    Path((circle_id, chat_id)): Path<(String, i64)>,
) -> Response {
    match st.db.delete_circle_chat(&circle_id, chat_id) {
        Ok(true) => {
            st.logs.info(
                "admin",
                format!("已删除社团 {circle_id} 聊天记录 #{chat_id}"),
            );
            Json(json!({ "ok": true })).into_response()
        }
        Ok(false) => err_resp(StatusCode::NOT_FOUND, "circle chat not found"),
        Err(e) => err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

async fn settle_league(State(st): State<AppState>, Path(season_id): Path<i64>) -> Response {
    if season_id <= 0 {
        return err_resp(StatusCode::BAD_REQUEST, "season_id must be positive");
    }
    let board = st
        .db
        .list_league_leaderboard(season_id, 1000)
        .unwrap_or_default();
    let title = format!("[联赛结算] Season #{season_id}");
    let mut reward_count = 0usize;
    let mut recipient_count = 0usize;

    for (idx, (uid, total_score)) in board.iter().enumerate() {
        let rank = idx + 1;
        let jewels = match rank {
            1 => 3000,
            2 | 3 => 2000,
            4..=10 => 1000,
            _ => 500,
        };
        let coins = match rank {
            1 => 500_000,
            2 | 3 => 300_000,
            4..=10 => 150_000,
            _ => 50_000,
        };
        let desc = format!(
            "联赛赛季 #{season_id} 结算：第 {rank} 名（总分 {total_score}）！"
        );
        if let Ok(created) = send_inbox_mail(
            &st.db,
            *uid,
            &[(13, 0, jewels), (12, 0, coins)],
            Some(&title),
            Some(&desc),
            30,
        ) {
            if !created.is_empty() {
                recipient_count += 1;
                reward_count += created.len();
            }
        }
    }

    st.logs.info(
        "admin",
        format!("联赛赛季 #{season_id} 结算完成：向 {recipient_count} 名玩家发放 {reward_count} 封邮件"),
    );
    Json(json!({
        "ok": true,
        "season_id": season_id,
        "recipient_count": recipient_count,
        "reward_count": reward_count,
    }))
    .into_response()
}

// ---- MasterData Browser & Patches ----

async fn list_masterdata_tables(State(st): State<AppState>) -> Json<JsonValue> {
    let tables = st.masterdata.list_table_names().await;
    Json(json!({ "ok": true, "tables": tables }))
}

#[derive(Deserialize)]
struct MasterTableQuery {
    #[serde(default)]
    q: String,
    #[serde(default = "default_table_limit")]
    limit: usize,
}

fn default_table_limit() -> usize {
    50
}

async fn query_masterdata_table(
    State(st): State<AppState>,
    Path(name): Path<String>,
    Query(q): Query<MasterTableQuery>,
) -> Json<JsonValue> {
    let limit = q.limit.clamp(1, 2000);
    let rows = st.masterdata.search_table(&name, &q.q, limit).await;
    Json(json!({
        "ok": true,
        "table_name": name,
        "count": rows.len(),
        "rows": rows,
    }))
}

async fn list_masterdata_patches(State(st): State<AppState>) -> Json<JsonValue> {
    let patches: Vec<JsonValue> = st
        .db
        .list_masterdata_patches(None)
        .unwrap_or_default()
        .into_iter()
        .map(|p| {
            let patch: JsonValue =
                serde_json::from_str(&p.patch_json).unwrap_or_else(|_| json!({}));
            json!({
                "table_name": p.table_name,
                "row_id": p.row_id,
                "patch": patch,
                "updated_at": p.updated_at,
            })
        })
        .collect();
    Json(json!({ "ok": true, "patches": patches }))
}

#[derive(Deserialize)]
struct UpsertMasterPatchReq {
    table_name: String,
    row_id: i64,
    patch: JsonValue,
}

async fn bump_master_and_rebuild(st: &AppState) {
    {
        let mut cfg = st.config.write().await;
        cfg.master_data_publish_timestamp = Utc::now().timestamp();
        let _ = cfg.save();
    }
    let _ = st.masterdata.rebuild_with_overlays(&st.db).await;
}

async fn upsert_masterdata_patch(
    State(st): State<AppState>,
    Json(req): Json<UpsertMasterPatchReq>,
) -> Response {
    let tbl = req.table_name.trim();
    if tbl.is_empty() || !req.patch.is_object() {
        return err_resp(
            StatusCode::BAD_REQUEST,
            "table_name must be non-empty and patch must be a JSON object",
        );
    }
    let patch_str = req.patch.to_string();
    if let Err(e) = st
        .db
        .upsert_masterdata_patch(tbl, req.row_id, &patch_str, now_micros())
    {
        return err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
    }
    bump_master_and_rebuild(&st).await;
    st.logs.info(
        "admin",
        format!("已应用 MasterData 热补丁: {tbl} #{}", req.row_id),
    );
    Json(json!({
        "ok": true,
        "table_name": tbl,
        "row_id": req.row_id,
    }))
    .into_response()
}

async fn delete_masterdata_patch(
    State(st): State<AppState>,
    Path((table, row_id)): Path<(String, i64)>,
) -> Response {
    match st.db.delete_masterdata_patch(&table, row_id) {
        Ok(true) => {
            bump_master_and_rebuild(&st).await;
            st.logs.info(
                "admin",
                format!("已移除 MasterData 热补丁: {table} #{row_id}"),
            );
            Json(json!({ "ok": true })).into_response()
        }
        Ok(false) => err_resp(StatusCode::NOT_FOUND, "masterdata patch not found"),
        Err(e) => err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

// ---- Sensitive Word Self-Maintenance ----

fn refresh_sensitive_words_engine(st: &AppState, cfg: &crate::config::AppConfig) -> JsonValue {
    let filter = SensitiveWordFilter::from_config(cfg);
    let stats = json!(&filter.stats());
    if let Ok(mut guard) = st.sensitive_words.write() {
        *guard = filter;
    }
    stats
}

async fn get_sensitive_words(State(st): State<AppState>) -> Json<JsonValue> {
    let cfg = st.config.read().await.clone();
    let stats = st
        .sensitive_words
        .read()
        .map(|g| g.stats())
        .unwrap_or_else(|e| e.into_inner().stats());
    let file_path = resolve_wordlist_path(&cfg).unwrap_or_else(|| cfg.default_sensitive_words_file());
    let (file_words_preview, file_words_count) = load_external_words_preview(&file_path, 200);
    Json(json!({
        "ok": true,
        "config": cfg.sensitive_word_filter,
        "stats": stats,
        "custom_words": cfg.sensitive_word_filter.custom_words,
        "whitelist_words": cfg.sensitive_word_filter.whitelist_words,
        "file_path": file_path.to_string_lossy(),
        "file_words_preview": file_words_preview,
        "file_words_count": file_words_count,
    }))
}

#[derive(Deserialize)]
struct MutateWordsReq {
    list: String,
    mode: String,
    #[serde(default)]
    words: Vec<String>,
}

async fn mutate_sensitive_words(
    State(st): State<AppState>,
    Json(req): Json<MutateWordsReq>,
) -> Response {
    let mut cleaned_input: Vec<String> = Vec::new();
    for raw in &req.words {
        for part in raw.split(['\n', '\r', ',', '，']) {
            let t = part.trim();
            if !t.is_empty() && !cleaned_input.iter().any(|x| x == t) {
                cleaned_input.push(t.to_string());
            }
        }
    }

    let mut cfg = st.config.read().await.clone();
    let target_list = {
        let is_whitelist = req.list.eq_ignore_ascii_case("whitelist");
        let list = if is_whitelist {
            &mut cfg.sensitive_word_filter.whitelist_words
        } else {
            &mut cfg.sensitive_word_filter.custom_words
        };
        match req.mode.to_ascii_lowercase().as_str() {
            "add" => {
                for w in &cleaned_input {
                    if !list.iter().any(|x| x == w) {
                        list.push(w.clone());
                    }
                }
            }
            "remove" => {
                list.retain(|x| !cleaned_input.iter().any(|r| r == x));
            }
            "replace" => {
                *list = cleaned_input.clone();
            }
            other => return err_resp(StatusCode::BAD_REQUEST, format!("unknown mode: {other}")),
        }
        list.clone()
    };

    if let Err(e) = cfg.save() {
        return err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
    }
    *st.config.write().await = cfg.clone();
    let stats = refresh_sensitive_words_engine(&st, &cfg);
    st.logs.info(
        "admin",
        format!(
            "已维护敏感词库 list={}, mode={}, count={}",
            req.list,
            req.mode,
            target_list.len()
        ),
    );
    Json(json!({
        "ok": true,
        "list": req.list,
        "words": target_list,
        "custom_words": cfg.sensitive_word_filter.custom_words,
        "whitelist_words": cfg.sensitive_word_filter.whitelist_words,
        "stats": stats,
    }))
    .into_response()
}

#[derive(Deserialize)]
struct ImportWordsFileReq {
    content: String,
    #[serde(default = "default_true_ops")]
    append: bool,
    #[serde(default)]
    file_path: Option<String>,
}

fn default_true_ops() -> bool {
    true
}

async fn import_sensitive_words_file(
    State(st): State<AppState>,
    Json(req): Json<ImportWordsFileReq>,
) -> Response {
    let mut cfg = st.config.read().await.clone();
    let target_path = if let Some(ref custom_path) = req.file_path {
        let trimmed = custom_path.trim();
        if trimmed.is_empty() {
            resolve_wordlist_path(&cfg).unwrap_or_else(|| cfg.default_sensitive_words_file())
        } else {
            let data_root = std::path::PathBuf::from(&cfg.data_dir);
            let candidate = std::path::PathBuf::from(trimmed);
            let resolved = if candidate.is_absolute() {
                candidate
            } else {
                data_root.join(trimmed)
            };
            let existing = cfg.sensitive_word_filter.extra_words_file.trim();
            if !resolved.starts_with(&data_root) && resolved.to_string_lossy() != existing {
                return err_resp(
                    StatusCode::BAD_REQUEST,
                    "file_path must reside inside data_dir",
                );
            }
            cfg.sensitive_word_filter.extra_words_file = resolved.to_string_lossy().to_string();
            resolved
        }
    } else {
        let p = resolve_wordlist_path(&cfg).unwrap_or_else(|| cfg.default_sensitive_words_file());
        if cfg.sensitive_word_filter.extra_words_file.trim().is_empty() {
            cfg.sensitive_word_filter.extra_words_file = p.to_string_lossy().to_string();
        }
        p
    };

    if let Some(parent) = target_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }

    let mut lines: Vec<String> = Vec::new();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    if req.append && target_path.is_file() {
        if let Ok(prev) = std::fs::read_to_string(&target_path) {
            for l in prev.lines() {
                let t = l.trim();
                if !t.is_empty() && !t.starts_with('#') && seen.insert(t.to_string()) {
                    lines.push(t.to_string());
                }
            }
        }
    }
    for l in req.content.lines() {
        let t = l.trim();
        if !t.is_empty() && !t.starts_with('#') && seen.insert(t.to_string()) {
            lines.push(t.to_string());
        }
    }

    let final_text = if lines.is_empty() {
        String::new()
    } else {
        format!("{}\n", lines.join("\n"))
    };
    if let Err(e) = std::fs::write(&target_path, final_text) {
        return err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
    }
    let _ = cfg.save();
    *st.config.write().await = cfg.clone();
    let stats = refresh_sensitive_words_engine(&st, &cfg);
    let (file_words, _) = parse_wordlist_text(&lines.join("\n"));
    st.logs.info(
        "admin",
        format!(
            "已导入敏感词库文件 {} ({} 条)",
            target_path.display(),
            lines.len()
        ),
    );
    Json(json!({
        "ok": true,
        "file_path": target_path.to_string_lossy(),
        "file_words_count": lines.len(),
        "imported_words_count": file_words.len(),
        "stats": stats,
    }))
    .into_response()
}

async fn export_sensitive_words_file(State(st): State<AppState>) -> Response {
    let cfg = st.config.read().await.clone();
    let mut out = String::from("# Sirius Sensitive Words Export\n");
    if !cfg.sensitive_word_filter.whitelist_words.is_empty() {
        out.push_str("# Whitelist (! prefix)\n");
        for w in &cfg.sensitive_word_filter.whitelist_words {
            out.push_str(&format!("!{w}\n"));
        }
    }
    if !cfg.sensitive_word_filter.custom_words.is_empty() {
        out.push_str("# Custom words\n");
        for w in &cfg.sensitive_word_filter.custom_words {
            out.push_str(&format!("{w}\n"));
        }
    }
    if let Some(p) = resolve_wordlist_path(&cfg) {
        if let Ok(file_text) = std::fs::read_to_string(&p) {
            if !file_text.trim().is_empty() {
                out.push_str("# External wordlist file\n");
                out.push_str(&file_text);
                if !out.ends_with('\n') {
                    out.push('\n');
                }
            }
        }
    }
    let mut headers = HeaderMap::new();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/plain; charset=utf-8"),
    );
    headers.insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_static("attachment; filename=\"sensitive_words.txt\""),
    );
    (StatusCode::OK, headers, out).into_response()
}

#[derive(Deserialize)]
struct TestSensitiveReq {
    text: String,
}

async fn test_sensitive_words(
    State(st): State<AppState>,
    Json(req): Json<TestSensitiveReq>,
) -> Json<JsonValue> {
    let (enabled, action, res) = {
        let guard = st
            .sensitive_words
            .read()
            .unwrap_or_else(|e| e.into_inner());
        if guard.has_built_trie() {
            (
                guard.is_enabled(),
                guard.action().to_string(),
                Some(guard.check_always(&req.text)),
            )
        } else {
            (guard.is_enabled(), guard.action().to_string(), None)
        }
    };
    let res = match res {
        Some(r) => r,
        None => {
            let cfg = st.config.read().await.clone();
            crate::server::helpers::sensitive_words::SensitiveWordFilter::from_config_force_active(
                &cfg,
            )
            .check_always(&req.text)
        }
    };
    Json(json!({
        "ok": true,
        "enabled": enabled,
        "action": action,
        "hit": res.hit,
        "matched": res.matched,
        "masked": res.masked,
    }))
}

#[derive(Deserialize, Default)]
struct SyncGithubWordsReq {
    #[serde(default)]
    include_tencent: bool,
}

async fn sync_sensitive_words_github(
    State(st): State<AppState>,
    body: Option<Json<SyncGithubWordsReq>>,
) -> Response {
    let include_tencent = body.map(|b| b.0.include_tencent).unwrap_or(false);
    let cfg_ro = st.config.read().await.clone();
    let mirrored_zip = crate::assets::indexer::apply_mirror(
        "https://github.com/konsheng/Sensitive-lexicon/archive/refs/heads/main.zip",
        &cfg_ro.github_mirror,
    );
    let candidate_urls = [
        mirrored_zip,
        "https://api.github.com/repos/konsheng/Sensitive-lexicon/zipball/main".to_string(),
    ];
    let client = match reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(30))
        .user_agent("Sirius-Server/1.0")
        .build()
    {
        Ok(c) => c,
        Err(e) => return err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    };

    let mut zip_bytes: Option<Vec<u8>> = None;
    let mut last_err = String::from("download failed");
    for url in &candidate_urls {
        match client.get(url).send().await {
            Ok(resp) if resp.status().is_success() => match resp.bytes().await {
                Ok(b) if !b.is_empty() => {
                    zip_bytes = Some(b.to_vec());
                    break;
                }
                Ok(_) => last_err = format!("empty response from {url}"),
                Err(e) => last_err = e.to_string(),
            },
            Ok(resp) => last_err = format!("HTTP {} from {url}", resp.status()),
            Err(e) => last_err = e.to_string(),
        }
    }
    let Some(zip_raw) = zip_bytes else {
        return err_resp(StatusCode::BAD_GATEWAY, format!("GitHub sync failed: {last_err}"));
    };

    let eocd = match crate::assets::zip_parser::parse_eocd(&zip_raw, 0) {
        Ok(e) => e,
        Err(e) => return err_resp(StatusCode::BAD_GATEWAY, format!("ZIP parse error: {e}")),
    };
    let cd_start = eocd.cd_offset as usize;
    let cd_end = cd_start.saturating_add(eocd.cd_size as usize);
    let Some(cd_slice) = zip_raw.get(cd_start..cd_end) else {
        return err_resp(StatusCode::BAD_GATEWAY, "ZIP central directory out of range");
    };
    let entries = match crate::assets::zip_parser::parse_central_directory(cd_slice) {
        Ok(v) => v,
        Err(e) => return err_resp(StatusCode::BAD_GATEWAY, format!("ZIP CD error: {e}")),
    };

    let mut files_count = 0usize;
    let mut words_set: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    for entry in entries {
        if !entry.filename.contains("/Vocabulary/") || !entry.filename.ends_with(".txt") {
            continue;
        }
        if !include_tencent && entry.filename.ends_with("零时-Tencent.txt") {
            continue;
        }
        let lh_off = entry.lh_offset as usize;
        let Some(lh_slice) = zip_raw.get(lh_off..) else {
            continue;
        };
        let Ok(lh) = crate::assets::zip_parser::parse_local_header(lh_slice) else {
            continue;
        };
        let data_start = lh_off + lh.data_offset_in_slice;
        let data_end = data_start.saturating_add(entry.comp_size as usize);
        let Some(comp_slice) = zip_raw.get(data_start..data_end) else {
            continue;
        };
        let text = match lh.method {
            0 => String::from_utf8_lossy(comp_slice).into_owned(),
            8 => {
                let mut dec = flate2::read::DeflateDecoder::new(comp_slice);
                let mut buf = Vec::new();
                if std::io::Read::read_to_end(&mut dec, &mut buf).is_err() {
                    continue;
                }
                String::from_utf8_lossy(&buf).into_owned()
            }
            _ => continue,
        };
        files_count += 1;
        for line in text.lines() {
            if let Some(w) =
                crate::server::helpers::sensitive_words::sanitize_lexicon_word(line)
            {
                words_set.insert(w);
            }
        }
    }

    if words_set.is_empty() {
        return err_resp(StatusCode::BAD_GATEWAY, "no valid words parsed from repository");
    }

    let mut cfg = st.config.read().await.clone();
    let target_path = resolve_wordlist_path(&cfg).unwrap_or_else(|| {
        let p = cfg.default_sensitive_words_file();
        cfg.sensitive_word_filter.extra_words_file = p.to_string_lossy().to_string();
        p
    });
    if let Some(parent) = target_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }

    // Preserve any manual `!whitelist` overrides in the existing external file
    let mut existing_whitelist = Vec::new();
    if let Ok(prev) = std::fs::read_to_string(&target_path) {
        let (_, wl) = parse_wordlist_text(&prev);
        existing_whitelist = wl;
    }

    let mut out = String::from("# Synced from https://github.com/konsheng/Sensitive-lexicon (MIT)\n");
    for wl in &existing_whitelist {
        out.push_str(&format!("!{wl}\n"));
    }
    for w in &words_set {
        out.push_str(w);
        out.push('\n');
    }
    if let Err(e) = std::fs::write(&target_path, out) {
        return err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
    }
    let _ = cfg.save();
    *st.config.write().await = cfg.clone();
    let stats = refresh_sensitive_words_engine(&st, &cfg);
    st.logs.info(
        "admin",
        format!(
            "已从 konsheng/Sensitive-lexicon 同步词库 ({files_count} 个文件, {} 条词条)",
            words_set.len()
        ),
    );
    Json(json!({
        "ok": true,
        "source": "konsheng/Sensitive-lexicon",
        "files_count": files_count,
        "imported_words_count": words_set.len(),
        "file_path": target_path.to_string_lossy(),
        "stats": stats,
    }))
    .into_response()
}

async fn reload_sensitive_words(State(st): State<AppState>) -> Json<JsonValue> {
    let cfg = st.config.read().await.clone();
    let stats = refresh_sensitive_words_engine(&st, &cfg);
    Json(json!({ "ok": true, "stats": stats }))
}

// ---- Client Patcher & Distribution ----

async fn get_client_packages_status(State(st): State<AppState>) -> Json<JsonValue> {
    let cfg = st.config.read().await.clone();
    Json(st.client_patcher.status_json(&cfg).await)
}

#[derive(Deserialize)]
struct ClientUploadQuery {
    platform: String,
    filename: Option<String>,
}

async fn upload_client_package(
    State(st): State<AppState>,
    Query(q): Query<ClientUploadQuery>,
    req: Request,
) -> Response {
    use futures_util::StreamExt;
    use tokio::io::AsyncWriteExt;

    let plat = q.platform.trim().to_ascii_lowercase();
    if plat != "android" && plat != "ios" {
        return err_resp(StatusCode::BAD_REQUEST, "platform must be android or ios");
    }

    let raw_name = q
        .filename
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(if plat == "android" {
            "client.xapk"
        } else {
            "client.ipa"
        });
    let Some(clean_name) = sanitize_media_filename(raw_name) else {
        return err_resp(StatusCode::BAD_REQUEST, "invalid filename");
    };
    let lower = clean_name.to_ascii_lowercase();
    let valid_ext = if plat == "android" {
        lower.ends_with(".xapk") || lower.ends_with(".apk")
    } else {
        lower.ends_with(".ipa")
    };
    if !valid_ext {
        return err_resp(
            StatusCode::BAD_REQUEST,
            if plat == "android" {
                "Android package must end with .xapk or .apk"
            } else {
                "iOS package must end with .ipa"
            },
        );
    }

    let mut cfg = st.config.read().await.clone();
    let originals_dir = cfg.clients_originals_dir();
    if let Err(e) = tokio::fs::create_dir_all(&originals_dir).await {
        return err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
    }

    let tmp_name = format!(".upload_{}_{}_{}.tmp", plat, now_micros(), clean_name);
    let tmp_path = originals_dir.join(&tmp_name);
    let mut file = match tokio::fs::File::create(&tmp_path).await {
        Ok(f) => f,
        Err(e) => return err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    };

    const MAX_CLIENT_UPLOAD_BYTES: u64 = 1536 * 1024 * 1024; // 1.5 GiB
    let mut total_written = 0u64;
    let mut stream = req.into_body().into_data_stream();
    while let Some(chunk_res) = stream.next().await {
        let chunk = match chunk_res {
            Ok(c) => c,
            Err(e) => {
                let _ = tokio::fs::remove_file(&tmp_path).await;
                return err_resp(StatusCode::BAD_REQUEST, format!("upload stream error: {e}"));
            }
        };
        total_written += chunk.len() as u64;
        if total_written > MAX_CLIENT_UPLOAD_BYTES {
            let _ = tokio::fs::remove_file(&tmp_path).await;
            return err_resp(StatusCode::PAYLOAD_TOO_LARGE, "client package exceeds 1.5 GiB");
        }
        if let Err(e) = file.write_all(&chunk).await {
            let _ = tokio::fs::remove_file(&tmp_path).await;
            return err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
        }
    }
    if total_written == 0 {
        let _ = tokio::fs::remove_file(&tmp_path).await;
        return err_resp(StatusCode::BAD_REQUEST, "empty upload body");
    }
    if let Err(e) = file.flush().await {
        let _ = tokio::fs::remove_file(&tmp_path).await;
        return err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
    }
    drop(file);

    let dest_path = originals_dir.join(&clean_name);
    // Remove older source files for the same platform so originals_dir stays clean
    if let Ok(mut rd) = tokio::fs::read_dir(&originals_dir).await {
        while let Ok(Some(entry)) = rd.next_entry().await {
            let p = entry.path();
            if p == tmp_path || p == dest_path || !p.is_file() {
                continue;
            }
            let fname = entry.file_name().to_string_lossy().to_ascii_lowercase();
            let same_plat = if plat == "android" {
                fname.ends_with(".xapk") || fname.ends_with(".apk")
            } else {
                fname.ends_with(".ipa")
            };
            if same_plat {
                let _ = tokio::fs::remove_file(&p).await;
            }
        }
    }

    if let Err(e) = tokio::fs::rename(&tmp_path, &dest_path).await {
        let _ = tokio::fs::remove_file(&tmp_path).await;
        return err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
    }

    if plat == "android" {
        cfg.client_patcher.android_source_file = clean_name.clone();
    } else {
        cfg.client_patcher.ios_source_file = clean_name.clone();
    }
    let _ = cfg.save();
    *st.config.write().await = cfg.clone();

    st.logs.info(
        "client_patcher",
        format!("已上传 {plat} 客户端原包: {clean_name} ({total_written} B)，启动后台自动 Patch"),
    );

    if cfg.client_patcher.enabled {
        st.client_patcher.spawn_auto_patch(
            st.config.clone(),
            st.logs.clone(),
            Some(&plat),
            true,
        );
    }

    let mut status = st.client_patcher.status_json(&cfg).await;
    if let Some(m) = status.as_object_mut() {
        m.insert("uploaded_filename".to_string(), json!(clean_name));
        m.insert("uploaded_bytes".to_string(), json!(total_written));
    }
    Json(status).into_response()
}

#[derive(Deserialize, Default)]
struct TriggerPatchReq {
    platform: Option<String>,
    force: Option<bool>,
    sync: Option<bool>,
}

async fn trigger_client_patch(
    State(st): State<AppState>,
    body: Option<Json<TriggerPatchReq>>,
) -> Response {
    let req = body.map(|b| b.0).unwrap_or_default();
    let plat = req
        .platform
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("all")
        .to_ascii_lowercase();
    if !matches!(plat.as_str(), "all" | "android" | "ios") {
        return err_resp(StatusCode::BAD_REQUEST, "platform must be all, android or ios");
    }
    let force = req.force.unwrap_or(true);
    let sync = req.sync.unwrap_or(false);
    let cfg = st.config.read().await.clone();
    if !cfg.client_patcher.enabled {
        return err_resp(StatusCode::BAD_REQUEST, "client_patcher is disabled");
    }

    if sync {
        st.client_patcher
            .run_patch_sync(&cfg, &st.logs, Some(&plat), force)
            .await;
    } else {
        st.client_patcher
            .spawn_auto_patch(st.config.clone(), st.logs.clone(), Some(&plat), force);
    }
    Json(st.client_patcher.status_json(&cfg).await).into_response()
}

async fn delete_client_package(
    State(st): State<AppState>,
    Path(platform): Path<String>,
) -> Response {
    let plat = platform.trim().to_ascii_lowercase();
    if plat != "android" && plat != "ios" {
        return err_resp(StatusCode::BAD_REQUEST, "platform must be android or ios");
    }
    let mut cfg = st.config.read().await.clone();
    if let Err(e) = st.client_patcher.delete_platform_package(&cfg, &plat).await {
        return err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
    }
    if plat == "android" {
        cfg.client_patcher.android_source_file.clear();
    } else {
        cfg.client_patcher.ios_source_file.clear();
    }
    let _ = cfg.save();
    *st.config.write().await = cfg.clone();
    st.logs.info("client_patcher", format!("已删除 {plat} 客户端安装包"));
    Json(st.client_patcher.status_json(&cfg).await).into_response()
}
