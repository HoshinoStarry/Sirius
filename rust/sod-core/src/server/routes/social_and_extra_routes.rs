use crate::db::{MultiRoomMemberRecord, MultiRoomRecord};
use crate::server::helpers::auth::current_user_id;
use crate::server::helpers::game_ops::now_micros;
use crate::server::helpers::msgpack_wire::{common_response, to_wire_model};
use crate::server::helpers::schema::Schema;
use crate::server::routes::core_routes::{decode_payload, resp_bool, resp_model, AppState};
use crate::server::routes::friends_routes::resolve_user_id_str;
use axum::body::{Body, Bytes};
use axum::extract::{Query, Request, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get, post};
use axum::Router;
use rand::Rng;
use rmpv::Value as MpValue;
use serde::Deserialize;
use serde_json::{json, Value as JsonValue};

pub fn router(state: AppState) -> Router {
    Router::new()
        // MultiRooms (10 routes)
        .route("/api/MultiRooms", get(multi_rooms_list))
        .route("/api/MultiRooms/Search", get(multi_rooms_search))
        .route("/api/MultiRoom/GetSearchMultiRooms", get(multi_rooms_search))
        .route("/api/MultiRooms/Create", post(multi_rooms_create))
        .route("/api/MultiRooms/Detail", post(multi_rooms_detail))
        .route("/api/MultiRooms/Join", post(multi_rooms_join))
        .route("/api/MultiRooms/Invited", post(multi_rooms_invited))
        .route("/api/MultiRooms/Joined", post(multi_rooms_joined))
        .route("/api/MultiRooms/Send/Invite", post(multi_rooms_send_invite))
        .route("/api/MultiRooms/Resignation", post(multi_rooms_resign))
        .route("/api/MultiRooms/Release", post(multi_rooms_release))
        // Safe catch-all for any /api/* route
        .route("/api/*rest", any(api_fallback))
        .with_state(state)
}

#[derive(Deserialize, Default)]
#[allow(non_snake_case)]
struct MultiRoomQuery {
    hashedMultiRoomId: Option<String>,
    HashedRoomId: Option<String>,
    LiveMasterId: Option<i64>,
}

fn room_info_json(st: &AppState, rec: &MultiRoomRecord) -> JsonValue {
    let meta: JsonValue = serde_json::from_str(&rec.data_json).unwrap_or_else(|_| json!({}));
    let members = st.db.list_multi_room_members(&rec.room_id).unwrap_or_default();
    let pw = meta.get("password").and_then(|v| v.as_str()).unwrap_or("");
    json!({
        "hashed_multi_room_id": rec.room_id,
        "room_name": meta.get("room_name").and_then(|v| v.as_str()).unwrap_or("Multi Room"),
        "play_mode": meta.get("play_mode").and_then(|v| v.as_i64()).unwrap_or(1),
        "joined_member_count": members.len().max(1) as i64,
        "can_join_max_member": meta.get("can_join_max_member").and_then(|v| v.as_i64()).unwrap_or(4),
        "start_date": meta.get("start_date").cloned().unwrap_or_else(|| json!(rec.created_at)),
        "end_date": meta.get("end_date").cloned().unwrap_or_else(|| json!(rec.created_at + 7 * 86400_000_000)),
        "live_master_id1": meta.get("live_master_id1").and_then(|v| v.as_i64()).unwrap_or(0),
        "live_master_id2": meta.get("live_master_id2").and_then(|v| v.as_i64()).unwrap_or(0),
        "live_master_id3": meta.get("live_master_id3").and_then(|v| v.as_i64()).unwrap_or(0),
        "has_password": !pw.is_empty()
    })
}

fn room_detail_json(st: &AppState, rec: &MultiRoomRecord) -> JsonValue {
    let meta: JsonValue = serde_json::from_str(&rec.data_json).unwrap_or_else(|_| json!({}));
    let pw = meta.get("password").and_then(|v| v.as_str()).unwrap_or("");
    json!({
        "multi_room_information_result": room_info_json(st, rec),
        "multi_room_rankings": [],
        "is_finished": rec.status == 2,
        "password": pw
    })
}

async fn multi_rooms_list(State(st): State<AppState>) -> Response {
    let cfg = st.config.read().await.clone();
    let rooms = st.db.list_multi_rooms(false).unwrap_or_default();
    let schema = Schema::get();
    let out: Vec<MpValue> = rooms
        .iter()
        .map(|r| to_wire_model("MultiRoomInformationResult", &room_info_json(&st, r), schema))
        .collect();
    common_response(
        &cfg.feature_maintenance_flags,
        MpValue::Array(out),
        Vec::new(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
    )
}

async fn multi_rooms_search(
    State(st): State<AppState>,
    Query(q): Query<MultiRoomQuery>,
) -> Response {
    let cfg = st.config.read().await.clone();
    let rooms = st.db.list_multi_rooms(false).unwrap_or_default();
    let schema = Schema::get();
    let rid_filter = q.HashedRoomId.as_deref().unwrap_or("").trim();
    let live_filter = q.LiveMasterId.unwrap_or(0);
    let out: Vec<MpValue> = rooms
        .iter()
        .filter(|r| rid_filter.is_empty() || r.room_id == rid_filter)
        .filter(|r| {
            if live_filter <= 0 {
                return true;
            }
            let meta: JsonValue = serde_json::from_str(&r.data_json).unwrap_or_else(|_| json!({}));
            meta.get("live_master_id1").and_then(|v| v.as_i64()) == Some(live_filter)
                || meta.get("live_master_id2").and_then(|v| v.as_i64()) == Some(live_filter)
                || meta.get("live_master_id3").and_then(|v| v.as_i64()) == Some(live_filter)
        })
        .map(|r| to_wire_model("MultiRoomInformationResult", &room_info_json(&st, r), schema))
        .collect();
    common_response(
        &cfg.feature_maintenance_flags,
        MpValue::Array(out),
        Vec::new(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
    )
}

async fn multi_rooms_create(
    State(st): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_model(&cfg, "MultiRoomCreateResult", &json!({}), Vec::new());
    };
    let payload = decode_payload(&body, "CreateMultiRoomPayload").await;
    let code: u64 = rand::thread_rng().gen_range(10000000..99999999);
    let room_id = format!("MR{code}");
    let now = now_micros();
    let pw = payload.get("password").and_then(|v| v.as_str()).unwrap_or("");
    let meta = json!({
        "room_name": payload.get("room_name").and_then(|v| v.as_str()).unwrap_or("Multi Room"),
        "password": pw,
        "can_join_max_member": payload.get("can_join_max_member").and_then(|v| v.as_i64()).unwrap_or(4),
        "start_date": payload.get("start_date").cloned().unwrap_or_else(|| json!(now)),
        "end_date": payload.get("end_date").cloned().unwrap_or_else(|| json!(now + 7 * 86400_000_000)),
        "play_mode": payload.get("play_mode").and_then(|v| v.as_i64()).unwrap_or(1),
        "live_master_id1": payload.get("live_master_id1").and_then(|v| v.as_i64()).unwrap_or(0),
        "live_master_id2": payload.get("live_master_id2").and_then(|v| v.as_i64()).unwrap_or(0),
        "live_master_id3": payload.get("live_master_id3").and_then(|v| v.as_i64()).unwrap_or(0),
        "invited_user_ids": []
    });
    let rec = MultiRoomRecord {
        room_id: room_id.clone(),
        key_code: code.to_string(),
        hall_type: payload.get("play_mode").and_then(|v| v.as_i64()).unwrap_or(1),
        live_setting_master_id: payload.get("live_master_id1").and_then(|v| v.as_i64()).unwrap_or(0),
        host_user_id: uid,
        status: 0,
        is_public: pw.is_empty(),
        selected_music_id: 0,
        data_json: meta.to_string(),
        created_at: now,
        updated_at: now,
    };
    let _ = st.db.upsert_multi_room(&rec);
    let _ = st.db.upsert_multi_room_member(&MultiRoomMemberRecord {
        room_id: room_id.clone(),
        user_id: uid,
        member_id: 1,
        is_ready: false,
        difficulty: 1,
        data_json: "{}".to_string(),
        joined_at: now,
    });
    resp_model(
        &cfg,
        "MultiRoomCreateResult",
        &json!({
            "hashed_multi_room_id": room_id,
            "room_detail": room_detail_json(&st, &rec)
        }),
        Vec::new(),
    )
}

async fn multi_rooms_detail(
    State(st): State<AppState>,
    Query(q): Query<MultiRoomQuery>,
) -> Response {
    let cfg = st.config.read().await.clone();
    let rid = q.hashedMultiRoomId.as_deref().unwrap_or("");
    let rooms = st.db.list_multi_rooms(false).unwrap_or_default();
    if let Some(rec) = rooms.into_iter().find(|r| r.room_id == rid) {
        return resp_model(&cfg, "MultiRoomDetailResult", &room_detail_json(&st, &rec), Vec::new());
    }
    resp_model(&cfg, "MultiRoomDetailResult", &json!({}), Vec::new())
}

async fn multi_rooms_join(
    State(st): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_bool(&cfg, false, Vec::new());
    };
    let payload = decode_payload(&body, "JoinMultiRoomPayload").await;
    let rid = payload.get("hashed_room_id").and_then(|v| v.as_str()).unwrap_or("");
    let pw = payload.get("password").and_then(|v| v.as_str()).unwrap_or("");
    let rooms = st.db.list_multi_rooms(false).unwrap_or_default();
    if let Some(rec) = rooms.into_iter().find(|r| r.room_id == rid) {
        let meta: JsonValue = serde_json::from_str(&rec.data_json).unwrap_or_else(|_| json!({}));
        let expected_pw = meta.get("password").and_then(|v| v.as_str()).unwrap_or("");
        if !expected_pw.is_empty() && expected_pw != pw {
            return resp_bool(&cfg, false, Vec::new());
        }
        let members = st.db.list_multi_room_members(rid).unwrap_or_default();
        let next_mid = members.iter().map(|m| m.member_id).max().unwrap_or(0) + 1;
        let _ = st.db.upsert_multi_room_member(&MultiRoomMemberRecord {
            room_id: rid.to_string(),
            user_id: uid,
            member_id: next_mid,
            is_ready: false,
            difficulty: 1,
            data_json: "{}".to_string(),
            joined_at: now_micros(),
        });
        return resp_bool(&cfg, true, Vec::new());
    }
    resp_bool(&cfg, false, Vec::new())
}

async fn multi_rooms_invited(State(st): State<AppState>, headers: HeaderMap) -> Response {
    let cfg = st.config.read().await.clone();
    let uid = current_user_id(&headers, &cfg.jwt_secret).unwrap_or(0);
    let rooms = st.db.list_multi_rooms(false).unwrap_or_default();
    let schema = Schema::get();
    let out: Vec<MpValue> = rooms
        .iter()
        .filter(|r| {
            let meta: JsonValue = serde_json::from_str(&r.data_json).unwrap_or_else(|_| json!({}));
            meta.get("invited_user_ids")
                .and_then(|v| v.as_array())
                .map(|a| a.iter().any(|x| x.as_i64() == Some(uid)))
                .unwrap_or(false)
        })
        .map(|r| {
            let owner_name = st
                .db
                .get_user_object(r.host_user_id, "UserProfile", r.host_user_id)
                .ok()
                .flatten()
                .and_then(|p| p.get("name").and_then(|v| v.as_str().map(String::from)))
                .unwrap_or_else(|| "Actor".into());
            to_wire_model(
                "MultiRoomInvitedResult",
                &json!({
                    "owner_user_name": owner_name,
                    "multi_room_information_result": room_info_json(&st, r)
                }),
                schema,
            )
        })
        .collect();
    common_response(
        &cfg.feature_maintenance_flags,
        MpValue::Array(out),
        Vec::new(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
    )
}

async fn multi_rooms_joined(State(st): State<AppState>, headers: HeaderMap) -> Response {
    let cfg = st.config.read().await.clone();
    let uid = current_user_id(&headers, &cfg.jwt_secret).unwrap_or(0);
    let rooms = st.db.list_multi_rooms(false).unwrap_or_default();
    let schema = Schema::get();
    let out: Vec<MpValue> = rooms
        .iter()
        .filter(|r| {
            st.db
                .list_multi_room_members(&r.room_id)
                .unwrap_or_default()
                .iter()
                .any(|m| m.user_id == uid)
        })
        .map(|r| {
            to_wire_model(
                "MultiRoomJoinnedResult",
                &json!({
                    "my_rank": 1,
                    "my_score": 0,
                    "my_total_achievement_rate_percent_record": "0",
                    "multi_room_information_result": room_info_json(&st, r)
                }),
                schema,
            )
        })
        .collect();
    common_response(
        &cfg.feature_maintenance_flags,
        MpValue::Array(out),
        Vec::new(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
    )
}

async fn multi_rooms_send_invite(
    State(st): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<MultiRoomQuery>,
    body: Bytes,
) -> Response {
    let cfg = st.config.read().await.clone();
    let uid = current_user_id(&headers, &cfg.jwt_secret).unwrap_or(0);
    let payload = decode_payload(&body, "InviteMultiRoomPayload").await;
    let target_ids: Vec<i64> = payload
        .get("hashed_user_ids")
        .and_then(|v| v.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().and_then(|s| resolve_user_id_str(&st.db, s)))
                .collect()
        })
        .unwrap_or_default();
    let rooms = st.db.list_multi_rooms(false).unwrap_or_default();
    let rid_opt = q.hashedMultiRoomId.as_deref();
    if let Some(mut rec) = rooms
        .into_iter()
        .find(|r| rid_opt.map(|id| r.room_id == id).unwrap_or(r.host_user_id == uid))
    {
        let mut meta: JsonValue = serde_json::from_str(&rec.data_json).unwrap_or_else(|_| json!({}));
        let mut inv: Vec<i64> = meta
            .get("invited_user_ids")
            .and_then(|v| v.as_array())
            .map(|a| a.iter().filter_map(|x| x.as_i64()).collect())
            .unwrap_or_default();
        for tid in target_ids {
            if !inv.contains(&tid) {
                inv.push(tid);
            }
        }
        meta.as_object_mut()
            .unwrap()
            .insert("invited_user_ids".to_string(), json!(inv));
        rec.data_json = meta.to_string();
        rec.updated_at = now_micros();
        let _ = st.db.upsert_multi_room(&rec);
    }
    resp_bool(&cfg, true, Vec::new())
}

async fn multi_rooms_resign(
    State(st): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<MultiRoomQuery>,
) -> Response {
    let cfg = st.config.read().await.clone();
    if let (Some(uid), Some(rid)) = (
        current_user_id(&headers, &cfg.jwt_secret),
        q.hashedMultiRoomId.as_deref(),
    ) {
        let _ = st.db.remove_multi_room_member(rid, uid);
    }
    resp_bool(&cfg, true, Vec::new())
}

async fn multi_rooms_release(
    State(st): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<MultiRoomQuery>,
) -> Response {
    let cfg = st.config.read().await.clone();
    if let (Some(_uid), Some(rid)) = (
        current_user_id(&headers, &cfg.jwt_secret),
        q.hashedMultiRoomId.as_deref(),
    ) {
        let _ = st.db.delete_multi_room(rid);
    }
    resp_bool(&cfg, true, Vec::new())
}

async fn api_fallback(State(st): State<AppState>, req: Request) -> Response {
    let path = req.uri().path().to_string();
    let method = req.method().clone();
    let cfg = st.config.read().await.clone();

    let upstream_opt = if cfg.remote_forward.enabled {
        Some(cfg.remote_forward.api_url.clone())
    } else {
        cfg.upstream_api_url.clone()
    };
    if let Some(upstream) = upstream_opt {
        let base = upstream.trim().trim_end_matches('/');
        if !base.is_empty() {
            let pq = req
                .uri()
                .path_and_query()
                .map(|x| x.as_str())
                .unwrap_or(&path);
            let target_url = format!("{base}{pq}");
            let headers = req.headers().clone();
            if let Ok(body) = axum::body::to_bytes(req.into_body(), 16 * 1024 * 1024).await {
                if let Ok(client) = reqwest::Client::builder()
                    .danger_accept_invalid_certs(cfg.remote_forward.allow_insecure_tls)
                    .build()
                {
                    let mut builder = client.request(method.clone(), &target_url);
                    for (k, v) in headers.iter() {
                        if k != "host" {
                            builder = builder.header(k, v);
                        }
                    }
                    if let Ok(resp) = builder.body(body).send().await {
                        let status = resp.status();
                        let resp_headers = resp.headers().clone();
                        if let Ok(bytes) = resp.bytes().await {
                            let mut res = (status, Body::from(bytes)).into_response();
                            *res.headers_mut() = resp_headers;
                            return res;
                        }
                    }
                }
            }
            return StatusCode::BAD_GATEWAY.into_response();
        }
    }

    st.logs
        .warn("api", format!("Fallback 兜底处理: {method} {path}"));
    common_response(
        &cfg.feature_maintenance_flags,
        MpValue::Nil,
        Vec::new(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
    )
}
