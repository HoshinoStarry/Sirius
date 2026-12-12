use crate::log_bus::LogBus;
use crate::telemetry::LiveTelemetry;
use std::collections::HashMap;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{oneshot, watch, RwLock};

#[derive(Clone, Debug)]
pub struct ProxyTargetPorts {
    pub http_port: u16,
    pub https_port: u16,
    pub realtime_port: u16,
}

pub fn match_local_target(
    host: &str,
    port: u16,
    ports: &ProxyTargetPorts,
    custom_domains: &HashMap<String, String>,
) -> Option<SocketAddr> {
    let h = host.trim().trim_end_matches('.').to_ascii_lowercase();
    let local_ip = Ipv4Addr::new(127, 0, 0, 1);
    if h == "lb-realtime.wds-stellarium.com" {
        return Some(SocketAddr::new(local_ip.into(), ports.realtime_port));
    }
    if h == "lb-api.wds-stellarium.com"
        || h == "assets-e.wds-stellarium.com"
        || h.ends_with(".wds-stellarium.com")
        || custom_domains.contains_key(&h)
    {
        let p = if port == 80 {
            ports.http_port
        } else {
            ports.https_port
        };
        return Some(SocketAddr::new(local_ip.into(), p));
    }
    None
}

pub async fn run_http_proxy(
    bind_addr: SocketAddr,
    ports: ProxyTargetPorts,
    custom_domains: Arc<RwLock<HashMap<String, String>>>,
    logs: LogBus,
    telemetry: LiveTelemetry,
    mut shutdown_rx: watch::Receiver<bool>,
    bound_tx: Option<oneshot::Sender<SocketAddr>>,
) {
    let listener = match TcpListener::bind(bind_addr).await {
        Ok(l) => l,
        Err(e) => {
            logs.error("proxy", format!("HTTP/CONNECT MITM 代理绑定失败 {bind_addr}: {e}"));
            return;
        }
    };
    let actual = listener.local_addr().unwrap_or(bind_addr);
    if let Some(tx) = bound_tx {
        let _ = tx.send(actual);
    }
    logs.info("proxy", format!("HTTP/CONNECT MITM 代理就绪: {actual}"));

    loop {
        tokio::select! {
            _ = shutdown_rx.changed() => {
                if *shutdown_rx.borrow() {
                    break;
                }
            }
            res = listener.accept() => {
                let Ok((client, _)) = res else { continue; };
                let _ = client.set_nodelay(true);
                let ports_c = ports.clone();
                let domains_c = custom_domains.clone();
                let logs_c = logs.clone();
                let tel_c = telemetry.clone();
                tokio::spawn(async move {
                    handle_client(client, ports_c, domains_c, logs_c, tel_c).await;
                });
            }
        }
    }
    logs.info("proxy", "HTTP/CONNECT MITM 代理已停止");
}

async fn handle_client(
    mut client: TcpStream,
    ports: ProxyTargetPorts,
    custom_domains: Arc<RwLock<HashMap<String, String>>>,
    logs: LogBus,
    telemetry: LiveTelemetry,
) {
    let mut buf = Vec::with_capacity(2048);
    let mut tmp = [0u8; 2048];
    let hdr_end = loop {
        if let Some(pos) = find_header_end(&buf) {
            break pos;
        }
        if buf.len() >= 64 * 1024 {
            return;
        }
        match tokio::time::timeout(Duration::from_secs(10), client.read(&mut tmp)).await {
            Ok(Ok(0)) | Ok(Err(_)) | Err(_) => return,
            Ok(Ok(n)) => buf.extend_from_slice(&tmp[..n]),
        }
    };

    let header_bytes = &buf[..hdr_end];
    let leftover = &buf[hdr_end + 4..];
    let header_str = String::from_utf8_lossy(header_bytes);
    let mut lines = header_str.split("\r\n");
    let Some(req_line) = lines.next() else {
        return;
    };
    let mut parts = req_line.split_whitespace();
    let Some(method) = parts.next() else {
        return;
    };
    let Some(target) = parts.next() else {
        return;
    };
    let version = parts.next().unwrap_or("HTTP/1.1");
    let raw_headers: Vec<&str> = lines.collect();

    if method.eq_ignore_ascii_case("CONNECT") {
        let Some((host, port)) = parse_host_port(target, 443) else {
            let _ = client
                .write_all(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\n\r\n")
                .await;
            return;
        };
        let local_target = {
            let dom = custom_domains.read().await;
            match_local_target(&host, port, &ports, &dom)
        };

        let mut upstream = match local_target {
            Some(addr) => match TcpStream::connect(addr).await {
                Ok(s) => {
                    telemetry.inc_dns();
                    logs.info("proxy", format!("MITM {host}:{port} -> {addr}"));
                    s
                }
                Err(e) => {
                    logs.warn("proxy", format!("MITM 连接本地 {addr} 失败: {e}"));
                    let _ = client
                        .write_all(b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\n\r\n")
                        .await;
                    return;
                }
            },
            None => {
                match tokio::time::timeout(
                    Duration::from_secs(10),
                    TcpStream::connect((host.as_str(), port)),
                )
                .await
                {
                    Ok(Ok(s)) => s,
                    _ => {
                        let _ = client
                            .write_all(b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\n\r\n")
                            .await;
                        return;
                    }
                }
            }
        };

        let _ = upstream.set_nodelay(true);
        if client
            .write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")
            .await
            .is_err()
        {
            return;
        }
        if !leftover.is_empty() && upstream.write_all(leftover).await.is_err() {
            return;
        }
        let _ = tokio::io::copy_bidirectional(&mut client, &mut upstream).await;
        return;
    }

    // Plain HTTP proxy request
    let (host, port, origin_path) = match parse_http_proxy_target(target, &raw_headers) {
        Some(v) => v,
        None => {
            let _ = client
                .write_all(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\n\r\n")
                .await;
            return;
        }
    };
    let local_target = {
        let dom = custom_domains.read().await;
        match_local_target(&host, port, &ports, &dom)
    };

    let mut upstream = match local_target {
        Some(addr) => match TcpStream::connect(addr).await {
            Ok(s) => {
                telemetry.inc_dns();
                logs.info("proxy", format!("MITM HTTP {method} {host}{origin_path}"));
                s
            }
            Err(e) => {
                logs.warn("proxy", format!("MITM HTTP 连接 {addr} 失败: {e}"));
                let _ = client
                    .write_all(b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\n\r\n")
                    .await;
                return;
            }
        },
        None => {
            match tokio::time::timeout(
                Duration::from_secs(10),
                TcpStream::connect((host.as_str(), port)),
            )
            .await
            {
                Ok(Ok(s)) => s,
                _ => {
                    let _ = client
                        .write_all(b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\n\r\n")
                        .await;
                    return;
                }
            }
        }
    };

    let _ = upstream.set_nodelay(true);
    let mut out_req = String::with_capacity(header_str.len() + 64);
    out_req.push_str(&format!("{method} {origin_path} {version}\r\n"));
    let mut has_host = false;
    for line in &raw_headers {
        if line.is_empty() {
            continue;
        }
        let lower = line.to_ascii_lowercase();
        if lower.starts_with("proxy-connection:") || lower.starts_with("connection:") {
            continue;
        }
        if lower.starts_with("host:") {
            has_host = true;
        }
        out_req.push_str(line);
        out_req.push_str("\r\n");
    }
    if !has_host {
        if port == 80 {
            out_req.push_str(&format!("Host: {host}\r\n"));
        } else {
            out_req.push_str(&format!("Host: {host}:{port}\r\n"));
        }
    }
    out_req.push_str("Connection: close\r\n\r\n");

    if upstream.write_all(out_req.as_bytes()).await.is_err() {
        return;
    }
    if !leftover.is_empty() && upstream.write_all(leftover).await.is_err() {
        return;
    }
    let _ = tokio::io::copy_bidirectional(&mut client, &mut upstream).await;
}

fn find_header_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n")
}

fn parse_host_port(authority: &str, default_port: u16) -> Option<(String, u16)> {
    let trimmed = authority.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(rest) = trimmed.strip_prefix('[') {
        let (host, after) = rest.split_once(']')?;
        let port = after
            .strip_prefix(':')
            .and_then(|p| p.parse::<u16>().ok())
            .unwrap_or(default_port);
        return Some((host.to_string(), port));
    }
    if let Some((h, p)) = trimmed.rsplit_once(':') {
        if let Ok(port) = p.parse::<u16>() {
            return Some((h.to_string(), port));
        }
    }
    Some((trimmed.to_string(), default_port))
}

fn parse_http_proxy_target(target: &str, headers: &[&str]) -> Option<(String, u16, String)> {
    if let Some(rest) = target
        .strip_prefix("http://")
        .or_else(|| target.strip_prefix("https://"))
    {
        let (authority, path) = match rest.find('/') {
            Some(idx) => (&rest[..idx], &rest[idx..]),
            None => (rest, "/"),
        };
        let (host, port) = parse_host_port(
            authority,
            if target.starts_with("https://") {
                443
            } else {
                80
            },
        )?;
        let clean_path = if path.is_empty() { "/" } else { path };
        return Some((host, port, clean_path.to_string()));
    }

    let host_hdr = headers
        .iter()
        .find_map(|h| {
            let (k, v) = h.split_once(':')?;
            if k.trim().eq_ignore_ascii_case("host") {
                Some(v.trim())
            } else {
                None
            }
        })?;
    let (host, port) = parse_host_port(host_hdr, 80)?;
    let path = if target.starts_with('/') {
        target.to_string()
    } else {
        format!("/{target}")
    };
    Some((host, port, path))
}
