use crate::config::AppConfig;
use crate::db::Db;
use crate::server::helpers::password::verify_password;
use crate::server::helpers::schema::Schema;
use crate::server::helpers::user_hash::hash_id;
use anyhow::Result;
use axum::http::HeaderMap;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64URL, Engine as _};
use chrono::{Duration, FixedOffset, Timelike, Utc};
use hmac::{Hmac, Mac};
use rand::Rng;
use rand::RngCore;
use serde::{Deserialize, Serialize};
use serde_json::Value as JsonValue;
use sha2::{Digest, Sha256};

type HmacSha256 = Hmac<Sha256>;

const JWT_ISS: &str = "server-of-dreams";
const JWT_AUD: &str = "github.com/UnknownSekai/server-of-dreams";
const WEB_JWT_ISS: &str = "server-of-dreams-web";
const WEB_JWT_AUD: &str = "sirius-web-portal";
const TOKEN_TTL: i64 = 3600;
const SESSION_TTL: i64 = 86400;
const WEB_SESSION_TTL: i64 = 7 * 86400;
const INBOX_TTL_MICROS: i64 = 30 * 86400 * 1_000_000;

#[derive(Serialize, Deserialize)]
struct Claims {
    uid: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    did: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    lc: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pf: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    gv: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    ld: Option<String>,
    nbf: i64,
    exp: i64,
    iat: i64,
    iss: String,
    aud: String,
}

#[derive(Debug, Clone)]
pub struct JwtInfo {
    pub user_id: i64,
    pub device_id: Option<String>,
    pub iat: i64,
}

#[derive(Serialize, Deserialize)]
struct WebClaims {
    wid: i64,
    nbf: i64,
    exp: i64,
    iat: i64,
    iss: String,
    aud: String,
}

fn login_day() -> String {
    let jst = FixedOffset::east_opt(9 * 3600).unwrap();
    let now = Utc::now().with_timezone(&jst);
    let day = if now.hour() >= 5 {
        now
    } else {
        now - Duration::days(1)
    };
    day.format("%m/%d/%Y 05:00:00").to_string()
}

fn sign_claims<T: Serialize>(claims: &T, secret: &str) -> String {
    let hdr = B64URL.encode(r#"{"alg":"HS256","typ":"JWT"}"#);
    let payload = B64URL.encode(serde_json::to_vec(claims).unwrap());
    let msg = format!("{hdr}.{payload}");
    let mut mac = HmacSha256::new_from_slice(secret.as_bytes()).unwrap();
    mac.update(msg.as_bytes());
    let sig = B64URL.encode(mac.finalize().into_bytes());
    format!("{msg}.{sig}")
}

pub fn new_device_id() -> String {
    let mut b = [0u8; 8];
    rand::thread_rng().fill_bytes(&mut b);
    format!("d_{}", hex::encode(b))
}

pub fn legacy_device_id(token: &str) -> String {
    let d = Sha256::digest(token.as_bytes());
    format!("legacy_{}", &hex::encode(d)[..12])
}

pub fn make_jwt(user_id: i64, secret: &str) -> String {
    let now = Utc::now().timestamp();
    let claims = Claims {
        uid: user_id.to_string(),
        did: None,
        lc: None,
        pf: None,
        gv: None,
        ld: None,
        nbf: now,
        exp: now + TOKEN_TTL,
        iat: now,
        iss: JWT_ISS.to_string(),
        aud: JWT_AUD.to_string(),
    };
    sign_claims(&claims, secret)
}

pub fn make_device_jwt(user_id: i64, device_id: &str, secret: &str) -> String {
    let now = Utc::now().timestamp();
    let claims = Claims {
        uid: user_id.to_string(),
        did: Some(device_id.to_string()),
        lc: None,
        pf: None,
        gv: None,
        ld: None,
        nbf: now,
        exp: now + TOKEN_TTL,
        iat: now,
        iss: JWT_ISS.to_string(),
        aud: JWT_AUD.to_string(),
    };
    sign_claims(&claims, secret)
}

pub fn make_session_jwt(user_id: i64, platform: &str, secret: &str) -> String {
    let now = Utc::now().timestamp();
    let claims = Claims {
        uid: user_id.to_string(),
        did: None,
        lc: Some("1".to_string()),
        pf: Some(platform.to_string()),
        gv: Some(platform.to_string()),
        ld: Some(login_day()),
        nbf: now,
        exp: now + SESSION_TTL,
        iat: now,
        iss: JWT_ISS.to_string(),
        aud: JWT_AUD.to_string(),
    };
    sign_claims(&claims, secret)
}

pub fn make_device_session_jwt(
    user_id: i64,
    platform: &str,
    device_id: &str,
    secret: &str,
) -> String {
    let now = Utc::now().timestamp();
    let claims = Claims {
        uid: user_id.to_string(),
        did: Some(device_id.to_string()),
        lc: Some("1".to_string()),
        pf: Some(platform.to_string()),
        gv: Some(platform.to_string()),
        ld: Some(login_day()),
        nbf: now,
        exp: now + SESSION_TTL,
        iat: now,
        iss: JWT_ISS.to_string(),
        aud: JWT_AUD.to_string(),
    };
    sign_claims(&claims, secret)
}

pub fn decode_jwt_info(token: &str, secret: &str, verify_exp: bool) -> Option<JwtInfo> {
    let mut parts = token.split('.');
    let hdr = parts.next()?;
    let payload = parts.next()?;
    let sig = parts.next()?;
    if parts.next().is_some() {
        return None;
    }
    let msg = format!("{hdr}.{payload}");
    let mut mac = HmacSha256::new_from_slice(secret.as_bytes()).ok()?;
    mac.update(msg.as_bytes());
    let expected_sig = B64URL.decode(sig).ok()?;
    mac.verify_slice(&expected_sig).ok()?;
    let payload_bytes = B64URL.decode(payload).ok()?;
    let claims: Claims = serde_json::from_slice(&payload_bytes).ok()?;
    if claims.iss != JWT_ISS || claims.aud != JWT_AUD {
        return None;
    }
    if verify_exp && Utc::now().timestamp() > claims.exp {
        return None;
    }
    let user_id = claims.uid.parse().ok()?;
    Some(JwtInfo {
        user_id,
        device_id: claims.did,
        iat: claims.iat,
    })
}

pub fn decode_jwt(token: &str, secret: &str, verify_exp: bool) -> Option<i64> {
    decode_jwt_info(token, secret, verify_exp).map(|i| i.user_id)
}

pub fn current_user_id(headers: &HeaderMap, secret: &str) -> Option<i64> {
    let auth = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())?;
    let token = if auth.len() > 7 && auth[..7].eq_ignore_ascii_case("bearer ") {
        auth[7..].trim()
    } else {
        auth.trim()
    };
    decode_jwt(token, secret, true)
}

pub fn make_web_jwt(web_user_id: i64, secret: &str) -> String {
    let now = Utc::now().timestamp();
    let claims = WebClaims {
        wid: web_user_id,
        nbf: now,
        exp: now + WEB_SESSION_TTL,
        iat: now,
        iss: WEB_JWT_ISS.to_string(),
        aud: WEB_JWT_AUD.to_string(),
    };
    sign_claims(&claims, secret)
}

pub fn decode_web_jwt(token: &str, secret: &str, verify_exp: bool) -> Option<i64> {
    let mut parts = token.split('.');
    let hdr = parts.next()?;
    let payload = parts.next()?;
    let sig = parts.next()?;
    if parts.next().is_some() {
        return None;
    }
    let msg = format!("{hdr}.{payload}");
    let mut mac = HmacSha256::new_from_slice(secret.as_bytes()).ok()?;
    mac.update(msg.as_bytes());
    let expected_sig = B64URL.decode(sig).ok()?;
    mac.verify_slice(&expected_sig).ok()?;
    let payload_bytes = B64URL.decode(payload).ok()?;
    let claims: WebClaims = serde_json::from_slice(&payload_bytes).ok()?;
    if claims.iss != WEB_JWT_ISS || claims.aud != WEB_JWT_AUD || claims.wid <= 0 {
        return None;
    }
    if verify_exp && Utc::now().timestamp() > claims.exp {
        return None;
    }
    Some(claims.wid)
}

pub fn current_web_user_id(headers: &HeaderMap, secret: &str) -> Option<i64> {
    let auth = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())?;
    let token = if auth.len() > 7 && auth[..7].eq_ignore_ascii_case("bearer ") {
        auth[7..].trim()
    } else {
        auth.trim()
    };
    decode_web_jwt(token, secret, true)
}

fn random_invitation_code() -> String {
    const CHARS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
    let mut rng = rand::thread_rng();
    (0..10)
        .map(|_| CHARS[rng.gen_range(0..CHARS.len())] as char)
        .collect()
}

fn is_account_entity(type_name: &str) -> bool {
    matches!(
        type_name,
        "User"
            | "UserProfile"
            | "HomeDisplayPreference"
            | "UserPreference"
            | "UserBonus"
            | "Currency"
            | "Restriction"
            | "Notification"
    )
}

pub fn seed_default_user_data(
    db: &Db,
    user_id: i64,
    player_name: &str,
    grant_music_tickets: bool,
) -> Result<()> {
    let schema = Schema::get();
    let mut batch: Vec<(String, i64, JsonValue)> = Vec::new();
    let now_micros = Utc::now().timestamp_micros();
    let hashed = hash_id(user_id);

    if let Some(tables) = schema.default_account.as_object() {
        for (type_name, rows_val) in tables {
            if !schema.unions.contains_key(type_name) {
                continue;
            }
            let Some(rows) = rows_val.as_array() else {
                continue;
            };
            for (idx, row) in rows.iter().enumerate() {
                let mut obj = row.clone();
                if let Some(m) = obj.as_object_mut() {
                    m.insert("userId".to_string(), JsonValue::from(user_id));
                    if is_account_entity(type_name) {
                        m.insert("id".to_string(), JsonValue::from(user_id));
                    }
                    match type_name.as_str() {
                        "User" => {
                            m.insert("hashUserId".to_string(), JsonValue::String(hashed.clone()));
                            m.insert("gameStartAt".to_string(), JsonValue::from(now_micros));
                            m.insert(
                                "maxStaminaRestoredAt".to_string(),
                                JsonValue::from(now_micros),
                            );
                        }
                        "UserProfile" => {
                            if !player_name.is_empty() {
                                m.insert(
                                    "name".to_string(),
                                    JsonValue::String(player_name.to_string()),
                                );
                            }
                        }
                        "FriendInvitation" => {
                            m.insert(
                                "invitationCode".to_string(),
                                JsonValue::String(random_invitation_code()),
                            );
                        }
                        "MissionPass" => {
                            let rid: i64 = rand::thread_rng().gen_range(1_000_000..999_999_999);
                            m.insert("id".to_string(), JsonValue::from(rid));
                        }
                        "DailyLimit" => {
                            m.insert("lastRefreshedAt".to_string(), JsonValue::from(now_micros));
                        }
                        "Inbox" => {
                            m.insert("sentAt".to_string(), JsonValue::from(now_micros));
                            m.insert(
                                "receiveLimitAt".to_string(),
                                JsonValue::from(now_micros + INBOX_TTL_MICROS),
                            );
                        }
                        _ => {}
                    }
                    let row_id = m
                        .get("id")
                        .and_then(|v| v.as_i64())
                        .unwrap_or((idx + 1) as i64);
                    m.entry("id".to_string())
                        .or_insert_with(|| JsonValue::from(row_id));
                    batch.push((type_name.clone(), row_id, obj));
                }
            }
        }
    }

    if grant_music_tickets {
        let has_ticket = batch.iter().any(|(t, _, v)| {
            t == "Item" && v.get("itemMasterId").and_then(|x| x.as_i64()) == Some(130001)
        });
        if !has_ticket {
            let next_id = batch
                .iter()
                .filter(|(t, _, _)| t == "Item")
                .map(|(_, id, _)| *id)
                .max()
                .unwrap_or(0)
                + 1;
            batch.push((
                "Item".to_string(),
                next_id,
                serde_json::json!({
                    "id": next_id,
                    "userId": user_id,
                    "itemMasterId": 130001,
                    "stock": 100000
                }),
            ));
        }
    }

    db.upsert_user_objects_batch(user_id, &batch)?;
    let _ = ensure_league_basics(db, user_id);
    Ok(())
}

/// Seed missing `LeagueBasic` and `TripleCastBasic` objects so Theatre League
/// and Triple Cast initialize cleanly on both new and existing accounts.
pub fn ensure_league_basics(db: &Db, user_id: i64) -> Result<bool> {
    if user_id <= 0 {
        return Ok(false);
    }
    let mut created = false;
    if db.get_user_objects(user_id, "LeagueBasic")?.is_empty() {
        let obj = serde_json::json!({
            "myProperty": user_id,
            "starEnrollCount": 0,
            "daiStarEnrollCount": 0,
            "currentClassType": 1,
            "bestClassType": 1,
            "lastJoinedLeagueSeasonMasterId": JsonValue::Null,
        });
        db.upsert_user_object(user_id, "LeagueBasic", user_id, &obj)?;
        created = true;
    }
    if db.get_user_objects(user_id, "TripleCastBasic")?.is_empty() {
        let obj = serde_json::json!({
            "id": user_id,
            "starEnrollCount": 0,
            "daiStarEnrollCount": 0,
            "currentClassType": 1,
            "bestClassType": 1,
            "lastJoinedTripleCastSeasonMasterId": JsonValue::Null,
            "partyOrder1": JsonValue::Null,
            "partyOrder2": JsonValue::Null,
            "partyOrder3": JsonValue::Null,
        });
        db.upsert_user_object(user_id, "TripleCastBasic", user_id, &obj)?;
        created = true;
    }
    Ok(created)
}

pub fn register_account_with_credential(
    db: &Db,
    cfg: &AppConfig,
    cred: &str,
    platform: &str,
    name: &str,
) -> Result<(i64, String)> {
    let now = Utc::now().timestamp();
    let user_id = db.create_account(cred, platform, now)?;
    db.add_hash_user_id(&hash_id(user_id), user_id)?;
    let token = make_jwt(user_id, &cfg.jwt_secret);
    db.update_account_token(user_id, &token)?;
    seed_default_user_data(db, user_id, name, cfg.grant_music_tickets)?;
    Ok((user_id, token))
}

pub fn register_account(db: &Db, cfg: &AppConfig, name: &str) -> Result<(i64, String)> {
    let mut cred_bytes = [0u8; 24];
    rand::thread_rng().fill_bytes(&mut cred_bytes);
    let cred = B64URL.encode(cred_bytes);
    register_account_with_credential(db, cfg, &cred, "Android", name)
}

pub const TAKEOVER_TOTP_PERIOD_SECS: i64 = 600;

pub fn ensure_takeover_totp_secret(db: &Db, game_user_id: i64) -> Result<String> {
    if let Some(existing) = db.get_user_kv(game_user_id, "takeover_totp_secret")? {
        let trimmed = existing.trim();
        if !trimmed.is_empty() {
            return Ok(trimmed.to_string());
        }
    }
    let mut bytes = [0u8; 20];
    rand::thread_rng().fill_bytes(&mut bytes);
    let secret = hex::encode(bytes);
    db.set_user_kv(game_user_id, "takeover_totp_secret", &secret)?;
    Ok(secret)
}

pub fn generate_takeover_totp_at(
    secret: &str,
    game_user_id: i64,
    unix_secs: i64,
) -> (String, i64, i64) {
    let step = unix_secs.div_euclid(TAKEOVER_TOTP_PERIOD_SECS);
    let msg = format!("{game_user_id}:{step}");
    let mut mac = HmacSha256::new_from_slice(secret.as_bytes()).unwrap();
    mac.update(msg.as_bytes());
    let digest = mac.finalize().into_bytes();
    let offset = (digest[digest.len() - 1] & 0x0f) as usize;
    let bin_code = ((digest[offset] as u32 & 0x7f) << 24)
        | ((digest[offset + 1] as u32) << 16)
        | ((digest[offset + 2] as u32) << 8)
        | (digest[offset + 3] as u32);
    let otp = format!("{:08}", bin_code % 100_000_000);
    let remaining = TAKEOVER_TOTP_PERIOD_SECS - unix_secs.rem_euclid(TAKEOVER_TOTP_PERIOD_SECS);
    let expires_at = (step + 1) * TAKEOVER_TOTP_PERIOD_SECS;
    (otp, remaining, expires_at)
}

pub fn verify_takeover_totp(db: &Db, game_user_id: i64, code: &str, unix_secs: i64) -> bool {
    let trimmed = code.trim();
    if trimmed.len() != 8 || !trimmed.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    let Ok(Some(secret)) = db.get_user_kv(game_user_id, "takeover_totp_secret") else {
        return false;
    };
    let secret = secret.trim();
    if secret.is_empty() {
        return false;
    }
    for delta in [-1i64, 0, 1] {
        let (candidate, _, _) = generate_takeover_totp_at(
            secret,
            game_user_id,
            unix_secs + delta * TAKEOVER_TOTP_PERIOD_SECS,
        );
        if candidate == trimmed {
            return true;
        }
    }
    false
}

/// Whether a static takeover password is active for this game account.
/// Once bound to a Web user, only static passwords explicitly issued by Web/Admin remain valid;
/// legacy guest-set passwords are ignored and revoked on bind.
pub fn has_effective_static_takeover_password(db: &Db, game_user_id: i64) -> bool {
    if db
        .get_user_kv(game_user_id, "takeover_pw")
        .ok()
        .flatten()
        .is_none()
    {
        return false;
    }
    let is_bound = db
        .get_binding_owner(game_user_id)
        .ok()
        .flatten()
        .is_some();
    if !is_bound {
        return true;
    }
    db.get_user_kv(game_user_id, "takeover_pw_source")
        .ok()
        .flatten()
        .as_deref()
        == Some("web")
}

/// Verify a static takeover password for `game_user_id`, rejecting guest-created passwords
/// once the game account is bound to a Web user.
pub fn verify_static_takeover_password(db: &Db, game_user_id: i64, password: &str) -> bool {
    let is_bound = db
        .get_binding_owner(game_user_id)
        .ok()
        .flatten()
        .is_some();
    if is_bound {
        let src = db.get_user_kv(game_user_id, "takeover_pw_source").ok().flatten();
        if src.as_deref() != Some("web") {
            return false;
        }
    }
    if let Ok(Some(stored)) = db.get_user_kv(game_user_id, "takeover_pw") {
        verify_password(password, &stored)
    } else {
        false
    }
}

/// Verify a static takeover password strictly for in-game new-device takeover (`/api/Account/GetTakeOverAccount`).
/// Guest-created in-game passwords (`takeover_pw_source != "web"`) are ONLY permitted to bind a Web user
/// and must NEVER be accepted to take over / bind a new game device, whether before or after Web binding.
pub fn verify_device_takeover_static_password(db: &Db, game_user_id: i64, password: &str) -> bool {
    let src = db.get_user_kv(game_user_id, "takeover_pw_source").ok().flatten();
    if src.as_deref() != Some("web") {
        return false;
    }
    if let Ok(Some(stored)) = db.get_user_kv(game_user_id, "takeover_pw") {
        verify_password(password, &stored)
    } else {
        false
    }
}

/// Revoke any previously set guest takeover password and clear `ConnectWithPassword`.
pub fn revoke_guest_takeover_password(db: &Db, game_user_id: i64) {
    let _ = db.delete_user_kv(game_user_id, "takeover_pw");
    let _ = db.delete_user_kv(game_user_id, "takeover_pw_source");
    let _ = db.delete_user_object(game_user_id, "ConnectWithPassword", game_user_id);
}

// ---- Logged-In Game Device Tracking & Revocation ----

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LoggedInDevice {
    pub device_id: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub platform: String,
    #[serde(default)]
    pub user_agent: String,
    #[serde(default)]
    pub first_ip: String,
    #[serde(default)]
    pub last_ip: String,
    #[serde(default)]
    pub login_method: String,
    #[serde(default)]
    pub first_login_at: i64,
    #[serde(default)]
    pub last_seen_at: i64,
    #[serde(default)]
    pub revoked: bool,
    #[serde(default)]
    pub revoked_at: Option<i64>,
}

pub fn extract_client_ip(headers: &HeaderMap) -> String {
    if let Some(xff) = headers.get("x-forwarded-for").and_then(|v| v.to_str().ok()) {
        if let Some(first) = xff.split(',').next().map(str::trim).filter(|s| !s.is_empty()) {
            return first.chars().take(64).collect();
        }
    }
    if let Some(real) = headers.get("x-real-ip").and_then(|v| v.to_str().ok()) {
        let t = real.trim();
        if !t.is_empty() {
            return t.chars().take(64).collect();
        }
    }
    String::new()
}

pub fn extract_user_agent(headers: &HeaderMap) -> String {
    headers
        .get("user-agent")
        .and_then(|v| v.to_str().ok())
        .map(|s| s.trim().chars().take(160).collect())
        .unwrap_or_default()
}

fn load_devices_raw(db: &Db, game_user_id: i64) -> Vec<LoggedInDevice> {
    let raw = match db.get_user_kv(game_user_id, "logged_in_devices") {
        Ok(Some(s)) => s,
        _ => return Vec::new(),
    };
    serde_json::from_str::<Vec<LoggedInDevice>>(&raw).unwrap_or_default()
}

fn save_devices_raw(db: &Db, game_user_id: i64, mut list: Vec<LoggedInDevice>) -> Result<()> {
    list.sort_by(|a, b| {
        a.revoked
            .cmp(&b.revoked)
            .then_with(|| b.last_seen_at.cmp(&a.last_seen_at))
    });
    if list.len() > 50 {
        list.truncate(50);
    }
    db.set_user_kv(
        game_user_id,
        "logged_in_devices",
        &serde_json::to_string(&list)?,
    )
}

fn load_revoked_device_ids(db: &Db, game_user_id: i64) -> Vec<String> {
    let raw = match db.get_user_kv(game_user_id, "revoked_device_ids") {
        Ok(Some(s)) => s,
        _ => return Vec::new(),
    };
    serde_json::from_str::<Vec<String>>(&raw).unwrap_or_default()
}

pub fn list_user_devices(db: &Db, game_user_id: i64) -> Vec<LoggedInDevice> {
    let mut list = load_devices_raw(db, game_user_id);
    list.sort_by(|a, b| {
        a.revoked
            .cmp(&b.revoked)
            .then_with(|| b.last_seen_at.cmp(&a.last_seen_at))
    });
    list
}

pub fn record_device_login(
    db: &Db,
    game_user_id: i64,
    device_id: &str,
    platform: &str,
    login_method: &str,
    ip: &str,
    user_agent: &str,
) {
    let did = device_id.trim();
    if did.is_empty() {
        return;
    }
    let now = Utc::now().timestamp();
    let mut list = load_devices_raw(db, game_user_id);
    if let Some(existing) = list.iter_mut().find(|d| d.device_id == did) {
        if !platform.is_empty() && platform != "Unknown" {
            existing.platform = platform.to_string();
        } else if existing.platform.is_empty() {
            existing.platform = platform.to_string();
        }
        if !ip.is_empty() {
            if existing.first_ip.is_empty() {
                existing.first_ip = ip.to_string();
            }
            existing.last_ip = ip.to_string();
        }
        if !user_agent.is_empty() {
            existing.user_agent = user_agent.to_string();
        }
        if existing.login_method.is_empty() {
            existing.login_method = login_method.to_string();
        }
        if existing.label.is_empty() {
            let pf_disp = if existing.platform.is_empty() || existing.platform == "Unknown" {
                "Device"
            } else {
                existing.platform.as_str()
            };
            let suffix: String = did.chars().rev().take(4).collect::<Vec<_>>().into_iter().rev().collect();
            existing.label = format!("{pf_disp} #{suffix}");
        }
        existing.last_seen_at = now;
    } else {
        let pf = if platform.is_empty() { "Unknown" } else { platform };
        let pf_disp = if pf == "Unknown" { "Device" } else { pf };
        let suffix: String = did.chars().rev().take(4).collect::<Vec<_>>().into_iter().rev().collect();
        list.push(LoggedInDevice {
            device_id: did.to_string(),
            label: format!("{pf_disp} #{suffix}"),
            platform: pf.to_string(),
            user_agent: user_agent.to_string(),
            first_ip: ip.to_string(),
            last_ip: ip.to_string(),
            login_method: login_method.to_string(),
            first_login_at: now,
            last_seen_at: now,
            revoked: false,
            revoked_at: None,
        });
    }
    let _ = save_devices_raw(db, game_user_id, list);
}

pub fn is_device_token_revoked(
    db: &Db,
    game_user_id: i64,
    device_id: Option<&str>,
    token_iat: i64,
) -> bool {
    if let Ok(Some(cutoff_str)) = db.get_user_kv(game_user_id, "devices_revoked_before") {
        if let Ok(cutoff) = cutoff_str.trim().parse::<i64>() {
            if token_iat <= cutoff {
                return true;
            }
        }
    }
    if let Some(did) = device_id.map(str::trim).filter(|s| !s.is_empty()) {
        if load_revoked_device_ids(db, game_user_id).iter().any(|x| x == did) {
            return true;
        }
        if load_devices_raw(db, game_user_id)
            .iter()
            .any(|d| d.device_id == did && d.revoked)
        {
            return true;
        }
    }
    false
}

pub fn rename_user_device(
    db: &Db,
    game_user_id: i64,
    device_id: &str,
    label: &str,
) -> Result<bool> {
    let mut list = load_devices_raw(db, game_user_id);
    let clean: String = label.trim().chars().take(48).collect();
    if clean.is_empty() {
        anyhow::bail!("device label cannot be empty");
    }
    let Some(item) = list.iter_mut().find(|d| d.device_id == device_id) else {
        return Ok(false);
    };
    item.label = clean;
    save_devices_raw(db, game_user_id, list)?;
    Ok(true)
}

pub fn revoke_user_device(db: &Db, game_user_id: i64, device_id: &str) -> Result<bool> {
    let did = device_id.trim();
    if did.is_empty() {
        return Ok(false);
    }
    let now = Utc::now().timestamp();
    let mut list = load_devices_raw(db, game_user_id);
    let mut found = false;
    for d in &mut list {
        if d.device_id == did {
            d.revoked = true;
            d.revoked_at = Some(now);
            found = true;
        }
    }
    if !found {
        return Ok(false);
    }
    save_devices_raw(db, game_user_id, list)?;
    let mut revoked_ids = load_revoked_device_ids(db, game_user_id);
    if !revoked_ids.iter().any(|x| x == did) {
        revoked_ids.push(did.to_string());
        if revoked_ids.len() > 200 {
            let start = revoked_ids.len() - 200;
            revoked_ids = revoked_ids[start..].to_vec();
        }
        db.set_user_kv(
            game_user_id,
            "revoked_device_ids",
            &serde_json::to_string(&revoked_ids)?,
        )?;
    }
    Ok(true)
}

pub fn revoke_all_user_devices(db: &Db, game_user_id: i64) -> Result<usize> {
    let now = Utc::now().timestamp();
    let mut list = load_devices_raw(db, game_user_id);
    let mut revoked_ids = load_revoked_device_ids(db, game_user_id);
    let mut count = 0usize;
    for d in &mut list {
        if !d.revoked {
            d.revoked = true;
            d.revoked_at = Some(now);
            count += 1;
        }
        if !revoked_ids.iter().any(|x| x == &d.device_id) {
            revoked_ids.push(d.device_id.clone());
        }
    }
    if revoked_ids.len() > 200 {
        let start = revoked_ids.len() - 200;
        revoked_ids = revoked_ids[start..].to_vec();
    }
    save_devices_raw(db, game_user_id, list)?;
    db.set_user_kv(
        game_user_id,
        "revoked_device_ids",
        &serde_json::to_string(&revoked_ids)?,
    )?;
    db.set_user_kv(game_user_id, "devices_revoked_before", &now.to_string())?;
    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn game_and_web_jwts_are_strictly_isolated() {
        let secret = "test-secret";
        let game_tok = make_jwt(100001, secret);
        let session_tok = make_session_jwt(100001, "Android", secret);
        let web_tok = make_web_jwt(42, secret);

        assert_eq!(decode_jwt(&game_tok, secret, true), Some(100001));
        assert_eq!(decode_jwt(&session_tok, secret, true), Some(100001));
        assert_eq!(decode_jwt(&web_tok, secret, true), None);

        assert_eq!(decode_web_jwt(&web_tok, secret, true), Some(42));
        assert_eq!(decode_web_jwt(&game_tok, secret, true), None);
        assert_eq!(decode_web_jwt(&session_tok, secret, true), None);
    }

    #[test]
    fn takeover_totp_secret_generation_and_verification() {
        let dir = std::env::temp_dir().join(format!("sod_totp_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db = Db::open(&dir.join("test.db")).unwrap();

        // User with no secret must be rejected
        assert!(!verify_takeover_totp(&db, 100001, "12345678", 1_700_000_000));

        let secret1 = ensure_takeover_totp_secret(&db, 100001).unwrap();
        assert_eq!(secret1.len(), 40);
        assert!(secret1.chars().all(|c| c.is_ascii_hexdigit()));
        let secret2 = ensure_takeover_totp_secret(&db, 100001).unwrap();
        assert_eq!(secret1, secret2);

        let t = 1_700_000_015;
        let (code_cur, rem, exp) = generate_takeover_totp_at(&secret1, 100001, t);
        assert_eq!(code_cur.len(), 8);
        assert!((1..=TAKEOVER_TOTP_PERIOD_SECS).contains(&rem));
        assert_eq!(
            exp,
            (t.div_euclid(TAKEOVER_TOTP_PERIOD_SECS) + 1) * TAKEOVER_TOTP_PERIOD_SECS
        );

        // Current and adjacent steps succeed
        assert!(verify_takeover_totp(&db, 100001, &code_cur, t));
        let (code_prev, _, _) =
            generate_takeover_totp_at(&secret1, 100001, t - TAKEOVER_TOTP_PERIOD_SECS);
        assert!(verify_takeover_totp(&db, 100001, &code_prev, t));
        let (code_next, _, _) =
            generate_takeover_totp_at(&secret1, 100001, t + TAKEOVER_TOTP_PERIOD_SECS);
        assert!(verify_takeover_totp(&db, 100001, &code_next, t));

        // Wrong length, non-8-digit, and far step fail
        assert!(!verify_takeover_totp(&db, 100001, "123456", t));
        assert!(!verify_takeover_totp(&db, 100001, "1234567", t));
        assert!(!verify_takeover_totp(&db, 100001, "abcdefgh", t));
        let (code_old, _, _) =
            generate_takeover_totp_at(&secret1, 100001, t - 3 * TAKEOVER_TOTP_PERIOD_SECS);
        if code_old != code_cur && code_old != code_prev && code_old != code_next {
            assert!(!verify_takeover_totp(&db, 100001, &code_old, t));
        }

        let _ = std::fs::remove_dir_all(&dir);
    }
}
