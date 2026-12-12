use crate::db::Db;
use crate::realtime::{
    fnv1a32, mp_as_bool, mp_as_i64, mp_as_str, pack_broadcast_0, pack_broadcast_1,
    resolve_hash_uid, resolve_user_profile_summary, send_frame_to_conns, ConnSession,
    RealtimeHubState,
};
use crate::server::helpers::msgpack_wire::encode_timestamp_mp;
use chrono::Utc;
use rmpv::Value as MpValue;
use std::collections::{HashMap, HashSet};

const MAX_CHAT_HISTORY: usize = 100;
const MAX_ACTIVITY_HISTORY: usize = 100;
const MAX_CHAT_LEN: usize = 140;
const DEFAULT_ICON_FRAME_ID: i64 = 190001;

#[derive(Default)]
pub struct CircleHubState {
    pub circle_conns: HashMap<String, Vec<u64>>,
    pub conn_circle: HashMap<u64, String>,
}

impl CircleHubState {
    pub fn remove_conn(&mut self, conn_id: u64) {
        if let Some(cid) = self.conn_circle.remove(&conn_id) {
            if let Some(list) = self.circle_conns.get_mut(&cid) {
                list.retain(|&id| id != conn_id);
                if list.is_empty() {
                    self.circle_conns.remove(&cid);
                }
            }
        }
    }
}

pub fn lookup_user_circle_id(db: &Db, user_id: i64) -> Option<String> {
    if let Ok(Some(cid)) = db.get_user_kv(user_id, "circle_id") {
        if !cid.is_empty() {
            return Some(cid);
        }
    }
    if let Ok(Some(user)) = db.get_user_object(user_id, "User", user_id) {
        if let Some(cid) = user
            .get("circleId")
            .or_else(|| user.get("circle_id"))
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
        {
            return Some(cid.to_string());
        }
    }
    let circles = db.list_user_circles(user_id).ok()?;
    circles
        .first()
        .and_then(|c| c.get("circle_id").and_then(|v| v.as_str()))
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
}

#[allow(clippy::too_many_arguments)]
pub fn build_circle_chat_result_mp(
    chat_id: i64,
    hash_user_id: &str,
    message: Option<&str>,
    stamp_id: Option<i64>,
    send_time_secs: i64,
    chat_type: i32,
    user_name: &str,
    main_char_id: Option<i64>,
    display_awakening: Option<bool>,
    mention_hash_user_id: Option<&str>,
    icon_frame_master_id: i64,
) -> MpValue {
    let frame_id = if icon_frame_master_id != 0 {
        icon_frame_master_id
    } else {
        DEFAULT_ICON_FRAME_ID
    };
    MpValue::Array(vec![
        MpValue::from(chat_id),
        MpValue::String(hash_user_id.into()),
        match message {
            Some(m) if !m.is_empty() => MpValue::String(m.into()),
            _ => MpValue::Nil,
        },
        match stamp_id {
            Some(s) if s > 0 => MpValue::from(s),
            _ => MpValue::Nil,
        },
        encode_timestamp_mp(send_time_secs, 0),
        MpValue::from(chat_type),
        MpValue::String(user_name.into()),
        match main_char_id {
            Some(id) if id > 0 => MpValue::from(id),
            _ => MpValue::Nil,
        },
        match display_awakening {
            Some(b) => MpValue::Boolean(b),
            None => MpValue::Nil,
        },
        match mention_hash_user_id {
            Some(m) if !m.is_empty() => MpValue::String(m.into()),
            _ => MpValue::Nil,
        },
        MpValue::from(frame_id),
    ])
}

pub fn broadcast_to_circle(
    state: &RealtimeHubState,
    circle_id: &str,
    frame: &bytes::Bytes,
) -> usize {
    let Some(cids) = state.circle_hub.circle_conns.get(circle_id) else {
        return 0;
    };
    send_frame_to_conns(&state.clients, cids, frame)
}

pub fn broadcast_circle_chat_record(
    state: &RealtimeHubState,
    circle_id: &str,
    chat_mp: MpValue,
) -> usize {
    let frame = pack_broadcast_1("OnReceiveChat", chat_mp);
    broadcast_to_circle(state, circle_id, &frame)
}

pub fn push_chat_to_members_and_circle(
    state: &RealtimeHubState,
    circle_id: &str,
    member_user_ids: &[i64],
    chat_mp: MpValue,
) -> usize {
    let frame = pack_broadcast_1("OnReceiveChat", chat_mp);
    let mut targets: HashSet<u64> = HashSet::new();
    if !circle_id.is_empty() {
        if let Some(cids) = state.circle_hub.circle_conns.get(circle_id) {
            targets.extend(cids.iter().copied());
        }
    }
    for uid in member_user_ids {
        if let Some(cids) = state.user_conns.get(uid) {
            for &cid in cids {
                let is_circle = state
                    .conn_sessions
                    .get(&cid)
                    .map(|s| s.hub == "ICircleHub")
                    .unwrap_or(true);
                if is_circle {
                    targets.insert(cid);
                }
            }
        }
    }
    let vec_targets: Vec<u64> = targets.into_iter().collect();
    send_frame_to_conns(&state.clients, &vec_targets, &frame)
}

pub fn handle_call(
    state: &mut RealtimeHubState,
    db: &Db,
    session: &ConnSession,
    method_id: i32,
    raw_args: &[MpValue],
) -> MpValue {
    if method_id == fnv1a32("JoinAsync") {
        if let Some(uid) = session.user_id {
            if let Some(circle_id) = lookup_user_circle_id(db, uid) {
                state.circle_hub.remove_conn(session.conn_id);
                state
                    .circle_hub
                    .conn_circle
                    .insert(session.conn_id, circle_id.clone());
                let list = state
                    .circle_hub
                    .circle_conns
                    .entry(circle_id)
                    .or_default();
                if !list.contains(&session.conn_id) {
                    list.push(session.conn_id);
                }
            }
        }
        // Note: CircleHubReceiver.OnJoinStatus throws NotImplementedException in the client,
        // so only emit OnJoin().
        let frame = pack_broadcast_0("OnJoin");
        send_frame_to_conns(&state.clients, &[session.conn_id], &frame);
        MpValue::Nil
    } else if method_id == fnv1a32("TrySendChatAsync") {
        let Some(uid) = session.user_id else {
            return MpValue::Array(vec![MpValue::from(4)]); // NotFinishedJoin
        };
        let circle_id = state
            .circle_hub
            .conn_circle
            .get(&session.conn_id)
            .cloned()
            .or_else(|| lookup_user_circle_id(db, uid));
        let Some(circle_id) = circle_id else {
            return MpValue::Array(vec![MpValue::from(4)]); // NotFinishedJoin
        };

        let Some(MpValue::Array(payload)) = raw_args.first() else {
            return MpValue::Array(vec![MpValue::from(4)]);
        };
        let msg = payload.first().and_then(mp_as_str).unwrap_or("");
        let stamp_id = payload.get(1).and_then(mp_as_i64);
        let profile = resolve_user_profile_summary(db, uid);
        let user_name = payload
            .get(2)
            .and_then(mp_as_str)
            .filter(|s| !s.is_empty())
            .unwrap_or(&profile.name);
        let main_char_id = payload
            .get(3)
            .and_then(mp_as_i64)
            .filter(|&v| v > 0)
            .or(Some(profile.main_character_master_id));
        let display_awakening = payload
            .get(4)
            .and_then(mp_as_bool)
            .or(Some(profile.display_awakening_status));
        let mention_hash = payload.get(5).and_then(mp_as_str);
        let icon_frame_id = payload
            .get(6)
            .and_then(mp_as_i64)
            .filter(|&v| v > 0)
            .unwrap_or(profile.icon_frame_master_id);

        if stamp_id.is_none() && msg.chars().count() > MAX_CHAT_LEN {
            return MpValue::Array(vec![MpValue::from(2)]); // LongWordLength
        }
        let filtered_msg: String = if stamp_id.is_none() && !msg.is_empty() {
            let guard = state
                .sensitive_words
                .read()
                .unwrap_or_else(|e| e.into_inner());
            match guard.filter_or_reject(msg) {
                Ok(m) => m,
                Err(_) => return MpValue::Array(vec![MpValue::from(3)]), // NgWordContained
            }
        } else {
            msg.to_string()
        };

        let now = Utc::now().timestamp();
        let stamp_db = stamp_id.unwrap_or(0);
        let Ok(chat_id) = db.add_circle_chat(&circle_id, uid, 0, &filtered_msg, stamp_db, now) else {
            return MpValue::Array(vec![MpValue::from(4)]);
        };

        let hash_uid = if !session.hash_user_id.is_empty() {
            session.hash_user_id.clone()
        } else {
            resolve_hash_uid(db, uid)
        };
        let chat_mp = build_circle_chat_result_mp(
            chat_id,
            &hash_uid,
            if filtered_msg.is_empty() { None } else { Some(&filtered_msg) },
            stamp_id,
            now,
            0,
            user_name,
            main_char_id,
            display_awakening,
            mention_hash,
            icon_frame_id,
        );
        broadcast_circle_chat_record(state, &circle_id, chat_mp);
        MpValue::Array(vec![MpValue::from(0)]) // CircleChatSendErrorCodes.None
    } else if method_id == fnv1a32("GetChatsAsync") {
        let Some(uid) = session.user_id else {
            return MpValue::Array(Vec::new());
        };
        let circle_id = state
            .circle_hub
            .conn_circle
            .get(&session.conn_id)
            .cloned()
            .or_else(|| lookup_user_circle_id(db, uid));
        let Some(circle_id) = circle_id else {
            return MpValue::Array(Vec::new());
        };
        let last_id = raw_args.first().and_then(mp_as_i64);
        let rows = db
            .list_circle_chats(&circle_id, MAX_CHAT_HISTORY)
            .unwrap_or_default();
        let mut out = Vec::new();
        for rec in rows.into_iter().rev() {
            if let Some(since_id) = last_id {
                if rec.chat_id <= since_id {
                    continue;
                }
            }
            let hash_uid = resolve_hash_uid(db, rec.user_id);
            let prof = resolve_user_profile_summary(db, rec.user_id);
            let stamp_opt = if rec.stamp_master_id > 0 {
                Some(rec.stamp_master_id)
            } else {
                None
            };
            let msg_opt = if rec.message.is_empty() {
                None
            } else {
                Some(rec.message.as_str())
            };
            out.push(build_circle_chat_result_mp(
                rec.chat_id,
                &hash_uid,
                msg_opt,
                stamp_opt,
                rec.created_at,
                rec.chat_type as i32,
                &prof.name,
                Some(prof.main_character_master_id),
                Some(prof.display_awakening_status),
                None,
                prof.icon_frame_master_id,
            ));
        }
        MpValue::Array(out)
    } else if method_id == fnv1a32("GetReadChatAsync") {
        let Some(uid) = session.user_id else {
            return MpValue::Array(vec![MpValue::from(0), MpValue::from(0)]);
        };
        let circle_id = state
            .circle_hub
            .conn_circle
            .get(&session.conn_id)
            .cloned()
            .or_else(|| lookup_user_circle_id(db, uid));
        let Some(circle_id) = circle_id else {
            return MpValue::Array(vec![MpValue::from(0), MpValue::from(0)]);
        };
        let last_read = db
            .list_circle_read_states(&circle_id)
            .unwrap_or_default()
            .into_iter()
            .find(|r| r.user_id == uid)
            .map(|r| r.last_read_chat_id)
            .unwrap_or(0);
        let latest_chat = db
            .list_circle_chats(&circle_id, 1)
            .unwrap_or_default()
            .first()
            .map(|c| c.chat_id)
            .unwrap_or(0);
        MpValue::Array(vec![MpValue::from(last_read), MpValue::from(latest_chat)])
    } else if method_id == fnv1a32("SaveReadChatAsync") {
        if let Some(uid) = session.user_id {
            let circle_id = state
                .circle_hub
                .conn_circle
                .get(&session.conn_id)
                .cloned()
                .or_else(|| lookup_user_circle_id(db, uid));
            if let Some(circle_id) = circle_id {
                if let Some(last_read_id) = raw_args.first().and_then(mp_as_i64) {
                    let now = Utc::now().timestamp();
                    let _ = db.upsert_circle_read_state(&circle_id, uid, last_read_id, now);
                    let latest_chat = db
                        .list_circle_chats(&circle_id, 1)
                        .unwrap_or_default()
                        .first()
                        .map(|c| c.chat_id)
                        .unwrap_or(last_read_id);
                    let frame = pack_broadcast_1(
                        "OnReceiveReadChat",
                        MpValue::Array(vec![MpValue::from(last_read_id), MpValue::from(latest_chat)]),
                    );
                    send_frame_to_conns(&state.clients, &[session.conn_id], &frame);
                }
            }
        }
        MpValue::Nil
    } else if method_id == fnv1a32("DeleteChatAsync") {
        if let Some(uid) = session.user_id {
            let circle_id = state
                .circle_hub
                .conn_circle
                .get(&session.conn_id)
                .cloned()
                .or_else(|| lookup_user_circle_id(db, uid));
            if let Some(circle_id) = circle_id {
                if let Some(chat_id) = raw_args.first().and_then(mp_as_i64) {
                    if db.delete_circle_chat(&circle_id, chat_id).unwrap_or(false) {
                        let frame = pack_broadcast_1("OnDeleteChat", MpValue::from(chat_id));
                        broadcast_to_circle(state, &circle_id, &frame);
                    }
                }
            }
        }
        MpValue::Nil
    } else if method_id == fnv1a32("GetActivityLogsAsync") {
        let Some(uid) = session.user_id else {
            return MpValue::Array(Vec::new());
        };
        let circle_id = state
            .circle_hub
            .conn_circle
            .get(&session.conn_id)
            .cloned()
            .or_else(|| lookup_user_circle_id(db, uid));
        let Some(circle_id) = circle_id else {
            return MpValue::Array(Vec::new());
        };
        let rows = db
            .list_circle_activity_logs(&circle_id, MAX_ACTIVITY_HISTORY)
            .unwrap_or_default();
        let out: Vec<MpValue> = rows
            .into_iter()
            .map(|rec| {
                let hash_uid = resolve_hash_uid(db, rec.user_id);
                let prof = resolve_user_profile_summary(db, rec.user_id);
                let log_val = serde_json::from_str::<serde_json::Value>(&rec.payload_json)
                    .ok()
                    .and_then(|v| {
                        v.get("log_value")
                            .or_else(|| v.get("value"))
                            .and_then(|s| s.as_str())
                            .map(|s| s.to_string())
                    });
                MpValue::Array(vec![
                    MpValue::String(hash_uid.into()),
                    MpValue::String(prof.name.into()),
                    MpValue::from(prof.main_character_master_id),
                    MpValue::Boolean(prof.display_awakening_status),
                    MpValue::from(rec.activity_type as i32),
                    match log_val {
                        Some(s) => MpValue::String(s.into()),
                        None => MpValue::Nil,
                    },
                    MpValue::from(rec.log_id),
                    encode_timestamp_mp(rec.created_at, 0),
                ])
            })
            .collect();
        MpValue::Array(out)
    } else {
        MpValue::Nil
    }
}

pub fn on_disconnect(state: &mut RealtimeHubState, conn_id: u64) {
    state.circle_hub.remove_conn(conn_id);
}
