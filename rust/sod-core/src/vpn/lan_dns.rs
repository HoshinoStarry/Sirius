use crate::log_bus::LogBus;
use crate::telemetry::LiveTelemetry;
use crate::vpn::dns::{build_dns_a_response, parse_dns_question, resolve_domain};
use std::collections::HashMap;
use std::net::{Ipv4Addr, SocketAddr, UdpSocket as StdUdpSocket};
use std::sync::Arc;
use tokio::net::UdpSocket;
use tokio::sync::{watch, RwLock};

/// Auto-detect primary LAN IPv4 address using a non-sending UDP connect probe.
pub fn detect_lan_ipv4() -> Ipv4Addr {
    if let Ok(sock) = StdUdpSocket::bind("0.0.0.0:0") {
        if sock.connect("8.8.8.8:80").is_ok() {
            if let Ok(SocketAddr::V4(addr)) = sock.local_addr() {
                if !addr.ip().is_loopback() {
                    return *addr.ip();
                }
            }
        }
    }
    Ipv4Addr::new(127, 0, 0, 1)
}

pub async fn run_lan_dns_server(
    bind_addr: SocketAddr,
    target_lan_ip: Ipv4Addr,
    dns_upstream: Arc<RwLock<String>>,
    custom_domains: Arc<RwLock<HashMap<String, String>>>,
    logs: LogBus,
    telemetry: LiveTelemetry,
    mut shutdown_rx: watch::Receiver<bool>,
) {
    let sock = match UdpSocket::bind(bind_addr).await {
        Ok(s) => Arc::new(s),
        Err(e) => {
            logs.error(
                "lan",
                format!("局域网 DNS 绑定 {bind_addr} 失败: {e}（Android/iOS 非 root 请使用 5353 等高位端口）"),
            );
            telemetry.set_lan_dns(false, &target_lan_ip.to_string(), bind_addr.port());
            return;
        }
    };

    telemetry.set_lan_dns(true, &target_lan_ip.to_string(), bind_addr.port());
    logs.info(
        "lan",
        format!(
            "局域网 DNS 服务器已启动: {bind_addr} -> 将 *.wds-stellarium.com 解析至 {target_lan_ip}"
        ),
    );

    let mut buf = [0u8; 2048];
    loop {
        tokio::select! {
            _ = shutdown_rx.changed() => {
                if *shutdown_rx.borrow() {
                    break;
                }
            }
            res = sock.recv_from(&mut buf) => {
                let Ok((n, peer)) = res else { continue; };
                let query = buf[..n].to_vec();
                let sock_c = sock.clone();
                let up_c = dns_upstream.clone();
                let custom_c = custom_domains.clone();
                let logs_c = logs.clone();
                let tel_c = telemetry.clone();

                tokio::spawn(async move {
                    let Some((qname, qtype, qend)) = parse_dns_question(&query) else {
                        return;
                    };
                    let custom = custom_c.read().await.clone();
                    if resolve_domain(&qname, &custom).is_some() {
                        let resp = if qtype == 1 {
                            build_dns_a_response(&query, qend, Some(target_lan_ip))
                        } else {
                            build_dns_a_response(&query, qend, None)
                        };
                        tel_c.inc_dns();
                        logs_c.info(
                            "lan",
                            format!("LAN DNS 劫持 {qname} ({peer}) -> {target_lan_ip}"),
                        );
                        let _ = sock_c.send_to(&resp, peer).await;
                        return;
                    }

                    // Forward non-game DNS queries to upstream DNS
                    let upstream = up_c.read().await.clone();
                    if let Ok(fwd) = UdpSocket::bind("0.0.0.0:0").await {
                        if fwd.send_to(&query, &upstream).await.is_ok() {
                            let mut rbuf = vec![0u8; 2048];
                            if let Ok(Ok(rn)) = tokio::time::timeout(
                                std::time::Duration::from_secs(2),
                                fwd.recv(&mut rbuf),
                            )
                            .await
                            {
                                let _ = sock_c.send_to(&rbuf[..rn], peer).await;
                            }
                        }
                    }
                });
            }
        }
    }

    telemetry.set_lan_dns(false, "", 0);
    logs.info("lan", "局域网 DNS 服务器已停止");
}
