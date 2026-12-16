use crate::config::{EmailVerificationConfig, TurnstileConfig};
use anyhow::{Context, Result};
use axum::http::HeaderMap;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use hmac::{Hmac, Mac};
use lettre::message::{header::ContentType, Mailbox, MultiPart, SinglePart};
use lettre::transport::smtp::authentication::Credentials;
use lettre::{AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor};
use rand::rngs::OsRng;
use rand::Rng;
use reqwest::Url;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::time::Duration;

type HmacSha256 = Hmac<Sha256>;
const EMAIL_LOGIN_TOKEN_PREFIX: &str = "sod-email-login-v1";

fn is_valid_local_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '+')
}

fn is_valid_domain_label(label: &str) -> bool {
    !label.is_empty()
        && label.len() <= 63
        && !label.starts_with('-')
        && !label.ends_with('-')
        && label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// Validates email syntax, enforces `allowed_domains`, and computes `(normalized_email, canonical_email)`.
/// Canonicalization strips `+tag` suffixes for all providers and removes dots in local part for Gmail/Googlemail
/// so a single mailbox cannot be reused for multiple registrations via aliases.
pub fn normalize_and_validate_email(
    raw: &str,
    allowed_domains: &[String],
) -> std::result::Result<(String, String), String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 254 {
        return Err("invalid email length".to_string());
    }
    let mut parts = trimmed.split('@');
    let Some(local_raw) = parts.next() else {
        return Err("invalid email format".to_string());
    };
    let Some(domain_raw) = parts.next() else {
        return Err("invalid email format".to_string());
    };
    if parts.next().is_some() {
        return Err("invalid email format".to_string());
    }

    if local_raw.is_empty()
        || local_raw.len() > 64
        || local_raw.starts_with('.')
        || local_raw.ends_with('.')
        || local_raw.contains("..")
        || !local_raw.chars().all(is_valid_local_char)
    {
        return Err("invalid email local part".to_string());
    }

    let domain = domain_raw.to_ascii_lowercase();
    if domain.is_empty()
        || domain.len() > 253
        || !domain.contains('.')
        || !domain.split('.').all(is_valid_domain_label)
    {
        return Err("invalid email domain".to_string());
    }

    let allowed = allowed_domains
        .iter()
        .map(|d| d.trim().to_ascii_lowercase())
        .filter(|d| !d.is_empty())
        .any(|d| d == domain);
    if !allowed {
        return Err(format!(
            "email domain '{domain}' is not in the supported mainstream email providers list"
        ));
    }

    let normalized_local = local_raw.to_ascii_lowercase();
    let normalized = format!("{normalized_local}@{domain}");

    let base_local = normalized_local
        .split_once('+')
        .map(|(head, _)| head)
        .unwrap_or(&normalized_local);
    if base_local.is_empty() {
        return Err("invalid email local part".to_string());
    }

    let (canon_local, canon_domain) = if domain == "gmail.com" || domain == "googlemail.com" {
        let nodots: String = base_local.chars().filter(|&c| c != '.').collect();
        if nodots.is_empty() {
            return Err("invalid gmail address".to_string());
        }
        (nodots, "gmail.com")
    } else {
        (base_local.to_string(), domain.as_str())
    };

    Ok((normalized, format!("{canon_local}@{canon_domain}")))
}

pub fn generate_6digit_code() -> String {
    let n: u32 = OsRng.gen_range(0..1_000_000);
    format!("{n:06}")
}

pub fn hash_email_code(
    secret: &str,
    purpose: &str,
    canonical_email: &str,
    code: &str,
) -> String {
    let mut hasher = Sha256::new();
    hasher.update(secret.as_bytes());
    hasher.update(b":");
    hasher.update(purpose.trim().as_bytes());
    hasher.update(b":");
    hasher.update(canonical_email.trim().as_bytes());
    hasher.update(b":");
    hasher.update(code.trim().as_bytes());
    hex::encode(hasher.finalize())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmailLoginTokenClaims {
    pub e: String,
    pub h: String,
    pub exp: i64,
}

/// Signs a single-use email login token bound to `canonical_email` and `code_hash`.
pub fn create_email_login_token(
    secret: &str,
    canonical_email: &str,
    code_hash: &str,
    expires_at_secs: i64,
) -> String {
    let claims = EmailLoginTokenClaims {
        e: canonical_email.trim().to_string(),
        h: code_hash.trim().to_string(),
        exp: expires_at_secs,
    };
    let payload_b64 = URL_SAFE_NO_PAD.encode(serde_json::to_vec(&claims).unwrap_or_default());
    let msg = format!("{EMAIL_LOGIN_TOKEN_PREFIX}.{payload_b64}");
    let mut mac =
        HmacSha256::new_from_slice(secret.as_bytes()).expect("HMAC accepts arbitrary key lengths");
    mac.update(msg.as_bytes());
    let sig_b64 = URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes());
    format!("{payload_b64}.{sig_b64}")
}

/// Verifies the HMAC signature and expiration of an email login token.
pub fn verify_email_login_token(
    secret: &str,
    token: &str,
    now_secs: i64,
) -> std::result::Result<EmailLoginTokenClaims, String> {
    let trimmed = token.trim();
    if trimmed.is_empty() || trimmed.len() > 1024 {
        return Err("invalid email login token".to_string());
    }
    let mut parts = trimmed.split('.');
    let Some(payload_b64) = parts.next().filter(|s| !s.is_empty()) else {
        return Err("invalid email login token".to_string());
    };
    let Some(sig_b64) = parts.next().filter(|s| !s.is_empty()) else {
        return Err("invalid email login token".to_string());
    };
    if parts.next().is_some() {
        return Err("invalid email login token".to_string());
    }
    let sig_bytes = URL_SAFE_NO_PAD
        .decode(sig_b64)
        .map_err(|_| "invalid email login token".to_string())?;
    let msg = format!("{EMAIL_LOGIN_TOKEN_PREFIX}.{payload_b64}");
    let mut mac =
        HmacSha256::new_from_slice(secret.as_bytes()).expect("HMAC accepts arbitrary key lengths");
    mac.update(msg.as_bytes());
    mac.verify_slice(&sig_bytes)
        .map_err(|_| "invalid email login token".to_string())?;
    let payload_bytes = URL_SAFE_NO_PAD
        .decode(payload_b64)
        .map_err(|_| "invalid email login token".to_string())?;
    let claims: EmailLoginTokenClaims =
        serde_json::from_slice(&payload_bytes).map_err(|_| "invalid email login token".to_string())?;
    if claims.e.trim().is_empty() || claims.h.trim().is_empty() || claims.exp < now_secs {
        return Err("email login token expired or invalid".to_string());
    }
    Ok(claims)
}

fn origin_string(u: &Url) -> Option<String> {
    let host = u.host_str()?;
    let scheme = u.scheme();
    let default_port = match scheme {
        "https" => Some(443),
        "http" => Some(80),
        _ => None,
    };
    Some(match (u.port(), default_port) {
        (Some(p), Some(dp)) if p != dp => format!("{scheme}://{host}:{p}"),
        _ => format!("{scheme}://{host}"),
    })
}

fn host_only(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.starts_with('[') {
        if let Some(end) = trimmed.find(']') {
            return trimmed[1..end].to_ascii_lowercase();
        }
    }
    trimmed
        .split(':')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase()
}

fn is_private_or_local_host(host: &str) -> bool {
    if host == "localhost" || host == "127.0.0.1" {
        return true;
    }
    let Ok(ip) = host.parse::<std::net::Ipv4Addr>() else {
        return false;
    };
    let octets = ip.octets();
    octets[0] == 10
        || (octets[0] == 192 && octets[1] == 168)
        || (octets[0] == 172 && (16..=31).contains(&octets[1]))
}

/// Resolves the Player Portal base URL safely without trusting arbitrary Host/Origin headers.
pub fn resolve_portal_base_url(
    headers: &HeaderMap,
    public_portal_url: &str,
    expected_hostnames: &[String],
) -> Option<String> {
    let configured = public_portal_url.trim();
    if !configured.is_empty() {
        if let Ok(u) = Url::parse(configured) {
            if matches!(u.scheme(), "http" | "https") && u.host_str().is_some() {
                return Some(u.as_str().trim_end_matches('/').to_string());
            }
        }
    }

    let req_host_raw = headers
        .get("x-forwarded-host")
        .or_else(|| headers.get(axum::http::header::HOST))
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.split(',').next())
        .map(str::trim)
        .filter(|s| !s.is_empty())?;

    let req_host_only = host_only(req_host_raw);
    if req_host_only.is_empty() {
        return None;
    }

    let clean_expected: Vec<String> = expected_hostnames
        .iter()
        .map(|h| h.trim().to_ascii_lowercase())
        .filter(|h| !h.is_empty())
        .collect();
    let is_host_allowed = |h: &str| {
        clean_expected.is_empty()
            || h == "localhost"
            || h == "127.0.0.1"
            || clean_expected.iter().any(|e| e == h)
    };

    if let Some(raw_origin) = headers
        .get(axum::http::header::ORIGIN)
        .and_then(|v| v.to_str().ok())
    {
        if let Ok(u) = Url::parse(raw_origin.trim()) {
            if matches!(u.scheme(), "http" | "https") {
                if let Some(oh) = u.host_str().map(|s| s.to_ascii_lowercase()) {
                    if (req_host_only == oh || oh == "localhost" || oh == "127.0.0.1")
                        && is_host_allowed(&oh)
                    {
                        if let Some(orig) = origin_string(&u) {
                            return Some(orig);
                        }
                    }
                }
            }
        }
    }

    if req_host_raw
        .chars()
        .any(|c| c.is_whitespace() || matches!(c, '/' | '\\' | '?' | '#' | '@' | '<' | '>' | '"' | '\''))
    {
        return None;
    }
    if !is_host_allowed(&req_host_only) {
        return None;
    }

    let xf_proto = headers
        .get("x-forwarded-proto")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.split(',').next())
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| matches!(s.as_str(), "http" | "https"));

    let scheme = xf_proto.unwrap_or_else(|| {
        if is_private_or_local_host(&req_host_only) {
            "http".to_string()
        } else {
            "https".to_string()
        }
    });

    let candidate = format!("{scheme}://{req_host_raw}");
    Url::parse(&candidate)
        .ok()
        .filter(|u| matches!(u.scheme(), "http" | "https") && u.host_str().is_some())
        .map(|u| u.as_str().trim_end_matches('/').to_string())
}

/// Builds the SPA direct-login URL carrying the signed single-use login token.
pub fn build_email_login_url(portal_base_url: &str, login_token: &str) -> String {
    format!(
        "{}/?email_login={}",
        portal_base_url.trim_end_matches('/'),
        urlencoding::encode(login_token)
    )
}

fn escape_html(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

fn purpose_label(purpose: &str) -> (&'static str, &'static str) {
    match purpose {
        "register" => ("注册账号验证", "Account Registration"),
        "login" => ("邮箱验证码登录", "Email Login"),
        "reset_password" => ("重置登录密码验证", "Password Reset"),
        "bind_email" => ("绑定安全邮箱验证", "Email Binding"),
        "test" => ("邮件发送配置测试", "Email Configuration Test"),
        _ => ("安全验证", "Verification"),
    }
}

fn build_verification_bodies(
    site_title: &str,
    purpose: &str,
    code: &str,
    ttl_minutes: i64,
    login_url: Option<&str>,
) -> (String, String, String) {
    let title = if site_title.trim().is_empty() {
        "Sirius"
    } else {
        site_title.trim()
    };
    let escaped_title = escape_html(title);
    let escaped_code = escape_html(code);
    let (zh_label, en_label) = purpose_label(purpose);
    let clean_login_url = login_url.map(str::trim).filter(|s| !s.is_empty());

    if purpose == "test" {
        let subject = format!("[{title}] {zh_label}验证码 / {en_label} Code");
        let text_body = format!(
            "{title} 测试邮件\n\n您的测试验证码为：{code}\n如果您收到此邮件，说明服务端发信配置工作正常。"
        );
        let html_body = format!(
            "<div style=\"font-family:sans-serif;max-width:480px;margin:0 auto;padding:24px;border:1px solid #e5e7eb;border-radius:12px;\">\
            <h2 style=\"margin:0 0 12px;\">{escaped_title} · {zh_label}</h2>\
            <p>您的测试验证码为：</p>\
            <div style=\"font-size:28px;font-weight:700;letter-spacing:6px;padding:14px 20px;background:#f3f4f6;border-radius:8px;text-align:center;\">{escaped_code}</div>\
            <p style=\"color:#6b7280;font-size:13px;margin-top:16px;\">如果您收到此邮件，说明当前发信配置正常工作。</p>\
            </div>"
        );
        return (subject, text_body, html_body);
    }

    if purpose == "login" {
        if let Some(url) = clean_login_url {
            let escaped_url = escape_html(url);
            let subject = format!("[{title}] {zh_label} / {en_label}");
            let text_body = format!(
                "{title} - {zh_label} ({en_label})\n\n请点击下方链接直接登录：\n{url}\n\n或者在登录页面手动输入 6 位验证码：{code}\n\n链接与验证码 {ttl_minutes} 分钟内有效且仅可使用一次，请勿泄露给他人。如非本人操作请忽略本邮件。"
            );
            let html_body = format!(
                "<div style=\"font-family:sans-serif;max-width:480px;margin:0 auto;padding:24px;border:1px solid #e5e7eb;border-radius:12px;\">\
                <h2 style=\"margin:0 0 12px;\">{escaped_title} · {zh_label}</h2>\
                <p>您好，您正在通过邮箱登录 <strong>{escaped_title}</strong>（{en_label}），请点击下方按钮直接登录：</p>\
                <div style=\"text-align:center;margin:22px 0;\">\
                <a href=\"{escaped_url}\" target=\"_blank\" rel=\"noopener noreferrer\" style=\"display:inline-block;padding:12px 28px;background-color:#4f46e5;color:#ffffff;text-decoration:none;border-radius:8px;font-size:15px;font-weight:600;\">点击直接登录 / Sign In Now</a>\
                </div>\
                <p style=\"color:#374151;font-size:14px;margin:16px 0 8px;\">或手动输入 6 位验证码：</p>\
                <div style=\"font-size:28px;font-weight:700;letter-spacing:6px;padding:14px 20px;background:#f3f4f6;border-radius:8px;text-align:center;\">{escaped_code}</div>\
                <p style=\"color:#6b7280;font-size:12px;margin-top:16px;word-break:break-all;\">如果按钮无法点击，请复制以下链接到浏览器打开：<br><a href=\"{escaped_url}\" style=\"color:#4f46e5;\">{escaped_url}</a></p>\
                <p style=\"color:#6b7280;font-size:13px;margin-top:14px;\">链接与验证码 {ttl_minutes} 分钟内有效且仅可使用一次，请勿泄露给他人。如非本人操作，请忽略此邮件。</p>\
                </div>"
            );
            return (subject, text_body, html_body);
        }
    }

    let subject = format!("[{title}] {zh_label}验证码 / {en_label} Code");
    let text_body = format!(
        "{title} - {zh_label} ({en_label})\n\n您的验证码为：{code}\n验证码有效期 {ttl_minutes} 分钟，请勿泄露给他人。如非本人操作请忽略本邮件。"
    );
    let html_body = format!(
        "<div style=\"font-family:sans-serif;max-width:480px;margin:0 auto;padding:24px;border:1px solid #e5e7eb;border-radius:12px;\">\
        <h2 style=\"margin:0 0 12px;\">{escaped_title} · {zh_label}</h2>\
        <p>您好，您正在进行<strong>{zh_label}</strong>（{en_label}），验证码为：</p>\
        <div style=\"font-size:28px;font-weight:700;letter-spacing:6px;padding:14px 20px;background:#f3f4f6;border-radius:8px;text-align:center;\">{escaped_code}</div>\
        <p style=\"color:#6b7280;font-size:13px;margin-top:16px;\">验证码 {ttl_minutes} 分钟内有效，请勿泄露给他人。如非本人操作，请忽略此邮件。</p>\
        </div>"
    );
    (subject, text_body, html_body)
}

pub async fn send_verification_email(
    cfg: &EmailVerificationConfig,
    to_email: &str,
    purpose: &str,
    code: &str,
    site_title: &str,
    login_url: Option<&str>,
) -> Result<()> {
    let ttl_minutes = (cfg.code_ttl_seconds.max(60) + 59) / 60;
    let (subject, text_body, html_body) =
        build_verification_bodies(site_title, purpose, code, ttl_minutes, login_url);
    send_email_payload(
        cfg,
        to_email,
        &subject,
        &text_body,
        &html_body,
        purpose,
        code,
        login_url,
    )
    .await
}

pub async fn send_test_email(
    cfg: &EmailVerificationConfig,
    to_email: &str,
    site_title: &str,
) -> Result<()> {
    let code = generate_6digit_code();
    let (subject, text_body, html_body) =
        build_verification_bodies(site_title, "test", &code, 10, None);
    send_email_payload(
        cfg,
        to_email,
        &subject,
        &text_body,
        &html_body,
        "test",
        &code,
        None,
    )
    .await
}

async fn send_email_payload(
    cfg: &EmailVerificationConfig,
    to_email: &str,
    subject: &str,
    text_body: &str,
    html_body: &str,
    purpose: &str,
    code: &str,
    login_url: Option<&str>,
) -> Result<()> {
    let from_email = cfg.from_email.trim();
    if from_email.is_empty() {
        anyhow::bail!("email_verification.from_email is empty");
    }
    let provider = cfg.provider.trim().to_ascii_lowercase();
    match provider.as_str() {
        "http_resend" => {
            let endpoint = if cfg.http_endpoint.trim().is_empty() {
                "https://api.resend.com/emails"
            } else {
                cfg.http_endpoint.trim()
            };
            let key = cfg.http_api_key.trim();
            if key.is_empty() {
                anyhow::bail!("email_verification.http_api_key is empty");
            }
            let from_header = if cfg.from_name.trim().is_empty() {
                from_email.to_string()
            } else {
                format!("{} <{}>", cfg.from_name.trim(), from_email)
            };
            let client = reqwest::Client::builder()
                .user_agent("sod-server/1.0")
                .timeout(Duration::from_secs(15))
                .build()?;
            let resp = client
                .post(endpoint)
                .bearer_auth(key)
                .json(&serde_json::json!({
                    "from": from_header,
                    "to": [to_email],
                    "subject": subject,
                    "text": text_body,
                    "html": html_body,
                }))
                .send()
                .await
                .context("failed to call Resend HTTP email endpoint")?;
            if !resp.status().is_success() {
                let status = resp.status();
                let body = resp.text().await.unwrap_or_default();
                anyhow::bail!("HTTP email API returned {status}: {body}");
            }
            Ok(())
        }
        "http_webhook" => {
            let endpoint = cfg.http_endpoint.trim();
            if endpoint.is_empty() {
                anyhow::bail!("email_verification.http_endpoint is empty");
            }
            let client = reqwest::Client::builder()
                .user_agent("sod-server/1.0")
                .timeout(Duration::from_secs(15))
                .build()?;
            let mut payload = serde_json::json!({
                "from": { "address": from_email, "name": cfg.from_name.trim() },
                "to": to_email,
                "subject": subject,
                "text": text_body,
                "html": html_body,
                "purpose": purpose,
                "code": code,
            });
            if let Some(url) = login_url.map(str::trim).filter(|s| !s.is_empty()) {
                if let Some(obj) = payload.as_object_mut() {
                    obj.insert("login_url".to_string(), serde_json::json!(url));
                }
            }
            let mut req = client.post(endpoint).json(&payload);
            if !cfg.http_api_key.trim().is_empty() {
                req = req.bearer_auth(cfg.http_api_key.trim());
            }
            let resp = req
                .send()
                .await
                .context("failed to call HTTP webhook email endpoint")?;
            if !resp.status().is_success() {
                let status = resp.status();
                let body = resp.text().await.unwrap_or_default();
                anyhow::bail!("HTTP webhook email API returned {status}: {body}");
            }
            Ok(())
        }
        _ => {
            let host = cfg.smtp_host.trim();
            if host.is_empty() {
                anyhow::bail!("email_verification.smtp_host is empty");
            }
            let from_box: Mailbox = if cfg.from_name.trim().is_empty() {
                from_email.parse().context("invalid from_email")?
            } else {
                format!("{} <{}>", cfg.from_name.trim(), from_email)
                    .parse()
                    .context("invalid from_name/from_email")?
            };
            let to_box: Mailbox = to_email.parse().context("invalid recipient email")?;
            let email = Message::builder()
                .from(from_box)
                .to(to_box)
                .subject(subject)
                .multipart(
                    MultiPart::alternative()
                        .singlepart(
                            SinglePart::builder()
                                .header(ContentType::TEXT_PLAIN)
                                .body(text_body.to_string()),
                        )
                        .singlepart(
                            SinglePart::builder()
                                .header(ContentType::TEXT_HTML)
                                .body(html_body.to_string()),
                        ),
                )
                .context("failed to build MIME email")?;

            let tls_mode = cfg.smtp_tls.trim().to_ascii_lowercase();
            let mut builder = match tls_mode.as_str() {
                "starttls" => AsyncSmtpTransport::<Tokio1Executor>::starttls_relay(host)
                    .with_context(|| format!("failed to configure STARTTLS SMTP relay {host}"))?,
                "none" | "plain" => AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(host),
                _ => AsyncSmtpTransport::<Tokio1Executor>::relay(host)
                    .with_context(|| format!("failed to configure TLS SMTP relay {host}"))?,
            }
            .port(cfg.smtp_port)
            .timeout(Some(Duration::from_secs(15)));

            if !cfg.smtp_username.trim().is_empty() || !cfg.smtp_password.is_empty() {
                builder = builder.credentials(Credentials::new(
                    cfg.smtp_username.trim().to_string(),
                    cfg.smtp_password.clone(),
                ));
            }

            let mailer = builder.build();
            mailer
                .send(email)
                .await
                .context("SMTP send failed")?;
            Ok(())
        }
    }
}

#[derive(Debug, Deserialize)]
struct TurnstileSiteverifyResp {
    #[serde(default)]
    success: bool,
    #[serde(default)]
    action: String,
    #[serde(default)]
    hostname: String,
    #[serde(default, rename = "error-codes")]
    error_codes: Vec<String>,
}

fn evaluate_siteverify_response(
    resp: &TurnstileSiteverifyResp,
    expected_action: Option<&str>,
    expected_hostnames: &[String],
) -> std::result::Result<(), String> {
    if !resp.success {
        return Err(if resp.error_codes.is_empty() {
            "turnstile verification failed".to_string()
        } else {
            format!("turnstile verification failed: {}", resp.error_codes.join(","))
        });
    }
    if let Some(exp_act) = expected_action.map(str::trim).filter(|s| !s.is_empty()) {
        if !resp.action.trim().is_empty() && resp.action.trim() != exp_act {
            return Err("turnstile action mismatch".to_string());
        }
    }
    let clean_hosts: Vec<String> = expected_hostnames
        .iter()
        .map(|h| h.trim().to_ascii_lowercase())
        .filter(|h| !h.is_empty())
        .collect();
    if !clean_hosts.is_empty() {
        let got = resp.hostname.trim().to_ascii_lowercase();
        if !clean_hosts.iter().any(|h| h == &got) {
            return Err(format!("turnstile hostname '{got}' not allowed"));
        }
    }
    Ok(())
}

pub async fn verify_turnstile_token(
    cfg: &TurnstileConfig,
    token: &str,
    expected_action: Option<&str>,
    remote_ip: Option<&str>,
) -> std::result::Result<(), String> {
    if !cfg.enabled {
        return Ok(());
    }
    let secret = cfg.secret_key.trim();
    if secret.is_empty() {
        return Err("turnstile is enabled but secret_key is not configured".to_string());
    }
    let trimmed = token.trim();
    if trimmed.is_empty() || trimmed.len() > 2048 {
        return Err("turnstile verification token is required".to_string());
    }

    let client = reqwest::Client::builder()
        .user_agent("sod-server/1.0")
        .timeout(Duration::from_secs(10))
        .build()
        .map_err(|e| format!("turnstile client error: {e}"))?;

    let mut form = vec![("secret", secret.to_string()), ("response", trimmed.to_string())];
    if let Some(ip) = remote_ip.map(str::trim).filter(|s| !s.is_empty()) {
        form.push(("remoteip", ip.to_string()));
    }

    let resp = client
        .post("https://challenges.cloudflare.com/turnstile/v0/siteverify")
        .form(&form)
        .send()
        .await
        .map_err(|e| format!("turnstile request failed: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("turnstile siteverify returned HTTP {}", resp.status()));
    }
    let parsed: TurnstileSiteverifyResp = resp
        .json()
        .await
        .map_err(|e| format!("invalid turnstile response: {e}"))?;
    evaluate_siteverify_response(&parsed, expected_action, &cfg.expected_hostnames)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::default_mainstream_email_domains;

    #[test]
    fn validates_mainstream_domains_and_canonicalizes_aliases() {
        let allowed = default_mainstream_email_domains();
        assert_eq!(
            normalize_and_validate_email("Foo.Bar+tag1@Gmail.com", &allowed).unwrap(),
            ("foo.bar+tag1@gmail.com".to_string(), "foobar@gmail.com".to_string())
        );
        assert_eq!(
            normalize_and_validate_email("TestUser+alt@googlemail.com", &allowed).unwrap(),
            ("testuser+alt@googlemail.com".to_string(), "testuser@gmail.com".to_string())
        );
        assert_eq!(
            normalize_and_validate_email("123456+sub@qq.com", &allowed).unwrap(),
            ("123456+sub@qq.com".to_string(), "123456@qq.com".to_string())
        );
        assert!(normalize_and_validate_email("a@tempmail.com", &allowed).is_err());
        assert!(normalize_and_validate_email("a@custom-domain.org", &allowed).is_err());
        assert!(normalize_and_validate_email("bad..dot@qq.com", &allowed).is_err());
    }

    #[test]
    fn hashes_email_code_deterministically() {
        let h1 = hash_email_code("sec", "register", "u@qq.com", "123456");
        let h2 = hash_email_code("sec", "register", "u@qq.com", "123456");
        let h3 = hash_email_code("sec", "reset_password", "u@qq.com", "123456");
        assert_eq!(h1, h2);
        assert_ne!(h1, h3);
    }

    #[test]
    fn turnstile_evaluation_checks_action_and_hostname() {
        let ok = TurnstileSiteverifyResp {
            success: true,
            action: "register".to_string(),
            hostname: "sirius.hoshino.games".to_string(),
            error_codes: vec![],
        };
        assert!(evaluate_siteverify_response(&ok, Some("register"), &["sirius.hoshino.games".into()]).is_ok());
        assert!(evaluate_siteverify_response(&ok, Some("send_email_code"), &[]).is_err());
        assert!(evaluate_siteverify_response(&ok, Some("register"), &["other.example".into()]).is_err());
    }

    #[test]
    fn email_login_token_roundtrip_and_tamper_rejection() {
        let code_hash = hash_email_code("sec", "login", "u@qq.com", "654321");
        let token = create_email_login_token("sec", "u@qq.com", &code_hash, 2_000);
        let claims = verify_email_login_token("sec", &token, 1_500).unwrap();
        assert_eq!(claims.e, "u@qq.com");
        assert_eq!(claims.h, code_hash);
        assert_eq!(claims.exp, 2_000);

        assert!(verify_email_login_token("wrong-sec", &token, 1_500).is_err());
        assert!(verify_email_login_token("sec", &token, 2_001).is_err());

        let (payload, sig) = token.split_once('.').unwrap();
        let mut tampered_sig = sig.as_bytes().to_vec();
        tampered_sig[0] = if tampered_sig[0] == b'A' { b'B' } else { b'A' };
        let bad_sig_tok = format!("{payload}.{}", String::from_utf8(tampered_sig).unwrap());
        assert!(verify_email_login_token("sec", &bad_sig_tok, 1_500).is_err());

        let forged_payload = URL_SAFE_NO_PAD.encode(
            serde_json::to_vec(&EmailLoginTokenClaims {
                e: "other@qq.com".to_string(),
                h: code_hash,
                exp: 2_000,
            })
            .unwrap(),
        );
        let bad_payload_tok = format!("{forged_payload}.{sig}");
        assert!(verify_email_login_token("sec", &bad_payload_tok, 1_500).is_err());
    }

    #[test]
    fn resolves_portal_base_url_with_host_injection_protection() {
        let mut headers = HeaderMap::new();
        headers.insert(axum::http::header::HOST, "evil.example".parse().unwrap());
        headers.insert(
            axum::http::header::ORIGIN,
            "https://phish.example".parse().unwrap(),
        );
        // Configured public_portal_url always wins
        assert_eq!(
            resolve_portal_base_url(&headers, "https://portal.example.com/", &[]),
            Some("https://portal.example.com".to_string())
        );

        // Forged Origin mismatched with Host is ignored; falls back to Host
        assert_eq!(
            resolve_portal_base_url(&headers, "", &[]),
            Some("https://evil.example".to_string())
        );

        // expected_hostnames blocks unlisted hosts
        assert_eq!(
            resolve_portal_base_url(&headers, "", &["portal.example.com".to_string()]),
            None
        );

        // Matching Origin is accepted
        let mut matching = HeaderMap::new();
        matching.insert(
            axum::http::header::HOST,
            "portal.example.com".parse().unwrap(),
        );
        matching.insert(
            axum::http::header::ORIGIN,
            "https://portal.example.com".parse().unwrap(),
        );
        assert_eq!(
            resolve_portal_base_url(&matching, "", &["portal.example.com".to_string()]),
            Some("https://portal.example.com".to_string())
        );

        // X-Forwarded-Proto + X-Forwarded-Host works
        let mut forwarded = HeaderMap::new();
        forwarded.insert("x-forwarded-host", "app.example.com:8443".parse().unwrap());
        forwarded.insert("x-forwarded-proto", "https".parse().unwrap());
        assert_eq!(
            resolve_portal_base_url(&forwarded, "", &["app.example.com".to_string()]),
            Some("https://app.example.com:8443".to_string())
        );
    }

    #[test]
    fn builds_login_email_with_direct_login_button_and_code() {
        let url = "https://portal.example.com/?email_login=tok123%2Babc";
        let (subject, text, html) =
            build_verification_bodies("Sirius <Test>", "login", "123456", 10, Some(url));
        assert!(subject.contains("Sirius <Test>"));
        assert!(text.contains(url));
        assert!(text.contains("123456"));
        assert!(html.contains("Sirius &lt;Test&gt;"));
        assert!(html.contains("href=\"https://portal.example.com/?email_login=tok123%2Babc\""));
        assert!(html.contains("点击直接登录 / Sign In Now"));
        assert!(html.contains("123456"));

        let (_, reg_text, reg_html) =
            build_verification_bodies("Sirius", "register", "654321", 10, Some(url));
        assert!(!reg_text.contains(url));
        assert!(!reg_html.contains("点击直接登录"));
        assert!(reg_html.contains("654321"));
    }
}
