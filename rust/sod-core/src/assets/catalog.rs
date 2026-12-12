use crate::assets::indexer::SyncProgress;
use crate::assets::spookyhash::hash128_hex_le;
use crate::assets::streamer::AssetStreamer;
use crate::log_bus::LogBus;
use anyhow::Result;
use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use md5::{Digest, Md5};
use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex as StdMutex};
use tokio::sync::{Mutex as AsyncMutex, RwLock};

#[derive(Clone)]
pub struct CatalogService {
    streamer: AssetStreamer,
    cache_dir: PathBuf,
    mem: Arc<RwLock<HashMap<String, (Vec<u8>, String)>>>,
    in_flight: Arc<StdMutex<HashMap<String, Arc<AsyncMutex<()>>>>>,
    logs: LogBus,
}

pub fn content_md5(body: &[u8]) -> String {
    let digest = Md5::digest(body);
    B64.encode(digest)
}

const CATALOG_KINDS: [&str; 3] = ["2d-assets", "3d-assets", "cri-assets"];

impl CatalogService {
    pub fn new(streamer: AssetStreamer, data_dir: &Path, logs: LogBus) -> Self {
        let cache_dir = data_dir.join("catalog_cache");
        let _ = std::fs::create_dir_all(&cache_dir);
        Self {
            streamer,
            cache_dir,
            mem: Arc::new(RwLock::new(HashMap::new())),
            in_flight: Arc::new(StdMutex::new(HashMap::new())),
            logs,
        }
    }

    pub fn default_prebuild_platforms() -> Vec<String> {
        #[cfg(target_os = "android")]
        {
            vec!["android".to_string()]
        }
        #[cfg(target_os = "ios")]
        {
            vec!["ios".to_string()]
        }
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        {
            vec!["android".to_string(), "ios".to_string()]
        }
    }

    fn lock_for(&self, key: &str) -> Arc<AsyncMutex<()>> {
        let mut map = self.in_flight.lock().unwrap();
        map.entry(key.to_string())
            .or_insert_with(|| Arc::new(AsyncMutex::new(())))
            .clone()
    }

    fn paths_for(&self, kind: &str, plat: &str) -> (PathBuf, PathBuf, PathBuf) {
        (
            self.cache_dir.join(format!("{kind}_{plat}.json.br")),
            self.cache_dir.join(format!("{kind}_{plat}.hash")),
            self.cache_dir.join(format!("{kind}_{plat}.json")),
        )
    }

    fn file_nonempty(p: &Path) -> bool {
        p.is_file() && std::fs::metadata(p).map(|m| m.len() > 0).unwrap_or(false)
    }

    pub fn cached_catalogs(&self) -> Vec<String> {
        let mut out = Vec::new();
        for kind in CATALOG_KINDS {
            for plat in ["android", "ios"] {
                let (disk_br, disk_hash, _) = self.paths_for(kind, plat);
                if Self::file_nonempty(&disk_br) && Self::file_nonempty(&disk_hash) {
                    out.push(format!("{kind}/{plat}"));
                }
            }
        }
        out
    }

    async fn write_built_catalog(
        &self,
        kind: &str,
        plat: &str,
        raw_json: Vec<u8>,
    ) -> Result<(Vec<u8>, Vec<u8>)> {
        let (disk_br, disk_hash, legacy_raw) = self.paths_for(kind, plat);
        let hash_key = format!("hash:{kind}/{plat}");
        let raw = Arc::new(raw_json);
        let raw_hash = raw.clone();
        let raw_br = raw.clone();
        let (hash_res, br_res) = tokio::join!(
            tokio::task::spawn_blocking(move || hash128_hex_le(&raw_hash)),
            tokio::task::spawn_blocking(move || -> Result<Vec<u8>> {
                let mut out = Vec::new();
                {
                    let mut w = brotli::CompressorWriter::new(&mut out, 32 * 1024, 2, 20);
                    w.write_all(&raw_br)?;
                    w.flush()?;
                }
                Ok(out)
            })
        );
        let hash_str = hash_res?;
        let br_body = br_res??;
        let hash_body = hash_str.clone().into_bytes();

        let _ = std::fs::create_dir_all(&self.cache_dir);
        let br_part = self.cache_dir.join(format!("{kind}_{plat}.json.br.part"));
        let hash_part = self.cache_dir.join(format!("{kind}_{plat}.hash.part"));
        std::fs::write(&br_part, &br_body)?;
        std::fs::rename(&br_part, &disk_br)?;
        std::fs::write(&hash_part, &hash_body)?;
        std::fs::rename(&hash_part, &disk_hash)?;
        if legacy_raw.is_file() {
            let _ = std::fs::remove_file(&legacy_raw);
        }

        let br_len = br_body.len();
        let hash_md5 = content_md5(&hash_body);
        {
            let mut m = self.mem.write().await;
            m.insert(hash_key, (hash_body.clone(), hash_md5));
        }

        self.logs.info(
            "assets",
            format!("Catalog 缓存已构建 {kind}/{plat} (br={br_len} B, hash={hash_str})"),
        );
        Ok((br_body, hash_body))
    }

    pub async fn ensure_built(&self, kind: &str, platform: &str) -> Result<bool> {
        let plat = platform.to_ascii_lowercase();
        let lock_key = format!("{kind}/{plat}");
        let mutex = self.lock_for(&lock_key);
        let _guard = mutex.lock().await;

        let (disk_br, disk_hash, legacy_raw) = self.paths_for(kind, &plat);
        let hash_key = format!("hash:{kind}/{plat}");

        if Self::file_nonempty(&disk_br) && Self::file_nonempty(&disk_hash) {
            if self.mem.read().await.get(&hash_key).is_none() {
                if let Ok(body) = std::fs::read(&disk_hash) {
                    let md5 = content_md5(&body);
                    self.mem.write().await.insert(hash_key, (body, md5));
                }
            }
            if legacy_raw.is_file() {
                let _ = std::fs::remove_file(&legacy_raw);
            }
            return Ok(true);
        }

        let Some(entry) = self.streamer.lookup_exact(kind, &plat, "catalog.json")? else {
            return Ok(false);
        };
        self.logs.info(
            "assets",
            format!("正在构建 Catalog 缓存 ({kind}/{plat})..."),
        );

        let raw = self.streamer.read_all_bytes_uncached(&entry).await?;
        let _ = self.write_built_catalog(kind, &plat, raw).await?;
        Ok(true)
    }

    pub async fn cached_hash(&self, kind: &str, platform: &str) -> Result<Option<(Vec<u8>, String)>> {
        let plat = platform.to_ascii_lowercase();
        let key = format!("hash:{kind}/{plat}");
        if let Some(hit) = self.mem.read().await.get(&key) {
            return Ok(Some(hit.clone()));
        }
        let (_, disk_hash, _) = self.paths_for(kind, &plat);
        if Self::file_nonempty(&disk_hash) {
            let body = std::fs::read(&disk_hash)?;
            let pair = (body.clone(), content_md5(&body));
            self.mem.write().await.insert(key, pair.clone());
            return Ok(Some(pair));
        }
        Ok(None)
    }

    pub async fn cached_br(&self, kind: &str, platform: &str) -> Result<Option<(Vec<u8>, String)>> {
        let plat = platform.to_ascii_lowercase();
        let (disk_br, _, _) = self.paths_for(kind, &plat);
        if Self::file_nonempty(&disk_br) {
            let body = std::fs::read(&disk_br)?;
            let md5 = content_md5(&body);
            return Ok(Some((body, md5)));
        }
        Ok(None)
    }

    pub async fn build_from_raw_json(
        &self,
        kind: &str,
        platform: &str,
        raw_json: Vec<u8>,
    ) -> Result<(Vec<u8>, Vec<u8>)> {
        let plat = platform.to_ascii_lowercase();
        let lock_key = format!("{kind}/{plat}");
        let mutex = self.lock_for(&lock_key);
        let _guard = mutex.lock().await;

        let (disk_br, disk_hash, _) = self.paths_for(kind, &plat);
        let hash_key = format!("hash:{kind}/{plat}");
        if Self::file_nonempty(&disk_br) && Self::file_nonempty(&disk_hash) {
            let br_body = std::fs::read(&disk_br)?;
            let hash_body = std::fs::read(&disk_hash)?;
            if self.mem.read().await.get(&hash_key).is_none() {
                let md5 = content_md5(&hash_body);
                self.mem.write().await.insert(hash_key, (hash_body.clone(), md5));
            }
            return Ok((br_body, hash_body));
        }

        self.logs.info(
            "assets",
            format!("正在从已解压 catalog.json 构建缓存 ({kind}/{plat})..."),
        );
        self.write_built_catalog(kind, &plat, raw_json).await
    }

    pub async fn catalog_br(&self, kind: &str, platform: &str) -> Result<Option<(Vec<u8>, String)>> {
        let plat = platform.to_ascii_lowercase();
        if !self.ensure_built(kind, &plat).await? {
            return Ok(None);
        }
        self.cached_br(kind, &plat).await
    }

    pub async fn catalog_hash(
        &self,
        kind: &str,
        platform: &str,
    ) -> Result<Option<(Vec<u8>, String)>> {
        let plat = platform.to_ascii_lowercase();
        if let Some(hit) = self.cached_hash(kind, &plat).await? {
            return Ok(Some(hit));
        }
        if !self.ensure_built(kind, &plat).await? {
            return Ok(None);
        }
        self.cached_hash(kind, &plat).await
    }

    pub async fn prebuild_all(
        &self,
        platforms: &[String],
        progress: Option<Arc<RwLock<SyncProgress>>>,
    ) -> Result<usize> {
        let mut tasks = Vec::new();
        for plat in platforms {
            let p = plat.to_ascii_lowercase();
            for kind in CATALOG_KINDS {
                if self.streamer.lookup_exact(kind, &p, "catalog.json")?.is_some() {
                    tasks.push((kind.to_string(), p.clone()));
                }
            }
        }
        if let Some(ref prog) = progress {
            let mut p = prog.write().await;
            p.running = true;
            p.total_zips = tasks.len();
            p.done_zips = 0;
            if !tasks.is_empty() {
                p.current_zip = format!("并发构建 {} 个 Catalog 缓存...", tasks.len());
            }
        }
        let sem = Arc::new(tokio::sync::Semaphore::new(3));
        let mut handles = Vec::with_capacity(tasks.len());
        for (kind, plat) in tasks {
            let sem = sem.clone();
            let catalog = self.clone();
            let progress = progress.clone();
            handles.push(tokio::spawn(async move {
                let _permit = sem.acquire().await.ok();
                if let Some(ref prog) = progress {
                    prog.write().await.current_zip = format!("并发构建 Catalog: {kind}/{plat}");
                }
                let ok = match catalog.ensure_built(&kind, &plat).await {
                    Ok(true) => 1usize,
                    Ok(false) => 0usize,
                    Err(e) => {
                        catalog.logs.error(
                            "assets",
                            format!("构建 Catalog 缓存 {kind}/{plat} 失败: {e}"),
                        );
                        if let Some(ref prog) = progress {
                            prog.write().await.last_error = Some(format!("{kind}/{plat}: {e}"));
                        }
                        0usize
                    }
                };
                if let Some(ref prog) = progress {
                    prog.write().await.done_zips += 1;
                }
                ok
            }));
        }
        let mut built = 0usize;
        for h in handles {
            if let Ok(n) = h.await {
                built += n;
            }
        }
        Ok(built)
    }

    pub async fn invalidate(&self) {
        self.mem.write().await.clear();
        if self.cache_dir.exists() {
            let _ = std::fs::remove_dir_all(&self.cache_dir);
            let _ = std::fs::create_dir_all(&self.cache_dir);
        }
    }

    pub fn cache_dir(&self) -> &Path {
        &self.cache_dir
    }

    pub async fn invalidate_pair(&self, kind: &str, platform: &str) {
        let plat = platform.to_ascii_lowercase();
        let key = format!("hash:{kind}/{plat}");
        self.mem.write().await.remove(&key);
        let (disk_br, disk_hash, legacy_raw) = self.paths_for(kind, &plat);
        let _ = std::fs::remove_file(disk_br);
        let _ = std::fs::remove_file(disk_hash);
        let _ = std::fs::remove_file(legacy_raw);
    }

    pub async fn rebuild_custom_catalog_overlays(
        &self,
        cfg: &crate::config::AppConfig,
        db: &crate::db::Db,
    ) -> Result<usize> {
        let mut event_ids = std::collections::BTreeSet::new();
        for ev in db.list_custom_events().unwrap_or_default() {
            if ev.enabled && ev.event_id > 0 {
                event_ids.insert(ev.event_id);
            }
        }
        let mut music_ids = std::collections::BTreeSet::new();
        for ch in db.list_approved_enabled_custom_charts().unwrap_or_default() {
            if ch.music_id > 0 {
                music_ids.insert(ch.music_id);
            }
        }

        let local_root = cfg.local_assets_dir.trim().to_string();
        let mut rebuilt = 0usize;

        for plat in ["ios", "android"] {
            let mut aliases_2d: Vec<(String, String)> = Vec::new();
            for eid in &event_ids {
                aliases_2d.push((format!("Events/Logo_{eid}"), "Events/Logo_20001".to_string()));
            }
            let mut jacket_specs: Vec<CustomJacketCatalogSpec> = Vec::new();
            for &mid in &music_ids {
                if let Some(bnd) = crate::assets::custom_bundles::ensure_custom_jacket_bundle(
                    cfg,
                    Some(&self.streamer),
                    plat,
                    mid,
                )
                .await
                {
                    jacket_specs.push(CustomJacketCatalogSpec {
                        music_id: mid,
                        bundle_md5: bnd.md5_hex,
                        bundle_name: bnd.bundle_name,
                        bundle_size: bnd.size,
                    });
                } else {
                    aliases_2d.push((format!("Jacket/{mid}"), "Jacket/1".to_string()));
                }
            }

            let mut aliases_cri: Vec<(String, String)> = Vec::new();
            let mut cri_specs: Vec<CustomCriCatalogSpec> = Vec::new();
            for &mid in &music_ids {
                if let Some(pair) = crate::assets::custom_bundles::ensure_custom_cri_bundles(
                    cfg,
                    db,
                    Some(&self.streamer),
                    plat,
                    mid,
                    false,
                )
                .await
                {
                    cri_specs.push(CustomCriCatalogSpec {
                        key: format!("Music/{mid}"),
                        template_key: "Music/1".to_string(),
                        wrapper_file: format!("{mid}.bundle"),
                        wrapper_primary_key: format!(
                            "music_assets_music/{mid}_{}.bundle",
                            pair.wrapper.md5_hex
                        ),
                        wrapper_md5: pair.wrapper.md5_hex,
                        wrapper_bundle_name: pair.wrapper.bundle_name,
                        wrapper_size: pair.wrapper.size,
                        acb_file: format!("music_{mid}.acb.bundle"),
                        acb_primary_key: format!(
                            "cridata_remote_assets_criaddressables/music_{mid}.acb_{}.bundle",
                            pair.acb.md5_hex
                        ),
                        acb_md5: pair.acb.md5_hex,
                        acb_bundle_name: pair.acb.bundle_name,
                        acb_size: pair.acb.size,
                        preload: false,
                    });
                } else {
                    aliases_cri.push((format!("Music/{mid}"), "Music/1".to_string()));
                }

                if let Some(pair) = crate::assets::custom_bundles::ensure_custom_cri_bundles(
                    cfg,
                    db,
                    Some(&self.streamer),
                    plat,
                    mid,
                    true,
                )
                .await
                {
                    cri_specs.push(CustomCriCatalogSpec {
                        key: format!("Music/MusicPreview_{mid}"),
                        template_key: "Music/MusicPreview_1".to_string(),
                        wrapper_file: format!("musicpreview_{mid}.bundle"),
                        wrapper_primary_key: format!(
                            "musicpreview_assets_music/musicpreview_{mid}_{}.bundle",
                            pair.wrapper.md5_hex
                        ),
                        wrapper_md5: pair.wrapper.md5_hex,
                        wrapper_bundle_name: pair.wrapper.bundle_name,
                        wrapper_size: pair.wrapper.size,
                        acb_file: format!("musicpreview_{mid}.acb.bundle"),
                        acb_primary_key: format!(
                            "cridata_remote_assets_criaddressables/musicpreview_{mid}.acb_{}.bundle",
                            pair.acb.md5_hex
                        ),
                        acb_md5: pair.acb.md5_hex,
                        acb_bundle_name: pair.acb.bundle_name,
                        acb_size: pair.acb.size,
                        preload: true,
                    });
                } else {
                    aliases_cri.push((
                        format!("Music/MusicPreview_{mid}"),
                        "Music/MusicPreview_1".to_string(),
                    ));
                }
            }

            for (kind, aliases, jspecs, cspecs) in [
                ("2d-assets", aliases_2d, jacket_specs, Vec::new()),
                ("cri-assets", aliases_cri, Vec::new(), cri_specs),
            ] {
                if aliases.is_empty() && jspecs.is_empty() && cspecs.is_empty() {
                    continue;
                }
                let mut raw_opt: Option<Vec<u8>> = None;
                if !local_root.is_empty() {
                    let root = Path::new(&local_root);
                    let candidates = [
                        root.join(kind).join(plat).join("catalog.json"),
                        root.join("production")
                            .join(kind)
                            .join(plat)
                            .join("1.96.0")
                            .join("catalog.json"),
                    ];
                    for p in candidates {
                        if let Ok(bytes) = tokio::fs::read(&p).await {
                            if !bytes.is_empty() {
                                raw_opt = Some(bytes);
                                break;
                            }
                        }
                    }
                }
                if raw_opt.is_none() {
                    if let Ok(Some(entry)) = self.streamer.lookup_exact(kind, plat, "catalog.json") {
                        raw_opt = self.streamer.read_all_bytes_uncached(&entry).await.ok();
                    }
                }
                let Some(raw) = raw_opt else {
                    continue;
                };

                let lock_key = format!("{kind}/{plat}");
                let mutex = self.lock_for(&lock_key);
                let _guard = mutex.lock().await;

                let patched_opt = tokio::task::spawn_blocking(move || {
                    patch_catalog_custom_assets(&raw, &aliases, &jspecs, &cspecs)
                })
                .await??;

                if let Some(patched) = patched_opt {
                    self.write_built_catalog(kind, plat, patched).await?;
                    rebuilt += 1;
                }
            }
        }

        Ok(rebuilt)
    }
}

#[derive(Debug, Clone)]
pub struct CustomJacketCatalogSpec {
    pub music_id: i64,
    pub bundle_md5: String,
    pub bundle_name: String,
    pub bundle_size: usize,
}

#[derive(Debug, Clone)]
pub struct CustomCriCatalogSpec {
    pub key: String,
    pub template_key: String,
    pub wrapper_file: String,
    pub wrapper_primary_key: String,
    pub wrapper_md5: String,
    pub wrapper_bundle_name: String,
    pub wrapper_size: usize,
    pub acb_file: String,
    pub acb_primary_key: String,
    pub acb_md5: String,
    pub acb_bundle_name: String,
    pub acb_size: usize,
    pub preload: bool,
}

fn fnv1a_i32(seed: &str) -> i32 {
    let mut h: u32 = 0x811c_9dc5;
    for b in seed.as_bytes() {
        h ^= *b as u32;
        h = h.wrapping_mul(0x0100_0193);
    }
    if h == 0 {
        0x1234_5679u32 as i32
    } else {
        h as i32
    }
}

fn append_str_key(kd: &mut Vec<u8>, key_count: &mut u32, s: &str) -> i32 {
    let off = kd.len() as i32;
    kd.push(0u8);
    kd.extend_from_slice(&(s.len() as u32).to_le_bytes());
    kd.extend_from_slice(s.as_bytes());
    *key_count = key_count.saturating_add(1);
    off
}

fn append_int_key(kd: &mut Vec<u8>, key_count: &mut u32, val: i32) -> i32 {
    let off = kd.len() as i32;
    kd.push(4u8);
    kd.extend_from_slice(&val.to_le_bytes());
    *key_count = key_count.saturating_add(1);
    off
}

fn push_bucket(
    buckets: &mut Vec<(i32, Vec<i32>)>,
    key_data_offset: i32,
    entries: Vec<i32>,
) -> i32 {
    let idx = buckets.len() as i32;
    buckets.push((key_data_offset, entries));
    idx
}

fn append_extra_asset_bundle_options(
    xd: &mut Vec<u8>,
    hash: &str,
    bundle_name: &str,
    bundle_size: usize,
    use_crc: bool,
    crc: u32,
    clear_others: bool,
) -> i32 {
    let off = xd.len() as i32;
    let asm = b"Unity.ResourceManager, Version=0.0.0.0, Culture=neutral, PublicKeyToken=null";
    let cls = b"UnityEngine.ResourceManagement.ResourceProviders.AssetBundleRequestOptions";
    let json = serde_json::json!({
        "m_Hash": hash,
        "m_Crc": crc,
        "m_Timeout": 0,
        "m_ChunkedTransfer": false,
        "m_RedirectLimit": -1,
        "m_RetryCount": 0,
        "m_BundleName": bundle_name,
        "m_AssetLoadMode": 0,
        "m_BundleSize": bundle_size,
        "m_UseCrcForCachedBundles": use_crc,
        "m_UseUWRForLocalBundles": false,
        "m_ClearOtherCachedVersionsWhenLoaded": clear_others,
    })
    .to_string();
    let utf16: Vec<u8> = json
        .encode_utf16()
        .flat_map(|u| u.to_le_bytes())
        .collect();

    xd.push(7u8); // ObjectSerializationType.JsonObject
    xd.push(asm.len() as u8);
    xd.extend_from_slice(asm);
    xd.push(cls.len() as u8);
    xd.extend_from_slice(cls);
    xd.extend_from_slice(&(utf16.len() as u32).to_le_bytes());
    xd.extend_from_slice(&utf16);
    off
}

#[derive(Clone, Copy)]
struct CatalogEntry {
    internal_id: i32,
    provider: i32,
    dep_key_idx: i32,
    dep_hash: i32,
    data_idx: i32,
    primary_key: i32,
    resource_type: i32,
}

fn read_entries_table(ed: &[u8]) -> Result<Vec<CatalogEntry>> {
    if ed.len() < 4 {
        anyhow::bail!("invalid m_EntryDataString");
    }
    let cnt = u32::from_le_bytes([ed[0], ed[1], ed[2], ed[3]]) as usize;
    if 4 + cnt * 28 > ed.len() {
        anyhow::bail!("truncated m_EntryDataString");
    }
    let mut out = Vec::with_capacity(cnt);
    for i in 0..cnt {
        let p = 4 + i * 28;
        let ri = |k: usize| -> i32 {
            let o = p + k * 4;
            i32::from_le_bytes([ed[o], ed[o + 1], ed[o + 2], ed[o + 3]])
        };
        out.push(CatalogEntry {
            internal_id: ri(0),
            provider: ri(1),
            dep_key_idx: ri(2),
            dep_hash: ri(3),
            data_idx: ri(4),
            primary_key: ri(5),
            resource_type: ri(6),
        });
    }
    Ok(out)
}

fn write_entries_table(entries: &[CatalogEntry]) -> Vec<u8> {
    let mut out = Vec::with_capacity(4 + entries.len() * 28);
    out.extend_from_slice(&(entries.len() as u32).to_le_bytes());
    for e in entries {
        out.extend_from_slice(&e.internal_id.to_le_bytes());
        out.extend_from_slice(&e.provider.to_le_bytes());
        out.extend_from_slice(&e.dep_key_idx.to_le_bytes());
        out.extend_from_slice(&e.dep_hash.to_le_bytes());
        out.extend_from_slice(&e.data_idx.to_le_bytes());
        out.extend_from_slice(&e.primary_key.to_le_bytes());
        out.extend_from_slice(&e.resource_type.to_le_bytes());
    }
    out
}

fn replace_iid_filename(tmpl_iid: &str, new_file: &str) -> String {
    if let Some((prefix, _)) = tmpl_iid.rsplit_once('/') {
        format!("{prefix}/{new_file}")
    } else {
        new_file.to_string()
    }
}

pub fn patch_catalog_custom_assets(
    raw_json: &[u8],
    aliases: &[(String, String)],
    jackets: &[CustomJacketCatalogSpec],
    cris: &[CustomCriCatalogSpec],
) -> Result<Option<Vec<u8>>> {
    if aliases.is_empty() && jackets.is_empty() && cris.is_empty() {
        return Ok(None);
    }
    if jackets.is_empty() && cris.is_empty() {
        return patch_catalog_key_aliases(raw_json, aliases);
    }

    let mut doc: serde_json::Value = serde_json::from_slice(raw_json)?;
    let kd_b64 = doc
        .get("m_KeyDataString")
        .and_then(|v| v.as_str())
        .ok_or_else(|| anyhow::anyhow!("missing m_KeyDataString"))?;
    let bd_b64 = doc
        .get("m_BucketDataString")
        .and_then(|v| v.as_str())
        .ok_or_else(|| anyhow::anyhow!("missing m_BucketDataString"))?;
    let ed_b64 = doc
        .get("m_EntryDataString")
        .and_then(|v| v.as_str())
        .ok_or_else(|| anyhow::anyhow!("missing m_EntryDataString"))?;
    let xd_b64 = doc
        .get("m_ExtraDataString")
        .and_then(|v| v.as_str())
        .ok_or_else(|| anyhow::anyhow!("missing m_ExtraDataString"))?;

    let mut iids: Vec<String> = doc
        .get("m_InternalIds")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(ToString::to_string))
                .collect()
        })
        .unwrap_or_default();

    let mut kd = B64.decode(kd_b64)?;
    let bd = B64.decode(bd_b64)?;
    let ed = B64.decode(ed_b64)?;
    let mut xd = B64.decode(xd_b64)?;
    if kd.len() < 4 || bd.len() < 4 {
        anyhow::bail!("invalid catalog binary header");
    }
    let mut entries = read_entries_table(&ed)?;

    let mut key_count = u32::from_le_bytes([kd[0], kd[1], kd[2], kd[3]]);
    let bucket_count = u32::from_le_bytes([bd[0], bd[1], bd[2], bd[3]]);

    let mut key_map: HashMap<String, Vec<i32>> = HashMap::new();
    let mut buckets: Vec<(i32, Vec<i32>)> = Vec::with_capacity(bucket_count as usize);
    let mut preload_bucket_idx: Option<usize> = None;
    let mut pos = 4usize;
    for bi in 0..(bucket_count as usize) {
        if pos + 8 > bd.len() {
            anyhow::bail!("truncated catalog bucket header");
        }
        let data_offset = i32::from_le_bytes([bd[pos], bd[pos + 1], bd[pos + 2], bd[pos + 3]]);
        let entry_count = i32::from_le_bytes([bd[pos + 4], bd[pos + 5], bd[pos + 6], bd[pos + 7]]);
        pos += 8;
        if entry_count < 0 {
            anyhow::bail!("negative catalog entry count");
        }
        let ecnt = entry_count as usize;
        if pos + ecnt * 4 > bd.len() {
            anyhow::bail!("truncated catalog bucket entries");
        }
        let mut ents = Vec::with_capacity(ecnt);
        for j in 0..ecnt {
            let off = pos + j * 4;
            ents.push(i32::from_le_bytes([
                bd[off],
                bd[off + 1],
                bd[off + 2],
                bd[off + 3],
            ]));
        }
        pos += ecnt * 4;

        if data_offset >= 0 {
            let doff = data_offset as usize;
            if doff + 5 <= kd.len() && kd[doff] == 0 {
                let len = u32::from_le_bytes([
                    kd[doff + 1],
                    kd[doff + 2],
                    kd[doff + 3],
                    kd[doff + 4],
                ]) as usize;
                if doff + 5 + len <= kd.len() {
                    if let Ok(key_str) = std::str::from_utf8(&kd[doff + 5..doff + 5 + len]) {
                        if key_str == "Preload" {
                            preload_bucket_idx = Some(bi);
                        }
                        key_map.insert(key_str.to_string(), ents.clone());
                    }
                }
            }
        }
        buckets.push((data_offset, ents));
    }

    let mut added = 0usize;

    // 1. Custom Jackets (clone "Jacket/1" structure -> new dep bundle + Texture2D/Sprite entries)
    if let Some(tmpl_ents) = key_map.get("Jacket/1").cloned() {
        if let Some(&first_ei) = tmpl_ents.first() {
            if let Some(first_tmpl) = entries.get(first_ei as usize).copied() {
                let tmpl_dep_idx_opt = buckets
                    .get(first_tmpl.dep_key_idx as usize)
                    .and_then(|(_, v)| v.first())
                    .copied();
                if let Some(tmpl_dep_ei) = tmpl_dep_idx_opt {
                    if let Some(tmpl_dep) = entries.get(tmpl_dep_ei as usize).copied() {
                        let tmpl_dep_iid = iids
                            .get(tmpl_dep.internal_id as usize)
                            .cloned()
                            .unwrap_or_default();
                        for spec in jackets {
                            let key = format!("Jacket/{}", spec.music_id);
                            if key_map.contains_key(&key) {
                                continue;
                            }
                            let new_dep_iid_str =
                                replace_iid_filename(&tmpl_dep_iid, &format!("{}.bundle", spec.music_id));
                            let new_dep_iid = iids.len() as i32;
                            iids.push(new_dep_iid_str);

                            let extra_off = append_extra_asset_bundle_options(
                                &mut xd,
                                &spec.bundle_md5,
                                &spec.bundle_name,
                                spec.bundle_size,
                                false,
                                0,
                                true,
                            );

                            let dep_entry_idx = entries.len() as i32;
                            let dep_str_key = format!(
                                "jacket_assets_jacket/{}_{}.bundle",
                                spec.music_id, spec.bundle_md5
                            );
                            let dep_koff = append_str_key(&mut kd, &mut key_count, &dep_str_key);
                            let dep_bucket_idx =
                                push_bucket(&mut buckets, dep_koff, vec![dep_entry_idx]);

                            entries.push(CatalogEntry {
                                internal_id: new_dep_iid,
                                provider: tmpl_dep.provider,
                                dep_key_idx: -1,
                                dep_hash: 0,
                                data_idx: extra_off,
                                primary_key: dep_bucket_idx,
                                resource_type: tmpl_dep.resource_type,
                            });

                            let dep_hash = fnv1a_i32(&dep_str_key);
                            let new_koff = append_str_key(&mut kd, &mut key_count, &key);
                            let asset_bucket_idx = buckets.len() as i32;
                            let mut new_asset_ents = Vec::with_capacity(tmpl_ents.len());
                            for &tei in &tmpl_ents {
                                let Some(te) = entries.get(tei as usize).copied() else {
                                    continue;
                                };
                                let new_ei = entries.len() as i32;
                                entries.push(CatalogEntry {
                                    internal_id: te.internal_id,
                                    provider: te.provider,
                                    dep_key_idx: dep_bucket_idx,
                                    dep_hash,
                                    data_idx: -1,
                                    primary_key: asset_bucket_idx,
                                    resource_type: te.resource_type,
                                });
                                new_asset_ents.push(new_ei);
                            }
                            let _ = push_bucket(&mut buckets, new_koff, new_asset_ents.clone());
                            if let Some(pbi) = preload_bucket_idx {
                                buckets[pbi].1.extend_from_slice(&new_asset_ents);
                            }
                            key_map.insert(key, new_asset_ents);
                            added += 1;
                        }
                    }
                }
            }
        }
    }

    // 2. Custom CRI Music & MusicPreview entries (clone "Music/1" / "Music/MusicPreview_1")
    for spec in cris {
        if key_map.contains_key(&spec.key) {
            continue;
        }
        let Some(tmpl_ents) = key_map.get(&spec.template_key).cloned() else {
            continue;
        };
        let Some(&tmpl_ei) = tmpl_ents.first() else {
            continue;
        };
        let Some(tmpl_entry) = entries.get(tmpl_ei as usize).copied() else {
            continue;
        };
        let Some(tmpl_dep_ents) = buckets
            .get(tmpl_entry.dep_key_idx as usize)
            .map(|(_, v)| v.clone())
        else {
            continue;
        };
        if tmpl_dep_ents.len() < 2 {
            continue;
        }
        let Some(tmpl_wrap_dep) = entries.get(tmpl_dep_ents[0] as usize).copied() else {
            continue;
        };
        let Some(tmpl_acb_dep) = entries.get(tmpl_dep_ents[1] as usize).copied() else {
            continue;
        };

        let tmpl_wrap_iid = iids
            .get(tmpl_wrap_dep.internal_id as usize)
            .cloned()
            .unwrap_or_default();
        let tmpl_acb_iid = iids
            .get(tmpl_acb_dep.internal_id as usize)
            .cloned()
            .unwrap_or_default();

        let new_wrap_iid = iids.len() as i32;
        iids.push(replace_iid_filename(&tmpl_wrap_iid, &spec.wrapper_file));
        let new_acb_iid = iids.len() as i32;
        iids.push(replace_iid_filename(&tmpl_acb_iid, &spec.acb_file));

        let wrap_extra_off = append_extra_asset_bundle_options(
            &mut xd,
            &spec.wrapper_md5,
            &spec.wrapper_bundle_name,
            spec.wrapper_size,
            false,
            0,
            true,
        );
        let acb_extra_off = append_extra_asset_bundle_options(
            &mut xd,
            &spec.acb_md5,
            &spec.acb_bundle_name,
            spec.acb_size,
            false,
            0,
            false,
        );

        let wrap_ei = entries.len() as i32;
        let acb_ei = wrap_ei + 1;

        let wrap_koff = append_str_key(&mut kd, &mut key_count, &spec.wrapper_primary_key);
        let wrap_pk_bucket = push_bucket(&mut buckets, wrap_koff, vec![wrap_ei]);

        let acb_koff = append_str_key(&mut kd, &mut key_count, &spec.acb_primary_key);
        let acb_pk_bucket = push_bucket(&mut buckets, acb_koff, vec![acb_ei]);

        entries.push(CatalogEntry {
            internal_id: new_wrap_iid,
            provider: tmpl_wrap_dep.provider,
            dep_key_idx: -1,
            dep_hash: 0,
            data_idx: wrap_extra_off,
            primary_key: wrap_pk_bucket,
            resource_type: tmpl_wrap_dep.resource_type,
        });
        entries.push(CatalogEntry {
            internal_id: new_acb_iid,
            provider: tmpl_acb_dep.provider,
            dep_key_idx: -1,
            dep_hash: 0,
            data_idx: acb_extra_off,
            primary_key: acb_pk_bucket,
            resource_type: tmpl_acb_dep.resource_type,
        });

        let dep_hash = fnv1a_i32(&format!("sod-cri-dep-{}", spec.key));
        let dep_koff = append_int_key(&mut kd, &mut key_count, dep_hash);
        let dep_bucket_idx = push_bucket(&mut buckets, dep_koff, vec![wrap_ei, acb_ei]);

        let new_asset_ei = entries.len() as i32;
        let asset_koff = append_str_key(&mut kd, &mut key_count, &spec.key);
        let asset_bucket_idx = push_bucket(&mut buckets, asset_koff, vec![new_asset_ei]);
        entries.push(CatalogEntry {
            internal_id: tmpl_entry.internal_id,
            provider: tmpl_entry.provider,
            dep_key_idx: dep_bucket_idx,
            dep_hash,
            data_idx: -1,
            primary_key: asset_bucket_idx,
            resource_type: tmpl_entry.resource_type,
        });
        if spec.preload {
            if let Some(pbi) = preload_bucket_idx {
                buckets[pbi].1.push(new_asset_ei);
            }
        }
        key_map.insert(spec.key.clone(), vec![new_asset_ei]);
        added += 1;
    }

    // 3. Fallback simple key aliases (e.g. Events/Logo_{eid})
    for (new_key, template_key) in aliases {
        if key_map.contains_key(new_key) || !new_key.is_ascii() {
            continue;
        }
        let Some(ents) = key_map.get(template_key).cloned() else {
            continue;
        };
        let new_offset = append_str_key(&mut kd, &mut key_count, new_key);
        let _ = push_bucket(&mut buckets, new_offset, ents.clone());
        key_map.insert(new_key.clone(), ents);
        added += 1;
    }

    if added == 0 {
        return Ok(None);
    }

    kd[0..4].copy_from_slice(&key_count.to_le_bytes());
    let mut new_bd = Vec::with_capacity(bd.len() + added * 32);
    new_bd.extend_from_slice(&(buckets.len() as u32).to_le_bytes());
    for (doff, ents) in &buckets {
        new_bd.extend_from_slice(&doff.to_le_bytes());
        new_bd.extend_from_slice(&(ents.len() as i32).to_le_bytes());
        for &e in ents {
            new_bd.extend_from_slice(&e.to_le_bytes());
        }
    }
    let new_ed = write_entries_table(&entries);

    if let Some(obj) = doc.as_object_mut() {
        obj.insert(
            "m_InternalIds".to_string(),
            serde_json::Value::Array(iids.into_iter().map(serde_json::Value::String).collect()),
        );
        obj.insert(
            "m_KeyDataString".to_string(),
            serde_json::Value::String(B64.encode(&kd)),
        );
        obj.insert(
            "m_BucketDataString".to_string(),
            serde_json::Value::String(B64.encode(&new_bd)),
        );
        obj.insert(
            "m_EntryDataString".to_string(),
            serde_json::Value::String(B64.encode(&new_ed)),
        );
        obj.insert(
            "m_ExtraDataString".to_string(),
            serde_json::Value::String(B64.encode(&xd)),
        );
    }

    Ok(Some(serde_json::to_vec(&doc)?))
}

pub fn patch_catalog_key_aliases(
    raw_json: &[u8],
    aliases: &[(String, String)],
) -> Result<Option<Vec<u8>>> {
    if aliases.is_empty() {
        return Ok(None);
    }
    let mut doc: serde_json::Value = serde_json::from_slice(raw_json)?;
    let kd_b64 = doc
        .get("m_KeyDataString")
        .and_then(|v| v.as_str())
        .ok_or_else(|| anyhow::anyhow!("missing m_KeyDataString"))?;
    let bd_b64 = doc
        .get("m_BucketDataString")
        .and_then(|v| v.as_str())
        .ok_or_else(|| anyhow::anyhow!("missing m_BucketDataString"))?;

    let mut kd = B64.decode(kd_b64)?;
    let mut bd = B64.decode(bd_b64)?;
    if kd.len() < 4 || bd.len() < 4 {
        anyhow::bail!("invalid catalog binary header");
    }

    let mut key_count = u32::from_le_bytes([kd[0], kd[1], kd[2], kd[3]]);
    let mut bucket_count = u32::from_le_bytes([bd[0], bd[1], bd[2], bd[3]]);

    let mut key_map: HashMap<String, Vec<i32>> = HashMap::new();
    let mut pos = 4usize;
    for _ in 0..bucket_count {
        if pos + 8 > bd.len() {
            anyhow::bail!("truncated catalog bucket header");
        }
        let data_offset = i32::from_le_bytes([bd[pos], bd[pos + 1], bd[pos + 2], bd[pos + 3]]);
        let entry_count = i32::from_le_bytes([bd[pos + 4], bd[pos + 5], bd[pos + 6], bd[pos + 7]]);
        pos += 8;
        if entry_count < 0 {
            anyhow::bail!("negative catalog entry count");
        }
        let ecnt = entry_count as usize;
        if pos + ecnt * 4 > bd.len() {
            anyhow::bail!("truncated catalog bucket entries");
        }
        let mut entries = Vec::with_capacity(ecnt);
        for j in 0..ecnt {
            let off = pos + j * 4;
            entries.push(i32::from_le_bytes([
                bd[off],
                bd[off + 1],
                bd[off + 2],
                bd[off + 3],
            ]));
        }
        pos += ecnt * 4;

        if data_offset >= 0 {
            let doff = data_offset as usize;
            if doff + 5 <= kd.len() && kd[doff] == 0 {
                let len = u32::from_le_bytes([
                    kd[doff + 1],
                    kd[doff + 2],
                    kd[doff + 3],
                    kd[doff + 4],
                ]) as usize;
                if doff + 5 + len <= kd.len() {
                    if let Ok(key_str) = std::str::from_utf8(&kd[doff + 5..doff + 5 + len]) {
                        key_map.insert(key_str.to_string(), entries);
                    }
                }
            }
        }
    }

    let mut added = 0usize;
    for (new_key, template_key) in aliases {
        if key_map.contains_key(new_key) || !new_key.is_ascii() {
            continue;
        }
        let Some(entries) = key_map.get(template_key).cloned() else {
            continue;
        };
        let new_offset = kd.len() as i32;
        kd.push(0u8);
        kd.extend_from_slice(&(new_key.len() as u32).to_le_bytes());
        kd.extend_from_slice(new_key.as_bytes());
        key_count = key_count.saturating_add(1);

        bd.extend_from_slice(&new_offset.to_le_bytes());
        bd.extend_from_slice(&(entries.len() as i32).to_le_bytes());
        for e in &entries {
            bd.extend_from_slice(&e.to_le_bytes());
        }
        bucket_count = bucket_count.saturating_add(1);

        key_map.insert(new_key.clone(), entries);
        added += 1;
    }

    if added == 0 {
        return Ok(None);
    }

    kd[0..4].copy_from_slice(&key_count.to_le_bytes());
    bd[0..4].copy_from_slice(&bucket_count.to_le_bytes());
    if let Some(obj) = doc.as_object_mut() {
        obj.insert(
            "m_KeyDataString".to_string(),
            serde_json::Value::String(B64.encode(&kd)),
        );
        obj.insert(
            "m_BucketDataString".to_string(),
            serde_json::Value::String(B64.encode(&bd)),
        );
    }

    Ok(Some(serde_json::to_vec(&doc)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patch_catalog_key_aliases_appends_valid_buckets() {
        let mut kd = Vec::new();
        kd.extend_from_slice(&1u32.to_le_bytes());
        let off0 = kd.len() as i32;
        let k0 = b"Events/Logo_20001";
        kd.push(0u8);
        kd.extend_from_slice(&(k0.len() as u32).to_le_bytes());
        kd.extend_from_slice(k0);

        let mut bd = Vec::new();
        bd.extend_from_slice(&1u32.to_le_bytes());
        bd.extend_from_slice(&off0.to_le_bytes());
        bd.extend_from_slice(&2i32.to_le_bytes());
        bd.extend_from_slice(&2558i32.to_le_bytes());
        bd.extend_from_slice(&2559i32.to_le_bytes());

        let raw = serde_json::to_vec(&serde_json::json!({
            "m_KeyDataString": B64.encode(&kd),
            "m_BucketDataString": B64.encode(&bd),
        }))
        .unwrap();

        let aliases = vec![
            (
                "Events/Logo_900001".to_string(),
                "Events/Logo_20001".to_string(),
            ),
            (
                "Events/Logo_900001".to_string(),
                "Events/Logo_20001".to_string(),
            ),
            (
                "Events/Logo_20001".to_string(),
                "Events/Logo_20001".to_string(),
            ),
            (
                "Jacket/20001".to_string(),
                "Jacket/1".to_string(),
            ),
        ];

        let patched = patch_catalog_key_aliases(&raw, &aliases)
            .unwrap()
            .expect("should patch new alias");
        let doc: serde_json::Value = serde_json::from_slice(&patched).unwrap();
        let kd2 = B64
            .decode(doc["m_KeyDataString"].as_str().unwrap())
            .unwrap();
        let bd2 = B64
            .decode(doc["m_BucketDataString"].as_str().unwrap())
            .unwrap();

        assert_eq!(u32::from_le_bytes([kd2[0], kd2[1], kd2[2], kd2[3]]), 2);
        assert_eq!(u32::from_le_bytes([bd2[0], bd2[1], bd2[2], bd2[3]]), 2);

        // Second bucket starts right after first bucket (4 + 8 + 2*4 = 20)
        let new_doff = i32::from_le_bytes([bd2[20], bd2[21], bd2[22], bd2[23]]) as usize;
        let new_ecnt = i32::from_le_bytes([bd2[24], bd2[25], bd2[26], bd2[27]]);
        assert_eq!(new_ecnt, 2);
        assert_eq!(
            i32::from_le_bytes([bd2[28], bd2[29], bd2[30], bd2[31]]),
            2558
        );
        assert_eq!(
            i32::from_le_bytes([bd2[32], bd2[33], bd2[34], bd2[35]]),
            2559
        );
        assert_eq!(bd2.len(), 36);

        assert_eq!(kd2[new_doff], 0);
        let new_klen = u32::from_le_bytes([
            kd2[new_doff + 1],
            kd2[new_doff + 2],
            kd2[new_doff + 3],
            kd2[new_doff + 4],
        ]) as usize;
        assert_eq!(
            &kd2[new_doff + 5..new_doff + 5 + new_klen],
            b"Events/Logo_900001"
        );
        assert_eq!(kd2.len(), new_doff + 5 + new_klen);
    }

    fn to_asset_path(primary_key: &str) -> String {
        let cut = primary_key.rfind('_').expect("primary_key must contain '_'");
        let text = &primary_key[..cut];
        if primary_key.contains("cridata_assets_criaddressables") {
            text.to_string()
        } else {
            let ext_idx = primary_key
                .rfind(".bundle")
                .expect("non-criaddressables primary_key must contain '.bundle'");
            format!("{}{}", text, &primary_key[ext_idx..])
        }
    }

    fn decode_buckets_with_keys(kd: &[u8], bd: &[u8]) -> Vec<(Option<String>, Vec<i32>)> {
        let bcnt = u32::from_le_bytes([bd[0], bd[1], bd[2], bd[3]]) as usize;
        let mut pos = 4usize;
        let mut out = Vec::with_capacity(bcnt);
        for _ in 0..bcnt {
            let doff = i32::from_le_bytes([bd[pos], bd[pos + 1], bd[pos + 2], bd[pos + 3]]);
            let ecnt =
                i32::from_le_bytes([bd[pos + 4], bd[pos + 5], bd[pos + 6], bd[pos + 7]]) as usize;
            pos += 8;
            let mut ents = Vec::with_capacity(ecnt);
            for _ in 0..ecnt {
                ents.push(i32::from_le_bytes([
                    bd[pos],
                    bd[pos + 1],
                    bd[pos + 2],
                    bd[pos + 3],
                ]));
                pos += 4;
            }
            let k = if doff >= 0 && kd[doff as usize] == 0 {
                let d = doff as usize;
                let ln =
                    u32::from_le_bytes([kd[d + 1], kd[d + 2], kd[d + 3], kd[d + 4]]) as usize;
                std::str::from_utf8(&kd[d + 5..d + 5 + ln])
                    .ok()
                    .map(str::to_string)
            } else {
                None
            };
            out.push((k, ents));
        }
        assert_eq!(pos, bd.len());
        out
    }

    #[test]
    fn patch_catalog_custom_assets_injects_jacket_and_cri_entries() {
        // Minimal 2d-assets catalog with Preload + Jacket/1 + 1 dep bundle
        let mut kd = Vec::new();
        kd.extend_from_slice(&3u32.to_le_bytes());
        let k_preload_off = kd.len() as i32;
        kd.push(0);
        kd.extend_from_slice(&7u32.to_le_bytes());
        kd.extend_from_slice(b"Preload");
        let k_jacket_off = kd.len() as i32;
        kd.push(0);
        kd.extend_from_slice(&8u32.to_le_bytes());
        kd.extend_from_slice(b"Jacket/1");
        let k_bnd_off = kd.len() as i32;
        let bnd_k = b"jacket_assets_jacket/1_abc.bundle";
        kd.push(0);
        kd.extend_from_slice(&(bnd_k.len() as u32).to_le_bytes());
        kd.extend_from_slice(bnd_k);

        let mut bd = Vec::new();
        bd.extend_from_slice(&3u32.to_le_bytes());
        // bucket 0: Preload -> [0, 1]
        bd.extend_from_slice(&k_preload_off.to_le_bytes());
        bd.extend_from_slice(&2i32.to_le_bytes());
        bd.extend_from_slice(&0i32.to_le_bytes());
        bd.extend_from_slice(&1i32.to_le_bytes());
        // bucket 1: Jacket/1 -> entries [0, 1]
        bd.extend_from_slice(&k_jacket_off.to_le_bytes());
        bd.extend_from_slice(&2i32.to_le_bytes());
        bd.extend_from_slice(&0i32.to_le_bytes());
        bd.extend_from_slice(&1i32.to_le_bytes());
        // bucket 2: dep bundle -> entries [2]
        bd.extend_from_slice(&k_bnd_off.to_le_bytes());
        bd.extend_from_slice(&1i32.to_le_bytes());
        bd.extend_from_slice(&2i32.to_le_bytes());

        let ed = write_entries_table(&[
            CatalogEntry {
                internal_id: 0,
                provider: 0,
                dep_key_idx: 2,
                dep_hash: -10,
                data_idx: -1,
                primary_key: 1,
                resource_type: 0,
            },
            CatalogEntry {
                internal_id: 0,
                provider: 0,
                dep_key_idx: 2,
                dep_hash: -10,
                data_idx: -1,
                primary_key: 1,
                resource_type: 1,
            },
            CatalogEntry {
                internal_id: 1,
                provider: 1,
                dep_key_idx: -1,
                dep_hash: 0,
                data_idx: 0,
                primary_key: 2,
                resource_type: 2,
            },
        ]);

        let raw = serde_json::to_vec(&serde_json::json!({
            "m_InternalIds": ["458#/1.jpg", "939#/1.bundle"],
            "m_KeyDataString": B64.encode(&kd),
            "m_BucketDataString": B64.encode(&bd),
            "m_EntryDataString": B64.encode(&ed),
            "m_ExtraDataString": B64.encode(&[0u8; 4]),
        }))
        .unwrap();

        let md5_j = "0123456789abcdef0123456789abcdef";
        let patched = patch_catalog_custom_assets(
            &raw,
            &[],
            &[CustomJacketCatalogSpec {
                music_id: 20001,
                bundle_md5: md5_j.to_string(),
                bundle_name: "fedcba9876543210fedcba9876543210".to_string(),
                bundle_size: 183804,
            }],
            &[],
        )
        .unwrap()
        .expect("should inject Jacket/20001");

        let doc: serde_json::Value = serde_json::from_slice(&patched).unwrap();
        let iids = doc["m_InternalIds"].as_array().unwrap();
        assert_eq!(iids.len(), 3);
        assert_eq!(iids[2].as_str().unwrap(), "939#/20001.bundle");

        let ed2 = B64.decode(doc["m_EntryDataString"].as_str().unwrap()).unwrap();
        let ents2 = read_entries_table(&ed2).unwrap();
        // Original 3 + 1 dep + 2 assets = 6
        assert_eq!(ents2.len(), 6);
        assert_eq!(ents2[3].internal_id, 2);
        assert_eq!(ents2[3].primary_key, 3);
        assert_eq!(ents2[4].dep_key_idx, 3);
        assert_eq!(ents2[4].primary_key, 4);
        assert_eq!(ents2[5].dep_key_idx, 3);
        assert_eq!(ents2[5].primary_key, 4);

        let kd2 = B64.decode(doc["m_KeyDataString"].as_str().unwrap()).unwrap();
        let bd2 = B64.decode(doc["m_BucketDataString"].as_str().unwrap()).unwrap();
        let buckets2 = decode_buckets_with_keys(&kd2, &bd2);
        assert_eq!(buckets2[0].0.as_deref(), Some("Preload"));
        assert_eq!(buckets2[0].1, vec![0, 1, 4, 5]);
        assert_eq!(
            to_asset_path(buckets2[ents2[3].primary_key as usize].0.as_deref().unwrap()),
            "jacket_assets_jacket/20001.bundle"
        );

        let xd2 = B64.decode(doc["m_ExtraDataString"].as_str().unwrap()).unwrap();
        let opt_off = ents2[3].data_idx as usize;
        assert_eq!(xd2[opt_off], 7);

        // Minimal cri-assets catalog with Preload + Music/1 + Music/MusicPreview_1
        let mut kd_c = Vec::new();
        kd_c.extend_from_slice(&7u32.to_le_bytes());
        let mut add_k = |s: &[u8]| -> i32 {
            let off = kd_c.len() as i32;
            kd_c.push(0);
            kd_c.extend_from_slice(&(s.len() as u32).to_le_bytes());
            kd_c.extend_from_slice(s);
            off
        };
        let c_preload = add_k(b"Preload");
        let c_m1 = add_k(b"Music/1");
        let c_m1_w = add_k(b"music_assets_music/1_aaa.bundle");
        let c_m1_a = add_k(b"cridata_remote_assets_criaddressables/music_1.acb_bbb.bundle");
        let c_p1 = add_k(b"Music/MusicPreview_1");
        let c_p1_w = add_k(b"musicpreview_assets_music/musicpreview_1_ccc.bundle");
        let c_p1_a = add_k(b"cridata_remote_assets_criaddressables/musicpreview_1.acb_ddd.bundle");

        let mut c_buckets: Vec<(i32, Vec<i32>)> = vec![
            (c_preload, vec![3]), // bucket 0: Preload -> [MusicPreview_1]
            (c_m1, vec![0]),      // bucket 1: Music/1
            (c_m1_w, vec![1]),    // bucket 2
            (c_m1_a, vec![2]),    // bucket 3
            (c_m1_w, vec![1, 2]), // bucket 4 (dep bucket for Music/1)
            (c_p1, vec![3]),      // bucket 5: Music/MusicPreview_1
            (c_p1_w, vec![4]),    // bucket 6
            (c_p1_a, vec![5]),    // bucket 7
            (c_p1_w, vec![4, 5]), // bucket 8 (dep bucket for MusicPreview_1)
        ];
        let mut bd_c = Vec::new();
        bd_c.extend_from_slice(&(c_buckets.len() as u32).to_le_bytes());
        for (doff, ents) in c_buckets.drain(..) {
            bd_c.extend_from_slice(&doff.to_le_bytes());
            bd_c.extend_from_slice(&(ents.len() as i32).to_le_bytes());
            for e in ents {
                bd_c.extend_from_slice(&e.to_le_bytes());
            }
        }
        let ed_c = write_entries_table(&[
            CatalogEntry { internal_id: 0, provider: 0, dep_key_idx: 4, dep_hash: 1, data_idx: -1, primary_key: 1, resource_type: 0 },
            CatalogEntry { internal_id: 1, provider: 1, dep_key_idx: -1, dep_hash: 0, data_idx: 0, primary_key: 2, resource_type: 1 },
            CatalogEntry { internal_id: 2, provider: 2, dep_key_idx: -1, dep_hash: 0, data_idx: 0, primary_key: 3, resource_type: 1 },
            CatalogEntry { internal_id: 3, provider: 0, dep_key_idx: 8, dep_hash: 2, data_idx: -1, primary_key: 5, resource_type: 0 },
            CatalogEntry { internal_id: 4, provider: 1, dep_key_idx: -1, dep_hash: 0, data_idx: 0, primary_key: 6, resource_type: 1 },
            CatalogEntry { internal_id: 5, provider: 2, dep_key_idx: -1, dep_hash: 0, data_idx: 0, primary_key: 7, resource_type: 1 },
        ]);
        let raw_c = serde_json::to_vec(&serde_json::json!({
            "m_InternalIds": [
                "11#/Music_1.acb",
                "48#/1.bundle",
                "38#/music_1.acb.bundle",
                "12#/MusicPreview_1.acb",
                "49#/musicpreview_1.bundle",
                "38#/musicpreview_1.acb.bundle",
            ],
            "m_KeyDataString": B64.encode(&kd_c),
            "m_BucketDataString": B64.encode(&bd_c),
            "m_EntryDataString": B64.encode(&ed_c),
            "m_ExtraDataString": B64.encode(&[0u8; 4]),
        }))
        .unwrap();

        let md5_mw = "11111111111111111111111111111111";
        let md5_ma = "22222222222222222222222222222222";
        let md5_pw = "33333333333333333333333333333333";
        let md5_pa = "44444444444444444444444444444444";
        let patched_c = patch_catalog_custom_assets(
            &raw_c,
            &[],
            &[],
            &[
                CustomCriCatalogSpec {
                    key: "Music/20001".to_string(),
                    template_key: "Music/1".to_string(),
                    wrapper_file: "20001.bundle".to_string(),
                    wrapper_primary_key: format!("music_assets_music/20001_{md5_mw}.bundle"),
                    wrapper_md5: md5_mw.to_string(),
                    wrapper_bundle_name: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".to_string(),
                    wrapper_size: 3199,
                    acb_file: "music_20001.acb.bundle".to_string(),
                    acb_primary_key: format!(
                        "cridata_remote_assets_criaddressables/music_20001.acb_{md5_ma}.bundle"
                    ),
                    acb_md5: md5_ma.to_string(),
                    acb_bundle_name: "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb".to_string(),
                    acb_size: 5462096,
                    preload: false,
                },
                CustomCriCatalogSpec {
                    key: "Music/MusicPreview_20001".to_string(),
                    template_key: "Music/MusicPreview_1".to_string(),
                    wrapper_file: "musicpreview_20001.bundle".to_string(),
                    wrapper_primary_key: format!(
                        "musicpreview_assets_music/musicpreview_20001_{md5_pw}.bundle"
                    ),
                    wrapper_md5: md5_pw.to_string(),
                    wrapper_bundle_name: "cccccccccccccccccccccccccccccccc".to_string(),
                    wrapper_size: 3202,
                    acb_file: "musicpreview_20001.acb.bundle".to_string(),
                    acb_primary_key: format!(
                        "cridata_remote_assets_criaddressables/musicpreview_20001.acb_{md5_pa}.bundle"
                    ),
                    acb_md5: md5_pa.to_string(),
                    acb_bundle_name: "dddddddddddddddddddddddddddddddd".to_string(),
                    acb_size: 5462096,
                    preload: true,
                },
            ],
        )
        .unwrap()
        .expect("should inject CRI entries");

        let doc_c: serde_json::Value = serde_json::from_slice(&patched_c).unwrap();
        let kd_c2 = B64.decode(doc_c["m_KeyDataString"].as_str().unwrap()).unwrap();
        let bd_c2 = B64.decode(doc_c["m_BucketDataString"].as_str().unwrap()).unwrap();
        let ed_c2 = B64.decode(doc_c["m_EntryDataString"].as_str().unwrap()).unwrap();
        let ents_c2 = read_entries_table(&ed_c2).unwrap();
        let buckets_c2 = decode_buckets_with_keys(&kd_c2, &bd_c2);
        // Music/20001 -> wrap[6], acb[7], asset[8] (NOT in Preload)
        // Music/MusicPreview_20001 -> wrap[9], acb[10], asset[11] (IN Preload)
        assert_eq!(ents_c2.len(), 12);
        assert_eq!(buckets_c2[0].0.as_deref(), Some("Preload"));
        assert_eq!(buckets_c2[0].1, vec![3, 11]);
        assert_eq!(
            to_asset_path(buckets_c2[ents_c2[6].primary_key as usize].0.as_deref().unwrap()),
            "music_assets_music/20001.bundle"
        );
        assert_eq!(
            to_asset_path(buckets_c2[ents_c2[7].primary_key as usize].0.as_deref().unwrap()),
            "cridata_remote_assets_criaddressables/music_20001.acb.bundle"
        );
        assert_eq!(
            to_asset_path(buckets_c2[ents_c2[9].primary_key as usize].0.as_deref().unwrap()),
            "musicpreview_assets_music/musicpreview_20001.bundle"
        );
        assert_eq!(
            to_asset_path(buckets_c2[ents_c2[10].primary_key as usize].0.as_deref().unwrap()),
            "cridata_remote_assets_criaddressables/musicpreview_20001.acb.bundle"
        );
    }
}
