use crate::realtime::{
    fnv1a32, pack_broadcast_0, pack_broadcast_tuple, send_frame_to_conns, ConnSession,
    RealtimeHubState,
};
use crate::server::helpers::msgpack_wire::encode_timestamp_mp;
use chrono::Utc;
use rmpv::Value as MpValue;
use std::collections::HashMap;

pub const MAX_MULTILIVE_INVITATIONS: usize = 100;

#[derive(Debug, Clone)]
pub struct MultiLiveInvitationRecord {
    pub invite_id: String,
    pub user_name: String,
    pub character_master_id: i64,
    pub display_awakening_status: bool,
    pub player_rank: i32,
    pub trophy_master_id_1: Option<i64>,
    pub trophy_master_id_2: Option<i64>,
    pub trophy_master_id_3: Option<i64>,
    pub multi_live_type: i32,
    pub hall_id: String,
    pub member_count: i32,
    pub invited_at_secs: i64,
    pub icon_frame_master_id: i64,
}

impl MultiLiveInvitationRecord {
    /// Serializes to `MultiLiveInvitation` 13-element positional MessagePack array (`[Key(0)]..[Key(12)]`).
    pub fn to_mp(&self, live_member_count: Option<i32>) -> MpValue {
        let opt_i64 = |v: Option<i64>| match v {
            Some(n) => MpValue::from(n),
            None => MpValue::Nil,
        };
        let frame_id = if self.icon_frame_master_id != 0 {
            self.icon_frame_master_id
        } else {
            190001
        };
        MpValue::Array(vec![
            MpValue::String(self.invite_id.clone().into()),
            MpValue::String(self.user_name.clone().into()),
            MpValue::from(self.character_master_id),
            MpValue::Boolean(self.display_awakening_status),
            MpValue::from(self.player_rank),
            opt_i64(self.trophy_master_id_1),
            opt_i64(self.trophy_master_id_2),
            opt_i64(self.trophy_master_id_3),
            MpValue::from(self.multi_live_type),
            MpValue::String(self.hall_id.clone().into()),
            MpValue::from(live_member_count.unwrap_or(self.member_count)),
            encode_timestamp_mp(self.invited_at_secs, 0),
            MpValue::from(frame_id),
        ])
    }
}

#[derive(Default)]
pub struct CommonHubState {
    pub invitations: HashMap<i64, Vec<MultiLiveInvitationRecord>>,
    pub joined_conns: HashMap<i64, Vec<u64>>,
    pub next_invite_seq: u64,
}

impl CommonHubState {
    pub fn remove_conn(&mut self, conn_id: u64) {
        self.joined_conns.retain(|_, list| {
            list.retain(|&id| id != conn_id);
            !list.is_empty()
        });
    }
}

/// Queues a friend invitation and pushes `OnNotifyInviteMultiLiveFromFriend(multiLiveType, hallId, name)`.
pub fn queue_and_push_friend_invite(
    state: &mut RealtimeHubState,
    target_user_id: i64,
    mut inv: MultiLiveInvitationRecord,
) -> usize {
    state.common_hub.next_invite_seq += 1;
    if inv.invite_id.is_empty() {
        inv.invite_id = format!("inv-{}-{}", Utc::now().timestamp_millis(), state.common_hub.next_invite_seq);
    }
    let hall_id = inv.hall_id.clone();
    let inviter_name = inv.user_name.clone();
    let multi_live_type = inv.multi_live_type;

    let entry = state.common_hub.invitations.entry(target_user_id).or_default();
    // Replace existing invite for the same hall to avoid duplicates.
    entry.retain(|x| x.hall_id != hall_id);
    entry.insert(0, inv);
    if entry.len() > MAX_MULTILIVE_INVITATIONS {
        entry.truncate(MAX_MULTILIVE_INVITATIONS);
    }

    push_invite_to_user(state, target_user_id, &hall_id, &inviter_name, multi_live_type)
}

/// Broadcasts `OnNotifyInviteMultiLiveFromFriend(MultiLiveTypes, string hallId, string name)`.
pub fn push_invite_to_user(
    state: &RealtimeHubState,
    target_user_id: i64,
    hall_id: &str,
    inviter_name: &str,
    multi_live_type: i32,
) -> usize {
    let frame = pack_broadcast_tuple(
        "OnNotifyInviteMultiLiveFromFriend",
        vec![
            MpValue::from(multi_live_type),
            MpValue::String(hall_id.into()),
            MpValue::String(inviter_name.into()),
        ],
    );
    let mut targets: Vec<u64> = Vec::new();
    if let Some(cids) = state.common_hub.joined_conns.get(&target_user_id) {
        targets.extend(cids.iter().copied());
    }
    if let Some(cids) = state.user_conns.get(&target_user_id) {
        for &cid in cids {
            let is_common = state
                .conn_sessions
                .get(&cid)
                .map(|s| s.hub == "ICommonHub")
                .unwrap_or(true);
            if is_common && !targets.contains(&cid) {
                targets.push(cid);
            }
        }
    }
    send_frame_to_conns(&state.clients, &targets, &frame)
}

pub fn handle_call(
    state: &mut RealtimeHubState,
    session: &ConnSession,
    method_id: i32,
) -> MpValue {
    if method_id == fnv1a32("JoinAsync") {
        if let Some(uid) = session.user_id {
            let list = state.common_hub.joined_conns.entry(uid).or_default();
            if !list.contains(&session.conn_id) {
                list.push(session.conn_id);
            }
        }
        let frame = pack_broadcast_0("OnJoin");
        send_frame_to_conns(&state.clients, &[session.conn_id], &frame);
        MpValue::Nil
    } else if method_id == fnv1a32("GetMultiLiveInvitationsFromFriendAsync") {
        let Some(uid) = session.user_id else {
            return MpValue::Array(Vec::new());
        };
        let mut out = Vec::new();
        if let Some(list) = state.common_hub.invitations.get(&uid) {
            for inv in list {
                let live_count = state
                    .multilive
                    .rooms
                    .get(&inv.hall_id)
                    .map(|r| r.members.len() as i32);
                // Only keep invitations whose room is still recruiting (or if room is unknown/external, keep)
                let still_open = state
                    .multilive
                    .rooms
                    .get(&inv.hall_id)
                    .map(|r| r.status == 1)
                    .unwrap_or(true);
                if still_open {
                    out.push(inv.to_mp(live_count));
                }
            }
        }
        MpValue::Array(out)
    } else {
        MpValue::Nil
    }
}

pub fn on_disconnect(state: &mut RealtimeHubState, conn_id: u64) {
    state.common_hub.remove_conn(conn_id);
}
