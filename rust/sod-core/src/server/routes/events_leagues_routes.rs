use crate::db::Db;
use crate::server::helpers::auth::current_user_id;
use crate::server::helpers::game_ops::{
    award_custom_event_points, build_present, grant_things, is_event_active, now_micros,
    pay_item, PresentSpec,
};
use crate::server::helpers::msgpack_wire::{common_response, to_wire_model};
use crate::server::helpers::schema::Schema;
use crate::server::helpers::user_hash::hash_id;
use crate::server::routes::core_routes::{decode_payload, resp_bool, resp_model, AppState};
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::response::Response;
use axum::routing::{get, post};
use axum::Router;
use rand::Rng;
use rmpv::Value as MpValue;
use serde::Deserialize;
use serde_json::{json, Value as JsonValue};

pub fn router(state: AppState) -> Router {
    Router::new()
        // Auditions
        .route("/api/Auditions/:id", get(audition_info))
        .route("/api/Auditions/:id/HighScoreParty", get(audition_high_score_party))
        .route("/api/Auditions/:id/CopyTo/:pid", post(audition_copy_to))
        // Events & Rankings
        .route("/api/Events/GetAvailableEvents", get(available_events))
        .route("/api/Events/GetEventTopRanking", post(event_raw_ranking))
        .route("/api/Events/GetEventNearRanking", post(event_raw_ranking))
        .route("/api/Events/GetEventBorderRanking", post(event_raw_ranking))
        .route("/api/Events/GetEventFriendRanking", post(event_raw_ranking))
        .route("/api/Events/GetEventCircleRanking", post(event_raw_ranking))
        .route("/api/Events/GetEventMyRanking", post(event_my_ranking))
        .route("/api/Events/GetStoryEventTopRanking/:id", post(event_raw_ranking_path))
        .route("/api/Events/GetStoryEventNearRanking/:id", post(event_raw_ranking_path))
        .route("/api/Events/GetStoryEventBorderRanking/:id", post(event_raw_ranking_path))
        .route("/api/Events/GetStoryEventFriendRanking", post(event_raw_ranking))
        .route("/api/Events/GetStoryEventCircleRanking", post(event_raw_ranking))
        .route("/api/Events/GetStoryEventMyRanking/:id", post(event_my_ranking_path))
        .route(
            "/api/Events/GetStoryEventHighScoreTopRanking/:id",
            post(event_highscore_ranking),
        )
        .route(
            "/api/Events/GetStoryEventCircleMissionProgresses/:id",
            post(event_story_circle_progress),
        )
        .route(
            "/api/Events/ReceiveStoryEventCircleMissionAllRewards/:id",
            post(event_receive_empty_things_path),
        )
        .route(
            "/api/Events/ReceiveStoryEventCircleMissionReward/:id/:rid",
            post(event_receive_single_thing),
        )
        .route("/api/Events/GetTotalPointEventInformation", post(event_total_point_info))
        .route("/api/Events/GetTotalPointEventTopRanking", post(event_total_point_ranking))
        .route("/api/Events/GetTotalPointEventNearRanking", post(event_total_point_ranking))
        .route("/api/Events/GetTotalPointEventFriendRanking", post(event_total_point_ranking))
        .route("/api/Events/GetTotalPointEventCircleRanking", post(event_total_point_ranking))
        .route("/api/Events/ReceiveTotalPointEventReward", post(event_receive_total_point))
        .route("/api/Events/CharacterPoint/GetInformation/:id", get(event_char_point_info))
        .route(
            "/api/Events/CharacterPoint/GetOverallTopRanking/:id",
            get(event_char_point_ranking),
        )
        .route(
            "/api/Events/CharacterPoint/GetCharacterTopRanking/:id",
            get(event_char_point_ranking),
        )
        .route(
            "/api/Events/CharacterPoint/GetCharacterNearRanking/:id",
            get(event_char_point_ranking),
        )
        .route(
            "/api/Events/CharacterPoint/GetCharacterBorderRanking/:id",
            get(event_char_point_ranking),
        )
        .route(
            "/api/Events/CharacterPoint/SetCharacter/:eid/:bid",
            post(event_char_point_set_char),
        )
        .route("/api/Events/CharacterPoint/ReadTips/:id", post(event_read_tips))
        .route("/api/Events/CircleEvent/Information/:id", get(event_circle_info))
        .route("/api/Events/CircleEvent/Raking/Border/:id", get(event_circle_ranking))
        .route("/api/Events/CircleEvent/Raking/Circle/:id", get(event_circle_ranking))
        .route("/api/Events/CircleEvent/Raking/Near/:id", get(event_circle_ranking))
        .route(
            "/api/Events/CircleEvent/ReceiveCirclePointReward/:id",
            post(event_receive_empty_things_path),
        )
        .route("/api/Events/CircleEvent/ResetMissionCount/:id", post(bool_ok_path))
        .route("/api/Events/GetEventCampTopRanking/:id", post(event_raw_ranking_path))
        .route("/api/Events/GetEventCampNearRanking/:id", post(event_raw_ranking_path))
        .route("/api/Events/GetEventCampBorderRanking/:id", post(event_raw_ranking_path))
        .route("/api/Events/GetEventCampMyRanking/:id", get(event_camp_my_ranking))
        .route("/api/Events/Camp/Select", post(event_camp_select))
        .route("/api/Events/BoxGacha/Roll/:detail_id", post(event_box_gacha_roll))
        .route("/api/Events/BoxGacha/Reset/:box_id", post(event_box_gacha_reset))
        .route("/api/Events/DugongRun/:course_id/Clear/:clear_type", post(event_dugong_clear))
        .route("/api/Events/Concours", get(event_concours))
        .route(
            "/api/Events/TournamentQualifying/Information/:id",
            post(event_tournament_info),
        )
        .route("/api/Events/TrialPartyEvent/EditParty", post(event_trial_edit_party))
        .route(
            "/api/Events/GrowStoryEventHighScoreBuffSetting/:eid/:bid/:lv",
            post(event_grow_buff),
        )
        .route("/api/Events/ReadTips/:id", post(event_read_tips))
        .route("/api/Events/ReadSpecialEventTips", post(event_read_special_tips))
        .route("/api/NoneStoryEvents/ReadTips/:id", post(event_read_tips))
        // Roulettes & FlashSale & Payments
        .route("/api/Roulettes/Roll", post(roulette_roll))
        .route("/api/FlashSale/Check", post(flash_sale_check))
        .route("/api/FlashSale/ReadFlashSaleStage", post(flash_sale_read_stage))
        .route("/api/Payments/process/appstore", post(payment_process_appstore))
        .route("/api/Payments/process/googleplay", post(payment_process_googleplay))
        // Leagues & TripleCast
        .route("/api/Leagues", get(leagues_receive_rewards))
        .route("/api/Leagues/GetLeagueInfo", get(leagues_top_menu))
        .route("/api/Leagues/TopMenuInformation", post(leagues_top_menu))
        .route("/api/Leagues/GlobalRanking/:id", post(leagues_global_ranking))
        .route("/api/Leagues/GroupRanking/:id/:gid", post(leagues_group_ranking))
        .route("/api/TripleCast", get(leagues_receive_rewards))
        .route("/api/TripleCast/TopMenuInformation", post(triple_cast_top_menu))
        .route("/api/TripleCast/GlobalRanking/:id", post(tc_ranking))
        .route("/api/TripleCast/GroupRanking/:id", post(tc_ranking))
        .with_state(state)
}

#[derive(Deserialize, Default)]
#[allow(non_snake_case)]
struct EventQuery {
    mEventId: Option<i64>,
    mStoryEventId: Option<i64>,
    mTotalPointEventId: Option<i64>,
    eventMasterId: Option<i64>,
    campType: Option<i64>,
    mRouletteId: Option<i64>,
    rollCount: Option<i64>,
}

fn user_profile_stub(db: &Db, uid: i64) -> JsonValue {
    let prof = db.get_user_object(uid, "UserProfile", uid).ok().flatten();
    prof.unwrap_or_else(|| {
        json!({
            "id": uid,
            "name": "Actor",
            "introduction": "",
            "mainUCharacterId": 0,
            "mNameplateId": JsonValue::Null,
            "mNameColorId": 1,
            "mTrophyId1": JsonValue::Null,
            "mTrophyId2": JsonValue::Null,
            "mTrophyId3": JsonValue::Null,
            "playerRate": 0.0,
            "isPublicPlayerRate": true,
            "leagueClass": 1,
            "totalSpCount": 0,
            "isPublicAlbumMainPage": true,
            "mNameplateDetailId": JsonValue::Null,
            "mainCharacterMasterId": 110010,
            "displayAwakeningStatus": false,
            "isPublicActivityLog": true,
            "nameBaseColorMasterId": 1,
            "iconFrameMasterId": 0,
            "homeSkinMasterId": 1
        })
    })
}

// ---- Auditions ----

async fn audition_info(State(st): State<AppState>, Path(audition_id): Path<i64>) -> Response {
    let cfg = st.config.read().await.clone();
    let recs = st.db.list_audition_clear_parties(audition_id, 20).unwrap_or_default();
    let parties: Vec<JsonValue> = recs
        .into_iter()
        .filter_map(|r| serde_json::from_str::<JsonValue>(&r.party_json).ok())
        .collect();
    let phases = if parties.is_empty() {
        Vec::new()
    } else {
        vec![json!({ "parties": parties, "cleared_phase": 1 })]
    };
    resp_model(
        &cfg,
        "AuditionClearedInformationResult",
        &json!({ "parties_phases": phases }),
        Vec::new(),
    )
}

async fn audition_high_score_party(
    State(st): State<AppState>,
    Path(audition_id): Path<i64>,
) -> Response {
    let cfg = st.config.read().await.clone();
    let recs = st.db.list_audition_clear_parties(audition_id, 1).unwrap_or_default();
    if let Some(top) = recs.into_iter().next() {
        if let Ok(party) = serde_json::from_str::<JsonValue>(&top.party_json) {
            return resp_model(&cfg, "AuditionClearParty", &party, Vec::new());
        }
    }
    resp_model(
        &cfg,
        "AuditionClearParty",
        &json!({ "slots": [] }),
        Vec::new(),
    )
}

async fn audition_copy_to(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path((audition_id, party_id)): Path<(i64, i64)>,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_bool(&cfg, false, Vec::new());
    };
    let recs = st.db.list_audition_clear_parties(audition_id, 1).unwrap_or_default();
    if let Some(top) = recs.into_iter().next() {
        if let Ok(party) = serde_json::from_str::<JsonValue>(&top.party_json) {
            if let Some(lp) = party.get("leader_position").and_then(|v| v.as_i64()) {
                if let Ok(Some(mut p)) = st.db.get_user_object(uid, "Party", party_id) {
                    p.as_object_mut()
                        .unwrap()
                        .insert("leaderPosition".to_string(), json!(lp));
                    let _ = st.db.upsert_user_object(uid, "Party", party_id, &p);
                }
            }
        }
    }
    let present = build_present(
        &st.db,
        uid,
        &[PresentSpec::Ids("Party", vec![party_id]), PresentSpec::All("PartySlot")],
    )
    .unwrap_or_default();
    resp_bool(&cfg, true, present)
}

// ---- Events ----

async fn available_events(State(st): State<AppState>) -> Response {
    let cfg = st.config.read().await;
    let events = st.db.list_custom_events().unwrap_or_default();
    let schema = Schema::get();
    let wire_events: Vec<MpValue> = events
        .into_iter()
        .filter(is_event_active)
        .map(|ev| {
            let pr: JsonValue =
                serde_json::from_str(&ev.point_rewards_json).unwrap_or_else(|_| json!([]));
            let rr: JsonValue =
                serde_json::from_str(&ev.ranking_rewards_json).unwrap_or_else(|_| json!([]));
            to_wire_model(
                "EventMaster",
                &json!({
                    "id_": ev.event_id,
                    "event_type": ev.event_type,
                    "start_date": ev.start_date,
                    "end_date": ev.end_date,
                    "force_end_date": ev.end_date,
                    "name": ev.name,
                    "is_aside_live_button": false,
                    "event_point_item_master_id": 0,
                    "bonus_attribute": ev.bonus_attribute,
                    "bonus_category_master_id10": 0,
                    "bonus_category_master_id20": 0,
                    "bonuses": [],
                    "point_rewards": pr,
                    "ranking_rewards": rr,
                    "exchange_shop_master_id": 0,
                    "aside_live_button_type": 0,
                    "secondary_bonus_attribute": 0
                }),
                schema,
            )
        })
        .collect();
    common_response(
        &cfg.feature_maintenance_flags,
        MpValue::Array(wire_events),
        Vec::new(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
    )
}

fn build_event_ranking_rows(db: &Db, event_id: i64) -> (Vec<JsonValue>, Vec<JsonValue>) {
    let mut entries = Vec::new();
    for acc in db.list_accounts().unwrap_or_default() {
        if let Ok(Some(prog)) = db.get_event_progress(event_id, acc.user_id) {
            entries.push((acc.user_id, prog.points));
        }
    }
    entries.sort_by(|a, b| b.1.cmp(&a.1));
    let mut ranks = Vec::new();
    let mut profs = Vec::new();
    for (idx, (uid, pts)) in entries.into_iter().take(50).enumerate() {
        let hashed = db
            .get_hash_id_for_user(uid)
            .ok()
            .flatten()
            .unwrap_or_else(|| hash_id(uid));
        ranks.push(json!({
            "rank": (idx + 1) as i64,
            "point": pts,
            "user_id": hashed,
            "group_value": 0
        }));
        profs.push(user_profile_stub(db, uid));
    }
    (ranks, profs)
}

async fn event_raw_ranking(
    State(st): State<AppState>,
    Query(q): Query<EventQuery>,
) -> Response {
    let cfg = st.config.read().await.clone();
    let eid = q
        .mEventId
        .or(q.mStoryEventId)
        .or(q.eventMasterId)
        .unwrap_or(1);
    let (ranks, profs) = build_event_ranking_rows(&st.db, eid);
    resp_model(
        &cfg,
        "RawRankingResult",
        &json!({ "raw_ranking": ranks, "user_profiles": profs }),
        Vec::new(),
    )
}

async fn event_raw_ranking_path(
    State(st): State<AppState>,
    Path(eid): Path<i64>,
) -> Response {
    let cfg = st.config.read().await.clone();
    let (ranks, profs) = build_event_ranking_rows(&st.db, eid);
    resp_model(
        &cfg,
        "RawRankingResult",
        &json!({ "raw_ranking": ranks, "user_profiles": profs }),
        Vec::new(),
    )
}

async fn event_my_ranking(
    State(st): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<EventQuery>,
) -> Response {
    let eid = q.mEventId.or(q.mStoryEventId).unwrap_or(1);
    event_my_ranking_inner(st, headers, eid).await
}

async fn event_my_ranking_path(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(eid): Path<i64>,
) -> Response {
    event_my_ranking_inner(st, headers, eid).await
}

async fn event_my_ranking_inner(st: AppState, headers: HeaderMap, eid: i64) -> Response {
    let cfg = st.config.read().await.clone();
    let uid = current_user_id(&headers, &cfg.jwt_secret).unwrap_or(0);
    let pts = st
        .db
        .get_event_progress(eid, uid)
        .ok()
        .flatten()
        .map(|p| p.points)
        .unwrap_or(0);
    let hashed = st
        .db
        .get_hash_id_for_user(uid)
        .ok()
        .flatten()
        .unwrap_or_else(|| hash_id(uid));
    resp_model(
        &cfg,
        "RawRanking",
        &json!({ "rank": 1, "point": pts, "user_id": hashed, "group_value": 0 }),
        Vec::new(),
    )
}

async fn event_highscore_ranking(State(st): State<AppState>, Path(_eid): Path<i64>) -> Response {
    let cfg = st.config.read().await;
    resp_model(
        &cfg,
        "RawHighScoreRankingResult",
        &json!({ "raw_ranking": [], "high_score_parties": [], "high_score_buffs": [], "user_profiles": [] }),
        Vec::new(),
    )
}

async fn event_story_circle_progress(State(st): State<AppState>, Path(_eid): Path<i64>) -> Response {
    let cfg = st.config.read().await;
    resp_model(
        &cfg,
        "StoryEventMissionCircleProgressResult",
        &json!({ "is_success": true, "progresses": [] }),
        Vec::new(),
    )
}

async fn event_total_point_info(
    State(st): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<EventQuery>,
) -> Response {
    let cfg = st.config.read().await.clone();
    let uid = current_user_id(&headers, &cfg.jwt_secret).unwrap_or(0);
    let eid = q.mTotalPointEventId.unwrap_or(1);
    let pts = st
        .db
        .get_event_progress(eid, uid)
        .ok()
        .flatten()
        .map(|p| p.points)
        .unwrap_or(0);
    resp_model(
        &cfg,
        "TotalPointEventInformationResult",
        &json!({ "current_total_point": pts }),
        Vec::new(),
    )
}

async fn event_total_point_ranking(
    State(st): State<AppState>,
    Query(q): Query<EventQuery>,
) -> Response {
    let cfg = st.config.read().await.clone();
    let eid = q.mTotalPointEventId.unwrap_or(1);
    let (ranks, profs) = build_event_ranking_rows(&st.db, eid);
    resp_model(
        &cfg,
        "TotalPointEventRankingResult",
        &json!({ "raw_ranking": ranks, "user_profiles": profs }),
        Vec::new(),
    )
}

async fn event_receive_total_point(
    State(st): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<EventQuery>,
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
    let eid = q.mTotalPointEventId.unwrap_or(1);
    let _ = award_custom_event_points(&st.db, uid, eid, 0);
    let present = build_present(&st.db, uid, &[PresentSpec::All("Inbox")]).unwrap_or_default();
    common_response(
        &cfg.feature_maintenance_flags,
        MpValue::Array(Vec::new()),
        Vec::new(),
        present,
        Vec::new(),
        Vec::new(),
    )
}

async fn event_char_point_info(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(eid): Path<i64>,
) -> Response {
    let cfg = st.config.read().await.clone();
    let uid = current_user_id(&headers, &cfg.jwt_secret).unwrap_or(0);
    let pts = st
        .db
        .get_event_progress(eid, uid)
        .ok()
        .flatten()
        .map(|p| p.points)
        .unwrap_or(0);
    resp_model(
        &cfg,
        "CharacterPointEventInformationResult",
        &json!({ "current_total_point": pts, "overall_rank": 1, "character_rank": 1 }),
        Vec::new(),
    )
}

async fn event_char_point_ranking(State(st): State<AppState>, Path(eid): Path<i64>) -> Response {
    let cfg = st.config.read().await.clone();
    let (ranks, profs) = build_event_ranking_rows(&st.db, eid);
    resp_model(
        &cfg,
        "CharacterPointEventRankingResult",
        &json!({ "raw_ranking": ranks, "user_profiles": profs }),
        Vec::new(),
    )
}

async fn event_char_point_set_char(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path((eid, bid)): Path<(i64, i64)>,
) -> Response {
    let cfg = st.config.read().await.clone();
    if let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) {
        let _ = st.db.upsert_user_object(
            uid,
            "CharacterPointEvent",
            eid,
            &json!({ "id": eid, "characterPointEventMasterId": eid, "characterBaseMasterId": bid }),
        );
        let present =
            build_present(&st.db, uid, &[PresentSpec::All("CharacterPointEvent")]).unwrap_or_default();
        return resp_bool(&cfg, true, present);
    }
    resp_bool(&cfg, true, Vec::new())
}

async fn event_circle_info(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(eid): Path<i64>,
) -> Response {
    let cfg = st.config.read().await.clone();
    let uid = current_user_id(&headers, &cfg.jwt_secret).unwrap_or(0);
    let pts = st
        .db
        .get_event_progress(eid, uid)
        .ok()
        .flatten()
        .map(|p| p.points)
        .unwrap_or(0);
    resp_model(
        &cfg,
        "CircleEventInformationResult",
        &json!({
            "circle_point": pts,
            "user_point": pts,
            "last_received_circle_point": 0,
            "mission_refresh_count": 0,
            "progresses": []
        }),
        Vec::new(),
    )
}

async fn event_circle_ranking(State(st): State<AppState>, Path(_eid): Path<i64>) -> Response {
    let cfg = st.config.read().await;
    resp_model(
        &cfg,
        "CircleEventRanking",
        &json!({ "circle_raw_rankings": [], "circle_profiles": [] }),
        Vec::new(),
    )
}

async fn event_camp_my_ranking(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(eid): Path<i64>,
) -> Response {
    let cfg = st.config.read().await.clone();
    let uid = current_user_id(&headers, &cfg.jwt_secret).unwrap_or(0);
    let pts = st
        .db
        .get_event_progress(eid, uid)
        .ok()
        .flatten()
        .map(|p| p.points)
        .unwrap_or(0);
    let hashed = st
        .db
        .get_hash_id_for_user(uid)
        .ok()
        .flatten()
        .unwrap_or_else(|| hash_id(uid));
    resp_model(
        &cfg,
        "StoryEventCampInfo",
        &json!({
            "raw_ranking": { "rank": 1, "point": pts, "user_id": hashed, "group_value": 0 },
            "camp1_total_point": pts,
            "camp2_total_point": 0
        }),
        Vec::new(),
    )
}

async fn event_camp_select(
    State(st): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<EventQuery>,
) -> Response {
    let cfg = st.config.read().await.clone();
    if let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) {
        let eid = q.eventMasterId.unwrap_or(1);
        let camp_type = q.campType.unwrap_or(1);
        let _ = st.db.upsert_user_object(
            uid,
            "EventCamp",
            eid,
            &json!({ "id": eid, "eventMasterId": eid, "campType": camp_type }),
        );
        let present = build_present(&st.db, uid, &[PresentSpec::All("EventCamp")]).unwrap_or_default();
        return resp_bool(&cfg, true, present);
    }
    resp_bool(&cfg, true, Vec::new())
}

async fn event_box_gacha_roll(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(detail_id): Path<i64>,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_model(
            &cfg,
            "EventBoxGachaRollResult",
            &json!({ "received_things": [], "has_reset": false, "drawn_event_box_gacha_box_thing_master_ids": [] }),
            Vec::new(),
        );
    };
    let box_masters = st.masterdata.get_table("EventBoxGachaMaster").await;
    let mut to_grant = vec![(12, 0, 500)];
    let mut drawn_ids = Vec::new();
    if let Some(bm) = box_masters.first() {
        let req_item = bm.get("required_item_master_id").and_then(|v| v.as_i64()).unwrap_or(0);
        let req_qty = bm.get("required_quantity").and_then(|v| v.as_i64()).unwrap_or(0);
        if req_item > 0 && req_qty > 0 {
            let _ = pay_item(&st.db, uid, req_item, req_qty);
        }
        let boxes = st.masterdata.get_table("EventBoxGachaBoxMaster").await;
        if let Some(b) = boxes.first() {
            if let Some(things) = b.get("box_things").and_then(|v| v.as_array()) {
                if let Some(first_t) = things.first() {
                    let tid = first_t.get("id").and_then(|v| v.as_i64()).unwrap_or(detail_id);
                    let tt = first_t.get("thing_type").and_then(|v| v.as_i64()).unwrap_or(12);
                    let ti = first_t.get("thing_id").and_then(|v| v.as_i64()).unwrap_or(0);
                    let tq = first_t.get("thing_quantity").and_then(|v| v.as_i64()).unwrap_or(500);
                    to_grant = vec![(tt, ti, tq)];
                    drawn_ids.push(tid);
                }
            }
        }
    }
    let (rec, _) = grant_things(&st.db, &st.masterdata, uid, &to_grant)
        .await
        .unwrap_or_default();
    let present = build_present(
        &st.db,
        uid,
        &[PresentSpec::All("Currency"), PresentSpec::All("Item")],
    )
    .unwrap_or_default();
    let schema = Schema::get();
    let mut wire = to_wire_model(
        "EventBoxGachaRollResult",
        &json!({
            "received_things": [],
            "has_reset": false,
            "drawn_event_box_gacha_box_thing_master_ids": drawn_ids
        }),
        schema,
    );
    if let MpValue::Array(ref mut arr) = wire {
        if !arr.is_empty() {
            arr[0] = MpValue::Array(rec);
        }
    }
    common_response(
        &cfg.feature_maintenance_flags,
        wire,
        Vec::new(),
        present,
        Vec::new(),
        Vec::new(),
    )
}

async fn event_box_gacha_reset(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(box_id): Path<i64>,
) -> Response {
    let cfg = st.config.read().await.clone();
    if let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) {
        let mut row = st
            .db
            .get_user_object(uid, "EventBoxGacha", box_id)
            .ok()
            .flatten()
            .unwrap_or_else(|| json!({ "id": box_id, "eventBoxGachaMasterId": box_id, "currentBoxCount": 1 }));
        let cnt = row.get("currentBoxCount").and_then(|v| v.as_i64()).unwrap_or(1) + 1;
        row.as_object_mut()
            .unwrap()
            .insert("currentBoxCount".to_string(), json!(cnt));
        let _ = st.db.upsert_user_object(uid, "EventBoxGacha", box_id, &row);
        let present = build_present(&st.db, uid, &[PresentSpec::All("EventBoxGacha")]).unwrap_or_default();
        return resp_bool(&cfg, true, present);
    }
    resp_bool(&cfg, true, Vec::new())
}

async fn event_dugong_clear(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path((course_id, clear_type)): Path<(i64, i64)>,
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
    let _ = st.db.upsert_user_object(
        uid,
        "DugongRun",
        course_id,
        &json!({ "id": course_id, "dugongRunCourseMasterId": course_id, "clearType": clear_type }),
    );
    let (rec, _) = grant_things(&st.db, &st.masterdata, uid, &[(13, 0, 50)])
        .await
        .unwrap_or_default();
    let present = build_present(
        &st.db,
        uid,
        &[PresentSpec::All("DugongRun"), PresentSpec::All("Currency")],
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

async fn event_concours(State(st): State<AppState>, headers: HeaderMap) -> Response {
    let cfg = st.config.read().await.clone();
    let uid = current_user_id(&headers, &cfg.jwt_secret).unwrap_or(0);
    let pts: i64 = st
        .db
        .get_user_kv(uid, "concours_point")
        .ok()
        .flatten()
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    resp_model(
        &cfg,
        "ConcoursInfomationResult",
        &json!({ "details": [], "current_point": pts }),
        Vec::new(),
    )
}

async fn event_tournament_info(State(st): State<AppState>, headers: HeaderMap, Path(_id): Path<i64>) -> Response {
    let cfg = st.config.read().await.clone();
    let uid = current_user_id(&headers, &cfg.jwt_secret).unwrap_or(1);
    resp_model(
        &cfg,
        "TournamentQualifyingInformationResult",
        &json!({ "entry_code": format!("TQ-{uid}") }),
        Vec::new(),
    )
}

async fn event_trial_edit_party(
    State(st): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = st.config.read().await.clone();
    if let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) {
        let payload = decode_payload(&body, "EditTrialPartyEventStagePartyPayload").await;
        let stage_id = payload
            .get("trial_party_event_stage_master_id")
            .and_then(|v| v.as_i64())
            .unwrap_or(1);
        let lp = payload.get("leader_position").and_then(|v| v.as_i64()).unwrap_or(1);
        let _ = st.db.upsert_user_object(
            uid,
            "TrialPartyEventStageParty",
            stage_id,
            &json!({ "id": stage_id, "trialPartyEventStageMasterId": stage_id, "leaderPosition": lp }),
        );
        let present = build_present(
            &st.db,
            uid,
            &[PresentSpec::All("TrialPartyEventStageParty")],
        )
        .unwrap_or_default();
        return resp_bool(&cfg, true, present);
    }
    resp_bool(&cfg, true, Vec::new())
}

async fn event_grow_buff(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path((_eid, bid, lv)): Path<(i64, i64, i64)>,
) -> Response {
    let cfg = st.config.read().await.clone();
    if let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) {
        let _ = st.db.upsert_user_object(
            uid,
            "StoryEventHighScoreBuffSetting",
            bid,
            &json!({ "id": bid, "storyEventHighScoreBuffSettingMasterId": bid, "level": lv }),
        );
        let present = build_present(
            &st.db,
            uid,
            &[PresentSpec::All("StoryEventHighScoreBuffSetting")],
        )
        .unwrap_or_default();
        return resp_bool(&cfg, true, present);
    }
    resp_bool(&cfg, true, Vec::new())
}

async fn event_read_tips(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(eid): Path<i64>,
) -> Response {
    let cfg = st.config.read().await.clone();
    if let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) {
        if let Ok(Some(mut ev)) = st.db.get_user_object(uid, "Event", eid) {
            ev.as_object_mut().unwrap().insert("readTips".to_string(), json!(true));
            let _ = st.db.upsert_user_object(uid, "Event", eid, &ev);
        }
        let present = build_present(&st.db, uid, &[PresentSpec::All("Event")]).unwrap_or_default();
        return resp_bool(&cfg, true, present);
    }
    resp_bool(&cfg, true, Vec::new())
}

async fn event_read_special_tips(State(st): State<AppState>) -> Response {
    let cfg = st.config.read().await;
    resp_bool(&cfg, true, Vec::new())
}

async fn event_receive_empty_things_path(State(st): State<AppState>, Path(_id): Path<i64>) -> Response {
    let cfg = st.config.read().await;
    common_response(
        &cfg.feature_maintenance_flags,
        MpValue::Array(Vec::new()),
        Vec::new(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
    )
}

async fn event_receive_single_thing(State(st): State<AppState>, Path((_id, _rid)): Path<(i64, i64)>) -> Response {
    let cfg = st.config.read().await;
    resp_model(&cfg, "ReceivedThing", &json!({}), Vec::new())
}

async fn bool_ok_path(State(st): State<AppState>, Path(_id): Path<i64>) -> Response {
    let cfg = st.config.read().await;
    resp_bool(&cfg, true, Vec::new())
}

// ---- Roulettes, FlashSale, Payments ----

async fn roulette_roll(
    State(st): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<EventQuery>,
) -> Response {
    let cfg = st.config.read().await.clone();
    let _roulette_id = q.mRouletteId.unwrap_or(1);
    let roll_count = q.rollCount.unwrap_or(1).clamp(1, 10);
    let mut results = Vec::new();
    {
        let mut rng = rand::thread_rng();
        for i in 0..roll_count {
            results.push(json!({
                "roll_order": i + 1,
                "selected_slot": rng.gen_range(1..=6),
                "roulette_prize_master_id": 1
            }));
        }
    }
    if let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) {
        let _ = grant_things(&st.db, &st.masterdata, uid, &[(13, 0, roll_count * 50)]).await;
    }
    resp_model(
        &cfg,
        "RouletteRollResult",
        &json!({ "roll_results": results }),
        Vec::new(),
    )
}

async fn flash_sale_check(State(st): State<AppState>) -> Response {
    let cfg = st.config.read().await;
    common_response(
        &cfg.feature_maintenance_flags,
        MpValue::Array(Vec::new()),
        Vec::new(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
    )
}

async fn flash_sale_read_stage(
    State(st): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = st.config.read().await.clone();
    if let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) {
        let payload = decode_payload(&body, "FlashSaleReadStagePayload").await;
        if let Some(ids) = payload.get("read_flash_sale_stage_ids").and_then(|v| v.as_array()) {
            for sid in ids.iter().filter_map(|x| x.as_i64()) {
                if let Ok(Some(mut row)) = st.db.get_user_object(uid, "FlashSaleStage", sid) {
                    row.as_object_mut().unwrap().insert("isRead".to_string(), json!(true));
                    let _ = st.db.upsert_user_object(uid, "FlashSaleStage", sid, &row);
                }
            }
        }
    }
    resp_bool(&cfg, true, Vec::new())
}

async fn payment_process_appstore(
    State(st): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = st.config.read().await.clone();
    let _payload = decode_payload(&body, "RegisterAppStorePaymentPayload").await;
    if let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) {
        let _ = grant_things(&st.db, &st.masterdata, uid, &[(13, 0, 100)]).await;
    }
    resp_model(&cfg, "ProcessPaymentResult", &json!({ "result": 1 }), Vec::new())
}

async fn payment_process_googleplay(
    State(st): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = st.config.read().await.clone();
    let _payload = decode_payload(&body, "RegisterGooglePlayPaymentPayload").await;
    if let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) {
        let _ = grant_things(&st.db, &st.masterdata, uid, &[(13, 0, 100)]).await;
    }
    resp_model(&cfg, "ProcessPaymentResult", &json!({ "result": 1 }), Vec::new())
}

// ---- Leagues & TripleCast ----

async fn leagues_receive_rewards(State(st): State<AppState>) -> Response {
    let cfg = st.config.read().await;
    resp_model(
        &cfg,
        "LeagueReceiveResults",
        &json!({
            "class_reward_received_things": [],
            "class_reward_type": 0,
            "first_achieve_received_things": [],
            "group_rank_received_things": [],
            "is_first_time_enrolled_class": false,
            "all_class_global_rank_received_things": []
        }),
        Vec::new(),
    )
}

async fn leagues_top_menu(State(st): State<AppState>, headers: HeaderMap) -> Response {
    league_top_menu_inner(&st, &headers, false).await
}

async fn triple_cast_top_menu(State(st): State<AppState>, headers: HeaderMap) -> Response {
    league_top_menu_inner(&st, &headers, true).await
}

async fn league_top_menu_inner(
    st: &AppState,
    headers: &HeaderMap,
    is_triple_cast: bool,
) -> Response {
    let cfg = st.config.read().await.clone();
    let uid = current_user_id(headers, &cfg.jwt_secret).unwrap_or(0);
    if uid > 0 {
        let _ = crate::server::helpers::auth::ensure_league_basics(&st.db, uid);
    }
    let seasons = st.db.list_league_seasons().unwrap_or_default();
    let active = seasons.into_iter().find(|s| s.enabled);
    let now = now_micros();
    let now_utc = chrono::Utc::now();
    let season_id = active.as_ref().map(|s| s.season_id).unwrap_or(1);
    let scores = st
        .db
        .list_league_scores_for_user(season_id, uid)
        .unwrap_or_default();
    let is_part = !scores.is_empty();

    let table_name = if is_triple_cast {
        "TripleCastMaster"
    } else {
        "LeagueMaster"
    };
    let master_rows = st.masterdata.get_table(table_name).await;
    let active_master = master_rows
        .iter()
        .find(|row| {
            let start = row
                .get("display_start_at")
                .and_then(|v| v.as_str())
                .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
                .map(|dt| dt.with_timezone(&chrono::Utc));
            let end = row
                .get("display_end_at")
                .and_then(|v| v.as_str())
                .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
                .map(|dt| dt.with_timezone(&chrono::Utc));
            matches!((start, end), (Some(s), Some(e)) if now_utc >= s && now_utc <= e)
        })
        .or_else(|| master_rows.last());

    let music_id = active_master
        .and_then(|r| r.get("music_master_id").and_then(|v| v.as_i64()))
        .filter(|id| *id > 0)
        .or_else(|| {
            active
                .as_ref()
                .and_then(|s| serde_json::from_str::<Vec<i64>>(&s.featured_music_ids_json).ok())
                .and_then(|v| v.into_iter().next())
        })
        .unwrap_or(10068);

    let present = if uid > 0 {
        let obj_type = if is_triple_cast {
            "TripleCastBasic"
        } else {
            "LeagueBasic"
        };
        build_present(&st.db, uid, &[PresentSpec::All(obj_type)]).unwrap_or_default()
    } else {
        Vec::new()
    };

    resp_model(
        &cfg,
        "LeagueTopMenuInformationResult",
        &json!({
            "display_start_at": now - 86400_000_000,
            "counting_start_at": now + 6 * 86400_000_000,
            "display_end_at": now + 7 * 86400_000_000,
            "music_master_id": music_id,
            "league_group_ranking": 1,
            "up_class_border_score": 100000,
            "up_class_border_ranking": 5,
            "keep_class_border_score": 50000,
            "keep_class_border_ranking": 10,
            "group_lowest_rank": 20,
            "is_participated": is_part,
            "enrolled_group_number": 1
        }),
        present,
    )
}

async fn leagues_global_ranking(State(st): State<AppState>, Path(season_id): Path<i64>) -> Response {
    let cfg = st.config.read().await.clone();
    let lb = st.db.list_league_leaderboard(season_id, 50).unwrap_or_default();
    let schema = Schema::get();
    let out: Vec<MpValue> = lb
        .into_iter()
        .enumerate()
        .map(|(idx, (uid, score))| {
            let hashed = st
                .db
                .get_hash_id_for_user(uid)
                .ok()
                .flatten()
                .unwrap_or_else(|| hash_id(uid));
            let name = st
                .db
                .get_user_object(uid, "UserProfile", uid)
                .ok()
                .flatten()
                .and_then(|p| p.get("name").and_then(|v| v.as_str().map(String::from)))
                .unwrap_or_else(|| "Actor".into());
            to_wire_model(
                "LeaguePartyAndRankingResult",
                &json!({
                    "rank": (idx + 1) as i64,
                    "user_id": hashed,
                    "best_score": score,
                    "league_master_id": season_id,
                    "class_type": 1,
                    "user_name": name,
                    "acting_ability": 10000,
                    "slots": [],
                    "difficulty": 4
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

async fn leagues_group_ranking(
    State(st): State<AppState>,
    Path((season_id, _gid)): Path<(i64, i64)>,
) -> Response {
    leagues_global_ranking(State(st), Path(season_id)).await
}

async fn tc_ranking(State(st): State<AppState>, Path(tc_id): Path<i64>) -> Response {
    let cfg = st.config.read().await.clone();
    let lb = st.db.list_league_leaderboard(tc_id, 50).unwrap_or_default();
    let schema = Schema::get();
    let out: Vec<MpValue> = lb
        .into_iter()
        .enumerate()
        .map(|(idx, (uid, score))| {
            let hashed = st
                .db
                .get_hash_id_for_user(uid)
                .ok()
                .flatten()
                .unwrap_or_else(|| hash_id(uid));
            let name = st
                .db
                .get_user_object(uid, "UserProfile", uid)
                .ok()
                .flatten()
                .and_then(|p| p.get("name").and_then(|v| v.as_str().map(String::from)))
                .unwrap_or_else(|| "Actor".into());
            to_wire_model(
                "TripleCastPartyAndRankingResult",
                &json!({
                    "rank": (idx + 1) as i64,
                    "user_id": hashed,
                    "best_score": score,
                    "triple_cast_master_id": tc_id,
                    "class_type": 1,
                    "difficulty": 4,
                    "user_name": name,
                    "parties": []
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
