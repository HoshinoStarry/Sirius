use crate::db::Db;
use crate::server::helpers::auth::current_user_id;
use crate::server::helpers::game_ops::{build_present, grant_things, now_micros, PresentSpec};
use crate::server::helpers::msgpack_wire::common_response;
use crate::server::helpers::user_hash::{hash_id, unhash_id};
use crate::server::routes::core_routes::{decode_payload, resp_bool, resp_model, AppState};
use axum::body::Bytes;
use axum::extract::{Query, State};
use axum::http::HeaderMap;
use axum::response::Response;
use axum::routing::{get, post};
use axum::Router;
use rmpv::Value as MpValue;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value as JsonValue};

pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/api/Friends", get(friends_list))
        .route("/api/Friends/Search", post(friends_search))
        .route("/api/Friends/SendRequest", post(friends_send_request))
        .route("/api/Friends/Request", post(friends_send_request))
        .route("/api/Friends/AcceptRequest", post(friends_accept_request))
        .route("/api/Friends/Approve", post(friends_accept_request))
        .route("/api/Friends/DenyRequest", post(friends_deny_request))
        .route("/api/Friends/Reject", post(friends_deny_request))
        .route("/api/Friends/CancelRequest", post(friends_cancel_request))
        .route("/api/Friends/RemoveFriend", post(friends_remove))
        .route("/api/Friends/Delete", post(friends_remove))
        .route("/api/Friends/SetFavorite", post(friends_set_favorite))
        .route("/api/Friends/BlockUser", post(friends_block_user))
        .route("/api/Friends/BlockUsers", get(friends_block_users))
        .route("/api/Friends/RemoveBlockUser", post(friends_remove_block_user))
        .route("/api/ReceivedRequest", post(friends_received_requests))
        .route("/api/SendingRequest", get(friends_sending_requests))
        // FriendInvitation
        .route("/api/FriendInvitation/Check", get(friend_inv_check))
        .route("/api/FriendInvitation/Input", post(friend_inv_input))
        .route("/api/FriendInvitation/Receive", post(friend_inv_receive))
        .route("/api/FriendInvitation/Update", post(friend_inv_update))
        .with_state(state)
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(crate) struct FriendState {
    #[serde(default)]
    pub(crate) friends: Vec<i64>,
    #[serde(default)]
    pub(crate) favorites: Vec<i64>,
    #[serde(default)]
    pub(crate) incoming: Vec<i64>,
    #[serde(default)]
    pub(crate) outgoing: Vec<i64>,
    #[serde(default)]
    pub(crate) blocked: Vec<i64>,
}

pub(crate) fn load_friend_state(db: &Db, uid: i64) -> FriendState {
    db.get_user_kv(uid, "friends_state")
        .ok()
        .flatten()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub(crate) fn save_friend_state(db: &Db, uid: i64, st: &FriendState) {
    if let Ok(s) = serde_json::to_string(st) {
        let _ = db.set_user_kv(uid, "friends_state", &s);
    }
}

pub fn resolve_user_id_str(db: &Db, raw: &str) -> Option<i64> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(Some(uid)) = db.get_user_id_by_hash(trimmed) {
        return Some(uid);
    }
    if let Some(uid) = unhash_id(trimmed) {
        if db.get_account_by_id(uid).ok().flatten().is_some() {
            return Some(uid);
        }
    }
    if let Ok(uid) = trimmed.parse::<i64>() {
        if db.get_account_by_id(uid).ok().flatten().is_some() {
            return Some(uid);
        }
    }
    None
}

pub fn build_friend_result(db: &Db, target_uid: i64, is_favorite: bool) -> JsonValue {
    let acc = db.get_account_by_id(target_uid).ok().flatten();
    let user = db.get_user_object(target_uid, "User", target_uid).ok().flatten();
    let prof = db
        .get_user_object(target_uid, "UserProfile", target_uid)
        .ok()
        .flatten();
    let hashed = db
        .get_hash_id_for_user(target_uid)
        .ok()
        .flatten()
        .unwrap_or_else(|| hash_id(target_uid));
    let last_login_micros = acc
        .map(|a| a.last_login_at * 1_000_000)
        .unwrap_or_else(now_micros);

    json!({
        "user_id": hashed,
        "player_rank": user.as_ref().and_then(|u| u.get("playerRank").and_then(|v| v.as_i64())).unwrap_or(1),
        "trophy_master_id1": prof.as_ref().and_then(|p| p.get("mTrophyId1")).cloned().unwrap_or(JsonValue::Null),
        "trophy_master_id2": prof.as_ref().and_then(|p| p.get("mTrophyId2")).cloned().unwrap_or(JsonValue::Null),
        "trophy_master_id3": prof.as_ref().and_then(|p| p.get("mTrophyId3")).cloned().unwrap_or(JsonValue::Null),
        "introduction": prof.as_ref().and_then(|p| p.get("introduction").and_then(|v| v.as_str())).unwrap_or(""),
        "last_logged_in_at": last_login_micros,
        "name": prof.as_ref().and_then(|p| p.get("name").and_then(|v| v.as_str())).unwrap_or("Actor"),
        "player_rate": prof.as_ref().and_then(|p| p.get("playerRate").and_then(|v| v.as_f64())).unwrap_or(0.0),
        "is_public_player_rate": prof.as_ref().and_then(|p| p.get("isPublicPlayerRate").and_then(|v| v.as_bool())).unwrap_or(true),
        "league_class": prof.as_ref().and_then(|p| p.get("leagueClass").and_then(|v| v.as_i64())).unwrap_or(1),
        "character_ranks": [],
        "is_public_album_main_page": prof.as_ref().and_then(|p| p.get("isPublicAlbumMainPage").and_then(|v| v.as_bool())).unwrap_or(true),
        "main_character_master_id": prof.as_ref().and_then(|p| p.get("mainCharacterMasterId").and_then(|v| v.as_i64())).unwrap_or(110010),
        "display_awakening_status": prof.as_ref().and_then(|p| p.get("displayAwakeningStatus").and_then(|v| v.as_bool())).unwrap_or(false),
        "icon_frame_master_id": prof.as_ref().and_then(|p| p.get("iconFrameMasterId").and_then(|v| v.as_i64())).unwrap_or(0),
        "is_favorite": is_favorite
    })
}

#[derive(Deserialize, Default)]
#[allow(non_snake_case)]
struct FriendQuery {
    targetUserId: Option<String>,
    fromUserId: Option<String>,
    invitationCode: Option<String>,
}

async fn friends_list(State(st): State<AppState>, headers: HeaderMap) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_model(
            &cfg,
            "FriendListResult",
            &json!({ "results": [], "current_friend_count": 0 }),
            Vec::new(),
        );
    };
    let state = load_friend_state(&st.db, uid);
    let results: Vec<JsonValue> = state
        .friends
        .iter()
        .map(|&fid| build_friend_result(&st.db, fid, state.favorites.contains(&fid)))
        .collect();
    let count = results.len();
    resp_model(
        &cfg,
        "FriendListResult",
        &json!({ "results": results, "current_friend_count": count }),
        Vec::new(),
    )
}

async fn friends_search(
    State(st): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<FriendQuery>,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_model(
            &cfg,
            "FriendSearchResult",
            &json!({ "friend_result": JsonValue::Null, "result_status": 3 }),
            Vec::new(),
        );
    };
    let Some(target_uid) = q
        .targetUserId
        .as_deref()
        .and_then(|s| resolve_user_id_str(&st.db, s))
    else {
        return resp_model(
            &cfg,
            "FriendSearchResult",
            &json!({ "friend_result": JsonValue::Null, "result_status": 3 }),
            Vec::new(),
        );
    };
    let state = load_friend_state(&st.db, uid);
    let status = if target_uid == uid {
        4 // User (self)
    } else if state.friends.contains(&target_uid) {
        1 // Friend
    } else if state.outgoing.contains(&target_uid) {
        2 // Request
    } else if state.incoming.contains(&target_uid) {
        5 // ReceivedRequest
    } else {
        3 // None
    };
    let fr = build_friend_result(&st.db, target_uid, state.favorites.contains(&target_uid));
    resp_model(
        &cfg,
        "FriendSearchResult",
        &json!({ "friend_result": fr, "result_status": status }),
        Vec::new(),
    )
}

async fn friends_send_request(
    State(st): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<FriendQuery>,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_model(&cfg, "FriendRequestResult", &json!({ "result_status": 5 }), Vec::new());
    };
    let Some(target_uid) = q
        .targetUserId
        .as_deref()
        .and_then(|s| resolve_user_id_str(&st.db, s))
    else {
        return resp_model(&cfg, "FriendRequestResult", &json!({ "result_status": 5 }), Vec::new());
    };
    if target_uid == uid {
        return resp_model(&cfg, "FriendRequestResult", &json!({ "result_status": 4 }), Vec::new());
    }
    let mut my_st = load_friend_state(&st.db, uid);
    if my_st.friends.contains(&target_uid) {
        return resp_model(&cfg, "FriendRequestResult", &json!({ "result_status": 2 }), Vec::new());
    }
    if my_st.outgoing.contains(&target_uid) {
        return resp_model(&cfg, "FriendRequestResult", &json!({ "result_status": 3 }), Vec::new());
    }
    let mut target_st = load_friend_state(&st.db, target_uid);
    if !my_st.outgoing.contains(&target_uid) {
        my_st.outgoing.push(target_uid);
    }
    if !target_st.incoming.contains(&uid) {
        target_st.incoming.push(uid);
    }
    save_friend_state(&st.db, uid, &my_st);
    save_friend_state(&st.db, target_uid, &target_st);
    resp_model(&cfg, "FriendRequestResult", &json!({ "result_status": 1 }), Vec::new())
}

async fn friends_accept_request(
    State(st): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<FriendQuery>,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_model(&cfg, "FriendAcceptResult", &json!({ "result_status": 4 }), Vec::new());
    };
    let Some(from_uid) = q
        .fromUserId
        .as_deref()
        .or(q.targetUserId.as_deref())
        .and_then(|s| resolve_user_id_str(&st.db, s))
    else {
        return resp_model(&cfg, "FriendAcceptResult", &json!({ "result_status": 4 }), Vec::new());
    };
    let mut my_st = load_friend_state(&st.db, uid);
    let mut from_st = load_friend_state(&st.db, from_uid);
    my_st.incoming.retain(|&x| x != from_uid);
    my_st.outgoing.retain(|&x| x != from_uid);
    from_st.outgoing.retain(|&x| x != uid);
    from_st.incoming.retain(|&x| x != uid);
    if !my_st.friends.contains(&from_uid) {
        my_st.friends.push(from_uid);
    }
    if !from_st.friends.contains(&uid) {
        from_st.friends.push(uid);
    }
    save_friend_state(&st.db, uid, &my_st);
    save_friend_state(&st.db, from_uid, &from_st);
    resp_model(&cfg, "FriendAcceptResult", &json!({ "result_status": 1 }), Vec::new())
}

async fn friends_deny_request(
    State(st): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<FriendQuery>,
) -> Response {
    let cfg = st.config.read().await.clone();
    if let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) {
        if let Some(from_uid) = q
            .fromUserId
            .as_deref()
            .or(q.targetUserId.as_deref())
            .and_then(|s| resolve_user_id_str(&st.db, s))
        {
            let mut my_st = load_friend_state(&st.db, uid);
            let mut from_st = load_friend_state(&st.db, from_uid);
            my_st.incoming.retain(|&x| x != from_uid);
            from_st.outgoing.retain(|&x| x != uid);
            save_friend_state(&st.db, uid, &my_st);
            save_friend_state(&st.db, from_uid, &from_st);
        }
    }
    resp_bool(&cfg, true, Vec::new())
}

async fn friends_cancel_request(
    State(st): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<FriendQuery>,
) -> Response {
    let cfg = st.config.read().await.clone();
    if let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) {
        if let Some(target_uid) = q
            .targetUserId
            .as_deref()
            .and_then(|s| resolve_user_id_str(&st.db, s))
        {
            let mut my_st = load_friend_state(&st.db, uid);
            let mut target_st = load_friend_state(&st.db, target_uid);
            my_st.outgoing.retain(|&x| x != target_uid);
            target_st.incoming.retain(|&x| x != uid);
            save_friend_state(&st.db, uid, &my_st);
            save_friend_state(&st.db, target_uid, &target_st);
        }
    }
    resp_bool(&cfg, true, Vec::new())
}

async fn friends_remove(
    State(st): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<FriendQuery>,
) -> Response {
    let cfg = st.config.read().await.clone();
    if let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) {
        if let Some(target_uid) = q
            .targetUserId
            .as_deref()
            .and_then(|s| resolve_user_id_str(&st.db, s))
        {
            let mut my_st = load_friend_state(&st.db, uid);
            let mut target_st = load_friend_state(&st.db, target_uid);
            my_st.friends.retain(|&x| x != target_uid);
            my_st.favorites.retain(|&x| x != target_uid);
            target_st.friends.retain(|&x| x != uid);
            target_st.favorites.retain(|&x| x != uid);
            save_friend_state(&st.db, uid, &my_st);
            save_friend_state(&st.db, target_uid, &target_st);
        }
    }
    resp_bool(&cfg, true, Vec::new())
}

async fn friends_set_favorite(
    State(st): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = st.config.read().await.clone();
    if let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) {
        let payload = decode_payload(&body, "FriendFavoritePayload").await;
        let fav = payload.get("set_favorite").and_then(|v| v.as_bool()).unwrap_or(true);
        if let Some(target_uid) = payload
            .get("target_user_id")
            .and_then(|v| v.as_str())
            .and_then(|s| resolve_user_id_str(&st.db, s))
        {
            let mut state = load_friend_state(&st.db, uid);
            if fav {
                if !state.favorites.contains(&target_uid) {
                    state.favorites.push(target_uid);
                }
            } else {
                state.favorites.retain(|&x| x != target_uid);
            }
            save_friend_state(&st.db, uid, &state);
        }
    }
    resp_bool(&cfg, true, Vec::new())
}

async fn friends_block_user(
    State(st): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<FriendQuery>,
) -> Response {
    let cfg = st.config.read().await.clone();
    if let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) {
        if let Some(target_uid) = q
            .targetUserId
            .as_deref()
            .and_then(|s| resolve_user_id_str(&st.db, s))
        {
            let mut state = load_friend_state(&st.db, uid);
            state.friends.retain(|&x| x != target_uid);
            state.favorites.retain(|&x| x != target_uid);
            state.incoming.retain(|&x| x != target_uid);
            state.outgoing.retain(|&x| x != target_uid);
            if !state.blocked.contains(&target_uid) {
                state.blocked.push(target_uid);
            }
            save_friend_state(&st.db, uid, &state);
            let hashed = st
                .db
                .get_hash_id_for_user(target_uid)
                .ok()
                .flatten()
                .unwrap_or_else(|| hash_id(target_uid));
            let _ = st.db.upsert_user_object(
                uid,
                "UserBlock",
                target_uid,
                &json!({ "id": target_uid, "blockUserId": hashed }),
            );
            let present = build_present(&st.db, uid, &[PresentSpec::All("UserBlock")]).unwrap_or_default();
            return resp_bool(&cfg, true, present);
        }
    }
    resp_bool(&cfg, true, Vec::new())
}

async fn friends_block_users(State(st): State<AppState>, headers: HeaderMap) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_model(&cfg, "BlockListResult", &json!({ "results": [] }), Vec::new());
    };
    let state = load_friend_state(&st.db, uid);
    let results: Vec<JsonValue> = state
        .blocked
        .iter()
        .map(|&bid| build_friend_result(&st.db, bid, false))
        .collect();
    resp_model(&cfg, "BlockListResult", &json!({ "results": results }), Vec::new())
}

async fn friends_remove_block_user(
    State(st): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<FriendQuery>,
) -> Response {
    let cfg = st.config.read().await.clone();
    if let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) {
        if let Some(target_uid) = q
            .targetUserId
            .as_deref()
            .and_then(|s| resolve_user_id_str(&st.db, s))
        {
            let mut state = load_friend_state(&st.db, uid);
            state.blocked.retain(|&x| x != target_uid);
            save_friend_state(&st.db, uid, &state);
            let _ = st.db.delete_user_object(uid, "UserBlock", target_uid);
        }
        let present = build_present(&st.db, uid, &[PresentSpec::All("UserBlock")]).unwrap_or_default();
        return resp_bool(&cfg, true, present);
    }
    resp_bool(&cfg, true, Vec::new())
}

async fn friends_received_requests(State(st): State<AppState>, headers: HeaderMap) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_model(
            &cfg,
            "FriendListResult",
            &json!({ "results": [], "current_friend_count": 0 }),
            Vec::new(),
        );
    };
    let state = load_friend_state(&st.db, uid);
    let results: Vec<JsonValue> = state
        .incoming
        .iter()
        .map(|&fid| build_friend_result(&st.db, fid, false))
        .collect();
    let friend_count = state.friends.len();
    resp_model(
        &cfg,
        "FriendListResult",
        &json!({ "results": results, "current_friend_count": friend_count }),
        Vec::new(),
    )
}

async fn friends_sending_requests(State(st): State<AppState>, headers: HeaderMap) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_model(
            &cfg,
            "FriendListResult",
            &json!({ "results": [], "current_friend_count": 0 }),
            Vec::new(),
        );
    };
    let state = load_friend_state(&st.db, uid);
    let results: Vec<JsonValue> = state
        .outgoing
        .iter()
        .map(|&fid| build_friend_result(&st.db, fid, false))
        .collect();
    let friend_count = state.friends.len();
    resp_model(
        &cfg,
        "FriendListResult",
        &json!({ "results": results, "current_friend_count": friend_count }),
        Vec::new(),
    )
}

// ---- FriendInvitation ----

fn find_inviter_by_code(db: &Db, code: &str) -> Option<i64> {
    let trimmed = code.trim();
    if trimmed.is_empty() {
        return None;
    }
    for acc in db.list_accounts().ok()? {
        for fi in db.get_user_objects(acc.user_id, "FriendInvitation").ok()? {
            if fi
                .get("invitationCode")
                .and_then(|v| v.as_str())
                .map(|c| c.eq_ignore_ascii_case(trimmed))
                .unwrap_or(false)
            {
                return Some(acc.user_id);
            }
        }
    }
    None
}

async fn friend_inv_check(
    State(st): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<FriendQuery>,
) -> Response {
    let cfg = st.config.read().await.clone();
    let uid = current_user_id(&headers, &cfg.jwt_secret).unwrap_or(0);
    let code = q.invitationCode.as_deref().unwrap_or("");
    let Some(inviter_uid) = find_inviter_by_code(&st.db, code) else {
        return resp_model(
            &cfg,
            "FriendInvitationUserInfoResult",
            &json!({ "hashed_user_id": "", "name": "", "player_rank": 0, "result_status": 1 }),
            Vec::new(),
        );
    };
    if inviter_uid == uid {
        return resp_model(
            &cfg,
            "FriendInvitationUserInfoResult",
            &json!({ "hashed_user_id": "", "name": "", "player_rank": 0, "result_status": 2 }),
            Vec::new(),
        );
    }
    let hashed = st
        .db
        .get_hash_id_for_user(inviter_uid)
        .ok()
        .flatten()
        .unwrap_or_else(|| hash_id(inviter_uid));
    let prof = st
        .db
        .get_user_object(inviter_uid, "UserProfile", inviter_uid)
        .ok()
        .flatten();
    let user = st
        .db
        .get_user_object(inviter_uid, "User", inviter_uid)
        .ok()
        .flatten();
    resp_model(
        &cfg,
        "FriendInvitationUserInfoResult",
        &json!({
            "hashed_user_id": hashed,
            "name": prof.and_then(|p| p.get("name").and_then(|v| v.as_str().map(String::from))).unwrap_or_else(|| "Actor".into()),
            "player_rank": user.and_then(|u| u.get("playerRank").and_then(|v| v.as_i64())).unwrap_or(1),
            "result_status": 0
        }),
        Vec::new(),
    )
}

async fn friend_inv_input(
    State(st): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<FriendQuery>,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_bool(&cfg, false, Vec::new());
    };
    let code = q.invitationCode.as_deref().unwrap_or("");
    let Some(inviter_uid) = find_inviter_by_code(&st.db, code) else {
        return resp_bool(&cfg, false, Vec::new());
    };
    if inviter_uid == uid {
        return resp_bool(&cfg, false, Vec::new());
    }
    if let Some(mut fi) = st
        .db
        .get_user_objects(uid, "FriendInvitation")
        .unwrap_or_default()
        .into_iter()
        .next()
    {
        if fi
            .get("hasInputOtherInvitationCode")
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
        {
            return resp_bool(&cfg, false, Vec::new());
        }
        let rid = fi.get("id").and_then(|v| v.as_i64()).unwrap_or(1);
        fi.as_object_mut()
            .unwrap()
            .insert("hasInputOtherInvitationCode".to_string(), json!(true));
        let _ = st.db.upsert_user_object(uid, "FriendInvitation", rid, &fi);
    }
    let cnt: i64 = st
        .db
        .get_user_kv(inviter_uid, "invited_count")
        .ok()
        .flatten()
        .and_then(|s| s.parse().ok())
        .unwrap_or(0)
        + 1;
    let _ = st.db.set_user_kv(inviter_uid, "invited_count", &cnt.to_string());
    let _ = grant_things(&st.db, &st.masterdata, uid, &[(13, 0, 500)]).await;
    let _ = grant_things(&st.db, &st.masterdata, inviter_uid, &[(13, 0, 500)]).await;
    let present = build_present(
        &st.db,
        uid,
        &[
            PresentSpec::All("FriendInvitation"),
            PresentSpec::All("Currency"),
        ],
    )
    .unwrap_or_default();
    resp_bool(&cfg, true, present)
}

async fn friend_inv_receive(
    State(st): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return common_response(
            &cfg.feature_maintenance_flags,
            MpValue::Array(Vec::new()),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
        );
    };
    let payload = decode_payload(&body, "FriendInvitationMissionPayload").await;
    let ids: Vec<i64> = payload
        .get("friend_invitation_mission_master_ids")
        .and_then(|v| v.as_array())
        .map(|a| a.iter().filter_map(|x| x.as_i64()).collect())
        .unwrap_or_default();
    let mut to_grant = Vec::new();
    for mid in ids {
        let mut row = st
            .db
            .get_user_object(uid, "FriendInvitationMission", mid)
            .ok()
            .flatten()
            .unwrap_or_else(|| json!({ "id": mid, "friendInvitationMissionMasterId": mid, "friendInvitationMissionStageMasterId": mid, "currentCount": 1, "isCleared": true, "isRewardReceived": false }));
        if !row.get("isRewardReceived").and_then(|v| v.as_bool()).unwrap_or(false) {
            row.as_object_mut()
                .unwrap()
                .insert("isRewardReceived".to_string(), json!(true));
            let _ = st.db.upsert_user_object(uid, "FriendInvitationMission", mid, &row);
            to_grant.push((13, 0, 300));
        }
    }
    let (rec, _) = grant_things(&st.db, &st.masterdata, uid, &to_grant)
        .await
        .unwrap_or_default();
    let present = build_present(
        &st.db,
        uid,
        &[
            PresentSpec::All("FriendInvitationMission"),
            PresentSpec::All("Currency"),
        ],
    )
    .unwrap_or_default();
    common_response(
        &cfg.feature_maintenance_flags,
        MpValue::Array(rec),
        Vec::new(),
        present,
        Vec::new(),
        Vec::new(),
    )
}

async fn friend_inv_update(State(st): State<AppState>, headers: HeaderMap) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_bool(&cfg, false, Vec::new());
    };
    let cnt: i64 = st
        .db
        .get_user_kv(uid, "invited_count")
        .ok()
        .flatten()
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    let missions = st.masterdata.get_table("FriendInvitationMissionMaster").await;
    for mm in missions {
        let mid = mm.get("id").and_then(|v| v.as_i64()).unwrap_or(0);
        if mid <= 0 {
            continue;
        }
        let goal = mm
            .get("stages")
            .and_then(|v| v.as_array())
            .and_then(|a| a.first())
            .and_then(|s| s.get("goal_count").and_then(|v| v.as_i64()))
            .unwrap_or(1);
        let stage_id = mm
            .get("stages")
            .and_then(|v| v.as_array())
            .and_then(|a| a.first())
            .and_then(|s| s.get("id").and_then(|v| v.as_i64()))
            .unwrap_or(mid);
        let existing = st
            .db
            .get_user_object(uid, "FriendInvitationMission", mid)
            .ok()
            .flatten();
        let recv = existing
            .as_ref()
            .and_then(|r| r.get("isRewardReceived").and_then(|v| v.as_bool()))
            .unwrap_or(false);
        let _ = st.db.upsert_user_object(
            uid,
            "FriendInvitationMission",
            mid,
            &json!({
                "id": mid,
                "friendInvitationMissionMasterId": mid,
                "friendInvitationMissionStageMasterId": stage_id,
                "currentCount": cnt,
                "isCleared": cnt >= goal,
                "isRewardReceived": recv
            }),
        );
    }
    let present =
        build_present(&st.db, uid, &[PresentSpec::All("FriendInvitationMission")]).unwrap_or_default();
    resp_bool(&cfg, true, present)
}
