use crate::db::{CustomChartRecord, WebUserRow};
use crate::server::content_admin::{
    allocate_custom_music_id, chart_audio_download_response, chart_raw_csv_response,
    decode_chart_cover_image, process_chart_audio_conversion, write_chart_cover_image,
    ChartDifficultyInput,
};
use crate::server::helpers::email_auth::{
    build_email_login_url, create_email_login_token, generate_6digit_code, hash_email_code,
    normalize_and_validate_email, resolve_portal_base_url, send_verification_email,
    verify_email_login_token, verify_turnstile_token,
};
use crate::server::helpers::auth::{
    current_web_user_id, decode_web_jwt, ensure_takeover_totp_secret, generate_takeover_totp_at,
    has_effective_static_takeover_password, list_user_devices, make_web_jwt, register_account,
    rename_user_device, revoke_all_user_devices, revoke_guest_takeover_password,
    revoke_user_device, verify_static_takeover_password, verify_takeover_totp,
    TAKEOVER_TOTP_PERIOD_SECS,
};
use crate::server::helpers::crypto::{decrypt_notation, encrypt_notation};
use crate::server::helpers::game_ops::{
    ensure_music_bookmarked, grant_things, is_event_active, now_micros,
    remove_music_bookmark_bit1, send_inbox_mail, unlock_all_music_for_user,
};
use crate::server::helpers::passkey::{
    consume_challenge, create_challenge, resolve_rp_and_origin,
    verify_authentication_response, verify_registration_response,
};
use crate::server::helpers::password::{hash_password, verify_password};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use crate::server::helpers::sensitive_words::check_sensitive_text;
use crate::server::helpers::user_hash::{hash_id, unhash_id};
use crate::server::ops_admin::collect_circles_from_db;
use crate::server::routes::core_routes::{is_within_rfc3339_window, AppState};
use crate::server::routes::friends_routes::{load_friend_state, resolve_user_id_str, save_friend_state};
use crate::server::user_admin::{
    build_user_export_bundle, build_user_summary, build_user_zip_bytes,
    import_save_json_to_new_game_account, max_enhance_for_user, set_user_takeover_password,
    validate_save_json_for_import,
};
use crate::vpn::lan_dns::detect_lan_ipv4;
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Path, Query, Request, State};
use axum::http::{header, HeaderMap, HeaderValue, Method, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use base64::{engine::general_purpose::STANDARD as B64_STD, Engine as _};
use chrono::Utc;
use rand::RngCore;
use serde::Deserialize;
use serde_json::{json, Value as JsonValue};
use std::collections::{HashMap, HashSet};

pub fn router(state: AppState) -> Router {
    let public_routes = Router::new()
        .route("/_player/public/info", get(public_info))
        .route("/_player/public/announcements", get(public_announcements))
        .route(
            "/_player/public/sensitive-words/check",
            post(public_check_sensitive_words),
        )
        .route("/_player/public/certs/ca.crt", get(public_download_ca))
        .route(
            "/_player/public/certs/sod.mobileconfig",
            get(public_download_mobileconfig),
        )
        .route("/_player/public/clients", get(public_clients_list))
        .route("/_player/public/clients/:platform", get(public_download_client))
        .route("/_player/public/leaderboards", get(public_leaderboards))
        .route("/_player/public/multilive/rooms", get(public_multilive_rooms))
        .route("/_player/public/charts", get(public_charts))
        .route("/_player/public/charts/:id/preview", get(public_chart_preview))
        .route("/_player/public/charts/:id/raw", get(public_chart_raw))
        .route("/_player/public/charts/:id/audio", get(public_chart_audio))
        .route(
            "/_player/public/charts/:id/download",
            get(public_chart_download),
        )
        .route("/_player/public/circles", get(public_circles))
        .route("/_player/public/albums", get(public_albums))
        .route("/_player/public/profile/:user_id", get(public_profile))
        .route("/_player/assets/image/:kind/:id", get(serve_game_asset_image))
        .route("/_player/assets/ab/list", get(ab_list_assets))
        .route("/_player/assets/ab/raw", get(ab_raw_bundle))
        .route("/_player/assets/ab/texture", get(ab_texture_png))
        .route(
            "/_player/assets/ab/decode-texture",
            post(ab_decode_texture).layer(DefaultBodyLimit::max(16 * 1024 * 1024)),
        )
        .route(
            "/_player/auth/register",
            post(auth_register).layer(DefaultBodyLimit::max(16 * 1024 * 1024)),
        )
        .route("/_player/auth/send-email-code", post(auth_send_email_code))
        .route("/_player/auth/reset-password", post(auth_reset_password))
        .route("/_player/auth/login", post(auth_login))
        .route("/_player/auth/login-email", post(auth_login_email))
        .route("/_player/auth/passkey/login/start", post(auth_passkey_login_start))
        .route("/_player/auth/passkey/login/finish", post(auth_passkey_login_finish))
        .route(
            "/_player/auth/login-with-takeover",
            post(auth_login_with_takeover),
        )
        .with_state(state.clone());

    let protected_routes = Router::new()
        .route("/_player/auth/me", get(auth_me))
        .route("/_player/auth/password", post(auth_change_password))
        .route("/_player/auth/email/bind", post(auth_bind_email))
        .route("/_player/auth/passkey/list", get(auth_passkey_list))
        .route("/_player/auth/passkey/register/start", post(auth_passkey_register_start))
        .route("/_player/auth/passkey/register/finish", post(auth_passkey_register_finish))
        .route("/_player/auth/passkey/:id", delete(auth_passkey_delete))
        .route("/_player/bindings", get(list_bindings))
        .route("/_player/bindings/link", post(link_binding))
        .route(
            "/_player/bindings/create-game-account",
            post(create_game_account_binding),
        )
        .route(
            "/_player/bindings/import-save",
            post(import_save_binding).layer(DefaultBodyLimit::max(16 * 1024 * 1024)),
        )
        .route("/_player/bindings/active", post(set_active_binding))
        .route("/_player/bindings/:game_user_id", delete(delete_binding))
        .route(
            "/_player/bindings/:game_user_id/takeover-code",
            get(get_binding_takeover_code),
        )
        .route(
            "/_player/bindings/:game_user_id/takeover-password",
            post(set_binding_takeover_password),
        )
        .route("/_player/me/summary", get(me_summary))
        .route("/_player/me/devices", get(me_list_devices))
        .route(
            "/_player/me/devices/:device_id/rename",
            post(me_rename_device),
        )
        .route(
            "/_player/me/devices/:device_id/revoke",
            post(me_revoke_device),
        )
        .route("/_player/me/devices/revoke-all", post(me_revoke_all_devices))
        .route("/_player/me/profile", post(me_update_profile))
        .route(
            "/_player/me/privacy",
            get(me_get_privacy).post(me_set_privacy),
        )
        .route("/_player/me/scores", get(me_scores))
        .route("/_player/me/box", get(me_box))
        .route("/_player/me/gacha-history", get(me_gacha_history))
        .route("/_player/me/export", get(me_export))
        .route("/_player/me/cdkey/redeem", post(me_redeem_cdkey))
        .route("/_player/me/web-shop", get(me_web_shop))
        .route(
            "/_player/me/web-shop/:offer_id/claim",
            post(me_claim_web_shop),
        )
        .route(
            "/_player/me/charts/submit",
            post(me_submit_chart).layer(DefaultBodyLimit::max(40 * 1024 * 1024)),
        )
        .route("/_player/me/charts/pushed", get(me_list_pushed_charts))
        .route(
            "/_player/me/charts/:chart_id/push",
            post(me_push_chart).delete(me_unpush_chart),
        )
        .route("/_player/me/sandbox-action", post(me_sandbox_action))
        .route("/_player/me/friends", get(me_friends_overview))
        .route("/_player/me/friends/search", get(me_friends_search))
        .route("/_player/me/friends/request", post(me_friends_send_request))
        .route("/_player/me/friends/accept", post(me_friends_accept))
        .route("/_player/me/friends/deny", post(me_friends_deny))
        .route("/_player/me/friends/cancel", post(me_friends_cancel))
        .route("/_player/me/friends/remove", post(me_friends_remove))
        .route("/_player/me/friends/favorite", post(me_friends_favorite))
        .route("/_player/me/friends/block", post(me_friends_block))
        .route("/_player/me/friends/unblock", post(me_friends_unblock))
        .route("/_player/developer/status", get(developer_status))
        .route("/_player/developer/apply", post(developer_apply))
        .route("/_player/developer/keys", post(developer_create_key))
        .route(
            "/_player/developer/keys/:key_id",
            delete(developer_revoke_key),
        )
        .with_state(state.clone());

    public_routes
        .merge(protected_routes)
        .layer(middleware::from_fn_with_state(state, portal_cors_and_gate))
}

fn attach_cors_headers(headers: &mut HeaderMap) {
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_ORIGIN,
        HeaderValue::from_static("*"),
    );
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_METHODS,
        HeaderValue::from_static("GET, POST, PATCH, DELETE, OPTIONS"),
    );
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_HEADERS,
        HeaderValue::from_static("Content-Type, Authorization"),
    );
    headers.insert(
        header::ACCESS_CONTROL_EXPOSE_HEADERS,
        HeaderValue::from_static("Content-Disposition, Content-Length"),
    );
}

async fn portal_cors_and_gate(
    State(st): State<AppState>,
    req: Request,
    next: Next,
) -> Response {
    if req.method() == Method::OPTIONS {
        let mut resp = StatusCode::NO_CONTENT.into_response();
        attach_cors_headers(resp.headers_mut());
        return resp;
    }

    let path = req.uri().path();
    if path != "/_player/public/info"
        && !path.starts_with("/_player/assets/")
        && !path.starts_with("/_player/public/clients")
    {
        let enabled = st.config.read().await.player_portal.enabled;
        if !enabled {
            let mut resp = (
                StatusCode::SERVICE_UNAVAILABLE,
                Json(json!({ "ok": false, "error": "player portal is disabled" })),
            )
                .into_response();
            attach_cors_headers(resp.headers_mut());
            return resp;
        }
    }

    let mut resp = next.run(req).await;
    attach_cors_headers(resp.headers_mut());
    resp
}

fn err_resp(status: StatusCode, msg: impl Into<String>) -> Response {
    (
        status,
        Json(json!({ "ok": false, "error": msg.into() })),
    )
        .into_response()
}

fn apply_portal_sensitive_check(st: &AppState, text: &str) -> Result<String, Response> {
    check_sensitive_text(st, text).map_err(|_matched| {
        (
            StatusCode::BAD_REQUEST,
            Json(json!({
                "ok": false,
                "error_code": "SENSITIVE_WORD_BLOCKED",
                "error": "操作失败",
            })),
        )
            .into_response()
    })
}

async fn public_check_sensitive_words(
    State(st): State<AppState>,
    Json(payload): Json<JsonValue>,
) -> Json<JsonValue> {
    let text = payload.get("text").and_then(|v| v.as_str()).unwrap_or("");
    let guard = st
        .sensitive_words
        .read()
        .unwrap_or_else(|e| e.into_inner());
    let res = guard.check(text);
    Json(json!({
        "ok": true,
        "enabled": guard.is_enabled(),
        "mode": guard.action(),
        "clean": !res.hit,
        "filtered": res.masked,
    }))
}

async fn require_web_user(st: &AppState, headers: &HeaderMap) -> Result<WebUserRow, Response> {
    let secret = st.config.read().await.jwt_secret.clone();
    let Some(wid) = current_web_user_id(headers, &secret) else {
        return Err(err_resp(
            StatusCode::UNAUTHORIZED,
            "unauthorized: valid web jwt required",
        ));
    };
    let user = match st.db.get_web_user_by_id(wid) {
        Ok(Some(u)) => u,
        Ok(None) => return Err(err_resp(StatusCode::UNAUTHORIZED, "web user not found")),
        Err(e) => return Err(err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string())),
    };
    if user.disabled {
        return Err(err_resp(
            StatusCode::FORBIDDEN,
            "web account has been disabled",
        ));
    }
    Ok(user)
}

fn require_active_game_user(st: &AppState, web_user: &WebUserRow) -> Result<i64, Response> {
    let Some(gid) = web_user.active_game_user_id else {
        return Err(err_resp(
            StatusCode::BAD_REQUEST,
            "no active game account bound to this web user",
        ));
    };
    let owner = st
        .db
        .get_binding_owner(gid)
        .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    if owner != Some(web_user.web_user_id) {
        return Err(err_resp(
            StatusCode::FORBIDDEN,
            "active game account is not bound to this web user",
        ));
    }
    if st
        .db
        .get_account_by_id(gid)
        .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .is_none()
    {
        return Err(err_resp(StatusCode::NOT_FOUND, "game account not found"));
    }
    Ok(gid)
}

fn build_enriched_bindings(st: &AppState, web_user: &WebUserRow) -> Vec<JsonValue> {
    let rows = st
        .db
        .list_web_user_bindings(web_user.web_user_id)
        .unwrap_or_default();
    rows.into_iter()
        .map(|b| {
            let gid = b.game_user_id;
            let user_obj = st
                .db
                .get_user_object(gid, "User", gid)
                .ok()
                .flatten()
                .unwrap_or_else(|| json!({}));
            let prof_obj = st
                .db
                .get_user_object(gid, "UserProfile", gid)
                .ok()
                .flatten()
                .unwrap_or_else(|| json!({}));
            let hash_user_id = st
                .db
                .get_hash_id_for_user(gid)
                .ok()
                .flatten()
                .unwrap_or_else(|| hash_id(gid));
            let name = prof_obj
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or("Actor")
                .to_string();
            let rank = user_obj
                .get("playerRank")
                .and_then(|v| v.as_i64())
                .unwrap_or(1);
            let player_rate = prof_obj
                .get("playerRate")
                .and_then(|v| v.as_f64())
                .unwrap_or(0.0);
            let main_char_id = prof_obj
                .get("mainCharacterMasterId")
                .and_then(|v| v.as_i64());
            json!({
                "game_user_id": gid,
                "bound_at": b.bound_at,
                "is_active": web_user.active_game_user_id == Some(gid),
                "name": name,
                "rank": rank,
                "player_rate": player_rate,
                "main_character_master_id": main_char_id,
                "hash_user_id": hash_user_id,
            })
        })
        .collect()
}

fn web_user_json(st: &AppState, web_user: &WebUserRow) -> JsonValue {
    let bindings = build_enriched_bindings(st, web_user);
    json!({
        "web_user_id": web_user.web_user_id,
        "username": web_user.username,
        "display_name": web_user.display_name,
        "disabled": web_user.disabled,
        "active_game_user_id": web_user.active_game_user_id,
        "role": web_user.role,
        "email": web_user.email,
        "email_verified": web_user.email_verified_at > 0,
        "created_at": web_user.created_at,
        "updated_at": web_user.updated_at,
        "bindings": bindings,
    })
}

fn parse_rewards_tuples(rewards_json: &str) -> (JsonValue, Vec<(i64, i64, i64)>) {
    let val: JsonValue = serde_json::from_str(rewards_json).unwrap_or_else(|_| json!([]));
    let mut items = Vec::new();
    if let Some(arr) = val.as_array() {
        for r in arr {
            let tt = r.get("thing_type").and_then(|v| v.as_i64()).unwrap_or(13);
            let ti = r.get("thing_id").and_then(|v| v.as_i64()).unwrap_or(0);
            let tq = r
                .get("thing_quantity")
                .or_else(|| r.get("quantity"))
                .and_then(|v| v.as_i64())
                .unwrap_or(1);
            if tq > 0 {
                items.push((tt, ti, tq));
            }
        }
    }
    (val, items)
}

fn lamp_label(clear_lamp: i64) -> &'static str {
    match clear_lamp {
        6.. => "AP",
        2..=5 => "FC",
        1 => "Clear",
        _ => "Played",
    }
}

// ---- Public Endpoints ----

async fn public_info(State(st): State<AppState>) -> Json<JsonValue> {
    let cfg = st.config.read().await.clone();
    let (online_realtime_conns, rt_rooms_len) = {
        let rt = st.realtime.read().await;
        (rt.active_connection_count(), rt.list_rooms_snapshot().len())
    };
    let db_rooms_len = st.db.list_multi_rooms(false).map(|v| v.len()).unwrap_or(0);
    let active_rooms = rt_rooms_len.max(db_rooms_len);
    let total_users = st.db.list_account_ids().map(|v| v.len()).unwrap_or(0);
    let active_events = st
        .db
        .list_custom_events()
        .map(|evs| evs.into_iter().filter(is_event_active).count())
        .unwrap_or(0);
    let active_gachas = st.masterdata.get_table("GachaMaster").await.len();
    let lan_ip = if !cfg.lan_ip_override.trim().is_empty() {
        cfg.lan_ip_override.trim().to_string()
    } else {
        detect_lan_ipv4().to_string()
    };

    let client_downloads = st.client_patcher.public_clients_json(&cfg).await;

    Json(json!({
        "ok": true,
        "server_version": cfg.server_version,
        "asset_version": cfg.asset_version,
        "online_realtime_conns": online_realtime_conns,
        "active_rooms": active_rooms,
        "total_users": total_users,
        "active_events": active_events,
        "active_gachas": active_gachas,
        "require_web_takeover_login": cfg.require_web_takeover_login,
        "portal": cfg.player_portal,
        "client_downloads": client_downloads,
        "lan_dns_port": cfg.lan_dns_port,
        "http_port": if cfg.lan_enabled { cfg.lan_http_port } else { cfg.http_port },
        "https_port": if cfg.lan_enabled { cfg.lan_https_port } else { cfg.https_port },
        "realtime_port": if cfg.lan_enabled { cfg.lan_realtime_port } else { cfg.realtime_port },
        "lan_ip": lan_ip,
        "email_verification": {
            "enabled": cfg.email_verification.enabled,
            "require_on_register": cfg.email_verification.require_on_register,
            "allowed_domains": cfg.email_verification.allowed_domains,
            "resend_cooldown_seconds": cfg.email_verification.resend_cooldown_seconds,
            "code_ttl_seconds": cfg.email_verification.code_ttl_seconds,
        },
        "turnstile": {
            "enabled": cfg.turnstile.enabled,
            "site_key": cfg.turnstile.site_key,
        },
    }))
}

async fn public_announcements(State(st): State<AppState>) -> Json<JsonValue> {
    let list: Vec<JsonValue> = st
        .db
        .list_announcements(true)
        .unwrap_or_default()
        .into_iter()
        .filter(|a| is_within_rfc3339_window(&a.start_at, &a.end_at))
        .map(|a| {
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
                "posting_at": a.posting_at,
                "last_updated_at": a.last_updated_at,
                "start_at": a.start_at,
                "end_at": a.end_at,
            })
        })
        .collect();
    Json(json!({ "ok": true, "announcements": list }))
}

async fn public_download_ca(State(st): State<AppState>) -> Response {
    let pem = st.ca_cert_pem.read().await.clone();
    let mut headers = HeaderMap::new();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/x-x509-ca-cert"),
    );
    headers.insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_static("attachment; filename=\"sod-root-ca.crt\""),
    );
    (StatusCode::OK, headers, pem).into_response()
}

async fn public_download_mobileconfig(State(st): State<AppState>) -> Response {
    let xml = st.mobileconfig_xml.read().await.clone();
    let mut headers = HeaderMap::new();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/x-apple-aspen-config"),
    );
    headers.insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_static("attachment; filename=\"sod-root-ca.mobileconfig\""),
    );
    (StatusCode::OK, headers, xml).into_response()
}

async fn public_clients_list(State(st): State<AppState>) -> Json<JsonValue> {
    let cfg = st.config.read().await.clone();
    Json(st.client_patcher.public_clients_json(&cfg).await)
}

#[derive(Deserialize)]
struct ClientDownloadQuery {
    token: Option<String>,
}

fn parse_http_byte_range(raw: &str, total: u64) -> Result<(u64, u64), ()> {
    if total == 0 {
        return Err(());
    }
    let spec = raw.trim().strip_prefix("bytes=").ok_or(())?.trim();
    if spec.contains(',') {
        return Err(());
    }
    let (s_part, e_part) = spec.split_once('-').ok_or(())?;
    let s_part = s_part.trim();
    let e_part = e_part.trim();
    if s_part.is_empty() {
        let suffix: u64 = e_part.parse().map_err(|_| ())?;
        if suffix == 0 {
            return Err(());
        }
        let start = total.saturating_sub(suffix);
        Ok((start, total - 1))
    } else {
        let start: u64 = s_part.parse().map_err(|_| ())?;
        if start >= total {
            return Err(());
        }
        let end = if e_part.is_empty() {
            total - 1
        } else {
            let parsed: u64 = e_part.parse().map_err(|_| ())?;
            if parsed < start {
                return Err(());
            }
            parsed.min(total - 1)
        };
        Ok((start, end))
    }
}

async fn public_download_client(
    State(st): State<AppState>,
    Path(platform): Path<String>,
    Query(q): Query<ClientDownloadQuery>,
    headers: HeaderMap,
) -> Response {
    let plat = platform.trim().to_ascii_lowercase();
    if plat != "android" && plat != "ios" {
        return err_resp(StatusCode::NOT_FOUND, "unknown client platform");
    }

    let cfg = st.config.read().await.clone();
    if !cfg.client_patcher.enabled {
        return err_resp(StatusCode::NOT_FOUND, "client downloads are disabled");
    }

    if cfg.client_patcher.require_login_to_download {
        let authed_via_hdr = current_web_user_id(&headers, &cfg.jwt_secret).is_some();
        let authed_via_query = q
            .token
            .as_deref()
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .and_then(|t| decode_web_jwt(t, &cfg.jwt_secret, true))
            .is_some();
        if !authed_via_hdr && !authed_via_query {
            return err_resp(
                StatusCode::UNAUTHORIZED,
                "login required to download client package",
            );
        }
    }

    let Some((file_path, meta)) = st.client_patcher.resolve_download_file(&cfg, &plat).await else {
        return err_resp(StatusCode::NOT_FOUND, "patched client package not ready");
    };

    let Ok(mut file) = tokio::fs::File::open(&file_path).await else {
        return err_resp(StatusCode::NOT_FOUND, "patched client file missing");
    };
    let Ok(md) = file.metadata().await else {
        return err_resp(StatusCode::INTERNAL_SERVER_ERROR, "failed to stat file");
    };
    let total_size = md.len();

    let content_type = if plat == "android" {
        "application/vnd.android.package-archive"
    } else {
        "application/octet-stream"
    };

    let mut out_headers = HeaderMap::new();
    out_headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
    out_headers.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    out_headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("public, max-age=60"),
    );
    if !meta.sha256.is_empty() {
        if let Ok(v) = HeaderValue::from_str(&format!("\"{}\"", meta.sha256)) {
            out_headers.insert(header::ETAG, v);
        }
    }
    let disp = format!("attachment; filename=\"{}\"", meta.output_filename);
    if let Ok(v) = HeaderValue::from_str(&disp) {
        out_headers.insert(header::CONTENT_DISPOSITION, v);
    }

    if let Some(range_hdr) = headers.get(header::RANGE).and_then(|v| v.to_str().ok()) {
        let Ok((start, end)) = parse_http_byte_range(range_hdr, total_size) else {
            let mut h = HeaderMap::new();
            if let Ok(v) = HeaderValue::from_str(&format!("bytes */{total_size}")) {
                h.insert(header::CONTENT_RANGE, v);
            }
            return (StatusCode::RANGE_NOT_SATISFIABLE, h).into_response();
        };
        let len = end - start + 1;
        use tokio::io::{AsyncReadExt, AsyncSeekExt};
        if file.seek(std::io::SeekFrom::Start(start)).await.is_err() {
            return err_resp(StatusCode::INTERNAL_SERVER_ERROR, "seek failed");
        }
        let limited = file.take(len);
        let stream = tokio_util::io::ReaderStream::with_capacity(limited, 64 * 1024);
        if let Ok(v) = HeaderValue::from_str(&format!("bytes {start}-{end}/{total_size}")) {
            out_headers.insert(header::CONTENT_RANGE, v);
        }
        if let Ok(v) = HeaderValue::from_str(&len.to_string()) {
            out_headers.insert(header::CONTENT_LENGTH, v);
        }
        return (
            StatusCode::PARTIAL_CONTENT,
            out_headers,
            axum::body::Body::from_stream(stream),
        )
            .into_response();
    }

    if let Ok(v) = HeaderValue::from_str(&total_size.to_string()) {
        out_headers.insert(header::CONTENT_LENGTH, v);
    }
    let stream = tokio_util::io::ReaderStream::with_capacity(file, 64 * 1024);
    (
        StatusCode::OK,
        out_headers,
        axum::body::Body::from_stream(stream),
    )
        .into_response()
}

#[derive(Deserialize)]
struct LeaderboardQuery {
    #[serde(default = "default_lb_kind")]
    kind: String,
    id: Option<i64>,
}

fn default_lb_kind() -> String {
    "rate".to_string()
}

fn user_name_for_id(st: &AppState, uid: i64) -> String {
    st.db
        .get_user_object(uid, "UserProfile", uid)
        .ok()
        .flatten()
        .and_then(|p| p.get("name").and_then(|v| v.as_str()).map(str::to_string))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| format!("UID {uid}"))
}

fn user_main_char_id(st: &AppState, uid: i64) -> Option<i64> {
    st.db
        .get_user_object(uid, "UserProfile", uid)
        .ok()
        .flatten()
        .and_then(|p| p.get("mainCharacterMasterId").and_then(|v| v.as_i64()))
}

fn user_participates_in_leaderboards(st: &AppState, uid: i64) -> bool {
    st.db
        .get_user_object(uid, "UserProfile", uid)
        .ok()
        .flatten()
        .and_then(|p| p.get("isPublicPlayerRate").and_then(|v| v.as_bool()))
        .unwrap_or(true)
}

async fn public_leaderboards(
    State(st): State<AppState>,
    Query(q): Query<LeaderboardQuery>,
) -> Json<JsonValue> {
    let kind = q.kind.trim().to_ascii_lowercase();
    let uids = st.db.list_account_ids().unwrap_or_default();
    let mut items: Vec<JsonValue> = Vec::new();

    match kind.as_str() {
        "rate" => {
            let mut rows: Vec<(i64, String, f64, Option<i64>)> = Vec::new();
            for uid in uids {
                if let Ok(Some(prof)) = st.db.get_user_object(uid, "UserProfile", uid) {
                    if !prof
                        .get("isPublicPlayerRate")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(true)
                    {
                        continue;
                    }
                    let rate = prof
                        .get("playerRate")
                        .and_then(|v| v.as_f64())
                        .unwrap_or(0.0);
                    let name = prof
                        .get("name")
                        .and_then(|v| v.as_str())
                        .unwrap_or("Actor")
                        .to_string();
                    let mcid = prof.get("mainCharacterMasterId").and_then(|v| v.as_i64());
                    rows.push((uid, name, rate, mcid));
                }
            }
            rows.sort_by(|a, b| b.2.total_cmp(&a.2).then_with(|| a.0.cmp(&b.0)));
            for (idx, (uid, name, rate, mcid)) in rows.into_iter().take(100).enumerate() {
                let rounded = (rate * 100.0).round() / 100.0;
                items.push(json!({
                    "rank": idx + 1,
                    "user_id": uid,
                    "name": name,
                    "main_character_master_id": mcid,
                    "player_rate": rounded,
                    "value": format!("{rounded:.2}"),
                }));
            }
        }
        "music" => {
            let live_master = st.masterdata.get_table("LiveMaster").await;
            let live_to_music: HashMap<i64, i64> = live_master
                .iter()
                .filter_map(|r| {
                    let lid = r.get("id").and_then(|v| v.as_i64())?;
                    let mid = r.get("music_master_id").and_then(|v| v.as_i64())?;
                    Some((lid, mid))
                })
                .collect();
            let mut rows: Vec<(i64, String, f64, i64)> = Vec::new();
            for uid in uids {
                if !user_participates_in_leaderboards(&st, uid) {
                    continue;
                }
                let lives = st.db.get_user_objects(uid, "Live").unwrap_or_default();
                let mut best_ach = 0.0f64;
                let mut best_lmid = 0i64;
                for l in lives {
                    let lmid = l.get("liveMasterId").and_then(|v| v.as_i64()).unwrap_or(0);
                    let mid = live_to_music.get(&lmid).copied().unwrap_or(lmid / 10);
                    if let Some(target_id) = q.id {
                        if target_id > 0 && lmid != target_id && mid != target_id {
                            continue;
                        }
                    }
                    let ach = l
                        .get("achievementRate")
                        .and_then(|v| v.as_f64())
                        .unwrap_or(0.0);
                    if ach > best_ach {
                        best_ach = ach;
                        best_lmid = lmid;
                    }
                }
                if best_ach > 0.0 {
                    rows.push((uid, user_name_for_id(&st, uid), best_ach, best_lmid));
                }
            }
            rows.sort_by(|a, b| b.2.total_cmp(&a.2).then_with(|| a.0.cmp(&b.0)));
            for (idx, (uid, name, ach, lmid)) in rows.into_iter().take(100).enumerate() {
                items.push(json!({
                    "rank": idx + 1,
                    "user_id": uid,
                    "name": name,
                    "main_character_master_id": user_main_char_id(&st, uid),
                    "live_master_id": lmid,
                    "score": ach,
                    "value": format!("{ach:.2}%"),
                }));
            }
        }
        "event" => {
            let target_eid = q.id.filter(|&id| id > 0).or_else(|| {
                st.db
                    .list_custom_events()
                    .ok()
                    .and_then(|v| v.first().map(|e| e.event_id))
            });
            if let Some(eid) = target_eid {
                let board = st.db.list_event_leaderboard(eid).unwrap_or_default();
                for (idx, entry) in board
                    .into_iter()
                    .filter(|entry| user_participates_in_leaderboards(&st, entry.user_id))
                    .take(100)
                    .enumerate()
                {
                    items.push(json!({
                        "rank": idx + 1,
                        "event_id": eid,
                        "user_id": entry.user_id,
                        "name": user_name_for_id(&st, entry.user_id),
                        "main_character_master_id": user_main_char_id(&st, entry.user_id),
                        "points": entry.points,
                        "value": format!("{} pt", entry.points),
                    }));
                }
            }
        }
        "course" => {
            let mut rows: Vec<(i64, String, i64)> = Vec::new();
            for uid in uids {
                if !user_participates_in_leaderboards(&st, uid) {
                    continue;
                }
                let courses = st.db.get_user_objects(uid, "MusicCourse").unwrap_or_default();
                let mut best = 0i64;
                for c in courses {
                    let cid = c
                        .get("musicCourseMasterId")
                        .or_else(|| c.get("courseMasterId"))
                        .and_then(|v| v.as_i64())
                        .unwrap_or(0);
                    if let Some(target_id) = q.id {
                        if target_id > 0 && cid != target_id {
                            continue;
                        }
                    }
                    let sc = c
                        .get("highScore")
                        .or_else(|| c.get("score"))
                        .and_then(|v| v.as_i64())
                        .unwrap_or(0);
                    if sc > best {
                        best = sc;
                    }
                }
                if best > 0 {
                    rows.push((uid, user_name_for_id(&st, uid), best));
                }
            }
            rows.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| a.0.cmp(&b.0)));
            for (idx, (uid, name, sc)) in rows.into_iter().take(100).enumerate() {
                items.push(json!({
                    "rank": idx + 1,
                    "user_id": uid,
                    "name": name,
                    "main_character_master_id": user_main_char_id(&st, uid),
                    "score": sc,
                    "value": sc,
                }));
            }
        }
        "league" => {
            let season_id = q.id.filter(|&id| id > 0).unwrap_or_else(|| {
                st.db
                    .list_league_seasons()
                    .ok()
                    .and_then(|v| v.first().map(|s| s.season_id))
                    .unwrap_or(1)
            });
            let board = st
                .db
                .list_league_leaderboard(season_id, 500)
                .unwrap_or_default();
            for (idx, (uid, score)) in board
                .into_iter()
                .filter(|(uid, _)| user_participates_in_leaderboards(&st, *uid))
                .take(100)
                .enumerate()
            {
                items.push(json!({
                    "rank": idx + 1,
                    "season_id": season_id,
                    "user_id": uid,
                    "name": user_name_for_id(&st, uid),
                    "main_character_master_id": user_main_char_id(&st, uid),
                    "score": score,
                    "value": score,
                }));
            }
        }
        "circle" => {
            let mut circles = collect_circles_from_db(&st);
            circles.sort_by(|a, b| {
                let ma = a.get("member_count").and_then(|v| v.as_i64()).unwrap_or(0);
                let mb = b.get("member_count").and_then(|v| v.as_i64()).unwrap_or(0);
                mb.cmp(&ma)
            });
            for (idx, mut c) in circles.into_iter().take(100).enumerate() {
                let members = c.get("member_count").and_then(|v| v.as_i64()).unwrap_or(0);
                if let Some(m) = c.as_object_mut() {
                    m.insert("rank".to_string(), json!(idx + 1));
                    m.insert("value".to_string(), json!(format!("{members} 人")));
                }
                items.push(c);
            }
        }
        _ => {}
    }

    Json(json!({ "ok": true, "kind": kind, "items": items }))
}

async fn public_multilive_rooms(State(st): State<AppState>) -> Json<JsonValue> {
    let snapshots = st.realtime.read().await.list_rooms_snapshot();
    let db_rooms = st.db.list_multi_rooms(false).unwrap_or_default();

    let mut seen: HashMap<String, JsonValue> = HashMap::new();
    for s in snapshots {
        let is_private = !s.is_public;
        seen.insert(
            s.hall_id.clone(),
            json!({
                "hall_id": s.hall_id,
                "key_code": if is_private { String::new() } else { s.key_code },
                "host_name": user_name_for_id(&st, s.host_user_id),
                "is_private": is_private,
                "status": s.status,
                "selected_music_id": s.selected_music_id,
                "member_count": s.member_count,
                "max_members": 4,
            }),
        );
    }

    for r in db_rooms {
        if seen.contains_key(&r.room_id) {
            continue;
        }
        let members = st.db.list_multi_room_members(&r.room_id).unwrap_or_default();
        let is_private = !r.is_public;
        seen.insert(
            r.room_id.clone(),
            json!({
                "hall_id": r.room_id,
                "key_code": if is_private { String::new() } else { r.key_code },
                "host_name": user_name_for_id(&st, r.host_user_id),
                "is_private": is_private,
                "status": r.status,
                "selected_music_id": r.selected_music_id,
                "member_count": members.len(),
                "max_members": 4,
            }),
        );
    }

    let rooms: Vec<JsonValue> = seen.into_values().collect();
    Json(json!({ "ok": true, "rooms": rooms }))
}

#[derive(Deserialize, Default)]
struct PublicChartsQuery {
    #[serde(default)]
    q: Option<String>,
}

async fn public_charts(
    State(st): State<AppState>,
    Query(query): Query<PublicChartsQuery>,
) -> Json<JsonValue> {
    let needle = query
        .q
        .as_deref()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let mut song_ids = std::collections::BTreeSet::new();
    let charts: Vec<JsonValue> = st
        .db
        .list_custom_charts_with_meta(Some("approved"), None)
        .unwrap_or_default()
        .into_iter()
        .filter(|c| c.enabled && c.approval_status == "approved")
        .filter(|c| {
            if needle.is_empty() {
                return true;
            }
            c.title.to_ascii_lowercase().contains(&needle)
                || c.composer.to_ascii_lowercase().contains(&needle)
                || c.lyric_writer.to_ascii_lowercase().contains(&needle)
                || c.arranger.to_ascii_lowercase().contains(&needle)
                || c.author_name.to_ascii_lowercase().contains(&needle)
                || c.filename.to_ascii_lowercase().contains(&needle)
                || c.music_id.to_string().contains(&needle)
        })
        .map(|c| {
            song_ids.insert(c.music_id);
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
                "author_name": c.author_name,
                "approval_status": c.approval_status,
                "audio_status": c.audio_status,
                "has_audio": !c.audio_source_path.is_empty() || c.audio_status == "converted",
                "has_acb": !c.audio_acb_path.is_empty() && std::path::Path::new(&c.audio_acb_path).is_file(),
                "has_awb": !c.audio_awb_path.is_empty() && std::path::Path::new(&c.audio_awb_path).is_file(),
                "created_at": c.created_at,
                "updated_at": c.updated_at,
                "notation_url": format!("/production/Notations/{}/{}", c.music_id, c.filename),
            })
        })
        .collect();
    Json(json!({
        "ok": true,
        "charts": charts,
        "total_songs": song_ids.len(),
    }))
}

async fn public_chart_raw(State(st): State<AppState>, Path(id): Path<i64>) -> Response {
    let Ok(Some(rec)) = st.db.get_custom_chart_detail(id) else {
        return err_resp(StatusCode::NOT_FOUND, "chart not found");
    };
    if !rec.enabled || rec.approval_status != "approved" {
        return err_resp(StatusCode::NOT_FOUND, "chart not available");
    }
    chart_raw_csv_response(&rec)
}

#[derive(Deserialize)]
struct PublicChartAudioQuery {
    #[serde(default = "default_public_audio_kind")]
    kind: String,
}

fn default_public_audio_kind() -> String {
    "source".to_string()
}

async fn public_chart_audio(
    State(st): State<AppState>,
    Path(id): Path<i64>,
    Query(q): Query<PublicChartAudioQuery>,
) -> Response {
    if !q.kind.trim().eq_ignore_ascii_case("source") {
        return err_resp(StatusCode::FORBIDDEN, "audio download is disabled");
    }
    let Ok(Some(rec)) = st.db.get_custom_chart_detail(id) else {
        return err_resp(StatusCode::NOT_FOUND, "chart not found");
    };
    if !rec.enabled || rec.approval_status != "approved" {
        return err_resp(StatusCode::NOT_FOUND, "chart not available");
    }
    chart_audio_download_response(&rec, "source")
}

async fn public_chart_preview(State(st): State<AppState>, Path(id): Path<i64>) -> Response {
    let Ok(Some(rec)) = st.db.get_custom_chart_with_meta(id) else {
        return err_resp(StatusCode::NOT_FOUND, "chart not found");
    };
    if !rec.enabled || rec.approval_status != "approved" {
        return err_resp(StatusCode::NOT_FOUND, "chart not available");
    }
    let Ok(enc) = tokio::fs::read(&rec.file_path).await else {
        return err_resp(StatusCode::NOT_FOUND, "chart file missing on disk");
    };
    match decrypt_notation(&enc) {
        Ok(plain) => Json(json!({
            "ok": true,
            "id": id,
            "title": rec.title,
            "text": String::from_utf8_lossy(&plain),
        }))
        .into_response(),
        Err(e) => err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

async fn public_chart_download(State(_st): State<AppState>, Path(_id): Path<i64>) -> Response {
    err_resp(StatusCode::FORBIDDEN, "chart download is disabled")
}

async fn public_circles(State(st): State<AppState>) -> Json<JsonValue> {
    let circles = collect_circles_from_db(&st);
    Json(json!({ "ok": true, "circles": circles }))
}

async fn public_albums(State(st): State<AppState>) -> Json<JsonValue> {
    let uids = st.db.list_account_ids().unwrap_or_default();
    let mut albums = Vec::new();
    for uid in uids {
        let owner_name = user_name_for_id(&st, uid);
        for alb in st.db.list_user_albums(uid).unwrap_or_default() {
            if !alb.is_public {
                continue;
            }
            let data: JsonValue =
                serde_json::from_str(&alb.data_json).unwrap_or_else(|_| json!({}));
            let photo_title = alb
                .photo_id
                .and_then(|pid| st.db.get_user_photo(pid).ok().flatten())
                .map(|p| p.title)
                .filter(|t| !t.is_empty());
            let title = data
                .get("title")
                .and_then(|v| v.as_str())
                .map(str::to_string)
                .or(photo_title)
                .unwrap_or_else(|| format!("Album #{}", alb.album_id));
            let like_count = data
                .get("likeCount")
                .or_else(|| data.get("like_count"))
                .and_then(|v| v.as_i64())
                .unwrap_or(0);
            albums.push(json!({
                "id": alb.album_id,
                "album_id": alb.album_id,
                "user_id": alb.user_id,
                "owner_name": owner_name,
                "slot_index": alb.slot_index,
                "photo_id": alb.photo_id,
                "title": title,
                "like_count": like_count,
                "updated_at": alb.updated_at,
            }));
        }
    }
    Json(json!({ "ok": true, "albums": albums }))
}

pub(crate) async fn build_character_name_map(
    st: &AppState,
) -> HashMap<i64, (String, String, String, i64, i64)> {
    let char_master = st.masterdata.get_table("CharacterMaster").await;
    let base_master = st.masterdata.get_table("CharacterBaseMaster").await;
    let base_names: HashMap<i64, String> = base_master
        .iter()
        .filter_map(|r| {
            let id = r.get("id").and_then(|v| v.as_i64())?;
            let name = r.get("name").and_then(|v| v.as_str())?.to_string();
            Some((id, name))
        })
        .collect();
    char_master
        .iter()
        .filter_map(|r| {
            let id = r.get("id").and_then(|v| v.as_i64())?;
            let card_name = r
                .get("name")
                .or_else(|| r.get("title"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            let base_id = r
                .get("character_base_master_id")
                .and_then(|v| v.as_i64())
                .unwrap_or(0);
            let actor_name = base_names.get(&base_id).cloned().unwrap_or_default();
            let rarity = r.get("rarity").and_then(|v| v.as_i64()).unwrap_or(0);
            let attribute = r.get("attribute").and_then(|v| v.as_i64()).unwrap_or(0);
            let display = match (actor_name.is_empty(), card_name.is_empty()) {
                (false, false) => format!("{actor_name}【{card_name}】"),
                (false, true) => actor_name.clone(),
                (true, false) => card_name.clone(),
                (true, true) => format!("Character #{id}"),
            };
            Some((id, (display, actor_name, card_name, rarity, attribute)))
        })
        .collect()
}

pub(crate) async fn build_top_characters(
    st: &AppState,
    uid: i64,
    limit: usize,
) -> Vec<JsonValue> {
    let meta = build_character_name_map(st).await;
    let owned = st.db.get_user_objects(uid, "Character").unwrap_or_default();
    let mut rows: Vec<(i64, i64, i64, i64, i64, JsonValue)> = owned
        .into_iter()
        .map(|c| {
            let mid = c
                .get("characterMasterId")
                .and_then(|v| v.as_i64())
                .unwrap_or(0);
            let level = c.get("level").and_then(|v| v.as_i64()).unwrap_or(1);
            let talent = c.get("talentStage").and_then(|v| v.as_i64()).unwrap_or(0);
            let awakening = c.get("awakeningPhase").and_then(|v| v.as_i64()).unwrap_or(0);
            let sense = c.get("senseLevel").and_then(|v| v.as_i64()).unwrap_or(1);
            let fav = c.get("isFavorite").and_then(|v| v.as_bool()).unwrap_or(false);
            let (display, actor_name, card_name, rarity, attr) = meta
                .get(&mid)
                .cloned()
                .unwrap_or_else(|| (format!("Character #{mid}"), String::new(), String::new(), 0, 0));
            let val = json!({
                "id": c.get("id"),
                "master_id": mid,
                "name": display,
                "actor_name": actor_name,
                "card_name": card_name,
                "level": level,
                "rarity": if rarity > 0 { Some(rarity) } else { None },
                "attribute": attr,
                "talent_stage": talent,
                "awakening_phase": awakening,
                "sense_level": sense,
                "is_favorite": fav,
            });
            (rarity, level, talent, awakening, mid, val)
        })
        .collect();
    rows.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| b.1.cmp(&a.1))
            .then_with(|| b.2.cmp(&a.2))
            .then_with(|| b.3.cmp(&a.3))
            .then_with(|| a.4.cmp(&b.4))
    });
    rows.into_iter().take(limit).map(|x| x.5).collect()
}

pub(crate) async fn build_enriched_parties(st: &AppState, uid: i64) -> Vec<JsonValue> {
    let char_meta = build_character_name_map(st).await;
    let poster_master = st.masterdata.get_table("PosterMaster").await;
    let acc_master = st.masterdata.get_table("AccessoryMaster").await;
    let poster_names: HashMap<i64, (String, i64)> = poster_master
        .iter()
        .filter_map(|r| {
            let id = r.get("id").and_then(|v| v.as_i64())?;
            let name = r
                .get("name")
                .or_else(|| r.get("title"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let rarity = r.get("rarity").and_then(|v| v.as_i64()).unwrap_or(0);
            Some((id, (name, rarity)))
        })
        .collect();
    let acc_names: HashMap<i64, (String, i64)> = acc_master
        .iter()
        .filter_map(|r| {
            let id = r.get("id").and_then(|v| v.as_i64())?;
            let name = r
                .get("name")
                .or_else(|| r.get("title"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let rarity = r.get("rarity").and_then(|v| v.as_i64()).unwrap_or(0);
            Some((id, (name, rarity)))
        })
        .collect();

    let chars_by_id: HashMap<i64, JsonValue> = st
        .db
        .get_user_objects(uid, "Character")
        .unwrap_or_default()
        .into_iter()
        .filter_map(|c| Some((c.get("id").and_then(|v| v.as_i64())?, c)))
        .collect();
    let posters_by_id: HashMap<i64, JsonValue> = st
        .db
        .get_user_objects(uid, "Poster")
        .unwrap_or_default()
        .into_iter()
        .filter_map(|p| Some((p.get("id").and_then(|v| v.as_i64())?, p)))
        .collect();
    let acc_by_id: HashMap<i64, JsonValue> = st
        .db
        .get_user_objects(uid, "Accessory")
        .unwrap_or_default()
        .into_iter()
        .filter_map(|a| Some((a.get("id").and_then(|v| v.as_i64())?, a)))
        .collect();

    let mut slots_by_party: HashMap<i64, Vec<JsonValue>> = HashMap::new();
    for s in st.db.get_user_objects(uid, "PartySlot").unwrap_or_default() {
        let pid = s.get("partyId").and_then(|v| v.as_i64()).unwrap_or(0);
        let pos = s.get("position").and_then(|v| v.as_i64()).unwrap_or(0);
        let cid = s.get("characterId").and_then(|v| v.as_i64());
        let poster_id = s.get("posterId").and_then(|v| v.as_i64());
        let acc_id = s.get("accessoryId").and_then(|v| v.as_i64());

        let (c_mid, c_name, c_lvl, c_rarity, c_talent) = match cid.and_then(|id| chars_by_id.get(&id))
        {
            Some(c) => {
                let mid = c.get("characterMasterId").and_then(|v| v.as_i64()).unwrap_or(0);
                let (disp, _, _, rar, _) = char_meta
                    .get(&mid)
                    .cloned()
                    .unwrap_or_else(|| (format!("Character #{mid}"), String::new(), String::new(), 0, 0));
                (
                    Some(mid),
                    Some(disp),
                    c.get("level").and_then(|v| v.as_i64()).unwrap_or(1),
                    rar,
                    c.get("talentStage").and_then(|v| v.as_i64()).unwrap_or(0),
                )
            }
            None => (None, None, 0, 0, 0),
        };
        let (p_mid, p_name, p_lvl) = match poster_id.and_then(|id| posters_by_id.get(&id)) {
            Some(p) => {
                let mid = p.get("posterMasterId").and_then(|v| v.as_i64()).unwrap_or(0);
                let name = poster_names
                    .get(&mid)
                    .map(|(n, _)| n.clone())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| format!("Poster #{mid}"));
                (
                    Some(mid),
                    Some(name),
                    p.get("level").and_then(|v| v.as_i64()).unwrap_or(1),
                )
            }
            None => (None, None, 0),
        };
        let (a_mid, a_name, a_lvl) = match acc_id.and_then(|id| acc_by_id.get(&id)) {
            Some(a) => {
                let mid = a.get("accessoryMasterId").and_then(|v| v.as_i64()).unwrap_or(0);
                let name = acc_names
                    .get(&mid)
                    .map(|(n, _)| n.clone())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| format!("Accessory #{mid}"));
                (
                    Some(mid),
                    Some(name),
                    a.get("level").and_then(|v| v.as_i64()).unwrap_or(1),
                )
            }
            None => (None, None, 0),
        };

        slots_by_party.entry(pid).or_default().push(json!({
            "position": pos,
            "character_id": cid,
            "character_master_id": c_mid,
            "character_name": c_name,
            "character_level": c_lvl,
            "character_rarity": c_rarity,
            "character_talent_stage": c_talent,
            "poster_id": poster_id,
            "poster_master_id": p_mid,
            "poster_name": p_name,
            "poster_level": p_lvl,
            "accessory_id": acc_id,
            "accessory_master_id": a_mid,
            "accessory_name": a_name,
            "accessory_level": a_lvl,
        }));
    }

    let mut parties = st.db.get_user_objects(uid, "Party").unwrap_or_default();
    parties.sort_by_key(|p| p.get("order").and_then(|v| v.as_i64()).unwrap_or(0));
    parties
        .into_iter()
        .map(|p| {
            let pid = p.get("id").and_then(|v| v.as_i64()).unwrap_or(0);
            let mut slots = slots_by_party.remove(&pid).unwrap_or_default();
            slots.sort_by_key(|s| s.get("position").and_then(|v| v.as_i64()).unwrap_or(0));
            json!({
                "party_id": pid,
                "order": p.get("order").and_then(|v| v.as_i64()).unwrap_or(0),
                "name": p.get("name").and_then(|v| v.as_str()).unwrap_or("Party"),
                "leader_position": p.get("leaderPosition").and_then(|v| v.as_i64()).unwrap_or(1),
                "slots": slots,
            })
        })
        .collect()
}

pub(crate) async fn build_score_breakdown(st: &AppState, uid: i64) -> JsonValue {
    let live_master = st.masterdata.get_table("LiveMaster").await;
    let diff_map: HashMap<i64, i64> = live_master
        .iter()
        .filter_map(|r| {
            let lid = r.get("id").and_then(|v| v.as_i64())?;
            let diff = r.get("difficulty").and_then(|v| v.as_i64()).unwrap_or(0);
            Some((lid, diff))
        })
        .collect();
    let lives = st.db.get_user_objects(uid, "Live").unwrap_or_default();
    let mut ap_count = 0i64;
    let mut fc_count = 0i64;
    let mut clear_count = 0i64;
    let mut total_plays = 0i64;
    let mut by_diff: [(i64, i64, i64, i64); 5] = [(0, 0, 0, 0); 5];
    for l in &lives {
        let lmid = l.get("liveMasterId").and_then(|v| v.as_i64()).unwrap_or(0);
        let diff = diff_map.get(&lmid).copied().unwrap_or(lmid % 10);
        let lamp = l.get("clearLamp").and_then(|v| v.as_i64()).unwrap_or(0);
        let times = l.get("timesCompleted").and_then(|v| v.as_i64()).unwrap_or(0);
        total_plays += times;
        if lamp >= 6 {
            ap_count += 1;
        }
        if lamp >= 2 {
            fc_count += 1;
        }
        if lamp >= 1 {
            clear_count += 1;
        }
        if (1..=5).contains(&diff) {
            let entry = &mut by_diff[(diff - 1) as usize];
            entry.0 += 1;
            if lamp >= 1 {
                entry.1 += 1;
            }
            if lamp >= 2 {
                entry.2 += 1;
            }
            if lamp >= 6 {
                entry.3 += 1;
            }
        }
    }
    let by_difficulty: Vec<JsonValue> = (1..=5)
        .map(|d| {
            let (played, clear, fc, ap) = by_diff[(d - 1) as usize];
            json!({
                "difficulty": d,
                "played": played,
                "clear": clear,
                "fc": fc,
                "ap": ap,
            })
        })
        .collect();
    json!({
        "ap_count": ap_count,
        "fc_count": fc_count,
        "clear_count": clear_count,
        "played_charts": lives.len(),
        "total_plays": total_plays,
        "by_difficulty": by_difficulty,
    })
}

pub(crate) async fn build_master_totals(st: &AppState) -> JsonValue {
    json!({
        "characters": st.masterdata.get_table("CharacterMaster").await.len(),
        "posters": st.masterdata.get_table("PosterMaster").await.len(),
        "accessories": st.masterdata.get_table("AccessoryMaster").await.len(),
        "costumes": st.masterdata.get_table("CostumeMaster").await.len(),
        "musics": st.masterdata.get_table("MusicMaster").await.len(),
        "items": st.masterdata.get_table("ItemMaster").await.len(),
    })
}

pub(crate) fn build_user_circle_info(db: &crate::db::Db, uid: i64) -> Option<JsonValue> {
    let circles = db.list_user_circles(uid).unwrap_or_default();
    circles.into_iter().next().map(|c| {
        let data = c.get("data").cloned().unwrap_or_else(|| json!({}));
        let name = data
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or("Circle")
            .to_string();
        let member_count = data
            .get("members")
            .and_then(|v| v.as_array())
            .map(|a| a.len())
            .unwrap_or(0);
        json!({
            "circle_id": c.get("circle_id").cloned().unwrap_or(json!("")),
            "name": name,
            "role": c.get("role").and_then(|v| v.as_i64()).unwrap_or(0),
            "member_count": member_count,
        })
    })
}

pub(crate) fn build_user_friends_enriched(db: &crate::db::Db, uid: i64) -> Vec<JsonValue> {
    let friends = db.list_user_friends(uid).unwrap_or_default();
    friends
        .into_iter()
        .map(|f| {
            let tid = f.get("target_user_id").and_then(|v| v.as_i64()).unwrap_or(0);
            let prof = db
                .get_user_object(tid, "UserProfile", tid)
                .ok()
                .flatten()
                .unwrap_or_else(|| json!({}));
            let user_obj = db
                .get_user_object(tid, "User", tid)
                .ok()
                .flatten()
                .unwrap_or_else(|| json!({}));
            let hid = db
                .get_hash_id_for_user(tid)
                .ok()
                .flatten()
                .unwrap_or_else(|| hash_id(tid));
            json!({
                "user_id": tid,
                "hash_user_id": hid,
                "name": prof.get("name").and_then(|v| v.as_str()).unwrap_or("Actor"),
                "rank": user_obj.get("playerRank").and_then(|v| v.as_i64()).unwrap_or(1),
                "player_rate": prof.get("playerRate").and_then(|v| v.as_f64()).unwrap_or(0.0),
                "status": f.get("status").and_then(|v| v.as_i64()).unwrap_or(0),
                "created_at": f.get("created_at").and_then(|v| v.as_i64()).unwrap_or(0),
            })
        })
        .collect()
}

async fn public_profile(State(st): State<AppState>, Path(user_id): Path<i64>) -> Response {
    if st.db.get_account_by_id(user_id).ok().flatten().is_none() {
        return err_resp(StatusCode::NOT_FOUND, "user not found");
    }
    let user = st
        .db
        .get_user_object(user_id, "User", user_id)
        .ok()
        .flatten()
        .unwrap_or_else(|| json!({}));
    let prof = st
        .db
        .get_user_object(user_id, "UserProfile", user_id)
        .ok()
        .flatten()
        .unwrap_or_else(|| json!({}));
    let is_public_rate = prof
        .get("isPublicPlayerRate")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let player_rate = if is_public_rate {
        prof.get("playerRate").and_then(|v| v.as_f64())
    } else {
        None
    };

    let hash_user_id = st
        .db
        .get_hash_id_for_user(user_id)
        .ok()
        .flatten()
        .unwrap_or_else(|| hash_id(user_id));
    let stats = build_score_breakdown(&st, user_id).await;
    let counts_map: HashMap<String, i64> = st
        .db
        .list_user_object_counts(user_id)
        .unwrap_or_default()
        .into_iter()
        .collect();
    let circle = build_user_circle_info(&st.db, user_id);
    let mut top_scores = build_scores_for_user(&st, user_id, None).await;
    top_scores.truncate(10);

    Json(json!({
        "ok": true,
        "user_id": user_id,
        "hash_user_id": hash_user_id,
        "profile": {
            "name": prof.get("name").and_then(|v| v.as_str()).unwrap_or("Actor"),
            "introduction": prof.get("introduction").and_then(|v| v.as_str()).unwrap_or(""),
            "rank": user.get("playerRank").and_then(|v| v.as_i64()).unwrap_or(1),
            "is_public_player_rate": is_public_rate,
            "player_rate": player_rate,
            "league_class": prof.get("leagueClass").and_then(|v| v.as_i64()).unwrap_or(0),
            "main_character_master_id": prof.get("mainCharacterMasterId").and_then(|v| v.as_i64()),
            "trophy_id1": prof.get("mTrophyId1").and_then(|v| v.as_i64()),
            "trophy_id2": prof.get("mTrophyId2").and_then(|v| v.as_i64()),
            "trophy_id3": prof.get("mTrophyId3").and_then(|v| v.as_i64()),
        },
        "circle": circle,
        "counts": {
            "characters": counts_map.get("Character").copied().unwrap_or(0),
            "posters": counts_map.get("Poster").copied().unwrap_or(0),
            "accessories": counts_map.get("Accessory").copied().unwrap_or(0),
            "costumes": counts_map.get("Costume").copied().unwrap_or(0),
            "musics": counts_map.get("Music").copied().unwrap_or(0),
            "lives": counts_map.get("Live").copied().unwrap_or(0),
        },
        "stats": stats,
        "top_scores": top_scores,
    }))
    .into_response()
}

// ---- Isolated Web Auth ----

fn resolve_linkage_game_user_id(st: &AppState, code: &str) -> Option<i64> {
    let trimmed = code.trim();
    if trimmed.is_empty() {
        return None;
    }
    unhash_id(trimmed)
        .or_else(|| st.db.get_user_id_by_hash(trimmed).ok().flatten())
        .or_else(|| trimmed.parse::<i64>().ok())
        .filter(|&id| st.db.get_account_by_id(id).ok().flatten().is_some())
}

fn verify_takeover_credential(st: &AppState, game_user_id: i64, password: &str) -> bool {
    let trimmed = password.trim();
    if trimmed.is_empty() {
        return false;
    }
    if verify_takeover_totp(&st.db, game_user_id, trimmed, Utc::now().timestamp()) {
        return true;
    }
    verify_static_takeover_password(&st.db, game_user_id, password)
}

fn read_game_account_name_and_rank(st: &AppState, game_user_id: i64) -> (String, i64) {
    let name = st
        .db
        .get_user_object(game_user_id, "UserProfile", game_user_id)
        .ok()
        .flatten()
        .and_then(|v| v.get("name").and_then(|s| s.as_str()).map(|s| s.to_string()))
        .unwrap_or_else(|| "Actor".to_string());
    let rank = st
        .db
        .get_user_object(game_user_id, "User", game_user_id)
        .ok()
        .flatten()
        .and_then(|v| v.get("playerRank").and_then(|n| n.as_i64()))
        .unwrap_or(1);
    (name, rank)
}

fn extract_client_ip(headers: &HeaderMap) -> String {
    if let Some(cf_ip) = headers.get("cf-connecting-ip").and_then(|v| v.to_str().ok()) {
        let t = cf_ip.trim();
        if !t.is_empty() {
            return t.to_string();
        }
    }
    if let Some(xff) = headers.get("x-forwarded-for").and_then(|v| v.to_str().ok()) {
        if let Some(first) = xff.split(',').next().map(str::trim).filter(|s| !s.is_empty()) {
            return first.to_string();
        }
    }
    if let Some(xri) = headers.get("x-real-ip").and_then(|v| v.to_str().ok()) {
        let t = xri.trim();
        if !t.is_empty() {
            return t.to_string();
        }
    }
    String::new()
}

#[derive(Deserialize)]
struct SendEmailCodeReq {
    email: String,
    #[serde(default = "default_register_purpose")]
    purpose: String,
    #[serde(default)]
    turnstile_token: Option<String>,
}

fn default_register_purpose() -> String {
    "register".to_string()
}

async fn auth_send_email_code(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<SendEmailCodeReq>,
) -> Response {
    let cfg = st.config.read().await.clone();
    if !cfg.email_verification.enabled {
        return err_resp(StatusCode::BAD_REQUEST, "email verification is not enabled");
    }
    let purpose = req.purpose.trim().to_ascii_lowercase();
    if !matches!(
        purpose.as_str(),
        "register" | "login" | "reset_password" | "bind_email"
    ) {
        return err_resp(StatusCode::BAD_REQUEST, "invalid verification purpose");
    }

    let client_ip = extract_client_ip(&headers);
    if cfg.turnstile.enabled {
        let tok = req.turnstile_token.as_deref().unwrap_or("");
        if let Err(msg) = verify_turnstile_token(
            &cfg.turnstile,
            tok,
            Some("send_email_code"),
            if client_ip.is_empty() { None } else { Some(&client_ip) },
        )
        .await
        {
            return err_resp(StatusCode::FORBIDDEN, msg);
        }
    }

    let (norm_email, canon_email) =
        match normalize_and_validate_email(&req.email, &cfg.email_verification.allowed_domains) {
            Ok(v) => v,
            Err(msg) => return err_resp(StatusCode::BAD_REQUEST, msg),
        };

    match purpose.as_str() {
        "register" | "bind_email" => {
            if st
                .db
                .get_web_user_by_canonical_email(&canon_email)
                .ok()
                .flatten()
                .is_some()
            {
                return err_resp(StatusCode::CONFLICT, "this email address is already registered");
            }
        }
        "reset_password" | "login" => {
            let Some(user) = st
                .db
                .get_web_user_by_canonical_email(&canon_email)
                .ok()
                .flatten()
            else {
                return err_resp(StatusCode::NOT_FOUND, "no account is bound to this email");
            };
            if purpose == "login" && user.disabled {
                return err_resp(StatusCode::FORBIDDEN, "web account has been disabled");
            }
        }
        _ => {}
    }

    let now_us = now_micros();
    let cooldown_us = cfg.email_verification.resend_cooldown_seconds.max(10) * 1_000_000;
    if let Ok(Some(last_us)) = st.db.latest_email_code_created_at(&canon_email, &purpose) {
        if now_us - last_us < cooldown_us {
            let wait_s = ((cooldown_us - (now_us - last_us)) + 999_999) / 1_000_000;
            return err_resp(
                StatusCode::TOO_MANY_REQUESTS,
                format!("please wait {wait_s}s before requesting another verification code"),
            );
        }
    }

    let hour_ago_us = now_us - 3600 * 1_000_000;
    let email_cnt = st
        .db
        .count_recent_email_codes_by_email(&canon_email, hour_ago_us)
        .unwrap_or(0);
    if email_cnt >= cfg.email_verification.max_per_email_per_hour.max(1) {
        return err_resp(
            StatusCode::TOO_MANY_REQUESTS,
            "too many verification codes sent to this email; try again later",
        );
    }
    if !client_ip.is_empty() {
        let ip_cnt = st
            .db
            .count_recent_email_codes_by_ip(&client_ip, hour_ago_us)
            .unwrap_or(0);
        if ip_cnt >= cfg.email_verification.max_per_ip_per_hour.max(1) {
            return err_resp(
                StatusCode::TOO_MANY_REQUESTS,
                "too many verification code requests from this IP; try again later",
            );
        }
    }

    let code = generate_6digit_code();
    let code_hash = hash_email_code(&cfg.jwt_secret, &purpose, &canon_email, &code);
    let expires_us = now_us + cfg.email_verification.code_ttl_seconds.max(60) * 1_000_000;
    if let Err(e) = st.db.insert_email_verification_code(
        &purpose,
        &norm_email,
        &canon_email,
        &code_hash,
        &client_ip,
        now_us,
        expires_us,
    ) {
        return err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
    }

    let login_url = if purpose == "login" {
        resolve_portal_base_url(
            &headers,
            &cfg.player_portal.public_portal_url,
            &cfg.turnstile.expected_hostnames,
        )
        .map(|base| {
            let token = create_email_login_token(
                &cfg.jwt_secret,
                &canon_email,
                &code_hash,
                expires_us / 1_000_000,
            );
            build_email_login_url(&base, &token)
        })
    } else {
        None
    };

    if let Err(e) = send_verification_email(
        &cfg.email_verification,
        &norm_email,
        &purpose,
        &code,
        &cfg.player_portal.site_title,
        login_url.as_deref(),
    )
    .await
    {
        st.logs
            .error("portal", format!("发送验证码邮件失败 ({norm_email}): {e}"));
        return err_resp(
            StatusCode::BAD_GATEWAY,
            format!("failed to send verification email: {e}"),
        );
    }

    st.logs.info(
        "portal",
        format!("已发送邮箱验证码 purpose={purpose} to={norm_email}"),
    );
    Json(json!({
        "ok": true,
        "cooldown_seconds": cfg.email_verification.resend_cooldown_seconds,
        "ttl_seconds": cfg.email_verification.code_ttl_seconds,
    }))
    .into_response()
}

#[derive(Deserialize)]
struct ResetPasswordReq {
    email: String,
    email_code: String,
    new_password: String,
}

async fn auth_reset_password(
    State(st): State<AppState>,
    Json(req): Json<ResetPasswordReq>,
) -> Response {
    let cfg = st.config.read().await.clone();
    if !cfg.email_verification.enabled {
        return err_resp(StatusCode::BAD_REQUEST, "email verification is not enabled");
    }
    if req.new_password.len() < 4 {
        return err_resp(
            StatusCode::BAD_REQUEST,
            "new password must be at least 4 characters",
        );
    }
    let (_, canon_email) =
        match normalize_and_validate_email(&req.email, &cfg.email_verification.allowed_domains) {
            Ok(v) => v,
            Err(msg) => return err_resp(StatusCode::BAD_REQUEST, msg),
        };
    let Some(user) = st
        .db
        .get_web_user_by_canonical_email(&canon_email)
        .ok()
        .flatten()
    else {
        return err_resp(StatusCode::NOT_FOUND, "no account is bound to this email");
    };
    if user.disabled {
        return err_resp(StatusCode::FORBIDDEN, "web account has been disabled");
    }
    let code_hash = hash_email_code(&cfg.jwt_secret, "reset_password", &canon_email, &req.email_code);
    match st.db.verify_and_consume_email_code(
        "reset_password",
        &canon_email,
        &code_hash,
        now_micros(),
        cfg.email_verification.max_verify_attempts.max(1),
    ) {
        Ok(true) => {}
        Ok(false) => {
            return err_resp(
                StatusCode::BAD_REQUEST,
                "invalid or expired email verification code",
            )
        }
        Err(e) => return err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
    let hashed = match hash_password(&req.new_password) {
        Ok(h) => h,
        Err(e) => return err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    };
    if let Err(e) = st
        .db
        .update_web_user_password(user.web_user_id, &hashed, now_micros())
    {
        return err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
    }
    st.logs.info(
        "portal",
        format!("玩家通过邮箱重置密码: @{} (wid={})", user.username, user.web_user_id),
    );
    Json(json!({ "ok": true })).into_response()
}

#[derive(Deserialize)]
struct BindEmailReq {
    email: String,
    email_code: String,
}

async fn auth_bind_email(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<BindEmailReq>,
) -> Response {
    let user = match require_web_user(&st, &headers).await {
        Ok(u) => u,
        Err(resp) => return resp,
    };
    let cfg = st.config.read().await.clone();
    if !cfg.email_verification.enabled {
        return err_resp(StatusCode::BAD_REQUEST, "email verification is not enabled");
    }
    let (norm_email, canon_email) =
        match normalize_and_validate_email(&req.email, &cfg.email_verification.allowed_domains) {
            Ok(v) => v,
            Err(msg) => return err_resp(StatusCode::BAD_REQUEST, msg),
        };
    if let Ok(Some(existing)) = st.db.get_web_user_by_canonical_email(&canon_email) {
        if existing.web_user_id != user.web_user_id {
            return err_resp(StatusCode::CONFLICT, "this email address is already bound");
        }
    }
    let code_hash = hash_email_code(&cfg.jwt_secret, "bind_email", &canon_email, &req.email_code);
    match st.db.verify_and_consume_email_code(
        "bind_email",
        &canon_email,
        &code_hash,
        now_micros(),
        cfg.email_verification.max_verify_attempts.max(1),
    ) {
        Ok(true) => {}
        Ok(false) => {
            return err_resp(
                StatusCode::BAD_REQUEST,
                "invalid or expired email verification code",
            )
        }
        Err(e) => return err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
    let now_us = now_micros();
    if let Err(e) = st
        .db
        .update_web_user_email(user.web_user_id, &norm_email, &canon_email, now_us, now_us)
    {
        return err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
    }
    let updated = st
        .db
        .get_web_user_by_id(user.web_user_id)
        .ok()
        .flatten()
        .unwrap_or(user);
    Json(json!({
        "ok": true,
        "web_user": web_user_json(&st, &updated),
    }))
    .into_response()
}

#[derive(Deserialize)]
struct RegisterWebReq {
    username: String,
    password: String,
    #[serde(default)]
    display_name: String,
    #[serde(default)]
    email: Option<String>,
    #[serde(default)]
    email_code: Option<String>,
    #[serde(default)]
    turnstile_token: Option<String>,
    #[serde(default)]
    linkage_code: Option<String>,
    #[serde(default, alias = "takeover_pw")]
    takeover_password: Option<String>,
    #[serde(default)]
    import_save_json: Option<JsonValue>,
}

async fn auth_register(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<RegisterWebReq>,
) -> Response {
    let cfg = st.config.read().await.clone();
    if !cfg.player_portal.allow_web_registration {
        return err_resp(StatusCode::FORBIDDEN, "web registration is disabled");
    }
    let client_ip = extract_client_ip(&headers);
    if cfg.turnstile.enabled {
        let tok = req.turnstile_token.as_deref().unwrap_or("");
        if let Err(msg) = verify_turnstile_token(
            &cfg.turnstile,
            tok,
            Some("register"),
            if client_ip.is_empty() { None } else { Some(&client_ip) },
        )
        .await
        {
            return err_resp(StatusCode::FORBIDDEN, msg);
        }
    }
    let username = req.username.trim();
    if username.len() < 3
        || username.len() > 32
        || !username
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == '.')
    {
        return err_resp(
            StatusCode::BAD_REQUEST,
            "username must be 3-32 chars (letters, digits, _, -, .)",
        );
    }
    if req.password.len() < 4 {
        return err_resp(
            StatusCode::BAD_REQUEST,
            "password must be at least 4 characters",
        );
    }
    if st
        .db
        .get_web_user_by_username(username)
        .ok()
        .flatten()
        .is_some()
    {
        return err_resp(StatusCode::CONFLICT, "username already exists");
    }

    let mut verified_email_pair: Option<(String, String)> = None;
    let needs_email = cfg.email_verification.enabled && cfg.email_verification.require_on_register;
    let raw_email = req.email.as_deref().map(str::trim).unwrap_or("");
    if needs_email || !raw_email.is_empty() {
        if !cfg.email_verification.enabled {
            return err_resp(StatusCode::BAD_REQUEST, "email verification is not enabled");
        }
        if raw_email.is_empty() {
            return err_resp(StatusCode::BAD_REQUEST, "email is required");
        }
        let code = req.email_code.as_deref().map(str::trim).unwrap_or("");
        if code.is_empty() {
            return err_resp(StatusCode::BAD_REQUEST, "email_code is required");
        }
        let (norm_email, canon_email) =
            match normalize_and_validate_email(raw_email, &cfg.email_verification.allowed_domains) {
                Ok(v) => v,
                Err(msg) => return err_resp(StatusCode::BAD_REQUEST, msg),
            };
        if st
            .db
            .get_web_user_by_canonical_email(&canon_email)
            .ok()
            .flatten()
            .is_some()
        {
            return err_resp(StatusCode::CONFLICT, "this email address is already registered");
        }
        let code_hash = hash_email_code(&cfg.jwt_secret, "register", &canon_email, code);
        match st.db.verify_and_consume_email_code(
            "register",
            &canon_email,
            &code_hash,
            now_micros(),
            cfg.email_verification.max_verify_attempts.max(1),
        ) {
            Ok(true) => {}
            Ok(false) => {
                return err_resp(
                    StatusCode::BAD_REQUEST,
                    "invalid or expired email verification code",
                )
            }
            Err(e) => return err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
        }
        verified_email_pair = Some((norm_email, canon_email));
    }

    // Validate takeover linkage or save import BEFORE creating the web_user row
    let linkage_code_opt = req
        .linkage_code
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let mut validated_takeover_uid: Option<i64> = None;
    let mut validated_save_json: Option<JsonValue> = None;

    if let Some(code) = linkage_code_opt {
        let Some(takeover_pw) = req
            .takeover_password
            .as_deref()
            .filter(|s| !s.trim().is_empty())
        else {
            return err_resp(
                StatusCode::BAD_REQUEST,
                "takeover_password is required when linkage_code is supplied",
            );
        };
        let Some(uid) = resolve_linkage_game_user_id(&st, code) else {
            return err_resp(
                StatusCode::UNAUTHORIZED,
                "invalid linkage code or takeover password",
            );
        };
        if !verify_takeover_credential(&st, uid, takeover_pw) {
            return err_resp(
                StatusCode::UNAUTHORIZED,
                "invalid linkage code or takeover password",
            );
        }
        match st.db.get_binding_owner(uid) {
            Ok(Some(_)) => {
                return err_resp(
                    StatusCode::CONFLICT,
                    "this game account is already bound to another web user",
                );
            }
            Ok(None) => {}
            Err(e) => return err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
        }
        validated_takeover_uid = Some(uid);
    } else if let Some(save_val) = req.import_save_json.as_ref().filter(|v| !v.is_null()) {
        if let Err(msg) = validate_save_json_for_import(save_val) {
            return err_resp(StatusCode::BAD_REQUEST, msg);
        }
        validated_save_json = Some(save_val.clone());
    }

    let hashed = match hash_password(&req.password) {
        Ok(h) => h,
        Err(e) => return err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    };
    let clean_username = match apply_portal_sensitive_check(&st, username) {
        Ok(s) => s,
        Err(resp) => return resp,
    };
    let raw_display_name = if req.display_name.trim().is_empty() {
        clean_username.clone()
    } else {
        req.display_name.trim().to_string()
    };
    let display_name = match apply_portal_sensitive_check(&st, &raw_display_name) {
        Ok(s) => s,
        Err(resp) => return resp,
    };
    let wid = match st
        .db
        .create_web_user(&clean_username, &display_name, &hashed, now_micros())
    {
        Ok(id) => id,
        Err(e) => return err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    };
    if let Some((norm_email, canon_email)) = verified_email_pair {
        let now_email_us = now_micros();
        if let Err(e) = st
            .db
            .update_web_user_email(wid, &norm_email, &canon_email, now_email_us, now_email_us)
        {
            return err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
        }
    }

    let mut imported_game_user_id: Option<i64> = None;
    let now_us = now_micros();
    if let Some(uid) = validated_takeover_uid {
        if let Err(e) = st.db.bind_web_user_game_account(wid, uid, now_us) {
            return err_resp(StatusCode::CONFLICT, e.to_string());
        }
        revoke_guest_takeover_password(&st.db, uid);
        let _ = ensure_takeover_totp_secret(&st.db, uid);
        imported_game_user_id = Some(uid);
    } else if let Some(save_json) = validated_save_json {
        let new_uid = match import_save_json_to_new_game_account(&st.db, &cfg, &save_json) {
            Ok(id) => id,
            Err(e) => return err_resp(StatusCode::BAD_REQUEST, e.to_string()),
        };
        if cfg.unlock_all_music {
            let _ = unlock_all_music_for_user(&st.db, &st.masterdata, new_uid, true, true).await;
        }
        if let Err(e) = st.db.bind_web_user_game_account(wid, new_uid, now_us) {
            return err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
        }
        let _ = ensure_takeover_totp_secret(&st.db, new_uid);
        imported_game_user_id = Some(new_uid);
    }

    let Some(user) = st.db.get_web_user_by_id(wid).ok().flatten() else {
        return err_resp(StatusCode::INTERNAL_SERVER_ERROR, "failed to load new web user");
    };
    let token = make_web_jwt(wid, &cfg.jwt_secret);
    let bindings = build_enriched_bindings(&st, &user);
    st.logs.info(
        "portal",
        format!(
            "新 Web 用户注册: @{username} (wid={wid}, imported_game_user_id={imported_game_user_id:?})"
        ),
    );
    Json(json!({
        "ok": true,
        "token": token,
        "web_user": web_user_json(&st, &user),
        "bindings": bindings,
        "imported_game_user_id": imported_game_user_id,
    }))
    .into_response()
}

#[derive(Deserialize)]
struct LoginWebReq {
    username: String,
    password: String,
    #[serde(default)]
    turnstile_token: Option<String>,
}

async fn auth_login(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<LoginWebReq>,
) -> Response {
    let cfg = st.config.read().await.clone();
    if cfg.turnstile.enabled {
        let client_ip = extract_client_ip(&headers);
        let tok = req.turnstile_token.as_deref().unwrap_or("");
        if let Err(msg) = verify_turnstile_token(
            &cfg.turnstile,
            tok,
            Some("login"),
            if client_ip.is_empty() {
                None
            } else {
                Some(&client_ip)
            },
        )
        .await
        {
            return err_resp(StatusCode::FORBIDDEN, msg);
        }
    }

    let login_id = req.username.trim();
    let user_opt = if login_id.contains('@') {
        if let Ok((_, canon)) =
            normalize_and_validate_email(login_id, &cfg.email_verification.allowed_domains)
        {
            st.db.get_web_user_by_canonical_email(&canon).ok().flatten()
        } else {
            st.db.get_web_user_by_username(login_id).ok().flatten()
        }
    } else {
        st.db.get_web_user_by_username(login_id).ok().flatten()
    };
    let Some(user) = user_opt else {
        return err_resp(StatusCode::UNAUTHORIZED, "invalid username or password");
    };
    if !verify_password(&req.password, &user.password_hash) {
        return err_resp(StatusCode::UNAUTHORIZED, "invalid username or password");
    }
    if user.disabled {
        return err_resp(StatusCode::FORBIDDEN, "web account has been disabled");
    }
    let token = make_web_jwt(user.web_user_id, &cfg.jwt_secret);
    Json(json!({
        "ok": true,
        "token": token,
        "web_user": web_user_json(&st, &user),
    }))
    .into_response()
}

#[derive(Deserialize)]
struct LoginEmailReq {
    #[serde(default)]
    email: String,
    #[serde(default)]
    email_code: String,
    #[serde(default)]
    login_token: String,
}

async fn auth_login_email(
    State(st): State<AppState>,
    Json(req): Json<LoginEmailReq>,
) -> Response {
    let cfg = st.config.read().await.clone();
    if !cfg.email_verification.enabled {
        return err_resp(StatusCode::BAD_REQUEST, "email verification is not enabled");
    }
    let now_us = now_micros();
    let (canon_email, code_hash, invalid_msg) = if !req.login_token.trim().is_empty() {
        let claims = match verify_email_login_token(
            &cfg.jwt_secret,
            &req.login_token,
            now_us / 1_000_000,
        ) {
            Ok(c) => c,
            Err(_) => {
                return err_resp(
                    StatusCode::BAD_REQUEST,
                    "invalid or expired email login link",
                );
            }
        };
        (claims.e, claims.h, "invalid or expired email login link")
    } else {
        let (_, canon_email) = match normalize_and_validate_email(
            &req.email,
            &cfg.email_verification.allowed_domains,
        ) {
            Ok(v) => v,
            Err(msg) => return err_resp(StatusCode::BAD_REQUEST, msg),
        };
        let code_hash = hash_email_code(&cfg.jwt_secret, "login", &canon_email, &req.email_code);
        (
            canon_email,
            code_hash,
            "invalid or expired email verification code",
        )
    };
    match st.db.verify_and_consume_email_code(
        "login",
        &canon_email,
        &code_hash,
        now_us,
        cfg.email_verification.max_verify_attempts.max(1),
    ) {
        Ok(true) => {}
        Ok(false) => {
            return err_resp(StatusCode::BAD_REQUEST, invalid_msg);
        }
        Err(e) => return err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
    let Some(user) = st
        .db
        .get_web_user_by_canonical_email(&canon_email)
        .ok()
        .flatten()
    else {
        return err_resp(StatusCode::NOT_FOUND, "no account is bound to this email");
    };
    if user.disabled {
        return err_resp(StatusCode::FORBIDDEN, "web account has been disabled");
    }
    let token = make_web_jwt(user.web_user_id, &cfg.jwt_secret);
    Json(json!({
        "ok": true,
        "token": token,
        "web_user": web_user_json(&st, &user),
    }))
    .into_response()
}

fn passkey_json(p: &crate::db::WebPasskeyRow) -> JsonValue {
    json!({
        "id": p.id,
        "credential_id": p.credential_id,
        "label": p.label,
        "alg": p.alg,
        "transports": p.transports,
        "created_at": p.created_at,
        "last_used_at": p.last_used_at,
    })
}

fn parse_transports_csv(raw: &str) -> Vec<&str> {
    raw.split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect()
}

#[derive(Deserialize, Default)]
struct PasskeyLoginStartReq {
    #[serde(default)]
    username: Option<String>,
}

async fn auth_passkey_login_start(
    State(st): State<AppState>,
    headers: HeaderMap,
    body: Option<Json<PasskeyLoginStartReq>>,
) -> Response {
    let cfg = st.config.read().await.clone();
    let (rp_id, origin) =
        match resolve_rp_and_origin(&headers, &cfg.player_portal.public_portal_url) {
            Ok(v) => v,
            Err(msg) => return err_resp(StatusCode::BAD_REQUEST, msg),
        };
    let mut allow_credentials: Vec<JsonValue> = Vec::new();
    if let Some(hint) = body
        .and_then(|b| b.0.username)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
    {
        let user_opt = if hint.contains('@') {
            normalize_and_validate_email(&hint, &cfg.email_verification.allowed_domains)
                .ok()
                .and_then(|(_, c)| st.db.get_web_user_by_canonical_email(&c).ok().flatten())
        } else {
            st.db.get_web_user_by_username(&hint).ok().flatten()
        };
        if let Some(u) = user_opt {
            if let Ok(list) = st.db.list_web_passkeys_by_user(u.web_user_id) {
                for p in list {
                    let tr = parse_transports_csv(&p.transports);
                    allow_credentials.push(json!({
                        "type": "public-key",
                        "id": p.credential_id,
                        "transports": tr,
                    }));
                }
            }
        }
    }
    let (challenge_id, challenge_b64u) = create_challenge("login", None, rp_id.clone(), origin);
    Json(json!({
        "ok": true,
        "challenge_id": challenge_id,
        "options": {
            "challenge": challenge_b64u,
            "rpId": rp_id,
            "timeout": 120000,
            "userVerification": "preferred",
            "allowCredentials": allow_credentials,
        }
    }))
    .into_response()
}

#[derive(Deserialize)]
struct PasskeyLoginFinishReq {
    challenge_id: String,
    credential_id: String,
    client_data_json: String,
    authenticator_data: String,
    signature: String,
}

async fn auth_passkey_login_finish(
    State(st): State<AppState>,
    Json(req): Json<PasskeyLoginFinishReq>,
) -> Response {
    let ch = match consume_challenge(&req.challenge_id, "login", None) {
        Ok(c) => c,
        Err(msg) => return err_resp(StatusCode::BAD_REQUEST, msg),
    };
    let cred_id = req.credential_id.trim();
    let Some(pk) = st
        .db
        .get_web_passkey_by_credential_id(cred_id)
        .ok()
        .flatten()
    else {
        return err_resp(StatusCode::UNAUTHORIZED, "unknown passkey credential");
    };
    let new_sign_count = match verify_authentication_response(
        &ch,
        &pk.public_key_cose,
        pk.sign_count,
        &req.client_data_json,
        &req.authenticator_data,
        &req.signature,
    ) {
        Ok(sc) => sc,
        Err(msg) => return err_resp(StatusCode::UNAUTHORIZED, msg),
    };
    let Some(user) = st.db.get_web_user_by_id(pk.web_user_id).ok().flatten() else {
        return err_resp(StatusCode::UNAUTHORIZED, "web user not found");
    };
    if user.disabled {
        return err_resp(StatusCode::FORBIDDEN, "web account has been disabled");
    }
    let _ = st
        .db
        .update_web_passkey_usage(pk.id, new_sign_count, now_micros());
    let secret = st.config.read().await.jwt_secret.clone();
    let token = make_web_jwt(user.web_user_id, &secret);
    st.logs.info(
        "portal",
        format!("玩家通过 Passkey 登录: @{} (wid={})", user.username, user.web_user_id),
    );
    Json(json!({
        "ok": true,
        "token": token,
        "web_user": web_user_json(&st, &user),
    }))
    .into_response()
}

async fn auth_passkey_list(State(st): State<AppState>, headers: HeaderMap) -> Response {
    let user = match require_web_user(&st, &headers).await {
        Ok(u) => u,
        Err(resp) => return resp,
    };
    let list: Vec<JsonValue> = st
        .db
        .list_web_passkeys_by_user(user.web_user_id)
        .unwrap_or_default()
        .iter()
        .map(passkey_json)
        .collect();
    Json(json!({ "ok": true, "passkeys": list })).into_response()
}

async fn auth_passkey_register_start(State(st): State<AppState>, headers: HeaderMap) -> Response {
    let user = match require_web_user(&st, &headers).await {
        Ok(u) => u,
        Err(resp) => return resp,
    };
    let cfg = st.config.read().await.clone();
    let (rp_id, origin) =
        match resolve_rp_and_origin(&headers, &cfg.player_portal.public_portal_url) {
            Ok(v) => v,
            Err(msg) => return err_resp(StatusCode::BAD_REQUEST, msg),
        };
    let rp_name = if cfg.player_portal.site_title.trim().is_empty() {
        "Sirius"
    } else {
        cfg.player_portal.site_title.trim()
    };
    let existing = st
        .db
        .list_web_passkeys_by_user(user.web_user_id)
        .unwrap_or_default();
    let exclude: Vec<JsonValue> = existing
        .iter()
        .map(|p| {
            json!({
                "type": "public-key",
                "id": p.credential_id,
                "transports": parse_transports_csv(&p.transports),
            })
        })
        .collect();
    let (challenge_id, challenge_b64u) = create_challenge(
        "register",
        Some(user.web_user_id),
        rp_id.clone(),
        origin,
    );
    let user_handle = URL_SAFE_NO_PAD.encode(user.web_user_id.to_be_bytes());
    let display = if user.display_name.trim().is_empty() {
        user.username.clone()
    } else {
        user.display_name.clone()
    };
    Json(json!({
        "ok": true,
        "challenge_id": challenge_id,
        "options": {
            "challenge": challenge_b64u,
            "rp": { "id": rp_id, "name": rp_name },
            "user": {
                "id": user_handle,
                "name": user.username,
                "displayName": display,
            },
            "pubKeyCredParams": [
                { "type": "public-key", "alg": -7 },
                { "type": "public-key", "alg": -257 },
                { "type": "public-key", "alg": -8 },
            ],
            "authenticatorSelection": {
                "residentKey": "required",
                "requireResidentKey": true,
                "userVerification": "preferred",
            },
            "excludeCredentials": exclude,
            "timeout": 120000,
            "attestation": "none",
        }
    }))
    .into_response()
}

#[derive(Deserialize)]
struct PasskeyRegisterFinishReq {
    challenge_id: String,
    client_data_json: String,
    attestation_object: String,
    #[serde(default)]
    label: String,
    #[serde(default)]
    transports: Vec<String>,
}

async fn auth_passkey_register_finish(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<PasskeyRegisterFinishReq>,
) -> Response {
    let user = match require_web_user(&st, &headers).await {
        Ok(u) => u,
        Err(resp) => return resp,
    };
    let ch = match consume_challenge(&req.challenge_id, "register", Some(user.web_user_id)) {
        Ok(c) => c,
        Err(msg) => return err_resp(StatusCode::BAD_REQUEST, msg),
    };
    let reg = match verify_registration_response(&ch, &req.client_data_json, &req.attestation_object)
    {
        Ok(v) => v,
        Err(msg) => return err_resp(StatusCode::BAD_REQUEST, msg),
    };
    if st
        .db
        .get_web_passkey_by_credential_id(&reg.credential_id)
        .ok()
        .flatten()
        .is_some()
    {
        return err_resp(StatusCode::CONFLICT, "this passkey is already registered");
    }
    let clean_label: String = if req.label.trim().is_empty() {
        "Passkey".to_string()
    } else {
        req.label.trim().chars().take(64).collect()
    };
    let transports_csv: String = req
        .transports
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(",");
    let now_us = now_micros();
    let id = match st.db.insert_web_passkey(
        user.web_user_id,
        &reg.credential_id,
        &reg.public_key_cose,
        reg.alg,
        reg.sign_count,
        &clean_label,
        &transports_csv,
        now_us,
    ) {
        Ok(id) => id,
        Err(e) => return err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    };
    st.logs.info(
        "portal",
        format!("玩家添加 Passkey: @{} (wid={}, label={clean_label})", user.username, user.web_user_id),
    );
    Json(json!({
        "ok": true,
        "passkey": {
            "id": id,
            "credential_id": reg.credential_id,
            "label": clean_label,
            "alg": reg.alg,
            "transports": transports_csv,
            "created_at": now_us,
            "last_used_at": 0,
        }
    }))
    .into_response()
}

async fn auth_passkey_delete(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Response {
    let user = match require_web_user(&st, &headers).await {
        Ok(u) => u,
        Err(resp) => return resp,
    };
    match st.db.delete_web_passkey(id, user.web_user_id) {
        Ok(true) => Json(json!({ "ok": true })).into_response(),
        Ok(false) => err_resp(StatusCode::NOT_FOUND, "passkey not found"),
        Err(e) => err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

#[derive(Deserialize)]
struct LoginWithTakeoverReq {
    linkage_code: String,
    #[serde(alias = "password", alias = "takeover_pw")]
    takeover_password: String,
}

async fn auth_login_with_takeover(
    State(st): State<AppState>,
    Json(req): Json<LoginWithTakeoverReq>,
) -> Response {
    let Some(uid) = resolve_linkage_game_user_id(&st, &req.linkage_code) else {
        return err_resp(
            StatusCode::UNAUTHORIZED,
            "invalid linkage code or takeover password",
        );
    };
    if !verify_takeover_credential(&st, uid, &req.takeover_password) {
        return err_resp(
            StatusCode::UNAUTHORIZED,
            "invalid linkage code or takeover password",
        );
    }

    match st.db.get_binding_owner(uid) {
        Ok(Some(wid)) => {
            if let Ok(Some(web_user)) = st.db.get_web_user_by_id(wid) {
                if web_user.disabled {
                    return err_resp(StatusCode::FORBIDDEN, "web account has been disabled");
                }
                let secret = st.config.read().await.jwt_secret.clone();
                let token = make_web_jwt(web_user.web_user_id, &secret);
                let bindings = build_enriched_bindings(&st, &web_user);
                return Json(json!({
                    "ok": true,
                    "token": token,
                    "web_user": web_user_json(&st, &web_user),
                    "bindings": bindings,
                }))
                .into_response();
            }
        }
        Ok(None) => {}
        Err(e) => return err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }

    let (name, rank) = read_game_account_name_and_rank(&st, uid);
    Json(json!({
        "ok": false,
        "needs_web_registration": true,
        "game_user_id": uid,
        "linkage_code": hash_id(uid),
        "name": name,
        "rank": rank,
    }))
    .into_response()
}

async fn auth_me(State(st): State<AppState>, headers: HeaderMap) -> Response {
    let user = match require_web_user(&st, &headers).await {
        Ok(u) => u,
        Err(resp) => return resp,
    };
    let bindings = build_enriched_bindings(&st, &user);
    Json(json!({
        "ok": true,
        "web_user": web_user_json(&st, &user),
        "bindings": bindings,
    }))
    .into_response()
}

#[derive(Deserialize)]
struct ChangeWebPasswordReq {
    old_password: String,
    new_password: String,
}

async fn auth_change_password(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<ChangeWebPasswordReq>,
) -> Response {
    let user = match require_web_user(&st, &headers).await {
        Ok(u) => u,
        Err(resp) => return resp,
    };
    if !verify_password(&req.old_password, &user.password_hash) {
        return err_resp(StatusCode::UNAUTHORIZED, "old password is incorrect");
    }
    if req.new_password.len() < 4 {
        return err_resp(
            StatusCode::BAD_REQUEST,
            "new password must be at least 4 characters",
        );
    }
    let hashed = match hash_password(&req.new_password) {
        Ok(h) => h,
        Err(e) => return err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    };
    match st
        .db
        .update_web_user_password(user.web_user_id, &hashed, now_micros())
    {
        Ok(true) => Json(json!({ "ok": true })).into_response(),
        Ok(false) => err_resp(StatusCode::NOT_FOUND, "web user not found"),
        Err(e) => err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

// ---- Takeover-Code Game Account Bindings ----

async fn list_bindings(State(st): State<AppState>, headers: HeaderMap) -> Response {
    let user = match require_web_user(&st, &headers).await {
        Ok(u) => u,
        Err(resp) => return resp,
    };
    let bindings = build_enriched_bindings(&st, &user);
    Json(json!({
        "ok": true,
        "active_game_user_id": user.active_game_user_id,
        "bindings": bindings,
    }))
    .into_response()
}

#[derive(Deserialize)]
struct LinkBindingReq {
    linkage_code: String,
    password: String,
}

async fn link_binding(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<LinkBindingReq>,
) -> Response {
    let user = match require_web_user(&st, &headers).await {
        Ok(u) => u,
        Err(resp) => return resp,
    };
    let Some(gid) = resolve_linkage_game_user_id(&st, &req.linkage_code) else {
        return err_resp(
            StatusCode::UNAUTHORIZED,
            "invalid linkage code or takeover password",
        );
    };
    if !verify_takeover_credential(&st, gid, &req.password) {
        return err_resp(
            StatusCode::UNAUTHORIZED,
            "invalid linkage code or takeover password",
        );
    }

    let existing_bindings = st
        .db
        .list_web_user_bindings(user.web_user_id)
        .unwrap_or_default();
    if existing_bindings.iter().any(|b| b.game_user_id != gid) {
        return err_resp(
            StatusCode::CONFLICT,
            "each web user can only own one game account",
        );
    }

    if let Ok(Some(owner)) = st.db.get_binding_owner(gid) {
        if owner != user.web_user_id {
            return err_resp(
                StatusCode::CONFLICT,
                "this game account is already bound to another web user",
            );
        }
        if user.active_game_user_id.is_none() {
            let _ = st
                .db
                .set_web_user_active_game(user.web_user_id, Some(gid), now_micros());
        }
        let _ = ensure_takeover_totp_secret(&st.db, gid);
        return Json(json!({
            "ok": true,
            "game_user_id": gid,
            "already_bound": true,
        }))
        .into_response();
    }

    if let Err(e) = st
        .db
        .bind_web_user_game_account(user.web_user_id, gid, now_micros())
    {
        return err_resp(StatusCode::CONFLICT, e.to_string());
    }
    revoke_guest_takeover_password(&st.db, gid);
    let _ = ensure_takeover_totp_secret(&st.db, gid);
    st.logs.info(
        "portal",
        format!(
            "Web 用户 @{} (wid={}) 绑定游戏账号 UID {gid}",
            user.username, user.web_user_id
        ),
    );
    Json(json!({
        "ok": true,
        "game_user_id": gid,
    }))
    .into_response()
}

#[derive(Deserialize, Default)]
struct CreateGameAccountReq {
    #[serde(default)]
    name: Option<String>,
}

async fn create_game_account_binding(
    State(st): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let user = match require_web_user(&st, &headers).await {
        Ok(u) => u,
        Err(resp) => return resp,
    };
    if !st
        .db
        .list_web_user_bindings(user.web_user_id)
        .unwrap_or_default()
        .is_empty()
    {
        return err_resp(
            StatusCode::CONFLICT,
            "each web user can only own one game account",
        );
    }
    let req: CreateGameAccountReq = if body.is_empty() {
        CreateGameAccountReq::default()
    } else {
        match serde_json::from_slice(&body) {
            Ok(v) => v,
            Err(e) => return err_resp(StatusCode::BAD_REQUEST, format!("invalid JSON: {e}")),
        }
    };
    let mut name = req
        .name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Actor")
        .to_string();
    name = match apply_portal_sensitive_check(&st, &name) {
        Ok(s) => s,
        Err(resp) => return resp,
    };
    if name.chars().count() > 32 {
        name = name.chars().take(32).collect();
    }
    let cfg = st.config.read().await.clone();
    let (uid, _) = match register_account(&st.db, &cfg, &name) {
        Ok(res) => res,
        Err(e) => return err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    };
    if cfg.unlock_all_music {
        let _ = unlock_all_music_for_user(&st.db, &st.masterdata, uid, true, true).await;
    }
    if let Err(e) = st
        .db
        .bind_web_user_game_account(user.web_user_id, uid, now_micros())
    {
        let _ = st.db.delete_account_completely(uid);
        return err_resp(StatusCode::CONFLICT, e.to_string());
    }
    let secret = match ensure_takeover_totp_secret(&st.db, uid) {
        Ok(s) => s,
        Err(e) => return err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    };
    let (totp_code, remaining_seconds, expires_at) =
        generate_takeover_totp_at(&secret, uid, Utc::now().timestamp());
    let updated_user = st
        .db
        .get_web_user_by_id(user.web_user_id)
        .ok()
        .flatten()
        .unwrap_or(user);
    let bindings = build_enriched_bindings(&st, &updated_user);
    st.logs.info(
        "portal",
        format!(
            "Web 用户 @{} (wid={}) 创建并绑定新游戏账号 UID {uid}",
            updated_user.username, updated_user.web_user_id
        ),
    );
    Json(json!({
        "ok": true,
        "game_user_id": uid,
        "linkage_code": hash_id(uid),
        "totp_code": totp_code,
        "period_seconds": TAKEOVER_TOTP_PERIOD_SECS,
        "remaining_seconds": remaining_seconds,
        "expires_at": expires_at,
        "active_game_user_id": updated_user.active_game_user_id,
        "bindings": bindings,
    }))
    .into_response()
}

async fn get_binding_takeover_code(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(game_user_id): Path<i64>,
) -> Response {
    let user = match require_web_user(&st, &headers).await {
        Ok(u) => u,
        Err(resp) => return resp,
    };
    match st.db.get_binding_owner(game_user_id) {
        Ok(Some(owner)) if owner == user.web_user_id => {}
        Ok(_) => {
            return err_resp(
                StatusCode::FORBIDDEN,
                "game account is not bound to this web user",
            );
        }
        Err(e) => return err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
    if st
        .db
        .get_account_by_id(game_user_id)
        .ok()
        .flatten()
        .is_none()
    {
        return err_resp(StatusCode::NOT_FOUND, "game account not found");
    }
    let secret = match ensure_takeover_totp_secret(&st.db, game_user_id) {
        Ok(s) => s,
        Err(e) => return err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    };
    let (totp_code, remaining_seconds, expires_at) =
        generate_takeover_totp_at(&secret, game_user_id, Utc::now().timestamp());
    let has_static_password = has_effective_static_takeover_password(&st.db, game_user_id);
    Json(json!({
        "ok": true,
        "game_user_id": game_user_id,
        "linkage_code": hash_id(game_user_id),
        "totp_code": totp_code,
        "period_seconds": TAKEOVER_TOTP_PERIOD_SECS,
        "remaining_seconds": remaining_seconds,
        "expires_at": expires_at,
        "has_static_password": has_static_password,
    }))
    .into_response()
}

#[derive(Deserialize, Default)]
struct SetBindingTakeoverPwReq {
    #[serde(default)]
    password: Option<String>,
}

async fn set_binding_takeover_password(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(game_user_id): Path<i64>,
    body: Option<Json<SetBindingTakeoverPwReq>>,
) -> Response {
    let user = match require_web_user(&st, &headers).await {
        Ok(u) => u,
        Err(resp) => return resp,
    };
    match st.db.get_binding_owner(game_user_id) {
        Ok(Some(owner)) if owner == user.web_user_id => {}
        Ok(_) => {
            return err_resp(
                StatusCode::FORBIDDEN,
                "game account is not bound to this web user",
            );
        }
        Err(e) => return err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
    if st
        .db
        .get_account_by_id(game_user_id)
        .ok()
        .flatten()
        .is_none()
    {
        return err_resp(StatusCode::NOT_FOUND, "game account not found");
    }
    let custom = body.and_then(|b| b.0.password);
    let static_password =
        match set_user_takeover_password(&st.db, game_user_id, custom.as_deref()) {
            Ok(pw) => pw,
            Err(msg) => return err_resp(StatusCode::BAD_REQUEST, msg),
        };
    let secret = match ensure_takeover_totp_secret(&st.db, game_user_id) {
        Ok(s) => s,
        Err(e) => return err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    };
    let (totp_code, remaining_seconds, expires_at) =
        generate_takeover_totp_at(&secret, game_user_id, Utc::now().timestamp());
    st.notify_online_account_maintenance(
        game_user_id,
        "您的固定引继密码已在 Web 端更新，请返回标题画面刷新。",
    )
    .await;
    Json(json!({
        "ok": true,
        "game_user_id": game_user_id,
        "linkage_code": hash_id(game_user_id),
        "static_password": static_password,
        "totp_code": totp_code,
        "period_seconds": TAKEOVER_TOTP_PERIOD_SECS,
        "remaining_seconds": remaining_seconds,
        "expires_at": expires_at,
        "has_static_password": true,
    }))
    .into_response()
}

async fn import_save_binding(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(payload): Json<JsonValue>,
) -> Response {
    let user = match require_web_user(&st, &headers).await {
        Ok(u) => u,
        Err(resp) => return resp,
    };
    if !st
        .db
        .list_web_user_bindings(user.web_user_id)
        .unwrap_or_default()
        .is_empty()
    {
        return err_resp(
            StatusCode::CONFLICT,
            "each web user can only own one game account",
        );
    }
    let save_json = payload.get("save_json").unwrap_or(&payload);
    if let Err(msg) = validate_save_json_for_import(save_json) {
        return err_resp(StatusCode::BAD_REQUEST, msg);
    }
    let cfg = st.config.read().await.clone();
    let new_uid = match import_save_json_to_new_game_account(&st.db, &cfg, save_json) {
        Ok(id) => id,
        Err(e) => return err_resp(StatusCode::BAD_REQUEST, e.to_string()),
    };
    if cfg.unlock_all_music {
        let _ = unlock_all_music_for_user(&st.db, &st.masterdata, new_uid, true, true).await;
    }
    let now_us = now_micros();
    if let Err(e) = st
        .db
        .bind_web_user_game_account(user.web_user_id, new_uid, now_us)
    {
        let _ = st.db.delete_account_completely(new_uid);
        return err_resp(StatusCode::CONFLICT, e.to_string());
    }
    let _ = st
        .db
        .switch_web_user_active_game(user.web_user_id, new_uid, now_us);
    let _ = ensure_takeover_totp_secret(&st.db, new_uid);
    let updated_user = st
        .db
        .get_web_user_by_id(user.web_user_id)
        .ok()
        .flatten()
        .unwrap_or(user);
    let bindings = build_enriched_bindings(&st, &updated_user);
    st.logs.info(
        "portal",
        format!(
            "Web 用户 @{} (wid={}) 导入存档到新游戏账号 UID {new_uid}",
            updated_user.username, updated_user.web_user_id
        ),
    );
    Json(json!({
        "ok": true,
        "game_user_id": new_uid,
        "linkage_code": hash_id(new_uid),
        "active_game_user_id": updated_user.active_game_user_id,
        "bindings": bindings,
    }))
    .into_response()
}

#[derive(Deserialize)]
struct ActiveBindingReq {
    game_user_id: i64,
}

async fn set_active_binding(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<ActiveBindingReq>,
) -> Response {
    let user = match require_web_user(&st, &headers).await {
        Ok(u) => u,
        Err(resp) => return resp,
    };
    match st
        .db
        .switch_web_user_active_game(user.web_user_id, req.game_user_id, now_micros())
    {
        Ok(true) => Json(json!({
            "ok": true,
            "active_game_user_id": req.game_user_id,
        }))
        .into_response(),
        Ok(false) => err_resp(
            StatusCode::FORBIDDEN,
            "game account is not bound to this web user",
        ),
        Err(e) => err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

async fn delete_binding(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(_game_user_id): Path<i64>,
) -> Response {
    if let Err(resp) = require_web_user(&st, &headers).await {
        return resp;
    }
    err_resp(
        StatusCode::FORBIDDEN,
        "self-unbind is disabled; contact an administrator",
    )
}

// ---- Bound Self-Service (/_player/me/*) ----

#[derive(Deserialize)]
struct RenameDeviceReq {
    label: String,
}

async fn me_list_devices(State(st): State<AppState>, headers: HeaderMap) -> Response {
    let web_user = match require_web_user(&st, &headers).await {
        Ok(u) => u,
        Err(resp) => return resp,
    };
    let gid = match require_active_game_user(&st, &web_user) {
        Ok(id) => id,
        Err(resp) => return resp,
    };
    let devices = list_user_devices(&st.db, gid);
    Json(json!({
        "ok": true,
        "game_user_id": gid,
        "devices": devices,
    }))
    .into_response()
}

async fn me_rename_device(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(device_id): Path<String>,
    Json(req): Json<RenameDeviceReq>,
) -> Response {
    let web_user = match require_web_user(&st, &headers).await {
        Ok(u) => u,
        Err(resp) => return resp,
    };
    let gid = match require_active_game_user(&st, &web_user) {
        Ok(id) => id,
        Err(resp) => return resp,
    };
    let clean_label = match apply_portal_sensitive_check(&st, &req.label) {
        Ok(s) => s,
        Err(resp) => return resp,
    };
    match rename_user_device(&st.db, gid, &device_id, &clean_label) {
        Ok(true) => Json(json!({
            "ok": true,
            "devices": list_user_devices(&st.db, gid),
        }))
        .into_response(),
        Ok(false) => err_resp(StatusCode::NOT_FOUND, "device not found"),
        Err(e) => err_resp(StatusCode::BAD_REQUEST, e.to_string()),
    }
}

async fn me_revoke_device(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(device_id): Path<String>,
) -> Response {
    let web_user = match require_web_user(&st, &headers).await {
        Ok(u) => u,
        Err(resp) => return resp,
    };
    let gid = match require_active_game_user(&st, &web_user) {
        Ok(id) => id,
        Err(resp) => return resp,
    };
    match revoke_user_device(&st.db, gid, &device_id) {
        Ok(true) => {
            st.logs.info(
                "portal",
                format!(
                    "Web 用户 @{} 注销设备 {device_id} (UID {gid})",
                    web_user.username
                ),
            );
            Json(json!({
                "ok": true,
                "devices": list_user_devices(&st.db, gid),
            }))
            .into_response()
        }
        Ok(false) => err_resp(StatusCode::NOT_FOUND, "device not found"),
        Err(e) => err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

async fn me_revoke_all_devices(State(st): State<AppState>, headers: HeaderMap) -> Response {
    let web_user = match require_web_user(&st, &headers).await {
        Ok(u) => u,
        Err(resp) => return resp,
    };
    let gid = match require_active_game_user(&st, &web_user) {
        Ok(id) => id,
        Err(resp) => return resp,
    };
    match revoke_all_user_devices(&st.db, gid) {
        Ok(count) => {
            st.logs.info(
                "portal",
                format!(
                    "Web 用户 @{} 将全部登录设备下线 ({count} 台, UID {gid})",
                    web_user.username
                ),
            );
            Json(json!({
                "ok": true,
                "revoked_count": count,
                "devices": list_user_devices(&st.db, gid),
            }))
            .into_response()
        }
        Err(e) => err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

async fn me_summary(State(st): State<AppState>, headers: HeaderMap) -> Response {
    let web_user = match require_web_user(&st, &headers).await {
        Ok(u) => u,
        Err(resp) => return resp,
    };
    let gid = match require_active_game_user(&st, &web_user) {
        Ok(id) => id,
        Err(resp) => return resp,
    };
    let Ok(Some(acct)) = st.db.get_account_by_id(gid) else {
        return err_resp(StatusCode::NOT_FOUND, "game account not found");
    };
    let summary = build_user_summary(&st.db, &acct);
    let user_obj = st
        .db
        .get_user_object(gid, "User", gid)
        .ok()
        .flatten()
        .unwrap_or_else(|| json!({}));
    let prof_obj = st
        .db
        .get_user_object(gid, "UserProfile", gid)
        .ok()
        .flatten()
        .unwrap_or_else(|| json!({}));
    let cur_obj = st
        .db
        .get_user_object(gid, "Currency", gid)
        .ok()
        .flatten()
        .unwrap_or_else(|| json!({}));
    let score_stats = build_score_breakdown(&st, gid).await;
    let master_totals = build_master_totals(&st).await;
    let circle = build_user_circle_info(&st.db, gid);
    let friends = build_user_friends_enriched(&st.db, gid);
    let parties = build_enriched_parties(&st, gid).await;
    let top_characters = build_top_characters(&st, gid, 8).await;

    let name = prof_obj
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or("Actor");
    let rank = user_obj
        .get("playerRank")
        .and_then(|v| v.as_i64())
        .unwrap_or(1);
    let rank_limit = user_obj
        .get("playerRankLimit")
        .and_then(|v| v.as_i64())
        .unwrap_or(50);
    let player_rate = prof_obj
        .get("playerRate")
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0);
    let league_class = prof_obj
        .get("leagueClass")
        .and_then(|v| v.as_i64())
        .unwrap_or(0);
    let hash_user_id = summary
        .get("hash_user_id")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();

    let allow_third_party_read = st
        .db
        .get_user_kv(gid, "allow_third_party_read")
        .ok()
        .flatten()
        .as_deref()
        == Some("1");

    Json(json!({
        "ok": true,
        "game_user_id": gid,
        "allow_third_party_read": allow_third_party_read,
        "summary": summary,
        "counts": summary.get("counts").cloned().unwrap_or_else(|| json!({})),
        "master_totals": master_totals,
        "user": {
            "user_id": gid,
            "hash_user_id": hash_user_id,
            "platform": acct.platform,
            "registered_at": acct.registered_at,
            "last_login_at": acct.last_login_at,
            "name": name,
            "player_rank": rank,
            "player_rank_limit": rank_limit,
            "current_rank_point": user_obj.get("currentRankPoint").and_then(|v| v.as_i64()).unwrap_or(0),
            "current_stamina": user_obj.get("currentStamina").and_then(|v| v.as_i64()).unwrap_or(0),
            "player_rate": player_rate,
            "league_class": league_class,
        },
        "profile": {
            "name": name,
            "introduction": prof_obj.get("introduction").and_then(|v| v.as_str()).unwrap_or(""),
            "rank": rank,
            "player_rate": player_rate,
            "league_class": league_class,
            "is_public_player_rate": prof_obj.get("isPublicPlayerRate").and_then(|v| v.as_bool()).unwrap_or(true),
            "main_character_master_id": prof_obj.get("mainCharacterMasterId").and_then(|v| v.as_i64()),
            "trophy_id1": prof_obj.get("mTrophyId1").and_then(|v| v.as_i64()),
            "trophy_id2": prof_obj.get("mTrophyId2").and_then(|v| v.as_i64()),
            "trophy_id3": prof_obj.get("mTrophyId3").and_then(|v| v.as_i64()),
        },
        "currency": {
            "coin": cur_obj.get("coin").or_else(|| user_obj.get("coin")).and_then(|v| v.as_i64()).unwrap_or(0),
            "free_jewel": cur_obj.get("freeJewel").or_else(|| user_obj.get("freeJewel")).and_then(|v| v.as_i64()).unwrap_or(0),
            "paid_jewel": cur_obj.get("paidJewel").or_else(|| user_obj.get("paidJewel")).and_then(|v| v.as_i64()).unwrap_or(0),
        },
        "score_stats": score_stats,
        "circle": circle,
        "friends": friends,
        "parties": parties,
        "top_characters": top_characters,
    }))
    .into_response()
}

#[derive(Deserialize)]
struct UpdateProfileReq {
    name: Option<String>,
    introduction: Option<String>,
    is_public_player_rate: Option<bool>,
    main_character_master_id: Option<i64>,
    trophy_id1: Option<i64>,
    trophy_id2: Option<i64>,
    trophy_id3: Option<i64>,
}

async fn me_update_profile(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<UpdateProfileReq>,
) -> Response {
    let web_user = match require_web_user(&st, &headers).await {
        Ok(u) => u,
        Err(resp) => return resp,
    };
    let gid = match require_active_game_user(&st, &web_user) {
        Ok(id) => id,
        Err(resp) => return resp,
    };
    let mut prof = st
        .db
        .get_user_object(gid, "UserProfile", gid)
        .ok()
        .flatten()
        .unwrap_or_else(|| json!({ "id": gid, "userId": gid }));
    if let Some(m) = prof.as_object_mut() {
        if let Some(ref name) = req.name {
            let trimmed = name.trim();
            if !trimmed.is_empty() {
                let clean = match apply_portal_sensitive_check(&st, trimmed) {
                    Ok(s) => s,
                    Err(resp) => return resp,
                };
                m.insert("name".to_string(), json!(clean));
            }
        }
        if let Some(ref intro) = req.introduction {
            let clean = match apply_portal_sensitive_check(&st, intro) {
                Ok(s) => s,
                Err(resp) => return resp,
            };
            m.insert("introduction".to_string(), json!(clean));
        }
        if let Some(pub_rate) = req.is_public_player_rate {
            m.insert("isPublicPlayerRate".to_string(), json!(pub_rate));
        }
        if let Some(mc) = req.main_character_master_id {
            m.insert("mainCharacterMasterId".to_string(), json!(mc));
        }
        if let Some(t1) = req.trophy_id1 {
            m.insert("mTrophyId1".to_string(), json!(t1));
        }
        if let Some(t2) = req.trophy_id2 {
            m.insert("mTrophyId2".to_string(), json!(t2));
        }
        if let Some(t3) = req.trophy_id3 {
            m.insert("mTrophyId3".to_string(), json!(t3));
        }
    }
    if let Err(e) = st.db.upsert_user_object(gid, "UserProfile", gid, &prof) {
        return err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
    }
    st.notify_online_account_maintenance(gid, "您已在 Web 端修改个人资料，请返回标题画面重新加载。")
        .await;
    Json(json!({ "ok": true, "profile": prof })).into_response()
}

#[derive(Deserialize)]
struct ScoresQuery {
    difficulty: Option<i64>,
}

pub(crate) async fn build_scores_for_user(
    st: &AppState,
    gid: i64,
    difficulty: Option<i64>,
) -> Vec<JsonValue> {
    let live_master = st.masterdata.get_table("LiveMaster").await;
    let music_master = st.masterdata.get_table("MusicMaster").await;
    let live_map: HashMap<i64, (i64, i64, i64)> = live_master
        .iter()
        .filter_map(|r| {
            let lid = r.get("id").and_then(|v| v.as_i64())?;
            let mid = r.get("music_master_id").and_then(|v| v.as_i64()).unwrap_or(0);
            let diff = r.get("difficulty").and_then(|v| v.as_i64()).unwrap_or(0);
            let lv = r.get("level").and_then(|v| v.as_i64()).unwrap_or(0);
            Some((lid, (mid, diff, lv)))
        })
        .collect();
    let music_titles: HashMap<i64, String> = music_master
        .iter()
        .filter_map(|r| {
            let mid = r.get("id").and_then(|v| v.as_i64())?;
            let name = r.get("name").and_then(|v| v.as_str())?.to_string();
            Some((mid, name))
        })
        .collect();

    let lives = st.db.get_user_objects(gid, "Live").unwrap_or_default();
    let mut scores: Vec<JsonValue> = Vec::new();
    for l in lives {
        let lmid = l.get("liveMasterId").and_then(|v| v.as_i64()).unwrap_or(0);
        let (mid, diff, lv) = live_map.get(&lmid).copied().unwrap_or((lmid / 10, lmid % 10, 0));
        if let Some(target_diff) = difficulty {
            if diff != target_diff {
                continue;
            }
        }
        let ach = l
            .get("achievementRate")
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0);
        let nr = l
            .get("notationRate")
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0);
        let lamp = l.get("clearLamp").and_then(|v| v.as_i64()).unwrap_or(0);
        let times = l
            .get("timesCompleted")
            .and_then(|v| v.as_i64())
            .unwrap_or(0);
        let title = music_titles
            .get(&mid)
            .cloned()
            .unwrap_or_else(|| format!("Music #{mid}"));
        scores.push(json!({
            "live_master_id": lmid,
            "music_id": mid,
            "difficulty": diff,
            "level": lv,
            "music_title": title,
            "score": format!("{ach:.2}%"),
            "achievement_rate": format!("{ach:.2}%"),
            "notation_rate": (nr * 100.0).round() / 100.0,
            "clear_lamp": lamp_label(lamp),
            "clear_lamp_code": lamp,
            "times_completed": times,
        }));
    }
    scores.sort_by(|a, b| {
        let na = a.get("notation_rate").and_then(|v| v.as_f64()).unwrap_or(0.0);
        let nb = b.get("notation_rate").and_then(|v| v.as_f64()).unwrap_or(0.0);
        nb.total_cmp(&na)
    });
    scores
}

async fn me_scores(
    State(st): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<ScoresQuery>,
) -> Response {
    let web_user = match require_web_user(&st, &headers).await {
        Ok(u) => u,
        Err(resp) => return resp,
    };
    let gid = match require_active_game_user(&st, &web_user) {
        Ok(id) => id,
        Err(resp) => return resp,
    };
    let scores = build_scores_for_user(&st, gid, q.difficulty).await;
    Json(json!({ "ok": true, "scores": scores })).into_response()
}

#[derive(Deserialize)]
struct BoxQuery {
    #[serde(default = "default_box_cat")]
    category: String,
}

fn default_box_cat() -> String {
    "characters".to_string()
}

pub(crate) async fn build_box_for_user(
    st: &AppState,
    gid: i64,
    cat: &str,
) -> (Vec<JsonValue>, usize) {
    match cat {
        "characters" => {
            let master = st.masterdata.get_table("CharacterMaster").await;
            let meta = build_character_name_map(st).await;
            let owned = st.db.get_user_objects(gid, "Character").unwrap_or_default();
            let mut sortable: Vec<(i64, i64, i64, JsonValue)> = owned
                .into_iter()
                .map(|c| {
                    let mid = c
                        .get("characterMasterId")
                        .and_then(|v| v.as_i64())
                        .unwrap_or(0);
                    let (name, actor_name, card_name, rarity, attribute) = meta
                        .get(&mid)
                        .cloned()
                        .unwrap_or_else(|| (format!("Character #{mid}"), String::new(), String::new(), 0, 0));
                    let level = c.get("level").and_then(|v| v.as_i64()).unwrap_or(1);
                    let val = json!({
                        "id": c.get("id"),
                        "master_id": mid,
                        "name": name,
                        "actor_name": actor_name,
                        "card_name": card_name,
                        "level": level,
                        "rarity": if rarity > 0 { Some(rarity) } else { None },
                        "attribute": attribute,
                        "talent_stage": c.get("talentStage").and_then(|v| v.as_i64()).unwrap_or(0),
                        "awakening_phase": c.get("awakeningPhase").and_then(|v| v.as_i64()).unwrap_or(0),
                        "sense_level": c.get("senseLevel").and_then(|v| v.as_i64()).unwrap_or(1),
                        "is_favorite": c.get("isFavorite").and_then(|v| v.as_bool()).unwrap_or(false),
                    });
                    (rarity, level, mid, val)
                })
                .collect();
            sortable.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)).then_with(|| a.2.cmp(&b.2)));
            (sortable.into_iter().map(|x| x.3).collect(), master.len())
        }
        "posters" => {
            let master = st.masterdata.get_table("PosterMaster").await;
            let meta: HashMap<i64, (String, i64)> = master
                .iter()
                .filter_map(|r| {
                    let id = r.get("id").and_then(|v| v.as_i64())?;
                    let name = r
                        .get("name")
                        .or_else(|| r.get("title"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    let rarity = r.get("rarity").and_then(|v| v.as_i64()).unwrap_or(0);
                    Some((id, (name, rarity)))
                })
                .collect();
            let owned = st.db.get_user_objects(gid, "Poster").unwrap_or_default();
            let mut sortable: Vec<(i64, i64, i64, JsonValue)> = owned
                .into_iter()
                .map(|p| {
                    let mid = p
                        .get("posterMasterId")
                        .and_then(|v| v.as_i64())
                        .unwrap_or(0);
                    let (name, rarity) = meta
                        .get(&mid)
                        .cloned()
                        .unwrap_or_else(|| (format!("Poster #{mid}"), 0));
                    let level = p.get("level").and_then(|v| v.as_i64()).unwrap_or(1);
                    let val = json!({
                        "id": p.get("id"),
                        "master_id": mid,
                        "name": if name.is_empty() { format!("Poster #{mid}") } else { name },
                        "level": level,
                        "rarity": if rarity > 0 { Some(rarity) } else { None },
                        "breakthrough_phase": p.get("breakthroughPhase").and_then(|v| v.as_i64()).unwrap_or(0),
                        "is_favorite": p.get("isFavorite").and_then(|v| v.as_bool()).unwrap_or(false),
                    });
                    (rarity, level, mid, val)
                })
                .collect();
            sortable.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)).then_with(|| a.2.cmp(&b.2)));
            (sortable.into_iter().map(|x| x.3).collect(), master.len())
        }
        "accessories" => {
            let master = st.masterdata.get_table("AccessoryMaster").await;
            let meta: HashMap<i64, (String, i64)> = master
                .iter()
                .filter_map(|r| {
                    let id = r.get("id").and_then(|v| v.as_i64())?;
                    let name = r
                        .get("name")
                        .or_else(|| r.get("title"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    let rarity = r.get("rarity").and_then(|v| v.as_i64()).unwrap_or(0);
                    Some((id, (name, rarity)))
                })
                .collect();
            let owned = st.db.get_user_objects(gid, "Accessory").unwrap_or_default();
            let mut sortable: Vec<(i64, i64, i64, JsonValue)> = owned
                .into_iter()
                .map(|a| {
                    let mid = a
                        .get("accessoryMasterId")
                        .and_then(|v| v.as_i64())
                        .unwrap_or(0);
                    let (name, rarity) = meta
                        .get(&mid)
                        .cloned()
                        .unwrap_or_else(|| (format!("Accessory #{mid}"), 0));
                    let level = a.get("level").and_then(|v| v.as_i64()).unwrap_or(1);
                    let val = json!({
                        "id": a.get("id"),
                        "master_id": mid,
                        "name": if name.is_empty() { format!("Accessory #{mid}") } else { name },
                        "level": level,
                        "rarity": if rarity > 0 { Some(rarity) } else { None },
                        "locked": a.get("locked").and_then(|v| v.as_bool()).unwrap_or(false),
                        "is_favorite": a.get("isFavorite").and_then(|v| v.as_bool()).unwrap_or(false),
                    });
                    (rarity, level, mid, val)
                })
                .collect();
            sortable.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)).then_with(|| a.2.cmp(&b.2)));
            (sortable.into_iter().map(|x| x.3).collect(), master.len())
        }
        "costumes" => {
            let master = st.masterdata.get_table("CostumeMaster").await;
            let meta: HashMap<i64, (String, bool)> = master
                .iter()
                .filter_map(|r| {
                    let id = r.get("id").and_then(|v| v.as_i64())?;
                    let name = r
                        .get("name")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    let is_default = r.get("is_default").and_then(|v| v.as_bool()).unwrap_or(false);
                    Some((id, (name, is_default)))
                })
                .collect();
            let owned = st.db.get_user_objects(gid, "Costume").unwrap_or_default();
            let mut list: Vec<(i64, JsonValue)> = owned
                .into_iter()
                .map(|c| {
                    let mid = c.get("costumeMasterId").and_then(|v| v.as_i64()).unwrap_or(0);
                    let (name, is_default) = meta
                        .get(&mid)
                        .cloned()
                        .unwrap_or_else(|| (format!("Costume #{mid}"), false));
                    let val = json!({
                        "id": c.get("id"),
                        "master_id": mid,
                        "name": if name.is_empty() { format!("Costume #{mid}") } else { name },
                        "is_default": is_default,
                    });
                    (mid, val)
                })
                .collect();
            list.sort_by_key(|x| x.0);
            (list.into_iter().map(|x| x.1).collect(), master.len())
        }
        "musics" => {
            let master = st.masterdata.get_table("MusicMaster").await;
            let meta: HashMap<i64, (String, String)> = master
                .iter()
                .filter_map(|r| {
                    let id = r.get("id").and_then(|v| v.as_i64())?;
                    let name = r
                        .get("name")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    let composer = r
                        .get("composer")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    Some((id, (name, composer)))
                })
                .collect();
            let owned = st.db.get_user_objects(gid, "Music").unwrap_or_default();
            let mut list: Vec<(i64, JsonValue)> = owned
                .into_iter()
                .map(|m| {
                    let mid = m.get("musicMasterId").and_then(|v| v.as_i64()).unwrap_or(0);
                    let (name, composer) = meta
                        .get(&mid)
                        .cloned()
                        .unwrap_or_else(|| (format!("Music #{mid}"), String::new()));
                    let val = json!({
                        "id": m.get("id"),
                        "master_id": mid,
                        "name": if name.is_empty() { format!("Music #{mid}") } else { name },
                        "composer": composer,
                        "stella_released": m.get("stellaReleased").and_then(|v| v.as_bool()).unwrap_or(false),
                        "olivier_status": m.get("olivierReleaseStatus").and_then(|v| v.as_i64()).unwrap_or(0),
                        "vocal_version": m.get("vocalVersion").and_then(|v| v.as_i64()).unwrap_or(0),
                    });
                    (mid, val)
                })
                .collect();
            list.sort_by_key(|x| x.0);
            (list.into_iter().map(|x| x.1).collect(), master.len())
        }
        "photos" => {
            let photos = st.db.list_user_photos(gid).unwrap_or_default();
            let total = photos.len();
            let list = photos
                .into_iter()
                .map(|p| {
                    json!({
                        "id": p.photo_id,
                        "master_id": p.photo_id,
                        "name": if p.title.is_empty() { format!("Photo #{}", p.photo_id) } else { p.title },
                        "created_at": p.created_at,
                    })
                })
                .collect();
            (list, total)
        }
        "items" => {
            let master = st.masterdata.get_table("ItemMaster").await;
            let meta: HashMap<i64, (String, i64, i64, String)> = master
                .iter()
                .filter_map(|r| {
                    let id = r.get("id").and_then(|v| v.as_i64())?;
                    let name = r
                        .get("name")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    let rarity = r.get("rarity").and_then(|v| v.as_i64()).unwrap_or(0);
                    let category = r.get("category").and_then(|v| v.as_i64()).unwrap_or(0);
                    let desc = r
                        .get("description")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    Some((id, (name, rarity, category, desc)))
                })
                .collect();
            let owned = st.db.get_user_objects(gid, "Item").unwrap_or_default();
            let mut sortable: Vec<(i64, i64, JsonValue)> = owned
                .into_iter()
                .map(|it| {
                    let mid = it
                        .get("itemMasterId")
                        .and_then(|v| v.as_i64())
                        .unwrap_or(0);
                    let (name, rarity, category, desc) = meta
                        .get(&mid)
                        .cloned()
                        .unwrap_or_else(|| (format!("Item #{mid}"), 0, 0, String::new()));
                    let stock = it.get("stock").and_then(|v| v.as_i64()).unwrap_or(0);
                    let val = json!({
                        "id": it.get("id"),
                        "master_id": mid,
                        "name": if name.is_empty() { format!("Item #{mid}") } else { name },
                        "quantity": stock,
                        "count": stock,
                        "rarity": if rarity > 0 { Some(rarity) } else { None },
                        "category": category,
                        "description": desc,
                    });
                    (stock, mid, val)
                })
                .collect();
            sortable.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
            (sortable.into_iter().map(|x| x.2).collect(), master.len())
        }
        _ => (Vec::new(), 0),
    }
}

async fn me_box(
    State(st): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<BoxQuery>,
) -> Response {
    let web_user = match require_web_user(&st, &headers).await {
        Ok(u) => u,
        Err(resp) => return resp,
    };
    let gid = match require_active_game_user(&st, &web_user) {
        Ok(id) => id,
        Err(resp) => return resp,
    };

    let cat = q.category.trim().to_ascii_lowercase();
    let (items, total_master) = build_box_for_user(&st, gid, &cat).await;

    Json(json!({
        "ok": true,
        "category": cat,
        "owned_count": items.len(),
        "total_master": total_master,
        "items": items,
    }))
    .into_response()
}

pub(crate) async fn build_gacha_history_for_user(st: &AppState, gid: i64) -> Vec<JsonValue> {
    let gacha_master = st.masterdata.get_table("GachaMaster").await;
    let gacha_names: HashMap<i64, String> = gacha_master
        .iter()
        .filter_map(|g| {
            let id = g.get("id").and_then(|v| v.as_i64())?;
            let name = g
                .get("name")
                .or_else(|| g.get("title"))
                .and_then(|v| v.as_str())?
                .to_string();
            Some((id, name))
        })
        .collect();

    let char_meta = build_character_name_map(st).await;
    let poster_meta: HashMap<i64, (String, i64)> = st
        .masterdata
        .get_table("PosterMaster")
        .await
        .iter()
        .filter_map(|r| {
            let id = r.get("id").and_then(|v| v.as_i64())?;
            let name = r
                .get("name")
                .or_else(|| r.get("title"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let rarity = r.get("rarity").and_then(|v| v.as_i64()).unwrap_or(0);
            Some((id, (name, rarity)))
        })
        .collect();
    let acc_meta: HashMap<i64, (String, i64)> = st
        .masterdata
        .get_table("AccessoryMaster")
        .await
        .iter()
        .filter_map(|r| {
            let id = r.get("id").and_then(|v| v.as_i64())?;
            let name = r.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let rarity = r.get("rarity").and_then(|v| v.as_i64()).unwrap_or(0);
            Some((id, (name, rarity)))
        })
        .collect();
    let costume_meta: HashMap<i64, String> = st
        .masterdata
        .get_table("CostumeMaster")
        .await
        .iter()
        .filter_map(|r| {
            let id = r.get("id").and_then(|v| v.as_i64())?;
            let name = r.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string();
            Some((id, name))
        })
        .collect();
    let item_meta: HashMap<i64, (String, i64)> = st
        .masterdata
        .get_table("ItemMaster")
        .await
        .iter()
        .filter_map(|r| {
            let id = r.get("id").and_then(|v| v.as_i64())?;
            let name = r.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let rarity = r.get("rarity").and_then(|v| v.as_i64()).unwrap_or(0);
            Some((id, (name, rarity)))
        })
        .collect();

    let rows = st.db.list_gacha_histories(gid, 100).unwrap_or_default();
    rows.into_iter()
        .map(|h| {
            let raw_results: Vec<JsonValue> =
                serde_json::from_str(&h.results_json).unwrap_or_default();
            let enriched_results: Vec<JsonValue> = raw_results
                .iter()
                .map(|item| {
                    let tt = item.get("thing_type").and_then(|v| v.as_i64()).unwrap_or(0);
                    let tid = item.get("thing_id").and_then(|v| v.as_i64()).unwrap_or(0);
                    let qty = item.get("quantity").and_then(|v| v.as_i64()).unwrap_or(1);
                    let raw_rarity = item.get("rarity").and_then(|v| v.as_i64()).unwrap_or(0);
                    let (name, master_rarity, asset_kind): (String, i64, Option<&'static str>) =
                        match tt {
                            2 => char_meta
                                .get(&tid)
                                .map(|c| {
                                    (
                                        if c.0.is_empty() {
                                            format!("Character #{tid}")
                                        } else {
                                            c.0.clone()
                                        },
                                        c.3,
                                        Some("character"),
                                    )
                                })
                                .unwrap_or_else(|| (format!("Character #{tid}"), 0, Some("character"))),
                            3 => poster_meta
                                .get(&tid)
                                .map(|p| {
                                    (
                                        if p.0.is_empty() {
                                            format!("Poster #{tid}")
                                        } else {
                                            p.0.clone()
                                        },
                                        p.1,
                                        Some("poster"),
                                    )
                                })
                                .unwrap_or_else(|| (format!("Poster #{tid}"), 0, Some("poster"))),
                            4 => acc_meta
                                .get(&tid)
                                .map(|a| {
                                    (
                                        if a.0.is_empty() {
                                            format!("Accessory #{tid}")
                                        } else {
                                            a.0.clone()
                                        },
                                        a.1,
                                        None,
                                    )
                                })
                                .unwrap_or_else(|| (format!("Accessory #{tid}"), 0, None)),
                            5 => costume_meta
                                .get(&tid)
                                .map(|s| {
                                    (
                                        if s.is_empty() {
                                            format!("Costume #{tid}")
                                        } else {
                                            s.clone()
                                        },
                                        0,
                                        None,
                                    )
                                })
                                .unwrap_or_else(|| (format!("Costume #{tid}"), 0, None)),
                            1 => item_meta
                                .get(&tid)
                                .map(|i| {
                                    (
                                        if i.0.is_empty() {
                                            format!("Item #{tid}")
                                        } else {
                                            i.0.clone()
                                        },
                                        i.1,
                                        None,
                                    )
                                })
                                .unwrap_or_else(|| (format!("Item #{tid}"), 0, None)),
                            _ => (format!("Thing #{tid}"), 0, None),
                        };
                    let rarity = if raw_rarity > 0 { raw_rarity } else { master_rarity };
                    json!({
                        "thing_type": tt,
                        "thing_id": tid,
                        "name": name,
                        "rarity": rarity,
                        "quantity": qty,
                        "asset_kind": asset_kind,
                    })
                })
                .collect();
            let gacha_name = gacha_names
                .get(&h.gacha_master_id)
                .cloned()
                .unwrap_or_else(|| format!("Gacha #{}", h.gacha_master_id));
            json!({
                "id": h.id,
                "gacha_master_id": h.gacha_master_id,
                "gacha_name": gacha_name,
                "draw_count": h.draw_count,
                "results": enriched_results,
                "summary": format!("{} 抽", h.draw_count),
                "created_at": h.created_at,
            })
        })
        .collect()
}

async fn me_gacha_history(State(st): State<AppState>, headers: HeaderMap) -> Response {
    let web_user = match require_web_user(&st, &headers).await {
        Ok(u) => u,
        Err(resp) => return resp,
    };
    let gid = match require_active_game_user(&st, &web_user) {
        Ok(id) => id,
        Err(resp) => return resp,
    };
    let histories = build_gacha_history_for_user(&st, gid).await;
    Json(json!({ "ok": true, "histories": histories })).into_response()
}

#[derive(Deserialize)]
struct ExportQuery {
    #[serde(default = "default_export_fmt")]
    format: String,
}

fn default_export_fmt() -> String {
    "json".to_string()
}

async fn me_export(
    State(st): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<ExportQuery>,
) -> Response {
    let web_user = match require_web_user(&st, &headers).await {
        Ok(u) => u,
        Err(resp) => return resp,
    };
    let gid = match require_active_game_user(&st, &web_user) {
        Ok(id) => id,
        Err(resp) => return resp,
    };
    let Ok(Some(bundle)) = build_user_export_bundle(&st.db, gid) else {
        return err_resp(StatusCode::NOT_FOUND, "game account not found");
    };

    let mut resp_headers = HeaderMap::new();
    match q.format.trim().to_ascii_lowercase().as_str() {
        "zip" => match build_user_zip_bytes(&bundle) {
            Ok(bytes) => {
                resp_headers.insert(header::CONTENT_TYPE, HeaderValue::from_static("application/zip"));
                if let Ok(cd) = HeaderValue::from_str(&format!(
                    "attachment; filename=\"sirius_save_{gid}.zip\""
                )) {
                    resp_headers.insert(header::CONTENT_DISPOSITION, cd);
                }
                (StatusCode::OK, resp_headers, bytes).into_response()
            }
            Err(e) => err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
        },
        _ => match serde_json::to_vec_pretty(&bundle) {
            Ok(bytes) => {
                resp_headers.insert(
                    header::CONTENT_TYPE,
                    HeaderValue::from_static("application/json; charset=utf-8"),
                );
                if let Ok(cd) = HeaderValue::from_str(&format!(
                    "attachment; filename=\"sirius_save_{gid}.json\""
                )) {
                    resp_headers.insert(header::CONTENT_DISPOSITION, cd);
                }
                (StatusCode::OK, resp_headers, bytes).into_response()
            }
            Err(e) => err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
        },
    }
}

#[derive(Deserialize)]
struct RedeemCdkeyReq {
    code: String,
}

async fn me_redeem_cdkey(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<RedeemCdkeyReq>,
) -> Response {
    let web_user = match require_web_user(&st, &headers).await {
        Ok(u) => u,
        Err(resp) => return resp,
    };
    let gid = match require_active_game_user(&st, &web_user) {
        Ok(id) => id,
        Err(resp) => return resp,
    };
    let code = req.code.trim();
    if code.is_empty() {
        return err_resp(StatusCode::BAD_REQUEST, "code is required");
    }
    let rec = match st.db.redeem_cdkey_atomic(code, gid, now_micros()) {
        Ok(r) => r,
        Err(e) => return err_resp(StatusCode::BAD_REQUEST, e.to_string()),
    };
    let (rewards_val, items) = parse_rewards_tuples(&rec.rewards_json);
    if !items.is_empty() {
        if let Err(e) = grant_things(&st.db, &st.masterdata, gid, &items).await {
            return err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
        }
    }
    st.notify_online_account_maintenance(
        gid,
        &format!("兑换码 {} 奖励已到账，请返回标题画面重新加载。", rec.code),
    )
    .await;
    st.logs.info(
        "portal",
        format!("Web 用户 @{} 为 UID {gid} 兑换 CDKey: {code}", web_user.username),
    );
    Json(json!({
        "ok": true,
        "code": rec.code,
        "title": rec.title,
        "rewards": rewards_val,
    }))
    .into_response()
}

async fn me_web_shop(State(st): State<AppState>, headers: HeaderMap) -> Response {
    let web_user = match require_web_user(&st, &headers).await {
        Ok(u) => u,
        Err(resp) => return resp,
    };
    let gid = match require_active_game_user(&st, &web_user) {
        Ok(id) => id,
        Err(resp) => return resp,
    };
    let offers: Vec<JsonValue> = st
        .db
        .list_web_shop_offers(true)
        .unwrap_or_default()
        .into_iter()
        .map(|o| {
            let claimed = st.db.count_web_shop_claims(o.offer_id, gid).unwrap_or(0);
            let can_claim = o.max_claims_per_user <= 0 || claimed < o.max_claims_per_user;
            let rewards: JsonValue =
                serde_json::from_str(&o.rewards_json).unwrap_or_else(|_| json!([]));
            json!({
                "id": o.offer_id,
                "offer_id": o.offer_id,
                "title": o.title,
                "description": o.description,
                "category": o.category,
                "price_label": o.price_label,
                "rewards": rewards,
                "claimed_count": claimed,
                "max_claims": o.max_claims_per_user,
                "max_claims_per_user": o.max_claims_per_user,
                "can_claim": can_claim,
            })
        })
        .collect();
    Json(json!({ "ok": true, "offers": offers })).into_response()
}

async fn me_claim_web_shop(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(offer_id): Path<i64>,
) -> Response {
    let web_user = match require_web_user(&st, &headers).await {
        Ok(u) => u,
        Err(resp) => return resp,
    };
    let gid = match require_active_game_user(&st, &web_user) {
        Ok(id) => id,
        Err(resp) => return resp,
    };
    let offer = match st.db.record_web_shop_claim_atomic(
        offer_id,
        gid,
        Some(web_user.web_user_id),
        now_micros(),
    ) {
        Ok(o) => o,
        Err(e) => return err_resp(StatusCode::BAD_REQUEST, e.to_string()),
    };
    let (rewards_val, items) = parse_rewards_tuples(&offer.rewards_json);
    if !items.is_empty() {
        if let Err(e) = grant_things(&st.db, &st.masterdata, gid, &items).await {
            return err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
        }
    }
    st.notify_online_account_maintenance(
        gid,
        &format!("Web 商店商品「{}」已发放到账，请返回标题画面重新加载。", offer.title),
    )
    .await;
    st.logs.info(
        "portal",
        format!(
            "Web 用户 @{} 为 UID {gid} 领取 WebShop 商品 #{} ({})",
            web_user.username, offer_id, offer.title
        ),
    );
    Json(json!({
        "ok": true,
        "offer_id": offer_id,
        "title": offer.title,
        "rewards": rewards_val,
    }))
    .into_response()
}

#[derive(Deserialize)]
struct SubmitChartReq {
    #[serde(default)]
    #[allow(dead_code)]
    music_id: i64,
    #[serde(default = "default_chart_diff")]
    difficulty: i64,
    #[serde(default)]
    filename: String,
    title: String,
    #[serde(default)]
    composer: String,
    #[serde(default)]
    lyric_writer: String,
    #[serde(default)]
    arranger: String,
    #[serde(default = "default_chart_level")]
    level: i64,
    #[serde(default)]
    note_count: i64,
    #[serde(default)]
    content: Option<String>,
    #[serde(default)]
    chart_text: Option<String>,
    #[serde(default)]
    chart_base64: Option<String>,
    #[serde(default)]
    is_encrypted_base64: bool,
    #[serde(default)]
    already_encrypted: bool,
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

fn default_chart_diff() -> i64 {
    4
}
fn default_chart_level() -> i64 {
    28
}

fn sanitize_portal_chart_filename(name: &str, difficulty: i64) -> String {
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

async fn me_submit_chart(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<SubmitChartReq>,
) -> Response {
    let web_user = match require_web_user(&st, &headers).await {
        Ok(u) => u,
        Err(resp) => return resp,
    };
    let cfg = st.config.read().await.clone();
    if !cfg.player_portal.allow_chart_submissions {
        return err_resp(StatusCode::FORBIDDEN, "chart submissions are disabled");
    }
    if req.title.trim().is_empty() {
        return err_resp(StatusCode::BAD_REQUEST, "title is required");
    }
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
    let clean_title = match apply_portal_sensitive_check(&st, req.title.trim()) {
        Ok(s) => s,
        Err(resp) => return resp,
    };
    let clean_composer = match apply_portal_sensitive_check(&st, req.composer.trim()) {
        Ok(s) => s,
        Err(resp) => return resp,
    };
    let clean_lyric_writer = match apply_portal_sensitive_check(&st, req.lyric_writer.trim()) {
        Ok(s) => s,
        Err(resp) => return resp,
    };
    let clean_arranger = match apply_portal_sensitive_check(&st, req.arranger.trim()) {
        Ok(s) => s,
        Err(resp) => return resp,
    };

    let entries: Vec<ChartDifficultyInput> = if !req.charts.is_empty() {
        req.charts
    } else {
        vec![ChartDifficultyInput {
            difficulty: req.difficulty,
            level: req.level,
            filename: req.filename.clone(),
            note_count: req.note_count,
            content: req.content.clone(),
            chart_text: req.chart_text.clone(),
            chart_base64: req.chart_base64.clone(),
            is_encrypted_base64: req.is_encrypted_base64,
            already_encrypted: req.already_encrypted,
        }]
    };

    struct PreparedPortalEntry {
        difficulty: i64,
        level: i64,
        filename: String,
        note_count: i64,
        encrypted: Vec<u8>,
    }

    let mut seen_diffs: HashSet<i64> = HashSet::new();
    let mut prepared: Vec<PreparedPortalEntry> = Vec::with_capacity(entries.len());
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
        let is_enc = entry.is_encrypted_base64 || entry.already_encrypted;
        let plain_or_b64 = entry
            .content
            .as_deref()
            .or(entry.chart_text.as_deref())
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
                Err(e) => return err_resp(StatusCode::BAD_REQUEST, format!("invalid base64: {e}")),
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
        let filename = sanitize_portal_chart_filename(&entry.filename, entry.difficulty);
        prepared.push(PreparedPortalEntry {
            difficulty: entry.difficulty,
            level: entry.level,
            filename,
            note_count,
            encrypted,
        });
    }

    let music_id = allocate_custom_music_id(&st).await;
    let charts_dir = cfg.custom_charts_dir().join(music_id.to_string());
    if let Err(e) = std::fs::create_dir_all(&charts_dir) {
        return err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
    }
    let has_cover = if let Some((cover_fname, cover_bytes)) = parsed_cover {
        if let Err(e) = write_chart_cover_image(&charts_dir, cover_fname, &cover_bytes) {
            return err_resp(StatusCode::INTERNAL_SERVER_ERROR, e);
        }
        crate::assets::ugc_storage::ugc_put_bytes_bg(
            cfg.ugc_storage.clone(),
            format!("custom_charts/{music_id}/{cover_fname}"),
            cover_bytes.to_vec(),
            None,
        );
        true
    } else {
        false
    };

    let now = now_micros();
    let approval_status = "pending";
    let author_name = if web_user.display_name.trim().is_empty() {
        web_user.username.clone()
    } else {
        web_user.display_name.clone()
    };

    let mut chart_ids: Vec<i64> = Vec::with_capacity(prepared.len());
    let mut first_filename = String::new();
    for entry in &prepared {
        let file_path = charts_dir.join(&entry.filename);
        if let Err(e) = std::fs::write(&file_path, &entry.encrypted) {
            return err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
        }
        crate::assets::ugc_storage::ugc_put_bytes_bg(
            cfg.ugc_storage.clone(),
            format!("custom_charts/{music_id}/{}", entry.filename),
            entry.encrypted.clone(),
            Some("application/octet-stream"),
        );
        if first_filename.is_empty() {
            first_filename = entry.filename.clone();
        }
        let rec = CustomChartRecord {
            id: 0,
            music_id,
            difficulty: entry.difficulty,
            filename: entry.filename.clone(),
            title: clean_title.clone(),
            composer: clean_composer.clone(),
            lyric_writer: clean_lyric_writer.clone(),
            arranger: clean_arranger.clone(),
            level: entry.level,
            note_count: entry.note_count,
            enabled: false,
            file_path: file_path.to_string_lossy().to_string(),
            music_override_json: "{}".to_string(),
            live_override_json: "{}".to_string(),
            created_at: now,
            updated_at: now,
        };
        let id = match st.db.upsert_custom_chart(&rec) {
            Ok(id) => id,
            Err(e) => return err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
        };
        let _ = st.db.set_custom_chart_submission_meta(
            id,
            Some(web_user.web_user_id),
            &author_name,
            approval_status,
        );
        let _ = st
            .db
            .set_custom_chart_approval(id, approval_status, false, now);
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

    st.logs.info(
        "portal",
        format!(
            "Web 用户 @{} 投稿自制曲目 (musicId={}, {}, charts={}, first=#{first_id}, status={approval_status}, cover={has_cover}, audio={audio_status})",
            web_user.username,
            music_id,
            clean_title,
            chart_ids.len()
        ),
    );
    Json(json!({
        "ok": true,
        "id": first_id,
        "ids": chart_ids,
        "chart_count": chart_ids.len(),
        "music_id": music_id,
        "filename": first_filename,
        "approval_status": approval_status,
        "enabled": false,
        "has_cover": has_cover,
        "audio_status": audio_status,
        "audio_error": audio_error,
    }))
    .into_response()
}

// ---- Web Portal Friends Management ----

#[derive(Deserialize, Default)]
struct FriendTargetReq {
    #[serde(default)]
    target: Option<String>,
    #[serde(default)]
    target_user_id: Option<i64>,
    #[serde(default)]
    is_favorite: Option<bool>,
}

#[derive(Deserialize, Default)]
struct FriendSearchQuery {
    #[serde(default)]
    q: String,
}

fn build_portal_friend_entry(st: &AppState, target_uid: i64, is_favorite: bool) -> JsonValue {
    let acc = st.db.get_account_by_id(target_uid).ok().flatten();
    let user = st
        .db
        .get_user_object(target_uid, "User", target_uid)
        .ok()
        .flatten();
    let prof = st
        .db
        .get_user_object(target_uid, "UserProfile", target_uid)
        .ok()
        .flatten();
    let hash_user_id = st
        .db
        .get_hash_id_for_user(target_uid)
        .ok()
        .flatten()
        .unwrap_or_else(|| hash_id(target_uid));
    let is_public_rate = prof
        .as_ref()
        .and_then(|p| p.get("isPublicPlayerRate").and_then(|v| v.as_bool()))
        .unwrap_or(true);
    let player_rate = if is_public_rate {
        prof.as_ref()
            .and_then(|p| p.get("playerRate").and_then(|v| v.as_f64()))
    } else {
        None
    };
    json!({
        "user_id": target_uid,
        "hash_user_id": hash_user_id,
        "name": prof.as_ref().and_then(|p| p.get("name").and_then(|v| v.as_str())).unwrap_or("Actor"),
        "introduction": prof.as_ref().and_then(|p| p.get("introduction").and_then(|v| v.as_str())).unwrap_or(""),
        "player_rank": user.as_ref().and_then(|u| u.get("playerRank").and_then(|v| v.as_i64())).unwrap_or(1),
        "player_rate": player_rate,
        "is_public_player_rate": is_public_rate,
        "league_class": prof.as_ref().and_then(|p| p.get("leagueClass").and_then(|v| v.as_i64())).unwrap_or(0),
        "main_character_master_id": prof.as_ref().and_then(|p| p.get("mainCharacterMasterId").and_then(|v| v.as_i64())),
        "last_logged_in_at": acc.map(|a| a.last_login_at).unwrap_or(0),
        "is_favorite": is_favorite,
    })
}

fn resolve_portal_friend_target(st: &AppState, req: &FriendTargetReq) -> Option<i64> {
    if let Some(uid) = req.target_user_id {
        if st.db.get_account_by_id(uid).ok().flatten().is_some() {
            return Some(uid);
        }
    }
    if let Some(raw) = req.target.as_deref() {
        return resolve_user_id_str(&st.db, raw);
    }
    None
}

async fn me_friends_overview(State(st): State<AppState>, headers: HeaderMap) -> Response {
    let web_user = match require_web_user(&st, &headers).await {
        Ok(u) => u,
        Err(resp) => return resp,
    };
    let gid = match require_active_game_user(&st, &web_user) {
        Ok(id) => id,
        Err(resp) => return resp,
    };
    let fstate = load_friend_state(&st.db, gid);
    let my_hash_id = st
        .db
        .get_hash_id_for_user(gid)
        .ok()
        .flatten()
        .unwrap_or_else(|| hash_id(gid));

    let mut fav_friends: Vec<JsonValue> = Vec::new();
    let mut reg_friends: Vec<JsonValue> = Vec::new();
    for &fid in &fstate.friends {
        let is_fav = fstate.favorites.contains(&fid);
        let item = build_portal_friend_entry(&st, fid, is_fav);
        if is_fav {
            fav_friends.push(item);
        } else {
            reg_friends.push(item);
        }
    }
    fav_friends.extend(reg_friends);

    let incoming: Vec<JsonValue> = fstate
        .incoming
        .iter()
        .map(|&uid| build_portal_friend_entry(&st, uid, false))
        .collect();
    let outgoing: Vec<JsonValue> = fstate
        .outgoing
        .iter()
        .map(|&uid| build_portal_friend_entry(&st, uid, false))
        .collect();
    let blocked: Vec<JsonValue> = fstate
        .blocked
        .iter()
        .map(|&uid| build_portal_friend_entry(&st, uid, false))
        .collect();

    Json(json!({
        "ok": true,
        "my_user_id": gid,
        "my_hash_id": my_hash_id,
        "friends": fav_friends,
        "incoming": incoming,
        "outgoing": outgoing,
        "blocked": blocked,
    }))
    .into_response()
}

async fn me_friends_search(
    State(st): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<FriendSearchQuery>,
) -> Response {
    let web_user = match require_web_user(&st, &headers).await {
        Ok(u) => u,
        Err(resp) => return resp,
    };
    let gid = match require_active_game_user(&st, &web_user) {
        Ok(id) => id,
        Err(resp) => return resp,
    };
    let needle = q.q.trim();
    if needle.is_empty() {
        return Json(json!({ "ok": true, "results": [] })).into_response();
    }

    let fstate = load_friend_state(&st.db, gid);
    let mut matched_uids: Vec<i64> = Vec::new();
    if let Some(exact) = resolve_user_id_str(&st.db, needle) {
        if exact != gid {
            matched_uids.push(exact);
        }
    }

    let needle_lower = needle.to_ascii_lowercase();
    for uid in st.db.list_account_ids().unwrap_or_default() {
        if uid == gid || matched_uids.contains(&uid) {
            continue;
        }
        let name = st
            .db
            .get_user_object(uid, "UserProfile", uid)
            .ok()
            .flatten()
            .and_then(|p| p.get("name").and_then(|v| v.as_str()).map(|s| s.to_string()))
            .unwrap_or_default();
        let hash_val = st
            .db
            .get_hash_id_for_user(uid)
            .ok()
            .flatten()
            .unwrap_or_else(|| hash_id(uid));
        if name.to_ascii_lowercase().contains(&needle_lower)
            || hash_val.eq_ignore_ascii_case(needle)
            || uid.to_string() == needle
        {
            matched_uids.push(uid);
            if matched_uids.len() >= 20 {
                break;
            }
        }
    }

    let results: Vec<JsonValue> = matched_uids
        .into_iter()
        .map(|uid| {
            let relation = if fstate.friends.contains(&uid) {
                "friend"
            } else if fstate.blocked.contains(&uid) {
                "blocked"
            } else if fstate.outgoing.contains(&uid) {
                "outgoing"
            } else if fstate.incoming.contains(&uid) {
                "incoming"
            } else {
                "none"
            };
            let mut obj = build_portal_friend_entry(&st, uid, fstate.favorites.contains(&uid));
            if let Some(m) = obj.as_object_mut() {
                m.insert("relation".to_string(), json!(relation));
            }
            obj
        })
        .collect();

    Json(json!({ "ok": true, "results": results })).into_response()
}

async fn me_friends_send_request(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<FriendTargetReq>,
) -> Response {
    let web_user = match require_web_user(&st, &headers).await {
        Ok(u) => u,
        Err(resp) => return resp,
    };
    let gid = match require_active_game_user(&st, &web_user) {
        Ok(id) => id,
        Err(resp) => return resp,
    };
    let Some(target_uid) = resolve_portal_friend_target(&st, &req) else {
        return err_resp(StatusCode::NOT_FOUND, "target player not found");
    };
    if target_uid == gid {
        return err_resp(StatusCode::BAD_REQUEST, "cannot add yourself");
    }
    let mut my_st = load_friend_state(&st.db, gid);
    let mut target_st = load_friend_state(&st.db, target_uid);
    if my_st.blocked.contains(&target_uid) || target_st.blocked.contains(&gid) {
        return err_resp(StatusCode::FORBIDDEN, "friend request blocked");
    }
    if my_st.friends.contains(&target_uid) {
        return Json(json!({ "ok": true, "status": "already_friends" })).into_response();
    }
    if my_st.incoming.contains(&target_uid) {
        my_st.incoming.retain(|&x| x != target_uid);
        target_st.outgoing.retain(|&x| x != gid);
        my_st.friends.push(target_uid);
        if !target_st.friends.contains(&gid) {
            target_st.friends.push(gid);
        }
        save_friend_state(&st.db, gid, &my_st);
        save_friend_state(&st.db, target_uid, &target_st);
        st.notify_online_account_maintenance(gid, "您的好友列表已在 Web 端更新，请返回标题画面刷新。")
            .await;
        st.notify_online_account_maintenance(target_uid, "您的好友列表已更新，请返回标题画面刷新。")
            .await;
        return Json(json!({ "ok": true, "status": "accepted" })).into_response();
    }
    if !my_st.outgoing.contains(&target_uid) {
        my_st.outgoing.push(target_uid);
    }
    if !target_st.incoming.contains(&gid) {
        target_st.incoming.push(gid);
    }
    save_friend_state(&st.db, gid, &my_st);
    save_friend_state(&st.db, target_uid, &target_st);
    st.notify_online_account_maintenance(gid, "您已在 Web 端发送好友申请，请返回标题画面刷新。")
        .await;
    st.notify_online_account_maintenance(target_uid, "您收到新的好友申请，请返回标题画面刷新。")
        .await;
    Json(json!({ "ok": true, "status": "sent" })).into_response()
}

async fn me_friends_accept(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<FriendTargetReq>,
) -> Response {
    let web_user = match require_web_user(&st, &headers).await {
        Ok(u) => u,
        Err(resp) => return resp,
    };
    let gid = match require_active_game_user(&st, &web_user) {
        Ok(id) => id,
        Err(resp) => return resp,
    };
    let Some(from_uid) = resolve_portal_friend_target(&st, &req) else {
        return err_resp(StatusCode::NOT_FOUND, "target player not found");
    };
    let mut my_st = load_friend_state(&st.db, gid);
    let mut from_st = load_friend_state(&st.db, from_uid);
    my_st.incoming.retain(|&x| x != from_uid);
    from_st.outgoing.retain(|&x| x != gid);
    if !my_st.friends.contains(&from_uid) {
        my_st.friends.push(from_uid);
    }
    if !from_st.friends.contains(&gid) {
        from_st.friends.push(gid);
    }
    save_friend_state(&st.db, gid, &my_st);
    save_friend_state(&st.db, from_uid, &from_st);
    st.notify_online_account_maintenance(gid, "您的好友列表已在 Web 端更新，请返回标题画面刷新。")
        .await;
    st.notify_online_account_maintenance(from_uid, "您的好友申请已通过，请返回标题画面刷新。")
        .await;
    Json(json!({ "ok": true })).into_response()
}

async fn me_friends_deny(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<FriendTargetReq>,
) -> Response {
    let web_user = match require_web_user(&st, &headers).await {
        Ok(u) => u,
        Err(resp) => return resp,
    };
    let gid = match require_active_game_user(&st, &web_user) {
        Ok(id) => id,
        Err(resp) => return resp,
    };
    let Some(from_uid) = resolve_portal_friend_target(&st, &req) else {
        return err_resp(StatusCode::NOT_FOUND, "target player not found");
    };
    let mut my_st = load_friend_state(&st.db, gid);
    let mut from_st = load_friend_state(&st.db, from_uid);
    my_st.incoming.retain(|&x| x != from_uid);
    from_st.outgoing.retain(|&x| x != gid);
    save_friend_state(&st.db, gid, &my_st);
    save_friend_state(&st.db, from_uid, &from_st);
    st.notify_online_account_maintenance(gid, "您的好友列表已在 Web 端更新，请返回标题画面刷新。")
        .await;
    Json(json!({ "ok": true })).into_response()
}

async fn me_friends_cancel(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<FriendTargetReq>,
) -> Response {
    let web_user = match require_web_user(&st, &headers).await {
        Ok(u) => u,
        Err(resp) => return resp,
    };
    let gid = match require_active_game_user(&st, &web_user) {
        Ok(id) => id,
        Err(resp) => return resp,
    };
    let Some(target_uid) = resolve_portal_friend_target(&st, &req) else {
        return err_resp(StatusCode::NOT_FOUND, "target player not found");
    };
    let mut my_st = load_friend_state(&st.db, gid);
    let mut target_st = load_friend_state(&st.db, target_uid);
    my_st.outgoing.retain(|&x| x != target_uid);
    target_st.incoming.retain(|&x| x != gid);
    save_friend_state(&st.db, gid, &my_st);
    save_friend_state(&st.db, target_uid, &target_st);
    st.notify_online_account_maintenance(gid, "您的好友申请已在 Web 端撤回，请返回标题画面刷新。")
        .await;
    Json(json!({ "ok": true })).into_response()
}

async fn me_friends_remove(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<FriendTargetReq>,
) -> Response {
    let web_user = match require_web_user(&st, &headers).await {
        Ok(u) => u,
        Err(resp) => return resp,
    };
    let gid = match require_active_game_user(&st, &web_user) {
        Ok(id) => id,
        Err(resp) => return resp,
    };
    let Some(target_uid) = resolve_portal_friend_target(&st, &req) else {
        return err_resp(StatusCode::NOT_FOUND, "target player not found");
    };
    let mut my_st = load_friend_state(&st.db, gid);
    let mut target_st = load_friend_state(&st.db, target_uid);
    my_st.friends.retain(|&x| x != target_uid);
    my_st.favorites.retain(|&x| x != target_uid);
    target_st.friends.retain(|&x| x != gid);
    target_st.favorites.retain(|&x| x != gid);
    save_friend_state(&st.db, gid, &my_st);
    save_friend_state(&st.db, target_uid, &target_st);
    st.notify_online_account_maintenance(gid, "您的好友关系已在 Web 端变更，请返回标题画面刷新。")
        .await;
    st.notify_online_account_maintenance(target_uid, "您的好友列表已更新，请返回标题画面刷新。")
        .await;
    Json(json!({ "ok": true })).into_response()
}

async fn me_friends_favorite(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<FriendTargetReq>,
) -> Response {
    let web_user = match require_web_user(&st, &headers).await {
        Ok(u) => u,
        Err(resp) => return resp,
    };
    let gid = match require_active_game_user(&st, &web_user) {
        Ok(id) => id,
        Err(resp) => return resp,
    };
    let Some(target_uid) = resolve_portal_friend_target(&st, &req) else {
        return err_resp(StatusCode::NOT_FOUND, "target player not found");
    };
    let fav = req.is_favorite.unwrap_or(true);
    let mut my_st = load_friend_state(&st.db, gid);
    if fav {
        if my_st.friends.contains(&target_uid) && !my_st.favorites.contains(&target_uid) {
            my_st.favorites.push(target_uid);
        }
    } else {
        my_st.favorites.retain(|&x| x != target_uid);
    }
    save_friend_state(&st.db, gid, &my_st);
    st.notify_online_account_maintenance(gid, "您的特别关注好友已在 Web 端更新，请返回标题画面刷新。")
        .await;
    Json(json!({ "ok": true, "is_favorite": fav })).into_response()
}

async fn me_friends_block(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<FriendTargetReq>,
) -> Response {
    let web_user = match require_web_user(&st, &headers).await {
        Ok(u) => u,
        Err(resp) => return resp,
    };
    let gid = match require_active_game_user(&st, &web_user) {
        Ok(id) => id,
        Err(resp) => return resp,
    };
    let Some(target_uid) = resolve_portal_friend_target(&st, &req) else {
        return err_resp(StatusCode::NOT_FOUND, "target player not found");
    };
    if target_uid == gid {
        return err_resp(StatusCode::BAD_REQUEST, "cannot block yourself");
    }
    let mut my_st = load_friend_state(&st.db, gid);
    let mut target_st = load_friend_state(&st.db, target_uid);
    my_st.friends.retain(|&x| x != target_uid);
    my_st.favorites.retain(|&x| x != target_uid);
    my_st.incoming.retain(|&x| x != target_uid);
    my_st.outgoing.retain(|&x| x != target_uid);
    if !my_st.blocked.contains(&target_uid) {
        my_st.blocked.push(target_uid);
    }
    target_st.friends.retain(|&x| x != gid);
    target_st.favorites.retain(|&x| x != gid);
    target_st.incoming.retain(|&x| x != gid);
    target_st.outgoing.retain(|&x| x != gid);
    save_friend_state(&st.db, gid, &my_st);
    save_friend_state(&st.db, target_uid, &target_st);
    let hashed = st
        .db
        .get_hash_id_for_user(target_uid)
        .ok()
        .flatten()
        .unwrap_or_else(|| hash_id(target_uid));
    let _ = st.db.upsert_user_object(
        gid,
        "UserBlock",
        target_uid,
        &json!({ "id": target_uid, "blockUserId": hashed }),
    );
    st.notify_online_account_maintenance(gid, "您的黑名单已在 Web 端更新，请返回标题画面刷新。")
        .await;
    Json(json!({ "ok": true })).into_response()
}

async fn me_friends_unblock(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<FriendTargetReq>,
) -> Response {
    let web_user = match require_web_user(&st, &headers).await {
        Ok(u) => u,
        Err(resp) => return resp,
    };
    let gid = match require_active_game_user(&st, &web_user) {
        Ok(id) => id,
        Err(resp) => return resp,
    };
    let Some(target_uid) = resolve_portal_friend_target(&st, &req) else {
        return err_resp(StatusCode::NOT_FOUND, "target player not found");
    };
    let mut my_st = load_friend_state(&st.db, gid);
    my_st.blocked.retain(|&x| x != target_uid);
    save_friend_state(&st.db, gid, &my_st);
    let _ = st.db.delete_user_object(gid, "UserBlock", target_uid);
    st.notify_online_account_maintenance(gid, "您的黑名单已在 Web 端更新，请返回标题画面刷新。")
        .await;
    Json(json!({ "ok": true })).into_response()
}

// ---- Targeted Per-Account Chart Push ----

#[derive(Deserialize, Default)]
struct PushedChartsQuery {
    game_user_id: Option<i64>,
}

async fn me_list_pushed_charts(
    State(st): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<PushedChartsQuery>,
) -> Response {
    let web_user = match require_web_user(&st, &headers).await {
        Ok(u) => u,
        Err(resp) => return resp,
    };
    let mut pushes = st
        .db
        .list_pushed_charts_for_web_user(web_user.web_user_id)
        .unwrap_or_default();
    if let Some(target_gid) = q.game_user_id {
        if st.db.get_binding_owner(target_gid).ok().flatten() != Some(web_user.web_user_id) {
            return err_resp(
                StatusCode::FORBIDDEN,
                "target game account is not bound to this web user",
            );
        }
        pushes.retain(|p| p.game_user_id == target_gid);
    }

    #[derive(Default)]
    struct SongGroup {
        game_user_id: i64,
        music_id: i64,
        title: String,
        composer: String,
        author_name: String,
        first_chart_id: i64,
        chart_ids: Vec<i64>,
        difficulties: Vec<i64>,
        pushed_at: i64,
    }

    let mut groups: std::collections::BTreeMap<(i64, i64), SongGroup> =
        std::collections::BTreeMap::new();
    let list: Vec<JsonValue> = pushes
        .into_iter()
        .map(|p| {
            let chart = st.db.get_custom_chart_with_meta(p.chart_id).ok().flatten();
            let mid = chart.as_ref().map(|c| c.music_id).unwrap_or(0);
            let diff = chart.as_ref().map(|c| c.difficulty).unwrap_or(0);
            let title = chart
                .as_ref()
                .map(|c| c.title.clone())
                .unwrap_or_default();
            let composer = chart
                .as_ref()
                .map(|c| c.composer.clone())
                .unwrap_or_default();
            let author_name = chart
                .as_ref()
                .map(|c| c.author_name.clone())
                .unwrap_or_default();
            let has_audio = chart
                .as_ref()
                .map(|c| !c.audio_source_path.is_empty() || c.audio_status == "converted")
                .unwrap_or(false);
            let level = chart.as_ref().map(|c| c.level).unwrap_or(0);

            if mid > 0 {
                let g = groups.entry((p.game_user_id, mid)).or_insert_with(|| SongGroup {
                    game_user_id: p.game_user_id,
                    music_id: mid,
                    title: title.clone(),
                    composer: composer.clone(),
                    author_name: author_name.clone(),
                    first_chart_id: p.chart_id,
                    chart_ids: Vec::new(),
                    difficulties: Vec::new(),
                    pushed_at: p.pushed_at,
                });
                if p.chart_id < g.first_chart_id {
                    g.first_chart_id = p.chart_id;
                }
                if !g.chart_ids.contains(&p.chart_id) {
                    g.chart_ids.push(p.chart_id);
                }
                if diff > 0 && !g.difficulties.contains(&diff) {
                    g.difficulties.push(diff);
                }
                if p.pushed_at > g.pushed_at {
                    g.pushed_at = p.pushed_at;
                }
            }

            json!({
                "game_user_id": p.game_user_id,
                "chart_id": p.chart_id,
                "pushed_by_web_user_id": p.pushed_by_web_user_id,
                "pushed_at": p.pushed_at,
                "title": title,
                "music_id": mid,
                "difficulty": diff,
                "level": level,
                "composer": composer,
                "author_name": author_name,
                "has_audio": has_audio,
            })
        })
        .collect();

    let mut pushed_songs: Vec<JsonValue> = groups
        .into_values()
        .map(|mut g| {
            g.difficulties.sort();
            json!({
                "game_user_id": g.game_user_id,
                "music_id": g.music_id,
                "title": g.title,
                "composer": g.composer,
                "author_name": g.author_name,
                "first_chart_id": g.first_chart_id,
                "chart_ids": g.chart_ids,
                "difficulties": g.difficulties,
                "pushed_at": g.pushed_at,
            })
        })
        .collect();
    pushed_songs.sort_by(|a, b| {
        b.get("pushed_at")
            .and_then(|v| v.as_i64())
            .cmp(&a.get("pushed_at").and_then(|v| v.as_i64()))
    });

    Json(json!({
        "ok": true,
        "pushes": list,
        "pushed_chart_count": list.len(),
        "pushed_song_count": pushed_songs.len(),
        "pushed_songs": pushed_songs,
    }))
    .into_response()
}

#[derive(Deserialize, Default)]
struct PushChartReq {
    game_user_id: Option<i64>,
}

async fn me_push_chart(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(chart_id): Path<i64>,
    body: Option<Json<PushChartReq>>,
) -> Response {
    let web_user = match require_web_user(&st, &headers).await {
        Ok(u) => u,
        Err(resp) => return resp,
    };
    let target_gid = body
        .and_then(|b| b.0.game_user_id)
        .or(web_user.active_game_user_id);
    let Some(gid) = target_gid else {
        return err_resp(StatusCode::BAD_REQUEST, "no bound game account selected");
    };
    if st.db.get_binding_owner(gid).ok().flatten() != Some(web_user.web_user_id) {
        return err_resp(
            StatusCode::FORBIDDEN,
            "target game account is not bound to this web user",
        );
    }
    let Ok(Some(chart)) = st.db.get_custom_chart_detail(chart_id) else {
        return err_resp(StatusCode::NOT_FOUND, "custom chart not found");
    };
    if !chart.enabled || chart.approval_status != "approved" {
        return err_resp(
            StatusCode::BAD_REQUEST,
            "chart must be approved and enabled before pushing",
        );
    }

    let song_charts: Vec<_> = st
        .db
        .list_custom_charts_with_meta(Some("approved"), None)
        .unwrap_or_default()
        .into_iter()
        .filter(|c| c.enabled && c.music_id == chart.music_id)
        .collect();
    let now = now_micros();
    let mut pushed_ids: Vec<i64> = Vec::new();
    if song_charts.is_empty() {
        if let Err(e) = st
            .db
            .push_custom_chart_to_user(gid, chart_id, web_user.web_user_id, now)
        {
            return err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
        }
        pushed_ids.push(chart_id);
    } else {
        for c in &song_charts {
            if let Err(e) = st
                .db
                .push_custom_chart_to_user(gid, c.id, web_user.web_user_id, now)
            {
                return err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
            }
            pushed_ids.push(c.id);
        }
        if !pushed_ids.contains(&chart_id) {
            let _ = st
                .db
                .push_custom_chart_to_user(gid, chart_id, web_user.web_user_id, now);
            pushed_ids.push(chart_id);
        }
    }

    let has_stella = if song_charts.is_empty() {
        chart.difficulty >= 4
    } else {
        song_charts.iter().any(|c| c.difficulty >= 4)
    };
    let has_olivier = if song_charts.is_empty() {
        chart.difficulty == 5
    } else {
        song_charts.iter().any(|c| c.difficulty == 5)
    };

    // Unlock this song's music_id & all pushed difficulties on target_gid
    let mut existing_musics = st.db.get_user_objects(gid, "Music").unwrap_or_default();
    if let Some(mut row) = existing_musics
        .drain(..)
        .find(|m| m.get("musicMasterId").and_then(|v| v.as_i64()) == Some(chart.music_id))
    {
        let rid = row.get("id").and_then(|v| v.as_i64()).unwrap_or(1);
        let old_olivier = row
            .get("olivierReleaseStatus")
            .and_then(|v| v.as_i64())
            .unwrap_or(0);
        if let Some(m) = row.as_object_mut() {
            m.insert("isPossession".to_string(), json!(true));
            if has_stella {
                m.insert("stellaReleased".to_string(), json!(true));
            }
            if has_olivier {
                m.insert("olivierReleaseStatus".to_string(), json!(old_olivier.max(3)));
            }
        }
        let _ = st.db.upsert_user_object(gid, "Music", rid, &row);
    } else if let Ok(rid) = st.db.next_user_object_id(gid, "Music") {
        let row = json!({
            "id": rid,
            "userId": gid,
            "musicMasterId": chart.music_id,
            "stellaReleased": has_stella,
            "vocalVersion": 0,
            "olivierReleaseStatus": if has_olivier { 3 } else { 0 },
            "isPossession": true,
        });
        let _ = st.db.upsert_user_object(gid, "Music", rid, &row);
    }

    // Auto-bookmark pushed custom song into お気に入り 1 (MusicBookmark flag = 1)
    let _ = ensure_music_bookmarked(&st.db, gid, chart.music_id);

    let _ = send_inbox_mail(
        &st.db,
        gid,
        &[(14, chart.music_id, 1)],
        Some(&format!("[自制谱推送] {}", chart.title)),
        Some(&format!(
            "已为您推送自制曲目「{}」(Music #{}，共 {} 个难度)并自动加入收藏1，请刷新曲库游玩！",
            chart.title,
            chart.music_id,
            pushed_ids.len()
        )),
        30,
    );

    st.notify_online_account_maintenance(
        gid,
        &format!(
            "已推送自制曲目「{}」并加入收藏，请返回标题画面重新加载。",
            chart.title
        ),
    )
    .await;

    st.logs.info(
        "portal",
        format!(
            "Web 用户 @{} 向游戏账号 UID {gid} 推送自制曲目 (musicId={}, charts={})",
            web_user.username,
            chart.music_id,
            pushed_ids.len()
        ),
    );
    Json(json!({
        "ok": true,
        "game_user_id": gid,
        "chart_id": chart_id,
        "music_id": chart.music_id,
        "pushed_chart_ids": pushed_ids,
    }))
    .into_response()
}

#[derive(Deserialize, Default)]
struct UnpushChartQuery {
    game_user_id: Option<i64>,
}

async fn me_unpush_chart(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(chart_id): Path<i64>,
    Query(q): Query<UnpushChartQuery>,
) -> Response {
    let web_user = match require_web_user(&st, &headers).await {
        Ok(u) => u,
        Err(resp) => return resp,
    };
    let Some(gid) = q.game_user_id.or(web_user.active_game_user_id) else {
        return err_resp(StatusCode::BAD_REQUEST, "no bound game account selected");
    };
    if st.db.get_binding_owner(gid).ok().flatten() != Some(web_user.web_user_id) {
        return err_resp(
            StatusCode::FORBIDDEN,
            "target game account is not bound to this web user",
        );
    }
    let mut target_chart_ids: Vec<i64> = Vec::new();
    let mut removed_music_id = 0i64;
    if let Ok(Some(rec)) = st.db.get_custom_chart_detail(chart_id) {
        removed_music_id = rec.music_id;
        for ch in st.db.list_custom_charts().unwrap_or_default() {
            if ch.music_id == rec.music_id && !target_chart_ids.contains(&ch.id) {
                target_chart_ids.push(ch.id);
            }
        }
    }
    if !target_chart_ids.contains(&chart_id) {
        target_chart_ids.push(chart_id);
    }
    let mut removed_count = 0usize;
    for cid in target_chart_ids {
        match st.db.unpush_custom_chart_from_user(gid, cid) {
            Ok(true) => removed_count += 1,
            Ok(false) => {}
            Err(e) => return err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
        }
    }
    if removed_count > 0 && removed_music_id > 0 {
        let _ = remove_music_bookmark_bit1(&st.db, gid, removed_music_id);
        st.notify_online_account_maintenance(gid, "已取消推送自制曲目，请返回标题画面重新加载。")
            .await;
    }
    Json(json!({
        "ok": true,
        "game_user_id": gid,
        "chart_id": chart_id,
        "removed": removed_count > 0,
        "removed_count": removed_count,
    }))
    .into_response()
}

// ---- User Privacy Opt-In ----

fn normalize_privacy_scopes(raw: &str) -> Vec<String> {
    let mut out = Vec::new();
    for part in raw.split(',') {
        let s = part.trim().to_ascii_lowercase();
        if matches!(s.as_str(), "profile" | "scores" | "box" | "gacha") && !out.contains(&s) {
            out.push(s);
        }
    }
    out
}

async fn me_get_privacy(State(st): State<AppState>, headers: HeaderMap) -> Response {
    let web_user = match require_web_user(&st, &headers).await {
        Ok(u) => u,
        Err(resp) => return resp,
    };
    let gid = match require_active_game_user(&st, &web_user) {
        Ok(id) => id,
        Err(resp) => return resp,
    };
    let allow = st
        .db
        .get_user_kv(gid, "allow_third_party_read")
        .ok()
        .flatten()
        .as_deref()
        == Some("1");
    let scopes_raw = st
        .db
        .get_user_kv(gid, "third_party_scopes")
        .ok()
        .flatten()
        .unwrap_or_default();
    let scopes = normalize_privacy_scopes(&scopes_raw);
    Json(json!({
        "ok": true,
        "game_user_id": gid,
        "allow_third_party_read": allow,
        "scopes": scopes,
    }))
    .into_response()
}

#[derive(Deserialize)]
struct SetPrivacyReq {
    allow_third_party_read: bool,
    #[serde(default)]
    scopes: Option<Vec<String>>,
}

async fn me_set_privacy(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<SetPrivacyReq>,
) -> Response {
    let web_user = match require_web_user(&st, &headers).await {
        Ok(u) => u,
        Err(resp) => return resp,
    };
    let gid = match require_active_game_user(&st, &web_user) {
        Ok(id) => id,
        Err(resp) => return resp,
    };
    if let Err(e) = st.db.set_user_kv(
        gid,
        "allow_third_party_read",
        if req.allow_third_party_read { "1" } else { "0" },
    ) {
        return err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
    }
    let scopes: Vec<String> = if let Some(ref raw_list) = req.scopes {
        normalize_privacy_scopes(&raw_list.join(","))
    } else {
        let existing = st
            .db
            .get_user_kv(gid, "third_party_scopes")
            .ok()
            .flatten()
            .unwrap_or_default();
        normalize_privacy_scopes(&existing)
    };
    if let Err(e) = st.db.set_user_kv(gid, "third_party_scopes", &scopes.join(",")) {
        return err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
    }
    Json(json!({
        "ok": true,
        "game_user_id": gid,
        "allow_third_party_read": req.allow_third_party_read,
        "scopes": scopes,
    }))
    .into_response()
}

// ---- Developer Self-Service ----

async fn developer_status(State(st): State<AppState>, headers: HeaderMap) -> Response {
    let web_user = match require_web_user(&st, &headers).await {
        Ok(u) => u,
        Err(resp) => return resp,
    };
    let apps = st
        .db
        .list_developer_applications(Some(web_user.web_user_id))
        .unwrap_or_default();
    let keys: Vec<JsonValue> = st
        .db
        .list_developer_api_keys(Some(web_user.web_user_id))
        .unwrap_or_default()
        .into_iter()
        .map(|k| {
            json!({
                "key_id": k.key_id,
                "web_user_id": k.web_user_id,
                "app_id": k.app_id,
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
    Json(json!({
        "ok": true,
        "applications": apps,
        "keys": keys,
    }))
    .into_response()
}

fn parse_requested_scopes_val(val: Option<&JsonValue>) -> String {
    let raw = match val {
        Some(JsonValue::Array(arr)) => arr
            .iter()
            .filter_map(|v| v.as_str())
            .collect::<Vec<_>>()
            .join(","),
        Some(JsonValue::String(s)) => s.clone(),
        _ => "profile,scores,box".to_string(),
    };
    let normalized = normalize_privacy_scopes(&raw);
    if normalized.is_empty() {
        "profile,scores,box".to_string()
    } else {
        normalized.join(",")
    }
}

async fn developer_apply(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(payload): Json<JsonValue>,
) -> Response {
    let web_user = match require_web_user(&st, &headers).await {
        Ok(u) => u,
        Err(resp) => return resp,
    };
    let app_name = payload
        .get("app_name")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or("");
    if app_name.is_empty() {
        return err_resp(StatusCode::BAD_REQUEST, "app_name is required");
    }
    let clean_app_name = match apply_portal_sensitive_check(&st, app_name) {
        Ok(s) => s,
        Err(resp) => return resp,
    };
    let description = payload
        .get("description")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();
    let clean_desc = match apply_portal_sensitive_check(&st, description) {
        Ok(s) => s,
        Err(resp) => return resp,
    };
    let contact = payload
        .get("contact")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();
    if let Ok(existing) = st.db.list_developer_applications(Some(web_user.web_user_id)) {
        if existing.iter().any(|a| a.status == "pending" || a.status == "approved") {
            return err_resp(
                StatusCode::CONFLICT,
                "Each user may only apply for one developer application",
            );
        }
    }
    let requested_scopes = parse_requested_scopes_val(payload.get("requested_scopes"));

    match st.db.create_developer_application(
        web_user.web_user_id,
        &clean_app_name,
        &clean_desc,
        contact,
        &requested_scopes,
        now_micros(),
    ) {
        Ok(app) => {
            st.logs.info(
                "portal",
                format!(
                    "Web 用户 @{} 提交开发者申请 #{}: {}",
                    web_user.username, app.id, app.app_name
                ),
            );
            Json(json!({ "ok": true, "application": app })).into_response()
        }
        Err(e) => err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

#[derive(Deserialize)]
struct CreateDevKeyReq {
    app_id: i64,
    #[serde(default)]
    name: String,
}

async fn developer_create_key(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<CreateDevKeyReq>,
) -> Response {
    let web_user = match require_web_user(&st, &headers).await {
        Ok(u) => u,
        Err(resp) => return resp,
    };
    let Ok(Some(app)) = st.db.get_developer_application(req.app_id) else {
        return err_resp(StatusCode::NOT_FOUND, "developer application not found");
    };
    if app.web_user_id != web_user.web_user_id {
        return err_resp(
            StatusCode::FORBIDDEN,
            "application does not belong to this web user",
        );
    }
    if app.status != "approved" {
        return err_resp(
            StatusCode::FORBIDDEN,
            format!("application status is '{}', must be 'approved'", app.status),
        );
    }

    let mut rand_bytes = [0u8; 16];
    rand::thread_rng().fill_bytes(&mut rand_bytes);
    let raw_key = format!("sod_dev_{}", hex::encode(rand_bytes));
    let key_prefix = raw_key[..16].to_string();
    let key_hash = crate::server::open_api::sha256_hex(&raw_key);
    let key_name = if req.name.trim().is_empty() {
        "Default Key".to_string()
    } else {
        req.name.trim().to_string()
    };

    match st.db.create_developer_api_key(
        web_user.web_user_id,
        app.id,
        &key_name,
        &key_prefix,
        &key_hash,
        &app.requested_scopes,
        app.rate_limit_per_min,
        now_micros(),
    ) {
        Ok(rec) => {
            st.logs.info(
                "portal",
                format!(
                    "Web 用户 @{} 为应用 #{} 生成 API Key #{}",
                    web_user.username, app.id, rec.key_id
                ),
            );
            Json(json!({
                "ok": true,
                "key_id": rec.key_id,
                "key_prefix": rec.key_prefix,
                "api_key": raw_key,
                "scopes": rec.scopes,
                "rate_limit_per_min": rec.rate_limit_per_min,
            }))
            .into_response()
        }
        Err(e) => err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

async fn developer_revoke_key(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(key_id): Path<i64>,
) -> Response {
    let web_user = match require_web_user(&st, &headers).await {
        Ok(u) => u,
        Err(resp) => return resp,
    };
    match st
        .db
        .revoke_developer_api_key(key_id, Some(web_user.web_user_id))
    {
        Ok(true) => Json(json!({ "ok": true })).into_response(),
        Ok(false) => err_resp(StatusCode::NOT_FOUND, "developer api key not found"),
        Err(e) => err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

#[derive(Deserialize)]
struct SandboxActionReq {
    action: String,
}

async fn me_sandbox_action(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<SandboxActionReq>,
) -> Response {
    let web_user = match require_web_user(&st, &headers).await {
        Ok(u) => u,
        Err(resp) => return resp,
    };
    let gid = match require_active_game_user(&st, &web_user) {
        Ok(id) => id,
        Err(resp) => return resp,
    };
    let portal = st.config.read().await.player_portal.clone();

    match req.action.as_str() {
        "unlock_all_music" => {
            if !portal.allow_self_unlock_all_music {
                return err_resp(
                    StatusCode::FORBIDDEN,
                    "self-service unlock_all_music is disabled",
                );
            }
            match unlock_all_music_for_user(&st.db, &st.masterdata, gid, true, true).await {
                Ok(report) => {
                    st.notify_online_account_maintenance(gid, "自助乐曲全解已完成，请返回标题画面重新加载。")
                        .await;
                    Json(json!({
                        "ok": true,
                        "report": report,
                        "message": format!("曲目全解完成：新增 {} 首，升级 {} 首", report.added, report.updated),
                    }))
                    .into_response()
                }
                Err(e) => err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
            }
        }
        "grant_resources" => {
            if !portal.allow_self_grant_resources {
                return err_resp(
                    StatusCode::FORBIDDEN,
                    "self-service grant_resources is disabled",
                );
            }
            if let Err(e) = grant_things(
                &st.db,
                &st.masterdata,
                gid,
                &[(13, 0, 10_000), (12, 0, 1_000_000), (1, 130001, 100)],
            )
            .await
            {
                return err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
            }
            st.notify_online_account_maintenance(gid, "自助资源补给已到账，请返回标题画面重新加载。")
                .await;
            Json(json!({
                "ok": true,
                "message": "已自助补充 10000 星石、100 万金币与 100 曲目券",
            }))
            .into_response()
        }
        "max_enhance" => {
            if !portal.allow_self_max_enhance {
                return err_resp(
                    StatusCode::FORBIDDEN,
                    "self-service max_enhance is disabled",
                );
            }
            let (chars, posters, accs) = max_enhance_for_user(&st.db, gid);
            st.notify_online_account_maintenance(gid, "自助满养成已完成，请返回标题画面重新加载。")
                .await;
            Json(json!({
                "ok": true,
                "updated": {
                    "characters": chars,
                    "posters": posters,
                    "accessories": accs,
                },
                "message": format!("已满养成：{chars} 角色、{posters} 海报、{accs} 饰品"),
            }))
            .into_response()
        }
        other => err_resp(
            StatusCode::BAD_REQUEST,
            format!("unknown sandbox action: {other}"),
        ),
    }
}

// ---- Game Images & Unity AssetBundle Browser Endpoints ----

#[derive(Deserialize)]
struct GameImageQuery {
    #[serde(default)]
    w: Option<u32>,
    #[serde(default)]
    variant: Option<u8>,
    #[serde(default)]
    platform: Option<String>,
}

async fn serve_game_asset_image(
    State(st): State<AppState>,
    Path((kind, id)): Path<(String, String)>,
    Query(q): Query<GameImageQuery>,
) -> Response {
    let cfg = st.config.read().await.clone();
    let plat = q.platform.as_deref().unwrap_or("ios");
    let variant = q.variant.unwrap_or(0);
    let max_w = q.w.unwrap_or(512);
    let Some(img_bytes) =
        crate::assets::unity_ab::render_game_image_png(&cfg, &st.db, &kind, &id, variant, max_w, plat)
            .await
    else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let content_type = if img_bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        "image/jpeg"
    } else if img_bytes.len() >= 12 && &img_bytes[0..4] == b"RIFF" && &img_bytes[8..12] == b"WEBP" {
        "image/webp"
    } else {
        "image/png"
    };
    let mut headers = HeaderMap::new();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("public, max-age=604800"),
    );
    (StatusCode::OK, headers, img_bytes).into_response()
}

fn sanitize_ab_rel(raw: &str) -> Option<std::path::PathBuf> {
    let mut out = std::path::PathBuf::new();
    for comp in std::path::Path::new(raw.trim_start_matches('/')).components() {
        match comp {
            std::path::Component::Normal(s) => out.push(s),
            std::path::Component::CurDir => {}
            _ => return None,
        }
    }
    Some(out)
}

#[derive(Deserialize)]
struct AbListQuery {
    #[serde(default = "default_ab_cat")]
    category: String,
    #[serde(default = "default_ab_plat")]
    platform: String,
    #[serde(default)]
    dir: String,
    #[serde(default)]
    q: String,
    #[serde(default = "default_ab_limit")]
    limit: usize,
}

fn default_ab_cat() -> String {
    "2d-assets".to_string()
}
fn default_ab_plat() -> String {
    "ios".to_string()
}
fn default_ab_limit() -> usize {
    120
}

async fn ab_list_assets(
    State(st): State<AppState>,
    Query(q): Query<AbListQuery>,
) -> Response {
    let cfg = st.config.read().await.clone();
    let root_raw = cfg.local_assets_dir.trim();
    if root_raw.is_empty() {
        return Json(json!({
            "ok": true,
            "configured": false,
            "directories": [],
            "files": [],
        }))
        .into_response();
    }
    let cat = match q.category.to_ascii_lowercase().as_str() {
        "2d-assets" => "2d-assets",
        "3d-assets" => "3d-assets",
        "cri-assets" => "cri-assets",
        _ => return err_resp(StatusCode::BAD_REQUEST, "invalid category"),
    };
    let plat = if q.platform.eq_ignore_ascii_case("android") {
        "android"
    } else {
        "ios"
    };
    let base_dir = std::path::PathBuf::from(root_raw).join(cat).join(plat);
    if !base_dir.is_dir() {
        return Json(json!({
            "ok": true,
            "configured": true,
            "category": cat,
            "platform": plat,
            "dir": q.dir,
            "directories": [],
            "files": [],
        }))
        .into_response();
    }

    let search = q.q.trim().to_ascii_lowercase();
    let limit = q.limit.clamp(1, 500);
    let Some(rel_dir) = sanitize_ab_rel(&q.dir) else {
        return err_resp(StatusCode::BAD_REQUEST, "invalid dir");
    };
    let target_dir = if rel_dir.as_os_str().is_empty() {
        base_dir.clone()
    } else {
        base_dir.join(&rel_dir)
    };
    if !target_dir.is_dir() {
        return err_resp(StatusCode::NOT_FOUND, "directory not found");
    }

    let mut dirs = Vec::new();
    let mut files = Vec::new();
    if let Ok(entries) = std::fs::read_dir(&target_dir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if !search.is_empty() && !name.to_ascii_lowercase().contains(&search) {
                continue;
            }
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            if meta.is_dir() {
                let count = std::fs::read_dir(entry.path())
                    .map(|it| it.count())
                    .unwrap_or(0);
                dirs.push(json!({
                    "name": name,
                    "count": count,
                }));
            } else if meta.is_file() {
                let rel_path = if rel_dir.as_os_str().is_empty() {
                    name.clone()
                } else {
                    format!("{}/{}", rel_dir.to_string_lossy().replace('\\', "/"), name)
                };
                files.push(json!({
                    "name": name,
                    "path": rel_path,
                    "size_bytes": meta.len(),
                }));
            }
        }
    }
    dirs.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
    files.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
    let total_files = files.len();
    if files.len() > limit {
        files.truncate(limit);
    }

    Json(json!({
        "ok": true,
        "configured": true,
        "category": cat,
        "platform": plat,
        "dir": q.dir,
        "directories": dirs,
        "files": files,
        "total_files": total_files,
    }))
    .into_response()
}

#[derive(Deserialize)]
struct AbRawQuery {
    #[serde(default = "default_ab_cat")]
    category: String,
    #[serde(default = "default_ab_plat")]
    platform: String,
    path: String,
}

async fn ab_raw_bundle(
    State(st): State<AppState>,
    Query(q): Query<AbRawQuery>,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(rel) = sanitize_ab_rel(&q.path) else {
        return err_resp(StatusCode::BAD_REQUEST, "invalid path");
    };
    let rel_str = rel.to_string_lossy().replace('\\', "/");
    if rel_str.is_empty() {
        return err_resp(StatusCode::BAD_REQUEST, "empty path");
    }
    let cat = match q.category.to_ascii_lowercase().as_str() {
        "2d-assets" => "2d-assets",
        "3d-assets" => "3d-assets",
        "cri-assets" => "cri-assets",
        _ => return err_resp(StatusCode::BAD_REQUEST, "invalid category"),
    };
    let plat = if q.platform.eq_ignore_ascii_case("android") {
        "android"
    } else {
        "ios"
    };
    let Some(bytes) =
        crate::assets::routes::load_unpacked_asset_bytes(&cfg, cat, plat, &rel_str).await
    else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let mut headers = HeaderMap::new();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/octet-stream"),
    );
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("public, max-age=86400"),
    );
    (StatusCode::OK, headers, bytes).into_response()
}

#[derive(Deserialize)]
struct AbTextureQuery {
    #[serde(default = "default_ab_cat")]
    category: String,
    #[serde(default = "default_ab_plat")]
    platform: String,
    path: String,
    #[serde(default)]
    path_id: Option<i64>,
    #[serde(default)]
    w: Option<u32>,
}

async fn ab_texture_png(
    State(st): State<AppState>,
    Query(q): Query<AbTextureQuery>,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(rel) = sanitize_ab_rel(&q.path) else {
        return err_resp(StatusCode::BAD_REQUEST, "invalid path");
    };
    let rel_str = rel.to_string_lossy().replace('\\', "/");
    let cat = match q.category.to_ascii_lowercase().as_str() {
        "2d-assets" => "2d-assets",
        "3d-assets" => "3d-assets",
        "cri-assets" => "cri-assets",
        _ => return err_resp(StatusCode::BAD_REQUEST, "invalid category"),
    };
    let plat = if q.platform.eq_ignore_ascii_case("android") {
        "android"
    } else {
        "ios"
    };
    let Some(raw_bundle) =
        crate::assets::routes::load_unpacked_asset_bytes(&cfg, cat, plat, &rel_str).await
    else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let target_pid = q.path_id;
    let max_w = q.w.unwrap_or(0);
    let decoded = tokio::task::spawn_blocking(move || -> Option<Vec<u8>> {
        let bundle = crate::assets::unity_ab::parse_unity_fs(&raw_bundle).ok()?;
        let mut texs = crate::assets::unity_ab::extract_bundle_textures(&bundle).ok()?;
        if texs.is_empty() {
            return None;
        }
        let chosen = if let Some(pid) = target_pid {
            texs.into_iter().find(|t| t.path_id == pid)?
        } else {
            texs.sort_by_key(|t| std::cmp::Reverse((t.width as u64) * (t.height as u64)));
            texs.into_iter().next()?
        };
        crate::assets::unity_ab::decode_texture_to_png(&chosen, max_w).ok()
    })
    .await
    .ok()
    .flatten();

    let Some(png_bytes) = decoded else {
        return err_resp(StatusCode::UNPROCESSABLE_ENTITY, "failed to decode texture");
    };
    let mut headers = HeaderMap::new();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static("image/png"));
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("public, max-age=86400"),
    );
    (StatusCode::OK, headers, png_bytes).into_response()
}

#[derive(Deserialize)]
struct DecodeTexQuery {
    width: u32,
    height: u32,
    format: i32,
    #[serde(default)]
    w: Option<u32>,
}

async fn ab_decode_texture(
    Query(q): Query<DecodeTexQuery>,
    body: Bytes,
) -> Response {
    if body.is_empty() || q.width == 0 || q.height == 0 || q.width > 8192 || q.height > 8192 {
        return err_resp(StatusCode::BAD_REQUEST, "invalid texture parameters");
    }
    let raw = body.to_vec();
    let max_w = q.w.unwrap_or(0);
    let png_res = tokio::task::spawn_blocking(move || -> anyhow::Result<Vec<u8>> {
        let rgba = crate::assets::unity_ab::decode_texture_bytes_to_rgba(
            &raw,
            q.width,
            q.height,
            q.format,
        )?;
        let (rw, rh, resized) =
            crate::assets::unity_ab::resize_rgba_max_width(&rgba, q.width, q.height, max_w);
        crate::assets::unity_ab::encode_png_rgba(rw, rh, &resized)
    })
    .await;

    match png_res {
        Ok(Ok(png_bytes)) => {
            let mut headers = HeaderMap::new();
            headers.insert(header::CONTENT_TYPE, HeaderValue::from_static("image/png"));
            (StatusCode::OK, headers, png_bytes).into_response()
        }
        Ok(Err(e)) => err_resp(StatusCode::UNPROCESSABLE_ENTITY, e.to_string()),
        Err(e) => err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}
