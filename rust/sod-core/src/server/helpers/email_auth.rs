use crate::config::{EmailVerificationConfig, TurnstileConfig};
use anyhow::{Context, Result};
use lettre::message::{header::ContentType, Mailbox, MultiPart, SinglePart};
use lettre::transport::smtp::authentication::Credentials;
use lettre::{AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor};
use rand::rngs::OsRng;
use rand::Rng;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::time::Duration;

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
) -> (String, String, String) {
    let title = if site_title.trim().is_empty() {
        "Sirius"
    } else {
        site_title.trim()
    };
    let (zh_label, en_label) = purpose_label(purpose);
    let subject = format!("[{title}] {zh_label}验证码 / {en_label} Code");
    let text_body = if purpose == "test" {
        format!(
            "{title} 测试邮件\n\n您的测试验证码为：{code}\n如果您收到此邮件，说明服务端发信配置工作正常。"
        )
    } else {
        format!(
            "{title} - {zh_label} ({en_label})\n\n您的验证码为：{code}\n验证码有效期 {ttl_minutes} 分钟，请勿泄露给他人。如非本人操作请忽略本邮件。"
        )
    };
    let html_body = if purpose == "test" {
        format!(
            "<div style=\"font-family:sans-serif;max-width:480px;margin:0 auto;padding:24px;border:1px solid #e5e7eb;border-radius:12px;\">\
            <h2 style=\"margin:0 0 12px;\">{title} · {zh_label}</h2>\
            <p>您的测试验证码为：</p>\
            <div style=\"font-size:28px;font-weight:700;letter-spacing:6px;padding:14px 20px;background:#f3f4f6;border-radius:8px;text-align:center;\">{code}</div>\
            <p style=\"color:#6b7280;font-size:13px;margin-top:16px;\">如果您收到此邮件，说明当前发信配置正常工作。</p>\
            </div>"
        )
    } else {
        format!(
            "<div style=\"font-family:sans-serif;max-width:480px;margin:0 auto;padding:24px;border:1px solid #e5e7eb;border-radius:12px;\">\
            <h2 style=\"margin:0 0 12px;\">{title} · {zh_label}</h2>\
            <p>您好，您正在进行<strong>{zh_label}</strong>（{en_label}），验证码为：</p>\
            <div style=\"font-size:28px;font-weight:700;letter-spacing:6px;padding:14px 20px;background:#f3f4f6;border-radius:8px;text-align:center;\">{code}</div>\
            <p style=\"color:#6b7280;font-size:13px;margin-top:16px;\">验证码 {ttl_minutes} 分钟内有效，请勿泄露给他人。如非本人操作，请忽略此邮件。</p>\
            </div>"
        )
    };
    (subject, text_body, html_body)
}

pub async fn send_verification_email(
    cfg: &EmailVerificationConfig,
    to_email: &str,
    purpose: &str,
    code: &str,
    site_title: &str,
) -> Result<()> {
    let ttl_minutes = (cfg.code_ttl_seconds.max(60) + 59) / 60;
    let (subject, text_body, html_body) =
        build_verification_bodies(site_title, purpose, code, ttl_minutes);
    send_email_payload(cfg, to_email, &subject, &text_body, &html_body, purpose, code).await
}

pub async fn send_test_email(
    cfg: &EmailVerificationConfig,
    to_email: &str,
    site_title: &str,
) -> Result<()> {
    let code = generate_6digit_code();
    let (subject, text_body, html_body) = build_verification_bodies(site_title, "test", &code, 10);
    send_email_payload(cfg, to_email, &subject, &text_body, &html_body, "test", &code).await
}

async fn send_email_payload(
    cfg: &EmailVerificationConfig,
    to_email: &str,
    subject: &str,
    text_body: &str,
    html_body: &str,
    purpose: &str,
    code: &str,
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
            let mut req = client.post(endpoint).json(&serde_json::json!({
                "from": { "address": from_email, "name": cfg.from_name.trim() },
                "to": to_email,
                "subject": subject,
                "text": text_body,
                "html": html_body,
                "purpose": purpose,
                "code": code,
            }));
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
}
