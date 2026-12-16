use crate::assets::cache::AssetCache;
use crate::assets::catalog::CatalogService;
use crate::assets::indexer::{sync_all_sources_pipelined, PrebuildPipeline, SyncProgress};
use crate::assets::masterdata::MasterDataStore;
use crate::assets::prebuilt;
use crate::assets::streamer::AssetStreamer;
use crate::config::AppConfig;
use crate::db::Db;
use crate::log_bus::LogBus;
use crate::realtime::RealtimeHubState;
use crate::server::admin::build_status_json;
use crate::server::routes::core_routes::AppState;
use crate::server::runtime::{start_servers, ServerHandle};
use crate::telemetry::LiveTelemetry;
use crate::vpn::certs::load_or_generate_certs;
use crate::vpn::tun_stack::{run_tun_stack, VpnTargetPorts};
use anyhow::Result;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tokio::sync::{mpsc, watch, RwLock};
use tokio_rustls::TlsAcceptor;

pub struct SodEngine {
    pub rt: tokio::runtime::Runtime,
    pub state: AppState,
    pub tls_acceptor: TlsAcceptor,
    server_handle: Mutex<Option<ServerHandle>>,
    vpn_tx: Mutex<Option<mpsc::Sender<Vec<u8>>>>,
    vpn_shutdown: Mutex<Option<watch::Sender<bool>>>,
}

impl SodEngine {
    pub fn init(data_dir: impl AsRef<Path>) -> Result<Arc<Self>> {
        let cfg = AppConfig::load_or_create(data_dir.as_ref())?;
        Self::init_with_config(cfg)
    }

    pub fn init_with_config(cfg: AppConfig) -> Result<Arc<Self>> {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(if cfg!(target_os = "ios") { 2 } else { 4 })
            .enable_all()
            .build()?;

        let logs = LogBus::new();
        let telemetry = LiveTelemetry::new();
        let db = Db::open_with_config(&cfg)?;
        let cache = AssetCache::new(cfg.cache_dir(), db.clone(), cfg.asset_cache_max_mb);
        let tmp_dir = Path::new(&cfg.data_dir).join("tmp");
        let config_lock = Arc::new(RwLock::new(cfg.clone()));
        let streamer = AssetStreamer::new(
            config_lock.clone(),
            db.clone(),
            cache,
            tmp_dir,
            logs.clone(),
            telemetry.clone(),
        );
        let catalog = CatalogService::new(streamer.clone(), Path::new(&cfg.data_dir), logs.clone());
        let masterdata = MasterDataStore::new(Path::new(&cfg.data_dir), logs.clone());

        let certs = load_or_generate_certs(&cfg.certs_dir())?;
        let sensitive_words = Arc::new(std::sync::RwLock::new(
            crate::server::helpers::sensitive_words::SensitiveWordFilter::from_config(&cfg),
        ));
        let rt_hub = RealtimeHubState {
            sensitive_words: sensitive_words.clone(),
            ..RealtimeHubState::default()
        };
        let client_patcher = Arc::new(crate::client_patcher::ClientPatcherManager::new(
            Path::new(&cfg.data_dir),
        ));

        let state = AppState {
            config: config_lock,
            db,
            masterdata: masterdata.clone(),
            streamer,
            catalog,
            sync_progress: Arc::new(RwLock::new(SyncProgress::default())),
            realtime: Arc::new(RwLock::new(rt_hub)),
            logs,
            telemetry,
            ca_cert_pem: Arc::new(RwLock::new(certs.ca_cert_pem)),
            mobileconfig_xml: Arc::new(RwLock::new(certs.mobileconfig_xml)),
            vpn_running: Arc::new(AtomicBool::new(false)),
            server_running: Arc::new(AtomicBool::new(false)),
            sensitive_words,
            pending_user_maintenance: Arc::new(RwLock::new(std::collections::HashMap::new())),
            client_patcher,
        };

        rt.block_on(async {
            if cfg.disable_zip_streaming {
                state.logs.info(
                    "assets",
                    "已启用服务端 unpacked 存储模式 (disable_zip_streaming=true)，跳过预构建 ZIP 索引自动加载",
                );
            } else if state.db.asset_index_stats().map(|v| v.is_empty()).unwrap_or(false) {
                for src in &cfg.asset_sources {
                    if let crate::config::AssetSourceConfig::GitHubRelease {
                        id,
                        name,
                        repo,
                        tag,
                        platforms,
                        enabled: true,
                        ..
                    } = src
                    {
                        if prebuilt::matches_prebuilt_github(repo, tag) {
                            if let Ok(cnt) = prebuilt::install_prebuilt_index(&state.db, id, platforms) {
                                let cat_n = prebuilt::install_prebuilt_catalogs(
                                    state.catalog.cache_dir(),
                                    &CatalogService::default_prebuild_platforms(),
                                );
                                state.logs.info(
                                    "assets",
                                    format!("已自动加载 [{name}] 预构建索引 ({cnt} 项) 与 {cat_n} 份 Catalog"),
                                );
                            }
                        }
                    }
                }
            }
            masterdata.attach_db(state.db.clone()).await;
            let _ = masterdata.load_from_disk().await;
            if cfg.disable_zip_streaming {
                let _ = masterdata.ensure_blob_from_unpacked(&cfg).await;
            }
            if let Ok(applied) = masterdata.apply_custom_overlays(&state.db).await {
                if applied > 0 && masterdata.has_disk_tables() {
                    if let Ok(true) = masterdata.rebuild_with_overlays(&state.db).await {
                        let mut cfg_w = state.config.write().await;
                        cfg_w.master_data_publish_timestamp = chrono::Utc::now().timestamp();
                        let _ = cfg_w.save();
                    }
                }
            }
            let cfg_now = state.config.read().await.clone();
            let _ = state
                .catalog
                .rebuild_custom_catalog_overlays(&cfg_now, &state.db)
                .await;
            if cfg_now.client_patcher.enabled && cfg_now.client_patcher.auto_patch_on_start {
                state.client_patcher.spawn_auto_patch(
                    state.config.clone(),
                    state.logs.clone(),
                    None,
                    false,
                );
            }
        });

        Ok(Arc::new(Self {
            rt,
            state,
            tls_acceptor: certs.tls_acceptor,
            server_handle: Mutex::new(None),
            vpn_tx: Mutex::new(None),
            vpn_shutdown: Mutex::new(None),
        }))
    }

    pub fn start_server(&self) -> Result<(u16, u16, u16)> {
        let mut guard = self.server_handle.lock().unwrap();
        if let Some(ref h) = *guard {
            return Ok((h.http_addr.port(), h.https_addr.port(), h.realtime_addr.port()));
        }
        let state = self.state.clone();
        let acc = self.tls_acceptor.clone();
        let handle = self.rt.block_on(start_servers(state, acc))?;
        let ports = (
            handle.http_addr.port(),
            handle.https_addr.port(),
            handle.realtime_addr.port(),
        );
        *guard = Some(handle);
        Ok(ports)
    }

    pub fn proxy_port(&self) -> u16 {
        let guard = self.server_handle.lock().unwrap();
        guard
            .as_ref()
            .map(|h| h.proxy_addr.port())
            .unwrap_or_else(|| self.rt.block_on(async { self.state.config.read().await.proxy_port }))
    }

    pub fn stop_server(&self) {
        self.stop_vpn();
        let mut guard = self.server_handle.lock().unwrap();
        if let Some(h) = guard.take() {
            h.stop();
        }
        self.state.server_running.store(false, Ordering::Relaxed);
    }

    fn spawn_tun_stack(
        &self,
        in_rx: mpsc::Receiver<Vec<u8>>,
        out_tx: mpsc::Sender<Vec<u8>>,
        sd_rx: watch::Receiver<bool>,
        ports: VpnTargetPorts,
    ) {
        let (dns_upstream, custom_domains) = self.rt.block_on(async {
            let cfg = self.state.config.read().await;
            (
                Arc::new(RwLock::new(cfg.dns_upstream.clone())),
                Arc::new(RwLock::new(cfg.custom_domains.clone())),
            )
        });
        let logs = self.state.logs.clone();
        let telemetry = self.state.telemetry.clone();
        self.rt.spawn(async move {
            run_tun_stack(
                in_rx,
                out_tx,
                ports,
                dns_upstream,
                custom_domains,
                logs,
                telemetry,
                sd_rx,
            )
            .await;
        });
    }

    pub fn start_vpn_with_writer<F>(&self, mut write_fn: F) -> Result<()>
    where
        F: FnMut(&[u8]) + Send + 'static,
    {
        self.stop_vpn();
        let (http_port, https_port, realtime_port) = self.start_server()?;
        let chan_cap = if cfg!(target_os = "ios") { 512 } else { 2048 };
        let (in_tx, in_rx) = mpsc::channel::<Vec<u8>>(chan_cap);
        let (out_tx, mut out_rx) = mpsc::channel::<Vec<u8>>(chan_cap);
        let (sd_tx, mut sd_rx_writer) = watch::channel(false);
        let sd_rx_stack = sd_tx.subscribe();

        let ports = VpnTargetPorts {
            http_port,
            https_port,
            realtime_port,
        };

        self.rt.spawn(async move {
            loop {
                tokio::select! {
                    _ = sd_rx_writer.changed() => {
                        if *sd_rx_writer.borrow() { break; }
                    }
                    maybe_pkt = out_rx.recv() => {
                        match maybe_pkt {
                            Some(pkt) => write_fn(&pkt),
                            None => break,
                        }
                    }
                }
            }
        });

        self.spawn_tun_stack(in_rx, out_tx, sd_rx_stack, ports);

        *self.vpn_tx.lock().unwrap() = Some(in_tx);
        *self.vpn_shutdown.lock().unwrap() = Some(sd_tx);
        self.state.vpn_running.store(true, Ordering::Relaxed);
        self.state.logs.info(
            "vpn",
            format!("分流 TUN 引擎已启动 (HTTP:{http_port} HTTPS:{https_port} RT:{realtime_port})"),
        );
        Ok(())
    }

    #[cfg(unix)]
    pub fn start_vpn_fd(&self, tun_fd: i32) -> Result<()> {
        use std::io::{Read, Write};
        use std::os::unix::io::FromRawFd;
        use tokio::io::unix::AsyncFd;

        if tun_fd < 0 {
            anyhow::bail!("无效的 TUN fd: {tun_fd}");
        }
        self.stop_vpn();
        let (http_port, https_port, realtime_port) = self.start_server()?;
        let file = unsafe { std::fs::File::from_raw_fd(tun_fd) };
        let async_fd = Arc::new(self.rt.block_on(async move { AsyncFd::new(file) })?);

        let (in_tx, in_rx) = mpsc::channel::<Vec<u8>>(2048);
        let (out_tx, mut out_rx) = mpsc::channel::<Vec<u8>>(2048);
        let (sd_tx, mut sd_rx_reader) = watch::channel(false);
        let mut sd_rx_writer = sd_tx.subscribe();
        let sd_rx_stack = sd_tx.subscribe();

        let ports = VpnTargetPorts {
            http_port,
            https_port,
            realtime_port,
        };
        self.spawn_tun_stack(in_rx, out_tx, sd_rx_stack, ports);

        let writer_fd = async_fd.clone();
        let logs_w = self.state.logs.clone();
        self.rt.spawn(async move {
            'write_loop: loop {
                let pkt = tokio::select! {
                    _ = sd_rx_writer.changed() => {
                        if *sd_rx_writer.borrow() { break 'write_loop; }
                        continue;
                    }
                    res = out_rx.recv() => match res {
                        Some(p) => p,
                        None => break 'write_loop,
                    }
                };
                loop {
                    let mut guard = tokio::select! {
                        _ = sd_rx_writer.changed() => {
                            if *sd_rx_writer.borrow() { break 'write_loop; }
                            continue;
                        }
                        g = writer_fd.writable() => match g {
                            Ok(g) => g,
                            Err(e) => {
                                logs_w.error("vpn", format!("TUN fd 可写等待失败: {e}"));
                                break 'write_loop;
                            }
                        }
                    };
                    match guard.try_io(|inner| (&*inner.get_ref()).write(&pkt)) {
                        Ok(Ok(_)) => break,
                        Ok(Err(e)) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                        Ok(Err(e)) => {
                            logs_w.error("vpn", format!("TUN fd 写入失败: {e}"));
                            break 'write_loop;
                        }
                        Err(_would_block) => continue,
                    }
                }
            }
        });

        let reader_fd = async_fd;
        let in_tx_r = in_tx.clone();
        let logs_r = self.state.logs.clone();
        self.rt.spawn(async move {
            let mut buf = vec![0u8; 4096];
            'read_loop: loop {
                let mut guard = tokio::select! {
                    _ = sd_rx_reader.changed() => {
                        if *sd_rx_reader.borrow() { break 'read_loop; }
                        continue;
                    }
                    g = reader_fd.readable() => match g {
                        Ok(g) => g,
                        Err(e) => {
                            logs_r.error("vpn", format!("TUN fd 可读等待失败: {e}"));
                            break 'read_loop;
                        }
                    }
                };
                loop {
                    match guard.try_io(|inner| (&*inner.get_ref()).read(&mut buf)) {
                        Ok(Ok(0)) => {
                            logs_r.warn("vpn", "TUN fd EOF，停止读取");
                            break 'read_loop;
                        }
                        Ok(Ok(n)) => {
                            let _ = in_tx_r.try_send(buf[..n].to_vec());
                        }
                        Ok(Err(e)) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                        Ok(Err(e)) => {
                            logs_r.error("vpn", format!("TUN fd 读取失败: {e}"));
                            break 'read_loop;
                        }
                        Err(_would_block) => break,
                    }
                }
            }
        });

        *self.vpn_tx.lock().unwrap() = Some(in_tx);
        *self.vpn_shutdown.lock().unwrap() = Some(sd_tx);
        self.state.vpn_running.store(true, Ordering::Relaxed);
        self.state.logs.info(
            "vpn",
            format!("分流 TUN 引擎已启动 (fd={tun_fd}, HTTP:{http_port} HTTPS:{https_port} RT:{realtime_port})"),
        );
        Ok(())
    }

    pub fn push_vpn_packet(&self, pkt: &[u8]) {
        if let Some(ref tx) = *self.vpn_tx.lock().unwrap() {
            let _ = tx.try_send(pkt.to_vec());
        }
    }

    pub fn start_proxy_vpn(&self) -> Result<u16> {
        let _ = self.start_server()?;
        self.state.vpn_running.store(true, Ordering::Relaxed);
        let p = self.proxy_port();
        self.state
            .logs
            .info("proxy", format!("MITM 代理 VPN 已启动 (:{p})"));
        Ok(p)
    }

    pub fn stop_vpn(&self) {
        if let Some(tx) = self.vpn_shutdown.lock().unwrap().take() {
            let _ = tx.send(true);
        }
        *self.vpn_tx.lock().unwrap() = None;
        if self.state.vpn_running.swap(false, Ordering::Relaxed) {
            self.state.logs.info("vpn", "VPN 引擎已停止");
        }
    }

    pub fn sync_assets_blocking(&self) -> Result<usize> {
        let db = self.state.db.clone();
        let (sources, github_mirror) = self.rt.block_on(async {
            let cfg = self.state.config.read().await;
            (cfg.asset_sources.clone(), cfg.github_mirror.clone())
        });
        let progress = self.state.sync_progress.clone();
        let logs = self.state.logs.clone();
        let catalog = self.state.catalog.clone();
        let pb = PrebuildPipeline {
            catalog: catalog.clone(),
            masterdata: self.state.masterdata.clone(),
            streamer: self.state.streamer.clone(),
            platforms: CatalogService::default_prebuild_platforms(),
        };
        let count = self.rt.block_on(async move {
            sync_all_sources_pipelined(db, sources, github_mirror, progress, logs, Some(pb)).await
        })?;
        Ok(count)
    }

    pub fn status_json(&self) -> String {
        let v = self.rt.block_on(build_status_json(&self.state));
        serde_json::to_string(&v).unwrap_or_else(|_| "{}".to_string())
    }

    pub fn logs_json(&self, since_id: u64) -> String {
        let entries = self.state.logs.list(None, since_id);
        serde_json::to_string(&serde_json::json!({ "logs": entries }))
            .unwrap_or_else(|_| "{}".to_string())
    }
}
