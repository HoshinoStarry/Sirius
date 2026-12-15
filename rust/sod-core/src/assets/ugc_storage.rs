use crate::config::{AppConfig, UgcStorageConfig};
use anyhow::Result;
use std::path::Path;
use std::time::Duration;

fn sanitize_ugc_key(raw: &str) -> Option<String> {
    let mut parts = Vec::new();
    for seg in raw.split('/') {
        let s = seg.trim();
        if s.is_empty() {
            continue;
        }
        if s == "." || s == ".." || s.contains('\\') || s.contains('\0') {
            return None;
        }
        parts.push(s);
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join("/"))
    }
}

fn encode_key_segments(key: &str) -> String {
    key.split('/')
        .map(|seg| {
            let mut out = String::with_capacity(seg.len());
            for &b in seg.as_bytes() {
                if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
                    out.push(b as char);
                } else {
                    out.push_str(&format!("%{b:02X}"));
                }
            }
            out
        })
        .collect::<Vec<_>>()
        .join("/")
}

pub fn build_ugc_manage_url(cfg: &UgcStorageConfig, key: &str) -> Option<String> {
    let clean = sanitize_ugc_key(key)?;
    let base = cfg.endpoint.trim().trim_end_matches('/');
    if base.is_empty() {
        return None;
    }
    Some(format!("{base}/_ugc/{}", encode_key_segments(&clean)))
}

pub fn build_ugc_public_url(cfg: &UgcStorageConfig, key: &str) -> Option<String> {
    let clean = sanitize_ugc_key(key)?;
    let base = cfg.public_base_url.trim().trim_end_matches('/');
    if !base.is_empty() {
        return Some(format!("{base}/{}", encode_key_segments(&clean)));
    }
    let ep = cfg.endpoint.trim().trim_end_matches('/');
    if ep.is_empty() {
        return None;
    }
    Some(format!("{ep}/ugc/{}", encode_key_segments(&clean)))
}

pub fn relative_ugc_key(base_dir: &Path, target: &Path, category: &str) -> Option<String> {
    let rel = target.strip_prefix(base_dir).ok()?;
    let mut parts = vec![category.to_string()];
    for comp in rel.components() {
        match comp {
            std::path::Component::Normal(seg) => {
                let s = seg.to_str()?.trim();
                if s.is_empty() || s == "." || s == ".." {
                    return None;
                }
                parts.push(s.to_string());
            }
            _ => return None,
        }
    }
    if parts.len() <= 1 {
        None
    } else {
        Some(parts.join("/"))
    }
}

fn build_client(allow_insecure_tls: bool, timeout_secs: u64) -> Result<reqwest::Client> {
    Ok(reqwest::Client::builder()
        .user_agent("sod-server/1.0")
        .danger_accept_invalid_certs(allow_insecure_tls)
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(timeout_secs))
        .build()?)
}

pub async fn ugc_put_bytes(
    cfg: &UgcStorageConfig,
    key: &str,
    bytes: &[u8],
    content_type: Option<&str>,
) -> Result<()> {
    if !cfg.enabled {
        return Ok(());
    }
    let url = build_ugc_manage_url(cfg, key)
        .ok_or_else(|| anyhow::anyhow!("Invalid UGC key or empty endpoint"))?;
    let tok = cfg.auth_token.trim();
    if tok.is_empty() {
        anyhow::bail!("ugc_storage.auth_token is empty");
    }
    let client = build_client(cfg.allow_insecure_tls, 120)?;
    let mut req = client
        .put(&url)
        .bearer_auth(tok)
        .body(bytes.to_vec());
    if let Some(ct) = content_type {
        req = req.header(reqwest::header::CONTENT_TYPE, ct);
    }
    let resp = req.send().await?;
    if !resp.status().is_success() {
        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        anyhow::bail!("R2 UGC PUT {key} failed with {status}: {body}");
    }
    Ok(())
}

pub fn ugc_put_bytes_bg(
    cfg: UgcStorageConfig,
    key: String,
    bytes: Vec<u8>,
    content_type: Option<&'static str>,
) {
    if !cfg.enabled || cfg.endpoint.trim().is_empty() || cfg.auth_token.trim().is_empty() {
        return;
    }
    tokio::spawn(async move {
        if let Err(e) = ugc_put_bytes(&cfg, &key, &bytes, content_type).await {
            tracing::warn!("R2 UGC upload failed for {key}: {e}");
        }
    });
}

pub fn ugc_delete_bg(cfg: UgcStorageConfig, key: String) {
    if !cfg.enabled || cfg.endpoint.trim().is_empty() || cfg.auth_token.trim().is_empty() {
        return;
    }
    tokio::spawn(async move {
        let Some(url) = build_ugc_manage_url(&cfg, &key) else {
            return;
        };
        let Ok(client) = build_client(cfg.allow_insecure_tls, 30) else {
            return;
        };
        match client
            .delete(&url)
            .bearer_auth(cfg.auth_token.trim())
            .send()
            .await
        {
            Ok(resp) if resp.status().is_success() => {}
            Ok(resp) => {
                tracing::warn!("R2 UGC DELETE {key} returned {}", resp.status());
            }
            Err(e) => {
                tracing::warn!("R2 UGC DELETE {key} failed: {e}");
            }
        }
    });
}

pub async fn ugc_get_bytes(cfg: &UgcStorageConfig, key: &str) -> Option<Vec<u8>> {
    if !cfg.enabled {
        return None;
    }
    let client = build_client(cfg.allow_insecure_tls, 60).ok()?;
    let tok = cfg.auth_token.trim();
    if !tok.is_empty() {
        if let Some(url) = build_ugc_manage_url(cfg, key) {
            if let Ok(resp) = client.get(&url).bearer_auth(tok).send().await {
                if resp.status().is_success() {
                    if let Ok(b) = resp.bytes().await {
                        return Some(b.to_vec());
                    }
                }
            }
        }
    }
    let pub_url = build_ugc_public_url(cfg, key)?;
    let resp = client.get(&pub_url).send().await.ok()?;
    if resp.status().is_success() {
        resp.bytes().await.ok().map(|b| b.to_vec())
    } else {
        None
    }
}

/// Reads a UGC asset from `local_path` first; on cache miss, falls back to Cloudflare R2
/// and populates `local_path` on a best-effort basis.
pub async fn ugc_read_local_or_r2(
    cfg: &AppConfig,
    local_path: &Path,
    r2_key: &str,
) -> Option<Vec<u8>> {
    if let Ok(bytes) = tokio::fs::read(local_path).await {
        if !bytes.is_empty() {
            return Some(bytes);
        }
    }
    if !cfg.ugc_storage.enabled {
        return None;
    }
    let bytes = ugc_get_bytes(&cfg.ugc_storage, r2_key).await?;
    if !bytes.is_empty() {
        if let Some(parent) = local_path.parent() {
            let _ = tokio::fs::create_dir_all(parent).await;
        }
        let _ = tokio::fs::write(local_path, &bytes).await;
    }
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_and_build_urls() {
        let cfg = UgcStorageConfig {
            enabled: true,
            endpoint: "https://assets.sirius.hoshino.games/".to_string(),
            auth_token: "tok".to_string(),
            public_base_url: "https://assets.sirius.hoshino.games/ugc/".to_string(),
            allow_insecure_tls: false,
        };
        assert_eq!(
            build_ugc_manage_url(&cfg, "custom_charts/20001/1.enc").as_deref(),
            Some("https://assets.sirius.hoshino.games/_ugc/custom_charts/20001/1.enc")
        );
        assert_eq!(
            build_ugc_public_url(&cfg, "photos/u1_p2.png").as_deref(),
            Some("https://assets.sirius.hoshino.games/ugc/photos/u1_p2.png")
        );
        assert!(build_ugc_manage_url(&cfg, "../secret").is_none());
        assert!(build_ugc_manage_url(&cfg, "a\\b").is_none());
    }

    #[test]
    fn relative_ugc_key_strips_base() {
        let base = Path::new("/var/lib/server-of-dreams/custom_charts");
        let target = Path::new("/var/lib/server-of-dreams/custom_charts/criware/26/Music_20001.acb");
        assert_eq!(
            relative_ugc_key(base, target, "custom_charts").as_deref(),
            Some("custom_charts/criware/26/Music_20001.acb")
        );
        assert!(relative_ugc_key(base, Path::new("/etc/passwd"), "custom_charts").is_none());
    }
}
