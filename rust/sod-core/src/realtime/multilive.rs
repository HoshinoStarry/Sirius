use crate::db::{Db, MultiRoomMemberRecord, MultiRoomRecord};
use crate::realtime::circle_hub::{
    broadcast_circle_chat_record, build_circle_chat_result_mp, lookup_user_circle_id,
};
use crate::realtime::common_hub::{queue_and_push_friend_invite, MultiLiveInvitationRecord};
use crate::realtime::{
    fnv1a32, mp_as_bool, mp_as_i32, mp_as_i64, mp_as_str, pack_broadcast_0, pack_broadcast_1,
    pack_broadcast_tuple, resolve_hash_uid, resolve_user_profile_summary, send_frame_to_conns,
    unpack_tuple_args, ConnSession, MultiLiveMemberSnapshot, MultiLiveRoomSnapshot,
    RealtimeHubState,
};
use bytes::Bytes;
use chrono::Utc;
use rand::Rng;
use rmpv::Value as MpValue;
use std::collections::HashMap;

pub const MAX_MEMBERS: usize = 4;

// MultiLiveHallStatus
pub const HALL_STATUS_RECRUITING: i32 = 1;
pub const HALL_STATUS_STANDBY_GAME: i32 = 2;
pub const HALL_STATUS_READY_GAME: i32 = 3;
pub const HALL_STATUS_BEFORE_GAME_CALCULATE: i32 = 4;
pub const HALL_STATUS_PLAYING_GAME: i32 = 5;

// MultiLiveUserStatus
pub const USER_STATUS_JOINED: i32 = 0;
pub const USER_STATUS_SELECTED_MUSIC: i32 = 1;
pub const USER_STATUS_SELECTED_DIFFICULTY: i32 = 2;
pub const USER_STATUS_READY_GAME: i32 = 3;
pub const USER_STATUS_BEFORE_GAME_CALCULATE: i32 = 4;
pub const USER_STATUS_PLAYING_GAME: i32 = 5;
pub const USER_STATUS_EXIT_GAME: i32 = 6;

// MultiLiveJoinErrorCodes
pub const JOIN_ERR_NONE: i32 = 0;
pub const JOIN_ERR_REACHED_MAX_MEMBER: i32 = 1;
pub const JOIN_ERR_ROOM_CLOSED: i32 = 2;
pub const JOIN_ERR_NOT_FOUND_HALL: i32 = 3;

// MultiLiveHallType
pub const HALL_TYPE_SIRIUS: i32 = 11;
pub const HALL_TYPE_TEAM_CHALLENGE: i32 = 21;

#[derive(Debug, Clone)]
pub struct MultiLiveMember {
    pub conn_id: u64,
    pub user_id: i64,
    pub member_id: i32,
    pub hash_user_id: String,
    pub user_name: String,
    pub user_name_plate_color_id: i64,
    pub leader_character: MpValue,
    pub is_random_music: bool,
    pub selected_music_id: i64,
    pub status: i32,
    pub difficulty: i32,
    pub clear_lamp: i32,
    pub score: i64,
    pub is_exit_game: bool,
    pub is_afk: bool,
    pub is_ready_decide_member: bool,
    pub goal_difficulty_tc: Option<i32>,
}

impl MultiLiveMember {
    pub fn to_mp(&self) -> MpValue {
        // MultiLiveUser: 14 fields [Key(0)]..[Key(13)]
        MpValue::Array(vec![
            MpValue::from(self.member_id),
            MpValue::String(self.user_name.clone().into()),
            MpValue::Boolean(self.is_random_music),
            MpValue::from(self.selected_music_id),
            MpValue::from(self.status),
            self.leader_character.clone(),
            MpValue::from(self.user_name_plate_color_id),
            MpValue::from(self.difficulty),
            MpValue::from(self.clear_lamp),
            MpValue::from(self.score),
            MpValue::String(self.hash_user_id.clone().into()),
            MpValue::Boolean(self.is_exit_game),
            MpValue::Boolean(self.is_afk),
            MpValue::Boolean(self.is_ready_decide_member),
        ])
    }

    pub fn is_selected_music(&self) -> bool {
        self.is_random_music || self.selected_music_id != 0 || self.status >= USER_STATUS_SELECTED_MUSIC
    }
}

#[derive(Debug, Clone)]
pub struct MultiLiveRoom {
    pub hall_id: String,
    pub key_code: i32,
    pub hall_type: i32,
    pub live_setting_master_id: i64,
    pub host_user_id: i64,
    pub host_member_id: i32,
    pub is_public: bool,
    pub status: i32,
    pub selected_music_id: i64,
    pub multi_live_id: i64,
    pub next_member_id: i32,
    pub team_challenge_difficulty: i32,
    pub team_challenge_goal_value: i64,
    pub members: Vec<MultiLiveMember>,
    pub created_at: i64,
}

impl MultiLiveRoom {
    pub fn conn_ids(&self) -> Vec<u64> {
        self.members.iter().map(|m| m.conn_id).collect()
    }

    pub fn other_conn_ids(&self, exclude_conn_id: u64) -> Vec<u64> {
        self.members
            .iter()
            .filter(|m| m.conn_id != exclude_conn_id)
            .map(|m| m.conn_id)
            .collect()
    }

    pub fn is_team_challenge(&self) -> bool {
        self.hall_type == HALL_TYPE_TEAM_CHALLENGE || self.live_setting_master_id == 21
    }

    pub fn can_open_hall(&self) -> bool {
        !self.is_public && self.status == HALL_STATUS_RECRUITING
    }

    pub fn fetch_users_result_mp(&self) -> MpValue {
        let users: Vec<MpValue> = self.members.iter().map(MultiLiveMember::to_mp).collect();
        MpValue::Array(vec![
            MpValue::from(self.host_member_id),
            MpValue::Array(users),
            MpValue::Boolean(self.can_open_hall()),
        ])
    }

    pub fn to_snapshot(&self) -> MultiLiveRoomSnapshot {
        MultiLiveRoomSnapshot {
            hall_id: self.hall_id.clone(),
            key_code: if self.key_code > 0 {
                format!("{:06}", self.key_code)
            } else {
                String::new()
            },
            hall_type: self.hall_type,
            live_setting_master_id: self.live_setting_master_id,
            host_user_id: self.host_user_id,
            is_public: self.is_public,
            status: self.status,
            selected_music_id: self.selected_music_id,
            member_count: self.members.len(),
            members: self
                .members
                .iter()
                .map(|m| MultiLiveMemberSnapshot {
                    user_id: m.user_id,
                    member_id: m.member_id,
                    user_name: m.user_name.clone(),
                    is_ready: m.is_ready_decide_member || m.status >= USER_STATUS_READY_GAME,
                    difficulty: m.difficulty,
                    score: m.score,
                })
                .collect(),
        }
    }

    pub fn reset_for_new_round(&mut self) {
        self.status = HALL_STATUS_RECRUITING;
        self.selected_music_id = 0;
        for m in &mut self.members {
            m.is_random_music = false;
            m.selected_music_id = 0;
            m.status = USER_STATUS_JOINED;
            m.difficulty = 0;
            m.clear_lamp = 0;
            m.score = 0;
            m.is_exit_game = false;
            m.is_afk = false;
            m.is_ready_decide_member = false;
            m.goal_difficulty_tc = None;
        }
    }
}

#[derive(Default)]
pub struct MultiLiveState {
    pub rooms: HashMap<String, MultiLiveRoom>,
    pub key_codes: HashMap<i32, String>,
    pub conn_room: HashMap<u64, String>,
    pub next_multi_live_id: i64,
}

fn normalize_leader_character(raw: Option<&MpValue>) -> MpValue {
    if let Some(MpValue::Array(arr)) = raw {
        if arr.len() >= 11 {
            return MpValue::Array(arr[..11].to_vec());
        }
        let mut padded = arr.clone();
        while padded.len() < 11 {
            padded.push(match padded.len() {
                0 | 1 | 9 | 10 => MpValue::from(0),
                7 => MpValue::Boolean(false),
                _ => MpValue::Nil,
            });
        }
        return MpValue::Array(padded);
    }
    MpValue::Array(vec![
        MpValue::from(110010),
        MpValue::from(0),
        MpValue::from(1),
        MpValue::Nil,
        MpValue::Nil,
        MpValue::Nil,
        MpValue::Nil,
        MpValue::Boolean(false),
        MpValue::Nil,
        MpValue::from(0),
        MpValue::from(180001),
    ])
}

fn generate_hall_id(state: &MultiLiveState) -> String {
    let mut rng = rand::thread_rng();
    for _ in 0..32 {
        let id = format!("{:08}", rng.gen_range(10_000_000..99_999_999));
        if !state.rooms.contains_key(&id) {
            return id;
        }
    }
    format!("{}", Utc::now().timestamp_millis())
}

fn generate_key_code(state: &MultiLiveState) -> i32 {
    let mut rng = rand::thread_rng();
    for _ in 0..64 {
        let code = rng.gen_range(100_000..=999_999);
        if !state.key_codes.contains_key(&code) {
            return code;
        }
    }
    100_000
}

fn sync_room_to_state_and_db(
    room_snapshots: &mut HashMap<String, MultiLiveRoomSnapshot>,
    db: &Db,
    room: &MultiLiveRoom,
) {
    room_snapshots.insert(room.hall_id.clone(), room.to_snapshot());
    let now = Utc::now().timestamp();
    let rec = MultiRoomRecord {
        room_id: room.hall_id.clone(),
        key_code: if room.key_code > 0 {
            format!("{:06}", room.key_code)
        } else {
            String::new()
        },
        hall_type: room.hall_type as i64,
        live_setting_master_id: room.live_setting_master_id,
        host_user_id: room.host_user_id,
        status: room.status as i64,
        is_public: room.is_public,
        selected_music_id: room.selected_music_id,
        data_json: "{}".to_string(),
        created_at: room.created_at,
        updated_at: now,
    };
    let _ = db.upsert_multi_room(&rec);
    for m in &room.members {
        let mrec = MultiRoomMemberRecord {
            room_id: room.hall_id.clone(),
            user_id: m.user_id,
            member_id: m.member_id as i64,
            is_ready: m.is_ready_decide_member || m.status >= USER_STATUS_READY_GAME,
            difficulty: m.difficulty as i64,
            data_json: "{}".to_string(),
            joined_at: now,
        };
        let _ = db.upsert_multi_room_member(&mrec);
    }
}

fn join_error_mp(code: i32) -> MpValue {
    // MultiLiveJoinResult: 6 fields [ErrorCode, HallId, MemberId, KeyCode, LiveSettingMasterId, RestrictionFinishedAt]
    MpValue::Array(vec![
        MpValue::from(code),
        MpValue::String("".into()),
        MpValue::from(0),
        MpValue::from(0),
        MpValue::from(0),
        MpValue::Nil,
    ])
}

fn join_success_mp(room: &MultiLiveRoom, member_id: i32) -> MpValue {
    MpValue::Array(vec![
        MpValue::from(JOIN_ERR_NONE),
        MpValue::String(room.hall_id.clone().into()),
        MpValue::from(member_id),
        MpValue::from(room.key_code),
        MpValue::from(room.live_setting_master_id),
        MpValue::Nil,
    ])
}

fn create_private_hall_success_mp(hall_id: &str, member_id: i32, key_code: i32) -> MpValue {
    // MultiLiveCreatePrivateHallResult: 5 fields [IsSucceeded, HallId, MemberId, PrivateHallKeyCode, RestrictionFinishedAt]
    MpValue::Array(vec![
        MpValue::Boolean(true),
        MpValue::String(hall_id.into()),
        MpValue::from(member_id),
        MpValue::from(key_code),
        MpValue::Nil,
    ])
}

fn infer_hall_type(live_setting_master_id: i64) -> i32 {
    match live_setting_master_id {
        21 => HALL_TYPE_TEAM_CHALLENGE,
        14 | 15 => live_setting_master_id as i32,
        _ => HALL_TYPE_SIRIUS,
    }
}

fn effective_user_id(session: &ConnSession) -> i64 {
    session.user_id.unwrap_or(session.conn_id as i64)
}

fn effective_hash_uid(db: &Db, session: &ConnSession) -> String {
    if !session.hash_user_id.is_empty() {
        return session.hash_user_id.clone();
    }
    if let Some(uid) = session.user_id {
        return resolve_hash_uid(db, uid);
    }
    format!("guest-{}", session.conn_id)
}

fn pick_lotted_music(room: &MultiLiveRoom, db: &Db) -> i64 {
    let specific: Vec<i64> = room
        .members
        .iter()
        .filter(|m| !m.is_random_music && m.selected_music_id > 0)
        .map(|m| m.selected_music_id)
        .collect();
    if !specific.is_empty() {
        let idx = rand::thread_rng().gen_range(0..specific.len());
        return specific[idx];
    }
    let any_positive: Vec<i64> = room
        .members
        .iter()
        .filter(|m| m.selected_music_id > 0)
        .map(|m| m.selected_music_id)
        .collect();
    if !any_positive.is_empty() {
        let idx = rand::thread_rng().gen_range(0..any_positive.len());
        return any_positive[idx];
    }
    if let Ok(ids) = db.list_indexed_music_ids() {
        if !ids.is_empty() {
            let idx = rand::thread_rng().gen_range(0..ids.len());
            return ids[idx];
        }
    }
    10001
}

fn add_member_to_room(
    room: &mut MultiLiveRoom,
    session: &ConnSession,
    db: &Db,
    user_name: &str,
    plate_color_id: i64,
    leader_character: MpValue,
) -> MultiLiveMember {
    let member_id = room.next_member_id;
    room.next_member_id += 1;
    let member = MultiLiveMember {
        conn_id: session.conn_id,
        user_id: effective_user_id(session),
        member_id,
        hash_user_id: effective_hash_uid(db, session),
        user_name: user_name.to_string(),
        user_name_plate_color_id: plate_color_id,
        leader_character,
        is_random_music: false,
        selected_music_id: 0,
        status: USER_STATUS_JOINED,
        difficulty: 0,
        clear_lamp: 0,
        score: 0,
        is_exit_game: false,
        is_afk: false,
        is_ready_decide_member: false,
        goal_difficulty_tc: None,
    };
    room.members.push(member.clone());
    member
}

fn check_and_emit_lot_music(
    room: &mut MultiLiveRoom,
    next_multi_live_id: &mut i64,
    db: &Db,
    clients: &HashMap<u64, tokio::sync::mpsc::UnboundedSender<Bytes>>,
) {
    if room.members.is_empty() || room.selected_music_id != 0 {
        return;
    }
    if !room.members.iter().all(MultiLiveMember::is_selected_music) {
        return;
    }
    let music_id = pick_lotted_music(room, db);
    *next_multi_live_id += 1;
    let ml_id = *next_multi_live_id;
    room.selected_music_id = music_id;
    room.multi_live_id = ml_id;
    let frame = pack_broadcast_tuple(
        "OnLotMusic",
        vec![MpValue::from(music_id), MpValue::from(ml_id)],
    );
    send_frame_to_conns(clients, &room.conn_ids(), &frame);
}

fn check_and_emit_go_game(
    room: &mut MultiLiveRoom,
    clients: &HashMap<u64, tokio::sync::mpsc::UnboundedSender<Bytes>>,
) {
    if room.members.is_empty() || room.status >= HALL_STATUS_READY_GAME {
        return;
    }
    let all_selected = room
        .members
        .iter()
        .all(|m| m.status >= USER_STATUS_SELECTED_DIFFICULTY && m.difficulty > 0);
    if !all_selected {
        return;
    }
    room.status = HALL_STATUS_READY_GAME;
    let frame = pack_broadcast_0("OnGoGame");
    send_frame_to_conns(clients, &room.conn_ids(), &frame);
}

fn check_and_emit_before_game_calc(
    room: &mut MultiLiveRoom,
    clients: &HashMap<u64, tokio::sync::mpsc::UnboundedSender<Bytes>>,
) {
    if room.members.is_empty() || room.status >= HALL_STATUS_BEFORE_GAME_CALCULATE {
        return;
    }
    if !room
        .members
        .iter()
        .all(|m| m.status >= USER_STATUS_BEFORE_GAME_CALCULATE)
    {
        return;
    }
    room.status = HALL_STATUS_BEFORE_GAME_CALCULATE;
    let frame = pack_broadcast_0("OnBeforeGameCalculate");
    send_frame_to_conns(clients, &room.conn_ids(), &frame);
}

fn check_and_emit_play_game(
    room: &mut MultiLiveRoom,
    clients: &HashMap<u64, tokio::sync::mpsc::UnboundedSender<Bytes>>,
) {
    if room.members.is_empty() || room.status >= HALL_STATUS_PLAYING_GAME {
        return;
    }
    if !room
        .members
        .iter()
        .all(|m| m.status >= USER_STATUS_PLAYING_GAME)
    {
        return;
    }
    room.status = HALL_STATUS_PLAYING_GAME;
    let frame = pack_broadcast_0("OnPlayGame");
    send_frame_to_conns(clients, &room.conn_ids(), &frame);
}

fn check_and_emit_exit_all(
    room: &MultiLiveRoom,
    clients: &HashMap<u64, tokio::sync::mpsc::UnboundedSender<Bytes>>,
) {
    if room.members.is_empty() || !room.members.iter().all(|m| m.is_exit_game) {
        return;
    }
    let max_score = room.members.iter().map(|m| m.score).max().unwrap_or(0);
    let mvp_ids: Vec<MpValue> = room
        .members
        .iter()
        .filter(|m| m.score == max_score)
        .map(|m| MpValue::from(m.member_id))
        .collect();
    let fetch_users = room.fetch_users_result_mp();
    let frame = if room.is_team_challenge() {
        let total_score: i64 = room.members.iter().map(|m| m.score).sum();
        let goal_val = room.team_challenge_goal_value.max(1);
        let goal_lot = MpValue::Array(vec![
            MpValue::from(room.team_challenge_difficulty.max(1) as i64),
            MpValue::Nil,
            MpValue::from(goal_val),
        ]);
        let tc_result = MpValue::Array(vec![
            goal_lot,
            MpValue::Boolean(total_score >= goal_val),
            MpValue::from(total_score),
        ]);
        pack_broadcast_tuple(
            "OnExitAllGamesForTeamChallenge",
            vec![MpValue::Array(mvp_ids), fetch_users, tc_result],
        )
    } else {
        pack_broadcast_tuple(
            "OnExitAllGames",
            vec![MpValue::Array(mvp_ids), fetch_users],
        )
    };
    send_frame_to_conns(clients, &room.conn_ids(), &frame);
}

fn join_existing_room(
    state: &mut RealtimeHubState,
    db: &Db,
    session: &ConnSession,
    hall_id: &str,
    user_name: &str,
    plate_color_id: i64,
    leader_char: MpValue,
) -> MpValue {
    // Ensure previous room membership on this conn is cleaned first.
    on_disconnect(state, db, session.conn_id);

    let (join_res, member_mp, other_conns, auto_ready_group, snapshot_room) = {
        let Some(room) = state.multilive.rooms.get_mut(hall_id) else {
            return join_error_mp(JOIN_ERR_NOT_FOUND_HALL);
        };
        if room.status > HALL_STATUS_RECRUITING {
            return join_error_mp(JOIN_ERR_ROOM_CLOSED);
        }
        if room.members.len() >= MAX_MEMBERS {
            return join_error_mp(JOIN_ERR_REACHED_MAX_MEMBER);
        }
        let other_conns = room.conn_ids();
        let member = add_member_to_room(room, session, db, user_name, plate_color_id, leader_char);
        let auto_ready = if room.is_public && room.members.len() >= MAX_MEMBERS {
            room.status = HALL_STATUS_STANDBY_GAME;
            Some(room.conn_ids())
        } else {
            None
        };
        let res = join_success_mp(room, member.member_id);
        (res, member.to_mp(), other_conns, auto_ready, room.clone())
    };

    state
        .multilive
        .conn_room
        .insert(session.conn_id, hall_id.to_string());
    sync_room_to_state_and_db(&mut state.room_snapshots, db, &snapshot_room);

    if !other_conns.is_empty() {
        let on_join = pack_broadcast_1("OnJoin", member_mp);
        send_frame_to_conns(&state.clients, &other_conns, &on_join);
    }
    if let Some(all_conns) = auto_ready_group {
        let ready = pack_broadcast_1("OnReadyGroup", MpValue::Boolean(false));
        send_frame_to_conns(&state.clients, &all_conns, &ready);
    }
    join_res
}

pub fn handle_call(
    state: &mut RealtimeHubState,
    db: &Db,
    session: &ConnSession,
    method_id: i32,
    raw_args: &[MpValue],
) -> MpValue {
    if method_id == fnv1a32("CreatePrivateHallAsync") {
        on_disconnect(state, db, session.conn_id);
        let args = unpack_tuple_args(raw_args);
        let hall_type = args.first().and_then(mp_as_i32).unwrap_or(HALL_TYPE_SIRIUS);
        let live_setting_master_id = args.get(1).and_then(mp_as_i64).unwrap_or(1);
        let user_name = args.get(2).and_then(mp_as_str).unwrap_or("Player");
        let plate_color_id = args.get(3).and_then(mp_as_i64).unwrap_or(1);
        let leader_char = normalize_leader_character(args.get(4));

        let hall_id = generate_hall_id(&state.multilive);
        let key_code = generate_key_code(&state.multilive);
        let now = Utc::now().timestamp();
        let mut room = MultiLiveRoom {
            hall_id: hall_id.clone(),
            key_code,
            hall_type,
            live_setting_master_id,
            host_user_id: effective_user_id(session),
            host_member_id: 1,
            is_public: false,
            status: HALL_STATUS_RECRUITING,
            selected_music_id: 0,
            multi_live_id: 0,
            next_member_id: 1,
            team_challenge_difficulty: 1,
            team_challenge_goal_value: 100_000,
            members: Vec::new(),
            created_at: now,
        };
        let member = add_member_to_room(&mut room, session, db, user_name, plate_color_id, leader_char);
        let member_id = member.member_id;

        state.multilive.key_codes.insert(key_code, hall_id.clone());
        state.multilive.conn_room.insert(session.conn_id, hall_id.clone());
        sync_room_to_state_and_db(&mut state.room_snapshots, db, &room);
        state.multilive.rooms.insert(hall_id.clone(), room);

        create_private_hall_success_mp(&hall_id, member_id, key_code)
    } else if method_id == fnv1a32("JoinPrivateHallWithKeyCodeAsync") {
        let args = unpack_tuple_args(raw_args);
        let key_code = args.first().and_then(mp_as_i32).unwrap_or(0);
        let user_name = args.get(1).and_then(mp_as_str).unwrap_or("Player");
        let plate_color_id = args.get(2).and_then(mp_as_i64).unwrap_or(1);
        let leader_char = normalize_leader_character(args.get(3));

        let Some(hall_id) = state.multilive.key_codes.get(&key_code).cloned() else {
            return join_error_mp(JOIN_ERR_NOT_FOUND_HALL);
        };
        join_existing_room(state, db, session, &hall_id, user_name, plate_color_id, leader_char)
    } else if method_id == fnv1a32("JoinPrivateHallFromInviteAsync") {
        let args = unpack_tuple_args(raw_args);
        let hall_id = args.first().and_then(mp_as_str).unwrap_or("");
        let user_name = args.get(1).and_then(mp_as_str).unwrap_or("Player");
        let plate_color_id = args.get(2).and_then(mp_as_i64).unwrap_or(1);
        let leader_char = normalize_leader_character(args.get(3));

        join_existing_room(state, db, session, hall_id, user_name, plate_color_id, leader_char)
    } else if method_id == fnv1a32("JoinPublicHallAsync") {
        on_disconnect(state, db, session.conn_id);
        let args = unpack_tuple_args(raw_args);
        let live_setting_master_id = args.first().and_then(mp_as_i64).unwrap_or(1);
        let user_name = args.get(1).and_then(mp_as_str).unwrap_or("Player");
        let plate_color_id = args.get(2).and_then(mp_as_i64).unwrap_or(1);
        let leader_char = normalize_leader_character(args.get(3));

        let existing_hall = state
            .multilive
            .rooms
            .values()
            .find(|r| {
                r.is_public
                    && r.status == HALL_STATUS_RECRUITING
                    && r.live_setting_master_id == live_setting_master_id
                    && r.members.len() < MAX_MEMBERS
            })
            .map(|r| r.hall_id.clone());

        if let Some(hall_id) = existing_hall {
            join_existing_room(state, db, session, &hall_id, user_name, plate_color_id, leader_char)
        } else {
            let hall_id = generate_hall_id(&state.multilive);
            let now = Utc::now().timestamp();
            let mut room = MultiLiveRoom {
                hall_id: hall_id.clone(),
                key_code: 0,
                hall_type: infer_hall_type(live_setting_master_id),
                live_setting_master_id,
                host_user_id: effective_user_id(session),
                host_member_id: 1,
                is_public: true,
                status: HALL_STATUS_RECRUITING,
                selected_music_id: 0,
                multi_live_id: 0,
                next_member_id: 1,
                team_challenge_difficulty: 1,
                team_challenge_goal_value: 100_000,
                members: Vec::new(),
                created_at: now,
            };
            let member = add_member_to_room(&mut room, session, db, user_name, plate_color_id, leader_char);
            let res = join_success_mp(&room, member.member_id);
            state.multilive.conn_room.insert(session.conn_id, hall_id.clone());
            sync_room_to_state_and_db(&mut state.room_snapshots, db, &room);
            state.multilive.rooms.insert(hall_id, room);
            res
        }
    } else if method_id == fnv1a32("OpenPrivateRoomAsync") {
        if let Some(hall_id) = state.multilive.conn_room.get(&session.conn_id).cloned() {
            if let Some(room) = state.multilive.rooms.get_mut(&hall_id) {
                room.is_public = true;
                sync_room_to_state_and_db(&mut state.room_snapshots, db, room);
            }
        }
        MpValue::Nil
    } else if method_id == fnv1a32("FetchUsersAsync") {
        let Some(hall_id) = state.multilive.conn_room.get(&session.conn_id) else {
            return MpValue::Array(vec![
                MpValue::from(0),
                MpValue::Array(Vec::new()),
                MpValue::Boolean(false),
            ]);
        };
        let Some(room) = state.multilive.rooms.get(hall_id) else {
            return MpValue::Array(vec![
                MpValue::from(0),
                MpValue::Array(Vec::new()),
                MpValue::Boolean(false),
            ]);
        };
        room.fetch_users_result_mp()
    } else if method_id == fnv1a32("ReadyForDecideMember") {
        let is_ready = raw_args.first().and_then(mp_as_bool).unwrap_or(false);
        if let Some(hall_id) = state.multilive.conn_room.get(&session.conn_id).cloned() {
            let clients = &state.clients;
            if let Some(room) = state.multilive.rooms.get_mut(&hall_id) {
                if let Some(m) = room.members.iter_mut().find(|m| m.conn_id == session.conn_id) {
                    m.is_ready_decide_member = is_ready;
                    let member_id = m.member_id;
                    let frame = pack_broadcast_tuple(
                        "OnReadyDecideMember",
                        vec![MpValue::from(member_id), MpValue::Boolean(is_ready)],
                    );
                    send_frame_to_conns(clients, &room.conn_ids(), &frame);
                }
                if room.members.len() >= 2
                    && room.members.iter().all(|m| m.is_ready_decide_member)
                    && room.status == HALL_STATUS_RECRUITING
                {
                    room.status = HALL_STATUS_STANDBY_GAME;
                    let ready = pack_broadcast_1("OnReadyGroup", MpValue::Boolean(!room.is_public));
                    send_frame_to_conns(clients, &room.conn_ids(), &ready);
                }
                sync_room_to_state_and_db(&mut state.room_snapshots, db, room);
            }
        }
        MpValue::Nil
    } else if method_id == fnv1a32("DecideMemberAsync") {
        if let Some(hall_id) = state.multilive.conn_room.get(&session.conn_id).cloned() {
            let clients = &state.clients;
            if let Some(room) = state.multilive.rooms.get_mut(&hall_id) {
                room.reset_for_new_round();
                room.status = HALL_STATUS_STANDBY_GAME;
                let frame = pack_broadcast_1("OnReadyGroup", MpValue::Boolean(!room.is_public));
                send_frame_to_conns(clients, &room.conn_ids(), &frame);
                sync_room_to_state_and_db(&mut state.room_snapshots, db, room);
            }
        }
        MpValue::Nil
    } else if method_id == fnv1a32("SelectMusicAsync") {
        let args = unpack_tuple_args(raw_args);
        let music_id = args.first().and_then(mp_as_i64).unwrap_or(0);
        let is_random = args.get(1).and_then(mp_as_bool).unwrap_or(false);
        let is_afk = args.get(2).and_then(mp_as_bool).unwrap_or(false);

        if let Some(hall_id) = state.multilive.conn_room.get(&session.conn_id).cloned() {
            let clients = &state.clients;
            let next_ml_id = &mut state.multilive.next_multi_live_id;
            if let Some(room) = state.multilive.rooms.get_mut(&hall_id) {
                if let Some(m) = room.members.iter_mut().find(|m| m.conn_id == session.conn_id) {
                    m.selected_music_id = music_id;
                    m.is_random_music = is_random;
                    m.is_afk = is_afk;
                    m.status = USER_STATUS_SELECTED_MUSIC;
                    let member_id = m.member_id;
                    let frame = pack_broadcast_tuple(
                        "OnSelectMusic",
                        vec![
                            MpValue::from(member_id),
                            MpValue::from(music_id),
                            MpValue::Boolean(is_random),
                        ],
                    );
                    send_frame_to_conns(clients, &room.conn_ids(), &frame);
                }
                check_and_emit_lot_music(room, next_ml_id, db, clients);
                sync_room_to_state_and_db(&mut state.room_snapshots, db, room);
            }
        }
        MpValue::Nil
    } else if method_id == fnv1a32("SelectStampAsync") {
        let stamp_id = raw_args.first().and_then(mp_as_i64).unwrap_or(0);
        if let Some(hall_id) = state.multilive.conn_room.get(&session.conn_id) {
            if let Some(room) = state.multilive.rooms.get(hall_id) {
                if let Some(m) = room.members.iter().find(|m| m.conn_id == session.conn_id) {
                    let frame = pack_broadcast_tuple(
                        "OnSelectStamp",
                        vec![MpValue::from(m.member_id), MpValue::from(stamp_id)],
                    );
                    send_frame_to_conns(&state.clients, &room.conn_ids(), &frame);
                }
            }
        }
        MpValue::Nil
    } else if method_id == fnv1a32("SelectDifficultyAsync") {
        let args = unpack_tuple_args(raw_args);
        let difficulty = args.first().and_then(mp_as_i32).unwrap_or(0);
        let is_afk = args.get(1).and_then(mp_as_bool).unwrap_or(false);

        if let Some(hall_id) = state.multilive.conn_room.get(&session.conn_id).cloned() {
            let clients = &state.clients;
            if let Some(room) = state.multilive.rooms.get_mut(&hall_id) {
                if let Some(m) = room.members.iter_mut().find(|m| m.conn_id == session.conn_id) {
                    m.difficulty = difficulty;
                    m.is_afk = is_afk;
                    m.status = if difficulty > 0 {
                        USER_STATUS_SELECTED_DIFFICULTY
                    } else {
                        USER_STATUS_SELECTED_MUSIC
                    };
                    let member_id = m.member_id;
                    let frame = pack_broadcast_tuple(
                        "OnSelectDifficulty",
                        vec![MpValue::from(member_id), MpValue::from(difficulty)],
                    );
                    send_frame_to_conns(clients, &room.conn_ids(), &frame);
                }
                check_and_emit_go_game(room, clients);
                sync_room_to_state_and_db(&mut state.room_snapshots, db, room);
            }
        }
        MpValue::Nil
    } else if method_id == fnv1a32("ReadyGameAsync") {
        if let Some(hall_id) = state.multilive.conn_room.get(&session.conn_id).cloned() {
            if let Some(room) = state.multilive.rooms.get_mut(&hall_id) {
                if let Some(m) = room.members.iter_mut().find(|m| m.conn_id == session.conn_id) {
                    if m.status < USER_STATUS_READY_GAME {
                        m.status = USER_STATUS_READY_GAME;
                    }
                }
                sync_room_to_state_and_db(&mut state.room_snapshots, db, room);
            }
        }
        MpValue::Nil
    } else if method_id == fnv1a32("BeforeGameCalculateAsync") {
        if let Some(hall_id) = state.multilive.conn_room.get(&session.conn_id).cloned() {
            let clients = &state.clients;
            if let Some(room) = state.multilive.rooms.get_mut(&hall_id) {
                if let Some(m) = room.members.iter_mut().find(|m| m.conn_id == session.conn_id) {
                    if m.status < USER_STATUS_BEFORE_GAME_CALCULATE {
                        m.status = USER_STATUS_BEFORE_GAME_CALCULATE;
                    }
                }
                check_and_emit_before_game_calc(room, clients);
                sync_room_to_state_and_db(&mut state.room_snapshots, db, room);
            }
        }
        MpValue::Nil
    } else if method_id == fnv1a32("StartGameAsync") {
        if let Some(hall_id) = state.multilive.conn_room.get(&session.conn_id).cloned() {
            let clients = &state.clients;
            if let Some(room) = state.multilive.rooms.get_mut(&hall_id) {
                if let Some(m) = room.members.iter_mut().find(|m| m.conn_id == session.conn_id) {
                    if m.status < USER_STATUS_PLAYING_GAME {
                        m.status = USER_STATUS_PLAYING_GAME;
                    }
                }
                check_and_emit_play_game(room, clients);
                sync_room_to_state_and_db(&mut state.room_snapshots, db, room);
            }
        }
        MpValue::Nil
    } else if method_id == fnv1a32("SyncInGameStatusAsync") {
        let args = unpack_tuple_args(raw_args);
        let combo_count = args.first().and_then(mp_as_i32).unwrap_or(0);
        let combo_type = args.get(1).and_then(mp_as_i32).unwrap_or(0);
        let life = args.get(2).and_then(mp_as_i32).unwrap_or(0);
        if let Some(hall_id) = state.multilive.conn_room.get(&session.conn_id) {
            if let Some(room) = state.multilive.rooms.get(hall_id) {
                if let Some(m) = room.members.iter().find(|m| m.conn_id == session.conn_id) {
                    let frame = pack_broadcast_tuple(
                        "OnSyncInGameStatus",
                        vec![
                            MpValue::from(m.member_id),
                            MpValue::from(combo_count),
                            MpValue::from(combo_type),
                            MpValue::from(life),
                        ],
                    );
                    send_frame_to_conns(&state.clients, &room.other_conn_ids(session.conn_id), &frame);
                }
            }
        }
        MpValue::Nil
    } else if method_id == fnv1a32("ExitGameAsync") {
        let args = unpack_tuple_args(raw_args);
        let score = args.first().and_then(mp_as_i64).unwrap_or(0);
        let clear_lamp = args.get(1).and_then(mp_as_i32).unwrap_or(0);
        let timing_counts = match args.get(2) {
            Some(MpValue::Map(m)) => MpValue::Map(m.clone()),
            _ => MpValue::Map(Vec::new()),
        };
        let max_combo = args.get(3).and_then(mp_as_i32).unwrap_or(0);

        if let Some(hall_id) = state.multilive.conn_room.get(&session.conn_id).cloned() {
            let clients = &state.clients;
            if let Some(room) = state.multilive.rooms.get_mut(&hall_id) {
                let mut exit_member_id = 0;
                if let Some(m) = room.members.iter_mut().find(|m| m.conn_id == session.conn_id) {
                    m.score = score;
                    m.clear_lamp = clear_lamp;
                    m.is_exit_game = true;
                    m.status = USER_STATUS_EXIT_GAME;
                    exit_member_id = m.member_id;
                }
                let conns = room.conn_ids();
                let sync_res = pack_broadcast_tuple(
                    "OnSyncGameResult",
                    vec![
                        MpValue::from(exit_member_id),
                        timing_counts,
                        MpValue::from(max_combo),
                    ],
                );
                send_frame_to_conns(clients, &conns, &sync_res);

                let member_count = room.members.len() as i32;
                let exit_count = room.members.iter().filter(|m| m.is_exit_game).count() as i32;
                let exit_one = pack_broadcast_tuple(
                    "OnExitGameAnyOne",
                    vec![MpValue::from(member_count), MpValue::from(exit_count)],
                );
                send_frame_to_conns(clients, &conns, &exit_one);

                check_and_emit_exit_all(room, clients);
                sync_room_to_state_and_db(&mut state.room_snapshots, db, room);
            }
        }
        MpValue::Nil
    } else if method_id == fnv1a32("EntryFinalResultAsync") {
        MpValue::Nil
    } else if method_id == fnv1a32("ContinuePlayAsync") {
        let Some(hall_id) = state.multilive.conn_room.get(&session.conn_id).cloned() else {
            return join_error_mp(JOIN_ERR_NOT_FOUND_HALL);
        };
        let Some(room) = state.multilive.rooms.get_mut(&hall_id) else {
            return join_error_mp(JOIN_ERR_NOT_FOUND_HALL);
        };
        room.status = HALL_STATUS_RECRUITING;
        room.selected_music_id = 0;
        let mut member_id = 0;
        if let Some(m) = room.members.iter_mut().find(|m| m.conn_id == session.conn_id) {
            m.is_random_music = false;
            m.selected_music_id = 0;
            m.status = USER_STATUS_JOINED;
            m.difficulty = 0;
            m.clear_lamp = 0;
            m.score = 0;
            m.is_exit_game = false;
            m.is_afk = false;
            m.is_ready_decide_member = false;
            m.goal_difficulty_tc = None;
            member_id = m.member_id;
        }
        let res = join_success_mp(room, member_id);
        let snapshot_room = room.clone();
        sync_room_to_state_and_db(&mut state.room_snapshots, db, &snapshot_room);
        res
    } else if method_id == fnv1a32("SelectGoalDifficultyForTeamChallengeAsync") {
        let difficulty = raw_args.first().and_then(mp_as_i32).unwrap_or(1).max(1);
        if let Some(hall_id) = state.multilive.conn_room.get(&session.conn_id).cloned() {
            let clients = &state.clients;
            let next_ml_id = &mut state.multilive.next_multi_live_id;
            if let Some(room) = state.multilive.rooms.get_mut(&hall_id) {
                if let Some(m) = room.members.iter_mut().find(|m| m.conn_id == session.conn_id) {
                    m.goal_difficulty_tc = Some(difficulty);
                }
                if room.members.iter().all(|m| m.goal_difficulty_tc.is_some()) {
                    *next_ml_id += 1;
                    let ml_id = *next_ml_id;
                    room.multi_live_id = ml_id;
                    room.team_challenge_difficulty = difficulty;
                    let goal_val = 100_000 * difficulty as i64;
                    room.team_challenge_goal_value = goal_val;
                    let lot = MpValue::Array(vec![
                        MpValue::from(difficulty as i64),
                        MpValue::Nil,
                        MpValue::from(goal_val),
                    ]);
                    let session_res = MpValue::Array(vec![MpValue::from(ml_id), lot]);
                    let frame = pack_broadcast_1("OnStartSessionForTeamChallenge", session_res);
                    send_frame_to_conns(clients, &room.conn_ids(), &frame);
                }
                sync_room_to_state_and_db(&mut state.room_snapshots, db, room);
            }
        }
        MpValue::Nil
    } else if method_id == fnv1a32("SelectMusicDifficultyAndPartyForTeamChallengeAsync") {
        if let Some(MpValue::Array(payload)) = raw_args.first() {
            let leader_char = normalize_leader_character(payload.first());
            let difficulty = payload.get(1).and_then(mp_as_i32).unwrap_or(0);
            if let Some(hall_id) = state.multilive.conn_room.get(&session.conn_id).cloned() {
                let clients = &state.clients;
                if let Some(room) = state.multilive.rooms.get_mut(&hall_id) {
                    if let Some(m) = room.members.iter_mut().find(|m| m.conn_id == session.conn_id) {
                        m.leader_character = leader_char.clone();
                        m.difficulty = difficulty;
                        m.status = if difficulty > 0 {
                            USER_STATUS_SELECTED_DIFFICULTY
                        } else {
                            USER_STATUS_SELECTED_MUSIC
                        };
                        let payload_wire = MpValue::Array(vec![leader_char, MpValue::from(difficulty)]);
                        let frame = pack_broadcast_tuple(
                            "OnSelectDifficultyAndPartyForTeamChallenge",
                            vec![MpValue::from(m.member_id), payload_wire],
                        );
                        send_frame_to_conns(clients, &room.conn_ids(), &frame);
                    }
                    check_and_emit_go_game(room, clients);
                    sync_room_to_state_and_db(&mut state.room_snapshots, db, room);
                }
            }
        }
        MpValue::Nil
    } else if method_id == fnv1a32("NotifyFriendsAsync") {
        let args = unpack_tuple_args(raw_args);
        let friend_hash_ids: Vec<String> = match args.first() {
            Some(MpValue::Array(items)) => items
                .iter()
                .filter_map(mp_as_str)
                .map(|s| s.to_string())
                .collect(),
            _ => Vec::new(),
        };
        let main_char_id = args.get(1).and_then(mp_as_i64).unwrap_or(110010);
        let display_awakening = args.get(2).and_then(mp_as_bool).unwrap_or(false);
        let player_rank = args.get(3).and_then(mp_as_i32).unwrap_or(1);
        let trophy_1 = args.get(4).and_then(mp_as_i64);
        let trophy_2 = args.get(5).and_then(mp_as_i64);
        let trophy_3 = args.get(6).and_then(mp_as_i64);
        let icon_frame_id = args.get(7).and_then(mp_as_i64).unwrap_or(190001);

        if let Some(hall_id) = state.multilive.conn_room.get(&session.conn_id).cloned() {
            if let Some(room) = state.multilive.rooms.get(&hall_id).cloned() {
                let inviter_name = room
                    .members
                    .iter()
                    .find(|m| m.conn_id == session.conn_id)
                    .map(|m| m.user_name.clone())
                    .unwrap_or_else(|| "Player".to_string());
                let ml_type = if room.is_team_challenge() { 2 } else { 1 };
                let member_count = room.members.len() as i32;
                let now = Utc::now().timestamp();
                for f_hash in friend_hash_ids {
                    let target_uid = db
                        .get_user_id_by_hash(&f_hash)
                        .ok()
                        .flatten()
                        .or_else(|| crate::server::helpers::user_hash::unhash_id(&f_hash));
                    if let Some(uid) = target_uid {
                        queue_and_push_friend_invite(
                            state,
                            uid,
                            MultiLiveInvitationRecord {
                                invite_id: String::new(),
                                user_name: inviter_name.clone(),
                                character_master_id: main_char_id,
                                display_awakening_status: display_awakening,
                                player_rank,
                                trophy_master_id_1: trophy_1,
                                trophy_master_id_2: trophy_2,
                                trophy_master_id_3: trophy_3,
                                multi_live_type: ml_type,
                                hall_id: hall_id.clone(),
                                member_count,
                                invited_at_secs: now,
                                icon_frame_master_id: icon_frame_id,
                            },
                        );
                    }
                }
            }
        }
        MpValue::Nil
    } else if method_id == fnv1a32("NotifyCircleMemberAsync") {
        let args = unpack_tuple_args(raw_args);
        let main_char_id = args.first().and_then(mp_as_i64).unwrap_or(110010);
        let display_awakening = args.get(1).and_then(mp_as_bool).unwrap_or(false);
        let icon_frame_id = args.get(2).and_then(mp_as_i64).unwrap_or(190001);

        if let (Some(uid), Some(hall_id)) = (
            session.user_id,
            state.multilive.conn_room.get(&session.conn_id).cloned(),
        ) {
            if let (Some(circle_id), Some(room)) = (
                lookup_user_circle_id(db, uid),
                state.multilive.rooms.get(&hall_id).cloned(),
            ) {
                let prof = resolve_user_profile_summary(db, uid);
                let user_name = room
                    .members
                    .iter()
                    .find(|m| m.conn_id == session.conn_id)
                    .map(|m| m.user_name.clone())
                    .unwrap_or(prof.name);
                let ml_type = if room.is_team_challenge() { 2 } else { 1 };
                let msg = format!(
                    "HallId:{}/Name:{}/Count:{}/MultiLiveType:{}",
                    room.hall_id,
                    user_name,
                    room.members.len(),
                    ml_type
                );
                let now = Utc::now().timestamp();
                if let Ok(chat_id) = db.add_circle_chat(&circle_id, uid, 4, &msg, 0, now) {
                    let hash_uid = effective_hash_uid(db, session);
                    let chat_mp = build_circle_chat_result_mp(
                        chat_id,
                        &hash_uid,
                        Some(&msg),
                        None,
                        now,
                        4, // CircleChatTypes.RecuitingMultiLive
                        &user_name,
                        Some(main_char_id),
                        Some(display_awakening),
                        None,
                        icon_frame_id,
                    );
                    broadcast_circle_chat_record(state, &circle_id, chat_mp);
                }
                let notif = pack_broadcast_tuple(
                    "OnNotifyMultiLiveRequest",
                    vec![
                        MpValue::from(ml_type),
                        MpValue::String(room.hall_id.into()),
                        MpValue::String(user_name.into()),
                    ],
                );
                if let Some(cids) = state.circle_hub.circle_conns.get(&circle_id) {
                    send_frame_to_conns(&state.clients, cids, &notif);
                }
            }
        }
        MpValue::Nil
    } else {
        MpValue::Nil
    }
}

pub fn force_close_room(state: &mut RealtimeHubState, hall_id: &str) -> bool {
    let existed_snapshot = state.room_snapshots.remove(hall_id).is_some();
    if let Some(room) = state.multilive.rooms.remove(hall_id) {
        if room.key_code > 0 {
            state.multilive.key_codes.remove(&room.key_code);
        }
        let frame = pack_broadcast_0("OnDestroy");
        let conns = room.conn_ids();
        send_frame_to_conns(&state.clients, &conns, &frame);
        for cid in conns {
            state.multilive.conn_room.remove(&cid);
        }
        return true;
    }
    existed_snapshot
}

pub fn on_disconnect(state: &mut RealtimeHubState, db: &Db, conn_id: u64) {
    let Some(hall_id) = state.multilive.conn_room.remove(&conn_id) else {
        return;
    };
    let Some(mut room) = state.multilive.rooms.remove(&hall_id) else {
        return;
    };

    let Some(pos) = room.members.iter().position(|m| m.conn_id == conn_id) else {
        state.multilive.rooms.insert(hall_id, room);
        return;
    };
    let removed = room.members.remove(pos);
    let _ = db.remove_multi_room_member(&hall_id, removed.user_id);

    if room.members.is_empty() {
        if room.key_code > 0 {
            state.multilive.key_codes.remove(&room.key_code);
        }
        state.room_snapshots.remove(&hall_id);
        let _ = db.delete_multi_room(&hall_id);
        return;
    }

    if room.host_member_id == removed.member_id || room.host_user_id == removed.user_id {
        if let Some(new_host) = room.members.first() {
            room.host_member_id = new_host.member_id;
            room.host_user_id = new_host.user_id;
        }
    }

    let leave_frame = pack_broadcast_1("OnLeaveAnyOne", MpValue::from(removed.member_id));
    send_frame_to_conns(&state.clients, &room.conn_ids(), &leave_frame);

    let clients = &state.clients;
    let next_ml_id = &mut state.multilive.next_multi_live_id;
    match room.status {
        HALL_STATUS_STANDBY_GAME => {
            check_and_emit_lot_music(&mut room, next_ml_id, db, clients);
            check_and_emit_go_game(&mut room, clients);
        }
        HALL_STATUS_READY_GAME => {
            check_and_emit_before_game_calc(&mut room, clients);
            check_and_emit_play_game(&mut room, clients);
        }
        HALL_STATUS_BEFORE_GAME_CALCULATE => {
            check_and_emit_play_game(&mut room, clients);
        }
        HALL_STATUS_PLAYING_GAME => {
            check_and_emit_exit_all(&room, clients);
        }
        _ => {}
    }

    sync_room_to_state_and_db(&mut state.room_snapshots, db, &room);
    state.multilive.rooms.insert(hall_id, room);
}
