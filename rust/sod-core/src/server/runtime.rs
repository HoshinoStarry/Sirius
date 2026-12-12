use crate::assets::routes::{router as asset_router, AssetRouterState};
use crate::realtime::run_realtime_server;
use crate::server::admin;
use crate::server::routes::build_api_router;
use crate::server::routes::core_routes::AppState;
use crate::vpn::http_proxy::{run_http_proxy, ProxyTargetPorts};
use crate::vpn::lan_dns::{detect_lan_ipv4, run_lan_dns_server};
use axum::extract::{Request, State};
use axum::middleware::{self, Next};
use axum::response::Response;
use axum::Router;
use hyper::body::Incoming;
use hyper_util::rt::{TokioExecutor, TokioIo};
use hyper_util::server::conn::auto::Builder as AutoConnBuilder;
use hyper_util::service::TowerToHyperService;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use tokio::net::TcpListener;
use tokio::sync::{watch, RwLock};
use tokio_rustls::TlsAcceptor;

async fn http_access_log_mw(State(st): State<AppState>, req: Request, next: Next) -> Response {
    let path = req.uri().path().to_string();
    if path.starts_with("/_sod/")
        || path.starts_with("/_player/")
        || path.starts_with("/open/")
        || path == "/admin"
        || path.starts_with("/admin/")
        || path == "/portal"
        || path.starts_with("/portal/")
        || path == "/"
    {
        return next.run(req).await;
    }
    let method = req.method().clone();
    let t0 = std::time::Instant::now();
    let resp = next.run(req).await;
    let status = resp.status().as_u16();
    let ms = t0.elapsed().as_millis();
    let cat = if path.starts_with("/production/") || path.starts_with("/master-data/") {
        "assets"
    } else {
        "api"
    };
    let msg = format!("{method} {path} -> {status} ({ms}ms)");
    if status >= 400 {
        st.logs.warn(cat, msg);
    } else {
        st.logs.info(cat, msg);
    }
    resp
}

pub fn build_combined_router(state: AppState) -> Router {
    let local_assets_dir = {
        let raw = state
            .config
            .try_read()
            .ok()
            .map(|c| c.local_assets_dir.clone())
            .unwrap_or_default();
        let trimmed = raw.trim().to_string();
        if trimmed.is_empty() {
            None
        } else {
            Some(std::path::PathBuf::from(trimmed))
        }
    };
    let asset_state = AssetRouterState {
        db: state.db.clone(),
        config: state.config.clone(),
        streamer: state.streamer.clone(),
        catalog: state.catalog.clone(),
        masterdata: state.masterdata.clone(),
        logs: state.logs.clone(),
        local_assets_dir,
    };
    Router::new()
        .merge(build_api_router(state.clone()))
        .merge(asset_router(asset_state))
        .merge(admin::router(state.clone()))
        .merge(crate::server::player_portal::router(state.clone()))
        .merge(crate::server::open_api::router(state.clone()))
        .merge(admin::web_ui_router(state.clone()))
        .layer(middleware::from_fn_with_state(state, http_access_log_mw))
}

pub struct ServerHandle {
    pub shutdown_tx: watch::Sender<bool>,
    pub http_addr: SocketAddr,
    pub https_addr: SocketAddr,
    pub realtime_addr: SocketAddr,
    pub proxy_addr: SocketAddr,
}

impl ServerHandle {
    pub fn stop(&self) {
        let _ = self.shutdown_tx.send(true);
    }
}

pub async fn start_servers(
    state: AppState,
    tls_acceptor: TlsAcceptor,
) -> anyhow::Result<ServerHandle> {
    let cfg = state.config.read().await.clone();
    let (bind_ip, http_port, https_port, rt_port): (std::net::IpAddr, u16, u16, u16) =
        if cfg.lan_enabled {
            (
                [0, 0, 0, 0].into(),
                cfg.lan_http_port,
                cfg.lan_https_port,
                cfg.lan_realtime_port,
            )
        } else {
            (
                cfg.bind_addr.parse().unwrap_or([127, 0, 0, 1].into()),
                cfg.http_port,
                cfg.https_port,
                cfg.realtime_port,
            )
        };

    let http_sock = SocketAddr::new(bind_ip, http_port);
    let https_sock = SocketAddr::new(bind_ip, https_port);
    let http_listener = TcpListener::bind(http_sock)
        .await
        .map_err(|e| anyhow::anyhow!("bind {http_sock} failed: {e}"))?;
    let https_listener = TcpListener::bind(https_sock)
        .await
        .map_err(|e| anyhow::anyhow!("bind {https_sock} failed: {e}"))?;
    let http_addr = http_listener.local_addr()?;
    let https_addr = https_listener.local_addr()?;
    let realtime_addr = SocketAddr::new(bind_ip, rt_port);

    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let app = build_combined_router(state.clone());

    state.server_running.store(true, Ordering::Relaxed);
    state.logs.info(
        "system",
        format!("HTTP 服务就绪: {http_addr}, HTTPS (ALPN h2/http1.1) 就绪: {https_addr}"),
    );

    // HTTP/1.1 + h2c server
    {
        let app = app.clone();
        let mut rx = shutdown_rx.clone();
        let flag = state.server_running.clone();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = rx.changed() => {
                        if *rx.borrow() { break; }
                    }
                    res = http_listener.accept() => {
                        let Ok((stream, _)) = res else { continue; };
                        let _ = stream.set_nodelay(true);
                        let svc = TowerToHyperService::new(app.clone());
                        tokio::spawn(async move {
                            let io = TokioIo::new(stream);
                            let _ = AutoConnBuilder::new(TokioExecutor::new())
                                .serve_connection(io, svc)
                                .await;
                        });
                    }
                }
            }
            flag.store(false, Ordering::Relaxed);
        });
    }

    let rt_tls = Some(tls_acceptor.clone());

    // HTTPS (HTTP/2 + HTTP/1.1 via ALPN) server
    {
        let app = app.clone();
        let logs = state.logs.clone();
        let mut rx = shutdown_rx.clone();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = rx.changed() => {
                        if *rx.borrow() { break; }
                    }
                    res = https_listener.accept() => {
                        let Ok((stream, _)) = res else { continue; };
                        let _ = stream.set_nodelay(true);
                        let acc = tls_acceptor.clone();
                        let app = app.clone();
                        let logs_tls = logs.clone();
                        tokio::spawn(async move {
                            match acc.accept(stream).await {
                                Ok(tls) => {
                                    let svc = TowerToHyperService::new(app);
                                    let io = TokioIo::new(tls);
                                    let _ = AutoConnBuilder::new(TokioExecutor::new())
                                        .serve_connection(io, svc)
                                        .await;
                                }
                                Err(e) => {
                                    logs_tls.warn("tls", format!("TLS 握手失败: {e}"));
                                }
                            }
                        });
                    }
                }
            }
        });
    }

    // MagicOnion Realtime StreamingHub
    let (rt_tx, rt_rx) = tokio::sync::oneshot::channel();
    {
        let mode = cfg.realtime_mode.clone();
        let secret = cfg.jwt_secret.clone();
        let rt_state = state.realtime.clone();
        let db = state.db.clone();
        let cfg_lock = state.config.clone();
        let logs = state.logs.clone();
        let rx = shutdown_rx.clone();
        tokio::spawn(async move {
            run_realtime_server(
                realtime_addr,
                mode,
                secret,
                rt_state,
                db,
                cfg_lock,
                logs,
                rx,
                Some(rt_tx),
                rt_tls,
            )
            .await;
        });
    }
    let actual_realtime_addr = rt_rx.await.unwrap_or(realtime_addr);

    // HTTP/CONNECT MITM Proxy (for iOS NEProxySettings, Android VpnService.setHttpProxy & LAN)
    let proxy_bind = SocketAddr::new(bind_ip, cfg.proxy_port);
    let (px_tx, px_rx) = tokio::sync::oneshot::channel();
    {
        let ports = ProxyTargetPorts {
            http_port: http_addr.port(),
            https_port: https_addr.port(),
            realtime_port: actual_realtime_addr.port(),
        };
        let custom = Arc::new(RwLock::new(cfg.custom_domains.clone()));
        let logs = state.logs.clone();
        let telemetry = state.telemetry.clone();
        let rx = shutdown_rx.clone();
        tokio::spawn(async move {
            run_http_proxy(proxy_bind, ports, custom, logs, telemetry, rx, Some(px_tx)).await;
        });
    }
    let actual_proxy_addr = px_rx.await.unwrap_or(proxy_bind);

    // Built-in LAN DNS Server when lan_enabled == true and lan_dns_port > 0
    if cfg.lan_enabled && cfg.lan_dns_port > 0 {
        let target_ip: Ipv4Addr = cfg
            .lan_ip_override
            .trim()
            .parse()
            .unwrap_or_else(|_| detect_lan_ipv4());
        let dns_bind = SocketAddr::new([0, 0, 0, 0].into(), cfg.lan_dns_port);
        let dns_up = Arc::new(RwLock::new(cfg.dns_upstream.clone()));
        let custom = Arc::new(RwLock::new(cfg.custom_domains.clone()));
        let logs = state.logs.clone();
        let telemetry = state.telemetry.clone();
        let rx = shutdown_rx.clone();
        tokio::spawn(async move {
            run_lan_dns_server(dns_bind, target_ip, dns_up, custom, logs, telemetry, rx).await;
        });
    } else {
        state.telemetry.set_lan_dns(false, "", 0);
    }

    let _unused: Option<Incoming> = None;
    Ok(ServerHandle {
        shutdown_tx,
        http_addr,
        https_addr,
        realtime_addr: actual_realtime_addr,
        proxy_addr: actual_proxy_addr,
    })
}
