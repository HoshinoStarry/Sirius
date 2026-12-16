use anyhow::Result;
use sod_core::config::AppConfig;
use sod_core::engine::SodEngine;
use sod_core::server::helpers::game_ops::unlock_all_music_for_user;
use sod_core::vpn::lan_dns::detect_lan_ipv4;
use std::path::PathBuf;

fn arg_val(args: &[String], flag: &str) -> Option<String> {
    args.iter()
        .position(|a| a == flag)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn env_str(key: &str) -> Option<String> {
    std::env::var(key)
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

fn parse_bool(s: &str) -> Option<bool> {
    match s.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => Some(true),
        "0" | "false" | "no" | "off" => Some(false),
        _ => None,
    }
}

fn env_bool(key: &str) -> Option<bool> {
    env_str(key).and_then(|v| parse_bool(&v))
}

fn asset_storage_summary(cfg: &AppConfig) -> String {
    let mut modes = Vec::new();
    if !cfg.local_assets_dir.trim().is_empty() {
        modes.push(format!("本地解压目录 ({})", cfg.local_assets_dir.trim()));
    }
    if cfg.webdav_assets.enabled && !cfg.webdav_assets.base_url.trim().is_empty() {
        modes.push(format!("WebDAV ({})", cfg.webdav_assets.base_url.trim()));
    }
    if cfg.s3_assets.enabled
        && (!cfg.s3_assets.bucket.trim().is_empty()
            || !cfg.s3_assets.public_base_url.trim().is_empty())
    {
        let target = if !cfg.s3_assets.public_base_url.trim().is_empty() {
            cfg.s3_assets.public_base_url.trim()
        } else {
            cfg.s3_assets.bucket.trim()
        };
        modes.push(format!("S3 ({target})"));
    }
    if !cfg.disable_zip_streaming {
        modes.push("ZIP流式".to_string());
    }
    if modes.is_empty() {
        "未配置解压目录/WebDAV/S3 (已禁用 ZIP流式)".to_string()
    } else {
        modes.join(" + ")
    }
}

fn print_help() {
    println!(
        "Sirius · 独立服务端部署版 (sod-server)

用法:
  sod-server [COMMAND] [OPTIONS]

Commands:
  serve              启动服务端与 Flutter Web 管理界面 (默认)
  sync-assets        同步并索引 GitHub Release / 本地 ZIP 资源
  unlock-all-music   对所有现有账号执行一次乐曲全解
  patch-clients      立即执行 Android XAPK/APK 与 iOS IPA 客户端 Patch
  export-db <PATH>   导出一致化 SQLite 快照文件
  status             打印当前配置与数据库状态 JSON

Options / Env:
  --data-dir <DIR>       [SOD_DATA_DIR]         数据目录 (默认 ./sod_data)
  --bind <IP>            [SOD_BIND_ADDR]        监听地址 (默认 0.0.0.0)
  --http-port <PORT>     [SOD_HTTP_PORT]        HTTP & Web 管理端口 (默认 18080)
  --https-port <PORT>    [SOD_HTTPS_PORT]       HTTPS API/资源端口 (默认 18443)
  --realtime-port <PORT> [SOD_REALTIME_PORT]    MagicOnion Realtime 端口 (默认 18444)
  --lan-dns / --no-dns   [SOD_DNS_ENABLED]      启用/关闭内置 DNS 服务 (默认启用)
  --dns-port <PORT>      [SOD_DNS_PORT]         DNS UDP 端口 (默认 5353)
  --public-ip <IP>       [SOD_PUBLIC_IP]        DNS 解析返回的公网/内网 IP
  --unlock-all-music     [SOD_UNLOCK_ALL_MUSIC] 全局自动乐曲全解
  --admin-token <TOK>      [SOD_ADMIN_TOKEN]      /_sod/* 管理接口访问令牌
  --web-dir <DIR>          [SOD_WEB_DIR]          Flutter Web 构建产物目录
  --local-assets-dir <DIR> [SOD_LOCAL_ASSETS_DIR] 本地已解压资源目录 (可选)
  --enable-zip-streaming   [SOD_ENABLE_ZIP_STREAMING] 启用 ZIP 流式索引 (服务端默认禁用)
  --webdav-url <URL>       [SOD_WEBDAV_URL]       WebDAV 资源根 URL (设置即启用)
  --webdav-user <USER>     [SOD_WEBDAV_USER]      WebDAV 用户名
  --webdav-pass <PASS>     [SOD_WEBDAV_PASS]      WebDAV 密码
  --webdav-prefix <PFX>    [SOD_WEBDAV_PREFIX]    WebDAV 路径前缀
  --s3-endpoint <URL>      [SOD_S3_ENDPOINT]      S3 / R2 / MinIO 端点 URL (设置即启用)
  --s3-region <REG>        [SOD_S3_REGION]        S3 Region (默认 auto)
  --s3-bucket <NAME>       [SOD_S3_BUCKET]        S3 Bucket 名称 (设置即启用)
  --s3-prefix <PFX>        [SOD_S3_PREFIX]        S3 对象前缀
  --s3-access-key <AK>     [SOD_S3_ACCESS_KEY]    S3 Access Key ID
  --s3-secret-key <SK>     [SOD_S3_SECRET_KEY]    S3 Secret Access Key
  --s3-path-style <BOOL>   [SOD_S3_PATH_STYLE]    S3 Path-Style 访问 (true/false)
  --s3-public-url <URL>    [SOD_S3_PUBLIC_URL]    S3 公开直链 Base URL (可选)
  --jwt-secret <SEC>       [SOD_JWT_SECRET]       会话 JWT 签名密钥
  --github-mirror <URL>    [SOD_GITHUB_MIRROR]    全局 GitHub 镜像前缀 (空=直连)
  --database-url <URL>     [SOD_DATABASE_URL]     数据库 URL (空=SQLite, mysql://...=MySQL)
  --allow-guest-register   [SOD_ALLOW_GUEST_REGISTER] 允许游戏内游客注册 (默认禁用，强制 Web 引继码+10分钟8位动态密码)
  --sensitive-word-filter <BOOL> [SOD_SENSITIVE_WORD_FILTER] 启用/关闭敏感词过滤 (true/false)
  --sensitive-words-file <PATH>  [SOD_SENSITIVE_WORDS_FILE]  自定义敏感词库 .txt 路径
  --client-packages-dir <DIR>    [SOD_CLIENT_PACKAGES_DIR]   客户端原包放置目录 (默认 <data_dir>/clients/originals)
  --public-api-url <URL>         [SOD_PUBLIC_API_URL]        客户端 Patch 与 /api/Environment 对外 API 地址
  --sync-on-start          [SOD_SYNC_ON_START]    启动时自动后台同步 ZIP 索引 (需启用 ZIP 流式)

patch-clients 子命令参数:
  --api-url <URL>          目标服务端 API 根地址 (默认从 config 探测)
  --support-url <URL>      目标 Support 页面 URL (可选)
  --android <PATH>         指定 Android .xapk/.apk 源文件
  --ios <PATH>             指定 iOS .ipa 源文件
  --out-dir <DIR>          输出目录 (默认 <data_dir>/clients/patched)
"
    );
}

fn main() -> Result<()> {
    tracing_subscriber::fmt().with_env_filter("info").init();

    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "-h" || a == "--help") {
        print_help();
        return Ok(());
    }

    let cmd = args
        .get(1)
        .filter(|s| !s.starts_with('-'))
        .map(String::as_str)
        .unwrap_or("serve");

    let data_dir = arg_val(&args, "--data-dir")
        .or_else(|| env_str("SOD_DATA_DIR"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("./sod_data"));

    let mut cfg = AppConfig::load_or_create(&data_dir)?;
    // Standalone server listens on 0.0.0.0 / LAN ports by default,
    // and defaults to unpacked asset storage (ZIP streaming disabled unless explicitly requested).
    cfg.lan_enabled = true;
    let enable_zip_streaming = args.iter().any(|a| a == "--enable-zip-streaming")
        || env_bool("SOD_ENABLE_ZIP_STREAMING") == Some(true);
    cfg.disable_zip_streaming = !enable_zip_streaming;
    let allow_guest_register = args.iter().any(|a| a == "--allow-guest-register")
        || env_bool("SOD_ALLOW_GUEST_REGISTER") == Some(true);
    cfg.require_web_takeover_login = !allow_guest_register;
    cfg.bind_addr = arg_val(&args, "--bind")
        .or_else(|| env_str("SOD_BIND_ADDR"))
        .unwrap_or_else(|| "0.0.0.0".to_string());

    if let Some(p) = arg_val(&args, "--http-port")
        .or_else(|| env_str("SOD_HTTP_PORT"))
        .and_then(|s| s.parse().ok())
    {
        cfg.lan_http_port = p;
        cfg.http_port = p;
    }
    if let Some(p) = arg_val(&args, "--https-port")
        .or_else(|| env_str("SOD_HTTPS_PORT"))
        .and_then(|s| s.parse().ok())
    {
        cfg.lan_https_port = p;
        cfg.https_port = p;
    }
    if let Some(p) = arg_val(&args, "--realtime-port")
        .or_else(|| env_str("SOD_REALTIME_PORT"))
        .and_then(|s| s.parse().ok())
    {
        cfg.lan_realtime_port = p;
        cfg.realtime_port = p;
    }

    if args.iter().any(|a| a == "--no-dns") || env_bool("SOD_DNS_ENABLED") == Some(false) {
        cfg.lan_dns_port = 0;
    } else if let Some(p) = arg_val(&args, "--dns-port")
        .or_else(|| env_str("SOD_DNS_PORT"))
        .and_then(|s| s.parse().ok())
    {
        cfg.lan_dns_port = p;
    }

    if let Some(ip) = arg_val(&args, "--public-ip").or_else(|| env_str("SOD_PUBLIC_IP")) {
        cfg.lan_ip_override = ip;
    }
    if args.iter().any(|a| a == "--unlock-all-music")
        || env_bool("SOD_UNLOCK_ALL_MUSIC") == Some(true)
    {
        cfg.unlock_all_music = true;
    }
    if let Some(tok) = arg_val(&args, "--admin-token").or_else(|| env_str("SOD_ADMIN_TOKEN")) {
        cfg.admin_token = tok;
    }
    if let Some(wd) = arg_val(&args, "--web-dir").or_else(|| env_str("SOD_WEB_DIR")) {
        cfg.web_dir = wd;
    }
    if let Some(lad) =
        arg_val(&args, "--local-assets-dir").or_else(|| env_str("SOD_LOCAL_ASSETS_DIR"))
    {
        cfg.local_assets_dir = lad;
    }
    if let Some(v) = arg_val(&args, "--webdav-url").or_else(|| env_str("SOD_WEBDAV_URL")) {
        cfg.webdav_assets.base_url = v;
        cfg.webdav_assets.enabled = true;
    }
    if let Some(v) = arg_val(&args, "--webdav-user").or_else(|| env_str("SOD_WEBDAV_USER")) {
        cfg.webdav_assets.username = v;
    }
    if let Some(v) = arg_val(&args, "--webdav-pass").or_else(|| env_str("SOD_WEBDAV_PASS")) {
        cfg.webdav_assets.password = v;
    }
    if let Some(v) = arg_val(&args, "--webdav-prefix").or_else(|| env_str("SOD_WEBDAV_PREFIX")) {
        cfg.webdav_assets.root_prefix = v;
    }
    if let Some(v) = arg_val(&args, "--s3-endpoint").or_else(|| env_str("SOD_S3_ENDPOINT")) {
        cfg.s3_assets.endpoint = v;
        cfg.s3_assets.enabled = true;
    }
    if let Some(v) = arg_val(&args, "--s3-region").or_else(|| env_str("SOD_S3_REGION")) {
        cfg.s3_assets.region = v;
    }
    if let Some(v) = arg_val(&args, "--s3-bucket").or_else(|| env_str("SOD_S3_BUCKET")) {
        cfg.s3_assets.bucket = v;
        cfg.s3_assets.enabled = true;
    }
    if let Some(v) = arg_val(&args, "--s3-prefix").or_else(|| env_str("SOD_S3_PREFIX")) {
        cfg.s3_assets.prefix = v;
    }
    if let Some(v) = arg_val(&args, "--s3-access-key").or_else(|| env_str("SOD_S3_ACCESS_KEY")) {
        cfg.s3_assets.access_key_id = v;
    }
    if let Some(v) = arg_val(&args, "--s3-secret-key").or_else(|| env_str("SOD_S3_SECRET_KEY")) {
        cfg.s3_assets.secret_access_key = v;
    }
    if let Some(ps) = arg_val(&args, "--s3-path-style")
        .and_then(|s| parse_bool(&s))
        .or_else(|| {
            if args.iter().any(|a| a == "--s3-path-style") {
                Some(true)
            } else {
                env_bool("SOD_S3_PATH_STYLE")
            }
        })
    {
        cfg.s3_assets.path_style = ps;
    }
    if let Some(v) = arg_val(&args, "--s3-public-url").or_else(|| env_str("SOD_S3_PUBLIC_URL")) {
        if !v.trim().is_empty() {
            cfg.s3_assets.enabled = true;
        }
        cfg.s3_assets.public_base_url = v;
    }
    if let Some(sec) = arg_val(&args, "--jwt-secret").or_else(|| env_str("SOD_JWT_SECRET")) {
        cfg.jwt_secret = sec;
    }
    if let Some(gm) = arg_val(&args, "--github-mirror").or_else(|| env_str("SOD_GITHUB_MIRROR")) {
        cfg.github_mirror = gm;
    }
    if let Some(db_url) =
        arg_val(&args, "--database-url").or_else(|| env_str("SOD_DATABASE_URL"))
    {
        cfg.database_url = db_url;
    }
    if let Some(sw) = arg_val(&args, "--sensitive-word-filter")
        .and_then(|s| parse_bool(&s))
        .or_else(|| env_bool("SOD_SENSITIVE_WORD_FILTER"))
    {
        cfg.sensitive_word_filter.enabled = sw;
    }
    if let Some(swf) = arg_val(&args, "--sensitive-words-file")
        .or_else(|| env_str("SOD_SENSITIVE_WORDS_FILE"))
    {
        cfg.sensitive_word_filter.extra_words_file = swf;
    }
    if let Some(cpd) = arg_val(&args, "--client-packages-dir")
        .or_else(|| env_str("SOD_CLIENT_PACKAGES_DIR"))
    {
        cfg.client_patcher.originals_dir = cpd;
    }
    if let Some(pau) = arg_val(&args, "--public-api-url")
        .or_else(|| env_str("SOD_PUBLIC_API_URL"))
    {
        cfg.public_api_url = pau;
    }
    cfg.save()?;

    if cmd == "patch-clients" {
        return run_patch_clients_cli(&args, &cfg);
    }

    let sync_on_start = !cfg.disable_zip_streaming
        && (args.iter().any(|a| a == "--sync-on-start")
            || env_bool("SOD_SYNC_ON_START") == Some(true));
    let asset_mode = asset_storage_summary(&cfg);
    let require_web_takeover = cfg.require_web_takeover_login;
    let lan_ip = if cfg.lan_ip_override.is_empty() {
        detect_lan_ipv4().to_string()
    } else {
        cfg.lan_ip_override.clone()
    };
    let dns_port = cfg.lan_dns_port;
    let admin_auth = !cfg.admin_token.trim().is_empty();
    let web_dir_opt = cfg.resolved_web_dir();

    let engine = SodEngine::init_with_config(cfg)?;

    match cmd {
        "sync-assets" => {
            let count = engine.sync_assets_blocking()?;
            println!("Synced {count} asset entries.");
        }
        "unlock-all-music" => {
            let uids = engine.state.db.list_account_ids().unwrap_or_default();
            for uid in &uids {
                let rep = engine.rt.block_on(unlock_all_music_for_user(
                    &engine.state.db,
                    &engine.state.masterdata,
                    *uid,
                    true,
                    true,
                ))?;
                println!(
                    "uid={uid}: added={}, updated={}, total={}",
                    rep.added, rep.updated, rep.total_music
                );
            }
        }
        "export-db" => {
            let out_path = args
                .get(2)
                .map(PathBuf::from)
                .unwrap_or_else(|| data_dir.join("exports").join("sod_snapshot.db"));
            engine.state.db.snapshot_sqlite_to_path(&out_path)?;
            println!("Exported consistent SQLite snapshot -> {}", out_path.display());
        }
        "status" => {
            println!("{}", engine.status_json());
        }
        _ => {
            if sync_on_start {
                let db = engine.state.db.clone();
                let (sources, github_mirror) = engine.rt.block_on(async {
                    let cfg = engine.state.config.read().await;
                    (cfg.asset_sources.clone(), cfg.github_mirror.clone())
                });
                let progress = engine.state.sync_progress.clone();
                let logs = engine.state.logs.clone();
                let catalog = engine.state.catalog.clone();
                let pb = sod_core::assets::indexer::PrebuildPipeline {
                    catalog: catalog.clone(),
                    masterdata: engine.state.masterdata.clone(),
                    streamer: engine.state.streamer.clone(),
                    platforms: sod_core::assets::catalog::CatalogService::default_prebuild_platforms(),
                };
                engine.rt.spawn(async move {
                    let _ = sod_core::assets::indexer::sync_all_sources_pipelined(
                        db,
                        sources,
                        github_mirror,
                        progress,
                        logs,
                        Some(pb),
                    )
                    .await;
                });
            }

            let (http_p, https_p, rt_p) = engine.start_server()?;
            println!("============================================================");
            println!(" Sirius · 独立部署服务端 (sod-server) 已启动");
            println!("============================================================");
            println!("  玩家门户     : http://{lan_ip}:{http_p}/");
            println!("  Web 管理后台 : http://{lan_ip}:{http_p}/admin/");
            if let Some(ref wd) = web_dir_opt {
                println!("  前端静态目录 : {}", wd.display());
            } else {
                println!("  前端静态目录 : (未找到 build/web，仅提供提示页与 /_sod/* API)");
            }
            println!("  HTTPS API/资源: https://{lan_ip}:{https_p}");
            println!("  Realtime h2c : http://{lan_ip}:{rt_p}");
            if dns_port > 0 {
                println!("  内置 DNS     : {lan_ip}:{dns_port} -> 解析 *.wds-stellarium.com 至 {lan_ip}");
            } else {
                println!("  内置 DNS     : 已关闭");
            }
            println!(
                "  管理鉴权     : {}",
                if admin_auth { "已启用 (X-Admin-Token)" } else { "未启用 (内网/受信任环境)" }
            );
            println!("  资源存储     : {asset_mode}");
            println!(
                "  登录策略     : {}",
                if require_web_takeover {
                    "禁止游客注册 (需Web端引继码+10分钟8位动态密码)"
                } else {
                    "允许游戏内游客注册"
                }
            );
            println!("  数据库后端   : {}", engine.state.db.backend_name());
            println!("  数据目录     : {}", data_dir.display());
            println!("按 Ctrl+C / SIGTERM 优雅退出...");

            engine.rt.block_on(wait_for_shutdown_signal());
            engine.stop_server();
        }
    }
    Ok(())
}

fn run_patch_clients_cli(args: &[String], cfg: &AppConfig) -> Result<()> {
    use sod_core::client_patcher::{
        apk_signer::ApkSigningKey, patch_android_package, patch_ios_package, ClientPatcherManager,
    };

    let (default_api, default_support) = ClientPatcherManager::resolve_target_urls(cfg);
    let api_url = arg_val(args, "--api-url").unwrap_or(default_api);
    let support_url = arg_val(args, "--support-url").or(default_support);
    let out_dir = arg_val(args, "--out-dir")
        .map(PathBuf::from)
        .unwrap_or_else(|| cfg.clients_patched_dir());
    std::fs::create_dir_all(&out_dir)?;

    let android_src = arg_val(args, "--android")
        .map(PathBuf::from)
        .or_else(|| ClientPatcherManager::detect_source(cfg, "android").map(|s| s.path));
    let ios_src = arg_val(args, "--ios")
        .map(PathBuf::from)
        .or_else(|| ClientPatcherManager::detect_source(cfg, "ios").map(|s| s.path));

    if android_src.is_none() && ios_src.is_none() {
        anyhow::bail!(
            "未找到 Android (.xapk/.apk) 或 iOS (.ipa) 源文件 (可通过 --android/--ios 指定或放入 {})",
            cfg.clients_originals_dir().display()
        );
    }

    println!("Target API URL: {api_url}");
    if let Some(ref sup) = support_url {
        println!("Target Support URL: {sup}");
    }

    if let Some(src) = android_src {
        let key = ApkSigningKey::load_or_generate(&cfg.clients_dir())?;
        let prefix = cfg.client_patcher.download_filename_prefix.trim();
        let prefix = if prefix.is_empty() { "Sirius" } else { prefix };
        let out_path = out_dir.join(format!("{prefix}-patched.apk"));
        println!("Patching Android: {} -> {} ...", src.display(), out_path.display());
        let meta = patch_android_package(&src, &out_path, &api_url, support_url.as_deref(), &key)?;
        println!(
            "  Android OK: {} ({} B, version={}, sha256={})",
            out_path.display(),
            meta.output_size,
            meta.client_version,
            meta.sha256
        );
    }

    if let Some(src) = ios_src {
        let prefix = cfg.client_patcher.download_filename_prefix.trim();
        let prefix = if prefix.is_empty() { "Sirius" } else { prefix };
        let out_path = out_dir.join(format!("{prefix}-patched.ipa"));
        println!("Patching iOS: {} -> {} ...", src.display(), out_path.display());
        let meta = patch_ios_package(&src, &out_path, &api_url, support_url.as_deref())?;
        println!(
            "  iOS OK: {} ({} B, version={}, sha256={})",
            out_path.display(),
            meta.output_size,
            meta.client_version,
            meta.sha256
        );
    }

    Ok(())
}

async fn wait_for_shutdown_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{signal, SignalKind};
        if let Ok(mut term) = signal(SignalKind::terminate()) {
            tokio::select! {
                _ = tokio::signal::ctrl_c() => {}
                _ = term.recv() => {}
            }
            return;
        }
    }
    let _ = tokio::signal::ctrl_c().await;
}
