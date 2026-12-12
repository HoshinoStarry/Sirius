use crate::assets::catalog::CatalogService;
use crate::assets::masterdata::MasterDataStore;
use crate::assets::prebuilt;
use crate::assets::streamer::AssetStreamer;
use crate::assets::zip_parser::{parse_central_directory, parse_eocd};
use crate::config::AssetSourceConfig;
use crate::db::{AssetZipEntryRecord, Db};
use crate::log_bus::LogBus;
use anyhow::{bail, Context, Result};
use regex::Regex;
use reqwest::header::{AUTHORIZATION, RANGE, USER_AGENT};
use serde::{Deserialize, Serialize};
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use tokio::sync::{RwLock, Semaphore};

#[derive(Clone)]
pub struct PrebuildPipeline {
    pub catalog: CatalogService,
    pub masterdata: MasterDataStore,
    pub streamer: AssetStreamer,
    pub platforms: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SyncProgress {
    pub running: bool,
    pub total_zips: usize,
    pub done_zips: usize,
    pub indexed_entries: usize,
    pub current_zip: String,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ZipTarget {
    pub source_id: String,
    pub source_kind: String, // "local" | "remote"
    pub category: String,
    pub platform: String,
    pub zip_name: String,
    pub location: String,
    pub size_hint: Option<u64>,
    pub auth_token: Option<String>,
}

pub fn resolve_zip_name(name: &str) -> Option<(String, String)> {
    let lower = name.to_ascii_lowercase();
    if !lower.ends_with(".zip") {
        return None;
    }
    if lower.contains("mastermemory") && lower.ends_with(".db.zip") {
        return Some(("masterdata".to_string(), "shared".to_string()));
    }
    let stem = &lower[..lower.len() - 4];
    let base = match stem.rsplit_once('-') {
        Some((b, p)) if !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()) => b,
        _ => stem,
    };
    match base {
        "notations" => return Some(("Notations".to_string(), "shared".to_string())),
        "scenes" => return Some(("scenes".to_string(), "shared".to_string())),
        "static-assets" => return Some(("static-assets".to_string(), "shared".to_string())),
        _ => {}
    }
    for kind in ["2d-assets", "3d-assets", "cri-assets"] {
        if let Some(plat) = base.strip_prefix(&format!("{kind}-")) {
            if plat == "android" || plat == "ios" {
                return Some((kind.to_string(), plat.to_string()));
            }
        }
    }
    None
}

fn is_github_asset_url(url: &str) -> bool {
    url.starts_with("https://github.com/")
        || url.starts_with("https://raw.githubusercontent.com/")
        || url.starts_with("https://objects.githubusercontent.com/")
        || url.starts_with("https://release-assets.githubusercontent.com/")
        || url.starts_with("http://github.com/")
}

pub fn apply_mirror(url: &str, mirror_prefix: &str) -> String {
    let trimmed = url.trim();
    let m = mirror_prefix.trim();
    if m.is_empty() || !is_github_asset_url(trimmed) {
        return trimmed.to_string();
    }
    let normalized = if m.ends_with('/') {
        m.to_string()
    } else {
        format!("{m}/")
    };
    if trimmed.starts_with(&normalized) {
        return trimmed.to_string();
    }
    format!("{normalized}{trimmed}")
}

#[derive(Deserialize)]
struct GhAsset {
    name: String,
    browser_download_url: String,
    size: Option<u64>,
}

#[derive(Deserialize)]
struct GhRelease {
    tag_name: String,
    assets: Vec<GhAsset>,
}

async fn discover_github_release(
    client: &reqwest::Client,
    source_id: &str,
    repo: &str,
    tag: &str,
    mirror_prefix: &str,
    global_mirror: &str,
    token: &str,
    platforms: &[String],
    logs: &LogBus,
) -> Result<Vec<ZipTarget>> {
    let api_url = if tag.is_empty() || tag == "latest" {
        format!("https://api.github.com/repos/{repo}/releases/latest")
    } else {
        format!("https://api.github.com/repos/{repo}/releases/tags/{tag}")
    };

    let mut req = client
        .get(&api_url)
        .header(USER_AGENT, "Sirius")
        .header("Accept", "application/vnd.github+json");
    if !token.trim().is_empty() {
        req = req.header(AUTHORIZATION, format!("Bearer {}", token.trim()));
    }

    let mut discovered: Vec<(String, String, Option<u64>)> = Vec::new();
    let mut resolved_tag = tag.to_string();

    let api_ok = match req.send().await {
        Ok(resp) if resp.status().is_success() => {
            if let Ok(rel) = resp.json::<GhRelease>().await {
                resolved_tag = rel.tag_name;
                for a in rel.assets {
                    discovered.push((a.name, a.browser_download_url, a.size));
                }
                true
            } else {
                false
            }
        }
        Ok(resp) => {
            logs.warn(
                "assets",
                format!(
                    "GitHub API 返回状态 {}，切换为 HTML 释放页解析回退",
                    resp.status()
                ),
            );
            false
        }
        Err(e) => {
            logs.warn("assets", format!("GitHub API 请求失败({e})，切换 HTML 回退"));
            false
        }
    };

    let effective_mirror = if mirror_prefix.trim().is_empty() {
        global_mirror
    } else {
        mirror_prefix
    };

    if !api_ok {
        if resolved_tag.is_empty() || resolved_tag == "latest" {
            let latest_page = format!("https://github.com/{repo}/releases/latest");
            let resp = match client
                .get(&latest_page)
                .header(USER_AGENT, "Mozilla/5.0")
                .send()
                .await
            {
                Ok(r) => r,
                Err(direct_err) if !effective_mirror.trim().is_empty() => {
                    let mirrored = apply_mirror(&latest_page, effective_mirror);
                    logs.warn(
                        "assets",
                        format!("GitHub releases/latest 直连失败({direct_err})，尝试镜像解析"),
                    );
                    client
                        .get(&mirrored)
                        .header(USER_AGENT, "Mozilla/5.0")
                        .send()
                        .await?
                }
                Err(e) => return Err(e.into()),
            };
            let final_url = resp.url().as_str().to_string();
            if let Some((_, t)) = final_url.rsplit_once("/tag/") {
                resolved_tag = t.to_string();
            } else {
                bail!("无法从 {final_url} 解析 latest tag");
            }
        }
        let expanded_url = format!("https://github.com/{repo}/releases/expanded_assets/{resolved_tag}");
        let html = match client
            .get(&expanded_url)
            .header(USER_AGENT, "Mozilla/5.0")
            .send()
            .await
            .and_then(|r| r.error_for_status())
        {
            Ok(r) => r.text().await?,
            Err(direct_err) if !effective_mirror.trim().is_empty() => {
                let mirrored = apply_mirror(&expanded_url, effective_mirror);
                logs.warn(
                    "assets",
                    format!("expanded_assets 直连失败({direct_err})，尝试镜像解析"),
                );
                client
                    .get(&mirrored)
                    .header(USER_AGENT, "Mozilla/5.0")
                    .send()
                    .await?
                    .error_for_status()?
                    .text()
                    .await?
            }
            Err(e) => return Err(e.into()),
        };
        let re = Regex::new(r#"href="(/[^"]+/releases/download/[^"]+\.zip)""#)?;
        for cap in re.captures_iter(&html) {
            let rel_href = &cap[1];
            let name = rel_href.rsplit('/').next().unwrap_or("").to_string();
            let full = format!("https://github.com{rel_href}");
            if !discovered.iter().any(|(n, _, _)| n == &name) {
                discovered.push((name, full, None));
            }
        }
    }

    let wanted_plats: Vec<String> = platforms.iter().map(|p| p.to_ascii_lowercase()).collect();
    let mut targets = Vec::new();
    for (name, url, size_hint) in discovered {
        let Some((category, platform)) = resolve_zip_name(&name) else {
            continue;
        };
        if platform != "shared" && !wanted_plats.is_empty() && !wanted_plats.contains(&platform) {
            continue;
        }
        targets.push(ZipTarget {
            source_id: source_id.to_string(),
            source_kind: "remote".to_string(),
            category,
            platform,
            zip_name: name,
            location: apply_mirror(&url, mirror_prefix),
            size_hint,
            auth_token: if token.trim().is_empty() {
                None
            } else {
                Some(token.trim().to_string())
            },
        });
    }
    Ok(targets)
}

#[derive(Deserialize)]
struct ManifestItem {
    category: Option<String>,
    platform: Option<String>,
    url: String,
    name: Option<String>,
}

async fn discover_custom_manifest(
    client: &reqwest::Client,
    source_id: &str,
    manifest_url: &str,
    base_url: &str,
    explicit_entries: &[crate::config::CustomZipEntry],
) -> Result<Vec<ZipTarget>> {
    let mut items: Vec<ManifestItem> = explicit_entries
        .iter()
        .map(|e| ManifestItem {
            category: Some(e.category.clone()),
            platform: Some(e.platform.clone()),
            url: e.url.clone(),
            name: if e.name.is_empty() {
                None
            } else {
                Some(e.name.clone())
            },
        })
        .collect();

    if !manifest_url.trim().is_empty() {
        let json: serde_json::Value = client
            .get(manifest_url.trim())
            .header(USER_AGENT, "Sirius")
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        let arr = if let Some(a) = json.as_array() {
            a.clone()
        } else if let Some(a) = json.get("assets").and_then(|v| v.as_array()) {
            a.clone()
        } else if let Some(a) = json.get("files").and_then(|v| v.as_array()) {
            a.clone()
        } else {
            Vec::new()
        };
        for v in arr {
            if let Some(url) = v
                .get("url")
                .or_else(|| v.get("browser_download_url"))
                .and_then(|u| u.as_str())
            {
                items.push(ManifestItem {
                    category: v.get("category").and_then(|c| c.as_str()).map(str::to_string),
                    platform: v.get("platform").and_then(|p| p.as_str()).map(str::to_string),
                    url: url.to_string(),
                    name: v.get("name").and_then(|n| n.as_str()).map(str::to_string),
                });
            }
        }
    }

    let mut targets = Vec::new();
    for item in items {
        let full_url = if item.url.starts_with("http://") || item.url.starts_with("https://") {
            item.url.clone()
        } else {
            let b = base_url.trim_end_matches('/');
            let u = item.url.trim_start_matches('/');
            format!("{b}/{u}")
        };
        let zip_name = item.name.unwrap_or_else(|| {
            full_url
                .split('?')
                .next()
                .unwrap_or(&full_url)
                .rsplit('/')
                .next()
                .unwrap_or("archive.zip")
                .to_string()
        });
        let (cat, plat) = match (item.category, item.platform) {
            (Some(c), Some(p)) if !c.is_empty() => (c, p.to_ascii_lowercase()),
            _ => resolve_zip_name(&zip_name)
                .unwrap_or_else(|| ("2d-assets".to_string(), "shared".to_string())),
        };
        targets.push(ZipTarget {
            source_id: source_id.to_string(),
            source_kind: "remote".to_string(),
            category: cat,
            platform: plat,
            zip_name,
            location: full_url,
            size_hint: None,
            auth_token: None,
        });
    }
    Ok(targets)
}

fn discover_local_dir(source_id: &str, path: &str) -> Result<Vec<ZipTarget>> {
    let dir = Path::new(path);
    if !dir.is_dir() {
        return Ok(Vec::new());
    }
    let mut targets = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let p = entry.path();
        if !p.is_file() {
            continue;
        }
        let name = p
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_string();
        if let Some((category, platform)) = resolve_zip_name(&name) {
            targets.push(ZipTarget {
                source_id: source_id.to_string(),
                source_kind: "local".to_string(),
                category,
                platform,
                zip_name: name,
                location: p.to_string_lossy().to_string(),
                size_hint: entry.metadata().ok().map(|m| m.len()),
                auth_token: None,
            });
        }
    }
    Ok(targets)
}

pub async fn index_local_zip(target: &ZipTarget) -> Result<Vec<AssetZipEntryRecord>> {
    let loc = target.location.clone();
    let target_clone = target.clone();
    tokio::task::spawn_blocking(move || -> Result<Vec<AssetZipEntryRecord>> {
        let mut f = std::fs::File::open(&loc).with_context(|| format!("open {loc}"))?;
        let file_len = f.metadata()?.len();
        let tail_start = file_len.saturating_sub(65557);
        f.seek(SeekFrom::Start(tail_start))?;
        let mut tail = Vec::with_capacity((file_len - tail_start) as usize);
        f.read_to_end(&mut tail)?;

        let eocd = parse_eocd(&tail, tail_start)?;
        f.seek(SeekFrom::Start(eocd.cd_offset))?;
        let mut cd = vec![0u8; eocd.cd_size as usize];
        f.read_exact(&mut cd)?;
        let entries = parse_central_directory(&cd)?;
        Ok(entries
            .into_iter()
            .map(|e| AssetZipEntryRecord {
                id: None,
                source_id: target_clone.source_id.clone(),
                source_kind: "local".to_string(),
                category: target_clone.category.clone(),
                platform: target_clone.platform.clone(),
                rel_path: e.filename,
                zip_location: loc.clone(),
                zip_name: target_clone.zip_name.clone(),
                lh_offset: e.lh_offset,
                comp_size: e.comp_size,
                uncomp_size: e.uncomp_size,
                method: e.method,
                crc32: e.crc32,
            })
            .collect())
    })
    .await?
}

async fn remote_file_size(client: &reqwest::Client, url: &str, size_hint: Option<u64>) -> Result<u64> {
    if let Some(sz) = size_hint.filter(|&s| s > 0) {
        return Ok(sz);
    }
    if let Ok(resp) = client
        .head(url)
        .header(USER_AGENT, "Sirius")
        .send()
        .await
    {
        if resp.status().is_success() {
            if let Some(len) = resp.content_length().filter(|&l| l > 0) {
                return Ok(len);
            }
        }
    }
    let resp = client
        .get(url)
        .header(USER_AGENT, "Sirius")
        .header(RANGE, "bytes=0-0")
        .send()
        .await?
        .error_for_status()?;
    if let Some(cr) = resp.headers().get("content-range").and_then(|v| v.to_str().ok()) {
        if let Some((_, total_s)) = cr.rsplit_once('/') {
            if let Ok(total) = total_s.trim().parse::<u64>() {
                return Ok(total);
            }
        }
    }
    bail!("无法通过 HEAD 或 Content-Range 获取 {url} 的文件大小")
}

async fn fetch_range(client: &reqwest::Client, url: &str, start: u64, end_incl: u64) -> Result<Vec<u8>> {
    let resp = client
        .get(url)
        .header(USER_AGENT, "Sirius")
        .header(RANGE, format!("bytes={start}-{end_incl}"))
        .send()
        .await?
        .error_for_status()?;
    Ok(resp.bytes().await?.to_vec())
}

pub async fn index_remote_zip(
    client: &reqwest::Client,
    target: &ZipTarget,
) -> Result<Vec<AssetZipEntryRecord>> {
    index_remote_zip_url(client, target, &target.location).await
}

pub async fn index_remote_zip_with_mirror(
    client: &reqwest::Client,
    target: &ZipTarget,
    global_mirror: &str,
    logs: &LogBus,
) -> Result<Vec<AssetZipEntryRecord>> {
    let mirrored = apply_mirror(&target.location, global_mirror);
    match index_remote_zip_url(client, target, &mirrored).await {
        Ok(v) => Ok(v),
        Err(e) if mirrored != target.location => {
            logs.warn(
                "assets",
                format!(
                    "镜像索引 {} 失败({e})，自动回退直连 GitHub",
                    target.zip_name
                ),
            );
            index_remote_zip_url(client, target, &target.location).await
        }
        Err(e) => Err(e),
    }
}

async fn index_remote_zip_url(
    client: &reqwest::Client,
    target: &ZipTarget,
    url: &str,
) -> Result<Vec<AssetZipEntryRecord>> {
    let total = remote_file_size(client, url, target.size_hint).await?;
    let tail_start = total.saturating_sub(65557);
    let tail = fetch_range(client, url, tail_start, total - 1).await?;
    let eocd = parse_eocd(&tail, tail_start)?;
    let cd = fetch_range(
        client,
        url,
        eocd.cd_offset,
        eocd.cd_offset + eocd.cd_size - 1,
    )
    .await?;
    let entries = parse_central_directory(&cd)?;
    Ok(entries
        .into_iter()
        .map(|e| AssetZipEntryRecord {
            id: None,
            source_id: target.source_id.clone(),
            source_kind: "remote".to_string(),
            category: target.category.clone(),
            platform: target.platform.clone(),
            rel_path: e.filename,
            zip_location: target.location.clone(),
            zip_name: target.zip_name.clone(),
            lh_offset: e.lh_offset,
            comp_size: e.comp_size,
            uncomp_size: e.uncomp_size,
            method: e.method,
            crc32: e.crc32,
        })
        .collect())
}

pub async fn sync_all_sources(
    db: Db,
    sources: Vec<AssetSourceConfig>,
    global_github_mirror: String,
    progress: Arc<RwLock<SyncProgress>>,
    logs: LogBus,
) -> Result<usize> {
    sync_all_sources_pipelined(db, sources, global_github_mirror, progress, logs, None).await
}

pub async fn sync_all_sources_pipelined(
    db: Db,
    sources: Vec<AssetSourceConfig>,
    global_github_mirror: String,
    progress: Arc<RwLock<SyncProgress>>,
    logs: LogBus,
    prebuild: Option<PrebuildPipeline>,
) -> Result<usize> {
    {
        let mut p = progress.write().await;
        *p = SyncProgress {
            running: true,
            current_zip: "正在发现资源包清单...".to_string(),
            ..Default::default()
        };
    }

    db.clear_all_asset_index()?;
    if let Some(ref pb) = prebuild {
        pb.catalog.invalidate().await;
    }

    let client = reqwest::Client::builder()
        .connect_timeout(std::time::Duration::from_secs(15))
        .timeout(std::time::Duration::from_secs(120))
        .build()?;

    let mut total_entries = 0usize;
    let master_triggered = Arc::new(AtomicBool::new(false));
    let ser_handles: Arc<StdMutex<Vec<tokio::task::JoinHandle<()>>>> =
        Arc::new(StdMutex::new(Vec::new()));

    let mut all_targets = Vec::new();
    for src in &sources {
        match src {
            AssetSourceConfig::LocalZipDir {
                id,
                name,
                path,
                enabled,
            } if *enabled && !path.trim().is_empty() => {
                match discover_local_dir(id, path) {
                    Ok(mut list) => {
                        logs.info("assets", format!("本地源 [{name}] 发现 {} 个 ZIP", list.len()));
                        all_targets.append(&mut list);
                    }
                    Err(e) => logs.warn("assets", format!("扫描本地源 [{name}] 失败: {e}")),
                }
            }
            AssetSourceConfig::GitHubRelease {
                id,
                name,
                repo,
                tag,
                mirror_prefix,
                token,
                platforms,
                enabled,
            } if *enabled => {
                if prebuilt::matches_prebuilt_github(repo, tag) {
                    let db_c = db.clone();
                    let sid = id.clone();
                    let plats = platforms.clone();
                    match tokio::task::spawn_blocking(move || {
                        prebuilt::install_prebuilt_index(&db_c, &sid, &plats)
                    })
                    .await
                    {
                        Ok(Ok(cnt)) => {
                            total_entries += cnt;
                            logs.info(
                                "assets",
                                format!("GitHub 源 [{name}] 已加载预构建索引 ({cnt} 项)"),
                            );
                            {
                                let mut p = progress.write().await;
                                p.indexed_entries += cnt;
                                p.current_zip = "预构建索引已就绪".to_string();
                            }
                            if let Some(ref pb) = prebuild {
                                let cat_n = prebuilt::install_prebuilt_catalogs(
                                    pb.catalog.cache_dir(),
                                    &pb.platforms,
                                );
                                if cat_n > 0 {
                                    logs.info(
                                        "assets",
                                        format!("已加载 {cat_n} 份预构建 Catalog 缓存"),
                                    );
                                }
                                if !master_triggered.swap(true, Ordering::AcqRel) {
                                    let md = pb.masterdata.clone();
                                    let db_m = db.clone();
                                    let st_m = pb.streamer.clone();
                                    let lg_m = logs.clone();
                                    let h = tokio::spawn(async move {
                                        if let Err(e) = md.ensure_blob_file(&db_m, &st_m).await {
                                            lg_m.warn("assets", format!("MasterData 序列化失败: {e}"));
                                        }
                                    });
                                    ser_handles.lock().unwrap().push(h);
                                }
                            }
                            continue;
                        }
                        Ok(Err(e)) => {
                            logs.warn("assets", format!("预构建索引加载失败({e})，回退在线索引"));
                        }
                        Err(e) => {
                            logs.warn("assets", format!("预构建任务异常({e})，回退在线索引"));
                        }
                    }
                }
                match discover_github_release(
                    &client,
                    id,
                    repo,
                    tag,
                    mirror_prefix,
                    &global_github_mirror,
                    token,
                    platforms,
                    &logs,
                )
                .await
                {
                    Ok(mut list) => {
                        logs.info("assets", format!("GitHub 源 [{name}] 发现 {} 个 ZIP", list.len()));
                        all_targets.append(&mut list);
                    }
                    Err(e) => {
                        logs.error("assets", format!("GitHub 源 [{name}] 发现失败: {e}"));
                        progress.write().await.last_error = Some(e.to_string());
                    }
                }
            }
            AssetSourceConfig::CustomZipManifest {
                id,
                name,
                manifest_url,
                base_url,
                entries,
                enabled,
            } if *enabled => {
                match discover_custom_manifest(&client, id, manifest_url, base_url, entries).await {
                    Ok(mut list) => {
                        logs.info("assets", format!("自定义源 [{name}] 发现 {} 个 ZIP", list.len()));
                        all_targets.append(&mut list);
                    }
                    Err(e) => {
                        logs.error("assets", format!("自定义源 [{name}] 发现失败: {e}"));
                        progress.write().await.last_error = Some(e.to_string());
                    }
                }
            }
            _ => {}
        }
    }

    {
        let mut p = progress.write().await;
        p.total_zips = all_targets.len();
    }

    let sem = Arc::new(Semaphore::new(4));
    let mut handles = Vec::new();
    for target in all_targets {
        let sem = sem.clone();
        let client = client.clone();
        let db = db.clone();
        let progress = progress.clone();
        let logs = logs.clone();
        let mirror = global_github_mirror.clone();
        let prebuild = prebuild.clone();
        let master_triggered = master_triggered.clone();
        let ser_handles = ser_handles.clone();
        handles.push(tokio::spawn(async move {
            let _permit = sem.acquire().await.ok();
            {
                let mut p = progress.write().await;
                p.current_zip = target.zip_name.clone();
            }
            let res = if target.source_kind == "local" {
                index_local_zip(&target).await
            } else {
                index_remote_zip_with_mirror(&client, &target, &mirror, &logs).await
            };
            let mut count = 0usize;
            match res {
                Ok(entries) => {
                    count = entries.len();
                    if let Err(e) = db.insert_asset_entries(&entries) {
                        logs.error("assets", format!("写入索引 {} 失败: {e}", target.zip_name));
                    } else {
                        logs.info(
                            "assets",
                            format!(
                                "已索引 {} ({}/{}) -> {} 个文件",
                                target.zip_name, target.category, target.platform, count
                            ),
                        );
                        // Pipeline serialization immediately as soon as each chunk finishes indexing
                        if let Some(ref pb) = prebuild {
                            if target.category == "masterdata"
                                && !master_triggered.swap(true, Ordering::AcqRel)
                            {
                                let md = pb.masterdata.clone();
                                let db_m = db.clone();
                                let st_m = pb.streamer.clone();
                                let lg_m = logs.clone();
                                let h = tokio::spawn(async move {
                                    if let Err(e) = md.ensure_blob_file(&db_m, &st_m).await {
                                        lg_m.warn("assets", format!("MasterData 并发序列化失败: {e}"));
                                    }
                                });
                                ser_handles.lock().unwrap().push(h);
                            } else if matches!(
                                target.category.as_str(),
                                "2d-assets" | "3d-assets" | "cri-assets"
                            ) && entries
                                .iter()
                                .any(|e| e.rel_path.eq_ignore_ascii_case("catalog.json"))
                                && pb
                                    .platforms
                                    .iter()
                                    .any(|p| p.eq_ignore_ascii_case(&target.platform))
                            {
                                let cat = target.category.clone();
                                let plat = target.platform.clone();
                                let catalog = pb.catalog.clone();
                                let lg_c = logs.clone();
                                let h = tokio::spawn(async move {
                                    catalog.invalidate_pair(&cat, &plat).await;
                                    if let Err(e) = catalog.ensure_built(&cat, &plat).await {
                                        lg_c.warn(
                                            "assets",
                                            format!("Catalog 并发序列化 {cat}/{plat} 失败: {e}"),
                                        );
                                    }
                                });
                                ser_handles.lock().unwrap().push(h);
                            }
                        }
                    }
                }
                Err(e) => {
                    logs.error("assets", format!("索引 {} 失败: {e}", target.zip_name));
                    progress.write().await.last_error = Some(format!("{}: {e}", target.zip_name));
                }
            }
            let mut p = progress.write().await;
            p.done_zips += 1;
            p.indexed_entries += count;
            count
        }));
    }

    for h in handles {
        if let Ok(c) = h.await {
            total_entries += c;
        }
    }

    let pending_ser: Vec<_> = std::mem::take(&mut *ser_handles.lock().unwrap());
    for h in pending_ser {
        let _ = h.await;
    }

    {
        let mut p = progress.write().await;
        p.running = false;
        p.current_zip = "索引与缓存同步完成".to_string();
    }
    Ok(total_entries)
}
