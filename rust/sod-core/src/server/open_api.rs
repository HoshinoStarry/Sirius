use crate::db::DeveloperApiKeyRecord;
use crate::server::helpers::game_ops::now_micros;
use crate::server::helpers::user_hash::{hash_id, unhash_id};
use crate::server::player_portal::{
    build_box_for_user, build_gacha_history_for_user, build_scores_for_user,
};
use crate::server::routes::core_routes::AppState;
use axum::extract::{Path, Query, Request, State};
use axum::http::{header, HeaderMap, HeaderValue, Method, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use chrono::Utc;
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex};

#[derive(Clone)]
struct OpenApiState {
    app: AppState,
    rate_windows: Arc<Mutex<HashMap<i64, VecDeque<i64>>>>,
}

pub fn router(app: AppState) -> Router {
    let st = OpenApiState {
        app,
        rate_windows: Arc::new(Mutex::new(HashMap::new())),
    };
    Router::new()
        .route("/open/v1/ping", get(open_ping))
        .route("/open/v1/users/:target/summary", get(open_user_summary))
        .route("/open/v1/users/:target/profile", get(open_user_profile))
        .route("/open/v1/users/:target/scores", get(open_user_scores))
        .route("/open/v1/users/:target/box", get(open_user_box))
        .route(
            "/open/v1/users/:target/gacha-history",
            get(open_user_gacha_history),
        )
        .layer(middleware::from_fn_with_state(st.clone(), open_cors_mw))
        .with_state(st)
}

fn attach_cors_headers(headers: &mut HeaderMap) {
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_ORIGIN,
        HeaderValue::from_static("*"),
    );
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_METHODS,
        HeaderValue::from_static("GET, OPTIONS"),
    );
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_HEADERS,
        HeaderValue::from_static("Content-Type, Authorization, X-Api-Key"),
    );
}

async fn open_cors_mw(
    State(_st): State<OpenApiState>,
    req: Request,
    next: Next,
) -> Response {
    if req.method() == Method::OPTIONS {
        let mut resp = StatusCode::NO_CONTENT.into_response();
        attach_cors_headers(resp.headers_mut());
        return resp;
    }
    let mut resp = next.run(req).await;
    attach_cors_headers(resp.headers_mut());
    resp
}

fn err_resp(status: StatusCode, code: &str, msg: impl Into<String>) -> Response {
    (
        status,
        Json(json!({
            "ok": false,
            "code": code,
            "error": msg.into(),
        })),
    )
        .into_response()
}

fn extract_raw_api_key(headers: &HeaderMap) -> Option<String> {
    if let Some(val) = headers.get("x-api-key").and_then(|v| v.to_str().ok()) {
        let trimmed = val.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
    }
    let auth = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())?
        .trim();
    if auth.len() > 7 && auth[..7].eq_ignore_ascii_case("apikey ") {
        let tok = auth[7..].trim();
        if !tok.is_empty() {
            return Some(tok.to_string());
        }
    }
    if auth.len() > 7 && auth[..7].eq_ignore_ascii_case("bearer ") {
        let tok = auth[7..].trim();
        if !tok.is_empty() {
            return Some(tok.to_string());
        }
    }
    None
}

pub fn sha256_hex(input: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(input.as_bytes());
    hex::encode(hasher.finalize())
}

fn parse_scopes(raw: &str) -> HashSet<String> {
    raw.split(',')
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect()
}

fn authenticate_open_key(
    st: &OpenApiState,
    headers: &HeaderMap,
) -> Result<DeveloperApiKeyRecord, Response> {
    let Some(raw_key) = extract_raw_api_key(headers) else {
        return Err(err_resp(
            StatusCode::UNAUTHORIZED,
            "UNAUTHORIZED",
            "missing api key (use X-Api-Key or Authorization: ApiKey/Bearer)",
        ));
    };
    let key_hash = sha256_hex(&raw_key);
    let key = match st.app.db.find_developer_api_key_by_hash(&key_hash) {
        Ok(Some(k)) => k,
        Ok(None) => {
            return Err(err_resp(
                StatusCode::UNAUTHORIZED,
                "UNAUTHORIZED",
                "invalid api key",
            ))
        }
        Err(e) => {
            return Err(err_resp(
                StatusCode::INTERNAL_SERVER_ERROR,
                "INTERNAL_ERROR",
                e.to_string(),
            ))
        }
    };
    if !key.enabled {
        return Err(err_resp(
            StatusCode::UNAUTHORIZED,
            "UNAUTHORIZED",
            "api key is disabled or revoked",
        ));
    }
    let app = match st.app.db.get_developer_application(key.app_id) {
        Ok(Some(a)) => a,
        Ok(None) => {
            return Err(err_resp(
                StatusCode::UNAUTHORIZED,
                "UNAUTHORIZED",
                "developer application not found",
            ))
        }
        Err(e) => {
            return Err(err_resp(
                StatusCode::INTERNAL_SERVER_ERROR,
                "INTERNAL_ERROR",
                e.to_string(),
            ))
        }
    };
    if app.status != "approved" {
        return Err(err_resp(
            StatusCode::UNAUTHORIZED,
            "UNAUTHORIZED",
            "developer application is not approved",
        ));
    }
    let owner = match st.app.db.get_web_user_by_id(key.web_user_id) {
        Ok(Some(u)) => u,
        Ok(None) => {
            return Err(err_resp(
                StatusCode::UNAUTHORIZED,
                "UNAUTHORIZED",
                "developer owner not found",
            ))
        }
        Err(e) => {
            return Err(err_resp(
                StatusCode::INTERNAL_SERVER_ERROR,
                "INTERNAL_ERROR",
                e.to_string(),
            ))
        }
    };
    if owner.disabled {
        return Err(err_resp(
            StatusCode::FORBIDDEN,
            "FORBIDDEN",
            "developer account is disabled",
        ));
    }

    // Sliding-window 60-second rate limit per key
    let limit = key.rate_limit_per_min.max(1) as usize;
    let now_secs = Utc::now().timestamp();
    {
        let mut windows = st.rate_windows.lock().unwrap();
        let q = windows.entry(key.key_id).or_default();
        while let Some(&ts) = q.front() {
            if ts <= now_secs - 60 {
                q.pop_front();
            } else {
                break;
            }
        }
        if q.len() >= limit {
            return Err((
                StatusCode::TOO_MANY_REQUESTS,
                Json(json!({
                    "ok": false,
                    "code": "RATE_LIMIT_EXCEEDED",
                    "error": "rate limit exceeded",
                    "rate_limit_per_min": limit,
                })),
            )
                .into_response());
        }
        q.push_back(now_secs);
    }

    let _ = st.app.db.touch_developer_api_key_usage(key.key_id, now_micros());
    Ok(key)
}

fn resolve_target_user(
    st: &OpenApiState,
    key: &DeveloperApiKeyRecord,
    target: &str,
    required_scope: &str,
) -> Result<i64, Response> {
    let key_scopes = parse_scopes(&key.scopes);
    if !key_scopes.contains(required_scope) {
        return Err(err_resp(
            StatusCode::FORBIDDEN,
            "INSUFFICIENT_SCOPE",
            format!("api key lacks required scope '{required_scope}'"),
        ));
    }

    let trimmed = target.trim();
    let uid_opt = trimmed
        .parse::<i64>()
        .ok()
        .filter(|&id| st.app.db.get_account_by_id(id).ok().flatten().is_some())
        .or_else(|| {
            unhash_id(trimmed)
                .or_else(|| st.app.db.get_user_id_by_hash(trimmed).ok().flatten())
                .filter(|&id| st.app.db.get_account_by_id(id).ok().flatten().is_some())
        });

    let Some(uid) = uid_opt else {
        return Err(err_resp(
            StatusCode::NOT_FOUND,
            "NOT_FOUND",
            "target user not found",
        ));
    };

    let allow = st
        .app
        .db
        .get_user_kv(uid, "allow_third_party_read")
        .ok()
        .flatten()
        .as_deref()
        == Some("1");
    if !allow {
        return Err(err_resp(
            StatusCode::FORBIDDEN,
            "THIRD_PARTY_ACCESS_DENIED",
            "user has not enabled third-party data access",
        ));
    }

    let user_scopes_raw = st
        .app
        .db
        .get_user_kv(uid, "third_party_scopes")
        .ok()
        .flatten()
        .unwrap_or_default();
    let user_scopes = parse_scopes(&user_scopes_raw);
    if !user_scopes.contains(required_scope) {
        return Err(err_resp(
            StatusCode::FORBIDDEN,
            "THIRD_PARTY_ACCESS_DENIED",
            format!("user has not consented to scope '{required_scope}'"),
        ));
    }

    Ok(uid)
}

async fn open_ping(State(st): State<OpenApiState>, headers: HeaderMap) -> Response {
    let key = match authenticate_open_key(&st, &headers) {
        Ok(k) => k,
        Err(resp) => return resp,
    };
    let mut scopes: Vec<String> = parse_scopes(&key.scopes).into_iter().collect();
    scopes.sort();
    Json(json!({
        "ok": true,
        "app_id": key.app_id,
        "key_id": key.key_id,
        "key_prefix": key.key_prefix,
        "scopes": scopes,
        "rate_limit_per_min": key.rate_limit_per_min,
    }))
    .into_response()
}

async fn open_user_summary(
    State(st): State<OpenApiState>,
    headers: HeaderMap,
    Path(target): Path<String>,
) -> Response {
    let key = match authenticate_open_key(&st, &headers) {
        Ok(k) => k,
        Err(resp) => return resp,
    };
    let uid = match resolve_target_user(&st, &key, &target, "profile") {
        Ok(id) => id,
        Err(resp) => return resp,
    };
    let Ok(Some(acct)) = st.app.db.get_account_by_id(uid) else {
        return err_resp(StatusCode::NOT_FOUND, "NOT_FOUND", "user not found");
    };
    let hash_user_id = st
        .app
        .db
        .get_hash_id_for_user(uid)
        .ok()
        .flatten()
        .unwrap_or_else(|| hash_id(uid));
    let user_obj = st
        .app
        .db
        .get_user_object(uid, "User", uid)
        .ok()
        .flatten()
        .unwrap_or_else(|| json!({}));
    let prof_obj = st
        .app
        .db
        .get_user_object(uid, "UserProfile", uid)
        .ok()
        .flatten()
        .unwrap_or_else(|| json!({}));
    let lives = st.app.db.get_user_objects(uid, "Live").unwrap_or_default();
    let ap_count = lives
        .iter()
        .filter(|l| l.get("clearLamp").and_then(|v| v.as_i64()).unwrap_or(0) >= 6)
        .count();
    let fc_count = lives
        .iter()
        .filter(|l| l.get("clearLamp").and_then(|v| v.as_i64()).unwrap_or(0) >= 2)
        .count();
    let clear_count = lives
        .iter()
        .filter(|l| l.get("clearLamp").and_then(|v| v.as_i64()).unwrap_or(0) >= 1)
        .count();

    Json(json!({
        "ok": true,
        "user_id": uid,
        "hash_user_id": hash_user_id,
        "platform": acct.platform,
        "name": prof_obj.get("name").and_then(|v| v.as_str()).unwrap_or("Actor"),
        "introduction": prof_obj.get("introduction").and_then(|v| v.as_str()).unwrap_or(""),
        "player_rank": user_obj.get("playerRank").and_then(|v| v.as_i64()).unwrap_or(1),
        "player_rate": prof_obj.get("playerRate").and_then(|v| v.as_f64()).unwrap_or(0.0),
        "total_sp_count": prof_obj.get("totalSpCount").and_then(|v| v.as_i64()).unwrap_or(0),
        "score_stats": {
            "ap_count": ap_count,
            "fc_count": fc_count,
            "clear_count": clear_count,
            "total_plays": lives.len(),
        },
    }))
    .into_response()
}

async fn open_user_profile(
    State(st): State<OpenApiState>,
    headers: HeaderMap,
    Path(target): Path<String>,
) -> Response {
    let key = match authenticate_open_key(&st, &headers) {
        Ok(k) => k,
        Err(resp) => return resp,
    };
    let uid = match resolve_target_user(&st, &key, &target, "profile") {
        Ok(id) => id,
        Err(resp) => return resp,
    };
    let hash_user_id = st
        .app
        .db
        .get_hash_id_for_user(uid)
        .ok()
        .flatten()
        .unwrap_or_else(|| hash_id(uid));
    let user_obj = st
        .app
        .db
        .get_user_object(uid, "User", uid)
        .ok()
        .flatten()
        .unwrap_or_else(|| json!({}));
    let prof_obj = st
        .app
        .db
        .get_user_object(uid, "UserProfile", uid)
        .ok()
        .flatten()
        .unwrap_or_else(|| json!({}));
    Json(json!({
        "ok": true,
        "user_id": uid,
        "hash_user_id": hash_user_id,
        "profile": {
            "name": prof_obj.get("name").and_then(|v| v.as_str()).unwrap_or("Actor"),
            "introduction": prof_obj.get("introduction").and_then(|v| v.as_str()).unwrap_or(""),
            "rank": user_obj.get("playerRank").and_then(|v| v.as_i64()).unwrap_or(1),
            "player_rate": prof_obj.get("playerRate").and_then(|v| v.as_f64()).unwrap_or(0.0),
            "total_sp_count": prof_obj.get("totalSpCount").and_then(|v| v.as_i64()).unwrap_or(0),
            "is_public_player_rate": prof_obj.get("isPublicPlayerRate").and_then(|v| v.as_bool()).unwrap_or(false),
            "main_character_master_id": prof_obj.get("mainCharacterMasterId").and_then(|v| v.as_i64()),
            "trophy_id1": prof_obj.get("mTrophyId1").and_then(|v| v.as_i64()),
            "trophy_id2": prof_obj.get("mTrophyId2").and_then(|v| v.as_i64()),
            "trophy_id3": prof_obj.get("mTrophyId3").and_then(|v| v.as_i64()),
        },
    }))
    .into_response()
}

#[derive(Deserialize)]
struct OpenScoresQuery {
    difficulty: Option<i64>,
}

async fn open_user_scores(
    State(st): State<OpenApiState>,
    headers: HeaderMap,
    Path(target): Path<String>,
    Query(q): Query<OpenScoresQuery>,
) -> Response {
    let key = match authenticate_open_key(&st, &headers) {
        Ok(k) => k,
        Err(resp) => return resp,
    };
    let uid = match resolve_target_user(&st, &key, &target, "scores") {
        Ok(id) => id,
        Err(resp) => return resp,
    };
    let scores = build_scores_for_user(&st.app, uid, q.difficulty).await;
    Json(json!({
        "ok": true,
        "user_id": uid,
        "scores": scores,
    }))
    .into_response()
}

#[derive(Deserialize)]
struct OpenBoxQuery {
    #[serde(default = "default_open_box_cat")]
    category: String,
}

fn default_open_box_cat() -> String {
    "characters".to_string()
}

async fn open_user_box(
    State(st): State<OpenApiState>,
    headers: HeaderMap,
    Path(target): Path<String>,
    Query(q): Query<OpenBoxQuery>,
) -> Response {
    let key = match authenticate_open_key(&st, &headers) {
        Ok(k) => k,
        Err(resp) => return resp,
    };
    let uid = match resolve_target_user(&st, &key, &target, "box") {
        Ok(id) => id,
        Err(resp) => return resp,
    };
    let cat = q.category.trim().to_ascii_lowercase();
    let (items, total_master) = build_box_for_user(&st.app, uid, &cat).await;
    Json(json!({
        "ok": true,
        "user_id": uid,
        "category": cat,
        "owned_count": items.len(),
        "total_master": total_master,
        "items": items,
    }))
    .into_response()
}

async fn open_user_gacha_history(
    State(st): State<OpenApiState>,
    headers: HeaderMap,
    Path(target): Path<String>,
) -> Response {
    let key = match authenticate_open_key(&st, &headers) {
        Ok(k) => k,
        Err(resp) => return resp,
    };
    let uid = match resolve_target_user(&st, &key, &target, "gacha") {
        Ok(id) => id,
        Err(resp) => return resp,
    };
    let histories = build_gacha_history_for_user(&st.app, uid).await;
    Json(json!({
        "ok": true,
        "user_id": uid,
        "histories": histories,
    }))
    .into_response()
}
