use crate::db::Db;
use crate::server::helpers::auth::current_user_id;
use crate::server::helpers::game_ops::{
    adjust_stamina, build_present, most_recent_reset_micros, now_micros, pay_coin, PresentSpec,
};
use crate::server::helpers::msgpack_wire::{common_response, to_wire_model};
use crate::server::helpers::schema::Schema;
use crate::server::helpers::sensitive_words::check_sensitive_text;
use crate::server::helpers::user_hash::hash_id;
use crate::server::routes::core_routes::{decode_payload, resp_bool, resp_model, AppState};
use crate::server::routes::friends_routes::resolve_user_id_str;
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::response::Response;
use axum::routing::{get, post};
use axum::Router;
use rand::Rng;
use rmpv::Value as MpValue;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value as JsonValue};

// CircleResultStatus values
const CR_ALREADY_JOIN: i64 = 4;
const CR_INVITE_SUCCESS: i64 = 12;
const CR_PRE_REQUEST_SUCCESS: i64 = 13;
const CR_REQUEST_SUCCESS: i64 = 14;
const CR_APPROVE_SUCCESS: i64 = 15;
const CR_JOIN_SUCCESS: i64 = 16;
const CR_EDIT_SUCCESS: i64 = 17;
const CR_CREATE_SUCCESS: i64 = 18;
const CR_EXPULSION_SUCCESS: i64 = 19;
const CR_RESIGNATION_SUCCESS: i64 = 20;
const CR_RELEASE_SUCCESS: i64 = 21;
const CR_NG_WORD: i64 = 23;
const CR_DATA_NOT_FOUND: i64 = 23;
const CR_SEARCH_SUCCESS: i64 = 24;
const CR_CANCEL_SUCCESS: i64 = 25;
const CR_REJECT_SUCCESS: i64 = 26;

pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/api/Circles", get(circles_list).post(circles_get_one))
        .route("/api/Circles/Create", post(circles_create))
        .route("/api/Circles/Edit", post(circles_edit))
        .route("/api/Circles/EditCircleBanner", post(circles_edit_banner))
        .route("/api/Circles/Search", get(circles_search_name))
        .route("/api/Circles/Condition", post(circles_search_condition))
        .route("/api/Circles/MyCircleInfo", post(circles_my_info))
        .route("/api/Circles/MemberInfo", get(circles_member_info))
        .route(
            "/api/Circles/GetSupportAndTheaterLevelInformation",
            get(circles_support_info),
        )
        .route(
            "/api/Circles/DonateSupportCompany",
            post(circles_donate_support),
        )
        .route(
            "/api/Circles/SetSupportCompany/:company",
            post(circles_set_support_company),
        )
        .route(
            "/api/Circles/ReceiveTheaterStamina",
            post(circles_receive_stamina),
        )
        .route(
            "/api/Circles/SetIsPublishRanking/:flag",
            post(circles_set_publish_ranking),
        )
        .route(
            "/api/Circles/SetVisibleActivityLog",
            post(circles_set_visible_log),
        )
        .route("/api/Circles/Join", post(circles_join))
        .route("/api/Circles/JoinRequest", post(circles_join_request))
        .route("/api/Circles/JoinPreRequest", post(circles_join_pre_request))
        .route("/api/Circles/Invited", get(circles_invited))
        .route("/api/Circles/SendInvite", post(circles_send_invite))
        .route("/api/Circles/ApproveInvite/:id", post(circles_approve_invite))
        .route("/api/Circles/RejectInvite/:id", post(circles_reject_invite))
        .route("/api/Circles/CancelInvite/:id", post(circles_cancel_invite))
        .route("/api/Circles/ApproveRequest/:id", post(circles_approve_request))
        .route("/api/Circles/RejectRequest/:id", post(circles_reject_request))
        .route("/api/Circles/Expulsion", post(circles_expulsion))
        .route("/api/Circles/Resignation", post(circles_resignation))
        .route("/api/Circles/Release", post(circles_release))
        .route("/api/Circles/AuthorityChange", post(circles_authority_change))
        .route("/api/Circles/RecommendUsers", post(circles_recommend_users))
        .route("/api/Circles/Search/Friend", post(circles_search_friend))
        .route("/api/Circles/Search/Inviting", post(circles_search_inviting))
        .route("/api/Circles/Search/Request", post(circles_search_request))
        .route("/api/Circles/SearchUser", post(circles_search_user))
        .route("/api/Circles/Ranking/Daily", get(circles_ranking))
        .route("/api/Circles/Ranking/Weekly", get(circles_ranking))
        .route("/api/Circles/Ranking/Monthly", get(circles_ranking))
        .with_state(state)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CircleMemberEntry {
    user_id: i64,
    authority: i64, // 1=Member, 2=DeputyLeader, 3=Leader
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct SupportLevelEntry {
    level: i64,
    current_support_point: i64,
    last_level_upped_at: i64,
    level_limit: i64,
    coin_quantity: i64,
}

impl Default for SupportLevelEntry {
    fn default() -> Self {
        Self {
            level: 1,
            current_support_point: 0,
            last_level_upped_at: now_micros(),
            level_limit: 0,
            coin_quantity: 0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CircleDoc {
    circle_id: String,
    name: String,
    comment: String,
    play_time_start_type: i64,
    play_time_end_type: i64,
    entry_type: i64,
    company_master_id: i64,
    character_base_master_id: i64,
    banner: JsonValue,
    members: Vec<CircleMemberEntry>,
    support_company: i64,
    is_publish_ranking: bool,
    daily_added_support_point: i64,
    sirius: SupportLevelEntry,
    eden: SupportLevelEntry,
    gingaza: SupportLevelEntry,
    denki: SupportLevelEntry,
}

fn default_banner_json() -> JsonValue {
    json!({
        "poster_master_id": 1,
        "x1": 0.0,
        "y1": 0.0,
        "x2": 1.0,
        "y2": 1.0,
        "rotation_angle": 0,
        "display_poster_string": true,
        "banner_ratio": 1.0
    })
}

fn load_circle_registry(db: &Db) -> Vec<String> {
    db.get_kv("circles_registry")
        .ok()
        .flatten()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_circle_registry(db: &Db, ids: &[String]) {
    if let Ok(s) = serde_json::to_string(ids) {
        let _ = db.set_kv("circles_registry", &s);
    }
}

fn load_circle(db: &Db, circle_id: &str) -> Option<CircleDoc> {
    db.get_kv(&format!("circle:{circle_id}"))
        .ok()
        .flatten()
        .and_then(|s| serde_json::from_str(&s).ok())
}

fn save_circle(db: &Db, doc: &CircleDoc) {
    if let Ok(s) = serde_json::to_string(doc) {
        let _ = db.set_kv(&format!("circle:{}", doc.circle_id), &s);
    }
    let mut reg = load_circle_registry(db);
    if !reg.contains(&doc.circle_id) {
        reg.push(doc.circle_id.clone());
        save_circle_registry(db, &reg);
    }
}

fn delete_circle(db: &Db, circle_id: &str) {
    let _ = db.set_kv(&format!("circle:{circle_id}"), "");
    let mut reg = load_circle_registry(db);
    reg.retain(|x| x != circle_id);
    save_circle_registry(db, &reg);
}

fn set_user_circle_id(db: &Db, uid: i64, circle_id: &str) {
    let _ = db.set_user_kv(uid, "circle_id", circle_id);
    if let Ok(Some(mut user)) = db.get_user_object(uid, "User", uid) {
        user.as_object_mut()
            .unwrap()
            .insert("circleId".to_string(), json!(circle_id));
        let _ = db.upsert_user_object(uid, "User", uid, &user);
    }
}

fn user_circle_id(db: &Db, uid: i64) -> String {
    if let Ok(Some(cid)) = db.get_user_kv(uid, "circle_id") {
        if !cid.is_empty() {
            return cid;
        }
    }
    db.get_user_object(uid, "User", uid)
        .ok()
        .flatten()
        .and_then(|u| u.get("circleId").and_then(|v| v.as_str().map(String::from)))
        .unwrap_or_default()
}

fn support_status_json(s: &SupportLevelEntry) -> JsonValue {
    json!({
        "level": s.level,
        "current_support_point": s.current_support_point,
        "last_level_upped_at": s.last_level_upped_at,
        "level_limit": s.level_limit,
        "level_limit_status": {
            "current_coin_quantity": s.coin_quantity,
            "details": []
        }
    })
}

fn support_info_json(doc: Option<&CircleDoc>) -> JsonValue {
    let def = SupportLevelEntry::default();
    json!({
        "sirius": support_status_json(doc.map(|d| &d.sirius).unwrap_or(&def)),
        "eden": support_status_json(doc.map(|d| &d.eden).unwrap_or(&def)),
        "gingaza": support_status_json(doc.map(|d| &d.gingaza).unwrap_or(&def)),
        "denki": support_status_json(doc.map(|d| &d.denki).unwrap_or(&def))
    })
}

fn circle_info_json(db: &Db, doc: &CircleDoc, invite_id: i64) -> JsonValue {
    let leader_uid = doc
        .members
        .iter()
        .find(|m| m.authority == 3)
        .or_else(|| doc.members.first())
        .map(|m| m.user_id)
        .unwrap_or(1);
    let prof = db.get_user_object(leader_uid, "UserProfile", leader_uid).ok().flatten();
    json!({
        "u_circle_hashed_id": doc.circle_id,
        "name": doc.name,
        "comment": doc.comment,
        "play_time_start_type": doc.play_time_start_type,
        "play_time_end_type": doc.play_time_end_type,
        "entry_type": doc.entry_type,
        "member_count": doc.members.len() as i64,
        "invite_id": invite_id,
        "result_status": CR_SEARCH_SUCCESS,
        "circle_banner": doc.banner,
        "main_character_master_id": prof.as_ref().and_then(|p| p.get("mainCharacterMasterId").and_then(|v| v.as_i64())).unwrap_or(110010),
        "display_awakening_status": prof.as_ref().and_then(|p| p.get("displayAwakeningStatus").and_then(|v| v.as_bool())).unwrap_or(false),
        "company_master_id": doc.company_master_id,
        "character_base_master_id": doc.character_base_master_id,
        "icon_fame_master_id": prof.as_ref().and_then(|p| p.get("iconFrameMasterId").and_then(|v| v.as_i64())).unwrap_or(0)
    })
}

fn my_circle_info_json(db: &Db, uid: i64, doc: &CircleDoc) -> JsonValue {
    let auth = doc
        .members
        .iter()
        .find(|m| m.user_id == uid)
        .map(|m| m.authority)
        .unwrap_or(1);
    let stamina_ts: i64 = db
        .get_user_kv(uid, "circle_stamina_received_at")
        .ok()
        .flatten()
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    json!({
        "u_circle_hashed_id": doc.circle_id,
        "name": doc.name,
        "comment": doc.comment,
        "play_time_start_type": doc.play_time_start_type,
        "play_time_end_type": doc.play_time_end_type,
        "entry_type": doc.entry_type,
        "member_count": doc.members.len() as i64,
        "my_authority": auth,
        "result_status": CR_SEARCH_SUCCESS,
        "circle_banner": doc.banner,
        "company_master_id": doc.company_master_id,
        "character_base_master_id": doc.character_base_master_id,
        "support_company_information": support_info_json(Some(doc)),
        "support_company": doc.support_company,
        "daily_added_support_point": doc.daily_added_support_point,
        "is_publish_ranking": doc.is_publish_ranking,
        "stamina_last_received_at": stamina_ts,
        "circle_authority_update_type": 0
    })
}

fn member_param_json(db: &Db, uid: i64, authority: i64, invite_id: i64, request_id: i64) -> JsonValue {
    let acc = db.get_account_by_id(uid).ok().flatten();
    let user = db.get_user_object(uid, "User", uid).ok().flatten();
    let prof = db.get_user_object(uid, "UserProfile", uid).ok().flatten();
    let hashed = db
        .get_hash_id_for_user(uid)
        .ok()
        .flatten()
        .unwrap_or_else(|| hash_id(uid));
    let main_u_char_id = prof
        .as_ref()
        .and_then(|p| p.get("mainUCharacterId").and_then(|v| v.as_i64()))
        .unwrap_or(0);
    let ch = db.get_user_object(uid, "Character", main_u_char_id).ok().flatten();
    json!({
        "user_id": hashed,
        "user_name": prof.as_ref().and_then(|p| p.get("name").and_then(|v| v.as_str())).unwrap_or("Actor"),
        "player_rank": user.as_ref().and_then(|u| u.get("playerRank").and_then(|v| v.as_i64())).unwrap_or(1),
        "last_login_at": acc.map(|a| a.last_login_at * 1_000_000).unwrap_or_else(now_micros),
        "authority": authority,
        "main_u_character": {
            "character_master_id": ch.as_ref().and_then(|c| c.get("characterMasterId").and_then(|v| v.as_i64())).unwrap_or(110010),
            "level": ch.as_ref().and_then(|c| c.get("level").and_then(|v| v.as_i64())).unwrap_or(1),
            "awakening_phase": ch.as_ref().and_then(|c| c.get("awakeningPhase").and_then(|v| v.as_i64())).unwrap_or(0),
            "talent_stage": ch.as_ref().and_then(|c| c.get("talentStage").and_then(|v| v.as_i64())).unwrap_or(0),
            "display_awakening_status": ch.as_ref().and_then(|c| c.get("displayAwakeningStatus").and_then(|v| v.as_bool())).unwrap_or(false)
        },
        "invite_id": invite_id,
        "request_id": request_id,
        "trophy_master_id1": prof.as_ref().and_then(|p| p.get("mTrophyId1")).cloned().unwrap_or(JsonValue::Null),
        "trophy_master_id2": prof.as_ref().and_then(|p| p.get("mTrophyId2")).cloned().unwrap_or(JsonValue::Null),
        "trophy_master_id3": prof.as_ref().and_then(|p| p.get("mTrophyId3")).cloned().unwrap_or(JsonValue::Null),
        "main_character_master_id": prof.as_ref().and_then(|p| p.get("mainCharacterMasterId").and_then(|v| v.as_i64())).unwrap_or(110010),
        "display_awakening_status": prof.as_ref().and_then(|p| p.get("displayAwakeningStatus").and_then(|v| v.as_bool())).unwrap_or(false),
        "player_rate": prof.as_ref().and_then(|p| p.get("playerRate").and_then(|v| v.as_f64())).unwrap_or(0.0).to_string(),
        "is_public_player_rate": prof.as_ref().and_then(|p| p.get("isPublicPlayerRate").and_then(|v| v.as_bool())).unwrap_or(true),
        "league_class": prof.as_ref().and_then(|p| p.get("leagueClass").and_then(|v| v.as_i64())).unwrap_or(1),
        "icon_fame_master_id": prof.as_ref().and_then(|p| p.get("iconFrameMasterId").and_then(|v| v.as_i64())).unwrap_or(0)
    })
}

#[derive(Deserialize, Default)]
#[allow(non_snake_case)]
struct CircleQuery {
    circleId: Option<String>,
    circleName: Option<String>,
    targetUserId: Option<String>,
    expulsionUserId: Option<String>,
    inviteId: Option<i64>,
    requestId: Option<i64>,
    requstId: Option<i64>,
    company: Option<i64>,
    IsPublishRanking: Option<bool>,
    isPublicActivityLog: Option<bool>,
}

async fn circles_list(State(st): State<AppState>) -> Response {
    let cfg = st.config.read().await.clone();
    let schema = Schema::get();
    let list: Vec<MpValue> = load_circle_registry(&st.db)
        .into_iter()
        .filter_map(|cid| load_circle(&st.db, &cid))
        .map(|doc| to_wire_model("CircleInformationResult", &circle_info_json(&st.db, &doc, 0), schema))
        .collect();
    common_response(
        &cfg.feature_maintenance_flags,
        MpValue::Array(list),
        Vec::new(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
    )
}

async fn circles_get_one(State(st): State<AppState>, Query(q): Query<CircleQuery>) -> Response {
    let cfg = st.config.read().await.clone();
    let cid = q.circleId.as_deref().unwrap_or("");
    if let Some(doc) = load_circle(&st.db, cid) {
        return resp_model(
            &cfg,
            "CircleInformationResult",
            &circle_info_json(&st.db, &doc, 0),
            Vec::new(),
        );
    }
    resp_model(
        &cfg,
        "CircleInformationResult",
        &json!({ "result_status": CR_DATA_NOT_FOUND }),
        Vec::new(),
    )
}

async fn circles_create(
    State(st): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_model(&cfg, "CreateCircleResult", &json!({ "result_status": CR_DATA_NOT_FOUND, "circle_hashed_id": "" }), Vec::new());
    };
    if !user_circle_id(&st.db, uid).is_empty() {
        return resp_model(&cfg, "CreateCircleResult", &json!({ "result_status": CR_ALREADY_JOIN, "circle_hashed_id": "" }), Vec::new());
    }
    let payload = decode_payload(&body, "CirclePayload").await;
    let raw_name = payload
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or("Sirius Troupe");
    let raw_comment = payload
        .get("comment")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let Ok(name) = check_sensitive_text(&st, raw_name) else {
        return resp_model(
            &cfg,
            "CreateCircleResult",
            &json!({ "result_status": CR_NG_WORD, "circle_hashed_id": "" }),
            Vec::new(),
        );
    };
    let Ok(comment) = check_sensitive_text(&st, raw_comment) else {
        return resp_model(
            &cfg,
            "CreateCircleResult",
            &json!({ "result_status": CR_NG_WORD, "circle_hashed_id": "" }),
            Vec::new(),
        );
    };
    let code: u64 = rand::thread_rng().gen_range(1000000000..9999999999);
    let cid = format!("C{code}");
    let doc = CircleDoc {
        circle_id: cid.clone(),
        name,
        comment,
        play_time_start_type: payload.get("play_time_start_type").and_then(|v| v.as_i64()).unwrap_or(1),
        play_time_end_type: payload.get("play_time_end_type").and_then(|v| v.as_i64()).unwrap_or(1),
        entry_type: payload.get("entry_type").and_then(|v| v.as_i64()).unwrap_or(1),
        company_master_id: payload.get("company_master_id").and_then(|v| v.as_i64()).unwrap_or(1),
        character_base_master_id: payload.get("character_base_master_id").and_then(|v| v.as_i64()).unwrap_or(1),
        banner: default_banner_json(),
        members: vec![CircleMemberEntry { user_id: uid, authority: 3 }],
        support_company: 1,
        is_publish_ranking: true,
        daily_added_support_point: 0,
        sirius: SupportLevelEntry::default(),
        eden: SupportLevelEntry::default(),
        gingaza: SupportLevelEntry::default(),
        denki: SupportLevelEntry::default(),
    };
    save_circle(&st.db, &doc);
    set_user_circle_id(&st.db, uid, &cid);
    let _ = st.db.add_circle_activity_log(&cid, uid, 1, "{}", now_micros());
    let present = build_present(&st.db, uid, &[PresentSpec::All("User")]).unwrap_or_default();
    resp_model(
        &cfg,
        "CreateCircleResult",
        &json!({ "result_status": CR_CREATE_SUCCESS, "circle_hashed_id": cid }),
        present,
    )
}

async fn circles_edit(
    State(st): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_model(&cfg, "CircleResult", &json!({ "result_status": CR_DATA_NOT_FOUND }), Vec::new());
    };
    let payload = decode_payload(&body, "CirclePayload").await;
    let cid = payload
        .get("hashed_id")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(String::from)
        .unwrap_or_else(|| user_circle_id(&st.db, uid));
    if let Some(mut doc) = load_circle(&st.db, &cid) {
        if let Some(n) = payload.get("name").and_then(|v| v.as_str()) {
            let Ok(filtered) = check_sensitive_text(&st, n) else {
                return resp_model(&cfg, "CircleResult", &json!({ "result_status": CR_NG_WORD }), Vec::new());
            };
            doc.name = filtered;
        }
        if let Some(c) = payload.get("comment").and_then(|v| v.as_str()) {
            let Ok(filtered) = check_sensitive_text(&st, c) else {
                return resp_model(&cfg, "CircleResult", &json!({ "result_status": CR_NG_WORD }), Vec::new());
            };
            doc.comment = filtered;
        }
        if let Some(v) = payload.get("play_time_start_type").and_then(|v| v.as_i64()) {
            doc.play_time_start_type = v;
        }
        if let Some(v) = payload.get("play_time_end_type").and_then(|v| v.as_i64()) {
            doc.play_time_end_type = v;
        }
        if let Some(v) = payload.get("entry_type").and_then(|v| v.as_i64()) {
            doc.entry_type = v;
        }
        if let Some(v) = payload.get("company_master_id").and_then(|v| v.as_i64()) {
            doc.company_master_id = v;
        }
        if let Some(v) = payload.get("character_base_master_id").and_then(|v| v.as_i64()) {
            doc.character_base_master_id = v;
        }
        save_circle(&st.db, &doc);
        return resp_model(&cfg, "CircleResult", &json!({ "result_status": CR_EDIT_SUCCESS }), Vec::new());
    }
    resp_model(&cfg, "CircleResult", &json!({ "result_status": CR_DATA_NOT_FOUND }), Vec::new())
}

async fn circles_edit_banner(
    State(st): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = st.config.read().await.clone();
    if let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) {
        let payload = decode_payload(&body, "BannerPayload").await;
        let cid = payload
            .get("circle_hashed_id")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .map(String::from)
            .unwrap_or_else(|| user_circle_id(&st.db, uid));
        if let Some(mut doc) = load_circle(&st.db, &cid) {
            doc.banner = json!({
                "poster_master_id": payload.get("poster_master_id").and_then(|v| v.as_i64()).unwrap_or(1),
                "x1": payload.get("x1").and_then(|v| v.as_f64()).unwrap_or(0.0),
                "y1": payload.get("y1").and_then(|v| v.as_f64()).unwrap_or(0.0),
                "x2": payload.get("x2").and_then(|v| v.as_f64()).unwrap_or(1.0),
                "y2": payload.get("y2").and_then(|v| v.as_f64()).unwrap_or(1.0),
                "rotation_angle": payload.get("rotation_angle").and_then(|v| v.as_i64()).unwrap_or(0),
                "display_poster_string": payload.get("display_poster_string").and_then(|v| v.as_bool()).unwrap_or(true),
                "banner_ratio": payload.get("banner_ratio").and_then(|v| v.as_f64()).unwrap_or(1.0)
            });
            save_circle(&st.db, &doc);
        }
    }
    resp_bool(&cfg, true, Vec::new())
}

async fn circles_search_name(State(st): State<AppState>, Query(q): Query<CircleQuery>) -> Response {
    let cfg = st.config.read().await.clone();
    let needle = q.circleName.unwrap_or_default().to_lowercase();
    let schema = Schema::get();
    let out: Vec<MpValue> = load_circle_registry(&st.db)
        .into_iter()
        .filter_map(|cid| load_circle(&st.db, &cid))
        .filter(|doc| needle.is_empty() || doc.name.to_lowercase().contains(&needle))
        .map(|doc| to_wire_model("CircleInformationResult", &circle_info_json(&st.db, &doc, 0), schema))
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

async fn circles_search_condition(State(st): State<AppState>, body: Bytes) -> Response {
    let cfg = st.config.read().await.clone();
    let payload = decode_payload(&body, "CirclePayload").await;
    let entry_filter = payload.get("entry_type").and_then(|v| v.as_i64()).unwrap_or(0);
    let schema = Schema::get();
    let out: Vec<MpValue> = load_circle_registry(&st.db)
        .into_iter()
        .filter_map(|cid| load_circle(&st.db, &cid))
        .filter(|doc| entry_filter == 0 || doc.entry_type == entry_filter)
        .map(|doc| to_wire_model("CircleInformationResult", &circle_info_json(&st.db, &doc, 0), schema))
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

async fn circles_my_info(State(st): State<AppState>, headers: HeaderMap) -> Response {
    let cfg = st.config.read().await.clone();
    if let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) {
        let cid = user_circle_id(&st.db, uid);
        if let Some(doc) = load_circle(&st.db, &cid) {
            return resp_model(
                &cfg,
                "MyCircleInformationResult",
                &my_circle_info_json(&st.db, uid, &doc),
                Vec::new(),
            );
        }
    }
    resp_model(
        &cfg,
        "MyCircleInformationResult",
        &json!({
            "result_status": CR_DATA_NOT_FOUND,
            "support_company_information": support_info_json(None)
        }),
        Vec::new(),
    )
}

async fn circles_member_info(
    State(st): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<CircleQuery>,
) -> Response {
    let cfg = st.config.read().await.clone();
    let uid = current_user_id(&headers, &cfg.jwt_secret).unwrap_or(0);
    let cid = q
        .circleId
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| user_circle_id(&st.db, uid));
    if let Some(doc) = load_circle(&st.db, &cid) {
        let params: Vec<JsonValue> = doc
            .members
            .iter()
            .map(|m| member_param_json(&st.db, m.user_id, m.authority, 0, 0))
            .collect();
        return resp_model(
            &cfg,
            "CircleMemberInfoResult",
            &json!({
                "parameters": params,
                "result_status": CR_SEARCH_SUCCESS,
                "circle_banner": doc.banner
            }),
            Vec::new(),
        );
    }
    resp_model(
        &cfg,
        "CircleMemberInfoResult",
        &json!({ "parameters": [], "result_status": CR_DATA_NOT_FOUND, "circle_banner": default_banner_json() }),
        Vec::new(),
    )
}

async fn circles_support_info(State(st): State<AppState>, headers: HeaderMap) -> Response {
    let cfg = st.config.read().await.clone();
    let doc = current_user_id(&headers, &cfg.jwt_secret)
        .map(|uid| user_circle_id(&st.db, uid))
        .and_then(|cid| load_circle(&st.db, &cid));
    resp_model(&cfg, "SupportCompanyInformation", &support_info_json(doc.as_ref()), Vec::new())
}

async fn circles_donate_support(
    State(st): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_model(&cfg, "DonateSupportCompanyResult", &json!({ "result_status": 99 }), Vec::new());
    };
    let payload = decode_payload(&body, "DonateSupportLevelLimitPayload").await;
    let company = payload.get("company").and_then(|v| v.as_i64()).unwrap_or(1);
    let coin_qty = payload.get("coin_quantity").and_then(|v| v.as_i64()).unwrap_or(0);
    let cid = user_circle_id(&st.db, uid);
    let Some(mut doc) = load_circle(&st.db, &cid) else {
        return resp_model(&cfg, "DonateSupportCompanyResult", &json!({ "result_status": 99 }), Vec::new());
    };
    if coin_qty > 0 {
        let _ = pay_coin(&st.db, uid, coin_qty);
    }
    let entry = match company {
        2 => &mut doc.eden,
        3 => &mut doc.gingaza,
        4 => &mut doc.denki,
        _ => &mut doc.sirius,
    };
    entry.coin_quantity += coin_qty;
    entry.current_support_point += coin_qty / 100 + 10;
    entry.level_limit = payload
        .get("next_level_limit")
        .and_then(|v| v.as_i64())
        .unwrap_or(entry.level_limit);
    doc.daily_added_support_point += 10;
    save_circle(&st.db, &doc);
    let present = build_present(&st.db, uid, &[PresentSpec::All("Currency"), PresentSpec::All("User")]).unwrap_or_default();
    resp_model(
        &cfg,
        "DonateSupportCompanyResult",
        &json!({
            "my_circle_information": my_circle_info_json(&st.db, uid, &doc),
            "result_status": 0
        }),
        present,
    )
}

async fn circles_set_support_company(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(company): Path<i64>,
    Query(q): Query<CircleQuery>,
) -> Response {
    let cfg = st.config.read().await.clone();
    if let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) {
        let cid = user_circle_id(&st.db, uid);
        if let Some(mut doc) = load_circle(&st.db, &cid) {
            doc.support_company = q.company.unwrap_or(company);
            save_circle(&st.db, &doc);
            return resp_model(&cfg, "CircleResult", &json!({ "result_status": CR_EDIT_SUCCESS }), Vec::new());
        }
    }
    resp_model(&cfg, "CircleResult", &json!({ "result_status": CR_DATA_NOT_FOUND }), Vec::new())
}

async fn circles_receive_stamina(State(st): State<AppState>, headers: HeaderMap) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_bool(&cfg, false, Vec::new());
    };
    let now = now_micros();
    let reset = most_recent_reset_micros(now);
    let last: i64 = st
        .db
        .get_user_kv(uid, "circle_stamina_received_at")
        .ok()
        .flatten()
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    if last < reset {
        let _ = adjust_stamina(&st.db, &st.masterdata, &cfg, uid, 50, true).await;
        let _ = st
            .db
            .set_user_kv(uid, "circle_stamina_received_at", &now.to_string());
    }
    let present = build_present(&st.db, uid, &[PresentSpec::All("User")]).unwrap_or_default();
    resp_bool(&cfg, true, present)
}

async fn circles_set_publish_ranking(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(flag): Path<bool>,
    Query(q): Query<CircleQuery>,
) -> Response {
    let cfg = st.config.read().await.clone();
    if let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) {
        let cid = user_circle_id(&st.db, uid);
        if let Some(mut doc) = load_circle(&st.db, &cid) {
            doc.is_publish_ranking = q.IsPublishRanking.unwrap_or(flag);
            save_circle(&st.db, &doc);
            return resp_model(&cfg, "CircleResult", &json!({ "result_status": CR_EDIT_SUCCESS }), Vec::new());
        }
    }
    resp_model(&cfg, "CircleResult", &json!({ "result_status": CR_DATA_NOT_FOUND }), Vec::new())
}

async fn circles_set_visible_log(
    State(st): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<CircleQuery>,
) -> Response {
    let cfg = st.config.read().await.clone();
    if let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) {
        if let Ok(Some(mut prof)) = st.db.get_user_object(uid, "UserProfile", uid) {
            prof.as_object_mut().unwrap().insert(
                "isPublicActivityLog".to_string(),
                json!(q.isPublicActivityLog.unwrap_or(true)),
            );
            let _ = st.db.upsert_user_object(uid, "UserProfile", uid, &prof);
        }
        let present = build_present(&st.db, uid, &[PresentSpec::All("UserProfile")]).unwrap_or_default();
        return resp_bool(&cfg, true, present);
    }
    resp_bool(&cfg, true, Vec::new())
}

async fn circles_join(
    State(st): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<CircleQuery>,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_model(&cfg, "CircleResult", &json!({ "result_status": CR_DATA_NOT_FOUND }), Vec::new());
    };
    if !user_circle_id(&st.db, uid).is_empty() {
        return resp_model(&cfg, "CircleResult", &json!({ "result_status": CR_ALREADY_JOIN }), Vec::new());
    }
    let cid = q.circleId.as_deref().unwrap_or("");
    let Some(mut doc) = load_circle(&st.db, cid) else {
        return resp_model(&cfg, "CircleResult", &json!({ "result_status": CR_DATA_NOT_FOUND }), Vec::new());
    };
    if !doc.members.iter().any(|m| m.user_id == uid) {
        doc.members.push(CircleMemberEntry { user_id: uid, authority: 1 });
        save_circle(&st.db, &doc);
    }
    set_user_circle_id(&st.db, uid, cid);
    let _ = st.db.delete_circle_request(cid, uid);
    let _ = st.db.delete_circle_invite(cid, uid);
    let _ = st.db.add_circle_activity_log(cid, uid, 2, "{}", now_micros());
    let present = build_present(&st.db, uid, &[PresentSpec::All("User")]).unwrap_or_default();
    resp_model(&cfg, "CircleResult", &json!({ "result_status": CR_JOIN_SUCCESS }), present)
}

async fn circles_join_request(
    State(st): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<CircleQuery>,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_model(&cfg, "CircleResult", &json!({ "result_status": CR_DATA_NOT_FOUND }), Vec::new());
    };
    let cid = q.circleId.as_deref().unwrap_or("");
    if load_circle(&st.db, cid).is_none() {
        return resp_model(&cfg, "CircleResult", &json!({ "result_status": CR_DATA_NOT_FOUND }), Vec::new());
    }
    let _ = st.db.upsert_circle_request(cid, uid, now_micros());
    resp_model(&cfg, "CircleResult", &json!({ "result_status": CR_REQUEST_SUCCESS }), Vec::new())
}

async fn circles_join_pre_request(
    State(st): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<CircleQuery>,
) -> Response {
    let cfg = st.config.read().await.clone();
    let cid = q.circleId.as_deref().unwrap_or("");
    if let (Some(uid), Some(_)) = (current_user_id(&headers, &cfg.jwt_secret), load_circle(&st.db, cid)) {
        let _ = st.db.upsert_circle_request(cid, uid, now_micros());
        return resp_model(&cfg, "CircleResult", &json!({ "result_status": CR_PRE_REQUEST_SUCCESS }), Vec::new());
    }
    resp_model(&cfg, "CircleResult", &json!({ "result_status": CR_DATA_NOT_FOUND }), Vec::new())
}

async fn circles_invited(State(st): State<AppState>, headers: HeaderMap) -> Response {
    let cfg = st.config.read().await.clone();
    let uid = current_user_id(&headers, &cfg.jwt_secret).unwrap_or(0);
    let schema = Schema::get();
    let invites = st.db.list_circle_invites_for_user(uid).unwrap_or_default();
    let out: Vec<MpValue> = invites
        .into_iter()
        .filter_map(|inv| {
            let doc = load_circle(&st.db, &inv.circle_id)?;
            Some(to_wire_model(
                "CircleInformationResult",
                &circle_info_json(&st.db, &doc, inv.inviter_user_id),
                schema,
            ))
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

async fn circles_send_invite(
    State(st): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<CircleQuery>,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_model(&cfg, "CircleInviteResult", &json!({ "result_status": CR_DATA_NOT_FOUND, "invite_id": 0 }), Vec::new());
    };
    let cid = user_circle_id(&st.db, uid);
    if cid.is_empty() {
        return resp_model(&cfg, "CircleInviteResult", &json!({ "result_status": CR_DATA_NOT_FOUND, "invite_id": 0 }), Vec::new());
    }
    let Some(target_uid) = q.targetUserId.as_deref().and_then(|s| resolve_user_id_str(&st.db, s)) else {
        return resp_model(&cfg, "CircleInviteResult", &json!({ "result_status": CR_DATA_NOT_FOUND, "invite_id": 0 }), Vec::new());
    };
    let _ = st.db.upsert_circle_invite(&cid, target_uid, uid, now_micros());
    resp_model(
        &cfg,
        "CircleInviteResult",
        &json!({ "result_status": CR_INVITE_SUCCESS, "invite_id": target_uid }),
        Vec::new(),
    )
}

async fn circles_approve_invite(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Query(q): Query<CircleQuery>,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_model(&cfg, "CircleResult", &json!({ "result_status": CR_DATA_NOT_FOUND }), Vec::new());
    };
    let invite_key = q.inviteId.unwrap_or(id);
    let invites = st.db.list_circle_invites_for_user(uid).unwrap_or_default();
    if let Some(inv) = invites
        .into_iter()
        .find(|i| i.inviter_user_id == invite_key || i.target_user_id == invite_key)
    {
        if let Some(mut doc) = load_circle(&st.db, &inv.circle_id) {
            if !doc.members.iter().any(|m| m.user_id == uid) {
                doc.members.push(CircleMemberEntry { user_id: uid, authority: 1 });
                save_circle(&st.db, &doc);
            }
            set_user_circle_id(&st.db, uid, &inv.circle_id);
            let _ = st.db.delete_circle_invite(&inv.circle_id, uid);
            let present = build_present(&st.db, uid, &[PresentSpec::All("User")]).unwrap_or_default();
            return resp_model(&cfg, "CircleResult", &json!({ "result_status": CR_APPROVE_SUCCESS }), present);
        }
    }
    resp_model(&cfg, "CircleResult", &json!({ "result_status": CR_DATA_NOT_FOUND }), Vec::new())
}

async fn circles_reject_invite(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Query(q): Query<CircleQuery>,
) -> Response {
    let cfg = st.config.read().await.clone();
    if let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) {
        let invite_key = q.inviteId.unwrap_or(id);
        for inv in st.db.list_circle_invites_for_user(uid).unwrap_or_default() {
            if inv.inviter_user_id == invite_key || inv.target_user_id == invite_key {
                let _ = st.db.delete_circle_invite(&inv.circle_id, uid);
            }
        }
    }
    resp_model(&cfg, "CircleResult", &json!({ "result_status": CR_REJECT_SUCCESS }), Vec::new())
}

async fn circles_cancel_invite(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Query(q): Query<CircleQuery>,
) -> Response {
    let cfg = st.config.read().await.clone();
    if let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) {
        let cid = user_circle_id(&st.db, uid);
        let target_uid = q.inviteId.unwrap_or(id);
        let _ = st.db.delete_circle_invite(&cid, target_uid);
    }
    resp_model(&cfg, "CircleResult", &json!({ "result_status": CR_CANCEL_SUCCESS }), Vec::new())
}

async fn circles_approve_request(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Query(q): Query<CircleQuery>,
) -> Response {
    let cfg = st.config.read().await.clone();
    if let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) {
        let cid = user_circle_id(&st.db, uid);
        let target_uid = q.requestId.unwrap_or(id);
        if let Some(mut doc) = load_circle(&st.db, &cid) {
            if !doc.members.iter().any(|m| m.user_id == target_uid) {
                doc.members.push(CircleMemberEntry { user_id: target_uid, authority: 1 });
                save_circle(&st.db, &doc);
            }
            set_user_circle_id(&st.db, target_uid, &cid);
            let _ = st.db.delete_circle_request(&cid, target_uid);
            return resp_model(&cfg, "CircleResult", &json!({ "result_status": CR_APPROVE_SUCCESS }), Vec::new());
        }
    }
    resp_model(&cfg, "CircleResult", &json!({ "result_status": CR_DATA_NOT_FOUND }), Vec::new())
}

async fn circles_reject_request(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Query(q): Query<CircleQuery>,
) -> Response {
    let cfg = st.config.read().await.clone();
    if let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) {
        let cid = user_circle_id(&st.db, uid);
        let target_uid = q.requstId.or(q.requestId).unwrap_or(id);
        let _ = st.db.delete_circle_request(&cid, target_uid);
    }
    resp_model(&cfg, "CircleResult", &json!({ "result_status": CR_REJECT_SUCCESS }), Vec::new())
}

async fn circles_expulsion(
    State(st): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<CircleQuery>,
) -> Response {
    let cfg = st.config.read().await.clone();
    if let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) {
        let cid = q
            .circleId
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| user_circle_id(&st.db, uid));
        if let (Some(mut doc), Some(target_uid)) = (
            load_circle(&st.db, &cid),
            q.expulsionUserId.as_deref().and_then(|s| resolve_user_id_str(&st.db, s)),
        ) {
            doc.members.retain(|m| m.user_id != target_uid);
            save_circle(&st.db, &doc);
            set_user_circle_id(&st.db, target_uid, "");
            return resp_model(&cfg, "CircleResult", &json!({ "result_status": CR_EXPULSION_SUCCESS }), Vec::new());
        }
    }
    resp_model(&cfg, "CircleResult", &json!({ "result_status": CR_DATA_NOT_FOUND }), Vec::new())
}

async fn circles_resignation(
    State(st): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<CircleQuery>,
) -> Response {
    let cfg = st.config.read().await.clone();
    if let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) {
        let cid = q
            .circleId
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| user_circle_id(&st.db, uid));
        if let Some(mut doc) = load_circle(&st.db, &cid) {
            doc.members.retain(|m| m.user_id != uid);
            if doc.members.is_empty() {
                delete_circle(&st.db, &cid);
            } else {
                save_circle(&st.db, &doc);
            }
        }
        set_user_circle_id(&st.db, uid, "");
        let present = build_present(&st.db, uid, &[PresentSpec::All("User")]).unwrap_or_default();
        return resp_model(&cfg, "CircleResult", &json!({ "result_status": CR_RESIGNATION_SUCCESS }), present);
    }
    resp_model(&cfg, "CircleResult", &json!({ "result_status": CR_DATA_NOT_FOUND }), Vec::new())
}

async fn circles_release(
    State(st): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<CircleQuery>,
) -> Response {
    let cfg = st.config.read().await.clone();
    if let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) {
        let cid = q
            .circleId
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| user_circle_id(&st.db, uid));
        if let Some(doc) = load_circle(&st.db, &cid) {
            for m in &doc.members {
                set_user_circle_id(&st.db, m.user_id, "");
            }
            delete_circle(&st.db, &cid);
        }
        let present = build_present(&st.db, uid, &[PresentSpec::All("User")]).unwrap_or_default();
        return resp_model(&cfg, "CircleResult", &json!({ "result_status": CR_RELEASE_SUCCESS }), present);
    }
    resp_model(&cfg, "CircleResult", &json!({ "result_status": CR_DATA_NOT_FOUND }), Vec::new())
}

async fn circles_authority_change(
    State(st): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = st.config.read().await.clone();
    if let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) {
        let payload = decode_payload(&body, "CircleAuthorityChangePayload").await;
        let cid = payload
            .get("circle_hashed_id")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .map(String::from)
            .unwrap_or_else(|| user_circle_id(&st.db, uid));
        let new_auth = payload.get("authority").and_then(|v| v.as_i64()).unwrap_or(1);
        if let (Some(mut doc), Some(target_uid)) = (
            load_circle(&st.db, &cid),
            payload.get("user_id").and_then(|v| v.as_str()).and_then(|s| resolve_user_id_str(&st.db, s)),
        ) {
            if let Some(m) = doc.members.iter_mut().find(|m| m.user_id == target_uid) {
                m.authority = new_auth;
                save_circle(&st.db, &doc);
                let status = if new_auth == 3 { 4 } else { 3 };
                return resp_model(&cfg, "CircleAuthorityResult", &json!({ "result_status": status }), Vec::new());
            }
        }
    }
    resp_model(&cfg, "CircleAuthorityResult", &json!({ "result_status": 5 }), Vec::new())
}

async fn circles_recommend_users(
    State(st): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<CircleQuery>,
) -> Response {
    let cfg = st.config.read().await.clone();
    let uid = current_user_id(&headers, &cfg.jwt_secret).unwrap_or(0);
    let cid = q.circleId.unwrap_or_else(|| user_circle_id(&st.db, uid));
    let banner = load_circle(&st.db, &cid)
        .map(|d| d.banner)
        .unwrap_or_else(default_banner_json);
    let params: Vec<JsonValue> = st
        .db
        .list_accounts()
        .unwrap_or_default()
        .into_iter()
        .filter(|a| a.user_id != uid && user_circle_id(&st.db, a.user_id).is_empty())
        .take(20)
        .map(|a| member_param_json(&st.db, a.user_id, 0, 0, 0))
        .collect();
    resp_model(
        &cfg,
        "CircleSearchResult",
        &json!({ "parameters": params, "result_status": CR_SEARCH_SUCCESS, "circle_banner": banner }),
        Vec::new(),
    )
}

async fn circles_search_friend(State(st): State<AppState>, headers: HeaderMap) -> Response {
    let cfg = st.config.read().await.clone();
    let uid = current_user_id(&headers, &cfg.jwt_secret).unwrap_or(0);
    let f_ids: Vec<i64> = st
        .db
        .get_user_kv(uid, "friends_state")
        .ok()
        .flatten()
        .and_then(|s| serde_json::from_str::<JsonValue>(&s).ok())
        .and_then(|v| v.get("friends").and_then(|x| x.as_array()).cloned())
        .map(|a| a.iter().filter_map(|x| x.as_i64()).collect())
        .unwrap_or_default();
    let params: Vec<JsonValue> = f_ids
        .into_iter()
        .map(|fid| member_param_json(&st.db, fid, 0, 0, 0))
        .collect();
    resp_model(
        &cfg,
        "CircleSearchResult",
        &json!({ "parameters": params, "result_status": CR_SEARCH_SUCCESS, "circle_banner": default_banner_json() }),
        Vec::new(),
    )
}

async fn circles_search_inviting(State(st): State<AppState>) -> Response {
    let cfg = st.config.read().await;
    resp_model(
        &cfg,
        "CircleSearchResult",
        &json!({ "parameters": [], "result_status": CR_SEARCH_SUCCESS, "circle_banner": default_banner_json() }),
        Vec::new(),
    )
}

async fn circles_search_request(
    State(st): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<CircleQuery>,
) -> Response {
    let cfg = st.config.read().await.clone();
    let uid = current_user_id(&headers, &cfg.jwt_secret).unwrap_or(0);
    let cid = q.circleId.unwrap_or_else(|| user_circle_id(&st.db, uid));
    let reqs = st.db.list_circle_requests(&cid).unwrap_or_default();
    let params: Vec<JsonValue> = reqs
        .into_iter()
        .map(|r| member_param_json(&st.db, r.user_id, 0, 0, r.user_id))
        .collect();
    let banner = load_circle(&st.db, &cid)
        .map(|d| d.banner)
        .unwrap_or_else(default_banner_json);
    resp_model(
        &cfg,
        "CircleSearchResult",
        &json!({ "parameters": params, "result_status": CR_SEARCH_SUCCESS, "circle_banner": banner }),
        Vec::new(),
    )
}

async fn circles_search_user(
    State(st): State<AppState>,
    Query(q): Query<CircleQuery>,
) -> Response {
    let cfg = st.config.read().await.clone();
    if let Some(target_uid) = q.targetUserId.as_deref().and_then(|s| resolve_user_id_str(&st.db, s)) {
        return resp_model(
            &cfg,
            "CircleSearchIdResult",
            &json!({
                "parameters": member_param_json(&st.db, target_uid, 0, 0, 0),
                "result_status": CR_SEARCH_SUCCESS
            }),
            Vec::new(),
        );
    }
    resp_model(
        &cfg,
        "CircleSearchIdResult",
        &json!({ "parameters": JsonValue::Null, "result_status": CR_DATA_NOT_FOUND }),
        Vec::new(),
    )
}

async fn circles_ranking(State(st): State<AppState>) -> Response {
    let cfg = st.config.read().await.clone();
    let mut circles: Vec<CircleDoc> = load_circle_registry(&st.db)
        .into_iter()
        .filter_map(|cid| load_circle(&st.db, &cid))
        .filter(|d| d.is_publish_ranking)
        .collect();
    circles.sort_by(|a, b| b.daily_added_support_point.cmp(&a.daily_added_support_point));
    let raw_ranking: Vec<JsonValue> = circles
        .iter()
        .enumerate()
        .map(|(idx, d)| {
            json!({
                "rank": (idx + 1) as i64,
                "point": d.daily_added_support_point,
                "user_id": d.circle_id,
                "group_value": 0
            })
        })
        .collect();
    resp_model(
        &cfg,
        "RawRankingResult",
        &json!({ "raw_ranking": raw_ranking, "user_profiles": [] }),
        Vec::new(),
    )
}
