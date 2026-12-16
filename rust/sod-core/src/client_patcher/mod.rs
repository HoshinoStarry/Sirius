pub mod apk_signer;
pub mod axml;
pub mod unity_assets;
pub mod zip_io;

use crate::config::AppConfig;
use crate::log_bus::LogBus;
use crate::vpn::lan_dns::detect_lan_ipv4;
use anyhow::{bail, Context, Result};
use apk_signer::ApkSigningKey;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value as JsonValue};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::sync::{Mutex, RwLock};
use zip_io::{AlignedZipWriter, ZipEntryInfo, ZipReader};

pub const PATCHER_VERSION: u32 = 1;
const XAPK_SPLIT_CHUNK_SIZE: usize = 1024 * 1024; // 1 MiB

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PatchFingerprint {
    pub source_filename: String,
    pub source_size: u64,
    pub source_mtime_secs: i64,
    pub target_api_url: String,
    pub target_support_url: String,
    pub patcher_version: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PatchArtifactMeta {
    pub platform: String,
    pub source_filename: String,
    pub output_filename: String,
    pub output_size: u64,
    pub sha256: String,
    pub client_version: String,
    pub api_url: String,
    pub support_url: String,
    pub patched_at: String,
    pub fingerprint: PatchFingerprint,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct PatchManifest {
    pub android: Option<PatchArtifactMeta>,
    pub ios: Option<PatchArtifactMeta>,
}

#[derive(Debug, Clone, Default)]
pub struct PlatformPatchRuntime {
    pub patching: bool,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct PatchRuntimeState {
    pub android: PlatformPatchRuntime,
    pub ios: PlatformPatchRuntime,
}

#[derive(Debug, Clone)]
pub struct DetectedSource {
    pub path: PathBuf,
    pub filename: String,
    pub size: u64,
    pub mtime_secs: i64,
}

pub struct ClientPatcherManager {
    clients_dir: PathBuf,
    manifest: Arc<RwLock<PatchManifest>>,
    runtime: Arc<RwLock<PatchRuntimeState>>,
    android_lock: Arc<Mutex<()>>,
    ios_lock: Arc<Mutex<()>>,
}

impl ClientPatcherManager {
    pub fn new(data_dir: &Path) -> Self {
        let clients_dir = data_dir.join("clients");
        let manifest_path = clients_dir.join("patched").join("manifest.json");
        let manifest = if manifest_path.is_file() {
            std::fs::read_to_string(&manifest_path)
                .ok()
                .and_then(|s| serde_json::from_str::<PatchManifest>(&s).ok())
                .unwrap_or_default()
        } else {
            PatchManifest::default()
        };
        Self {
            clients_dir,
            manifest: Arc::new(RwLock::new(manifest)),
            runtime: Arc::new(RwLock::new(PatchRuntimeState::default())),
            android_lock: Arc::new(Mutex::new(())),
            ios_lock: Arc::new(Mutex::new(())),
        }
    }

    pub fn clients_dir(&self) -> &Path {
        &self.clients_dir
    }

    fn manifest_path(patched_dir: &Path) -> PathBuf {
        patched_dir.join("manifest.json")
    }

    async fn save_manifest(&self, patched_dir: &Path) -> Result<()> {
        std::fs::create_dir_all(patched_dir)?;
        let m = self.manifest.read().await.clone();
        let json_str = serde_json::to_string_pretty(&m)?;
        let tmp = patched_dir.join(".manifest.json.tmp");
        std::fs::write(&tmp, json_str)?;
        std::fs::rename(tmp, Self::manifest_path(patched_dir))?;
        Ok(())
    }

    pub fn resolve_target_urls(cfg: &AppConfig) -> (String, Option<String>) {
        let api_raw = if !cfg.client_patcher.api_endpoint_url.trim().is_empty() {
            cfg.client_patcher.api_endpoint_url.trim().to_string()
        } else if !cfg.public_api_url.trim().is_empty() {
            cfg.public_api_url.trim().to_string()
        } else if !cfg.player_portal.public_portal_url.trim().is_empty() {
            cfg.player_portal.public_portal_url.trim().to_string()
        } else {
            let ip = if !cfg.lan_ip_override.trim().is_empty() {
                cfg.lan_ip_override.trim().to_string()
            } else {
                detect_lan_ipv4().to_string()
            };
            let port = if cfg.lan_enabled {
                cfg.lan_https_port
            } else {
                cfg.https_port
            };
            if port == 443 {
                format!("https://{ip}")
            } else {
                format!("https://{ip}:{port}")
            }
        };
        let api = api_raw.trim_end_matches('/').to_string();

        let sup = if !cfg.client_patcher.support_url.trim().is_empty() {
            Some(
                cfg.client_patcher
                    .support_url
                    .trim()
                    .trim_end_matches('/')
                    .to_string(),
            )
        } else if !cfg.player_portal.public_portal_url.trim().is_empty() {
            Some(
                cfg.player_portal
                    .public_portal_url
                    .trim()
                    .trim_end_matches('/')
                    .to_string(),
            )
        } else {
            None
        };

        (api, sup)
    }

    pub fn detect_source(cfg: &AppConfig, platform: &str) -> Option<DetectedSource> {
        let originals_dir = cfg.clients_originals_dir();
        let explicit = match platform {
            "android" => cfg.client_patcher.android_source_file.trim(),
            "ios" => cfg.client_patcher.ios_source_file.trim(),
            _ => return None,
        };
        if !explicit.is_empty() {
            let p = Path::new(explicit);
            let candidate = if p.is_absolute() {
                p.to_path_buf()
            } else {
                originals_dir.join(p)
            };
            if candidate.is_file() {
                return detected_from_path(&candidate);
            }
        }

        let entries = std::fs::read_dir(&originals_dir).ok()?;
        let mut candidates: Vec<(i32, i64, PathBuf)> = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let Some(fname) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if fname.starts_with('.') {
                continue;
            }
            let lower = fname.to_ascii_lowercase();
            let prio = match platform {
                "android" if lower.ends_with(".xapk") => 2,
                "android" if lower.ends_with(".apk") => 1,
                "ios" if lower.ends_with(".ipa") => 2,
                _ => continue,
            };
            let mtime = entry
                .metadata()
                .ok()
                .and_then(|m| m.modified().ok())
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0);
            candidates.push((prio, mtime, path));
        }
        candidates.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));
        candidates.first().and_then(|c| detected_from_path(&c.2))
    }

    pub fn list_original_files(cfg: &AppConfig) -> Vec<JsonValue> {
        let dir = cfg.clients_originals_dir();
        let Ok(entries) = std::fs::read_dir(&dir) else {
            return Vec::new();
        };
        let mut list = Vec::new();
        for entry in entries.flatten() {
            let p = entry.path();
            if !p.is_file() {
                continue;
            }
            let Some(name) = p.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if name.starts_with('.') {
                continue;
            }
            let lower = name.to_ascii_lowercase();
            let kind = if lower.ends_with(".xapk") || lower.ends_with(".apk") {
                "android"
            } else if lower.ends_with(".ipa") {
                "ios"
            } else {
                continue;
            };
            if let Some(det) = detected_from_path(&p) {
                list.push(json!({
                    "filename": det.filename,
                    "platform": kind,
                    "size": det.size,
                    "mtime_secs": det.mtime_secs,
                }));
            }
        }
        list.sort_by(|a, b| {
            let ma = a.get("mtime_secs").and_then(|v| v.as_i64()).unwrap_or(0);
            let mb = b.get("mtime_secs").and_then(|v| v.as_i64()).unwrap_or(0);
            mb.cmp(&ma)
        });
        list
    }

    fn build_output_filename(cfg: &AppConfig, version: Option<&str>, ext: &str) -> String {
        let raw_prefix = cfg.client_patcher.download_filename_prefix.trim();
        let prefix: String = raw_prefix
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
            .collect();
        let prefix = if prefix.is_empty() {
            "Sirius".to_string()
        } else {
            prefix
        };
        if let Some(ver) = version.map(str::trim).filter(|v| !v.is_empty()) {
            let safe_ver: String = ver
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || *c == '.' || *c == '-' || *c == '_')
                .collect();
            if !safe_ver.is_empty() {
                return format!("{prefix}-{safe_ver}-patched.{ext}");
            }
        }
        format!("{prefix}-patched.{ext}")
    }

    pub fn spawn_auto_patch(
        self: &Arc<Self>,
        cfg_lock: Arc<RwLock<AppConfig>>,
        logs: LogBus,
        platform_filter: Option<&str>,
        force: bool,
    ) {
        let mgr = Arc::clone(self);
        let filter = platform_filter.map(str::to_string);
        tokio::spawn(async move {
            let cfg = cfg_lock.read().await.clone();
            if !cfg.client_patcher.enabled {
                return;
            }
            mgr.run_patch_sync(&cfg, &logs, filter.as_deref(), force)
                .await;
        });
    }

    pub async fn run_patch_sync(
        &self,
        cfg: &AppConfig,
        logs: &LogBus,
        platform_filter: Option<&str>,
        force: bool,
    ) {
        let do_android = matches!(platform_filter, None | Some("all") | Some("android"));
        let do_ios = matches!(platform_filter, None | Some("all") | Some("ios"));

        if do_android && do_ios {
            tokio::join!(
                self.patch_one_platform(cfg, logs, "android", force),
                self.patch_one_platform(cfg, logs, "ios", force),
            );
        } else if do_android {
            self.patch_one_platform(cfg, logs, "android", force).await;
        } else if do_ios {
            self.patch_one_platform(cfg, logs, "ios", force).await;
        }
    }

    async fn patch_one_platform(
        &self,
        cfg: &AppConfig,
        logs: &LogBus,
        platform: &str,
        force: bool,
    ) {
        let lock = if platform == "android" {
            self.android_lock.clone()
        } else {
            self.ios_lock.clone()
        };
        let _guard = lock.lock().await;

        let Some(source) = Self::detect_source(cfg, platform) else {
            return;
        };

        let (target_api, target_support) = Self::resolve_target_urls(cfg);
        let target_support_str = target_support.clone().unwrap_or_default();
        let wanted_fp = PatchFingerprint {
            source_filename: source.filename.clone(),
            source_size: source.size,
            source_mtime_secs: source.mtime_secs,
            target_api_url: target_api.clone(),
            target_support_url: target_support_str.clone(),
            patcher_version: PATCHER_VERSION,
        };

        let patched_dir = cfg.clients_patched_dir();
        if !force {
            let existing = {
                let m = self.manifest.read().await;
                if platform == "android" {
                    m.android.clone()
                } else {
                    m.ios.clone()
                }
            };
            if let Some(meta) = existing {
                if meta.fingerprint == wanted_fp
                    && patched_dir.join(&meta.output_filename).is_file()
                {
                    return;
                }
            }
        }

        {
            let mut rt = self.runtime.write().await;
            let pr = if platform == "android" {
                &mut rt.android
            } else {
                &mut rt.ios
            };
            pr.patching = true;
            pr.last_error = None;
        }

        logs.info(
            "client_patcher",
            format!(
                "开始自动 Patch {platform} 客户端 ({}) -> API: {target_api}",
                source.filename
            ),
        );

        let clients_dir = self.clients_dir.clone();
        let cfg_clone = cfg.clone();
        let src_clone = source.clone();
        let api_clone = target_api.clone();
        let sup_clone = target_support.clone();
        let plat_owned = platform.to_string();

        let result = tokio::task::spawn_blocking(move || -> Result<PatchArtifactMeta> {
            std::fs::create_dir_all(&patched_dir)?;
            let ext = if plat_owned == "android" { "apk" } else { "ipa" };
            let tmp_out = patched_dir.join(format!(".{plat_owned}_patching.{ext}.tmp"));
            let meta = if plat_owned == "android" {
                let key = ApkSigningKey::load_or_generate(&clients_dir)?;
                patch_android_package(
                    &src_clone.path,
                    &tmp_out,
                    &api_clone,
                    sup_clone.as_deref(),
                    &key,
                )?
            } else {
                patch_ios_package(&src_clone.path, &tmp_out, &api_clone, sup_clone.as_deref())?
            };

            let ver_opt = if meta.client_version.is_empty() {
                None
            } else {
                Some(meta.client_version.as_str())
            };
            let final_name = Self::build_output_filename(&cfg_clone, ver_opt, ext);
            let final_path = patched_dir.join(&final_name);

            // Clean up older patched files for this extension if name changed
            if let Ok(entries) = std::fs::read_dir(&patched_dir) {
                for e in entries.flatten() {
                    let p = e.path();
                    if p.is_file()
                        && p.extension().and_then(|s| s.to_str()) == Some(ext)
                        && p != final_path
                    {
                        let _ = std::fs::remove_file(&p);
                    }
                }
            }
            std::fs::rename(&tmp_out, &final_path)?;

            Ok(PatchArtifactMeta {
                output_filename: final_name,
                fingerprint: wanted_fp,
                ..meta
            })
        })
        .await;

        match result {
            Ok(Ok(meta)) => {
                {
                    let mut m = self.manifest.write().await;
                    if platform == "android" {
                        m.android = Some(meta.clone());
                    } else {
                        m.ios = Some(meta.clone());
                    }
                }
                let _ = self.save_manifest(&cfg.clients_patched_dir()).await;
                {
                    let mut rt = self.runtime.write().await;
                    let pr = if platform == "android" {
                        &mut rt.android
                    } else {
                        &mut rt.ios
                    };
                    pr.patching = false;
                    pr.last_error = None;
                }
                logs.info(
                    "client_patcher",
                    format!(
                        "{platform} 客户端 Patch 完成: {} ({} B, sha256={})",
                        meta.output_filename,
                        meta.output_size,
                        &meta.sha256[..12.min(meta.sha256.len())]
                    ),
                );
            }
            Ok(Err(e)) => {
                let err_msg = e.to_string();
                let mut rt = self.runtime.write().await;
                let pr = if platform == "android" {
                    &mut rt.android
                } else {
                    &mut rt.ios
                };
                pr.patching = false;
                pr.last_error = Some(err_msg.clone());
                logs.warn("client_patcher", format!("{platform} 客户端 Patch 失败: {err_msg}"));
            }
            Err(e) => {
                let err_msg = format!("task join error: {e}");
                let mut rt = self.runtime.write().await;
                let pr = if platform == "android" {
                    &mut rt.android
                } else {
                    &mut rt.ios
                };
                pr.patching = false;
                pr.last_error = Some(err_msg.clone());
                logs.warn("client_patcher", format!("{platform} 客户端 Patch 异常: {err_msg}"));
            }
        }
    }

    pub async fn delete_platform_package(&self, cfg: &AppConfig, platform: &str) -> Result<()> {
        let patched_dir = cfg.clients_patched_dir();
        if let Some(src) = Self::detect_source(cfg, platform) {
            let _ = std::fs::remove_file(src.path);
        }
        {
            let mut m = self.manifest.write().await;
            let meta_opt = if platform == "android" {
                m.android.take()
            } else {
                m.ios.take()
            };
            if let Some(meta) = meta_opt {
                let _ = std::fs::remove_file(patched_dir.join(&meta.output_filename));
            }
        }
        let _ = self.save_manifest(&patched_dir).await;
        {
            let mut rt = self.runtime.write().await;
            let pr = if platform == "android" {
                &mut rt.android
            } else {
                &mut rt.ios
            };
            pr.last_error = None;
        }
        Ok(())
    }

    pub async fn resolve_download_file(
        &self,
        cfg: &AppConfig,
        platform: &str,
    ) -> Option<(PathBuf, PatchArtifactMeta)> {
        if !cfg.client_patcher.enabled {
            return None;
        }
        let meta = {
            let m = self.manifest.read().await;
            match platform {
                "android" => m.android.clone(),
                "ios" => m.ios.clone(),
                _ => None,
            }
        }?;
        let path = cfg.clients_patched_dir().join(&meta.output_filename);
        if path.is_file() {
            Some((path, meta))
        } else {
            None
        }
    }

    pub async fn public_clients_json(&self, cfg: &AppConfig) -> JsonValue {
        let enabled = cfg.client_patcher.enabled;
        let (target_api, _) = Self::resolve_target_urls(cfg);
        let m = self.manifest.read().await.clone();
        let rt = self.runtime.read().await.clone();
        let patched_dir = cfg.clients_patched_dir();

        let build_item = |platform: &str,
                          meta_opt: Option<&PatchArtifactMeta>,
                          pr: &PlatformPatchRuntime| {
            let source = Self::detect_source(cfg, platform);
            if !enabled {
                return json!({ "status": "disabled", "ready": false });
            }
            if pr.patching {
                return json!({
                    "status": "patching",
                    "ready": false,
                    "api_url": target_api,
                });
            }
            if let Some(meta) = meta_opt {
                if patched_dir.join(&meta.output_filename).is_file() {
                    return json!({
                        "status": "ready",
                        "ready": true,
                        "filename": meta.output_filename,
                        "size": meta.output_size,
                        "sha256": meta.sha256,
                        "client_version": meta.client_version,
                        "api_url": meta.api_url,
                        "patched_at": meta.patched_at,
                        "download_url": format!("/_player/public/clients/{platform}"),
                    });
                }
            }
            if pr.last_error.is_some() {
                return json!({
                    "status": "error",
                    "ready": false,
                    "has_source": source.is_some(),
                });
            }
            json!({
                "status": if source.is_some() { "pending" } else { "missing" },
                "ready": false,
            })
        };

        json!({
            "ok": true,
            "enabled": enabled,
            "require_login_to_download": cfg.client_patcher.require_login_to_download,
            "api_url": target_api,
            "android": build_item("android", m.android.as_ref(), &rt.android),
            "ios": build_item("ios", m.ios.as_ref(), &rt.ios),
        })
    }

    pub async fn status_json(&self, cfg: &AppConfig) -> JsonValue {
        let (target_api, target_support) = Self::resolve_target_urls(cfg);
        let originals_dir = cfg.clients_originals_dir();
        let patched_dir = cfg.clients_patched_dir();
        let m = self.manifest.read().await.clone();
        let rt = self.runtime.read().await.clone();
        let signing_cert_sha256 = ApkSigningKey::load_or_generate(&self.clients_dir)
            .map(|k| k.cert_sha256)
            .unwrap_or_default();

        let build_admin_item = |platform: &str,
                                meta_opt: Option<&PatchArtifactMeta>,
                                pr: &PlatformPatchRuntime| {
            let source = Self::detect_source(cfg, platform);
            let ready = meta_opt
                .map(|meta| patched_dir.join(&meta.output_filename).is_file())
                .unwrap_or(false);
            let status = if !cfg.client_patcher.enabled {
                "disabled"
            } else if pr.patching {
                "patching"
            } else if ready {
                "ready"
            } else if pr.last_error.is_some() {
                "error"
            } else if source.is_some() {
                "pending"
            } else {
                "missing"
            };
            json!({
                "platform": platform,
                "status": status,
                "ready": ready,
                "patching": pr.patching,
                "last_error": pr.last_error,
                "source": source.as_ref().map(|s| json!({
                    "filename": s.filename,
                    "path": s.path.to_string_lossy(),
                    "size": s.size,
                    "mtime_secs": s.mtime_secs,
                })),
                "patched": meta_opt.filter(|_| ready),
                "download_url": if ready { Some(format!("/_player/public/clients/{platform}")) } else { None },
            })
        };

        json!({
            "ok": true,
            "enabled": cfg.client_patcher.enabled,
            "originals_dir": originals_dir.to_string_lossy(),
            "patched_dir": patched_dir.to_string_lossy(),
            "resolved_api_url": target_api,
            "resolved_support_url": target_support,
            "android_signing_cert_sha256": signing_cert_sha256,
            "config": cfg.client_patcher,
            "original_files": Self::list_original_files(cfg),
            "android": build_admin_item("android", m.android.as_ref(), &rt.android),
            "ios": build_admin_item("ios", m.ios.as_ref(), &rt.ios),
        })
    }
}

fn detected_from_path(path: &Path) -> Option<DetectedSource> {
    let md = std::fs::metadata(path).ok()?;
    let filename = path.file_name()?.to_str()?.to_string();
    let mtime_secs = md
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    Some(DetectedSource {
        path: path.to_path_buf(),
        filename,
        size: md.len(),
        mtime_secs,
    })
}

fn compute_file_sha256(path: &Path) -> Result<(u64, String)> {
    let mut f = File::open(path)?;
    let size = f.metadata()?.len();
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1024 * 1024];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok((size, hex::encode(hasher.finalize())))
}

fn is_apk_sig_or_meta_skip(name: &str) -> bool {
    if name == "stamp-cert-sha256" {
        return true;
    }
    if let Some(rest) = name.strip_prefix("META-INF/") {
        let upper = rest.to_ascii_uppercase();
        if upper == "MANIFEST.MF"
            || upper.ends_with(".SF")
            || upper.ends_with(".RSA")
            || upper.ends_with(".DSA")
            || upper.ends_with(".EC")
        {
            return true;
        }
    }
    false
}

fn stored_alignment_for_apk_entry(name: &str) -> usize {
    if name.ends_with(".so") {
        16384
    } else {
        4
    }
}

fn copy_unpatched_apk_entries<R: Read + std::io::Seek, W: std::io::Write + std::io::Seek>(
    zr: &mut ZipReader<R>,
    zw: &mut AlignedZipWriter<W>,
    written: &mut HashSet<String>,
    skip_manifest_and_sharedassets: bool,
) -> Result<()> {
    let entries = zr.entries().to_vec();
    for entry in entries {
        if entry.is_dir() || is_apk_sig_or_meta_skip(&entry.name) {
            continue;
        }
        if skip_manifest_and_sharedassets
            && (entry.name == "AndroidManifest.xml"
                || entry.name == "assets/bin/Data/sharedassets0.assets"
                || entry
                    .name
                    .starts_with("assets/bin/Data/sharedassets0.assets.split"))
        {
            continue;
        }
        if !written.insert(entry.name.clone()) {
            continue;
        }
        let raw = zr.read_raw_compressed(&entry)?;
        let align = stored_alignment_for_apk_entry(&entry.name);
        zw.write_raw_entry(
            &entry.name,
            entry.flags,
            entry.compression_method,
            entry.crc32,
            entry.uncompressed_size,
            &raw,
            entry.dos_time,
            entry.dos_date,
            entry.external_attrs,
            align,
        )?;
    }
    Ok(())
}

fn patch_sharedassets_in_apk<R: Read + std::io::Seek, W: std::io::Write + std::io::Seek>(
    zr: &mut ZipReader<R>,
    zw: &mut AlignedZipWriter<W>,
    written: &mut HashSet<String>,
    api_url: &str,
    support_url: Option<&str>,
) -> Result<Option<String>> {
    if let Some(single) = zr.find_entry("assets/bin/Data/sharedassets0.assets") {
        let raw_bytes = zr.read_decompressed(&single)?;
        let (patched, ver) = unity_assets::patch_sharedassets0(&raw_bytes, api_url, support_url)?;
        written.insert(single.name.clone());
        if single.compression_method == 0 {
            zw.write_stored_entry(
                &single.name,
                &patched,
                single.dos_time,
                single.dos_date,
                single.external_attrs,
                4,
            )?;
        } else {
            zw.write_deflated_entry(
                &single.name,
                &patched,
                single.dos_time,
                single.dos_date,
                single.external_attrs,
            )?;
        }
        return Ok(ver);
    }

    let mut splits: Vec<(usize, ZipEntryInfo)> = zr
        .entries()
        .iter()
        .filter_map(|e| {
            let suffix = e
                .name
                .strip_prefix("assets/bin/Data/sharedassets0.assets.split")?;
            let idx = suffix.parse::<usize>().ok()?;
            Some((idx, e.clone()))
        })
        .collect();
    if splits.is_empty() {
        bail!("sharedassets0.assets not found in Android APK");
    }
    splits.sort_by_key(|(idx, _)| *idx);

    let template = splits[0].1.clone();
    let mut combined = Vec::new();
    for (_, entry) in &splits {
        let part = zr.read_decompressed(entry)?;
        combined.extend_from_slice(&part);
    }
    let (patched, ver) = unity_assets::patch_sharedassets0(&combined, api_url, support_url)?;

    for (chunk_idx, chunk) in patched.chunks(XAPK_SPLIT_CHUNK_SIZE).enumerate() {
        let name = format!("assets/bin/Data/sharedassets0.assets.split{chunk_idx}");
        written.insert(name.clone());
        if template.compression_method == 0 {
            zw.write_stored_entry(
                &name,
                chunk,
                template.dos_time,
                template.dos_date,
                template.external_attrs,
                4,
            )?;
        } else {
            zw.write_deflated_entry(
                &name,
                chunk,
                template.dos_time,
                template.dos_date,
                template.external_attrs,
            )?;
        }
    }
    Ok(ver)
}

pub fn patch_android_package(
    source_path: &Path,
    output_path: &Path,
    api_url: &str,
    support_url: Option<&str>,
    signing_key: &ApkSigningKey,
) -> Result<PatchArtifactMeta> {
    if let Some(parent) = output_path.parent() {
        std::fs::create_dir_all(parent)?;
    }

    let src_file = File::open(source_path)
        .with_context(|| format!("failed to open Android source {}", source_path.display()))?;
    let src_md = src_file.metadata()?;
    let src_filename = source_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("android.xapk")
        .to_string();
    let src_mtime = src_md
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);

    let mut outer_zr = ZipReader::new(src_file)?;
    let has_manifest_json = outer_zr.find_entry("manifest.json").is_some();
    let inner_apks: Vec<ZipEntryInfo> = outer_zr
        .entries()
        .iter()
        .filter(|e| !e.is_dir() && e.name.to_ascii_lowercase().ends_with(".apk"))
        .cloned()
        .collect();
    let is_xapk = has_manifest_json || !inner_apks.is_empty();

    let out_file = File::options()
        .create(true)
        .read(true)
        .write(true)
        .truncate(true)
        .open(output_path)?;
    let mut zw = AlignedZipWriter::new(out_file)?;
    let mut written: HashSet<String> = HashSet::new();
    let detected_version: Option<String>;

    if is_xapk {
        let mut manifest_version: Option<String> = None;
        let mut base_apk_name: Option<String> = None;
        let mut split_apk_names: Vec<String> = Vec::new();

        if let Some(mj_entry) = outer_zr.find_entry("manifest.json") {
            let mj_bytes = outer_zr.read_decompressed(&mj_entry)?;
            if let Ok(v) = serde_json::from_slice::<JsonValue>(&mj_bytes) {
                manifest_version = v
                    .get("version_name")
                    .and_then(|x| x.as_str())
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty());
                if let Some(arr) = v.get("split_apks").and_then(|x| x.as_array()) {
                    for item in arr {
                        let Some(file) = item.get("file").and_then(|x| x.as_str()) else {
                            continue;
                        };
                        let id = item.get("id").and_then(|x| x.as_str()).unwrap_or("");
                        if id == "base" || base_apk_name.is_none() && !file.starts_with("config.") && !file.contains("AssetPack") {
                            base_apk_name = Some(file.to_string());
                        } else {
                            split_apk_names.push(file.to_string());
                        }
                    }
                }
            }
        }

        if base_apk_name.is_none() {
            base_apk_name = inner_apks
                .iter()
                .find(|e| e.name == "com.kms.worlddaistar.apk")
                .or_else(|| {
                    inner_apks
                        .iter()
                        .find(|e| !e.name.starts_with("config.") && !e.name.contains("AssetPack"))
                })
                .map(|e| e.name.clone());
        }
        let base_name = base_apk_name.context("base APK not found inside XAPK")?;
        if split_apk_names.is_empty() {
            split_apk_names = inner_apks
                .iter()
                .filter(|e| e.name != base_name)
                .map(|e| e.name.clone())
                .collect();
        }

        // 1. Base APK
        let base_entry = outer_zr
            .find_entry(&base_name)
            .with_context(|| format!("base APK {base_name} missing from XAPK"))?;
        let base_bytes = outer_zr.read_decompressed(&base_entry)?;
        let mut base_zr = ZipReader::from_bytes(&base_bytes)?;

        // Patched AndroidManifest.xml (strip split requirements)
        let am_entry = base_zr
            .find_entry("AndroidManifest.xml")
            .context("AndroidManifest.xml missing in base APK")?;
        let am_raw = base_zr.read_decompressed(&am_entry)?;
        let am_patched = axml::strip_split_requirements(&am_raw)?;
        written.insert("AndroidManifest.xml".to_string());
        zw.write_deflated_entry(
            "AndroidManifest.xml",
            &am_patched,
            am_entry.dos_time,
            am_entry.dos_date,
            am_entry.external_attrs,
        )?;

        // Patched sharedassets0.assets(.split*)
        let ver_from_assets =
            patch_sharedassets_in_apk(&mut base_zr, &mut zw, &mut written, api_url, support_url)?;
        detected_version = ver_from_assets.or(manifest_version);

        // Remaining base APK entries
        copy_unpatched_apk_entries(&mut base_zr, &mut zw, &mut written, true)?;
        drop(base_zr);
        drop(base_bytes);

        // 2. Merge split APKs (UnityDataAssetPack.apk, config.arm64_v8a.apk, ...)
        for split_name in split_apk_names {
            let Some(split_entry) = outer_zr.find_entry(&split_name) else {
                continue;
            };
            let split_bytes = outer_zr.read_decompressed(&split_entry)?;
            let mut split_zr = ZipReader::from_bytes(&split_bytes)?;
            // Skip AndroidManifest.xml and signatures from split APKs
            copy_unpatched_apk_entries(&mut split_zr, &mut zw, &mut written, true)?;
        }
    } else {
        // Standalone APK
        let am_entry = outer_zr
            .find_entry("AndroidManifest.xml")
            .context("AndroidManifest.xml missing in APK")?;
        let am_raw = outer_zr.read_decompressed(&am_entry)?;
        let am_patched = axml::strip_split_requirements(&am_raw)?;
        written.insert("AndroidManifest.xml".to_string());
        zw.write_deflated_entry(
            "AndroidManifest.xml",
            &am_patched,
            am_entry.dos_time,
            am_entry.dos_date,
            am_entry.external_attrs,
        )?;
        detected_version =
            patch_sharedassets_in_apk(&mut outer_zr, &mut zw, &mut written, api_url, support_url)?;
        copy_unpatched_apk_entries(&mut outer_zr, &mut zw, &mut written, true)?;
    }

    let (mut signed_file, sec1_end, cd_bytes, eocd_bytes) = zw.finish_for_apk_signing()?;
    apk_signer::sign_apk_v2(&mut signed_file, sec1_end, &cd_bytes, &eocd_bytes, signing_key)?;
    drop(signed_file);

    let (output_size, sha256) = compute_file_sha256(output_path)?;
    let clean_api = api_url.trim().trim_end_matches('/').to_string();
    let clean_sup = support_url
        .map(|s| s.trim().trim_end_matches('/').to_string())
        .unwrap_or_default();

    Ok(PatchArtifactMeta {
        platform: "android".to_string(),
        source_filename: src_filename.clone(),
        output_filename: output_path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("Sirius-patched.apk")
            .to_string(),
        output_size,
        sha256,
        client_version: detected_version.unwrap_or_default(),
        api_url: clean_api.clone(),
        support_url: clean_sup.clone(),
        patched_at: chrono::Utc::now().to_rfc3339(),
        fingerprint: PatchFingerprint {
            source_filename: src_filename,
            source_size: src_md.len(),
            source_mtime_secs: src_mtime,
            target_api_url: clean_api,
            target_support_url: clean_sup,
            patcher_version: PATCHER_VERSION,
        },
    })
}

fn inject_ios_ats_allow_arbitrary_loads(plist_bytes: &[u8]) -> Option<Vec<u8>> {
    let text = std::str::from_utf8(plist_bytes).ok()?;
    if !text.contains("<plist") || text.contains("NSAppTransportSecurity") {
        return None;
    }
    let idx = text.rfind("</dict>")?;
    let snippet = "\t<key>NSAppTransportSecurity</key>\n\t<dict>\n\t\t<key>NSAllowsArbitraryLoads</key>\n\t\t<true/>\n\t</dict>\n";
    let mut out = String::with_capacity(text.len() + snippet.len());
    out.push_str(&text[..idx]);
    out.push_str(snippet);
    out.push_str(&text[idx..]);
    Some(out.into_bytes())
}

fn extract_plist_string_value(plist_text: &str, key: &str) -> Option<String> {
    let marker = format!("<key>{key}</key>");
    let pos = plist_text.find(&marker)?;
    let after = &plist_text[pos + marker.len()..];
    let s_start = after.find("<string>")? + "<string>".len();
    let rest = &after[s_start..];
    let s_end = rest.find("</string>")?;
    Some(rest[..s_end].trim().to_string())
}

pub fn patch_ios_package(
    source_path: &Path,
    output_path: &Path,
    api_url: &str,
    support_url: Option<&str>,
) -> Result<PatchArtifactMeta> {
    if let Some(parent) = output_path.parent() {
        std::fs::create_dir_all(parent)?;
    }

    let src_file = File::open(source_path)
        .with_context(|| format!("failed to open iOS source {}", source_path.display()))?;
    let src_md = src_file.metadata()?;
    let src_filename = source_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("ios.ipa")
        .to_string();
    let src_mtime = src_md
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);

    let mut zr = ZipReader::new(src_file)?;
    let sa0_entry = zr
        .entries()
        .iter()
        .find(|e| e.name.starts_with("Payload/") && e.name.ends_with(".app/Data/sharedassets0.assets"))
        .cloned()
        .context("Payload/<App>.app/Data/sharedassets0.assets not found in IPA")?;

    let app_prefix = sa0_entry
        .name
        .strip_suffix("Data/sharedassets0.assets")
        .context("unexpected sharedassets0.assets path")?
        .to_string();
    let plist_name = format!("{app_prefix}Info.plist");
    let sc_info_prefix = format!("{app_prefix}SC_Info/");
    let root_codesig_prefix = format!("{app_prefix}_CodeSignature/");

    let sa0_raw = zr.read_decompressed(&sa0_entry)?;
    let (sa0_patched, mut detected_version) =
        unity_assets::patch_sharedassets0(&sa0_raw, api_url, support_url)?;

    let mut patched_plist: Option<(ZipEntryInfo, Vec<u8>)> = None;
    if let Some(plist_entry) = zr.find_entry(&plist_name) {
        if let Ok(plist_raw) = zr.read_decompressed(&plist_entry) {
            if detected_version.is_none() {
                if let Ok(txt) = std::str::from_utf8(&plist_raw) {
                    detected_version = extract_plist_string_value(txt, "CFBundleShortVersionString");
                }
            }
            if api_url.trim().starts_with("http://") {
                if let Some(modified) = inject_ios_ats_allow_arbitrary_loads(&plist_raw) {
                    patched_plist = Some((plist_entry, modified));
                }
            }
        }
    }

    let out_file = File::options()
        .create(true)
        .read(true)
        .write(true)
        .truncate(true)
        .open(output_path)?;
    let mut zw = AlignedZipWriter::new(out_file)?;

    let entries = zr.entries().to_vec();
    for entry in entries {
        if entry.name.starts_with(&sc_info_prefix) || entry.name.starts_with(&root_codesig_prefix) {
            continue;
        }
        if entry.name == sa0_entry.name {
            if entry.compression_method == 0 {
                zw.write_stored_entry(
                    &entry.name,
                    &sa0_patched,
                    entry.dos_time,
                    entry.dos_date,
                    entry.external_attrs,
                    1,
                )?;
            } else {
                zw.write_deflated_entry(
                    &entry.name,
                    &sa0_patched,
                    entry.dos_time,
                    entry.dos_date,
                    entry.external_attrs,
                )?;
            }
            continue;
        }
        if let Some((ref pe, ref pbytes)) = patched_plist {
            if entry.name == pe.name {
                zw.write_deflated_entry(
                    &entry.name,
                    pbytes,
                    entry.dos_time,
                    entry.dos_date,
                    entry.external_attrs,
                )?;
                continue;
            }
        }

        let raw = zr.read_raw_compressed(&entry)?;
        zw.write_raw_entry(
            &entry.name,
            entry.flags,
            entry.compression_method,
            entry.crc32,
            entry.uncompressed_size,
            &raw,
            entry.dos_time,
            entry.dos_date,
            entry.external_attrs,
            1,
        )?;
    }

    let out_f = zw.finish()?;
    drop(out_f);

    let (output_size, sha256) = compute_file_sha256(output_path)?;
    let clean_api = api_url.trim().trim_end_matches('/').to_string();
    let clean_sup = support_url
        .map(|s| s.trim().trim_end_matches('/').to_string())
        .unwrap_or_default();

    Ok(PatchArtifactMeta {
        platform: "ios".to_string(),
        source_filename: src_filename.clone(),
        output_filename: output_path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("Sirius-patched.ipa")
            .to_string(),
        output_size,
        sha256,
        client_version: detected_version.unwrap_or_default(),
        api_url: clean_api.clone(),
        support_url: clean_sup.clone(),
        patched_at: chrono::Utc::now().to_rfc3339(),
        fingerprint: PatchFingerprint {
            source_filename: src_filename,
            source_size: src_md.len(),
            source_mtime_secs: src_mtime,
            target_api_url: clean_api,
            target_support_url: clean_sup,
            patcher_version: PATCHER_VERSION,
        },
    })
}
