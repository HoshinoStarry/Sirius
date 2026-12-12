pub mod circle_hub;
pub mod common_hub;
pub mod multilive;

use crate::config::{AppConfig, RealtimeMode};
use crate::db::Db;
use crate::log_bus::LogBus;
use crate::server::helpers::auth::decode_jwt;
use crate::server::helpers::msgpack_wire::{json_to_mp, pack_mp, unpack_request};
use crate::server::helpers::sensitive_words::SensitiveWordFilter;
use crate::server::helpers::user_hash::hash_id;
use bytes::Bytes;
use chrono::Utc;
use h2::server as h2_server;
use http::{Response, StatusCode};
use rmpv::Value as MpValue;
use serde::{Deserialize, Serialize};
use serde_json::Value as JsonValue;
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Arc;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, RwLock};
use tokio_rustls::TlsAcceptor;

const MARKER_PAYLOAD: [u8; 4] = [0x93, 0xFF, 0x00, 0x0C];

pub fn fnv1a32(name: &str) -> i32 {
    let mut h: u32 = 2166136261;
    for &b in name.as_bytes() {
        h = (h ^ b as u32).wrapping_mul(16777619);
    }
    h as i32
}

pub fn wrap_grpc_frame(payload: &[u8]) -> Bytes {
    let mut out = Vec::with_capacity(5 + payload.len());
    out.push(0u8);
    out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    out.extend_from_slice(payload);
    Bytes::from(out)
}

pub(crate) fn pack_broadcast_0(method: &str) -> Bytes {
    let msg = MpValue::Array(vec![MpValue::from(fnv1a32(method)), MpValue::Nil]);
    wrap_grpc_frame(&pack_mp(&msg))
}

pub(crate) fn pack_broadcast_1(method: &str, arg: MpValue) -> Bytes {
    let msg = MpValue::Array(vec![MpValue::from(fnv1a32(method)), arg]);
    wrap_grpc_frame(&pack_mp(&msg))
}

pub(crate) fn pack_broadcast_tuple(method: &str, args: Vec<MpValue>) -> Bytes {
    let msg = MpValue::Array(vec![MpValue::from(fnv1a32(method)), MpValue::Array(args)]);
    wrap_grpc_frame(&pack_mp(&msg))
}

pub(crate) fn send_frame_to_conns(
    clients: &HashMap<u64, mpsc::UnboundedSender<Bytes>>,
    conn_ids: &[u64],
    frame: &Bytes,
) -> usize {
    let mut sent = 0usize;
    for cid in conn_ids {
        if let Some(tx) = clients.get(cid) {
            if tx.send(frame.clone()).is_ok() {
                sent += 1;
            }
        }
    }
    sent
}

pub(crate) fn unpack_tuple_args<'a>(raw_args: &'a [MpValue]) -> &'a [MpValue] {
    if raw_args.len() == 1 {
        if let MpValue::Array(inner) = &raw_args[0] {
            return &inner[..];
        }
    }
    raw_args
}

pub(crate) fn mp_as_i64(v: &MpValue) -> Option<i64> {
    match v {
        MpValue::Integer(i) => i.as_i64().or_else(|| i.as_u64().map(|u| u as i64)),
        _ => None,
    }
}

pub(crate) fn mp_as_i32(v: &MpValue) -> Option<i32> {
    mp_as_i64(v).map(|n| n as i32)
}

pub(crate) fn mp_as_bool(v: &MpValue) -> Option<bool> {
    v.as_bool()
}

pub(crate) fn mp_as_str(v: &MpValue) -> Option<&str> {
    v.as_str()
}

pub(crate) fn resolve_hash_uid(db: &Db, user_id: i64) -> String {
    db.get_hash_id_for_user(user_id)
        .ok()
        .flatten()
        .unwrap_or_else(|| hash_id(user_id))
}

pub(crate) struct UserProfileSummary {
    pub name: String,
    pub main_character_master_id: i64,
    pub display_awakening_status: bool,
    pub icon_frame_master_id: i64,
}

pub(crate) fn resolve_user_profile_summary(db: &Db, user_id: i64) -> UserProfileSummary {
    let prof = db.get_user_object(user_id, "UserProfile", user_id).ok().flatten();
    let get_str = |camel: &str, snake: &str, default: &str| -> String {
        prof.as_ref()
            .and_then(|v| v.get(camel).or_else(|| v.get(snake)).and_then(|s| s.as_str()))
            .filter(|s| !s.is_empty())
            .unwrap_or(default)
            .to_string()
    };
    let get_i64 = |camel: &str, snake: &str, default: i64| -> i64 {
        prof.as_ref()
            .and_then(|v| v.get(camel).or_else(|| v.get(snake)).and_then(|n| n.as_i64()))
            .unwrap_or(default)
    };
    let get_bool = |camel: &str, snake: &str, default: bool| -> bool {
        prof.as_ref()
            .and_then(|v| v.get(camel).or_else(|| v.get(snake)).and_then(|b| b.as_bool()))
            .unwrap_or(default)
    };
    UserProfileSummary {
        name: get_str("name", "name", "Player"),
        main_character_master_id: get_i64("mainCharacterMasterId", "main_character_master_id", 110010),
        display_awakening_status: get_bool("displayAwakeningStatus", "display_awakening_status", false),
        icon_frame_master_id: get_i64("iconFrameMasterId", "icon_frame_master_id", 190001),
    }
}

#[derive(Debug, Clone)]
pub struct ConnSession {
    pub conn_id: u64,
    pub hub: String,
    pub user_id: Option<i64>,
    pub hash_user_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MultiLiveMemberSnapshot {
    pub user_id: i64,
    pub member_id: i32,
    pub user_name: String,
    pub is_ready: bool,
    pub difficulty: i32,
    pub score: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MultiLiveRoomSnapshot {
    pub hall_id: String,
    pub key_code: String,
    pub hall_type: i32,
    pub live_setting_master_id: i64,
    pub host_user_id: i64,
    pub is_public: bool,
    pub status: i32,
    pub selected_music_id: i64,
    pub member_count: usize,
    pub members: Vec<MultiLiveMemberSnapshot>,
}

pub struct RealtimeHubState {
    pub rooms: HashMap<i64, Vec<i64>>,
    pub clients: HashMap<u64, mpsc::UnboundedSender<Bytes>>,
    pub next_conn_id: u64,
    pub room_snapshots: HashMap<String, MultiLiveRoomSnapshot>,
    pub user_conns: HashMap<i64, Vec<u64>>,
    pub conn_sessions: HashMap<u64, ConnSession>,
    pub multilive: multilive::MultiLiveState,
    pub circle_hub: circle_hub::CircleHubState,
    pub common_hub: common_hub::CommonHubState,
    pub sensitive_words: Arc<std::sync::RwLock<SensitiveWordFilter>>,
}

impl Default for RealtimeHubState {
    fn default() -> Self {
        Self {
            rooms: HashMap::new(),
            clients: HashMap::new(),
            next_conn_id: 0,
            room_snapshots: HashMap::new(),
            user_conns: HashMap::new(),
            conn_sessions: HashMap::new(),
            multilive: multilive::MultiLiveState::default(),
            circle_hub: circle_hub::CircleHubState::default(),
            common_hub: common_hub::CommonHubState::default(),
            sensitive_words: Arc::new(std::sync::RwLock::new(SensitiveWordFilter::default())),
        }
    }
}

impl RealtimeHubState {
    pub fn list_rooms_snapshot(&self) -> Vec<MultiLiveRoomSnapshot> {
        self.room_snapshots.values().cloned().collect()
    }

    pub fn force_close_room(&mut self, hall_id: &str) -> bool {
        multilive::force_close_room(self, hall_id)
    }

    pub fn active_connection_count(&self) -> usize {
        self.clients.len()
    }

    pub fn push_friend_invite(
        &self,
        target_user_id: i64,
        hall_id: &str,
        inviter_name: &str,
        multi_live_type: i32,
    ) -> usize {
        common_hub::push_invite_to_user(self, target_user_id, hall_id, inviter_name, multi_live_type)
    }

    pub fn push_circle_chat_broadcast(
        &self,
        circle_id: &str,
        member_user_ids: &[i64],
        chat_payload: &JsonValue,
    ) -> usize {
        let chat_mp = if let Some(obj) = chat_payload.as_object() {
            let chat_id = obj.get("chat_id").or_else(|| obj.get("chatId")).and_then(|v| v.as_i64()).unwrap_or(0);
            let uid_str = obj.get("user_id").or_else(|| obj.get("userId")).and_then(|v| v.as_str()).unwrap_or("");
            let msg = obj.get("message").and_then(|v| v.as_str());
            let stamp = obj.get("stamp_id").or_else(|| obj.get("stampId")).and_then(|v| v.as_i64());
            let ts = obj.get("send_time").or_else(|| obj.get("created_at")).and_then(|v| v.as_i64()).unwrap_or_else(|| Utc::now().timestamp());
            let ctype = obj.get("chat_type").or_else(|| obj.get("chatType")).and_then(|v| v.as_i64()).unwrap_or(0) as i32;
            let uname = obj.get("user_name").or_else(|| obj.get("userName")).and_then(|v| v.as_str()).unwrap_or("Player");
            let mchar = obj.get("main_m_character_id").or_else(|| obj.get("mainMCharacterId")).and_then(|v| v.as_i64());
            let awak = obj.get("display_awakening_status").or_else(|| obj.get("displayAwakeningStatus")).and_then(|v| v.as_bool());
            let mention = obj.get("mention_hash_user_id").or_else(|| obj.get("mentionHashUserId")).and_then(|v| v.as_str());
            let frame = obj.get("icon_frame_master_id").or_else(|| obj.get("iconFrameMasterId")).and_then(|v| v.as_i64()).unwrap_or(190001);
            circle_hub::build_circle_chat_result_mp(
                chat_id, uid_str, msg, stamp, ts, ctype, uname, mchar, awak, mention, frame,
            )
        } else {
            json_to_mp(chat_payload)
        };
        circle_hub::push_chat_to_members_and_circle(self, circle_id, member_user_ids, chat_mp)
    }
}

pub async fn run_realtime_server(
    bind: SocketAddr,
    mode: RealtimeMode,
    jwt_secret: String,
    state: Arc<RwLock<RealtimeHubState>>,
    db: Db,
    config: Arc<RwLock<AppConfig>>,
    logs: LogBus,
    mut shutdown_rx: tokio::sync::watch::Receiver<bool>,
    bound_tx: Option<tokio::sync::oneshot::Sender<SocketAddr>>,
    default_tls: Option<TlsAcceptor>,
) {
    if matches!(mode, RealtimeMode::Disabled) {
        if let Some(tx) = bound_tx {
            let _ = tx.send(bind);
        }
        return;
    }

    let custom_tls: Option<TlsAcceptor> = match &mode {
        RealtimeMode::TlsCustom { cert_path, key_path } => {
            match load_custom_tls(cert_path, key_path) {
                Ok(acc) => Some(acc),
                Err(e) => {
                    logs.error("realtime", format!("加载自定义 Realtime 证书失败: {e}"));
                    None
                }
            }
        }
        _ => None,
    };
    let tls_acceptor = custom_tls.or(default_tls);

    let listener = match TcpListener::bind(bind).await {
        Ok(l) => l,
        Err(e) => {
            logs.error("realtime", format!("Realtime 监听 {bind} 失败: {e}"));
            return;
        }
    };
    let actual_addr = listener.local_addr().unwrap_or(bind);
    if let Some(tx) = bound_tx {
        let _ = tx.send(actual_addr);
    }
    let mode_label = if tls_acceptor.is_some() {
        "TLS h2 / h2c 自动识别"
    } else {
        "cleartext h2c"
    };
    logs.info("realtime", format!("Realtime StreamingHub 已启动 ({mode_label}) -> {actual_addr}"));

    loop {
        tokio::select! {
            _ = shutdown_rx.changed() => {
                if *shutdown_rx.borrow() {
                    break;
                }
            }
            accepted = listener.accept() => {
                let Ok((stream, peer)) = accepted else { continue; };
                let _ = stream.set_nodelay(true);

                let rf = config.read().await.remote_forward.clone();
                if rf.enabled && rf.forward_realtime && !rf.realtime_target.trim().is_empty() {
                    let target = normalize_relay_target(&rf.realtime_target);
                    let logs_c = logs.clone();
                    tokio::spawn(async move {
                        relay_tcp(stream, &target, &logs_c).await;
                    });
                    continue;
                }

                let acc = tls_acceptor.clone();
                let st = state.clone();
                let db_c = db.clone();
                let secret = jwt_secret.clone();
                let logs = logs.clone();
                tokio::spawn(async move {
                    let mut first = [0u8; 1];
                    let is_tls = stream
                        .peek(&mut first)
                        .await
                        .map(|n| n > 0 && first[0] == 0x16)
                        .unwrap_or(false);
                    if is_tls {
                        if let Some(acc) = acc {
                            match acc.accept(stream).await {
                                Ok(tls) => serve_h2_conn(tls, peer, st, db_c, secret, logs).await,
                                Err(e) => logs.warn("realtime", format!("Realtime TLS 握手失败: {e}")),
                            }
                        } else {
                            logs.warn("realtime", "收到 Realtime TLS 连接但未配置 TLS 证书");
                        }
                    } else {
                        serve_h2_conn(stream, peer, st, db_c, secret, logs).await;
                    }
                });
            }
        }
    }
}

fn normalize_relay_target(raw: &str) -> String {
    let trimmed = raw.trim();
    let (default_port, host_port) = if let Some(rest) = trimmed.strip_prefix("https://") {
        ("443", rest.split('/').next().unwrap_or(rest))
    } else if let Some(rest) = trimmed.strip_prefix("http://") {
        ("80", rest.split('/').next().unwrap_or(rest))
    } else {
        ("443", trimmed.split('/').next().unwrap_or(trimmed))
    };
    if host_port.contains(':') {
        host_port.to_string()
    } else {
        format!("{host_port}:{default_port}")
    }
}

async fn relay_tcp(mut inbound: TcpStream, target: &str, logs: &LogBus) {
    match TcpStream::connect(target).await {
        Ok(mut outbound) => {
            let _ = outbound.set_nodelay(true);
            if let Err(e) = tokio::io::copy_bidirectional(&mut inbound, &mut outbound).await {
                logs.warn("realtime", format!("Realtime 远端转发中断 ({target}): {e}"));
            }
        }
        Err(e) => {
            logs.warn("realtime", format!("连接远端 Realtime 目标 {target} 失败: {e}"));
        }
    }
}

async fn serve_h2_conn<IO>(
    io: IO,
    _peer: SocketAddr,
    state: Arc<RwLock<RealtimeHubState>>,
    db: Db,
    jwt_secret: String,
    logs: LogBus,
) where
    IO: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
{
    let Ok(mut conn) = h2_server::handshake(io).await else {
        return;
    };
    while let Some(Ok((req, mut respond))) = conn.accept().await {
        let state = state.clone();
        let db = db.clone();
        let jwt_secret = jwt_secret.clone();
        let logs = logs.clone();
        tokio::spawn(async move {
            let path = req.uri().path().to_string();
            let hub = path.trim_start_matches('/').split('/').next().unwrap_or("").to_string();
            let (auth_ok, user_id_opt) = match req
                .headers()
                .get("authorization")
                .and_then(|v| v.to_str().ok())
            {
                Some(s) => {
                    let tok = if s.len() > 7 && s[..7].eq_ignore_ascii_case("bearer ") {
                        s[7..].trim()
                    } else {
                        s.trim()
                    };
                    match decode_jwt(tok, &jwt_secret, false) {
                        Some(uid) => (true, Some(uid)),
                        None => (false, None),
                    }
                }
                None => (true, None),
            };

            if !auth_ok {
                let resp = Response::builder()
                    .status(StatusCode::UNAUTHORIZED)
                    .body(())
                    .unwrap();
                let _ = respond.send_response(resp, true);
                return;
            }

            let resp = Response::builder()
                .status(StatusCode::OK)
                .header("content-type", "application/grpc")
                .header("grpc-encoding", "identity")
                .body(())
                .unwrap();
            let Ok(mut send_stream) = respond.send_response(resp, false) else {
                return;
            };

            // Send mandatory MagicOnion ConnectAsync initial marker frame
            let _ = send_stream.send_data(wrap_grpc_frame(&MARKER_PAYLOAD), false);

            let hash_user_id = user_id_opt
                .map(|uid| resolve_hash_uid(&db, uid))
                .unwrap_or_default();

            let (tx, mut rx) = mpsc::unbounded_channel::<Bytes>();
            let (conn_id, session) = {
                let mut g = state.write().await;
                g.next_conn_id += 1;
                let id = g.next_conn_id;
                let sess = ConnSession {
                    conn_id: id,
                    hub: hub.clone(),
                    user_id: user_id_opt,
                    hash_user_id,
                };
                g.clients.insert(id, tx.clone());
                g.conn_sessions.insert(id, sess.clone());
                if let Some(uid) = user_id_opt {
                    g.user_conns.entry(uid).or_default().push(id);
                }
                (id, sess)
            };

            logs.info(
                "realtime",
                format!("StreamingHub 连接: {hub} (conn={conn_id}, uid={:?})", user_id_opt),
            );

            let writer = tokio::spawn(async move {
                while let Some(frame) = rx.recv().await {
                    if send_stream.send_data(frame, false).is_err() {
                        break;
                    }
                }
                let mut trailers = http::HeaderMap::new();
                trailers.insert("grpc-status", http::HeaderValue::from_static("0"));
                let _ = send_stream.send_trailers(trailers);
            });

            let mut recv = req.into_body();
            let mut buf = Vec::new();
            while let Some(Ok(chunk)) = recv.data().await {
                let _ = recv.flow_control().release_capacity(chunk.len());
                buf.extend_from_slice(&chunk);
                while buf.len() >= 5 {
                    let len = u32::from_be_bytes([buf[1], buf[2], buf[3], buf[4]]) as usize;
                    if buf.len() < 5 + len {
                        break;
                    }
                    let payload = buf[5..5 + len].to_vec();
                    buf.drain(..5 + len);

                    if let Some(reply) = handle_hub_frame(&state, &db, &session, &payload, &logs).await {
                        let _ = tx.send(wrap_grpc_frame(&reply));
                    }
                }
            }

            {
                let mut g = state.write().await;
                multilive::on_disconnect(&mut g, &db, conn_id);
                circle_hub::on_disconnect(&mut g, conn_id);
                common_hub::on_disconnect(&mut g, conn_id);
                g.clients.remove(&conn_id);
                g.conn_sessions.remove(&conn_id);
                if let Some(uid) = user_id_opt {
                    if let Some(list) = g.user_conns.get_mut(&uid) {
                        list.retain(|&id| id != conn_id);
                        if list.is_empty() {
                            g.user_conns.remove(&uid);
                        }
                    }
                }
            }
            drop(tx);
            let _ = writer.await;
        });
    }
}

async fn handle_hub_frame(
    state: &Arc<RwLock<RealtimeHubState>>,
    db: &Db,
    session: &ConnSession,
    payload: &[u8],
    logs: &LogBus,
) -> Option<Vec<u8>> {
    if payload.first() == Some(&0x7E) {
        return Some(vec![0x7F]);
    }
    let val = unpack_request(payload).ok()?;
    let MpValue::Array(arr) = val else {
        return None;
    };
    if arr.len() < 2 {
        return None;
    }

    // FireAndForget frames have 2 elements [methodId, arg]; RPC frames have >= 3 [msgId, methodId, arg...]
    let (msg_id_opt, method_id, raw_args) = if arr.len() == 2 {
        let mid = arr[0].as_i64()? as i32;
        (None, mid, &arr[1..])
    } else {
        let msg_id = arr[0].as_i64()?;
        if msg_id < 0 {
            return None;
        }
        let mid = arr[1].as_i64()? as i32;
        (Some(msg_id), mid, &arr[2..])
    };

    let result = {
        let mut g = state.write().await;
        match session.hub.as_str() {
            "ICircleHub" => circle_hub::handle_call(&mut g, db, session, method_id, raw_args),
            "ICommonHub" => common_hub::handle_call(&mut g, session, method_id),
            "IMultiLiveHub" => multilive::handle_call(&mut g, db, session, method_id, raw_args),
            _ => MpValue::Nil,
        }
    };

    logs.info(
        "realtime",
        format!("{} msgId={:?} methodId={method_id}", session.hub, msg_id_opt),
    );

    msg_id_opt.map(|msg_id| {
        let reply = MpValue::Array(vec![
            MpValue::from(msg_id),
            MpValue::from(method_id),
            result,
        ]);
        pack_mp(&reply)
    })
}

fn load_custom_tls(cert_path: &str, key_path: &str) -> anyhow::Result<TlsAcceptor> {
    let cert_file = std::fs::File::open(cert_path)?;
    let mut cert_reader = std::io::BufReader::new(cert_file);
    let certs: Vec<_> = rustls_pemfile::certs(&mut cert_reader)
        .collect::<Result<Vec<_>, _>>()?;

    let key_file = std::fs::File::open(key_path)?;
    let mut key_reader = std::io::BufReader::new(key_file);
    let key = rustls_pemfile::private_key(&mut key_reader)?
        .ok_or_else(|| anyhow::anyhow!("未找到私钥 PEM"))?;

    let mut cfg = rustls::ServerConfig::builder()
        .with_no_client_auth()
        .with_single_cert(certs, key)?;
    cfg.alpn_protocols = vec![b"h2".to_vec()];
    Ok(TlsAcceptor::from(Arc::new(cfg)))
}
