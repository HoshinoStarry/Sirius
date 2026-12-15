use crate::assets::catalog::{content_md5, CatalogService};
use crate::assets::masterdata::MasterDataStore;
use crate::assets::remote_storage::{
    build_webdav_redirect_url, fetch_s3_asset, fetch_webdav_asset, resolve_safe_local_path,
};
use crate::assets::streamer::AssetStreamer;
use crate::config::AppConfig;
use crate::db::Db;
use crate::log_bus::LogBus;
use axum::body::Body;
use axum::extract::{Path as AxumPath, Request, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::Router;
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use tokio::sync::RwLock;

#[derive(Clone)]
pub struct AssetRouterState {
    pub config: Arc<RwLock<AppConfig>>,
    pub db: Db,
    pub streamer: AssetStreamer,
    pub catalog: CatalogService,
    pub masterdata: MasterDataStore,
    pub logs: LogBus,
    pub local_assets_dir: Option<PathBuf>,
}

fn resolve_safe_rel(base: &Path, rel: &str) -> Option<PathBuf> {
    let trimmed = rel.trim_start_matches('/');
    if trimmed.is_empty() {
        return None;
    }
    let mut path = base.to_path_buf();
    for comp in Path::new(trimmed).components() {
        match comp {
            Component::Normal(seg) => path.push(seg),
            _ => return None,
        }
    }
    Some(path)
}

fn is_hop_by_hop(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "host" | "content-length" | "transfer-encoding" | "connection" | "keep-alive" | "upgrade"
    )
}

async fn remote_asset_forward_mw(
    State(st): State<AssetRouterState>,
    req: Request,
    next: Next,
) -> Response {
    let path = req.uri().path().to_string();
    if path.starts_with("/production/") || path.starts_with("/master-data/") {
        let rf = st.config.read().await.remote_forward.clone();
        if rf.enabled && rf.forward_assets {
            let raw_base = if !rf.asset_url.trim().is_empty() {
                rf.asset_url.trim()
            } else {
                rf.api_url.trim()
            };
            let base = raw_base.trim_end_matches('/');
            if !base.is_empty() {
                let pq = req
                    .uri()
                    .path_and_query()
                    .map(|x| x.as_str())
                    .unwrap_or(&path);
                let target_url = format!("{base}{pq}");
                let method = req.method().clone();
                let headers = req.headers().clone();
                let Ok(client) = reqwest::Client::builder()
                    .danger_accept_invalid_certs(rf.allow_insecure_tls)
                    .build()
                else {
                    return StatusCode::BAD_GATEWAY.into_response();
                };
                let mut builder = client.request(method, &target_url);
                for (k, v) in headers.iter() {
                    if !is_hop_by_hop(k.as_str()) {
                        builder = builder.header(k, v);
                    }
                }
                match builder.send().await {
                    Ok(resp) => {
                        let status = resp.status();
                        let mut out_headers = HeaderMap::new();
                        for (k, v) in resp.headers().iter() {
                            if !is_hop_by_hop(k.as_str()) {
                                out_headers.insert(k.clone(), v.clone());
                            }
                        }
                        if let Some(cl) = resp.content_length() {
                            if let Ok(v) = HeaderValue::from_str(&cl.to_string()) {
                                out_headers.insert(header::CONTENT_LENGTH, v);
                            }
                        }
                        let stream = resp.bytes_stream();
                        return (status, out_headers, Body::from_stream(stream)).into_response();
                    }
                    Err(e) => {
                        st.logs.warn("assets", format!("远程资源转发失败 {target_url}: {e}"));
                        return StatusCode::BAD_GATEWAY.into_response();
                    }
                }
            }
        }
    }
    next.run(req).await
}

fn is_cf_origin_fallback(headers: &HeaderMap) -> bool {
    headers.get("x-sod-cf-origin").is_some()
}

fn redirect_response(location: String) -> Response {
    let mut headers = HeaderMap::new();
    if let Ok(v) = HeaderValue::from_str(&location) {
        headers.insert(header::LOCATION, v);
    }
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("public, max-age=3600"),
    );
    (StatusCode::FOUND, headers).into_response()
}

fn stream_reqwest_response(resp: reqwest::Response) -> Response {
    let mut headers = HeaderMap::new();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/octet-stream"),
    );
    if let Some(len) = resp.content_length() {
        if let Ok(v) = HeaderValue::from_str(&len.to_string()) {
            headers.insert(header::CONTENT_LENGTH, v);
        }
    }
    (StatusCode::OK, headers, Body::from_stream(resp.bytes_stream())).into_response()
}

async fn try_read_local_parts(base: &Path, parts: &[&str]) -> Option<Vec<u8>> {
    let mut path = base.to_path_buf();
    for part in parts {
        let trimmed = part.trim_matches('/');
        if trimmed.is_empty() {
            continue;
        }
        for comp in Path::new(trimmed).components() {
            match comp {
                Component::Normal(seg) => path.push(seg),
                _ => return None,
            }
        }
    }
    if tokio::fs::metadata(&path)
        .await
        .map(|m| m.is_file())
        .unwrap_or(false)
    {
        tokio::fs::read(&path).await.ok()
    } else {
        None
    }
}

async fn try_read_local_asset(
    cfg: &AppConfig,
    fallback_dir: Option<&PathBuf>,
    parts: &[&str],
) -> Option<Vec<u8>> {
    if let Some(p) = resolve_safe_local_path(&cfg.local_assets_dir, parts) {
        if tokio::fs::metadata(&p)
            .await
            .map(|m| m.is_file())
            .unwrap_or(false)
        {
            if let Ok(bytes) = tokio::fs::read(&p).await {
                return Some(bytes);
            }
        }
    }
    if let Some(base) = fallback_dir {
        return try_read_local_parts(base, parts).await;
    }
    None
}

pub async fn load_unpacked_asset_bytes(
    cfg: &AppConfig,
    category: &str,
    platform: &str,
    rel_path: &str,
) -> Option<Vec<u8>> {
    let rel = rel_path.trim_start_matches('/');
    let plat = platform.to_ascii_lowercase();
    let alt_plat = if plat == "android" { "ios" } else { "android" };
    let candidates: [&[&str]; 6] = [
        &[category, plat.as_str(), rel],
        &[category, alt_plat, rel],
        &["production", category, plat.as_str(), rel],
        &["production", category, alt_plat, rel],
        &[category, rel],
        &["production", category, rel],
    ];
    try_fetch_unpacked_bytes(cfg, None, &candidates).await
}

async fn try_fetch_unpacked_bytes(
    cfg: &AppConfig,
    fallback_dir: Option<&PathBuf>,
    candidates: &[&[&str]],
) -> Option<Vec<u8>> {
    for parts in candidates {
        if let Some(bytes) = try_read_local_asset(cfg, fallback_dir, parts).await {
            return Some(bytes);
        }
    }
    if cfg.webdav_assets.enabled {
        for parts in candidates {
            if let Some(resp) = fetch_webdav_asset(&cfg.webdav_assets, parts).await {
                if let Ok(bytes) = resp.bytes().await {
                    return Some(bytes.to_vec());
                }
            }
        }
    }
    if cfg.s3_assets.enabled {
        for parts in candidates {
            if let Some(resp) = fetch_s3_asset(&cfg.s3_assets, parts).await {
                if let Ok(bytes) = resp.bytes().await {
                    return Some(bytes.to_vec());
                }
            }
        }
    }
    None
}

async fn try_fetch_remote_unpacked(cfg: &AppConfig, candidates: &[&[&str]]) -> Option<Response> {
    if cfg.webdav_assets.enabled {
        for parts in candidates {
            if let Some(resp) = fetch_webdav_asset(&cfg.webdav_assets, parts).await {
                return Some(stream_reqwest_response(resp));
            }
        }
    }
    if cfg.s3_assets.enabled {
        for parts in candidates {
            if let Some(resp) = fetch_s3_asset(&cfg.s3_assets, parts).await {
                return Some(stream_reqwest_response(resp));
            }
        }
    }
    None
}

async fn try_read_local_bundle(
    cfg: &AppConfig,
    fallback_dir: Option<&PathBuf>,
    kind: &str,
    platform: &str,
    rel: &str,
) -> Option<Vec<u8>> {
    let plat = platform.to_ascii_lowercase();
    if let Some(bytes) = try_read_local_asset(cfg, fallback_dir, &[kind, &plat, rel]).await {
        return Some(bytes);
    }
    for k in ["2d-assets", "3d-assets", "cri-assets"] {
        if k != kind {
            if let Some(bytes) = try_read_local_asset(cfg, fallback_dir, &[k, &plat, rel]).await {
                return Some(bytes);
            }
        }
    }
    None
}

pub fn router(state: AssetRouterState) -> Router {
    Router::new()
        .route("/static/*filepath", get(serve_static_upload))
        .route(
            "/production/Notations/:music_id/:filename",
            get(asset_notation),
        )
        .route(
            "/production/static-assets/*filepath",
            get(asset_static_content),
        )
        .route(
            "/production/scenes/*filepath",
            get(asset_scene_content),
        )
        .route("/photos/*filepath", get(asset_photo_content))
        .route("/production/photos/*filepath", get(asset_photo_content))
        .route(
            "/production/:kind/:platform/:version/*filepath",
            get(asset_production),
        )
        .route("/master-data/production/*path", get(master_data_blob))
        .layer(middleware::from_fn_with_state(
            state.clone(),
            remote_asset_forward_mw,
        ))
        .with_state(state)
}

fn octet_bytes_response(body: Vec<u8>, md5_b64: &str) -> Response {
    let mut headers = HeaderMap::new();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/octet-stream"),
    );
    if let Ok(v) = HeaderValue::from_str(md5_b64) {
        headers.insert("Content-MD5", v);
    }
    headers.insert(
        header::CONTENT_LENGTH,
        HeaderValue::from_str(&body.len().to_string()).unwrap(),
    );
    (StatusCode::OK, headers, Body::from(body)).into_response()
}

fn stream_response(len: u64, stream: crate::assets::streamer::ByteStream) -> Response {
    let mut headers = HeaderMap::new();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/octet-stream"),
    );
    headers.insert(
        header::CONTENT_LENGTH,
        HeaderValue::from_str(&len.to_string()).unwrap(),
    );
    (StatusCode::OK, headers, Body::from_stream(stream)).into_response()
}

fn build_custom_music_config_enc(cue_name: &str, delay_seconds: f64) -> anyhow::Result<Vec<u8>> {
    let csv = format!(
        "CueSheetName,CueName,DelaySeconds,CueSheetDirectory\r\nMusic,{cue_name},{delay_seconds:.3},Game "
    );
    crate::server::helpers::crypto::encrypt_aes(
        csv.as_bytes(),
        crate::server::helpers::crypto::MUSIC_CONFIG_KEY,
        None,
    )
}

fn extract_custom_music_config_delay(music_override_json: &str) -> Option<f64> {
    let val: serde_json::Value = serde_json::from_str(music_override_json).ok()?;
    for key in ["delay_seconds", "DelaySeconds", "delayStartSeconds"] {
        if let Some(v) = val.get(key) {
            if let Some(n) = v.as_f64() {
                return Some(n);
            }
            if let Some(s) = v.as_str() {
                if let Ok(n) = s.trim().parse::<f64>() {
                    return Some(n);
                }
            }
        }
    }
    None
}

async fn asset_notation(
    State(st): State<AssetRouterState>,
    headers: HeaderMap,
    AxumPath((music_id, filename)): AxumPath<(String, String)>,
) -> Response {
    let cfg = st.config.read().await.clone();
    let rel = format!("{music_id}/{filename}");

    // 1) Approved & enabled custom chart DB override
    if let Ok(mid) = music_id.parse::<i64>() {
        if let Ok(Some(custom)) = st.db.find_enabled_custom_chart(mid, &filename) {
            let custom_path = Path::new(&custom.file_path);
            let r2_key = crate::assets::ugc_storage::relative_ugc_key(
                &cfg.custom_charts_dir(),
                custom_path,
                "custom_charts",
            )
            .unwrap_or_else(|| format!("custom_charts/{mid}/{filename}"));
            if let Some(bytes) =
                crate::assets::ugc_storage::ugc_read_local_or_r2(&cfg, custom_path, &r2_key).await
            {
                let mut headers = HeaderMap::new();
                headers.insert(
                    header::CONTENT_TYPE,
                    HeaderValue::from_static("application/octet-stream"),
                );
                headers.insert(
                    "X-Sod-Source",
                    HeaderValue::from_static("custom-chart"),
                );
                headers.insert(
                    header::CONTENT_LENGTH,
                    HeaderValue::from_str(&bytes.len().to_string()).unwrap(),
                );
                st.logs.info(
                    "assets",
                    format!("下发自制谱 Notations/{rel} ({} B)", bytes.len()),
                );
                return (StatusCode::OK, headers, Body::from(bytes)).into_response();
            }
        }
        if mid > 0 && filename.eq_ignore_ascii_case("music_config.enc") {
            let charts = st.db.list_approved_enabled_custom_charts().unwrap_or_default();
            if let Some(matched) = charts.iter().find(|c| c.music_id == mid) {
                let custom_dir = cfg.custom_charts_dir().join(mid.to_string());
                let custom_cfg_path = custom_dir.join("music_config.enc");
                let bytes_opt = if custom_cfg_path.is_file() {
                    tokio::fs::read(&custom_cfg_path)
                        .await
                        .ok()
                        .map(|b| (b, "disk".to_string(), 0.0_f64))
                } else {
                    let has_db_audio = st
                        .db
                        .find_approved_chart_audio_by_music(mid)
                        .ok()
                        .flatten()
                        .map(|(acb, awb)| {
                            (!acb.trim().is_empty() && Path::new(acb.trim()).is_file())
                                || (!awb.trim().is_empty() && Path::new(awb.trim()).is_file())
                        })
                        .unwrap_or(false);
                    let has_custom_audio = has_db_audio
                        || custom_dir.join(format!("music_{mid}.acb.bundle")).is_file()
                        || custom_dir.join(format!("Music_{mid}.awb")).is_file();
                    let cue_name = if has_custom_audio {
                        mid.to_string()
                    } else {
                        "1".to_string()
                    };
                    let delay_seconds = charts
                        .iter()
                        .filter(|c| c.music_id == mid)
                        .find_map(|c| extract_custom_music_config_delay(&c.music_override_json))
                        .or_else(|| extract_custom_music_config_delay(&matched.music_override_json))
                        .unwrap_or(if has_custom_audio { 0.0 } else { 3.019 });
                    build_custom_music_config_enc(&cue_name, delay_seconds)
                        .ok()
                        .map(|b| (b, cue_name, delay_seconds))
                };
                if let Some((bytes, cue_name, delay_seconds)) = bytes_opt {
                    let md5 = content_md5(&bytes);
                    let mut headers = HeaderMap::new();
                    headers.insert(
                        header::CONTENT_TYPE,
                        HeaderValue::from_static("application/octet-stream"),
                    );
                    if let Ok(v) = HeaderValue::from_str(&md5) {
                        headers.insert("Content-MD5", v);
                    }
                    headers.insert(
                        "X-Sod-Source",
                        HeaderValue::from_static("custom-chart-config"),
                    );
                    headers.insert(
                        header::CONTENT_LENGTH,
                        HeaderValue::from_str(&bytes.len().to_string()).unwrap(),
                    );
                    st.logs.info(
                        "assets",
                        format!(
                            "下发自制谱 music_config.enc Notations/{rel} (cue={cue_name}, delay={delay_seconds:.3})"
                        ),
                    );
                    return (StatusCode::OK, headers, Body::from(bytes)).into_response();
                }
            }
        }
    }

    // 2) Dynamic local_assets_dir + fallback st.local_assets_dir
    let parts = ["Notations", music_id.as_str(), filename.as_str()];
    if let Some(bytes) = try_read_local_asset(&cfg, st.local_assets_dir.as_ref(), &parts).await {
        let md5 = content_md5(&bytes);
        return octet_bytes_response(bytes, &md5);
    }

    // 3) WebDAV / S3
    if !is_cf_origin_fallback(&headers) {
        if let Some(loc) = build_webdav_redirect_url(&cfg.webdav_assets, &parts) {
            return redirect_response(loc);
        }
        if let Some(resp) = try_fetch_remote_unpacked(
            &cfg,
            &[
                &parts,
                &["production", "Notations", music_id.as_str(), filename.as_str()],
            ],
        )
        .await
        {
            return resp;
        }
    }

    // 4) ZIP streaming (only if enabled)
    if cfg.disable_zip_streaming {
        return StatusCode::NOT_FOUND.into_response();
    }
    match st.streamer.lookup_exact("Notations", "shared", &rel) {
        Ok(Some(entry)) => match st.streamer.open_stream(&entry).await {
            Ok((len, stream)) => stream_response(len, stream),
            Err(e) => {
                st.logs.error("assets", format!("Notations/{rel} 流解压失败: {e}"));
                StatusCode::BAD_GATEWAY.into_response()
            }
        },
        Ok(None) => {
            st.logs.warn("assets", format!("Notations/{rel} 未在索引中找到"));
            StatusCode::NOT_FOUND.into_response()
        }
        Err(e) => {
            st.logs.error("assets", format!("Notations/{rel} 查询错误: {e}"));
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

async fn serve_shared_category(
    st: &AssetRouterState,
    cfg: &AppConfig,
    category: &str,
    filepath: &str,
    is_cf_origin: bool,
) -> Response {
    let rel = filepath.trim_start_matches('/');

    // Dynamic local_assets_dir + fallback st.local_assets_dir
    if let Some(bytes) =
        try_read_local_asset(cfg, st.local_assets_dir.as_ref(), &[category, rel]).await
    {
        let md5 = content_md5(&bytes);
        return octet_bytes_response(bytes, &md5);
    }

    // WebDAV / S3
    if !is_cf_origin {
        if let Some(loc) = build_webdav_redirect_url(&cfg.webdav_assets, &[category, rel]) {
            return redirect_response(loc);
        }
        if let Some(resp) = try_fetch_remote_unpacked(
            cfg,
            &[&[category, rel], &["production", category, rel]],
        )
        .await
        {
            return resp;
        }
    }

    if cfg.disable_zip_streaming {
        return StatusCode::NOT_FOUND.into_response();
    }
    match st.streamer.lookup_exact(category, "shared", rel) {
        Ok(Some(entry)) => match st.streamer.open_stream(&entry).await {
            Ok((len, stream)) => stream_response(len, stream),
            Err(e) => {
                st.logs.error("assets", format!("{category}/{rel} 流解压失败: {e}"));
                StatusCode::BAD_GATEWAY.into_response()
            }
        },
        Ok(None) => {
            st.logs.warn("assets", format!("{category}/{rel} 未在索引中找到"));
            StatusCode::NOT_FOUND.into_response()
        }
        Err(e) => {
            st.logs.error("assets", format!("{category}/{rel} 查询错误: {e}"));
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

fn image_mime_for_path(path_or_name: &str) -> &'static str {
    let lower = path_or_name.to_ascii_lowercase();
    if lower.ends_with(".png") {
        "image/png"
    } else if lower.ends_with(".jpg") || lower.ends_with(".jpeg") {
        "image/jpeg"
    } else if lower.ends_with(".webp") {
        "image/webp"
    } else if lower.ends_with(".gif") {
        "image/gif"
    } else if lower.ends_with(".svg") {
        "image/svg+xml"
    } else if lower.ends_with(".json") {
        "application/json"
    } else if lower.ends_with(".txt") {
        "text/plain; charset=utf-8"
    } else {
        "application/octet-stream"
    }
}

async fn try_read_static_upload_file(
    cfg: &AppConfig,
    static_dir: &Path,
    candidate_rel: &str,
) -> Option<(Vec<u8>, String)> {
    let rel = candidate_rel.trim_start_matches('/');
    if rel.is_empty() {
        return None;
    }
    let raw_path = resolve_safe_rel(static_dir, rel)?;
    let r2_raw_key = format!("static_uploads/{rel}");
    if let Some(bytes) =
        crate::assets::ugc_storage::ugc_read_local_or_r2(cfg, &raw_path, &r2_raw_key).await
    {
        return Some((bytes, rel.to_string()));
    }
    let lower_rel = rel.to_ascii_lowercase();
    if !lower_rel.ends_with(".gz") {
        if let Some(gz_path) = resolve_safe_rel(static_dir, &format!("{rel}.gz")) {
            let r2_gz_key = format!("static_uploads/{rel}.gz");
            if let Some(gz_bytes) =
                crate::assets::ugc_storage::ugc_read_local_or_r2(cfg, &gz_path, &r2_gz_key).await
            {
                let mut dec = flate2::read::GzDecoder::new(&gz_bytes[..]);
                let mut out = Vec::new();
                if dec.read_to_end(&mut out).is_ok() {
                    return Some((out, rel.to_string()));
                }
                return Some((gz_bytes, format!("{rel}.gz")));
            }
        }
    }
    // Case-insensitive filename fallback on Linux ext4
    let parent = raw_path.parent()?;
    let target_name = raw_path.file_name()?.to_string_lossy().to_ascii_lowercase();
    let target_gz = format!("{target_name}.gz");
    if let Ok(mut rd) = tokio::fs::read_dir(parent).await {
        while let Ok(Some(ent)) = rd.next_entry().await {
            let fname = ent.file_name().to_string_lossy().to_string();
            let f_lower = fname.to_ascii_lowercase();
            if f_lower == target_name {
                if let Ok(bytes) = tokio::fs::read(ent.path()).await {
                    return Some((bytes, fname));
                }
            } else if !lower_rel.ends_with(".gz") && f_lower == target_gz {
                if let Ok(gz_bytes) = tokio::fs::read(ent.path()).await {
                    let mut dec = flate2::read::GzDecoder::new(&gz_bytes[..]);
                    let mut out = Vec::new();
                    if dec.read_to_end(&mut out).is_ok() {
                        let stripped = fname[..fname.len() - 3].to_string();
                        return Some((out, stripped));
                    }
                }
            }
        }
    }
    None
}

async fn serve_static_upload(
    State(st): State<AssetRouterState>,
    AxumPath(filepath): AxumPath<String>,
) -> Response {
    let cfg = st.config.read().await.clone();
    let static_dir = cfg.static_uploads_dir();
    if let Some((bytes, matched_name)) = try_read_static_upload_file(&cfg, &static_dir, &filepath).await {
        let mut headers = HeaderMap::new();
        headers.insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static(image_mime_for_path(&matched_name)),
        );
        headers.insert(
            header::CACHE_CONTROL,
            HeaderValue::from_static("public, max-age=86400"),
        );
        headers.insert(
            header::ACCESS_CONTROL_ALLOW_ORIGIN,
            HeaderValue::from_static("*"),
        );
        if let Ok(v) = HeaderValue::from_str(&bytes.len().to_string()) {
            headers.insert(header::CONTENT_LENGTH, v);
        }
        return (StatusCode::OK, headers, Body::from(bytes)).into_response();
    }
    StatusCode::NOT_FOUND.into_response()
}

fn static_upload_candidates(rel: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut push = |s: String| {
        let trimmed = s.trim_start_matches('/').to_string();
        if !trimmed.is_empty() && !out.contains(&trimmed) {
            out.push(trimmed);
        }
    };
    push(rel.to_string());
    let mut stripped = rel;
    for prefix in [
        "Resources/Textures/Banners/Information/",
        "Resources/Textures/Banners/Notification/",
        "Resources/Textures/Banners/Event/",
        "Resources/Textures/Banners/Gacha/",
        "Resources/Textures/Banners/",
    ] {
        if let Some(s) = stripped.strip_prefix(prefix) {
            stripped = s;
            push(s.to_string());
            break;
        }
    }
    if let Some(base) = stripped.rsplit('/').next() {
        push(base.to_string());
        let base_lower = base.to_ascii_lowercase();
        for ext in [
            ".png.png", ".jpg.png", ".jpeg.png", ".webp.png",
            ".png.astc.gz", ".jpg.astc.gz", ".jpeg.astc.gz", ".webp.astc.gz",
            ".astc.gz", ".astc", ".png", ".jpg", ".jpeg", ".webp",
        ] {
            if base_lower.ends_with(ext) && base.len() > ext.len() {
                let stem = &base[..base.len() - ext.len()];
                push(stem.to_string());
                for alt in [".png", ".jpg", ".jpeg", ".webp", ".astc.gz", ".astc"] {
                    push(format!("{stem}{alt}"));
                }
            }
        }
    }
    out
}

fn octet_or_image_response(bytes: Vec<u8>, matched_name: &str) -> Response {
    let md5 = content_md5(&bytes);
    let mime = image_mime_for_path(matched_name);
    let mut headers = HeaderMap::new();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(mime));
    if let Ok(v) = HeaderValue::from_str(&md5) {
        headers.insert("Content-MD5", v);
    }
    if let Ok(v) = HeaderValue::from_str(&bytes.len().to_string()) {
        headers.insert(header::CONTENT_LENGTH, v);
    }
    (StatusCode::OK, headers, Body::from(bytes)).into_response()
}

async fn asset_static_content(
    State(st): State<AssetRouterState>,
    headers: HeaderMap,
    AxumPath(filepath): AxumPath<String>,
) -> Response {
    let is_cf_origin = is_cf_origin_fallback(&headers);
    let cfg = st.config.read().await.clone();
    let static_dir = cfg.static_uploads_dir();
    let rel = filepath.trim_start_matches('/');
    let rel_lower = rel.to_ascii_lowercase();
    let wants_astc_gz = rel_lower.ends_with(".astc.gz");
    let wants_astc_raw = !wants_astc_gz && rel_lower.ends_with(".astc");
    let candidates = static_upload_candidates(rel);

    if wants_astc_gz || wants_astc_raw {
        // 1. Check pre-encoded <stem>.astc.gz or <stem>.astc in static_uploads
        for cand in &candidates {
            let cl = cand.to_ascii_lowercase();
            if cl.ends_with(".astc.gz") || cl.ends_with(".astc") {
                if let Some((bytes, matched)) = try_read_static_upload_file(&cfg, &static_dir, cand).await {
                    if wants_astc_gz && matched.to_ascii_lowercase().ends_with(".astc.gz") {
                        return octet_or_image_response(bytes, "banner.astc.gz");
                    }
                    if wants_astc_raw && matched.to_ascii_lowercase().ends_with(".astc") {
                        return octet_or_image_response(bytes, "banner.astc");
                    }
                }
            }
        }
        // 2. Transcode matching uploaded image (.png/.jpg/.jpeg/.webp) on-demand & cache .astc.gz
        for cand in &candidates {
            let cl = cand.to_ascii_lowercase();
            if cl.ends_with(".png") || cl.ends_with(".jpg") || cl.ends_with(".jpeg") || cl.ends_with(".webp") {
                if let Some((img_bytes, matched)) = try_read_static_upload_file(&cfg, &static_dir, cand).await {
                    if let Ok(astc_gz) =
                        crate::assets::astc_encode::encode_image_bytes_to_astc_gz(&img_bytes, 1024)
                    {
                        if let Some(stem_end) = matched.rfind('.') {
                            let stem = &matched[..stem_end];
                            let astc_name = format!("{stem}.astc.gz");
                            let _ = tokio::fs::write(static_dir.join(&astc_name), &astc_gz).await;
                            crate::assets::ugc_storage::ugc_put_bytes_bg(
                                cfg.ugc_storage.clone(),
                                format!("static_uploads/{astc_name}"),
                                astc_gz.clone(),
                                Some("application/octet-stream"),
                            );
                        }
                        if wants_astc_gz {
                            return octet_or_image_response(astc_gz, "banner.astc.gz");
                        }
                        let mut dec = flate2::read::GzDecoder::new(&astc_gz[..]);
                        let mut raw_astc = Vec::new();
                        if dec.read_to_end(&mut raw_astc).is_ok() {
                            return octet_or_image_response(raw_astc, "banner.astc");
                        }
                    }
                }
            }
        }
        // 3. Transcode virtual game_{kind}_{id} asset image on demand
        for cand in &candidates {
            let stem = strip_virtual_ext(cand);
            if let Some(rest) = stem.strip_prefix("game_") {
                if let Some((kind, id)) = rest.split_once('_') {
                    if let Some(png_bytes) =
                        crate::assets::unity_ab::render_game_image_png(&cfg, &st.db, kind, id, 0, 1024, "ios")
                            .await
                    {
                        if let Ok(astc_gz) =
                            crate::assets::astc_encode::encode_image_bytes_to_astc_gz(&png_bytes, 1024)
                        {
                            if wants_astc_gz {
                                return octet_or_image_response(astc_gz, "banner.astc.gz");
                            }
                            let mut dec = flate2::read::GzDecoder::new(&astc_gz[..]);
                            let mut raw_astc = Vec::new();
                            if dec.read_to_end(&mut raw_astc).is_ok() {
                                return octet_or_image_response(raw_astc, "banner.astc");
                            }
                        }
                    }
                }
            }
        }
        return serve_shared_category(&st, &cfg, "static-assets", &filepath, is_cf_origin).await;
    }

    for cand in &candidates {
        let cl = cand.to_ascii_lowercase();
        if cl.ends_with(".astc.gz") || cl.ends_with(".astc") {
            continue;
        }
        if let Some((bytes, matched_name)) = try_read_static_upload_file(&cfg, &static_dir, cand).await {
            return octet_or_image_response(bytes, &matched_name);
        }
    }

    // Virtual game_{kind}_{id} banner lookup (e.g. game_event_20001.png) decoded directly from 2d-assets
    for cand in &candidates {
        let stem = strip_virtual_ext(cand);
        if let Some(rest) = stem.strip_prefix("game_") {
            if let Some((kind, id)) = rest.split_once('_') {
                if let Some(png_bytes) =
                    crate::assets::unity_ab::render_game_image_png(&cfg, &st.db, kind, id, 0, 1024, "ios")
                        .await
                {
                    return octet_or_image_response(png_bytes, "banner.png");
                }
            }
        }
    }

    serve_shared_category(&st, &cfg, "static-assets", &filepath, is_cf_origin).await
}

fn strip_virtual_ext(cand: &str) -> &str {
    let cl = cand.to_ascii_lowercase();
    for ext in [".astc.gz", ".astc", ".png", ".jpg", ".jpeg", ".webp"] {
        if cl.ends_with(ext) && cand.len() > ext.len() {
            return &cand[..cand.len() - ext.len()];
        }
    }
    cand
}

async fn asset_photo_content(
    State(st): State<AssetRouterState>,
    AxumPath(filepath): AxumPath<String>,
) -> Response {
    let cfg = st.config.read().await.clone();
    let photos_dir = cfg.photos_dir();
    let rel = filepath.trim_start_matches('/');
    let stripped = rel.strip_prefix("photos/").unwrap_or(rel);
    let bytes = if let Some(p) = resolve_safe_rel(&photos_dir, rel) {
        let r2_key = format!("photos/{rel}");
        crate::assets::ugc_storage::ugc_read_local_or_r2(&cfg, &p, &r2_key).await
    } else {
        None
    };
    let bytes = match bytes {
        Some(b) => b,
        None => match resolve_safe_rel(&photos_dir, stripped) {
            Some(p) => {
                let r2_key = format!("photos/{stripped}");
                match crate::assets::ugc_storage::ugc_read_local_or_r2(&cfg, &p, &r2_key).await {
                    Some(b) => b,
                    None => return StatusCode::NOT_FOUND.into_response(),
                }
            }
            None => return StatusCode::BAD_REQUEST.into_response(),
        },
    };
    let mime = if rel.ends_with(".png") {
        "image/png"
    } else if rel.ends_with(".jpg") || rel.ends_with(".jpeg") {
        "image/jpeg"
    } else if rel.ends_with(".webp") {
        "image/webp"
    } else {
        "application/octet-stream"
    };
    let mut headers = HeaderMap::new();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(mime));
    headers.insert(
        header::CONTENT_LENGTH,
        HeaderValue::from_str(&bytes.len().to_string()).unwrap(),
    );
    (StatusCode::OK, headers, Body::from(bytes)).into_response()
}

async fn asset_scene_content(
    State(st): State<AssetRouterState>,
    headers: HeaderMap,
    AxumPath(filepath): AxumPath<String>,
) -> Response {
    let cfg = st.config.read().await.clone();
    serve_shared_category(
        &st,
        &cfg,
        "scenes",
        &filepath,
        is_cf_origin_fallback(&headers),
    )
    .await
}

fn extract_criware_music_id_and_ext(rel: &str) -> Option<(i64, &'static str)> {
    let fname = rel.rsplit('/').next().unwrap_or(rel).trim();
    let lower = fname.to_ascii_lowercase();
    let (stem, ext) = if let Some(s) = lower.strip_suffix(".acb") {
        (s, "acb")
    } else if let Some(s) = lower.strip_suffix(".awb") {
        (s, "awb")
    } else {
        return None;
    };
    let num_part = stem.strip_prefix("music_").unwrap_or(stem);
    if num_part.is_empty() || !num_part.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let music_id = num_part.parse::<i64>().ok()?;
    if music_id > 0 {
        Some((music_id, ext))
    } else {
        None
    }
}

async fn try_serve_custom_production_bundle(
    st: &AssetRouterState,
    cfg: &AppConfig,
    kind: &str,
    plat: &str,
    rel: &str,
) -> Option<Response> {
    let is_custom_approved = |mid: i64| -> bool {
        mid > 0
            && st
                .db
                .list_approved_enabled_custom_charts()
                .unwrap_or_default()
                .iter()
                .any(|c| c.music_id == mid)
    };

    if kind.eq_ignore_ascii_case("2d-assets") {
        if let Some(stem) = rel
            .strip_prefix("jacket_assets_jacket/")
            .and_then(|s| s.strip_suffix(".bundle"))
        {
            if let Ok(mid) = stem.parse::<i64>() {
                if is_custom_approved(mid) {
                    if let Some(bnd) = crate::assets::custom_bundles::ensure_custom_jacket_bundle(
                        cfg,
                        Some(&st.streamer),
                        plat,
                        mid,
                    )
                    .await
                    {
                        let md5 = content_md5(&bnd.bytes);
                        st.logs.info(
                            "assets",
                            format!("下发自制曲封面 bundle {rel} ({} B)", bnd.bytes.len()),
                        );
                        return Some(octet_bytes_response(bnd.bytes, &md5));
                    }
                }
            }
        }
    } else if kind.eq_ignore_ascii_case("cri-assets") {
        if let Some(stem) = rel
            .strip_prefix("music_assets_music/")
            .and_then(|s| s.strip_suffix(".bundle"))
        {
            if let Ok(mid) = stem.parse::<i64>() {
                if is_custom_approved(mid) {
                    if let Some(pair) = crate::assets::custom_bundles::ensure_custom_cri_bundles(
                        cfg,
                        &st.db,
                        Some(&st.streamer),
                        plat,
                        mid,
                        false,
                    )
                    .await
                    {
                        let md5 = content_md5(&pair.wrapper.bytes);
                        st.logs.info(
                            "assets",
                            format!("下发自制曲音频入口 bundle {rel} ({} B)", pair.wrapper.bytes.len()),
                        );
                        return Some(octet_bytes_response(pair.wrapper.bytes, &md5));
                    }
                }
            }
        } else if let Some(stem) = rel
            .strip_prefix("musicpreview_assets_music/musicpreview_")
            .and_then(|s| s.strip_suffix(".bundle"))
        {
            if let Ok(mid) = stem.parse::<i64>() {
                if is_custom_approved(mid) {
                    if let Some(pair) = crate::assets::custom_bundles::ensure_custom_cri_bundles(
                        cfg,
                        &st.db,
                        Some(&st.streamer),
                        plat,
                        mid,
                        true,
                    )
                    .await
                    {
                        let md5 = content_md5(&pair.wrapper.bytes);
                        st.logs.info(
                            "assets",
                            format!("下发自制曲试听入口 bundle {rel} ({} B)", pair.wrapper.bytes.len()),
                        );
                        return Some(octet_bytes_response(pair.wrapper.bytes, &md5));
                    }
                }
            }
        } else if let Some(stem) = rel
            .strip_prefix("cridata_remote_assets_criaddressables/music_")
            .and_then(|s| s.strip_suffix(".acb.bundle"))
        {
            if let Ok(mid) = stem.parse::<i64>() {
                if is_custom_approved(mid) {
                    if let Some(pair) = crate::assets::custom_bundles::ensure_custom_cri_bundles(
                        cfg,
                        &st.db,
                        Some(&st.streamer),
                        plat,
                        mid,
                        false,
                    )
                    .await
                    {
                        let md5 = content_md5(&pair.acb.bytes);
                        st.logs.info(
                            "assets",
                            format!("下发自制曲内嵌 ACB {rel} ({} B)", pair.acb.bytes.len()),
                        );
                        return Some(octet_bytes_response(pair.acb.bytes, &md5));
                    }
                }
            }
        } else if let Some(stem) = rel
            .strip_prefix("cridata_remote_assets_criaddressables/musicpreview_")
            .and_then(|s| s.strip_suffix(".acb.bundle"))
        {
            if let Ok(mid) = stem.parse::<i64>() {
                if is_custom_approved(mid) {
                    if let Some(pair) = crate::assets::custom_bundles::ensure_custom_cri_bundles(
                        cfg,
                        &st.db,
                        Some(&st.streamer),
                        plat,
                        mid,
                        true,
                    )
                    .await
                    {
                        let md5 = content_md5(&pair.acb.bytes);
                        st.logs.info(
                            "assets",
                            format!("下发自制曲内嵌试听 ACB {rel} ({} B)", pair.acb.bytes.len()),
                        );
                        return Some(octet_bytes_response(pair.acb.bytes, &md5));
                    }
                }
            }
        }
    }

    None
}

async fn asset_production(
    State(st): State<AssetRouterState>,
    headers: HeaderMap,
    AxumPath((kind, platform, version, filepath)): AxumPath<(String, String, String, String)>,
) -> Response {
    let cfg = st.config.read().await.clone();
    let rel = filepath.trim_start_matches('/');
    let plat = platform.to_ascii_lowercase();

    // 0) Generated custom cover / Criware bundles + raw .acb/.awb overrides
    if let Some(resp) = try_serve_custom_production_bundle(&st, &cfg, &kind, &plat, rel).await {
        return resp;
    }
    if kind.eq_ignore_ascii_case("cri-assets") {
        if let Some((music_id, ext)) = extract_criware_music_id_and_ext(rel) {
            if let Ok(Some((acb_path, awb_path))) = st.db.find_approved_chart_audio_by_music(music_id) {
                let target = if ext == "acb" { acb_path } else { awb_path };
                if !target.trim().is_empty() {
                    let target_path = Path::new(target.trim());
                    let r2_key = crate::assets::ugc_storage::relative_ugc_key(
                        &cfg.custom_charts_dir(),
                        target_path,
                        "custom_charts",
                    )
                    .unwrap_or_else(|| {
                        let fname = target_path
                            .file_name()
                            .and_then(|s| s.to_str())
                            .unwrap_or("audio");
                        format!("custom_charts/{music_id}/{fname}")
                    });
                    if let Some(bytes) =
                        crate::assets::ugc_storage::ugc_read_local_or_r2(&cfg, target_path, &r2_key)
                            .await
                    {
                        let md5 = content_md5(&bytes);
                        st.logs.info(
                            "assets",
                            format!("下发自制谱 Criware 音频 {rel} ({} B)", bytes.len()),
                        );
                        return octet_bytes_response(bytes, &md5);
                    }
                }
            }
        }
    }

    // 1) Dynamic local_assets_dir + fallback st.local_assets_dir (works for bundles AND unpacked catalogs)
    if let Some(bytes) =
        try_read_local_bundle(&cfg, st.local_assets_dir.as_ref(), &kind, &platform, rel).await
    {
        let md5 = content_md5(&bytes);
        return octet_bytes_response(bytes, &md5);
    }

    // 2) WebDAV / S3
    let is_cf_origin = is_cf_origin_fallback(&headers);
    let is_catalog_req = rel.ends_with(".hash") || rel.ends_with(".json.br") || rel.ends_with(".json");
    if !is_cf_origin {
        if !is_catalog_req {
            if let Some(loc) = build_webdav_redirect_url(
                &cfg.webdav_assets,
                &[kind.as_str(), plat.as_str(), rel],
            ) {
                return redirect_response(loc);
            }
        }
        if let Some(resp) = try_fetch_remote_unpacked(
            &cfg,
            &[
                &[kind.as_str(), plat.as_str(), rel],
                &["production", kind.as_str(), plat.as_str(), version.as_str(), rel],
                &["2d-assets", plat.as_str(), rel],
                &["3d-assets", plat.as_str(), rel],
                &["cri-assets", plat.as_str(), rel],
            ],
        )
        .await
        {
            return resp;
        }
    }

    // 3) Unpacked / cached Catalog (.hash / .json.br / .json) — works even with disable_zip_streaming = true
    if rel.ends_with(".hash") {
        if let Ok(Some((body, md5))) = st.catalog.cached_hash(&kind, &platform).await {
            return octet_bytes_response(body, &md5);
        }
        if let Some(bytes) = try_fetch_unpacked_bytes(
            &cfg,
            st.local_assets_dir.as_ref(),
            &[
                &[kind.as_str(), plat.as_str(), "catalog.hash"],
                &[
                    "production",
                    kind.as_str(),
                    plat.as_str(),
                    version.as_str(),
                    "catalog.hash",
                ],
            ],
        )
        .await
        {
            let md5 = content_md5(&bytes);
            return octet_bytes_response(bytes, &md5);
        }
        if let Some(raw) = try_fetch_unpacked_bytes(
            &cfg,
            st.local_assets_dir.as_ref(),
            &[
                &[kind.as_str(), plat.as_str(), "catalog.json"],
                &[
                    "production",
                    kind.as_str(),
                    plat.as_str(),
                    version.as_str(),
                    "catalog.json",
                ],
            ],
        )
        .await
        {
            if let Ok((_, hash_body)) = st
                .catalog
                .build_from_raw_json(&kind, &platform, raw)
                .await
            {
                let md5 = content_md5(&hash_body);
                return octet_bytes_response(hash_body, &md5);
            }
        }
    }
    if rel.ends_with(".json.br") {
        if let Ok(Some((body, md5))) = st.catalog.cached_br(&kind, &platform).await {
            return octet_bytes_response(body, &md5);
        }
        if let Some(bytes) = try_fetch_unpacked_bytes(
            &cfg,
            st.local_assets_dir.as_ref(),
            &[
                &[kind.as_str(), plat.as_str(), "catalog.json.br"],
                &[
                    "production",
                    kind.as_str(),
                    plat.as_str(),
                    version.as_str(),
                    "catalog.json.br",
                ],
            ],
        )
        .await
        {
            let md5 = content_md5(&bytes);
            return octet_bytes_response(bytes, &md5);
        }
        if let Some(raw) = try_fetch_unpacked_bytes(
            &cfg,
            st.local_assets_dir.as_ref(),
            &[
                &[kind.as_str(), plat.as_str(), "catalog.json"],
                &[
                    "production",
                    kind.as_str(),
                    plat.as_str(),
                    version.as_str(),
                    "catalog.json",
                ],
            ],
        )
        .await
        {
            if let Ok((br_body, _)) = st
                .catalog
                .build_from_raw_json(&kind, &platform, raw)
                .await
            {
                let md5 = content_md5(&br_body);
                return octet_bytes_response(br_body, &md5);
            }
        }
    }
    if rel.ends_with(".json") {
        if let Some(bytes) = try_fetch_unpacked_bytes(
            &cfg,
            st.local_assets_dir.as_ref(),
            &[
                &[kind.as_str(), plat.as_str(), "catalog.json"],
                &[
                    "production",
                    kind.as_str(),
                    plat.as_str(),
                    version.as_str(),
                    "catalog.json",
                ],
            ],
        )
        .await
        {
            let md5 = content_md5(&bytes);
            return octet_bytes_response(bytes, &md5);
        }
    }

    // 4) Catalog / ZIP streaming ONLY if !disable_zip_streaming
    if cfg.disable_zip_streaming {
        return StatusCode::NOT_FOUND.into_response();
    }

    if rel.ends_with(".json.br") {
        match st.catalog.catalog_br(&kind, &platform).await {
            Ok(Some((body, md5))) => return octet_bytes_response(body, &md5),
            Ok(None) => return StatusCode::NOT_FOUND.into_response(),
            Err(e) => {
                st.logs.error("assets", format!("catalog.json.br 失败: {e}"));
                return StatusCode::BAD_GATEWAY.into_response();
            }
        }
    }
    if rel.ends_with(".hash") {
        match st.catalog.catalog_hash(&kind, &platform).await {
            Ok(Some((body, md5))) => return octet_bytes_response(body, &md5),
            Ok(None) => return StatusCode::NOT_FOUND.into_response(),
            Err(e) => {
                st.logs.error("assets", format!("catalog.hash 失败: {e}"));
                return StatusCode::BAD_GATEWAY.into_response();
            }
        }
    }

    match st.streamer.lookup_bundle(&kind, &platform, rel) {
        Ok(Some(entry)) => match st.streamer.open_stream(&entry).await {
            Ok((len, stream)) => stream_response(len, stream),
            Err(e) => {
                st.logs.error("assets", format!("bundle {kind}/{platform}/{rel} 流解压失败: {e}"));
                StatusCode::BAD_GATEWAY.into_response()
            }
        },
        Ok(None) => {
            st.logs.warn("assets", format!("bundle {kind}/{platform}/{rel} 未找到"));
            StatusCode::NOT_FOUND.into_response()
        }
        Err(e) => {
            st.logs.error("assets", format!("bundle 查询错误: {e}"));
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

async fn master_data_blob(
    State(st): State<AssetRouterState>,
    AxumPath(path): AxumPath<String>,
) -> Response {
    let cfg = st.config.read().await.clone();
    let rel = path.trim_start_matches('/');

    // 1) Try custom/patched blob (including unpacked fetch via ensure_blob_from_unpacked)
    if cfg.disable_zip_streaming {
        let _ = st.masterdata.ensure_blob_from_unpacked(&cfg).await;
    }
    if st.masterdata.blob_path().is_file() {
        if let Ok(Some(blob_path)) = st.masterdata.ensure_blob_file(&st.db, &st.streamer).await {
            if let Ok(bytes) = tokio::fs::read(&blob_path).await {
                let md5 = content_md5(&bytes);
                return octet_bytes_response(bytes, &md5);
            }
        }
    }

    // 2) Dynamic local_assets_dir / WebDAV / S3
    if !rel.is_empty() {
        for parts in [
            vec!["master-data", "production", rel],
            vec!["masterdata", rel],
            vec![rel],
        ] {
            if let Some(bytes) =
                try_read_local_asset(&cfg, st.local_assets_dir.as_ref(), &parts).await
            {
                let md5 = content_md5(&bytes);
                return octet_bytes_response(bytes, &md5);
            }
        }
        if let Some(resp) = try_fetch_remote_unpacked(
            &cfg,
            &[
                &["master-data", "production", rel],
                &["masterdata", rel],
                &[rel],
            ],
        )
        .await
        {
            return resp;
        }
    }
    if let Some(bytes) =
        try_read_local_asset(&cfg, st.local_assets_dir.as_ref(), &["mastermemory.db"]).await
    {
        let md5 = content_md5(&bytes);
        return octet_bytes_response(bytes, &md5);
    }
    if let Some(resp) = try_fetch_remote_unpacked(&cfg, &[&["mastermemory.db"]]).await {
        return resp;
    }

    // 3) ZIP streaming fallback ONLY if !disable_zip_streaming
    if cfg.disable_zip_streaming {
        return StatusCode::NOT_FOUND.into_response();
    }
    match st.masterdata.ensure_blob_file(&st.db, &st.streamer).await {
        Ok(Some(blob_path)) => match tokio::fs::read(&blob_path).await {
            Ok(bytes) => {
                let md5 = content_md5(&bytes);
                octet_bytes_response(bytes, &md5)
            }
            Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
        },
        Ok(None) => {
            st.logs.warn("assets", "MasterData 未索引，请先同步资源索引");
            StatusCode::NOT_FOUND.into_response()
        }
        Err(e) => {
            st.logs.error("assets", format!("MasterData 打包失败: {e}"));
            StatusCode::BAD_GATEWAY.into_response()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::server::helpers::crypto::{decrypt_aes, MUSIC_CONFIG_KEY};

    #[test]
    fn custom_music_config_enc_roundtrips_with_client_key() {
        let enc = build_custom_music_config_enc("20001", 0.0).unwrap();
        let plain = decrypt_aes(&enc, MUSIC_CONFIG_KEY).unwrap();
        assert_eq!(
            String::from_utf8(plain).unwrap(),
            "CueSheetName,CueName,DelaySeconds,CueSheetDirectory\r\nMusic,20001,0.000,Game "
        );
    }
}
