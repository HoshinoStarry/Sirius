use crate::assets::catalog::CatalogService;
use crate::assets::indexer::SyncProgress;
use crate::assets::masterdata::MasterDataStore;
use crate::assets::streamer::AssetStreamer;
use crate::config::{AppConfig, RealtimeMode};
use crate::db::{Db, UserLoginBonusProgressRow};
use crate::log_bus::LogBus;
use crate::realtime::RealtimeHubState;
use crate::telemetry::LiveTelemetry;
use crate::server::helpers::auth::{
    current_user_id, decode_jwt_info, extract_client_ip, extract_user_agent,
    is_device_token_revoked, legacy_device_id, make_device_jwt, make_device_session_jwt,
    new_device_id, record_device_login, register_account, register_account_with_credential,
};
use crate::server::helpers::game_ops::{
    adjust_stamina, build_present, ensure_default_music, grant_things, max_stamina_for_rank,
    most_recent_reset_micros, now_micros, pay_jewel, refresh_daily_limits, send_inbox_mail,
    sync_active_custom_events_for_user, unlock_all_music_for_user, user_data_array, PresentSpec,
};
use crate::server::helpers::msgpack_wire::{
    common_response, from_wire_model, iso_to_micros, to_wire_model, unpack_request,
};
use crate::server::helpers::password::hash_password;
use crate::server::helpers::schema::Schema;
use crate::server::helpers::sensitive_words::{check_sensitive_text, SensitiveWordFilter};
use crate::server::helpers::user_hash::unhash_id;
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, HeaderValue};
use axum::response::Response;
use axum::routing::{get, post};
use axum::Router;
use base64::Engine as _;
use chrono::Utc;
use rmpv::Value as MpValue;
use serde::Deserialize;
use serde_json::{json, Value as JsonValue};
use sha2::{Digest, Sha256};
use std::sync::Arc;
use tokio::sync::RwLock;

#[derive(Debug, Clone)]
pub struct PendingUserMaintenance {
    pub triggered_at_secs: i64,
    pub message: String,
}

#[derive(Clone)]
pub struct AppState {
    pub config: Arc<RwLock<AppConfig>>,
    pub db: Db,
    pub masterdata: MasterDataStore,
    pub streamer: AssetStreamer,
    pub catalog: CatalogService,
    pub sync_progress: Arc<RwLock<SyncProgress>>,
    pub realtime: Arc<RwLock<RealtimeHubState>>,
    pub logs: LogBus,
    pub telemetry: LiveTelemetry,
    pub ca_cert_pem: Arc<RwLock<String>>,
    pub mobileconfig_xml: Arc<RwLock<String>>,
    pub vpn_running: Arc<std::sync::atomic::AtomicBool>,
    pub server_running: Arc<std::sync::atomic::AtomicBool>,
    pub sensitive_words: Arc<std::sync::RwLock<SensitiveWordFilter>>,
    pub pending_user_maintenance: Arc<RwLock<std::collections::HashMap<i64, PendingUserMaintenance>>>,
    pub client_patcher: Arc<crate::client_patcher::ClientPatcherManager>,
}

pub async fn decode_payload(body: &[u8], model_name: &str) -> JsonValue {
    let Ok(mp) = unpack_request(body) else {
        return JsonValue::Null;
    };
    from_wire_model(model_name, &mp, Schema::get())
}

pub fn resp_model(cfg: &AppConfig, model_name: &str, val: &JsonValue, present: Vec<MpValue>) -> Response {
    let wire = to_wire_model(model_name, val, Schema::get());
    common_response(
        &cfg.feature_maintenance_flags,
        wire,
        Vec::new(),
        present,
        Vec::new(),
        Vec::new(),
    )
}

pub fn resp_bool(cfg: &AppConfig, ok: bool, present: Vec<MpValue>) -> Response {
    resp_model(cfg, "BooleanResult", &json!({ "is_success": ok }), present)
}

pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/api/Environment", post(get_environment))
        .route("/api/Environment/Ping", get(ping))
        .route("/api/Account/Register", post(account_register))
        .route("/api/Account/Regist", post(account_register))
        .route("/api/Account/Authenticate", post(account_authenticate))
        .route("/api/Account/UpdateBirthDate", post(account_update_birth_date))
        .route("/api/Account/GetConfirmationCode", post(account_get_confirmation_code))
        .route(
            "/api/Account/RegisterTakeOverPassword",
            post(account_register_takeover_password),
        )
        .route("/api/Account/GetTakeOverAccount", post(account_get_takeover))
        .route(
            "/api/Account/TakeOverWithAccountConnect",
            post(account_takeover_connect),
        )
        .route("/api/Account/ConnectAccount", post(account_connect))
        .route("/api/Account/DisconnectAccount/:provider", post(account_disconnect))
        .route("/api/Account/GetCurrentUserData", get(account_get_current))
        .route("/api/Account/Delete", post(account_delete))
        .route("/api/Login", post(login_login))
        .route("/api/data/master", get(data_master))
        .route("/api/data/user", get(data_user))
        .route("/api/Home/CheckEexternalPayment", post(home_check_external_payment))
        .route("/api/Home/CheckReceiveLoginBonus", post(home_login_bonus))
        .route(
            "/api/Home/GetMultiLiveRestrictionNotification",
            post(home_multi_live_restriction),
        )
        .route("/api/Home/GetNotificationsAsync", post(home_notifications))
        .route(
            "/api/Home/GetNotificationsAsync/:id",
            post(home_notification_detail),
        )
        .route(
            "/api/Home/GetNotificationsInTitleAsync",
            get(home_notifications),
        )
        .route(
            "/api/Home/GetNotificationsInTitleAsync/:id",
            get(home_notification_detail),
        )
        .route(
            "/api/Home/UpdateNotificationReadTime",
            post(home_update_notif_read),
        )
        .route(
            "/api/Player/RecoverStaminaByJewel",
            post(player_recover_stamina),
        )
        .route(
            "/api/Player/ReleasePlayerRankCap",
            post(player_release_rank_cap),
        )
        .route("/api/Player/SetHomeBGM", post(player_set_home_bgm))
        .route(
            "/api/Player/UpdateCapedPlayerRankAnnounce",
            post(player_update_caped_announce),
        )
        .route(
            "/api/Player/UpdateGameHintRead",
            post(player_update_game_hint),
        )
        .route(
            "/api/Player/UpdateHomeDisplayPreference",
            post(player_update_home_display),
        )
        .route(
            "/api/Player/UpdateSplashLastDisplayTime",
            post(player_update_splash),
        )
        .route("/api/Player/UpdateTutorial", post(player_update_tutorial))
        .route("/api/Profiles/Edit", post(profile_edit))
        .with_state(state)
}

#[derive(Deserialize)]
#[allow(non_snake_case)]
struct EnvQuery {
    applicationVersion: Option<String>,
    #[allow(dead_code)]
    gameVersion: Option<i64>,
}

fn split_host_and_port(raw_host: &str) -> (&str, Option<u16>) {
    let trimmed = raw_host.trim();
    if let Some(rest) = trimmed.strip_prefix('[') {
        if let Some(end_bracket) = rest.find(']') {
            let host_only = &trimmed[..end_bracket + 2];
            let port = rest[end_bracket + 1..]
                .strip_prefix(':')
                .and_then(|p| p.parse::<u16>().ok());
            return (host_only, port);
        }
    }
    if let Some((h, p)) = trimmed.rsplit_once(':') {
        if let Ok(port) = p.parse::<u16>() {
            return (h, Some(port));
        }
    }
    (trimmed, None)
}

pub(crate) fn build_environment_payload(
    cfg: &AppConfig,
    headers: &HeaderMap,
    vpn_running: bool,
) -> JsonValue {
    let raw_host = headers
        .get("x-forwarded-host")
        .or_else(|| headers.get("host"))
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(',').next())
        .map(str::trim)
        .unwrap_or("");
    let (host_no_port, req_port) = split_host_and_port(raw_host);
    let host_lower = host_no_port.to_ascii_lowercase();
    let is_official_host = host_lower.is_empty()
        || host_lower == "lb-api.wds-stellarium.com"
        || host_lower.ends_with(".wds-stellarium.com");

    let scheme = headers
        .get("x-forwarded-proto")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(',').next())
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| s == "http" || s == "https")
        .unwrap_or_else(|| "https".to_string());

    let port_suffix = match req_port {
        Some(p) if p != 443 && p != 80 => format!(":{p}"),
        _ => String::new(),
    };
    let rt_port = if cfg.lan_enabled && !vpn_running {
        cfg.lan_realtime_port
    } else {
        8443
    };

    let cdn_root = if !cfg.public_asset_url.trim().is_empty() {
        let trimmed = cfg.public_asset_url.trim().trim_end_matches('/');
        Some(
            trimmed
                .strip_suffix("/production")
                .unwrap_or(trimmed)
                .to_string(),
        )
    } else {
        None
    };

    if !is_official_host {
        let api_endpoint = if !cfg.public_api_url.trim().is_empty() {
            cfg.public_api_url.trim().trim_end_matches('/').to_string()
        } else {
            format!("{scheme}://{raw_host}")
                .trim_end_matches('/')
                .to_string()
        };
        let static_content_url = if !cfg.public_static_content_url.trim().is_empty() {
            cfg.public_static_content_url
                .trim()
                .trim_end_matches('/')
                .to_string()
        } else {
            format!("{api_endpoint}/production/static-assets")
        };
        let asset_url = if !cfg.public_asset_url.trim().is_empty() {
            cfg.public_asset_url.trim().trim_end_matches('/').to_string()
        } else {
            format!("{api_endpoint}/production")
        };
        let master_data_url = match &cdn_root {
            Some(root) => format!("{root}/master-data/production"),
            None => format!("{api_endpoint}/master-data/production"),
        };
        let photo_content_url = match &cdn_root {
            Some(root) => root.clone(),
            None => api_endpoint.clone(),
        };
        let external_payment_url = if !cfg.player_portal.public_portal_url.trim().is_empty() {
            format!(
                "{}/web-shop",
                cfg.player_portal.public_portal_url.trim().trim_end_matches('/')
            )
        } else {
            format!("{api_endpoint}/web-shop")
        };
        let rt_url = match &cfg.realtime_mode {
            RealtimeMode::H2c | RealtimeMode::TlsCustom { .. } => {
                if !cfg.public_realtime_url.trim().is_empty() {
                    cfg.public_realtime_url
                        .trim()
                        .trim_end_matches('/')
                        .to_string()
                } else {
                    format!("{scheme}://{host_no_port}:{rt_port}")
                }
            }
            RealtimeMode::Disabled => String::new(),
        };
        return json!({
            "application_version": cfg.server_version,
            "asset_version": cfg.asset_version,
            "api_endpoint": api_endpoint,
            "maintenance_api_endpoint": JsonValue::Null,
            "news_api_endpoint": JsonValue::Null,
            "is_maintenance": cfg.maintenance,
            "master_data_url": master_data_url,
            "static_content_url": static_content_url,
            "asset_url": asset_url,
            "is_app_review": false,
            "photo_content_url": photo_content_url,
            "multi_real_time_server_url": rt_url,
            "external_payment_url": external_payment_url
        });
    }

    let rt_url = match &cfg.realtime_mode {
        RealtimeMode::H2c | RealtimeMode::TlsCustom { .. } => {
            if !cfg.public_realtime_url.trim().is_empty() {
                cfg.public_realtime_url
                    .trim()
                    .trim_end_matches('/')
                    .to_string()
            } else if port_suffix.is_empty() {
                "https://lb-realtime.wds-stellarium.com".to_string()
            } else {
                format!("https://lb-realtime.wds-stellarium.com:{rt_port}")
            }
        }
        RealtimeMode::Disabled => String::new(),
    };
    let static_content_url = if !cfg.public_static_content_url.trim().is_empty() {
        cfg.public_static_content_url
            .trim()
            .trim_end_matches('/')
            .to_string()
    } else {
        format!("https://assets-e.wds-stellarium.com{port_suffix}/production/static-assets")
    };
    let asset_url = if !cfg.public_asset_url.trim().is_empty() {
        cfg.public_asset_url.trim().trim_end_matches('/').to_string()
    } else {
        format!("https://assets-e.wds-stellarium.com{port_suffix}/production")
    };
    let master_data_url = match &cdn_root {
        Some(root) => format!("{root}/master-data/production"),
        None => format!("https://assets-e.wds-stellarium.com{port_suffix}/master-data/production"),
    };
    let photo_content_url = match &cdn_root {
        Some(root) => root.clone(),
        None => format!("https://assets-e.wds-stellarium.com{port_suffix}"),
    };
    json!({
        "application_version": cfg.server_version,
        "asset_version": cfg.asset_version,
        "api_endpoint": format!("https://lb-api.wds-stellarium.com{port_suffix}"),
        "maintenance_api_endpoint": JsonValue::Null,
        "news_api_endpoint": JsonValue::Null,
        "is_maintenance": cfg.maintenance,
        "master_data_url": master_data_url,
        "static_content_url": static_content_url,
        "asset_url": asset_url,
        "is_app_review": false,
        "photo_content_url": photo_content_url,
        "multi_real_time_server_url": rt_url,
        "external_payment_url": format!("https://lb-api.wds-stellarium.com{port_suffix}/web-shop")
    })
}

async fn get_environment(
    State(st): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<EnvQuery>,
) -> Response {
    let cfg = st.config.read().await.clone();
    st.logs.info(
        "api",
        format!(
            "POST /api/Environment appVer={:?}",
            q.applicationVersion.as_deref().unwrap_or("")
        ),
    );
    if q.applicationVersion.as_deref() != Some(cfg.server_version.as_str()) {
        return resp_model(&cfg, "EnvironmentResult", &json!({}), Vec::new());
    }

    let vpn_running = st.vpn_running.load(std::sync::atomic::Ordering::Relaxed);
    let env_val = build_environment_payload(&cfg, &headers, vpn_running);
    let mut resp = resp_model(&cfg, "EnvironmentResult", &env_val, Vec::new());
    if cfg.maintenance && !cfg.maintenance_message.trim().is_empty() {
        let encoded =
            base64::engine::general_purpose::STANDARD.encode(cfg.maintenance_message.trim().as_bytes());
        if let Ok(v) = HeaderValue::from_str(&encoded) {
            resp.headers_mut().insert("X-Maintenance-Message", v);
        }
    }
    resp
}

async fn ping(State(st): State<AppState>) -> Response {
    let cfg = st.config.read().await;
    resp_bool(&cfg, true, Vec::new())
}

fn build_guest_register_guide(cfg: &AppConfig, headers: &HeaderMap) -> String {
    let portal_url = if !cfg.player_portal.public_portal_url.trim().is_empty() {
        cfg.player_portal.public_portal_url.trim().to_string()
    } else if !cfg.lan_ip_override.trim().is_empty() {
        format!("http://{}:{}", cfg.lan_ip_override.trim(), cfg.lan_http_port)
    } else if let Some(host) = headers
        .get("host")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|h| !h.is_empty())
    {
        format!("https://{host}")
    } else {
        "http://127.0.0.1:18080".to_string()
    };

    let custom = cfg.player_portal.guest_register_guide.trim();
    if !custom.is_empty() {
        return custom.replace("{portal_url}", &portal_url);
    }

    format!(
        "本服已关闭游客注册，请按以下指引完成注册：\n\
         1. 浏览器打开：{portal_url}\n\
         2. 注册网页账号并点击「建立新游戏档案」\n\
         3. 在档案页查看10位引继码与8位动态密码(10分钟有效)\n\
         4. 返回标题页右上角「メニュー → データ連携」输入登录"
    )
}

async fn account_register(
    State(st): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = st.config.read().await.clone();
    if cfg.require_web_takeover_login {
        st.logs.warn(
            "api",
            "已启用 require_web_takeover_login，拒绝匿名游戏内游客注册 (/api/Account/Register)",
        );
        let guide = build_guest_register_guide(&cfg, &headers);
        return crate::server::routes::build_maintenance_response(
            &guide,
            &cfg.feature_maintenance_flags,
        );
    }
    let payload = decode_payload(&body, "RegisterPayload").await;
    let raw_name = payload
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or("Actor");
    let name = match check_sensitive_text(&st, raw_name) {
        Ok(filtered) => filtered,
        Err(matched) => {
            st.logs.warn(
                "api",
                format!("注册名称命中敏感词 {:?}，已拦截", matched),
            );
            return resp_model(
                &cfg,
                "AccountRegistResult",
                &json!({ "token": "", "error_type": 1 }),
                Vec::new(),
            );
        }
    };
    match register_account(&st.db, &cfg, &name) {
        Ok((uid, _)) => {
            let did = new_device_id();
            let token = make_device_jwt(uid, &did, &cfg.jwt_secret);
            let _ = st.db.update_account_token(uid, &token);
            let ip = extract_client_ip(&headers);
            let ua = extract_user_agent(&headers);
            record_device_login(&st.db, uid, &did, "Unknown", "register", &ip, &ua);
            st.logs.info("api", format!("注册新账号 userId={uid}, name={name}, device={did}"));
            resp_model(
                &cfg,
                "AccountRegistResult",
                &json!({ "token": token, "error_type": 0 }),
                Vec::new(),
            )
        }
        Err(e) => {
            st.logs.error("api", format!("注册失败: {e}"));
            resp_model(
                &cfg,
                "AccountRegistResult",
                &json!({ "token": "", "error_type": 2 }),
                Vec::new(),
            )
        }
    }
}

async fn account_authenticate(
    State(st): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = st.config.read().await.clone();
    let payload = decode_payload(&body, "AuthenticatePayload").await;
    let login_token = payload
        .get("login_token")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();
    let platform = match payload.get("game_version") {
        Some(v) if v.as_str().is_some() => v.as_str().unwrap_or("Unknown"),
        Some(v) if v.get("name").and_then(|n| n.as_str()).is_some() => {
            v.get("name").and_then(|n| n.as_str()).unwrap_or("Unknown")
        }
        Some(v) if v.as_i64() == Some(1) => "AppStore",
        Some(v) if v.as_i64() == Some(2) => "GooglePlay",
        _ => "Unknown",
    };

    let device_id: String;
    let mut token_iat = Utc::now().timestamp();
    let mut from_local_jwt = false;

    let uid = if let Some(info) = decode_jwt_info(login_token, &cfg.jwt_secret, false)
        .filter(|i| st.db.get_account_by_id(i.user_id).ok().flatten().is_some())
    {
        from_local_jwt = true;
        token_iat = info.iat;
        device_id = info
            .device_id
            .unwrap_or_else(|| legacy_device_id(login_token));
        info.user_id
    } else if !login_token.is_empty() {
        device_id = legacy_device_id(login_token);
        let ext_cred = format!("ext:{}", hex::encode(Sha256::digest(login_token.as_bytes())));
        if let Ok(Some(acc)) = st.db.get_account_by_credential(&ext_cred) {
            acc.user_id
        } else {
            match register_account_with_credential(&st.db, &cfg, &ext_cred, platform, "Actor") {
                Ok((new_uid, _)) => {
                    st.logs.info(
                        "api",
                        format!("Authenticate: 自动为外部/旧版 login_token 创建本地账号 userId={new_uid}"),
                    );
                    new_uid
                }
                Err(e) => {
                    st.logs.warn("api", format!("Authenticate: 自动建号失败: {e}"));
                    return resp_model(
                        &cfg,
                        "AuthenticateResult",
                        &json!({ "token": "", "ban_level": 0, "warned_until": JsonValue::Null }),
                        Vec::new(),
                    );
                }
            }
        }
    } else {
        st.logs.warn("api", "Authenticate: 空 login_token");
        return resp_model(
            &cfg,
            "AuthenticateResult",
            &json!({ "token": "", "ban_level": 0, "warned_until": JsonValue::Null }),
            Vec::new(),
        );
    };

    if from_local_jwt
        && is_device_token_revoked(&st.db, uid, Some(&device_id), token_iat)
    {
        st.logs.warn(
            "api",
            format!("已注销设备 {device_id} 尝试使用旧凭据登录 userId={uid}，已拦截"),
        );
        let schema = Schema::get();
        let wire = to_wire_model(
            "AuthenticateResult",
            &json!({ "token": "", "ban_level": 0, "warned_until": JsonValue::Null }),
            schema,
        );
        let fault = to_wire_model(
            "Fault",
            &json!({
                "error_code": "DEVICE_REVOKED",
                "message": "该设备已被注销下线，请使用引继码重新登录",
                "stack_trace": "",
            }),
            schema,
        );
        return common_response(
            &cfg.feature_maintenance_flags,
            wire,
            vec![fault],
            Vec::new(),
            Vec::new(),
            Vec::new(),
        );
    }

    let ip = extract_client_ip(&headers);
    let ua = extract_user_agent(&headers);
    record_device_login(&st.db, uid, &device_id, platform, "authenticate", &ip, &ua);

    let token = make_device_session_jwt(uid, platform, &device_id, &cfg.jwt_secret);
    let acct = st.db.get_account_by_id(uid).ok().flatten();
    let (ban_level, warned_until) = acct
        .as_ref()
        .map(|a| st.db.resolve_account_ban(a))
        .unwrap_or((0, None));
    let warned_until_json = warned_until
        .map(|ts| json!(ts * 1_000_000))
        .unwrap_or(JsonValue::Null);
    let _ = st.db.update_account_token(uid, &token);
    st.clear_user_maintenance(uid).await;
    st.logs.info("api", format!("鉴权成功 userId={uid}"));
    resp_model(
        &cfg,
        "AuthenticateResult",
        &json!({ "token": token, "ban_level": ban_level, "warned_until": warned_until_json }),
        Vec::new(),
    )
}

async fn account_update_birth_date(
    State(st): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_bool(&cfg, false, Vec::new());
    };
    let payload = decode_payload(&body, "RegisterBirthDayPayload").await;
    let birth_str = payload
        .get("birth_date")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let birth_micros = iso_to_micros(birth_str);
    if let Ok(Some(mut pref)) = st.db.get_user_object(uid, "UserPreference", uid) {
        pref.as_object_mut()
            .unwrap()
            .insert("birthDate".to_string(), json!(birth_micros));
        let _ = st.db.upsert_user_object(uid, "UserPreference", uid, &pref);
    }
    let present = build_present(&st.db, uid, &[PresentSpec::All("UserPreference")]).unwrap_or_default();
    resp_bool(&cfg, true, present)
}

async fn account_get_confirmation_code(
    State(st): State<AppState>,
    headers: HeaderMap,
) -> Response {
    let cfg = st.config.read().await.clone();
    let uid = current_user_id(&headers, &cfg.jwt_secret).unwrap_or(0);
    let code = crate::server::helpers::user_hash::hash_id(uid.max(1));
    resp_model(
        &cfg,
        "TimedConfirmationCode",
        &json!({
            "confirmation_code": code,
            "remaining_seconds": 300
        }),
        Vec::new(),
    )
}

async fn account_register_takeover_password(
    State(st): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = st.config.read().await.clone();
    let schema = Schema::get();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_model(
            &cfg,
            "TakeOverCodeResult",
            &json!({ "is_success": false, "linkage_code": "" }),
            Vec::new(),
        );
    };
    if let Ok(Some(owner_wid)) = st.db.get_binding_owner(uid) {
        st.logs.warn(
            "api",
            format!("已绑定网页用户(wid={owner_wid})的账号 UID {uid} 尝试在游戏内创建引继码，已拒绝"),
        );
        let wire = to_wire_model(
            "TakeOverCodeResult",
            &json!({ "is_success": false, "linkage_code": "" }),
            schema,
        );
        let fault = to_wire_model(
            "Fault",
            &json!({
                "error_code": "TAKEOVER_MANAGED_BY_WEB",
                "message": "该账号已绑定网页用户，请前往网页端查看或管理引继码",
                "stack_trace": "",
            }),
            schema,
        );
        return common_response(
            &cfg.feature_maintenance_flags,
            wire,
            vec![fault],
            Vec::new(),
            Vec::new(),
            Vec::new(),
        );
    }
    let payload = decode_payload(&body, "RegisterTakeOverPasswordPayload").await;
    let pw = payload
        .get("password")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    if let Ok(hashed) = hash_password(pw) {
        let _ = st.db.set_user_kv(uid, "takeover_pw", &hashed);
        let _ = st.db.set_user_kv(uid, "takeover_pw_source", "game");
        let obj = json!({ "id": uid, "userId": uid });
        let _ = st.db.upsert_user_object(uid, "ConnectWithPassword", uid, &obj);
        let present = build_present(&st.db, uid, &[PresentSpec::All("ConnectWithPassword")]).unwrap_or_default();
        return resp_model(
            &cfg,
            "TakeOverCodeResult",
            &json!({
                "is_success": true,
                "linkage_code": crate::server::helpers::user_hash::hash_id(uid),
            }),
            present,
        );
    }
    resp_model(
        &cfg,
        "TakeOverCodeResult",
        &json!({ "is_success": false, "linkage_code": "" }),
        Vec::new(),
    )
}

async fn account_get_takeover(
    State(st): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = st.config.read().await.clone();
    let payload = decode_payload(&body, "TakeOverAccountPayload").await;
    let code = payload
        .get("linkage_code")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();
    let pw = payload
        .get("password")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();
    if let Some(uid) = unhash_id(code) {
        if st.db.get_account_by_id(uid).ok().flatten().is_some() {
            let totp_ok = crate::server::helpers::auth::verify_takeover_totp(
                &st.db,
                uid,
                pw,
                Utc::now().timestamp(),
            );
            let pw_ok = if totp_ok {
                true
            } else {
                crate::server::helpers::auth::verify_device_takeover_static_password(
                    &st.db, uid, pw,
                )
            };
            if pw_ok {
                let name = st
                    .db
                    .get_user_object(uid, "UserProfile", uid)
                    .ok()
                    .flatten()
                    .and_then(|p| p.get("name").and_then(|v| v.as_str()).map(str::to_string))
                    .unwrap_or_else(|| "Actor".to_string());
                let rank = st
                    .db
                    .get_user_object(uid, "User", uid)
                    .ok()
                    .flatten()
                    .and_then(|u| u.get("playerRank").and_then(|v| v.as_i64()))
                    .unwrap_or(1);
                let did = new_device_id();
                let token = make_device_jwt(uid, &did, &cfg.jwt_secret);
                let ip = extract_client_ip(&headers);
                let ua = extract_user_agent(&headers);
                let method = if totp_ok {
                    "takeover_totp"
                } else {
                    "takeover_static"
                };
                record_device_login(&st.db, uid, &did, "Unknown", method, &ip, &ua);
                st.clear_user_maintenance(uid).await;
                st.logs.info(
                    "api",
                    format!("新设备引继登录 userId={uid}, device={did}, method={method}"),
                );
                return resp_model(
                    &cfg,
                    "TakeOverAccountResult",
                    &json!({
                        "is_success": true,
                        "user_id": crate::server::helpers::user_hash::hash_id(uid),
                        "name": name,
                        "rank": rank,
                        "login_token": token,
                    }),
                    Vec::new(),
                );
            }
        }
    }
    resp_model(
        &cfg,
        "TakeOverAccountResult",
        &json!({ "is_success": false }),
        Vec::new(),
    )
}

async fn account_takeover_connect(State(st): State<AppState>) -> Response {
    let cfg = st.config.read().await;
    resp_model(&cfg, "TakeOverAccountResult", &json!({}), Vec::new())
}

async fn account_connect(State(st): State<AppState>) -> Response {
    let cfg = st.config.read().await;
    resp_bool(&cfg, false, Vec::new())
}

async fn account_disconnect(
    State(st): State<AppState>,
    Path(_provider): Path<i64>,
) -> Response {
    let cfg = st.config.read().await;
    resp_bool(&cfg, false, Vec::new())
}

async fn account_get_current(State(st): State<AppState>, headers: HeaderMap) -> Response {
    let cfg = st.config.read().await.clone();
    let uid = current_user_id(&headers, &cfg.jwt_secret).unwrap_or(0);
    let user = st
        .db
        .get_user_object(uid, "User", uid)
        .ok()
        .flatten()
        .unwrap_or_else(|| json!({}));
    resp_model(&cfg, "UserResult", &json!({ "user": user }), Vec::new())
}

async fn account_delete(State(st): State<AppState>) -> Response {
    let cfg = st.config.read().await;
    resp_model(&cfg, "AccountDeletionResult", &json!({}), Vec::new())
}

async fn login_login(State(st): State<AppState>, headers: HeaderMap) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_model(&cfg, "LoginResult", &json!({}), Vec::new());
    };
    let _ = refresh_daily_limits(&st.db, uid);
    let first_login = st
        .db
        .get_account_by_id(uid)
        .ok()
        .flatten()
        .map(|a| a.last_login_at == 0)
        .unwrap_or(false);
    let _ = st.db.update_last_login(uid, Utc::now().timestamp());
    let specs = if first_login {
        vec![
            PresentSpec::All("Inbox"),
            PresentSpec::All("FriendInvitation"),
            PresentSpec::All("MissionPass"),
            PresentSpec::All("User"),
        ]
    } else {
        vec![PresentSpec::All("Inbox"), PresentSpec::All("User")]
    };
    let present = build_present(&st.db, uid, &specs).unwrap_or_default();
    st.logs.info("api", format!("登录成功 userId={uid}"));
    resp_model(
        &cfg,
        "LoginResult",
        &json!({
            "invalided_star_passes": [],
            "login_pass_notification": 0,
            "is_approaching_login_pass_invalided": false,
            "invalided_item_master_ids": [],
            "approaching_item_master_ids": [],
            "story_event_point_exchange_result": [],
            "invalided_buff_item_master_ids": []
        }),
        present,
    )
}

async fn data_master(State(st): State<AppState>) -> Response {
    let cfg = st.config.read().await.clone();
    let mut ts = cfg.master_data_publish_timestamp;
    if st.masterdata.table_count().await > 0 && ts == 1790650219 {
        // Bump past the cached official EOS timestamp (1790650219) so clients download
        // Sirius's repacked mastermemory.db with extended 2100-01-01 service-end dates.
        ts = 1790650220;
    }
    let version = format!("{ts}_{ts}");
    let day = chrono::DateTime::from_timestamp(ts, 0)
        .unwrap_or_else(Utc::now)
        .format("%Y-%m-%d")
        .to_string();
    let manifest = json!({
        "uri": format!("{day}/mastermemory_{version}.db"),
        "sas_token": "",
        "version": version,
        "publish_timestamp": ts
    });
    resp_model(&cfg, "MasterDataManifest", &manifest, Vec::new())
}

async fn data_user(State(st): State<AppState>, headers: HeaderMap) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return common_response(
            &cfg.feature_maintenance_flags,
            MpValue::Array(Vec::new()),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
        );
    };
    let _ = refresh_daily_limits(&st.db, uid);
    let _ = crate::server::helpers::auth::ensure_league_basics(&st.db, uid);
    let _ = sync_active_custom_events_for_user(&st.db, uid);
    if cfg.unlock_all_music {
        let _ = unlock_all_music_for_user(&st.db, &st.masterdata, uid, true, true).await;
    } else {
        let _ = ensure_default_music(&st.db, &st.masterdata, uid).await;
    }
    let items = user_data_array(&st.db, uid).unwrap_or_default();
    st.logs.info(
        "api",
        format!("GET /api/data/user userId={uid} -> {} objects", items.len()),
    );
    common_response(
        &cfg.feature_maintenance_flags,
        MpValue::Array(items),
        Vec::new(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
    )
}

async fn home_check_external_payment(State(st): State<AppState>) -> Response {
    let cfg = st.config.read().await;
    resp_model(
        &cfg,
        "EexternalPaymentResult",
        &json!({ "received_jewel_shop_item_master_ids": [] }),
        Vec::new(),
    )
}

pub(crate) fn is_within_rfc3339_window(start_str: &str, end_str: &str) -> bool {
    let now = Utc::now();
    if !start_str.trim().is_empty() {
        if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(start_str.trim()) {
            if now < dt.with_timezone(&Utc) {
                return false;
            }
        }
    }
    if !end_str.trim().is_empty() {
        if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(end_str.trim()) {
            if now > dt.with_timezone(&Utc) {
                return false;
            }
        }
    }
    true
}

async fn home_login_bonus(State(st): State<AppState>, headers: HeaderMap) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return common_response(
            &cfg.feature_maintenance_flags,
            MpValue::Array(Vec::new()),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
        );
    };

    let now_m = now_micros();
    let reset_micros = most_recent_reset_micros(now_m);
    let bonuses = st.db.list_login_bonuses(true).unwrap_or_default();
    let schema = Schema::get();

    let mut wire_results: Vec<MpValue> = Vec::new();
    let mut updated_types: std::collections::HashSet<String> = std::collections::HashSet::new();

    for lb in bonuses {
        if !is_within_rfc3339_window(&lb.start_date, &lb.end_date) {
            continue;
        }
        let details: Vec<JsonValue> =
            serde_json::from_str(&lb.details_json).unwrap_or_default();
        if details.is_empty() {
            continue;
        }
        let total_days = lb.total_days.max(1);
        let prog = st
            .db
            .get_user_login_bonus_progress(uid, lb.login_bonus_id)
            .ok()
            .flatten();
        let prev_count = prog.as_ref().map(|p| p.current_login_count).unwrap_or(0);
        let last_claimed = prog
            .as_ref()
            .map(|p| p.last_claimed_reset_micros)
            .unwrap_or(0);

        if last_claimed >= reset_micros {
            continue;
        }

        let next_count = if prev_count >= total_days {
            if lb.is_loop {
                1
            } else {
                continue;
            }
        } else {
            prev_count + 1
        };

        let mut day_details: Vec<&JsonValue> = details
            .iter()
            .filter(|d| {
                d.get("login_count")
                    .or_else(|| d.get("loginCount"))
                    .and_then(|v| v.as_i64())
                    == Some(next_count)
            })
            .collect();
        if day_details.is_empty() {
            let idx = ((next_count - 1) as usize) % details.len();
            day_details.push(&details[idx]);
        }

        let mut grant_items: Vec<(i64, i64, i64)> = Vec::new();
        let mut received_things: Vec<JsonValue> = Vec::new();
        for d in &day_details {
            let tt = d
                .get("thing_type")
                .or_else(|| d.get("thingType"))
                .and_then(|v| v.as_i64())
                .unwrap_or(13);
            let tid = d
                .get("thing_id")
                .or_else(|| d.get("thingId"))
                .and_then(|v| v.as_i64())
                .unwrap_or(0);
            let qty = d
                .get("thing_quantity")
                .or_else(|| d.get("thingQuantity"))
                .and_then(|v| v.as_i64())
                .unwrap_or(0);
            if qty > 0 {
                grant_items.push((tt, tid, qty));
                received_things.push(json!({
                    "type": tt,
                    "id_": tid,
                    "quantity": qty,
                    "original_type": JsonValue::Null,
                    "original_id": JsonValue::Null,
                    "after_phase": JsonValue::Null,
                    "sent_inbox": lb.send_to_inbox,
                }));
            }
        }

        if !grant_items.is_empty() {
            if lb.send_to_inbox {
                if send_inbox_mail(
                    &st.db,
                    uid,
                    &grant_items,
                    Some(&lb.title),
                    Some("ログインボーナス"),
                    30,
                )
                .is_ok()
                {
                    updated_types.insert("Inbox".to_string());
                }
            } else if let Ok((_, types)) =
                grant_things(&st.db, &st.masterdata, uid, &grant_items).await
            {
                updated_types.extend(types);
            }
        }

        let _ = st
            .db
            .upsert_user_login_bonus_progress(&UserLoginBonusProgressRow {
                user_id: uid,
                login_bonus_id: lb.login_bonus_id,
                current_login_count: next_count,
                last_claimed_reset_micros: reset_micros,
                updated_at: now_m,
            });

        let lb_obj = json!({
            "login_bonus_id": lb.login_bonus_id,
            "current_login_count": next_count,
            "received_things": received_things,
            "title": lb.title,
            "type": lb.bonus_type,
            "start_date": lb.start_date,
            "end_date": if lb.end_date.is_empty() { JsonValue::Null } else { json!(lb.end_date) },
            "message_template": if lb.message_template.is_empty() { JsonValue::Null } else { json!(lb.message_template) },
            "background_image_path": if lb.background_image_path.is_empty() { JsonValue::Null } else { json!(lb.background_image_path) },
            "cardboard_image_path": if lb.cardboard_image_path.is_empty() { JsonValue::Null } else { json!(lb.cardboard_image_path) },
            "logo_image_path": if lb.logo_image_path.is_empty() { JsonValue::Null } else { json!(lb.logo_image_path) },
            "total_days": total_days,
            "is_loop": lb.is_loop,
            "order": lb.sort_order,
            "details": details,
            "navigation_spine_id": if lb.navigation_spine_id.is_empty() { JsonValue::Null } else { json!(lb.navigation_spine_id) },
            "voice_asset_id": if lb.voice_asset_id.is_empty() { JsonValue::Null } else { json!(lb.voice_asset_id) },
            "head_motion_master_id": JsonValue::Null,
            "facial_expression_master_id": JsonValue::Null,
            "head_direction_master_id": JsonValue::Null,
            "body_motion_master_id": JsonValue::Null,
            "lip_sync_master_id": JsonValue::Null,
            "layout_type": lb.layout_type,
            "comeback_campaign_master_id": JsonValue::Null,
            "login_bonus_spine_group": JsonValue::Null,
        });
        wire_results.push(to_wire_model("LoginBonusResult", &lb_obj, schema));
    }

    let specs: Vec<PresentSpec<'_>> = updated_types
        .iter()
        .map(|s| PresentSpec::All(s.as_str()))
        .collect();
    let present = if specs.is_empty() {
        Vec::new()
    } else {
        build_present(&st.db, uid, &specs).unwrap_or_default()
    };

    common_response(
        &cfg.feature_maintenance_flags,
        MpValue::Array(wire_results),
        Vec::new(),
        present,
        Vec::new(),
        Vec::new(),
    )
}

async fn home_multi_live_restriction(State(st): State<AppState>) -> Response {
    let cfg = st.config.read().await;
    resp_bool(&cfg, false, Vec::new())
}

fn strip_image_ext_ci(s: &str) -> String {
    let lower = s.to_ascii_lowercase();
    for ext in [".astc.gz", ".astc", ".png", ".jpg", ".jpeg", ".webp"] {
        if lower.ends_with(ext) && s.len() > ext.len() {
            return s[..s.len() - ext.len()].to_string();
        }
    }
    s.to_string()
}

pub fn normalize_game_banner_path(raw: &str) -> String {
    let mut s = raw.trim().replace('\\', "/");
    if s.is_empty() {
        return String::new();
    }
    if let Some((before_q, _)) = s.split_once('?') {
        s = before_q.to_string();
    }
    // Convert /_player/assets/image/{kind}/{id} to extensionless virtual static-assets stem game_{kind}_{id}
    let player_prefix = "/_player/assets/image/";
    let rel_img = s
        .find(player_prefix)
        .map(|idx| &s[idx + player_prefix.len()..]);
    if let Some(rest) = rel_img {
        let mut segs = rest.split('/').filter(|p| !p.is_empty());
        if let (Some(kind), Some(id)) = (segs.next(), segs.next()) {
            let safe_kind: String = kind.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
            let safe_id: String = id
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
                .collect();
            if !safe_kind.is_empty() && !safe_id.is_empty() {
                return format!("game_{safe_kind}_{safe_id}");
            }
        }
    }
    for prefix in [
        "/production/static-assets/Resources/Textures/Banners/",
        "production/static-assets/Resources/Textures/Banners/",
        "/Resources/Textures/Banners/",
        "Resources/Textures/Banners/",
        "/static/",
        "static/",
    ] {
        if let Some(stripped) = s.strip_prefix(prefix) {
            return strip_image_ext_ci(stripped.trim_start_matches('/'));
        }
    }
    if let Some(idx) = s.find("/static/") {
        return strip_image_ext_ci(s[idx + 8..].trim_start_matches('/'));
    }
    strip_image_ext_ci(s.trim_start_matches('/'))
}

/// Parses either a native NotificationBodyContent[] JSON array or Markdown/plain text into
/// a valid serialized JSON string of NotificationBodyContent[] items for the game client.
pub fn format_notification_body_for_game(raw_body: &str) -> String {
    let trimmed = raw_body.trim();
    if trimmed.is_empty() {
        return "[]".to_string();
    }
    if trimmed.starts_with('[') {
        if let Ok(JsonValue::Array(arr)) = serde_json::from_str::<JsonValue>(trimmed) {
            let valid_elems = !arr.is_empty()
                && arr
                    .iter()
                    .all(|v| v.get("Element").is_some() && v.get("Data").is_some());
            if valid_elems {
                let normalized: Vec<JsonValue> = arr
                    .into_iter()
                    .map(|mut item| {
                        let elem = item.get("Element").and_then(|v| v.as_i64()).unwrap_or(4);
                        if elem == 6 {
                            if let Some(raw_img) = item.get("Data").and_then(|v| v.as_str()) {
                                let norm = normalize_game_banner_path(raw_img);
                                if let Some(m) = item.as_object_mut() {
                                    m.insert("Data".to_string(), json!(norm));
                                }
                            }
                        }
                        item
                    })
                    .collect();
                return serde_json::to_string(&normalized).unwrap_or_else(|_| trimmed.to_string());
            }
        }
    }

    let mut out: Vec<JsonValue> = Vec::new();
    let mut text_buf: Vec<String> = Vec::new();
    let flush_text = |buf: &mut Vec<String>, dst: &mut Vec<JsonValue>| {
        if !buf.is_empty() {
            let joined = buf.join("\n").trim().to_string();
            if !joined.is_empty() {
                dst.push(json!({ "Element": 4, "Data": joined }));
            }
            buf.clear();
        }
    };

    for raw_line in trimmed.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            flush_text(&mut text_buf, &mut out);
            continue;
        }
        if let Some(h3) = line.strip_prefix("### ") {
            flush_text(&mut text_buf, &mut out);
            out.push(json!({ "Element": 3, "Data": h3.trim() }));
            continue;
        }
        if let Some(h2) = line.strip_prefix("## ").or_else(|| line.strip_prefix("# ")) {
            flush_text(&mut text_buf, &mut out);
            out.push(json!({ "Element": 2, "Data": h2.trim() }));
            continue;
        }
        if let Some(rest) = line.strip_prefix("![") {
            if let Some(mid) = rest.find("](") {
                if let Some(end) = rest[mid + 2..].find(')') {
                    let img_target = &rest[mid + 2..mid + 2 + end];
                    let norm = normalize_game_banner_path(img_target);
                    if !norm.is_empty() {
                        flush_text(&mut text_buf, &mut out);
                        out.push(json!({ "Element": 6, "Data": norm }));
                        continue;
                    }
                }
            }
        }
        if line.starts_with('[') {
            if let Some(mid) = line.find("](") {
                if let Some(end) = line[mid + 2..].find(')') {
                    let label = line[1..mid].trim();
                    let url = line[mid + 2..mid + 2 + end].trim();
                    if !url.is_empty() {
                        flush_text(&mut text_buf, &mut out);
                        let data = if label.is_empty() {
                            format!("{url},{url}")
                        } else {
                            format!("{label},{url}")
                        };
                        out.push(json!({ "Element": 7, "Data": data }));
                        continue;
                    }
                }
            }
        }
        text_buf.push(raw_line.to_string());
    }
    flush_text(&mut text_buf, &mut out);
    if out.is_empty() {
        out.push(json!({ "Element": 4, "Data": trimmed }));
    }
    serde_json::to_string(&out).unwrap_or_else(|_| "[]".to_string())
}

async fn home_notifications(State(st): State<AppState>) -> Response {
    let cfg = st.config.read().await;
    let schema = Schema::get();
    let announcements = st.db.list_announcements(true).unwrap_or_default();
    let items: Vec<MpValue> = announcements
        .into_iter()
        .filter(|ann| is_within_rfc3339_window(&ann.start_at, &ann.end_at))
        .map(|ann| {
            let banner = normalize_game_banner_path(&ann.banner_path);
            let val = json!({
                "id_": ann.id,
                "banner_path": if banner.is_empty() { JsonValue::Null } else { json!(banner) },
                "title": ann.title,
                "posting_at": ann.posting_at,
                "last_updated_at": ann.last_updated_at,
                "notification_tab_category": ann.notification_tab_category,
                "notification_category": ann.notification_category,
                "is_confirmation": ann.is_confirmation,
                "order": ann.sort_order,
            });
            to_wire_model("NotificationResult", &val, schema)
        })
        .collect();
    common_response(
        &cfg.feature_maintenance_flags,
        MpValue::Array(items),
        Vec::new(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
    )
}

async fn home_notification_detail(
    State(st): State<AppState>,
    Path(id): Path<i64>,
) -> Response {
    let cfg = st.config.read().await;
    let Some(ann) = st.db.get_announcement(id).ok().flatten().filter(|a| a.enabled) else {
        return resp_model(&cfg, "NotificationContentResult", &json!({}), Vec::new());
    };
    let banner = normalize_game_banner_path(&ann.banner_path);
    let body_json = format_notification_body_for_game(&ann.body);
    let val = json!({
        "id_": ann.id,
        "body": body_json,
        "title": ann.title,
        "posting_at": ann.posting_at,
        "last_updated_at": ann.last_updated_at,
        "notification_tab_category": ann.notification_tab_category,
        "notification_category": ann.notification_category,
        "banner_path": if banner.is_empty() { JsonValue::Null } else { json!(banner) },
    });
    resp_model(&cfg, "NotificationContentResult", &val, Vec::new())
}

async fn home_update_notif_read(
    State(st): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_bool(&cfg, false, Vec::new());
    };
    let payload = decode_payload(&body, "ReadNotificationPayload").await;
    let tab_cat = payload
        .get("tab_category")
        .and_then(|v| v.as_i64())
        .unwrap_or(1);
    let read_micros = payload
        .get("read_at")
        .and_then(|v| v.as_str())
        .and_then(iso_to_micros)
        .unwrap_or_else(now_micros);

    let mut notif = st
        .db
        .get_user_object(uid, "Notification", uid)
        .ok()
        .flatten()
        .unwrap_or_else(|| {
            json!({
                "id": uid,
                "userId": uid,
                "importantReadAt": -62_135_596_800_000_000i64,
                "updateReadAt": -62_135_596_800_000_000i64,
                "bugReadAt": -62_135_596_800_000_000i64,
            })
        });
    if let Some(m) = notif.as_object_mut() {
        m.insert("id".to_string(), json!(uid));
        m.insert("userId".to_string(), json!(uid));
        match tab_cat {
            1 => {
                m.insert("importantReadAt".to_string(), json!(read_micros));
            }
            2 => {
                m.insert("updateReadAt".to_string(), json!(read_micros));
            }
            3 => {
                m.insert("bugReadAt".to_string(), json!(read_micros));
            }
            _ => {}
        }
    }
    let _ = st.db.upsert_user_object(uid, "Notification", uid, &notif);
    let present =
        build_present(&st.db, uid, &[PresentSpec::All("Notification")]).unwrap_or_default();
    resp_bool(&cfg, true, present)
}

async fn player_recover_stamina(State(st): State<AppState>, headers: HeaderMap) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_bool(&cfg, false, Vec::new());
    };
    if !pay_jewel(&st.db, uid, 50).unwrap_or(false) {
        return resp_bool(&cfg, false, Vec::new());
    }
    let rank = st
        .db
        .get_user_object(uid, "User", uid)
        .ok()
        .flatten()
        .and_then(|u| u.get("playerRank").and_then(|v| v.as_i64()))
        .unwrap_or(1);
    let max_st = max_stamina_for_rank(&st.masterdata, rank).await;
    let _ = adjust_stamina(&st.db, &st.masterdata, &cfg, uid, max_st, true).await;
    let present = build_present(
        &st.db,
        uid,
        &[PresentSpec::All("User"), PresentSpec::All("Currency")],
    )
    .unwrap_or_default();
    resp_bool(&cfg, true, present)
}

async fn player_release_rank_cap(State(st): State<AppState>) -> Response {
    let cfg = st.config.read().await;
    resp_bool(&cfg, true, Vec::new())
}

async fn player_set_home_bgm(
    State(st): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_bool(&cfg, false, Vec::new());
    };
    let payload = decode_payload(&body, "SetHomeBGMPayload").await;
    let bgm_id = payload
        .get("home_bgm_master_id")
        .or_else(|| payload.get("m_home_bgm_id"))
        .and_then(|v| v.as_i64())
        .unwrap_or(0);
    if let Ok(Some(mut pref)) = st.db.get_user_object(uid, "HomeDisplayPreference", uid) {
        pref.as_object_mut()
            .unwrap()
            .insert("mHomeBgmId".to_string(), json!(bgm_id));
        let _ = st
            .db
            .upsert_user_object(uid, "HomeDisplayPreference", uid, &pref);
    }
    let present =
        build_present(&st.db, uid, &[PresentSpec::All("HomeDisplayPreference")]).unwrap_or_default();
    resp_bool(&cfg, true, present)
}

async fn player_update_caped_announce(
    State(st): State<AppState>,
    headers: HeaderMap,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_bool(&cfg, false, Vec::new());
    };
    if let Ok(Some(mut u)) = st.db.get_user_object(uid, "User", uid) {
        u.as_object_mut()
            .unwrap()
            .insert("requireCapedPlayerRankAnnounce".to_string(), json!(false));
        let _ = st.db.upsert_user_object(uid, "User", uid, &u);
    }
    let present = build_present(&st.db, uid, &[PresentSpec::All("User")]).unwrap_or_default();
    resp_bool(&cfg, true, present)
}

async fn player_update_game_hint(
    State(st): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_bool(&cfg, false, Vec::new());
    };
    let payload = decode_payload(&body, "UpdateGameHintPayload").await;
    let categories: Vec<i64> = payload
        .get("categories")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|x| x.as_i64())
                .filter(|&c| c > 0)
                .collect()
        })
        .unwrap_or_default();
    for &cat in &categories {
        let _ = st.db.upsert_user_object(
            uid,
            "GameHint",
            cat,
            &json!({
                "id": cat,
                "userId": uid,
                "pageCategory": cat,
                "hasAlreadyRead": true,
            }),
        );
    }
    let present = if categories.is_empty() {
        Vec::new()
    } else {
        build_present(&st.db, uid, &[PresentSpec::Ids("GameHint", categories)])
            .unwrap_or_default()
    };
    resp_bool(&cfg, true, present)
}

async fn player_update_home_display(
    State(st): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_bool(&cfg, false, Vec::new());
    };
    let payload = decode_payload(&body, "UpdateHomeDisplayPreferencePayload").await;
    if let Ok(Some(mut pref)) = st.db.get_user_object(uid, "HomeDisplayPreference", uid) {
        if let (Some(pm), Some(m)) = (payload.as_object(), pref.as_object_mut()) {
            for (k, v) in pm {
                let camel = crate::server::helpers::schema::to_camel_case(k);
                m.insert(camel, v.clone());
            }
        }
        let _ = st
            .db
            .upsert_user_object(uid, "HomeDisplayPreference", uid, &pref);
    }
    let present =
        build_present(&st.db, uid, &[PresentSpec::All("HomeDisplayPreference")]).unwrap_or_default();
    resp_bool(&cfg, true, present)
}

async fn player_update_splash(State(st): State<AppState>, headers: HeaderMap) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_bool(&cfg, false, Vec::new());
    };
    if let Ok(Some(mut u)) = st.db.get_user_object(uid, "User", uid) {
        u.as_object_mut()
            .unwrap()
            .insert("splashLastDisplayedAt".to_string(), json!(now_micros()));
        let _ = st.db.upsert_user_object(uid, "User", uid, &u);
    }
    let present = build_present(&st.db, uid, &[PresentSpec::All("User")]).unwrap_or_default();
    resp_bool(&cfg, true, present)
}

async fn player_update_tutorial(
    State(st): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    const TUTORIAL_ORDER: [i64; 8] = [0, 1, 2, 3, 4, 5, 6, 99];
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_bool(&cfg, false, Vec::new());
    };
    let payload = decode_payload(&body, "UpdateTutorialPayload").await;
    let target = payload
        .get("tutorial_status")
        .and_then(|v| v.as_i64())
        .unwrap_or(0);
    let mut updated = false;
    if let Ok(Some(mut u)) = st.db.get_user_object(uid, "User", uid) {
        let cur = u.get("tutorialStatus").and_then(|v| v.as_i64()).unwrap_or(0);
        let cur_idx = TUTORIAL_ORDER.iter().position(|&s| s == cur);
        let target_idx = TUTORIAL_ORDER.iter().position(|&s| s == target);
        if let (Some(ci), Some(ti)) = (cur_idx, target_idx) {
            if ti >= ci {
                u.as_object_mut()
                    .unwrap()
                    .insert("tutorialStatus".to_string(), json!(target));
                let _ = st.db.upsert_user_object(uid, "User", uid, &u);
                updated = true;
            }
        }
    }
    let present = build_present(&st.db, uid, &[PresentSpec::All("User")]).unwrap_or_default();
    resp_bool(&cfg, updated, present)
}

async fn profile_edit(
    State(st): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_bool(&cfg, false, Vec::new());
    };
    let mut payload = decode_payload(&body, "EditUserProfilePayload").await;
    if let Some(pm) = payload.as_object_mut() {
        for field in ["name", "introduction"] {
            if let Some(raw) = pm.get(field).and_then(|v| v.as_str()).map(str::to_string) {
                match check_sensitive_text(&st, &raw) {
                    Ok(filtered) => {
                        pm.insert(field.to_string(), json!(filtered));
                    }
                    Err(matched) => {
                        st.logs.warn(
                            "api",
                            format!("profile_edit ({field}) 命中敏感词 {:?} userId={uid}", matched),
                        );
                        let present = build_present(&st.db, uid, &[PresentSpec::All("UserProfile")]).unwrap_or_default();
                        return resp_bool(&cfg, false, present);
                    }
                }
            }
        }
    }
    if let Ok(Some(mut prof)) = st.db.get_user_object(uid, "UserProfile", uid) {
        if let (Some(pm), Some(m)) = (payload.as_object(), prof.as_object_mut()) {
            for (k, v) in pm {
                if !v.is_null() {
                    let camel = crate::server::helpers::schema::to_camel_case(k);
                    m.insert(camel, v.clone());
                }
            }
        }
        let _ = st.db.upsert_user_object(uid, "UserProfile", uid, &prof);
    }
    let present = build_present(&st.db, uid, &[PresentSpec::All("UserProfile")]).unwrap_or_default();
    resp_bool(&cfg, true, present)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    #[test]
    fn environment_payload_preserves_official_and_supports_patched_hosts() {
        let mut cfg = AppConfig::default_with_data_dir("/tmp/sod_test");
        cfg.lan_enabled = true;
        cfg.lan_realtime_port = 18444;

        // 1. Official host
        let mut official_hdrs = HeaderMap::new();
        official_hdrs.insert("host", HeaderValue::from_static("lb-api.wds-stellarium.com:18443"));
        let v1 = build_environment_payload(&cfg, &official_hdrs, false);
        assert_eq!(v1["api_endpoint"], "https://lb-api.wds-stellarium.com:18443");
        assert_eq!(v1["asset_url"], "https://assets-e.wds-stellarium.com:18443/production");
        assert_eq!(v1["multi_real_time_server_url"], "https://lb-realtime.wds-stellarium.com:18444");

        // 2. Patched client hitting custom domain behind reverse proxy
        let mut custom_hdrs = HeaderMap::new();
        custom_hdrs.insert("host", HeaderValue::from_static("sirius.example.com"));
        custom_hdrs.insert("x-forwarded-proto", HeaderValue::from_static("https"));
        let v2 = build_environment_payload(&cfg, &custom_hdrs, false);
        assert_eq!(v2["api_endpoint"], "https://sirius.example.com");
        assert_eq!(v2["asset_url"], "https://sirius.example.com/production");
        assert_eq!(v2["master_data_url"], "https://sirius.example.com/master-data/production");
        assert_eq!(v2["external_payment_url"], "https://sirius.example.com/web-shop");
        assert_eq!(v2["multi_real_time_server_url"], "https://sirius.example.com:18444");

        // 3. Patched client with explicit public_api_url & public_asset_url
        cfg.public_api_url = "https://api.example.com/".to_string();
        cfg.public_asset_url = "https://cdn.example.com/production".to_string();
        cfg.public_realtime_url = "https://rt.example.com:8443".to_string();
        let v3 = build_environment_payload(&cfg, &custom_hdrs, false);
        assert_eq!(v3["api_endpoint"], "https://api.example.com");
        assert_eq!(v3["asset_url"], "https://cdn.example.com/production");
        assert_eq!(v3["master_data_url"], "https://cdn.example.com/master-data/production");
        assert_eq!(v3["multi_real_time_server_url"], "https://rt.example.com:8443");
    }
}
