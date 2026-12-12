use crate::log_bus::LogBus;
use crate::telemetry::LiveTelemetry;
use crate::vpn::dns::handle_dns_query;
use smoltcp::iface::{Config as IfaceConfig, Interface, SocketHandle, SocketSet};
use smoltcp::phy::{Device, DeviceCapabilities, Medium, RxToken, TxToken};
use smoltcp::socket::tcp::{self, SocketBuffer};
use smoltcp::time::Instant as SmolInstant;
use smoltcp::wire::{HardwareAddress, IpAddress, IpCidr, IpEndpoint, Ipv4Address};
use std::collections::{HashMap, VecDeque};
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::{mpsc, RwLock};

#[derive(Clone, Debug)]
pub struct VpnTargetPorts {
    pub http_port: u16,
    pub https_port: u16,
    pub realtime_port: u16,
}

struct VirtualRxToken(Vec<u8>);
impl RxToken for VirtualRxToken {
    fn consume<R, F>(mut self, f: F) -> R
    where
        F: FnOnce(&mut [u8]) -> R,
    {
        f(&mut self.0)
    }
}

struct VirtualTxToken {
    out_tx: mpsc::Sender<Vec<u8>>,
}
impl TxToken for VirtualTxToken {
    fn consume<R, F>(self, len: usize, f: F) -> R
    where
        F: FnOnce(&mut [u8]) -> R,
    {
        let mut buf = vec![0u8; len];
        let res = f(&mut buf);
        let _ = self.out_tx.try_send(buf);
        res
    }
}

struct VirtualTunDevice {
    rx_queue: VecDeque<Vec<u8>>,
    out_tx: mpsc::Sender<Vec<u8>>,
    mtu: usize,
}

impl Device for VirtualTunDevice {
    type RxToken<'a> = VirtualRxToken where Self: 'a;
    type TxToken<'a> = VirtualTxToken where Self: 'a;

    fn receive(&mut self, _timestamp: SmolInstant) -> Option<(Self::RxToken<'_>, Self::TxToken<'_>)> {
        let pkt = self.rx_queue.pop_front()?;
        Some((
            VirtualRxToken(pkt),
            VirtualTxToken {
                out_tx: self.out_tx.clone(),
            },
        ))
    }

    fn transmit(&mut self, _timestamp: SmolInstant) -> Option<Self::TxToken<'_>> {
        Some(VirtualTxToken {
            out_tx: self.out_tx.clone(),
        })
    }

    fn capabilities(&self) -> DeviceCapabilities {
        let mut caps = DeviceCapabilities::default();
        caps.medium = Medium::Ip;
        caps.max_transmission_unit = self.mtu;
        caps
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct ListenKey {
    ip: Ipv4Addr,
    port: u16,
}

struct ActiveConn {
    handle: SocketHandle,
    target: SocketAddr,
    bridged: bool,
    to_local_tx: Option<mpsc::Sender<Vec<u8>>>,
    pending_send: VecDeque<u8>,
    local_closed: bool,
    listen_key: ListenKey,
}

struct BridgeMsg {
    handle: SocketHandle,
    data: Option<Vec<u8>>, // None = EOF from local TcpStream
}

pub async fn run_tun_stack(
    mut in_rx: mpsc::Receiver<Vec<u8>>,
    out_tx: mpsc::Sender<Vec<u8>>,
    ports: VpnTargetPorts,
    dns_upstream: Arc<RwLock<String>>,
    custom_domains: Arc<RwLock<HashMap<String, String>>>,
    logs: LogBus,
    telemetry: LiveTelemetry,
    mut shutdown_rx: tokio::sync::watch::Receiver<bool>,
) {
    let mut device = VirtualTunDevice {
        rx_queue: VecDeque::new(),
        out_tx: out_tx.clone(),
        mtu: 1500,
    };

    let mut iface = Interface::new(IfaceConfig::new(HardwareAddress::Ip), &mut device, SmolInstant::now());
    iface.set_any_ip(true);
    iface.update_ip_addrs(|addrs| {
        let _ = addrs.push(IpCidr::new(IpAddress::Ipv4(Ipv4Address::new(10, 8, 0, 1)), 24));
    });
    // Required by smoltcp 0.11 any_ip ingress check so packets to 198.18.0.x are routed locally.
    let _ = iface
        .routes_mut()
        .add_default_ipv4_route(Ipv4Address::new(10, 8, 0, 1));

    let mut sockets = SocketSet::new(Vec::new());
    let mut conns: Vec<ActiveConn> = Vec::new();
    let (bridge_tx, mut bridge_rx) = mpsc::channel::<BridgeMsg>(2048);

    logs.info("vpn", "用户态 smoltcp 分流 TUN 协议栈已启动");

    let mut tick = tokio::time::interval(std::time::Duration::from_millis(5));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

    let ingest_pkt = |pkt: Vec<u8>,
                      iface: &mut Interface,
                      device: &mut VirtualTunDevice,
                      sockets: &mut SocketSet<'static>,
                      conns: &mut Vec<ActiveConn>| {
        if handle_udp_dns_if_matching(
            &pkt,
            &out_tx,
            &dns_upstream,
            &custom_domains,
            &logs,
            &telemetry,
        ) {
            return;
        }

        let mut is_intercepted_syn = false;
        if let Some((dst_ip, dst_port)) = parse_tcp_syn(&pkt) {
            if is_intercepted_ip(dst_ip) {
                is_intercepted_syn = true;
                if let Some(target_addr) = map_target_addr(dst_ip, dst_port, &ports) {
                    let lkey = ListenKey { ip: dst_ip, port: dst_port };
                    let has_free_listener = conns.iter().any(|c| {
                        c.listen_key == lkey && !c.bridged && {
                            let s = sockets.get::<tcp::Socket>(c.handle);
                            s.state() == tcp::State::Listen
                        }
                    });
                    if !has_free_listener {
                        let buf_sz = if cfg!(target_os = "ios") { 32 * 1024 } else { 64 * 1024 };
                        let rx_buf = SocketBuffer::new(vec![0u8; buf_sz]);
                        let tx_buf = SocketBuffer::new(vec![0u8; buf_sz]);
                        let mut sock = tcp::Socket::new(rx_buf, tx_buf);
                        sock.set_nagle_enabled(false);
                        sock.set_ack_delay(None);
                        let ep = IpEndpoint::new(
                            IpAddress::Ipv4(Ipv4Address::from_bytes(&dst_ip.octets())),
                            dst_port,
                        );
                        if sock.listen(ep).is_ok() {
                            let handle = sockets.add(sock);
                            conns.push(ActiveConn {
                                handle,
                                target: target_addr,
                                bridged: false,
                                to_local_tx: None,
                                pending_send: VecDeque::new(),
                                local_closed: false,
                                listen_key: lkey,
                            });
                        }
                    }
                }
            }
        }

        device.rx_queue.push_back(pkt);
        if is_intercepted_syn {
            // Immediately transition Listen -> SynReceived before inspecting the next SYN in this batch.
            iface.poll(SmolInstant::now(), device, sockets);
        }
    };

    loop {
        tokio::select! {
            _ = shutdown_rx.changed() => {
                if *shutdown_rx.borrow() {
                    break;
                }
            }
            Some(pkt) = in_rx.recv() => {
                ingest_pkt(pkt, &mut iface, &mut device, &mut sockets, &mut conns);
                for _ in 0..31 {
                    match in_rx.try_recv() {
                        Ok(more) => ingest_pkt(more, &mut iface, &mut device, &mut sockets, &mut conns),
                        Err(_) => break,
                    }
                }
                let now = SmolInstant::now();
                iface.poll(now, &mut device, &mut sockets);
            }
            Some(msg) = bridge_rx.recv() => {
                if let Some(c) = conns.iter_mut().find(|c| c.handle == msg.handle) {
                    match msg.data {
                        Some(bytes) => c.pending_send.extend(bytes),
                        None => c.local_closed = true,
                    }
                }
                for _ in 0..31 {
                    match bridge_rx.try_recv() {
                        Ok(more) => {
                            if let Some(c) = conns.iter_mut().find(|c| c.handle == more.handle) {
                                match more.data {
                                    Some(bytes) => c.pending_send.extend(bytes),
                                    None => c.local_closed = true,
                                }
                            }
                        }
                        Err(_) => break,
                    }
                }
            }
            _ = tick.tick() => {}
        }

        let now = SmolInstant::now();
        iface.poll(now, &mut device, &mut sockets);

        let mut to_remove = Vec::new();
        for (idx, c) in conns.iter_mut().enumerate() {
            let sock = sockets.get_mut::<tcp::Socket>(c.handle);

            if !c.bridged && matches!(sock.state(), tcp::State::Established | tcp::State::CloseWait) {
                c.bridged = true;
                let (to_local_tx, to_local_rx) = mpsc::channel::<Vec<u8>>(128);
                c.to_local_tx = Some(to_local_tx);
                let handle = c.handle;
                let target = c.target;
                let b_tx = bridge_tx.clone();
                let logs_c = logs.clone();
                logs.info("vpn", format!("TUN TCP -> {target}"));
                tokio::spawn(async move {
                    bridge_local_tcp(handle, target, to_local_rx, b_tx, logs_c).await;
                });
            }

            if sock.can_recv() {
                if let Some(ref tx) = c.to_local_tx {
                    let mut tmp = [0u8; 8192];
                    while sock.can_recv() {
                        match sock.recv_slice(&mut tmp) {
                            Ok(n) if n > 0 => {
                                if tx.try_send(tmp[..n].to_vec()).is_err() {
                                    break;
                                }
                            }
                            _ => break,
                        }
                    }
                }
            }

            while !c.pending_send.is_empty() && sock.can_send() {
                let (s1, s2) = c.pending_send.as_slices();
                let slice = if !s1.is_empty() { s1 } else { s2 };
                if slice.is_empty() {
                    break;
                }
                match sock.send_slice(slice) {
                    Ok(sent) if sent > 0 => {
                        c.pending_send.drain(..sent);
                    }
                    _ => break,
                }
            }

            if c.local_closed && c.pending_send.is_empty() {
                if matches!(sock.state(), tcp::State::Established | tcp::State::CloseWait) {
                    sock.close();
                }
            }

            if sock.state() == tcp::State::Closed {
                to_remove.push(idx);
            } else if !sock.may_recv() && c.bridged {
                c.to_local_tx = None;
            }
        }

        for idx in to_remove.into_iter().rev() {
            let c = conns.remove(idx);
            sockets.remove(c.handle);
        }

        iface.poll(SmolInstant::now(), &mut device, &mut sockets);
    }
    logs.info("vpn", "smoltcp 分流 TUN 协议栈已停止");
}

async fn bridge_local_tcp(
    handle: SocketHandle,
    target: SocketAddr,
    mut to_local_rx: mpsc::Receiver<Vec<u8>>,
    bridge_tx: mpsc::Sender<BridgeMsg>,
    logs: LogBus,
) {
    let stream = match TcpStream::connect(target).await {
        Ok(s) => s,
        Err(e) => {
            logs.warn("vpn", format!("TUN 转发连接 {target} 失败: {e}"));
            let _ = bridge_tx
                .send(BridgeMsg { handle, data: None })
                .await;
            return;
        }
    };
    let _ = stream.set_nodelay(true);
    let (mut rd, mut wr) = stream.into_split();

    let writer = tokio::spawn(async move {
        while let Some(chunk) = to_local_rx.recv().await {
            if wr.write_all(&chunk).await.is_err() {
                break;
            }
        }
        let _ = wr.shutdown().await;
    });

    let mut buf = vec![0u8; 8192];
    loop {
        match rd.read(&mut buf).await {
            Ok(0) => break,
            Ok(n) => {
                if bridge_tx
                    .send(BridgeMsg {
                        handle,
                        data: Some(buf[..n].to_vec()),
                    })
                    .await
                    .is_err()
                {
                    break;
                }
            }
            Err(e) => {
                logs.warn("vpn", format!("TUN 转发读取 {target} 异常: {e}"));
                break;
            }
        }
    }
    let _ = bridge_tx.send(BridgeMsg { handle, data: None }).await;
    let _ = writer.await;
}

fn is_intercepted_ip(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    o[0] == 198 && o[1] == 18 && o[2] == 0 && (1..=3).contains(&o[3])
}

fn map_target_addr(dst_ip: Ipv4Addr, dst_port: u16, ports: &VpnTargetPorts) -> Option<SocketAddr> {
    let local_ip = Ipv4Addr::new(127, 0, 0, 1);
    let o = dst_ip.octets();
    let local_port = match (o[3], dst_port) {
        (1, 443) | (2, 443) => ports.https_port,
        (1, 80) | (2, 80) => ports.http_port,
        (3, 8443) | (3, 443) | (3, 80) => ports.realtime_port,
        _ => return None,
    };
    Some(SocketAddr::new(local_ip.into(), local_port))
}

fn parse_tcp_syn(pkt: &[u8]) -> Option<(Ipv4Addr, u16)> {
    if pkt.len() < 40 || (pkt[0] >> 4) != 4 || pkt[9] != 6 {
        return None;
    }
    let ihl = ((pkt[0] & 0x0F) as usize) * 4;
    if ihl < 20 || pkt.len() < ihl + 20 {
        return None;
    }
    let dst_ip = Ipv4Addr::new(pkt[16], pkt[17], pkt[18], pkt[19]);
    let dst_port = u16::from_be_bytes([pkt[ihl + 2], pkt[ihl + 3]]);
    let flags = pkt[ihl + 13];
    let is_syn_only = (flags & 0x12) == 0x02;
    if is_syn_only {
        Some((dst_ip, dst_port))
    } else {
        None
    }
}

fn handle_udp_dns_if_matching(
    pkt: &[u8],
    out_tx: &mpsc::Sender<Vec<u8>>,
    dns_upstream: &Arc<RwLock<String>>,
    custom_domains: &Arc<RwLock<HashMap<String, String>>>,
    logs: &LogBus,
    telemetry: &LiveTelemetry,
) -> bool {
    if pkt.len() < 28 || (pkt[0] >> 4) != 4 || pkt[9] != 17 {
        return false;
    }
    let ihl = ((pkt[0] & 0x0F) as usize) * 4;
    if ihl < 20 || pkt.len() < ihl + 8 {
        return false;
    }
    let dst_ip = Ipv4Addr::new(pkt[16], pkt[17], pkt[18], pkt[19]);
    let dst_port = u16::from_be_bytes([pkt[ihl + 2], pkt[ihl + 3]]);
    if dst_ip != Ipv4Addr::new(10, 8, 0, 1) || dst_port != 53 {
        return false;
    }

    let src_ip = Ipv4Addr::new(pkt[12], pkt[13], pkt[14], pkt[15]);
    let src_port = u16::from_be_bytes([pkt[ihl], pkt[ihl + 1]]);
    let udp_len = u16::from_be_bytes([pkt[ihl + 4], pkt[ihl + 5]]) as usize;
    if udp_len < 8 || ihl + udp_len > pkt.len() {
        return true;
    }
    let payload = pkt[ihl + 8..ihl + udp_len].to_vec();

    let out_tx = out_tx.clone();
    let dns_up = dns_upstream.clone();
    let custom = custom_domains.clone();
    let logs = logs.clone();
    let telemetry = telemetry.clone();
    tokio::spawn(async move {
        let up = dns_up.read().await.clone();
        let dom = custom.read().await.clone();
        if let Some((resp_dns, matched)) = handle_dns_query(&payload, &up, &dom).await {
            if let Some((host, ip)) = matched {
                telemetry.inc_dns();
                logs.info("dns", format!("劫持 DNS {host} -> {ip}"));
            }
            let reply_pkt = build_ipv4_udp_packet(dst_ip, dst_port, src_ip, src_port, &resp_dns);
            let _ = out_tx.send(reply_pkt).await;
        }
    });
    true
}

pub fn build_ipv4_udp_packet(
    src_ip: Ipv4Addr,
    src_port: u16,
    dst_ip: Ipv4Addr,
    dst_port: u16,
    payload: &[u8],
) -> Vec<u8> {
    let udp_len = (8 + payload.len()) as u16;
    let total_len = 20 + udp_len;
    let mut pkt = vec![0u8; total_len as usize];
    pkt[0] = 0x45;
    pkt[2..4].copy_from_slice(&total_len.to_be_bytes());
    pkt[6..8].copy_from_slice(&0x4000u16.to_be_bytes());
    pkt[8] = 64;
    pkt[9] = 17;
    pkt[12..16].copy_from_slice(&src_ip.octets());
    pkt[16..20].copy_from_slice(&dst_ip.octets());
    let ip_csum = ipv4_checksum(&pkt[..20]);
    pkt[10..12].copy_from_slice(&ip_csum.to_be_bytes());

    pkt[20..22].copy_from_slice(&src_port.to_be_bytes());
    pkt[22..24].copy_from_slice(&dst_port.to_be_bytes());
    pkt[24..26].copy_from_slice(&udp_len.to_be_bytes());
    pkt[28..].copy_from_slice(payload);
    let udp_csum = udp_ipv4_checksum(src_ip, dst_ip, &pkt[20..]);
    pkt[26..28].copy_from_slice(&udp_csum.to_be_bytes());
    pkt
}

fn ipv4_checksum(hdr: &[u8]) -> u16 {
    let mut sum = 0u32;
    for chunk in hdr.chunks(2) {
        sum += u16::from_be_bytes([chunk[0], chunk[1]]) as u32;
    }
    while (sum >> 16) != 0 {
        sum = (sum & 0xFFFF) + (sum >> 16);
    }
    !(sum as u16)
}

fn udp_ipv4_checksum(src: Ipv4Addr, dst: Ipv4Addr, udp: &[u8]) -> u16 {
    let mut sum = 0u32;
    for chunk in src.octets().chunks(2) {
        sum += u16::from_be_bytes([chunk[0], chunk[1]]) as u32;
    }
    for chunk in dst.octets().chunks(2) {
        sum += u16::from_be_bytes([chunk[0], chunk[1]]) as u32;
    }
    sum += 17u32;
    sum += udp.len() as u32;
    let mut i = 0;
    while i + 1 < udp.len() {
        sum += u16::from_be_bytes([udp[i], udp[i + 1]]) as u32;
        i += 2;
    }
    if i < udp.len() {
        sum += ((udp[i] as u16) << 8) as u32;
    }
    while (sum >> 16) != 0 {
        sum = (sum & 0xFFFF) + (sum >> 16);
    }
    let res = !(sum as u16);
    if res == 0 { 0xFFFF } else { res }
}
