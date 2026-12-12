pub mod circles_routes;
pub mod core_routes;
pub mod events_leagues_routes;
pub mod friends_routes;
pub mod gameplay_routes;
pub mod photo_routes;
pub mod progression_routes;
pub mod social_and_extra_routes;

use crate::server::helpers::msgpack_wire::{common_response_bytes, fault_wire};
use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::{header, HeaderValue, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::Router;
use base64::Engine as _;
use core_routes::AppState;
use rmpv::Value as MpValue;

fn is_hop_by_hop(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "host" | "content-length" | "transfer-encoding" | "connection" | "keep-alive" | "upgrade"
    )
}

fn is_maintenance_exempt_path(path: &str) -> bool {
    path == "/api/Environment"
        || path == "/api/Ping"
        || path == "/api/Home/GetNotificationsInTitleAsync"
        || path.starts_with("/api/Home/GetNotificationsInTitleAsync/")
}

pub(crate) fn build_maintenance_response(message: &str, fm_flags: &str) -> Response {
    let display_msg = if message.trim().is_empty() {
        "Server is under maintenance."
    } else {
        message.trim()
    };
    let body = common_response_bytes(
        &MpValue::Nil,
        &[fault_wire("MAINTENANCE", display_msg)],
        &[],
        &[],
        &[],
    );
    let mut resp = (StatusCode::FORBIDDEN, Body::from(body)).into_response();
    let headers = resp.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/vnd.msgpack"),
    );
    headers.insert("X-Maintenance", HeaderValue::from_static("1"));
    if let Ok(v) = HeaderValue::from_str(fm_flags) {
        headers.insert("X-FM", v);
    }
    if !message.trim().is_empty() {
        let encoded = base64::engine::general_purpose::STANDARD.encode(message.trim().as_bytes());
        if let Ok(v) = HeaderValue::from_str(&encoded) {
            headers.insert("X-Maintenance-Message", v);
        }
    }
    resp
}

/// Optional upstream proxy middleware: when `config.remote_forward.enabled` (using
/// `remote_forward.api_url`) or `config.upstream_api_url` is set, forwards `/api/*`
/// requests to upstream while keeping local streaming assets active!
async fn upstream_proxy_mw(State(st): State<AppState>, req: Request, next: Next) -> Response {
    let path = req.uri().path().to_string();
    if path.starts_with("/api/") {
        st.telemetry.inc_api();
        let (jwt_secret, upstream_opt, allow_insecure, maintenance, maintenance_message, fm_flags) = {
            let cfg = st.config.read().await;
            let up = if cfg.remote_forward.enabled {
                Some(cfg.remote_forward.api_url.clone())
            } else {
                cfg.upstream_api_url.clone()
            };
            (
                cfg.jwt_secret.clone(),
                up,
                cfg.remote_forward.allow_insecure_tls,
                cfg.maintenance,
                cfg.maintenance_message.clone(),
                cfg.feature_maintenance_flags.clone(),
            )
        };
        if let Some(auth_val) = req
            .headers()
            .get(axum::http::header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
        {
            let tok = auth_val
                .strip_prefix("Bearer ")
                .or_else(|| auth_val.strip_prefix("bearer "))
                .unwrap_or(auth_val)
                .trim();
            if !tok.is_empty() {
                if crate::server::helpers::auth::decode_web_jwt(tok, &jwt_secret, false).is_some()
                {
                    return StatusCode::UNAUTHORIZED.into_response();
                }
                let allow_reauth = matches!(
                    path.as_str(),
                    "/api/Account/Authenticate"
                        | "/api/Account/GetTakeOverAccount"
                        | "/api/Account/Register"
                        | "/api/Account/Regist"
                );
                if !allow_reauth && !is_maintenance_exempt_path(&path) {
                    if let Some(info) =
                        crate::server::helpers::auth::decode_jwt_info(tok, &jwt_secret, false)
                    {
                        if crate::server::helpers::auth::is_device_token_revoked(
                            &st.db,
                            info.user_id,
                            info.device_id.as_deref(),
                            info.iat,
                        ) {
                            return StatusCode::UNAUTHORIZED.into_response();
                        }
                        let pending_opt = st
                            .pending_user_maintenance
                            .read()
                            .await
                            .get(&info.user_id)
                            .cloned();
                        if let Some(pending) = pending_opt {
                            let now_ts = chrono::Utc::now().timestamp();
                            if now_ts - pending.triggered_at_secs > 86_400 {
                                st.clear_user_maintenance(info.user_id).await;
                            } else if info.iat <= pending.triggered_at_secs {
                                st.logs.info(
                                    "api",
                                    format!(
                                        "向在线设备定向推送维护通知 UID {} ({})",
                                        info.user_id, path
                                    ),
                                );
                                return build_maintenance_response(&pending.message, &fm_flags);
                            }
                        }
                    }
                }
            }
        }
        if maintenance && !is_maintenance_exempt_path(&path) {
            return build_maintenance_response(&maintenance_message, &fm_flags);
        }
        if let Some(upstream) = upstream_opt {
            let base = upstream.trim().trim_end_matches('/');
            if !base.is_empty() {
                let pq = req
                    .uri()
                    .path_and_query()
                    .map(|x| x.as_str())
                    .unwrap_or(&path);
                let target_url = format!("{base}{pq}");
                let method = req.method().clone();
                let headers = req.headers().clone();
                if let Ok(body) = axum::body::to_bytes(req.into_body(), 16 * 1024 * 1024).await {
                    if let Ok(client) = reqwest::Client::builder()
                        .danger_accept_invalid_certs(allow_insecure)
                        .build()
                    {
                        let mut builder = client.request(method, &target_url);
                        for (k, v) in headers.iter() {
                            if !is_hop_by_hop(k.as_str()) {
                                builder = builder.header(k, v);
                            }
                        }
                        if let Ok(resp) = builder.body(body).send().await {
                            let status = resp.status();
                            let resp_headers = resp.headers().clone();
                            if let Ok(bytes) = resp.bytes().await {
                                let mut out = (status, Body::from(bytes)).into_response();
                                let out_hdrs = out.headers_mut();
                                out_hdrs.clear();
                                for (k, v) in resp_headers.iter() {
                                    if !is_hop_by_hop(k.as_str()) {
                                        out_hdrs.insert(k.clone(), v.clone());
                                    }
                                }
                                return out;
                            }
                        }
                    }
                }
                return StatusCode::BAD_GATEWAY.into_response();
            }
        }
    }
    next.run(req).await
}

pub fn build_api_router(state: AppState) -> Router {
    Router::new()
        .merge(core_routes::router(state.clone()))
        .merge(gameplay_routes::router(state.clone()))
        .merge(progression_routes::router(state.clone()))
        .merge(friends_routes::router(state.clone()))
        .merge(circles_routes::router(state.clone()))
        .merge(photo_routes::router(state.clone()))
        .merge(events_leagues_routes::router(state.clone()))
        .merge(social_and_extra_routes::router(state.clone()))
        .layer(middleware::from_fn_with_state(state, upstream_proxy_mw))
}
