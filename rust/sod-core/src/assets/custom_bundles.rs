use crate::assets::criware_audio::{
    build_self_contained_acb_from_template, convert_audio_to_criware, extract_adx_from_awb,
};
use crate::assets::routes::load_unpacked_asset_bytes;
use crate::assets::streamer::AssetStreamer;
use crate::assets::unity_ab::{
    build_custom_cri_wrapper_bundle, build_custom_jacket_bundle, custom_hex32,
};
use crate::config::AppConfig;
use crate::db::Db;
use md5::{Digest as _, Md5};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

#[derive(Debug, Clone)]
pub struct CustomBundleData {
    pub bytes: Vec<u8>,
    pub md5_hex: String,
    pub bundle_name: String,
    pub size: usize,
}

#[derive(Debug, Clone)]
pub struct CustomCriBundlePair {
    pub wrapper: CustomBundleData,
    pub acb: CustomBundleData,
}

fn md5_hex_lower(bytes: &[u8]) -> String {
    hex::encode(Md5::digest(bytes))
}

fn file_mtime(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).ok()?.modified().ok()
}

fn is_cache_fresh(cache_path: &Path, src_path: &Path) -> bool {
    if !cache_path.is_file() {
        return false;
    }
    let Some(cache_t) = file_mtime(cache_path) else {
        return false;
    };
    let Some(src_t) = file_mtime(src_path) else {
        return false;
    };
    cache_t >= src_t
}

pub fn find_custom_cover_file(cfg: &AppConfig, music_id: i64) -> Option<PathBuf> {
    let dir = cfg.custom_charts_dir().join(music_id.to_string());
    for name in ["cover.png", "cover.jpg", "cover.jpeg", "cover.webp"] {
        let p = dir.join(name);
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

async fn find_custom_cover_bytes(cfg: &AppConfig, music_id: i64) -> Option<(PathBuf, Vec<u8>)> {
    let dir = cfg.custom_charts_dir().join(music_id.to_string());
    for name in ["cover.png", "cover.jpg", "cover.jpeg", "cover.webp"] {
        let p = dir.join(name);
        if p.is_file() {
            if let Ok(b) = tokio::fs::read(&p).await {
                if !b.is_empty() {
                    return Some((p, b));
                }
            }
        }
    }
    if cfg.ugc_storage.enabled {
        for name in ["cover.png", "cover.jpg", "cover.jpeg", "cover.webp"] {
            let p = dir.join(name);
            let r2_key = format!("custom_charts/{music_id}/{name}");
            if let Some(b) = crate::assets::ugc_storage::ugc_read_local_or_r2(cfg, &p, &r2_key).await {
                return Some((p, b));
            }
        }
    }
    None
}

pub fn invalidate_custom_bundle_cache(cfg: &AppConfig, music_id: i64) {
    let dir = cfg.custom_charts_dir().join(music_id.to_string());
    for plat in ["ios", "android"] {
        for fname in [
            format!("jacket_{plat}_{music_id}.bundle"),
            format!("music_wrap_{plat}_{music_id}.bundle"),
            format!("musicpreview_wrap_{plat}_{music_id}.bundle"),
        ] {
            let _ = std::fs::remove_file(dir.join(&fname));
            crate::assets::ugc_storage::ugc_delete_bg(
                cfg.ugc_storage.clone(),
                format!("custom_charts/{music_id}/{fname}"),
            );
        }
    }
    for fname in [
        format!("music_{music_id}.acb.bundle"),
        format!("musicpreview_{music_id}.acb.bundle"),
    ] {
        let _ = std::fs::remove_file(dir.join(&fname));
        crate::assets::ugc_storage::ugc_delete_bg(
            cfg.ugc_storage.clone(),
            format!("custom_charts/{music_id}/{fname}"),
        );
    }
}

async fn load_template_asset(
    cfg: &AppConfig,
    streamer: Option<&AssetStreamer>,
    kind: &str,
    plat: &str,
    rel: &str,
) -> Option<Vec<u8>> {
    if let Some(b) = load_unpacked_asset_bytes(cfg, kind, plat, rel).await {
        return Some(b);
    }
    if let Some(st) = streamer {
        if let Ok(Some(entry)) = st.lookup_bundle(kind, plat, rel) {
            if let Ok(b) = st.read_all_bytes_uncached(&entry).await {
                return Some(b);
            }
        }
    }
    None
}

pub async fn ensure_custom_jacket_bundle(
    cfg: &AppConfig,
    streamer: Option<&AssetStreamer>,
    platform: &str,
    music_id: i64,
) -> Option<CustomBundleData> {
    let plat = if platform.eq_ignore_ascii_case("android") {
        "android"
    } else {
        "ios"
    };
    let (cover_path, cover_bytes) = find_custom_cover_bytes(cfg, music_id).await?;
    let out_dir = cfg.custom_charts_dir().join(music_id.to_string());
    let cache_fname = format!("jacket_{plat}_{music_id}.bundle");
    let cache_path = out_dir.join(&cache_fname);
    let r2_cache_key = format!("custom_charts/{music_id}/{cache_fname}");
    let bundle_name = custom_hex32(&format!("sod-jacket-bnd-{music_id}"));

    if is_cache_fresh(&cache_path, &cover_path) {
        if let Some(bytes) = crate::assets::ugc_storage::ugc_read_local_or_r2(cfg, &cache_path, &r2_cache_key).await {
            if !bytes.is_empty() {
                return Some(CustomBundleData {
                    md5_hex: md5_hex_lower(&bytes),
                    bundle_name,
                    size: bytes.len(),
                    bytes,
                });
            }
        }
    }

    let tmpl = load_template_asset(
        cfg,
        streamer,
        "2d-assets",
        plat,
        "jacket_assets_jacket/1.bundle",
    )
    .await?;

    let built = tokio::task::spawn_blocking(move || {
        build_custom_jacket_bundle(&tmpl, &cover_bytes, music_id)
    })
    .await
    .ok()?
    .ok()?;

    let (packed_bytes, packed_bnd_name) = built;
    let _ = tokio::fs::create_dir_all(&out_dir).await;
    let _ = tokio::fs::write(&cache_path, &packed_bytes).await;
    crate::assets::ugc_storage::ugc_put_bytes_bg(
        cfg.ugc_storage.clone(),
        r2_cache_key,
        packed_bytes.clone(),
        Some("application/octet-stream"),
    );

    Some(CustomBundleData {
        md5_hex: md5_hex_lower(&packed_bytes),
        bundle_name: packed_bnd_name,
        size: packed_bytes.len(),
        bytes: packed_bytes,
    })
}

async fn find_or_convert_awb_path(cfg: &AppConfig, db: &Db, music_id: i64) -> Option<PathBuf> {
    let charts_root = cfg.custom_charts_dir();
    if let Ok(Some((_, awb_path))) = db.find_approved_chart_audio_by_music(music_id) {
        let trimmed = awb_path.trim();
        if !trimmed.is_empty() {
            let p = PathBuf::from(trimmed);
            if p.is_file() {
                return Some(p);
            }
            if let Some(r2_key) = crate::assets::ugc_storage::relative_ugc_key(&charts_root, &p, "custom_charts") {
                if crate::assets::ugc_storage::ugc_read_local_or_r2(cfg, &p, &r2_key)
                    .await
                    .is_some()
                {
                    return Some(p);
                }
            }
        }
    }
    let charts_dir = charts_root.join(music_id.to_string());
    let default_awb = charts_dir.join(format!("Music_{music_id}.awb"));
    if default_awb.is_file() {
        return Some(default_awb);
    }
    if cfg.ugc_storage.enabled {
        let r2_key = format!("custom_charts/{music_id}/Music_{music_id}.awb");
        if crate::assets::ugc_storage::ugc_read_local_or_r2(cfg, &default_awb, &r2_key)
            .await
            .is_some()
        {
            return Some(default_awb);
        }
    }
    // Check if an audio source file exists without converted .awb
    if let Ok(entries) = std::fs::read_dir(&charts_dir) {
        for ent in entries.flatten() {
            let p = ent.path();
            if let Some(name) = p.file_name().and_then(|s| s.to_str()) {
                let lower = name.to_ascii_lowercase();
                if lower.starts_with("audio.")
                    || lower.ends_with(".wav")
                    || lower.ends_with(".mp3")
                    || lower.ends_with(".ogg")
                    || lower.ends_with(".flac")
                    || lower.ends_with(".m4a")
                {
                    if let Ok(res) = convert_audio_to_criware(
                        &p,
                        &charts_dir,
                        music_id,
                        &cfg.criware_converter_cmd,
                    ) {
                        let awb = PathBuf::from(res.awb_path);
                        if awb.is_file() {
                            return Some(awb);
                        }
                    }
                }
            }
        }
    }
    None
}

pub async fn ensure_custom_cri_bundles(
    cfg: &AppConfig,
    db: &Db,
    streamer: Option<&AssetStreamer>,
    platform: &str,
    music_id: i64,
    is_preview: bool,
) -> Option<CustomCriBundlePair> {
    let plat = if platform.eq_ignore_ascii_case("android") {
        "android"
    } else {
        "ios"
    };
    let awb_path = find_or_convert_awb_path(cfg, db, music_id).await?;
    let out_dir = cfg.custom_charts_dir().join(music_id.to_string());
    let tag = if is_preview { "preview" } else { "music" };
    let acb_bundle_name = custom_hex32(&format!("sod-{tag}-acb-{music_id}"));
    let wrap_bundle_name = custom_hex32(&format!("sod-{tag}-wrap-{music_id}"));

    let acb_cache_fname = if is_preview {
        format!("musicpreview_{music_id}.acb.bundle")
    } else {
        format!("music_{music_id}.acb.bundle")
    };
    let wrap_cache_fname = if is_preview {
        format!("musicpreview_wrap_{plat}_{music_id}.bundle")
    } else {
        format!("music_wrap_{plat}_{music_id}.bundle")
    };
    let acb_cache_path = out_dir.join(&acb_cache_fname);
    let wrap_cache_path = out_dir.join(&wrap_cache_fname);
    let acb_r2_key = format!("custom_charts/{music_id}/{acb_cache_fname}");
    let wrap_r2_key = format!("custom_charts/{music_id}/{wrap_cache_fname}");

    let acb_bytes = if is_cache_fresh(&acb_cache_path, &awb_path) {
        tokio::fs::read(&acb_cache_path).await.ok()
    } else if !acb_cache_path.is_file() && cfg.ugc_storage.enabled {
        crate::assets::ugc_storage::ugc_read_local_or_r2(cfg, &acb_cache_path, &acb_r2_key).await
    } else {
        None
    };

    let acb_bytes = match acb_bytes {
        Some(b) if !b.is_empty() => b,
        _ => {
            let acb_tmpl_rel = if is_preview {
                "cridata_remote_assets_criaddressables/musicpreview_1.acb.bundle"
            } else {
                "cridata_remote_assets_criaddressables/music_1.acb.bundle"
            };
            let acb_tmpl =
                load_template_asset(cfg, streamer, "cri-assets", plat, acb_tmpl_rel).await?;
            let awb_raw = tokio::fs::read(&awb_path).await.ok()?;
            let built_acb = tokio::task::spawn_blocking(move || -> anyhow::Result<Vec<u8>> {
                let adx = extract_adx_from_awb(&awb_raw)?;
                build_self_contained_acb_from_template(&acb_tmpl, music_id, is_preview, &adx)
            })
            .await
            .ok()?
            .ok()?;
            let _ = tokio::fs::create_dir_all(&out_dir).await;
            let _ = tokio::fs::write(&acb_cache_path, &built_acb).await;
            crate::assets::ugc_storage::ugc_put_bytes_bg(
                cfg.ugc_storage.clone(),
                acb_r2_key,
                built_acb.clone(),
                Some("application/octet-stream"),
            );
            built_acb
        }
    };

    let wrap_bytes = if is_cache_fresh(&wrap_cache_path, &awb_path) {
        tokio::fs::read(&wrap_cache_path).await.ok()
    } else if !wrap_cache_path.is_file() && cfg.ugc_storage.enabled {
        crate::assets::ugc_storage::ugc_read_local_or_r2(cfg, &wrap_cache_path, &wrap_r2_key).await
    } else {
        None
    };

    let (wrap_bytes, resolved_wrap_name) = match wrap_bytes {
        Some(b) if !b.is_empty() => (b, wrap_bundle_name),
        _ => {
            let wrap_tmpl_rel = if is_preview {
                "musicpreview_assets_music/musicpreview_1.bundle"
            } else {
                "music_assets_music/1.bundle"
            };
            let wrap_tmpl =
                load_template_asset(cfg, streamer, "cri-assets", plat, wrap_tmpl_rel).await?;
            let acb_bnd_clone = acb_bundle_name.clone();
            let built_wrap = tokio::task::spawn_blocking(move || {
                build_custom_cri_wrapper_bundle(&wrap_tmpl, music_id, is_preview, &acb_bnd_clone)
            })
            .await
            .ok()?
            .ok()?;
            let _ = tokio::fs::create_dir_all(&out_dir).await;
            let _ = tokio::fs::write(&wrap_cache_path, &built_wrap.0).await;
            crate::assets::ugc_storage::ugc_put_bytes_bg(
                cfg.ugc_storage.clone(),
                wrap_r2_key,
                built_wrap.0.clone(),
                Some("application/octet-stream"),
            );
            built_wrap
        }
    };

    Some(CustomCriBundlePair {
        wrapper: CustomBundleData {
            md5_hex: md5_hex_lower(&wrap_bytes),
            bundle_name: resolved_wrap_name,
            size: wrap_bytes.len(),
            bytes: wrap_bytes,
        },
        acb: CustomBundleData {
            md5_hex: md5_hex_lower(&acb_bytes),
            bundle_name: acb_bundle_name,
            size: acb_bytes.len(),
            bytes: acb_bytes,
        },
    })
}
