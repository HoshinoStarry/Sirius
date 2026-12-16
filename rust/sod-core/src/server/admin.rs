use crate::assets::indexer::{sync_all_sources_pipelined, PrebuildPipeline};
use crate::config::AppConfig;
use crate::server::routes::core_routes::AppState;
use axum::body::{Body, Bytes};
use axum::extract::{DefaultBodyLimit, Extension, Path as AxumPath, Query, Request, State};
use axum::http::{header, HeaderMap, HeaderValue, Method, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::json;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::Ordering;

pub fn router(state: AppState) -> Router {
    let base = Router::new()
        .route("/_sod/auth/check", get(admin_auth_check))
        .route("/_sod/status", get(admin_status))
        .route("/_sod/logs", get(admin_logs))
        .route("/_sod/logs/clear", post(admin_logs_clear))
        .route("/_sod/config", get(admin_get_config).post(admin_set_config))
        .route("/_sod/email/test", post(admin_test_email))
        .route("/_sod/assets/sync", post(admin_sync_assets))
        .route("/_sod/assets/sync/progress", get(admin_sync_progress))
        .route("/_sod/assets/prebuild-catalog", post(admin_prebuild_catalog))
        .route("/_sod/assets/cache/clear", post(admin_clear_cache))
        .route("/_sod/certs/ca.crt", get(admin_download_ca))
        .route("/_sod/certs/sod.mobileconfig", get(admin_download_mobileconfig))
        .route("/_sod/db/export", get(admin_export_db))
        .route(
            "/_sod/db/import",
            post(admin_import_db).layer(DefaultBodyLimit::max(128 * 1024 * 1024)),
        )
        .with_state(state.clone());
    base.merge(crate::server::user_admin::router(state.clone()))
        .merge(crate::server::content_admin::router(state.clone()))
        .merge(crate::server::ops_admin::router(state.clone()))
        .layer(middleware::from_fn_with_state(state, admin_cors_and_auth))
}

pub fn web_ui_router(state: AppState) -> Router {
    Router::new()
        .route("/", get(serve_web_index))
        .route("/admin", get(serve_web_index))
        .route("/admin/", get(serve_web_index))
        .route("/admin/*path", get(serve_web_admin_asset))
        .route("/chart-viewer", get(serve_chart_viewer_index))
        .route("/chart-viewer/", get(serve_chart_viewer_index))
        .route("/chart-viewer/*path", get(serve_chart_viewer_asset))
        .fallback(get(serve_web_root_fallback))
        .with_state(state)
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
        HeaderValue::from_static("Content-Type, Authorization, X-Admin-Token"),
    );
    headers.insert(
        header::ACCESS_CONTROL_EXPOSE_HEADERS,
        HeaderValue::from_static("Content-Disposition, Content-Length, X-Sod-Source"),
    );
}

fn query_token(req: &Request) -> Option<String> {
    let q = req.uri().query()?;
    for pair in q.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            if k == "token" {
                return urlencoding::decode(v).ok().map(|s| s.into_owned());
            }
        }
    }
    None
}

#[derive(Clone)]
pub(crate) struct AdminAuthInfo {
    pub(crate) mode: &'static str,
    pub(crate) web_user: Option<serde_json::Value>,
}

impl AdminAuthInfo {
    pub(crate) fn caller_web_user_id(&self) -> Option<i64> {
        self.web_user
            .as_ref()
            .and_then(|v| v.get("web_user_id"))
            .and_then(|v| v.as_i64())
    }
}

async fn admin_cors_and_auth(
    State(st): State<AppState>,
    mut req: Request,
    next: Next,
) -> Response {
    if req.method() == Method::OPTIONS {
        let mut resp = StatusCode::NO_CONTENT.into_response();
        attach_cors_headers(resp.headers_mut());
        return resp;
    }

    let (expected, jwt_secret) = {
        let cfg = st.config.read().await;
        (cfg.admin_token.trim().to_string(), cfg.jwt_secret.clone())
    };
    let hdr_tok = req
        .headers()
        .get("x-admin-token")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let bearer_tok = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| {
            if s.len() > 7 && s[..7].eq_ignore_ascii_case("bearer ") {
                Some(s[7..].trim().to_string())
            } else {
                None
            }
        });
    let q_tok = query_token(&req);

    let has_web_users = st.db.has_any_web_user().unwrap_or(false);
    let auth_info = if expected.is_empty() && !has_web_users {
        AdminAuthInfo {
            mode: "open",
            web_user: None,
        }
    } else if !expected.is_empty()
        && [hdr_tok.as_ref(), bearer_tok.as_ref(), q_tok.as_ref()]
            .into_iter()
            .flatten()
            .any(|t| t == &expected)
    {
        AdminAuthInfo {
            mode: "admin_token",
            web_user: None,
        }
    } else {
        let web_wid = [bearer_tok.as_ref(), q_tok.as_ref(), hdr_tok.as_ref()]
            .into_iter()
            .flatten()
            .find_map(|tok| crate::server::helpers::auth::decode_web_jwt(tok, &jwt_secret, true));
        let Some(wid) = web_wid else {
            let mut resp = (
                StatusCode::UNAUTHORIZED,
                Json(json!({
                    "ok": false,
                    "error": "unauthorized: admin login required",
                    "error_code": "ADMIN_AUTH_REQUIRED"
                })),
            )
                .into_response();
            attach_cors_headers(resp.headers_mut());
            return resp;
        };
        match st.db.get_web_user_by_id(wid) {
            Ok(Some(u)) => {
                if u.disabled {
                    let mut resp = (
                        StatusCode::FORBIDDEN,
                        Json(json!({
                            "ok": false,
                            "error": "web user disabled",
                            "error_code": "WEB_USER_DISABLED",
                            "username": u.username,
                            "role": u.role
                        })),
                    )
                        .into_response();
                    attach_cors_headers(resp.headers_mut());
                    return resp;
                }
                if u.role != "admin" {
                    let mut resp = (
                        StatusCode::FORBIDDEN,
                        Json(json!({
                            "ok": false,
                            "error": "admin role required",
                            "error_code": "ADMIN_ROLE_REQUIRED",
                            "username": u.username,
                            "role": u.role
                        })),
                    )
                        .into_response();
                    attach_cors_headers(resp.headers_mut());
                    return resp;
                }
                AdminAuthInfo {
                    mode: "web_admin",
                    web_user: Some(json!({
                        "web_user_id": u.web_user_id,
                        "username": u.username,
                        "display_name": u.display_name,
                        "role": u.role,
                    })),
                }
            }
            Ok(None) => {
                let mut resp = (
                    StatusCode::UNAUTHORIZED,
                    Json(json!({
                        "ok": false,
                        "error": "unauthorized: web user not found",
                        "error_code": "ADMIN_AUTH_REQUIRED"
                    })),
                )
                    .into_response();
                attach_cors_headers(resp.headers_mut());
                return resp;
            }
            Err(e) => {
                let mut resp = (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(json!({ "ok": false, "error": e.to_string() })),
                )
                    .into_response();
                attach_cors_headers(resp.headers_mut());
                return resp;
            }
        }
    };

    req.extensions_mut().insert(auth_info);
    let mut resp = next.run(req).await;
    attach_cors_headers(resp.headers_mut());
    resp
}

async fn admin_auth_check(Extension(info): Extension<AdminAuthInfo>) -> Json<serde_json::Value> {
    let mut body = json!({
        "ok": true,
        "mode": info.mode,
    });
    if let Some(wu) = info.web_user {
        body.as_object_mut()
            .unwrap()
            .insert("web_user".to_string(), wu);
    }
    Json(body)
}

fn sanitize_rel_web_path(raw: &str) -> Option<PathBuf> {
    let mut rel = PathBuf::new();
    for comp in Path::new(raw.trim_start_matches('/')).components() {
        match comp {
            Component::Normal(seg) => rel.push(seg),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    Some(rel)
}

fn mime_for_path(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "application/javascript; charset=utf-8",
        "wasm" => "application/wasm",
        "css" => "text/css; charset=utf-8",
        "json" => "application/json; charset=utf-8",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "svg" => "image/svg+xml",
        "ico" => "image/x-icon",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        _ => "application/octet-stream",
    }
}

fn header_accepts_encoding(headers: &HeaderMap, enc: &str) -> bool {
    headers
        .get(header::ACCEPT_ENCODING)
        .and_then(|v| v.to_str().ok())
        .map(|s| {
            s.split(',').any(|part| {
                let name = part.split(';').next().unwrap_or("").trim();
                name.eq_ignore_ascii_case(enc)
            })
        })
        .unwrap_or(false)
}

fn append_ext(path: &Path, suffix: &str) -> PathBuf {
    let mut os = path.as_os_str().to_os_string();
    os.push(suffix);
    PathBuf::from(os)
}

async fn serve_web_file(web_dir: &Path, rel: &Path, req_headers: &HeaderMap) -> Option<Response> {
    let candidate = web_dir.join(rel);
    if !candidate.is_file() {
        return None;
    }
    let meta = tokio::fs::metadata(&candidate).await.ok()?;
    let mtime_secs = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let etag_val = format!("\"{}-{mtime_secs}\"", meta.len());

    let ext = candidate
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let is_no_cache = matches!(
        ext.as_str(),
        "html" | "js" | "mjs" | "json" | "otf" | "ttf" | "woff" | "woff2"
    );

    let mut headers = HeaderMap::new();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static(mime_for_path(&candidate)),
    );
    if let Ok(hv) = HeaderValue::from_str(&etag_val) {
        headers.insert(header::ETAG, hv);
    }
    headers.insert(header::VARY, HeaderValue::from_static("Accept-Encoding"));
    if is_no_cache {
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    }

    if let Some(inm) = req_headers
        .get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
    {
        if inm.trim() == etag_val || inm.trim().trim_start_matches("W/") == etag_val {
            return Some((StatusCode::NOT_MODIFIED, headers).into_response());
        }
    }

    let br_path = append_ext(&candidate, ".br");
    let gz_path = append_ext(&candidate, ".gz");
    let (read_path, content_enc) =
        if header_accepts_encoding(req_headers, "br") && br_path.is_file() {
            (br_path, Some("br"))
        } else if header_accepts_encoding(req_headers, "gzip") && gz_path.is_file() {
            (gz_path, Some("gzip"))
        } else {
            (candidate, None)
        };

    let bytes = tokio::fs::read(&read_path).await.ok()?;
    if let Some(enc) = content_enc {
        headers.insert(header::CONTENT_ENCODING, HeaderValue::from_static(enc));
    }
    Some((StatusCode::OK, headers, Body::from(bytes)).into_response())
}

fn missing_web_notice() -> Response {
    (
        StatusCode::OK,
        Html(
            "<!doctype html><html><head><meta charset='utf-8'><title>Sirius Admin</title></head>\
            <body style='font-family:sans-serif;max-width:680px;margin:48px auto;line-height:1.6'>\
            <h2>Sirius · 服务端已运行</h2>\
            <p>未检测到已编译的 Flutter Web 管理前端（<code>index.html</code>）。</p>\
            <pre>cd app &amp;&amp; flutter build web --release --base-href /\nsod-server serve --web-dir ../app/build/web</pre>\
            <p>健康检查接口：<a href='/_sod/status'>/_sod/status</a></p>\
            </body></html>",
        ),
    )
        .into_response()
}

async fn serve_web_index(State(st): State<AppState>, headers: HeaderMap) -> Response {
    let web_dir = st.config.read().await.resolved_web_dir();
    if let Some(dir) = web_dir {
        if let Some(resp) = serve_web_file(&dir, Path::new("index.html"), &headers).await {
            return resp;
        }
    }
    missing_web_notice()
}

async fn serve_web_admin_asset(
    State(st): State<AppState>,
    headers: HeaderMap,
    AxumPath(raw_path): AxumPath<String>,
) -> Response {
    let Some(rel) = sanitize_rel_web_path(&raw_path) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let web_dir = st.config.read().await.resolved_web_dir();
    let Some(dir) = web_dir else {
        return missing_web_notice();
    };
    if !rel.as_os_str().is_empty() {
        if let Some(resp) = serve_web_file(&dir, &rel, &headers).await {
            return resp;
        }
    }
    if let Some(resp) = serve_web_file(&dir, Path::new("index.html"), &headers).await {
        return resp;
    }
    StatusCode::NOT_FOUND.into_response()
}

fn resolved_chart_viewer_dir(cfg: &AppConfig) -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(web_dir) = cfg.resolved_web_dir() {
        candidates.push(web_dir.join("chart-viewer"));
    }
    candidates.push(Path::new(&cfg.data_dir).join("chart-viewer"));
    candidates
        .into_iter()
        .find(|dir| dir.join("index.html").is_file())
}

async fn serve_chart_viewer_index(State(st): State<AppState>, headers: HeaderMap) -> Response {
    let viewer_dir = {
        let cfg = st.config.read().await;
        resolved_chart_viewer_dir(&cfg)
    };
    if let Some(dir) = viewer_dir {
        if let Some(resp) = serve_web_file(&dir, Path::new("index.html"), &headers).await {
            return resp;
        }
    }
    StatusCode::NOT_FOUND.into_response()
}

async fn serve_chart_viewer_asset(
    State(st): State<AppState>,
    headers: HeaderMap,
    AxumPath(raw_path): AxumPath<String>,
) -> Response {
    let Some(rel) = sanitize_rel_web_path(&raw_path) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let viewer_dir = {
        let cfg = st.config.read().await;
        resolved_chart_viewer_dir(&cfg)
    };
    let Some(dir) = viewer_dir else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if !rel.as_os_str().is_empty() {
        if let Some(resp) = serve_web_file(&dir, &rel, &headers).await {
            return resp;
        }
    }
    if let Some(resp) = serve_web_file(&dir, Path::new("index.html"), &headers).await {
        return resp;
    }
    StatusCode::NOT_FOUND.into_response()
}

async fn serve_web_root_fallback(State(st): State<AppState>, req: Request) -> Response {
    let p = req.uri().path();
    if p == "/api"
        || p.starts_with("/api/")
        || p == "/production"
        || p.starts_with("/production/")
        || p == "/master-data"
        || p.starts_with("/master-data/")
        || p == "/_sod"
        || p.starts_with("/_sod/")
        || p == "/_player"
        || p.starts_with("/_player/")
        || p == "/open"
        || p.starts_with("/open/")
        || p == "/static"
        || p.starts_with("/static/")
    {
        return StatusCode::NOT_FOUND.into_response();
    }
    let Some(rel) = sanitize_rel_web_path(p) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let web_dir = st.config.read().await.resolved_web_dir();
    let Some(dir) = web_dir else {
        return missing_web_notice();
    };
    if !rel.as_os_str().is_empty() {
        if let Some(resp) = serve_web_file(&dir, &rel, req.headers()).await {
            return resp;
        }
    }
    if let Some(resp) = serve_web_file(&dir, Path::new("index.html"), req.headers()).await {
        return resp;
    }
    StatusCode::NOT_FOUND.into_response()
}

pub async fn build_status_json(st: &AppState) -> serde_json::Value {
    let cfg = st.config.read().await;
    let index_stats = st.db.asset_index_stats().unwrap_or_default();
    let total_indexed: i64 = index_stats.iter().map(|(_, _, c)| *c).sum();
    let cache_bytes = st.streamer_cache_bytes();
    let sync = st.sync_progress.read().await.clone();
    let accounts = st.db.list_account_ids().unwrap_or_default();
    let master_tables = st.masterdata.table_count().await;
    let telemetry = st.telemetry.snapshot();

    let custom_chart_count = st.db.list_custom_charts().map(|v| v.len()).unwrap_or(0);
    let custom_event_count = st.db.list_custom_events().map(|v| v.len()).unwrap_or(0);
    let catalog_cached = st.catalog.cached_catalogs();
    let catalog_cached_count = catalog_cached.len();
    let web_ui_available = cfg.resolved_web_dir().is_some();

    json!({
        "server_running": st.server_running.load(Ordering::Relaxed),
        "vpn_running": st.vpn_running.load(Ordering::Relaxed),
        "per_app_vpn": cfg.per_app_vpn,
        "lan_enabled": cfg.lan_enabled,
        "live_notifications_enabled": cfg.live_notifications_enabled,
        "auto_start_vpn": cfg.auto_start_vpn,
        "unlock_all_music": cfg.unlock_all_music,
        "admin_auth_required": !cfg.admin_token.trim().is_empty() || st.db.has_any_web_user().unwrap_or(false),
        "web_ui_available": web_ui_available,
        "custom_chart_count": custom_chart_count,
        "custom_event_count": custom_event_count,
        "http_port": if cfg.lan_enabled { cfg.lan_http_port } else { cfg.http_port },
        "https_port": if cfg.lan_enabled { cfg.lan_https_port } else { cfg.https_port },
        "realtime_port": if cfg.lan_enabled { cfg.lan_realtime_port } else { cfg.realtime_port },
        "proxy_port": cfg.proxy_port,
        "github_mirror": cfg.github_mirror,
        "server_version": cfg.server_version,
        "asset_version": cfg.asset_version,
        "total_indexed_assets": total_indexed,
        "index_stats": index_stats.into_iter().map(|(cat, plat, cnt)| json!({
            "category": cat,
            "platform": plat,
            "count": cnt
        })).collect::<Vec<_>>(),
        "cache_bytes": cache_bytes,
        "cache_max_mb": cfg.asset_cache_max_mb,
        "catalog_cached": catalog_cached,
        "catalog_cached_count": catalog_cached_count,
        "master_tables_loaded": master_tables,
        "account_count": accounts.len(),
        "sync": sync,
        "telemetry": telemetry,
        "upstream_api_url": cfg.upstream_api_url,
    })
}

impl AppState {
    pub fn streamer_cache_bytes(&self) -> u64 {
        self.db.total_cache_bytes().unwrap_or(0)
    }

    pub async fn notify_online_account_maintenance(&self, uid: i64, reason: &str) {
        if uid <= 0 {
            return;
        }
        let message = if reason.trim().is_empty() {
            "Web端已更新您的账号数据，请返回标题画面重新加载。".to_string()
        } else {
            reason.trim().to_string()
        };
        let now = chrono::Utc::now().timestamp();
        {
            let mut map = self.pending_user_maintenance.write().await;
            map.insert(
                uid,
                crate::server::routes::core_routes::PendingUserMaintenance {
                    triggered_at_secs: now,
                    message: message.clone(),
                },
            );
        }
        self.logs.info(
            "api",
            format!("已对账号 UID {uid} 触发在线设备定向维护通知: {message}"),
        );
    }

    pub async fn clear_user_maintenance(&self, uid: i64) {
        if uid <= 0 {
            return;
        }
        let mut map = self.pending_user_maintenance.write().await;
        map.remove(&uid);
    }
}

async fn admin_status(State(st): State<AppState>) -> Json<serde_json::Value> {
    Json(build_status_json(&st).await)
}

#[derive(Deserialize)]
struct LogsQuery {
    category: Option<String>,
    since_id: Option<u64>,
}

async fn admin_logs(
    State(st): State<AppState>,
    Query(q): Query<LogsQuery>,
) -> Json<serde_json::Value> {
    let entries = st.logs.list(q.category.as_deref(), q.since_id.unwrap_or(0));
    Json(json!({ "logs": entries }))
}

async fn admin_logs_clear(State(st): State<AppState>) -> Json<serde_json::Value> {
    st.logs.clear();
    Json(json!({ "ok": true }))
}

fn mask_database_url(url: &str) -> String {
    let trimmed = url.trim();
    if let Some(scheme_end) = trimmed.find("://") {
        let rest = &trimmed[scheme_end + 3..];
        if let Some(at_pos) = rest.find('@') {
            let userinfo = &rest[..at_pos];
            if let Some(colon_pos) = userinfo.find(':') {
                let prefix = &trimmed[..scheme_end + 3 + colon_pos + 1];
                let suffix = &rest[at_pos..];
                return format!("{prefix}***{suffix}");
            }
        }
    }
    trimmed.to_string()
}

fn redacted_config(mut cfg: AppConfig) -> AppConfig {
    cfg.database_url = mask_database_url(&cfg.database_url);
    if !cfg.webdav_assets.password.is_empty() {
        cfg.webdav_assets.password = "***".to_string();
    }
    if !cfg.s3_assets.secret_access_key.is_empty() {
        cfg.s3_assets.secret_access_key = "***".to_string();
    }
    if !cfg.ugc_storage.auth_token.is_empty() {
        cfg.ugc_storage.auth_token = "***".to_string();
    }
    if !cfg.email_verification.smtp_password.is_empty() {
        cfg.email_verification.smtp_password = "***".to_string();
    }
    if !cfg.email_verification.http_api_key.is_empty() {
        cfg.email_verification.http_api_key = "***".to_string();
    }
    if !cfg.turnstile.secret_key.is_empty() {
        cfg.turnstile.secret_key = "***".to_string();
    }
    cfg
}

fn merge_json_object(dst: &mut serde_json::Value, src: &serde_json::Value, secret_key: Option<&str>) {
    if let (Some(dmap), Some(smap)) = (dst.as_object_mut(), src.as_object()) {
        for (k, v) in smap {
            if secret_key == Some(k.as_str()) {
                if let Some(s) = v.as_str() {
                    if s == "***" {
                        continue;
                    }
                }
            }
            dmap.insert(k.clone(), v.clone());
        }
    } else {
        *dst = src.clone();
    }
}

async fn admin_get_config(State(st): State<AppState>) -> Json<AppConfig> {
    Json(redacted_config(st.config.read().await.clone()))
}

#[derive(serde::Deserialize)]
struct AdminTestEmailReq {
    to_email: String,
}

async fn admin_test_email(
    State(st): State<AppState>,
    Json(req): Json<AdminTestEmailReq>,
) -> Response {
    let cfg = st.config.read().await.clone();
    let to = req.to_email.trim();
    if to.is_empty() || !to.contains('@') {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": "invalid to_email" })),
        )
            .into_response();
    }
    match crate::server::helpers::email_auth::send_test_email(
        &cfg.email_verification,
        to,
        &cfg.player_portal.site_title,
    )
    .await
    {
        Ok(()) => {
            st.logs.info("admin", format!("发送测试邮件成功 -> {to}"));
            Json(json!({ "ok": true })).into_response()
        }
        Err(e) => {
            st.logs.warn("admin", format!("发送测试邮件失败 -> {to}: {e}"));
            (
                StatusCode::BAD_GATEWAY,
                Json(json!({ "ok": false, "error": e.to_string() })),
            )
                .into_response()
        }
    }
}

async fn admin_set_config(
    State(st): State<AppState>,
    Json(patch): Json<serde_json::Value>,
) -> Response {
    let old_cfg = st.config.read().await.clone();
    let masked_old_db = mask_database_url(&old_cfg.database_url);
    let mut base_val = match serde_json::to_value(&old_cfg) {
        Ok(v) => v,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "ok": false, "error": e.to_string() })),
            )
                .into_response();
        }
    };
    if let (Some(base_map), Some(patch_map)) = (base_val.as_object_mut(), patch.as_object()) {
        for (k, v) in patch_map {
            if k == "database_url" {
                if let Some(s) = v.as_str() {
                    if s == masked_old_db {
                        continue;
                    }
                }
                base_map.insert(k.clone(), v.clone());
            } else if k == "webdav_assets" {
                if let Some(dst) = base_map.get_mut("webdav_assets") {
                    merge_json_object(dst, v, Some("password"));
                } else {
                    base_map.insert(k.clone(), v.clone());
                }
            } else if k == "s3_assets" {
                if let Some(dst) = base_map.get_mut("s3_assets") {
                    merge_json_object(dst, v, Some("secret_access_key"));
                } else {
                    base_map.insert(k.clone(), v.clone());
                }
            } else if k == "ugc_storage" {
                if let Some(dst) = base_map.get_mut("ugc_storage") {
                    merge_json_object(dst, v, Some("auth_token"));
                } else {
                    base_map.insert(k.clone(), v.clone());
                }
            } else if k == "email_verification" {
                if let Some(dst) = base_map.get_mut("email_verification") {
                    merge_json_object(dst, v, Some("smtp_password"));
                    // Also preserve http_api_key if "***"
                    if let (Some(dmap), Some(smap)) = (dst.as_object_mut(), v.as_object()) {
                        if smap.get("http_api_key").and_then(|x| x.as_str()) == Some("***") {
                            if let Ok(orig_val) = serde_json::to_value(&old_cfg.email_verification) {
                                if let Some(orig_key) = orig_val.get("http_api_key") {
                                    dmap.insert("http_api_key".to_string(), orig_key.clone());
                                }
                            }
                        }
                    }
                } else {
                    base_map.insert(k.clone(), v.clone());
                }
            } else if k == "turnstile" {
                if let Some(dst) = base_map.get_mut("turnstile") {
                    merge_json_object(dst, v, Some("secret_key"));
                } else {
                    base_map.insert(k.clone(), v.clone());
                }
            } else if matches!(
                k.as_str(),
                "player_portal"
                    | "remote_forward"
                    | "constants"
                    | "sensitive_word_filter"
                    | "client_patcher"
            ) {
                if let Some(dst) = base_map.get_mut(k.as_str()) {
                    merge_json_object(dst, v, None);
                } else {
                    base_map.insert(k.clone(), v.clone());
                }
            } else {
                base_map.insert(k.clone(), v.clone());
            }
        }
    } else {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": "config payload must be a JSON object" })),
        )
            .into_response();
    }
    let mut new_cfg: AppConfig = match serde_json::from_value(base_val) {
        Ok(c) => c,
        Err(e) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "ok": false, "error": e.to_string() })),
            )
                .into_response();
        }
    };
    if new_cfg.data_dir.is_empty() {
        new_cfg.data_dir = old_cfg.data_dir;
    }
    if let Err(e) = new_cfg.save() {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": e.to_string() })),
        )
            .into_response();
    }
    *st.config.write().await = new_cfg.clone();
    if new_cfg.client_patcher.enabled
        && (new_cfg.client_patcher.enabled != old_cfg.client_patcher.enabled
            || new_cfg.client_patcher.api_endpoint_url != old_cfg.client_patcher.api_endpoint_url
            || new_cfg.client_patcher.support_url != old_cfg.client_patcher.support_url
            || new_cfg.client_patcher.originals_dir != old_cfg.client_patcher.originals_dir
            || new_cfg.client_patcher.android_source_file
                != old_cfg.client_patcher.android_source_file
            || new_cfg.client_patcher.ios_source_file != old_cfg.client_patcher.ios_source_file
            || new_cfg.client_patcher.download_filename_prefix
                != old_cfg.client_patcher.download_filename_prefix
            || new_cfg.public_api_url != old_cfg.public_api_url
            || new_cfg.player_portal.public_portal_url != old_cfg.player_portal.public_portal_url
            || new_cfg.lan_ip_override != old_cfg.lan_ip_override
            || new_cfg.lan_https_port != old_cfg.lan_https_port)
    {
        st.client_patcher.spawn_auto_patch(
            st.config.clone(),
            st.logs.clone(),
            None,
            false,
        );
    }
    {
        let new_filter =
            crate::server::helpers::sensitive_words::SensitiveWordFilter::from_config(&new_cfg);
        if let Ok(mut guard) = st.sensitive_words.write() {
            *guard = new_filter;
        }
    }
    if new_cfg.sensitive_word_filter.enabled != old_cfg.sensitive_word_filter.enabled
        || new_cfg.sensitive_word_filter.action != old_cfg.sensitive_word_filter.action
        || new_cfg.sensitive_word_filter.enable_builtin_cn_lexicon
            != old_cfg.sensitive_word_filter.enable_builtin_cn_lexicon
    {
        st.logs.info(
            "system",
            format!(
                "已实时更新敏感词过滤 enabled={}, action={}, builtin_cn={}",
                new_cfg.sensitive_word_filter.enabled,
                new_cfg.sensitive_word_filter.action,
                new_cfg.sensitive_word_filter.enable_builtin_cn_lexicon
            ),
        );
    }
    if new_cfg.maintenance != old_cfg.maintenance
        || new_cfg.maintenance_message != old_cfg.maintenance_message
        || new_cfg.feature_maintenance_flags != old_cfg.feature_maintenance_flags
    {
        st.logs.info(
            "system",
            format!(
                "已实时更新维护模式 maintenance={}, flags={}, message={:?}",
                new_cfg.maintenance, new_cfg.feature_maintenance_flags, new_cfg.maintenance_message
            ),
        );
    }
    if new_cfg.require_web_takeover_login != old_cfg.require_web_takeover_login {
        st.logs.info(
            "system",
            format!(
                "已实时切换游戏登录策略 require_web_takeover_login = {}",
                new_cfg.require_web_takeover_login
            ),
        );
    } else {
        st.logs.info("system", "配置已保存更新");
    }
    Json(json!({ "ok": true, "config": redacted_config(new_cfg) })).into_response()
}

async fn run_concurrent_cache_prebuild(st: &AppState) {
    let platforms = crate::assets::catalog::CatalogService::default_prebuild_platforms();
    let progress = st.sync_progress.clone();
    let catalog = st.catalog.clone();
    let masterdata = st.masterdata.clone();
    let db = st.db.clone();
    let streamer = st.streamer.clone();
    let _ = tokio::join!(
        catalog.prebuild_all(&platforms, Some(progress.clone())),
        masterdata.ensure_blob_file(&db, &streamer)
    );
}

async fn admin_sync_assets(State(st): State<AppState>) -> Json<serde_json::Value> {
    if st.sync_progress.read().await.running {
        return Json(json!({ "ok": true, "started": false, "message": "已有同步任务运行中" }));
    }
    let st_clone = st.clone();
    let db = st.db.clone();
    let (sources, github_mirror) = {
        let cfg = st.config.read().await;
        (cfg.asset_sources.clone(), cfg.github_mirror.clone())
    };
    let progress = st.sync_progress.clone();
    let logs = st.logs.clone();
    let pb = PrebuildPipeline {
        catalog: st_clone.catalog.clone(),
        masterdata: st_clone.masterdata.clone(),
        streamer: st_clone.streamer.clone(),
        platforms: crate::assets::catalog::CatalogService::default_prebuild_platforms(),
    };
    tokio::spawn(async move {
        let _ = sync_all_sources_pipelined(
            db,
            sources,
            github_mirror,
            progress.clone(),
            logs,
            Some(pb),
        )
        .await;
    });
    Json(json!({ "ok": true, "started": true }))
}

async fn admin_prebuild_catalog(State(st): State<AppState>) -> Json<serde_json::Value> {
    if st.sync_progress.read().await.running {
        return Json(json!({ "ok": true, "started": false, "message": "已有构建/同步任务运行中" }));
    }
    let st_clone = st.clone();
    let progress = st.sync_progress.clone();
    tokio::spawn(async move {
        {
            let mut p = progress.write().await;
            p.running = true;
            p.last_error = None;
            p.current_zip = "正在并发构建 Catalog 缓存...".to_string();
        }
        run_concurrent_cache_prebuild(&st_clone).await;
        let mut p = progress.write().await;
        p.running = false;
        p.current_zip = "Catalog 缓存构建完成".to_string();
    });
    Json(json!({ "ok": true, "started": true }))
}

async fn admin_sync_progress(State(st): State<AppState>) -> Json<crate::assets::indexer::SyncProgress> {
    Json(st.sync_progress.read().await.clone())
}

async fn admin_clear_cache(State(st): State<AppState>) -> Json<serde_json::Value> {
    let cache = crate::assets::cache::AssetCache::new(
        st.config.read().await.cache_dir(),
        st.db.clone(),
        st.config.read().await.asset_cache_max_mb,
    );
    let _ = cache.clear();
    st.catalog.invalidate().await;
    st.masterdata.clear_cache().await;
    st.logs.info("assets", "已清理本地解压缓存与目录缓存");
    Json(json!({ "ok": true }))
}

async fn admin_download_ca(State(st): State<AppState>) -> Response {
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

async fn admin_download_mobileconfig(State(st): State<AppState>) -> Response {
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

async fn admin_export_db(State(st): State<AppState>) -> Response {
    let exports_dir = st.config.read().await.exports_dir();
    let _ = std::fs::create_dir_all(&exports_dir);
    let tmp_path = exports_dir.join(format!(
        ".tmp_db_export_{}.db",
        crate::server::helpers::game_ops::now_micros()
    ));
    if st.db.snapshot_sqlite_to_path(&tmp_path).is_ok() {
        if let Ok(bytes) = tokio::fs::read(&tmp_path).await {
            let _ = std::fs::remove_file(&tmp_path);
            let mut headers = HeaderMap::new();
            headers.insert(
                header::CONTENT_TYPE,
                HeaderValue::from_static("application/octet-stream"),
            );
            headers.insert(
                header::CONTENT_DISPOSITION,
                HeaderValue::from_static("attachment; filename=\"sod.db\""),
            );
            return (StatusCode::OK, headers, bytes).into_response();
        }
        let _ = std::fs::remove_file(&tmp_path);
    }
    let db_path = st.config.read().await.db_path();
    match tokio::fs::read(&db_path).await {
        Ok(bytes) => {
            let mut headers = HeaderMap::new();
            headers.insert(
                header::CONTENT_TYPE,
                HeaderValue::from_static("application/octet-stream"),
            );
            headers.insert(
                header::CONTENT_DISPOSITION,
                HeaderValue::from_static("attachment; filename=\"sod.db\""),
            );
            (StatusCode::OK, headers, bytes).into_response()
        }
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn admin_import_db(State(st): State<AppState>, body: Bytes) -> Response {
    if !body.starts_with(b"SQLite format 3\0") {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": "无效的 SQLite 文件" })),
        )
            .into_response();
    }
    let exports_dir = st.config.read().await.exports_dir();
    let _ = std::fs::create_dir_all(&exports_dir);
    let tmp_path = exports_dir.join(format!(
        ".tmp_db_import_{}.db",
        crate::server::helpers::game_ops::now_micros()
    ));
    if let Err(e) = tokio::fs::write(&tmp_path, &body).await {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": e.to_string() })),
        )
            .into_response();
    }
    let res = st.db.restore_from_sqlite_path(&tmp_path);
    let _ = tokio::fs::remove_file(&tmp_path).await;
    match res {
        Ok(()) => {
            st.logs.info("admin", format!("导入 SQLite 数据库 ({} B)", body.len()));
            Json(json!({ "ok": true, "bytes": body.len() })).into_response()
        }
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": e.to_string() })),
        )
            .into_response(),
    }
}
