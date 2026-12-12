use crate::db::{AssetZipEntryRecord, Db};
use anyhow::Result;
use std::io::{BufRead, BufReader};
use std::path::Path;

const INDEX_TSV_BR: &[u8] = include_bytes!("../../assets/prebuilt/index_1.96.0-7.tsv.br");

#[cfg(any(target_os = "android", not(target_os = "ios")))]
const CAT_2D_ANDROID_BR: &[u8] =
    include_bytes!("../../assets/prebuilt/catalog_2d-assets_android.json.br");
#[cfg(any(target_os = "android", not(target_os = "ios")))]
const CAT_2D_ANDROID_HASH: &[u8] =
    include_bytes!("../../assets/prebuilt/catalog_2d-assets_android.hash");
#[cfg(any(target_os = "android", not(target_os = "ios")))]
const CAT_3D_ANDROID_BR: &[u8] =
    include_bytes!("../../assets/prebuilt/catalog_3d-assets_android.json.br");
#[cfg(any(target_os = "android", not(target_os = "ios")))]
const CAT_3D_ANDROID_HASH: &[u8] =
    include_bytes!("../../assets/prebuilt/catalog_3d-assets_android.hash");
#[cfg(any(target_os = "android", not(target_os = "ios")))]
const CAT_CRI_ANDROID_BR: &[u8] =
    include_bytes!("../../assets/prebuilt/catalog_cri-assets_android.json.br");
#[cfg(any(target_os = "android", not(target_os = "ios")))]
const CAT_CRI_ANDROID_HASH: &[u8] =
    include_bytes!("../../assets/prebuilt/catalog_cri-assets_android.hash");

#[cfg(any(target_os = "ios", not(target_os = "android")))]
const CAT_2D_IOS_BR: &[u8] =
    include_bytes!("../../assets/prebuilt/catalog_2d-assets_ios.json.br");
#[cfg(any(target_os = "ios", not(target_os = "android")))]
const CAT_2D_IOS_HASH: &[u8] =
    include_bytes!("../../assets/prebuilt/catalog_2d-assets_ios.hash");
#[cfg(any(target_os = "ios", not(target_os = "android")))]
const CAT_3D_IOS_BR: &[u8] =
    include_bytes!("../../assets/prebuilt/catalog_3d-assets_ios.json.br");
#[cfg(any(target_os = "ios", not(target_os = "android")))]
const CAT_3D_IOS_HASH: &[u8] =
    include_bytes!("../../assets/prebuilt/catalog_3d-assets_ios.hash");
#[cfg(any(target_os = "ios", not(target_os = "android")))]
const CAT_CRI_IOS_BR: &[u8] =
    include_bytes!("../../assets/prebuilt/catalog_cri-assets_ios.json.br");
#[cfg(any(target_os = "ios", not(target_os = "android")))]
const CAT_CRI_IOS_HASH: &[u8] =
    include_bytes!("../../assets/prebuilt/catalog_cri-assets_ios.hash");

pub fn matches_prebuilt_github(repo: &str, tag: &str) -> bool {
    let r = repo.trim();
    let t = tag.trim();
    r.eq_ignore_ascii_case("Ryota537/asset-of-dreams")
        && (t.is_empty() || t.eq_ignore_ascii_case("latest") || t == "1.96.0-7")
}

/// Streams the Brotli-compressed prebuilt index into `db` in bounded batches
/// so memory stays under ~2 MB (safe for iOS NetworkExtension 50 MB Jetsam limit).
pub fn install_prebuilt_index(
    db: &Db,
    source_id: &str,
    platforms: &[String],
) -> Result<usize> {
    let wanted: Vec<String> = platforms.iter().map(|p| p.to_ascii_lowercase()).collect();
    let reader = BufReader::new(brotli::Decompressor::new(INDEX_TSV_BR, 32 * 1024));

    let mut zips: Vec<(String, String, String, String)> = Vec::with_capacity(32);
    let mut batch: Vec<AssetZipEntryRecord> = Vec::with_capacity(2048);
    let mut total = 0usize;

    for line_res in reader.lines() {
        let line = line_res?;
        if line.is_empty() {
            continue;
        }
        let mut parts = line.split('\t');
        match parts.next() {
            Some("Z") => {
                let _idx = parts.next();
                let cat = parts.next().unwrap_or_default().to_string();
                let plat = parts.next().unwrap_or_default().to_string();
                let loc = parts.next().unwrap_or_default().to_string();
                let zname = parts.next().unwrap_or_default().to_string();
                zips.push((cat, plat, loc, zname));
            }
            Some("E") => {
                let Some(zidx_s) = parts.next() else { continue };
                let Ok(zidx) = zidx_s.parse::<usize>() else { continue };
                let Some((cat, plat, loc, zname)) = zips.get(zidx) else { continue };
                if plat != "shared" && !wanted.is_empty() && !wanted.contains(plat) {
                    continue;
                }
                let rel_path = parts.next().unwrap_or_default().to_string();
                let lh_offset = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
                let comp_size = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
                let uncomp_size = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
                let method = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
                let crc32 = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
                batch.push(AssetZipEntryRecord {
                    id: None,
                    source_id: source_id.to_string(),
                    source_kind: "remote".to_string(),
                    category: cat.clone(),
                    platform: plat.clone(),
                    rel_path,
                    zip_location: loc.clone(),
                    zip_name: zname.clone(),
                    lh_offset,
                    comp_size,
                    uncomp_size,
                    method,
                    crc32,
                });
                if batch.len() >= 2048 {
                    db.insert_asset_entries(&batch)?;
                    total += batch.len();
                    batch.clear();
                }
            }
            _ => {}
        }
    }
    if !batch.is_empty() {
        db.insert_asset_entries(&batch)?;
        total += batch.len();
    }
    Ok(total)
}

fn prebuilt_catalog_bytes(kind: &str, platform: &str) -> Option<(&'static [u8], &'static [u8])> {
    match (kind, platform) {
        #[cfg(any(target_os = "android", not(target_os = "ios")))]
        ("2d-assets", "android") => Some((CAT_2D_ANDROID_BR, CAT_2D_ANDROID_HASH)),
        #[cfg(any(target_os = "android", not(target_os = "ios")))]
        ("3d-assets", "android") => Some((CAT_3D_ANDROID_BR, CAT_3D_ANDROID_HASH)),
        #[cfg(any(target_os = "android", not(target_os = "ios")))]
        ("cri-assets", "android") => Some((CAT_CRI_ANDROID_BR, CAT_CRI_ANDROID_HASH)),
        #[cfg(any(target_os = "ios", not(target_os = "android")))]
        ("2d-assets", "ios") => Some((CAT_2D_IOS_BR, CAT_2D_IOS_HASH)),
        #[cfg(any(target_os = "ios", not(target_os = "android")))]
        ("3d-assets", "ios") => Some((CAT_3D_IOS_BR, CAT_3D_IOS_HASH)),
        #[cfg(any(target_os = "ios", not(target_os = "android")))]
        ("cri-assets", "ios") => Some((CAT_CRI_IOS_BR, CAT_CRI_IOS_HASH)),
        _ => None,
    }
}

pub fn install_prebuilt_catalogs(cache_dir: &Path, platforms: &[String]) -> usize {
    let _ = std::fs::create_dir_all(cache_dir);
    let mut installed = 0usize;
    for plat in platforms {
        let p = plat.to_ascii_lowercase();
        for kind in ["2d-assets", "3d-assets", "cri-assets"] {
            let Some((br_bytes, hash_bytes)) = prebuilt_catalog_bytes(kind, &p) else {
                continue;
            };
            let br_dest = cache_dir.join(format!("{kind}_{p}.json.br"));
            let hash_dest = cache_dir.join(format!("{kind}_{p}.hash"));
            let br_part = cache_dir.join(format!("{kind}_{p}.json.br.part"));
            let hash_part = cache_dir.join(format!("{kind}_{p}.hash.part"));
            if std::fs::write(&br_part, br_bytes).is_ok()
                && std::fs::rename(&br_part, &br_dest).is_ok()
                && std::fs::write(&hash_part, hash_bytes).is_ok()
                && std::fs::rename(&hash_part, &hash_dest).is_ok()
            {
                installed += 1;
            }
        }
    }
    installed
}
