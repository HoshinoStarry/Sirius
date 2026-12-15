use crate::config::{AppConfig, S3AssetConfig, WebDavAssetConfig};
use anyhow::Result;
use base64::{engine::general_purpose::STANDARD as B64_STD, Engine as _};
use chrono::{DateTime, Utc};
use hmac::{Hmac, Mac};
use serde_json::{json, Value as JsonValue};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

type HmacSha256 = Hmac<Sha256>;

const EMPTY_SHA256: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

fn sanitize_rel_parts(rel_parts: &[&str]) -> Option<Vec<String>> {
    let mut out = Vec::new();
    for raw in rel_parts {
        for seg in raw.split('/') {
            let s = seg.trim();
            if s.is_empty() {
                continue;
            }
            if s == "." || s == ".." || s.contains('\\') || s.contains('\0') {
                return None;
            }
            out.push(s.to_string());
        }
    }
    if out.is_empty() {
        return None;
    }
    Some(out)
}

fn aws_encode_component(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for &b in input.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn join_prefix_and_parts(prefix: &str, parts: &[String]) -> Vec<String> {
    let mut all = Vec::new();
    for seg in prefix.split('/') {
        let s = seg.trim();
        if !s.is_empty() && s != "." && s != ".." {
            all.push(s.to_string());
        }
    }
    all.extend_from_slice(parts);
    all
}

fn build_http_client(allow_insecure_tls: bool, timeout_secs: u64) -> Result<reqwest::Client> {
    Ok(reqwest::Client::builder()
        .danger_accept_invalid_certs(allow_insecure_tls)
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(timeout_secs))
        .build()?)
}

fn parse_scheme_host_path(raw_url: &str) -> Result<(String, String, String)> {
    let trimmed = raw_url.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        anyhow::bail!("URL is empty");
    }
    let (scheme, rest) = if let Some(r) = trimmed.strip_prefix("https://") {
        ("https".to_string(), r)
    } else if let Some(r) = trimmed.strip_prefix("http://") {
        ("http".to_string(), r)
    } else {
        ("https".to_string(), trimmed)
    };
    let (authority, path) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, ""),
    };
    if authority.is_empty() {
        anyhow::bail!("URL missing host");
    }
    Ok((scheme, authority.to_string(), path.to_string()))
}

pub fn build_s3_object_url(cfg: &S3AssetConfig, rel_parts: &[&str]) -> Result<String> {
    let parts = sanitize_rel_parts(rel_parts).ok_or_else(|| anyhow::anyhow!("Invalid relative path"))?;
    let key_parts = join_prefix_and_parts(&cfg.prefix, &parts);
    let encoded_key = key_parts
        .iter()
        .map(|s| aws_encode_component(s))
        .collect::<Vec<_>>()
        .join("/");

    if !cfg.public_base_url.trim().is_empty() {
        let base = cfg.public_base_url.trim().trim_end_matches('/');
        return Ok(format!("{base}/{encoded_key}"));
    }

    let bucket = cfg.bucket.trim().trim_matches('/');
    if bucket.is_empty() {
        anyhow::bail!("S3 bucket is empty");
    }
    let (scheme, host, base_path) = parse_scheme_host_path(&cfg.endpoint)?;
    let bp = base_path.trim_end_matches('/');
    if cfg.path_style {
        if bp.is_empty() {
            Ok(format!("{scheme}://{host}/{bucket}/{encoded_key}"))
        } else {
            Ok(format!("{scheme}://{host}{bp}/{bucket}/{encoded_key}"))
        }
    } else if bp.is_empty() {
        Ok(format!("{scheme}://{bucket}.{host}/{encoded_key}"))
    } else {
        Ok(format!("{scheme}://{bucket}.{host}{bp}/{encoded_key}"))
    }
}

fn build_s3_bucket_root_url(cfg: &S3AssetConfig) -> Result<String> {
    let bucket = cfg.bucket.trim().trim_matches('/');
    if bucket.is_empty() {
        anyhow::bail!("S3 bucket is empty");
    }
    let (scheme, host, base_path) = parse_scheme_host_path(&cfg.endpoint)?;
    let bp = base_path.trim_end_matches('/');
    if cfg.path_style {
        if bp.is_empty() {
            Ok(format!("{scheme}://{host}/{bucket}"))
        } else {
            Ok(format!("{scheme}://{host}{bp}/{bucket}"))
        }
    } else if bp.is_empty() {
        Ok(format!("{scheme}://{bucket}.{host}/"))
    } else {
        Ok(format!("{scheme}://{bucket}.{host}{bp}/"))
    }
}

fn hmac_sha256(key: &[u8], data: &[u8]) -> Vec<u8> {
    let mut mac = HmacSha256::new_from_slice(key).expect("HMAC can take key of any size");
    mac.update(data);
    mac.finalize().into_bytes().to_vec()
}

fn canonical_query_string(raw_query: &str) -> String {
    let q = raw_query.trim_start_matches('?');
    if q.is_empty() {
        return String::new();
    }
    let mut pairs: Vec<(String, String)> = q
        .split('&')
        .filter(|s| !s.is_empty())
        .map(|pair| {
            if let Some((k, v)) = pair.split_once('=') {
                (aws_encode_component(k), aws_encode_component(v))
            } else {
                (aws_encode_component(pair), String::new())
            }
        })
        .collect();
    pairs.sort();
    pairs
        .into_iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("&")
}

pub fn sign_s3_request_headers(
    method: &str,
    url: &str,
    query: &str,
    access_key: &str,
    secret_key: &str,
    region: &str,
    now: DateTime<Utc>,
    payload_hash_hex: Option<&str>,
) -> Result<Vec<(String, String)>> {
    if access_key.trim().is_empty() || secret_key.trim().is_empty() {
        anyhow::bail!("S3 credentials are empty");
    }
    let (url_base, inline_q) = match url.split_once('?') {
        Some((b, q)) => (b, q),
        None => (url, ""),
    };
    let (_, host, path) = parse_scheme_host_path(url_base)?;
    let canonical_uri = if path.is_empty() {
        "/".to_string()
    } else {
        path
    };
    let effective_query = if query.trim().is_empty() {
        inline_q
    } else {
        query
    };
    let canonical_query = canonical_query_string(effective_query);
    let payload_hash = payload_hash_hex.unwrap_or(EMPTY_SHA256);

    let amz_date = now.format("%Y%m%dT%H%M%SZ").to_string();
    let date_stamp = now.format("%Y%m%d").to_string();
    let eff_region = if region.trim().is_empty() {
        "auto"
    } else {
        region.trim()
    };

    let canonical_headers = format!(
        "host:{host}\nx-amz-content-sha256:{payload_hash}\nx-amz-date:{amz_date}\n"
    );
    let signed_headers = "host;x-amz-content-sha256;x-amz-date";
    let canonical_request = format!(
        "{}\n{}\n{}\n{}\n{}\n{}",
        method.to_ascii_uppercase(),
        canonical_uri,
        canonical_query,
        canonical_headers,
        signed_headers,
        payload_hash
    );

    let canonical_hash = hex::encode(Sha256::digest(canonical_request.as_bytes()));
    let scope = format!("{date_stamp}/{eff_region}/s3/aws4_request");
    let string_to_sign = format!(
        "AWS4-HMAC-SHA256\n{amz_date}\n{scope}\n{canonical_hash}"
    );

    let k_date = hmac_sha256(format!("AWS4{secret_key}").as_bytes(), date_stamp.as_bytes());
    let k_region = hmac_sha256(&k_date, eff_region.as_bytes());
    let k_service = hmac_sha256(&k_region, b"s3");
    let k_signing = hmac_sha256(&k_service, b"aws4_request");
    let signature = hex::encode(hmac_sha256(&k_signing, string_to_sign.as_bytes()));

    let authorization = format!(
        "AWS4-HMAC-SHA256 Credential={access_key}/{scope}, SignedHeaders={signed_headers}, Signature={signature}"
    );

    Ok(vec![
        ("x-amz-date".to_string(), amz_date),
        ("x-amz-content-sha256".to_string(), payload_hash.to_string()),
        ("authorization".to_string(), authorization),
    ])
}

fn build_webdav_url(cfg: &WebDavAssetConfig, rel_parts: &[String]) -> Result<String> {
    let base = cfg.base_url.trim().trim_end_matches('/');
    if base.is_empty() {
        anyhow::bail!("WebDAV base_url is empty");
    }
    let full_parts = join_prefix_and_parts(&cfg.root_prefix, rel_parts);
    if full_parts.is_empty() {
        return Ok(base.to_string());
    }
    let encoded = full_parts
        .iter()
        .map(|s| urlencoding::encode(s).into_owned())
        .collect::<Vec<_>>()
        .join("/");
    Ok(format!("{base}/{encoded}"))
}

fn apply_webdav_auth(
    mut req: reqwest::RequestBuilder,
    cfg: &WebDavAssetConfig,
) -> reqwest::RequestBuilder {
    if !cfg.username.is_empty() || !cfg.password.is_empty() {
        let token = B64_STD.encode(format!("{}:{}", cfg.username, cfg.password));
        req = req.header("Authorization", format!("Basic {token}"));
    }
    req
}

pub fn build_webdav_redirect_url(cfg: &WebDavAssetConfig, rel_parts: &[&str]) -> Option<String> {
    if !cfg.enabled || !cfg.redirect_client || cfg.base_url.trim().is_empty() {
        return None;
    }
    let parts = sanitize_rel_parts(rel_parts)?;
    build_webdav_url(cfg, &parts).ok()
}

pub async fn fetch_webdav_asset(
    cfg: &WebDavAssetConfig,
    rel_parts: &[&str],
) -> Option<reqwest::Response> {
    if !cfg.enabled || cfg.base_url.trim().is_empty() {
        return None;
    }
    let parts = sanitize_rel_parts(rel_parts)?;
    let url = build_webdav_url(cfg, &parts).ok()?;
    let client = build_http_client(cfg.allow_insecure_tls, 60).ok()?;
    let req = apply_webdav_auth(client.get(&url), cfg);
    let resp = req.send().await.ok()?;
    if resp.status().is_success() {
        Some(resp)
    } else {
        None
    }
}

pub async fn fetch_s3_asset(
    cfg: &S3AssetConfig,
    rel_parts: &[&str],
) -> Option<reqwest::Response> {
    if !cfg.enabled {
        return None;
    }
    let url = build_s3_object_url(cfg, rel_parts).ok()?;
    let client = build_http_client(cfg.allow_insecure_tls, 60).ok()?;
    let mut req = client.get(&url);
    if cfg.public_base_url.trim().is_empty() {
        let headers = sign_s3_request_headers(
            "GET",
            &url,
            "",
            &cfg.access_key_id,
            &cfg.secret_access_key,
            &cfg.region,
            Utc::now(),
            None,
        )
        .ok()?;
        for (k, v) in headers {
            req = req.header(&k, &v);
        }
    }
    let resp = req.send().await.ok()?;
    if resp.status().is_success() {
        Some(resp)
    } else {
        None
    }
}

pub fn resolve_safe_local_path(base_dir: &str, rel_parts: &[&str]) -> Option<PathBuf> {
    let trimmed = base_dir.trim();
    if trimmed.is_empty() {
        return None;
    }
    let parts = sanitize_rel_parts(rel_parts)?;
    let mut path = PathBuf::from(trimmed);
    for seg in parts {
        path.push(seg);
    }
    Some(path)
}

pub async fn read_unpacked_bytes(cfg: &AppConfig, rel_parts: &[&str]) -> Option<Vec<u8>> {
    if let Some(local_path) = resolve_safe_local_path(&cfg.local_assets_dir, rel_parts) {
        if tokio::fs::metadata(&local_path)
            .await
            .map(|m| m.is_file())
            .unwrap_or(false)
        {
            if let Ok(bytes) = tokio::fs::read(&local_path).await {
                return Some(bytes);
            }
        }
    }

    if cfg.webdav_assets.enabled {
        if let Some(resp) = fetch_webdav_asset(&cfg.webdav_assets, rel_parts).await {
            if let Ok(bytes) = resp.bytes().await {
                return Some(bytes.to_vec());
            }
        }
    }

    if cfg.s3_assets.enabled {
        if let Some(resp) = fetch_s3_asset(&cfg.s3_assets, rel_parts).await {
            if let Ok(bytes) = resp.bytes().await {
                return Some(bytes.to_vec());
            }
        }
    }

    None
}

pub fn test_local_assets_dir(dir: &str) -> JsonValue {
    let trimmed = dir.trim();
    if trimmed.is_empty() {
        return json!({
            "ok": false,
            "error": "local_assets_dir is empty",
            "subdirs": []
        });
    }
    let path = Path::new(trimmed);
    if !path.is_dir() {
        return json!({
            "ok": false,
            "error": format!("Directory does not exist: {trimmed}"),
            "subdirs": []
        });
    }
    let entries = match std::fs::read_dir(path) {
        Ok(rd) => rd,
        Err(e) => {
            return json!({
                "ok": false,
                "error": format!("Failed to read directory: {e}"),
                "subdirs": []
            });
        }
    };
    let mut subdirs = Vec::new();
    let mut count = 0usize;
    for entry in entries.flatten() {
        count += 1;
        if entry.path().is_dir() {
            if let Some(name) = entry.file_name().to_str() {
                subdirs.push(name.to_string());
            }
        }
    }
    subdirs.sort();
    json!({
        "ok": true,
        "path": trimmed,
        "entry_count": count,
        "subdirs": subdirs
    })
}

pub async fn test_webdav_config(cfg: &WebDavAssetConfig) -> JsonValue {
    let t0 = Instant::now();
    if cfg.base_url.trim().is_empty() {
        return json!({
            "ok": false,
            "status": 0,
            "latency_ms": 0,
            "error": "WebDAV base_url is empty"
        });
    }
    let url = match build_webdav_url(cfg, &[]) {
        Ok(u) => u,
        Err(e) => {
            return json!({
                "ok": false,
                "status": 0,
                "latency_ms": 0,
                "error": e.to_string()
            });
        }
    };
    let client = match build_http_client(cfg.allow_insecure_tls, 15) {
        Ok(c) => c,
        Err(e) => {
            return json!({
                "ok": false,
                "status": 0,
                "latency_ms": t0.elapsed().as_millis(),
                "error": e.to_string()
            });
        }
    };

    let propfind = reqwest::Method::from_bytes(b"PROPFIND").unwrap_or(reqwest::Method::HEAD);
    let mut resp = apply_webdav_auth(client.request(propfind, &url).header("Depth", "0"), cfg)
        .send()
        .await;
    if let Ok(ref r) = resp {
        if r.status() == reqwest::StatusCode::METHOD_NOT_ALLOWED {
            resp = apply_webdav_auth(client.head(&url), cfg).send().await;
        }
    }
    let latency = t0.elapsed().as_millis() as u64;
    match resp {
        Ok(r) => {
            let st = r.status().as_u16();
            let ok = r.status().is_success() || st == 207;
            json!({
                "ok": ok,
                "status": st,
                "latency_ms": latency,
                "error": if ok { JsonValue::Null } else { json!(format!("HTTP {st}")) }
            })
        }
        Err(e) => json!({
            "ok": false,
            "status": 0,
            "latency_ms": latency,
            "error": e.to_string()
        }),
    }
}

pub async fn test_s3_config(cfg: &S3AssetConfig) -> JsonValue {
    let t0 = Instant::now();
    let client = match build_http_client(cfg.allow_insecure_tls, 15) {
        Ok(c) => c,
        Err(e) => {
            return json!({
                "ok": false,
                "status": 0,
                "latency_ms": 0,
                "error": e.to_string()
            });
        }
    };

    if !cfg.public_base_url.trim().is_empty() && cfg.access_key_id.trim().is_empty() {
        let base = cfg.public_base_url.trim().trim_end_matches('/');
        let res = client.head(base).send().await;
        let latency = t0.elapsed().as_millis() as u64;
        return match res {
            Ok(r) => {
                let st = r.status().as_u16();
                let ok = r.status().is_success();
                json!({
                    "ok": ok,
                    "status": st,
                    "latency_ms": latency,
                    "error": if ok { JsonValue::Null } else { json!(format!("HTTP {st}")) }
                })
            }
            Err(e) => json!({
                "ok": false,
                "status": 0,
                "latency_ms": latency,
                "error": e.to_string()
            }),
        };
    }

    let root_url = match build_s3_bucket_root_url(cfg) {
        Ok(u) => u,
        Err(e) => {
            return json!({
                "ok": false,
                "status": 0,
                "latency_ms": 0,
                "error": e.to_string()
            });
        }
    };
    let query = "list-type=2&max-keys=1";
    let headers = match sign_s3_request_headers(
        "GET",
        &root_url,
        query,
        &cfg.access_key_id,
        &cfg.secret_access_key,
        &cfg.region,
        Utc::now(),
        None,
    ) {
        Ok(h) => h,
        Err(e) => {
            return json!({
                "ok": false,
                "status": 0,
                "latency_ms": 0,
                "error": e.to_string()
            });
        }
    };
    let full_url = format!("{root_url}?{query}");
    let mut req = client.get(&full_url);
    for (k, v) in headers {
        req = req.header(&k, &v);
    }
    let res = req.send().await;
    let latency = t0.elapsed().as_millis() as u64;
    match res {
        Ok(r) => {
            let st = r.status().as_u16();
            let ok = r.status().is_success();
            json!({
                "ok": ok,
                "status": st,
                "latency_ms": latency,
                "error": if ok { JsonValue::Null } else { json!(format!("HTTP {st}")) }
            })
        }
        Err(e) => json!({
            "ok": false,
            "status": 0,
            "latency_ms": latency,
            "error": e.to_string()
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn sigv4_signing_produces_valid_aws4_format() {
        let now = Utc.with_ymd_and_hms(2026, 12, 11, 12, 0, 0).unwrap();
        let headers = sign_s3_request_headers(
            "GET",
            "https://example.r2.cloudflarestorage.com/sirius-assets/production/test.bin",
            "",
            "AKIAIOSFODNN7EXAMPLE",
            "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY",
            "auto",
            now,
            None,
        )
        .unwrap();

        let map: std::collections::HashMap<_, _> = headers.into_iter().collect();
        assert_eq!(map.get("x-amz-date").map(String::as_str), Some("20261211T120000Z"));
        assert_eq!(
            map.get("x-amz-content-sha256").map(String::as_str),
            Some(EMPTY_SHA256)
        );
        let auth = map.get("authorization").unwrap();
        assert!(auth.starts_with(
            "AWS4-HMAC-SHA256 Credential=AKIAIOSFODNN7EXAMPLE/20261211/auto/s3/aws4_request, SignedHeaders=host;x-amz-content-sha256;x-amz-date, Signature="
        ));
        let sig_hex = auth.rsplit("Signature=").next().unwrap();
        assert_eq!(sig_hex.len(), 64);
        assert!(sig_hex.chars().all(|c| c.is_ascii_hexdigit()));
    }

    #[test]
    fn build_s3_object_url_handles_path_style_and_virtual_host_and_traversal() {
        let mut cfg = S3AssetConfig {
            enabled: true,
            endpoint: "https://s3.example.com".to_string(),
            region: "us-east-1".to_string(),
            bucket: "my-bucket".to_string(),
            prefix: "assets/v1".to_string(),
            access_key_id: "k".to_string(),
            secret_access_key: "s".to_string(),
            path_style: true,
            public_base_url: String::new(),
            allow_insecure_tls: false,
        };
        assert_eq!(
            build_s3_object_url(&cfg, &["production", "2d-assets", "bg.png"]).unwrap(),
            "https://s3.example.com/my-bucket/assets/v1/production/2d-assets/bg.png"
        );
        cfg.path_style = false;
        assert_eq!(
            build_s3_object_url(&cfg, &["production", "bg.png"]).unwrap(),
            "https://my-bucket.s3.example.com/assets/v1/production/bg.png"
        );
        assert!(build_s3_object_url(&cfg, &["..", "etc", "passwd"]).is_err());
        assert!(resolve_safe_local_path("/opt/assets", &["..", "secret"]).is_none());
    }
}
