use crate::db::Db;
use crate::server::helpers::auth::current_user_id;
use crate::server::helpers::game_ops::{
    achievement_rate, adjust_stamina, build_live_unit, build_present, chart_live_rate,
    chart_live_rate_result, clear_lamp, grant_rank_xp, grant_things, non_perfect_star_count,
    now_micros, olivier_sp_rate_points, pay_coin, pay_item, pay_jewel, play_totals,
    process_live_custom_events, rate_grade, total_of_live_rates, verify_score_blocks, PresentSpec,
};
use crate::server::helpers::msgpack_wire::{
    common_response, fault_wire, to_wire_model, unpack_request,
};
use crate::server::helpers::schema::Schema;
use crate::server::helpers::sensitive_words::check_sensitive_text;
use crate::server::routes::core_routes::{decode_payload, resp_bool, resp_model, AppState};
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::response::Response;
use axum::routing::{get, post};
use axum::Router;
use rand::seq::SliceRandom;
use rmpv::Value as MpValue;
use serde::Deserialize;
use serde_json::{json, Value as JsonValue};

pub fn router(state: AppState) -> Router {
    Router::new()
        // Lives
        .route("/api/Lives/Start", post(lives_start))
        .route("/api/Lives/StartBonusLive", post(lives_start))
        .route("/api/Lives/StartConcert", post(lives_start))
        .route("/api/Lives/StartGhostLive", post(lives_start))
        .route("/api/Lives/StartLesson", post(lives_start_lesson))
        .route("/api/Lives/StartMultiLive", post(lives_start_multi))
        .route("/api/Lives/StartMultiRoomLive", post(lives_start_multi))
        .route("/api/Lives/StartMusicCourseLive", post(lives_start_course))
        .route("/api/Lives/StartTournament", post(lives_start))
        .route("/api/Lives/StartTrialPartyEventStage", post(lives_start))
        .route("/api/Lives/StartTripleCastLive", post(lives_start))
        .route("/api/Lives/FinishAndValidate", post(lives_finish))
        .route("/api/Lives/FinishAnotherNotationLive", post(lives_finish))
        .route("/api/Lives/Retire", post(lives_retire))
        .route("/api/Lives/Music/EditBookmark", post(lives_edit_bookmark))
        .route("/api/Lives/CalculateTimingEvents", post(lives_calc_timing))
        .route("/api/Lives/CalculateLessonTimingEvents", post(lives_calc_lesson_timing))
        .route("/api/Lives/CalculateLessonTimeEvents", post(lives_calc_lesson_timing))
        .route("/api/Lives/UpdateClearLamps/:multi_live_id", post(lives_update_clear_lamp))
        .route("/api/Lives/ReceiveTeamChallengeRewards", post(lives_receive_team_challenge))
        .route("/api/Lives/MatchingGhostLive", post(lives_matching_ghost))
        .route(
            "/api/Lives/SelectMusicCourseRandomMusic",
            post(lives_select_course_random),
        )
        .route("/api/Lives/GetCourseTopRanking/:course_id", post(lives_course_ranking))
        .route("/api/Lives/GetCourseNearRanking/:course_id", post(lives_course_ranking))
        .route("/api/Lives/GetCourseFriendRanking/:course_id", post(lives_course_ranking))
        .route("/api/Lives/GetCourseCircleRanking/:course_id", post(lives_course_ranking))
        .route(
            "/api/Lives/GetMultiLiveInformation/:multi_live_id",
            get(lives_multi_info),
        )
        // Lessons
        .route("/api/Lessons/", post(lessons_root_stub))
        .route("/api/Lessons/:base_id/CreateParty", post(lessons_create_party))
        .route("/api/Lessons/:base_id/SetParty", post(lessons_set_party))
        .route("/api/Lessons/:base_id/SetPartyLeader/:pos", post(lessons_set_party_leader))
        .route("/api/Lessons/:base_id/Start/:live_id", post(lessons_start))
        .route("/api/Lessons/Finish", post(lessons_finish))
        // Parties
        .route("/api/Parties/:party_id/ChangeName", post(party_change_name))
        .route("/api/Parties/:src/CopyTo/:dest", post(party_copy))
        .route("/api/Parties/:party_id/EditParty", post(party_edit))
        .route(
            "/api/Parties/:party_id/EditPartyWithRecommended",
            post(party_edit),
        )
        .route("/api/Parties/:party_id/EditPosition", post(party_edit_position))
        .route("/api/Parties/:party_id/SetLeader/:pos", post(party_set_leader))
        .route("/api/Parties/:party_id/SetMultiParty", post(party_set_multi))
        .route(
            "/api/Parties/ChangeTripleCastPartyName",
            post(party_tc_change_name),
        )
        .route("/api/Parties/EditTripleCastBasic", post(party_tc_edit_basic))
        .route("/api/Parties/EditTripleCastParty", post(party_tc_edit_party))
        .route(
            "/api/Parties/EditTripleCastPartySlotPosition",
            post(party_tc_edit_position),
        )
        .route(
            "/api/Parties/SetTripleCastPartyLeaderPosition",
            post(party_tc_set_leader),
        )
        // Characters
        .route(
            "/api/Characters/:char_id/AddExperience",
            post(char_add_exp),
        )
        .route("/api/Characters/BulkLevelUp", post(char_bulk_level_up))
        .route("/api/Characters/:char_id/Awaken", post(char_awaken))
        .route(
            "/api/Characters/:char_id/BloomTalent/:stage_to",
            post(char_bloom),
        )
        .route(
            "/api/Characters/:char_id/EnhanceSenseLevel/:level_to",
            post(char_sense_up),
        )
        .route(
            "/api/Characters/:char_master_id/ReleaseSideStory",
            post(char_release_side_story),
        )
        .route(
            "/api/Characters/:char_id/SwitchCharacterDisplayAwakeningStatusAsync",
            post(char_switch_awakening),
        )
        .route("/api/Characters/SetFavorite", post(char_set_favorite))
        .route("/api/Characters/Portal/SetCharacter", post(char_set_portal))
        .route(
            "/api/Characters/:char_id/UpdateSelectionType",
            post(char_update_sel),
        )
        .route(
            "/api/Characters/UpdateSelectionType",
            post(char_update_sel_body),
        )
        .route("/api/Characters/LinkCharacter", post(char_link))
        .route(
            "/api/Characters/ReceiveLinkCharacterReward",
            post(char_link_reward),
        )
        .route(
            "/api/CharacterBases/:base_id/SetCostume/:costume_id",
            post(char_set_costume),
        )
        // Accessories
        .route("/api/Accessories/:acc_id/LevelUp/:level_to", post(acc_level_up))
        .route("/api/Accessories/:acc_id/SwitchLock", post(acc_switch_lock))
        .route("/api/Accessories/Sell", post(acc_sell))
        .route("/api/Accessories/SetFavorite", post(acc_set_favorite))
        .route(
            "/api/Accessories/IncreaseAcquirableAccessoryLimit",
            post(acc_increase_limit),
        )
        .route(
            "/api/Accessories/SetAccessoryAutoSell",
            post(acc_set_auto_sell),
        )
        // Posters
        .route("/api/Posters/:poster_id/LevelUp/:level_to", post(poster_level_up))
        .route(
            "/api/Posters/:poster_id/Breakthrough/:phase_to",
            post(poster_breakthrough),
        )
        .route(
            "/api/Posters/:poster_id/UpdateReleasedPosterStory/:ep_type",
            post(poster_release_story),
        )
        .route(
            "/api/Posters/ChangePosterAlternativeImage",
            post(poster_alt_image),
        )
        .route("/api/Posters/SetFavorite", post(poster_favorite))
        .with_state(state)
}

async fn lives_start(
    State(st): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_model(&cfg, "LiveUnit", &json!({}), Vec::new());
    };
    let payload = decode_payload(&body, "StartLivePayload").await;
    let live_master_id = payload
        .get("live_master_id")
        .and_then(|v| v.as_i64())
        .unwrap_or(0);
    let party_id = payload
        .get("party_id")
        .and_then(|v| v.as_i64())
        .unwrap_or(1);
    let use_stamina = payload
        .get("use_stamina")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let ratio = payload
        .get("stamina_consumption_ratio")
        .and_then(|v| v.as_i64())
        .unwrap_or(1)
        .max(1);

    let live_table = st.masterdata.get_table("LiveMaster").await;
    let is_long = live_table
        .iter()
        .find(|l| l.get("id").and_then(|v| v.as_i64()) == Some(live_master_id))
        .and_then(|l| l.get("is_long_version").and_then(|v| v.as_bool()))
        .unwrap_or(false);
    let base_cost = live_table
        .iter()
        .find(|l| l.get("id").and_then(|v| v.as_i64()) == Some(live_master_id))
        .and_then(|l| l.get("stamina_cost").and_then(|v| v.as_i64()))
        .unwrap_or(10);
    let stamina_cost = if use_stamina && !is_long {
        base_cost * ratio
    } else {
        0
    };

    let is_auto_play = payload
        .get("is_auto_play")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    let (unit, live_id) = build_live_unit(&st.db, &st.masterdata, uid, party_id, live_master_id)
        .await
        .unwrap_or_else(|_| (json!({}), 1));

    let audition_master_id = payload
        .get("audition_master_id")
        .and_then(|v| v.as_i64())
        .unwrap_or(0);
    let league_master_id = payload
        .get("league_master_id")
        .and_then(|v| v.as_i64())
        .unwrap_or(0);

    let _ = st.db.set_user_kv(
        uid,
        "active_live",
        &json!({
            "live_id": live_id,
            "live_master_id": live_master_id,
            "party_id": party_id,
            "stamina_cost": stamina_cost,
            "ratio": ratio,
            "is_auto_play": is_auto_play,
            "audition_master_id": audition_master_id,
            "league_master_id": league_master_id,
            "mode": if audition_master_id > 0 { "audition" } else if league_master_id > 0 { "league" } else { "normal" }
        })
        .to_string(),
    );

    let present = build_present(&st.db, uid, &[PresentSpec::All("User")]).unwrap_or_default();
    st.logs.info(
        "api",
        format!("Live Start userId={uid} liveMasterId={live_master_id} liveId={live_id}"),
    );
    resp_model(&cfg, "LiveUnit", &unit, present)
}

async fn lives_start_lesson(
    State(st): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_model(&cfg, "LiveUnit", &json!({}), Vec::new());
    };
    let payload = decode_payload(&body, "StartLessonPayload").await;
    let party_id = payload
        .get("party_id")
        .and_then(|v| v.as_i64())
        .unwrap_or(1);
    let live_master_id = payload
        .get("live_master_id")
        .and_then(|v| v.as_i64())
        .unwrap_or(0);
    let (unit, live_id) = build_live_unit(&st.db, &st.masterdata, uid, party_id, live_master_id)
        .await
        .unwrap_or_else(|_| (json!({}), 1));
    let _ = st.db.set_user_kv(
        uid,
        "active_live",
        &json!({
            "live_id": live_id,
            "live_master_id": live_master_id,
            "party_id": party_id,
            "stamina_cost": 0,
            "mode": "lesson"
        })
        .to_string(),
    );
    resp_model(&cfg, "LiveUnit", &unit, Vec::new())
}

async fn lives_start_multi(
    State(st): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_model(&cfg, "LiveUnit", &json!({}), Vec::new());
    };
    let payload = decode_payload(&body, "StartMultiLivePayload").await;
    let party_id = payload
        .get("party_id")
        .and_then(|v| v.as_i64())
        .unwrap_or(1);
    let (unit, _) = build_live_unit(&st.db, &st.masterdata, uid, party_id, 0)
        .await
        .unwrap_or_else(|_| (json!({}), 1));
    resp_model(&cfg, "LiveUnit", &unit, Vec::new())
}

async fn lives_start_course(
    State(st): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_model(&cfg, "LiveUnit", &json!({}), Vec::new());
    };
    let payload = decode_payload(&body, "StartMusicCourseLivePayload").await;
    let party_id = payload
        .get("party_id")
        .and_then(|v| v.as_i64())
        .unwrap_or(1);
    let (unit, _) = build_live_unit(&st.db, &st.masterdata, uid, party_id, 0)
        .await
        .unwrap_or_else(|_| (json!({}), 1));
    resp_model(&cfg, "LiveUnit", &unit, Vec::new())
}

async fn lives_finish(
    State(st): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_model(&cfg, "FinishLiveResult", &json!({}), Vec::new());
    };
    let payload = decode_payload(&body, "FinishLivePayload").await;
    if !verify_score_blocks(&payload) {
        return common_response(
            &cfg.feature_maintenance_flags,
            to_wire_model("FinishLiveResult", &json!({}), Schema::get()),
            vec![fault_wire("InvalidScoreBlockHash", "")],
            Vec::new(),
            Vec::new(),
            Vec::new(),
        );
    }

    let active_json: JsonValue = st
        .db
        .get_user_kv(uid, "active_live")
        .ok()
        .flatten()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_else(|| json!({}));
    let live_master_id = active_json
        .get("live_master_id")
        .and_then(|v| v.as_i64())
        .unwrap_or(0);
    let stamina_cost = active_json
        .get("stamina_cost")
        .and_then(|v| v.as_i64())
        .unwrap_or(0);

    let is_auto_play = active_json
        .get("is_auto_play")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let stamina_before = st
        .db
        .get_user_object(uid, "User", uid)
        .ok()
        .flatten()
        .and_then(|u| u.get("currentStamina").and_then(|v| v.as_i64()))
        .unwrap_or(0);

    if stamina_cost > 0 {
        let _ = adjust_stamina(&st.db, &st.masterdata, &cfg, uid, -stamina_cost, false).await;
    }

    let (computed_score, computed_cleared, max_combo) = play_totals(&payload);
    let base_blocks = payload
        .get("base_score_blocks")
        .and_then(|v| v.as_array())
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let score = if !base_blocks.is_empty() || computed_score > 0 {
        computed_score
    } else {
        payload.get("score").and_then(|v| v.as_i64()).unwrap_or(0)
    };
    let is_cleared = if !base_blocks.is_empty() {
        computed_cleared
    } else {
        payload
            .get("is_cleared")
            .and_then(|v| v.as_bool())
            .unwrap_or(true)
    };
    let this_rate = achievement_rate(base_blocks);
    let new_lamp = clear_lamp(is_cleared, base_blocks);

    let score_counts = !is_auto_play;
    let rating_counts = is_cleared && !is_auto_play;

    let live_master = st.masterdata.get_table("LiveMaster").await;
    let music_master = st.masterdata.get_table("MusicMaster").await;
    let existing_lives = st.db.get_user_objects(uid, "Live").unwrap_or_default();
    let total_before = total_of_live_rates(
        existing_lives
            .iter()
            .filter_map(|r| r.get("notationRate").and_then(|v| v.as_f64())),
    );

    let existing = if live_master_id > 0 {
        existing_lives
            .iter()
            .find(|l| l.get("liveMasterId").and_then(|v| v.as_i64()) == Some(live_master_id))
            .cloned()
    } else {
        None
    };

    let before_lamp = existing
        .as_ref()
        .and_then(|r| r.get("clearLamp").and_then(|v| v.as_i64()))
        .unwrap_or(0);
    let prev_rate = existing
        .as_ref()
        .and_then(|r| r.get("achievementRate").and_then(|v| v.as_f64()))
        .unwrap_or(0.0);
    let prev_times = existing
        .as_ref()
        .and_then(|r| r.get("timesCompleted").and_then(|v| v.as_i64()))
        .unwrap_or(0);
    let prev_notation_rate = existing
        .as_ref()
        .and_then(|r| r.get("notationRate").and_then(|v| v.as_f64()))
        .unwrap_or(0.0);
    let existing_status = existing
        .as_ref()
        .and_then(|r| r.get("status").and_then(|v| v.as_i64()))
        .unwrap_or(0);

    let is_high_score = score_counts && this_rate > prev_rate;
    let best_lamp = if rating_counts {
        before_lamp.max(new_lamp)
    } else {
        before_lamp
    };
    let best_rate = if score_counts {
        prev_rate.max(this_rate)
    } else {
        prev_rate
    };
    let best_grade = rate_grade(best_rate);
    let effective_rate = if rating_counts { this_rate } else { prev_rate };
    let notation_rate = if rating_counts {
        chart_live_rate(&live_master, &music_master, live_master_id, best_rate).unwrap_or(0.0)
    } else {
        prev_notation_rate
    };

    let mut updated_live_id = None;
    if live_master_id > 0 && (existing.is_some() || score_counts) {
        if let Some(mut row) = existing.clone() {
            let rid = row.get("id").and_then(|v| v.as_i64()).unwrap_or(1);
            let m = row.as_object_mut().unwrap();
            m.insert("timesCompleted".to_string(), json!(prev_times + 1));
            m.insert("clearLamp".to_string(), json!(best_lamp));
            m.insert("achievementRate".to_string(), json!(best_rate));
            m.insert("notationRate".to_string(), json!(notation_rate));
            m.insert("rateGrade".to_string(), json!(best_grade));
            m.insert("status".to_string(), json!(existing_status));
            let _ = st.db.upsert_user_object(uid, "Live", rid, &row);
            updated_live_id = Some(rid);
        } else {
            let rid = st.db.next_user_object_id(uid, "Live").unwrap_or(1);
            let row = json!({
                "id": rid,
                "liveMasterId": live_master_id,
                "timesCompleted": prev_times + 1,
                "achievementRate": best_rate,
                "notationRate": notation_rate,
                "clearLamp": best_lamp,
                "status": existing_status,
                "rateGrade": best_grade
            });
            let _ = st.db.upsert_user_object(uid, "Live", rid, &row);
            updated_live_id = Some(rid);
        }
        let _ = max_combo;
    }

    let total_after = total_of_live_rates(
        existing_lives
            .iter()
            .filter(|r| r.get("liveMasterId").and_then(|v| v.as_i64()) != Some(live_master_id))
            .filter_map(|r| r.get("notationRate").and_then(|v| v.as_f64()))
            .chain(
                (live_master_id > 0 && (existing.is_some() || score_counts))
                    .then_some(notation_rate),
            ),
    );
    let mut profile_dirty = false;
    if (total_after - total_before).abs() > 1e-9 {
        if let Ok(Some(mut prof)) = st.db.get_user_object(uid, "UserProfile", uid) {
            if let Some(m) = prof.as_object_mut() {
                m.insert("playerRate".to_string(), json!(total_after));
            }
            let _ = st.db.upsert_user_object(uid, "UserProfile", uid, &prof);
            profile_dirty = true;
        }
    }

    let (lr_best, lr_this) = chart_live_rate_result(
        &live_master,
        &music_master,
        live_master_id,
        effective_rate,
        prev_rate,
    );

    let mut sp_rate_update_result = JsonValue::Null;
    let mut updated_sp_id = None;
    if rating_counts {
        if let Some(this_points) = olivier_sp_rate_points(
            &live_master,
            live_master_id,
            this_rate,
            new_lamp,
            non_perfect_star_count(base_blocks),
        ) {
            let sp_rows = st.db.get_user_objects(uid, "SpRate").unwrap_or_default();
            let existing_sp = sp_rows
                .iter()
                .find(|r| r.get("liveMasterId").and_then(|v| v.as_i64()) == Some(live_master_id))
                .cloned();
            let before_best = existing_sp
                .as_ref()
                .and_then(|r| r.get("point").and_then(|v| v.as_i64()))
                .unwrap_or(0);
            let before_total: i64 = sp_rows
                .iter()
                .filter_map(|r| r.get("point").and_then(|v| v.as_i64()))
                .sum();
            let new_best = before_best.max(this_points);
            let after_total = before_total - before_best + new_best;
            let sp_id = if let Some(mut row) = existing_sp {
                let sid = row.get("id").and_then(|v| v.as_i64()).unwrap_or(1);
                if new_best != before_best {
                    if let Some(m) = row.as_object_mut() {
                        m.insert("point".to_string(), json!(new_best));
                    }
                    let _ = st.db.upsert_user_object(uid, "SpRate", sid, &row);
                }
                sid
            } else {
                let sid = st.db.next_user_object_id(uid, "SpRate").unwrap_or(1);
                let row = json!({
                    "id": sid,
                    "userId": uid,
                    "liveMasterId": live_master_id,
                    "point": new_best
                });
                let _ = st.db.upsert_user_object(uid, "SpRate", sid, &row);
                sid
            };
            updated_sp_id = Some(sp_id);
            if let Ok(Some(mut prof)) = st.db.get_user_object(uid, "UserProfile", uid) {
                if let Some(m) = prof.as_object_mut() {
                    m.insert("totalSpCount".to_string(), json!(after_total));
                }
                let _ = st.db.upsert_user_object(uid, "UserProfile", uid, &prof);
                profile_dirty = true;
            }
            sp_rate_update_result = json!({
                "best_ever": before_best,
                "this_time": this_points,
                "best_ever_total": before_total,
                "this_time_total": after_total
            });
        }
    }

    let rank_xp = ((stamina_cost.max(5) as f64) * cfg.constants.rank_xp_per_stamina).round() as i64;
    let (before_rank, after_rank, before_pts, after_pts) =
        grant_rank_xp(&st.db, &st.masterdata, &cfg, uid, rank_xp)
            .await
            .unwrap_or((1, 1, 0, 0));

    // Basic live clear drops (Coin + EXP item)
    let _ = grant_things(
        &st.db,
        &st.masterdata,
        uid,
        &[(12, 0, 500), (1, 10001, 2)],
    )
    .await;

    let music_master_id = live_master
        .iter()
        .find(|r| r.get("id").and_then(|v| v.as_i64()) == Some(live_master_id))
        .and_then(|lm| lm.get("music_master_id").and_then(|v| v.as_i64()))
        .unwrap_or_else(|| live_master_id / 10);
    let event_updates =
        process_live_custom_events(&st.db, uid, music_master_id, score, stamina_cost)
            .unwrap_or_default();

    // Advance Mission counters on live clear
    let mut mission_dirty = false;
    if is_cleared {
        let mut missions = st.db.get_user_objects(uid, "Mission").unwrap_or_default();
        for m in &mut missions {
            let cleared = m.get("isCleared").and_then(|v| v.as_bool()).unwrap_or(false);
            let received = m.get("isRewardReceived").and_then(|v| v.as_bool()).unwrap_or(false);
            if !cleared && !received {
                let cnt = m.get("missionCurrentCount").and_then(|v| v.as_i64()).unwrap_or(0) + 1;
                let rid = m.get("id").and_then(|v| v.as_i64()).unwrap_or(1);
                if let Some(obj) = m.as_object_mut() {
                    obj.insert("missionCurrentCount".to_string(), json!(cnt));
                    if cnt >= 1 {
                        obj.insert("isCleared".to_string(), json!(true));
                    }
                }
                let _ = st.db.upsert_user_object(uid, "Mission", rid, m);
                mission_dirty = true;
            }
        }
    }

    // Save AuditionClearParty & AuditionClear if this was an Audition live
    let audition_id = active_json
        .get("audition_master_id")
        .and_then(|v| v.as_i64())
        .unwrap_or(0);
    let mut audition_dirty = false;
    if audition_id > 0 && is_cleared {
        let party_id = active_json.get("party_id").and_then(|v| v.as_i64()).unwrap_or(1);
        let party_slots = st.db.get_user_objects(uid, "PartySlot").unwrap_or_default();
        let chars = st.db.get_user_objects(uid, "Character").unwrap_or_default();
        let posters = st.db.get_user_objects(uid, "Poster").unwrap_or_default();
        let accs = st.db.get_user_objects(uid, "Accessory").unwrap_or_default();
        let prof = st.db.get_user_object(uid, "UserProfile", uid).ok().flatten();
        let usr = st.db.get_user_object(uid, "User", uid).ok().flatten();
        let leader_pos = st
            .db
            .get_user_object(uid, "Party", party_id)
            .ok()
            .flatten()
            .and_then(|p| p.get("leaderPosition").and_then(|v| v.as_i64()))
            .unwrap_or(1);

        let mut clear_slots = Vec::new();
        for s in party_slots.iter().filter(|s| {
            s.get("partyId")
                .or_else(|| s.get("uPartyId"))
                .and_then(|v| v.as_i64())
                == Some(party_id)
        }) {
            let pos = s.get("position").and_then(|v| v.as_i64()).unwrap_or(0);
            let cid = s.get("characterId").and_then(|v| v.as_i64()).unwrap_or(0);
            let pid = s.get("posterId").and_then(|v| v.as_i64()).unwrap_or(0);
            let aid = s.get("accessoryId").and_then(|v| v.as_i64()).unwrap_or(0);
            let ch = chars.iter().find(|c| c.get("id").and_then(|v| v.as_i64()) == Some(cid));
            let po = posters.iter().find(|p| p.get("id").and_then(|v| v.as_i64()) == Some(pid));
            let ac = accs.iter().find(|a| a.get("id").and_then(|v| v.as_i64()) == Some(aid));
            clear_slots.push(json!({
                "position": pos,
                "character_master_id": ch.and_then(|c| c.get("characterMasterId").and_then(|v| v.as_i64())).unwrap_or(0),
                "character_level": ch.and_then(|c| c.get("level").and_then(|v| v.as_i64())).unwrap_or(1),
                "character_talent_stage": ch.and_then(|c| c.get("talentStage").and_then(|v| v.as_i64())).unwrap_or(0),
                "character_awakening_phase": ch.and_then(|c| c.get("awakeningPhase").and_then(|v| v.as_i64())).unwrap_or(0),
                "poster_master_id": po.and_then(|p| p.get("posterMasterId").and_then(|v| v.as_i64())).unwrap_or(0),
                "poster_level": po.and_then(|p| p.get("level").and_then(|v| v.as_i64())).unwrap_or(1),
                "poster_breakthrough_phase": po.and_then(|p| p.get("breakthroughPhase").and_then(|v| v.as_i64())).unwrap_or(0),
                "accessory_master_id": ac.and_then(|a| a.get("accessoryMasterId").and_then(|v| v.as_i64())).unwrap_or(0),
                "accessory_level": ac.and_then(|a| a.get("level").and_then(|v| v.as_i64())).unwrap_or(1),
                "star_rank": 0,
                "talent_stage": ch.and_then(|c| c.get("talentStage").and_then(|v| v.as_i64())).unwrap_or(0),
                "awakening_phase": ch.and_then(|c| c.get("awakeningPhase").and_then(|v| v.as_i64())).unwrap_or(0),
                "current_status": { "vocal": 1000, "expression": 1000, "concentration": 1000 },
                "character_display_awakening_status": ch.and_then(|c| c.get("displayAwakeningStatus").and_then(|v| v.as_bool())).unwrap_or(false)
            }));
        }
        let party_snapshot = json!({
            "id_": uid,
            "score": score,
            "difficulty": live_master
                .iter()
                .find(|r| r.get("id").and_then(|v| v.as_i64()) == Some(live_master_id))
                .and_then(|l| l.get("difficulty").and_then(|v| v.as_i64()))
                .unwrap_or(1),
            "slots": clear_slots,
            "user_name": prof.as_ref().and_then(|p| p.get("name").and_then(|v| v.as_str())).unwrap_or("Actor"),
            "rate_grade": rate_grade(this_rate),
            "player_rank": usr.as_ref().and_then(|u| u.get("playerRank").and_then(|v| v.as_i64())).unwrap_or(1).to_string(),
            "leader_position": leader_pos
        });
        let now = now_micros();
        let _ = st.db.upsert_audition_clear_party(
            audition_id,
            uid,
            score,
            &serde_json::to_string(&party_snapshot).unwrap_or_else(|_| "{}".to_string()),
            now,
        );
        let _ = st.db.upsert_user_object(
            uid,
            "AuditionClear",
            audition_id,
            &json!({
                "id": audition_id,
                "auditionMasterId": audition_id,
                "clearPhase": 1,
                "auditionClearPartyId": uid,
                "skipClearPhase": 0
            }),
        );
        audition_dirty = true;
    }

    // Save LeagueScore if this was a League live
    let league_id = active_json
        .get("league_master_id")
        .and_then(|v| v.as_i64())
        .unwrap_or(0);
    if league_id > 0 && is_cleared {
        let now = now_micros();
        let _ = st.db.upsert_league_score(&crate::db::LeagueScoreRecord {
            season_id: league_id,
            user_id: uid,
            music_master_id,
            score,
            league_class: 1,
            party_json: "[]".to_string(),
            updated_at: now,
        });
    }

    let _ = st.db.delete_user_kv(uid, "active_live");

    let mut specs = vec![
        PresentSpec::All("User"),
        PresentSpec::All("Currency"),
        PresentSpec::All("Item"),
    ];
    if profile_dirty {
        specs.push(PresentSpec::All("UserProfile"));
    }
    if mission_dirty {
        specs.push(PresentSpec::All("Mission"));
    }
    if audition_dirty {
        specs.push(PresentSpec::All("AuditionClear"));
    }
    if !event_updates.is_empty() {
        specs.push(PresentSpec::All("Event"));
        if event_updates.iter().any(|(_, _, sent)| *sent > 0) {
            specs.push(PresentSpec::All("Inbox"));
        }
    }
    if let Some(lid) = updated_live_id {
        specs.push(PresentSpec::Ids("Live", vec![lid]));
    }
    if let Some(sid) = updated_sp_id {
        specs.push(PresentSpec::Ids("SpRate", vec![sid]));
    }
    let present = build_present(&st.db, uid, &specs).unwrap_or_default();

    let result_lamp = if score_counts { new_lamp } else { before_lamp };
    let display_rate = if score_counts { this_rate } else { prev_rate };
    let round4 = |x: f64| (x * 10_000.0).round() / 10_000.0;
    let result = json!({
        "clear_lamp": result_lamp,
        "before_clear_lamp": before_lamp,
        "rate_grade": rate_grade(display_rate),
        "is_high_score": is_high_score,
        "achievement_rate_average": 0.0,
        "rate_result": {
            "achievement_rate_result": {
                "best_ever": round4(prev_rate),
                "this_time": round4(display_rate)
            },
            "live_rate_result": {
                "best_ever": lr_best,
                "this_time": lr_this
            },
            "total_rate_before": total_before,
            "total_rate_after": total_after
        },
        "sp_rate_update_result": sp_rate_update_result,
        "player_rank_point_result": {
            "rank_before": before_rank,
            "rank_after": after_rank,
            "rank_point_before": before_pts,
            "rank_point_after": after_pts,
            "rank_point_acquired": rank_xp,
            "stamina_before": stamina_before
        },
        "live_drop_things": [],
        "league_rewards": [],
        "audition_rewards": [],
        "story_event_rewards": [],
        "accessory_auto_sell_convert_things": []
    });
    st.logs.info(
        "api",
        format!(
            "Live Finish userId={uid} liveMasterId={live_master_id} score={score} rate={this_rate:.2}% lamp={result_lamp} cleared={is_cleared}"
        ),
    );
    resp_model(&cfg, "FinishLiveResult", &result, present)
}

async fn lives_retire(State(st): State<AppState>, headers: HeaderMap) -> Response {
    let cfg = st.config.read().await.clone();
    if let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) {
        let _ = st.db.delete_user_kv(uid, "active_live");
    }
    resp_bool(&cfg, true, Vec::new())
}

async fn lives_edit_bookmark(
    State(st): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_bool(&cfg, false, Vec::new());
    };
    let payload = decode_payload(&body, "EditBookmarkPayload").await;
    let music_id = payload
        .get("music_master_id")
        .and_then(|v| v.as_i64())
        .unwrap_or(0);
    let bookmark_flag = payload
        .get("bookmark_flag")
        .or_else(|| payload.get("music_bookmark_flag"))
        .and_then(|v| v.as_i64())
        .unwrap_or_else(|| {
            if payload
                .get("is_bookmark")
                .and_then(|v| v.as_bool())
                .unwrap_or(true)
            {
                1
            } else {
                0
            }
        });
    let bookmarks = st.db.get_user_objects(uid, "MusicBookmark").unwrap_or_default();
    let existing = bookmarks.into_iter().find(|b| {
        b.get("musicMasterId")
            .or_else(|| b.get("music_master_id"))
            .and_then(|v| v.as_i64())
            == Some(music_id)
    });
    if bookmark_flag > 0 && music_id > 0 {
        if let Some(mut row) = existing {
            let rid = row.get("id").and_then(|v| v.as_i64()).unwrap_or(1);
            if let Some(m) = row.as_object_mut() {
                m.insert("musicBookmarkFlag".to_string(), json!(bookmark_flag));
            }
            let _ = st.db.upsert_user_object(uid, "MusicBookmark", rid, &row);
        } else {
            let rid = st.db.next_user_object_id(uid, "MusicBookmark").unwrap_or(1);
            let _ = st.db.upsert_user_object(
                uid,
                "MusicBookmark",
                rid,
                &json!({
                    "id": rid,
                    "userId": uid,
                    "musicMasterId": music_id,
                    "musicBookmarkFlag": bookmark_flag
                }),
            );
        }
    } else if let Some(row) = existing {
        if let Some(rid) = row.get("id").and_then(|v| v.as_i64()) {
            let _ = st.db.delete_user_object(uid, "MusicBookmark", rid);
        }
    }
    let present = build_present(&st.db, uid, &[PresentSpec::All("MusicBookmark")]).unwrap_or_default();
    resp_bool(&cfg, true, present)
}

async fn lives_calc_timing(
    State(st): State<AppState>,
    body: Bytes,
) -> Response {
    let cfg = st.config.read().await;
    let _payload = decode_payload(&body, "CalculateTimeEventPayload").await;
    resp_model(
        &cfg,
        "LiveTimeEvent",
        &json!({ "timings": [], "cool_times": [] }),
        Vec::new(),
    )
}

async fn lives_calc_lesson_timing(
    State(st): State<AppState>,
    body: Bytes,
) -> Response {
    let cfg = st.config.read().await;
    let _payload = decode_payload(&body, "CalculateLessonTimeEventPayload").await;
    resp_model(
        &cfg,
        "LiveTimeEvent",
        &json!({ "timings": [], "cool_times": [] }),
        Vec::new(),
    )
}

async fn lives_update_clear_lamp(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(multi_live_id): Path<i64>,
) -> Response {
    let cfg = st.config.read().await.clone();
    let uid = current_user_id(&headers, &cfg.jwt_secret).unwrap_or(0);
    let lamp = if uid > 0 {
        st.db
            .get_user_objects(uid, "Live")
            .unwrap_or_default()
            .into_iter()
            .find(|l| l.get("liveMasterId").and_then(|v| v.as_i64()) == Some(multi_live_id))
            .and_then(|l| l.get("clearLamp").and_then(|v| v.as_i64()))
            .unwrap_or(1)
    } else {
        1
    };
    resp_model(&cfg, "UpdateClearLampResult", &json!({ "clear_lamp": lamp }), Vec::new())
}

async fn lives_receive_team_challenge(
    State(st): State<AppState>,
    headers: HeaderMap,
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
    let (rec, _) = grant_things(&st.db, &st.masterdata, uid, &[(12, 0, 1000), (1, 10001, 2)])
        .await
        .unwrap_or_default();
    let present = build_present(
        &st.db,
        uid,
        &[PresentSpec::All("Currency"), PresentSpec::All("Item")],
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

async fn lives_matching_ghost(State(st): State<AppState>, headers: HeaderMap) -> Response {
    let cfg = st.config.read().await.clone();
    let uid = current_user_id(&headers, &cfg.jwt_secret).unwrap_or(1);
    let accounts = st.db.list_accounts().unwrap_or_default();
    let target_uid = accounts
        .iter()
        .find(|a| a.user_id != uid)
        .map(|a| a.user_id)
        .unwrap_or(uid);
    let prof = st.db.get_user_object(target_uid, "UserProfile", target_uid).ok().flatten();
    let hash_uid = st
        .db
        .get_hash_id_for_user(target_uid)
        .ok()
        .flatten()
        .unwrap_or_else(|| crate::server::helpers::user_hash::hash_id(target_uid));
    let ghost_profile = json!({
        "user_id": hash_uid,
        "user_name": prof.as_ref().and_then(|p| p.get("name").and_then(|v| v.as_str())).unwrap_or("Ghost Actor"),
        "trophy_master_id1": prof.as_ref().and_then(|p| p.get("mTrophyId1")).cloned().unwrap_or(JsonValue::Null),
        "trophy_master_id2": prof.as_ref().and_then(|p| p.get("mTrophyId2")).cloned().unwrap_or(JsonValue::Null),
        "trophy_master_id3": prof.as_ref().and_then(|p| p.get("mTrophyId3")).cloned().unwrap_or(JsonValue::Null),
        "main_m_character_id": prof.as_ref().and_then(|p| p.get("mainCharacterMasterId").and_then(|v| v.as_i64())).unwrap_or(110010),
        "main_character_level": 1,
        "character_display_awakening_status": false,
        "icon_frame_master_id": 0,
        "name_color_master_id": 1,
        "name_base_color_master_id": 1,
        "nameplate_master_id": JsonValue::Null,
        "nameplate_detail_master_id": JsonValue::Null
    });
    resp_model(
        &cfg,
        "MatchingGhostLiveResult",
        &json!({
            "ghost_live_master_id": 1,
            "ghost_user_profile": ghost_profile,
            "ghost_live_info": { "leader_position": 1, "party_slot": [] }
        }),
        Vec::new(),
    )
}

async fn lives_select_course_random(
    State(st): State<AppState>,
    body: Bytes,
) -> Response {
    let cfg = st.config.read().await.clone();
    let _payload = decode_payload(&body, "SelectMusicCourseRandomMusicPayload").await;
    let lives = st.masterdata.get_table("LiveMaster").await;
    let mut ids: Vec<i64> = lives
        .iter()
        .filter_map(|l| l.get("id").and_then(|v| v.as_i64()))
        .filter(|&id| id > 0)
        .collect();
    {
        let mut rng = rand::thread_rng();
        ids.shuffle(&mut rng);
    }
    let details: Vec<JsonValue> = ids
        .into_iter()
        .take(3)
        .enumerate()
        .map(|(idx, lid)| json!({ "set_list_number": (idx + 1) as i64, "live_master_id": lid }))
        .collect();
    resp_model(
        &cfg,
        "MusicCourseRandomSelectResult",
        &json!({ "details": details }),
        Vec::new(),
    )
}

async fn lives_course_ranking(
    State(st): State<AppState>,
    Path(_course_id): Path<i64>,
) -> Response {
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

async fn lives_multi_info(
    State(st): State<AppState>,
    Path(_id): Path<i64>,
) -> Response {
    let cfg = st.config.read().await;
    resp_model(&cfg, "MultiLiveInformation", &json!({}), Vec::new())
}

// ---- Lessons ----

#[derive(Deserialize, Default)]
#[allow(non_snake_case)]
struct TripleCastQuery {
    partyOrder: Option<i64>,
    newName: Option<String>,
    tripleCastGroupOrder: Option<i64>,
    leaderPosition: Option<i64>,
}

async fn lessons_root_stub(State(st): State<AppState>) -> Response {
    let cfg = st.config.read().await;
    resp_bool(&cfg, true, Vec::new())
}

async fn lessons_create_party(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(base_id): Path<i64>,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_bool(&cfg, false, Vec::new());
    };
    let existing = st.db.get_user_objects(uid, "CharacterLesson").unwrap_or_default();
    if !existing
        .iter()
        .any(|x| x.get("characterBaseMasterId").and_then(|v| v.as_i64()) == Some(base_id))
    {
        let _ = st.db.upsert_user_object(
            uid,
            "CharacterLesson",
            base_id,
            &json!({
                "id": base_id,
                "characterBaseMasterId": base_id,
                "setCharacters": [],
                "bestScore": 0,
                "leaderPosition": 1,
                "rewardReceivedHighScore": 0
            }),
        );
    }
    let present = build_present(&st.db, uid, &[PresentSpec::All("CharacterLesson")]).unwrap_or_default();
    resp_bool(&cfg, true, present)
}

async fn lessons_set_party(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(base_id): Path<i64>,
    body: Bytes,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_bool(&cfg, false, Vec::new());
    };
    let payload = decode_payload(&body, "SetLessonPartyPayload").await;
    let slots = payload
        .get("slots")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .map(|s| {
                    json!({
                        "position": s.get("order").and_then(|v| v.as_i64()).unwrap_or(1),
                        "set_character_id": s.get("character_id").and_then(|v| v.as_i64()).unwrap_or(0)
                    })
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let mut lesson = st
        .db
        .get_user_object(uid, "CharacterLesson", base_id)
        .ok()
        .flatten()
        .unwrap_or_else(|| {
            json!({
                "id": base_id,
                "characterBaseMasterId": base_id,
                "setCharacters": [],
                "bestScore": 0,
                "leaderPosition": 1,
                "rewardReceivedHighScore": 0
            })
        });
    lesson
        .as_object_mut()
        .unwrap()
        .insert("setCharacters".to_string(), json!(slots));
    let _ = st.db.upsert_user_object(uid, "CharacterLesson", base_id, &lesson);
    let present = build_present(&st.db, uid, &[PresentSpec::All("CharacterLesson")]).unwrap_or_default();
    resp_bool(&cfg, true, present)
}

async fn lessons_set_party_leader(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path((base_id, pos)): Path<(i64, i64)>,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_bool(&cfg, false, Vec::new());
    };
    if let Ok(Some(mut lesson)) = st.db.get_user_object(uid, "CharacterLesson", base_id) {
        lesson
            .as_object_mut()
            .unwrap()
            .insert("leaderPosition".to_string(), json!(pos));
        let _ = st.db.upsert_user_object(uid, "CharacterLesson", base_id, &lesson);
    }
    let present = build_present(&st.db, uid, &[PresentSpec::All("CharacterLesson")]).unwrap_or_default();
    resp_bool(&cfg, true, present)
}

async fn lessons_start(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path((base_id, live_id)): Path<(i64, i64)>,
    body: Bytes,
) -> Response {
    let cfg = st.config.read().await.clone();
    if let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) {
        let _payload = decode_payload(&body, "StartLessonPayload").await;
        let _ = st.db.set_user_kv(
            uid,
            "active_lesson",
            &json!({ "base_id": base_id, "live_master_id": live_id }).to_string(),
        );
    }
    resp_bool(&cfg, true, Vec::new())
}

async fn lessons_finish(
    State(st): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_bool(&cfg, false, Vec::new());
    };
    let payload = decode_payload(&body, "FinishLessonPayload").await;
    let score = payload.get("score").and_then(|v| v.as_i64()).unwrap_or(0);
    let active: JsonValue = st
        .db
        .get_user_kv(uid, "active_lesson")
        .ok()
        .flatten()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_else(|| json!({}));
    let base_id = active.get("base_id").and_then(|v| v.as_i64()).unwrap_or(1);

    if let Ok(Some(mut lesson)) = st.db.get_user_object(uid, "CharacterLesson", base_id) {
        let prev = lesson.get("bestScore").and_then(|v| v.as_i64()).unwrap_or(0);
        if score > prev {
            lesson
                .as_object_mut()
                .unwrap()
                .insert("bestScore".to_string(), json!(score));
            let _ = st.db.upsert_user_object(uid, "CharacterLesson", base_id, &lesson);
        }
    }
    let bases = st.db.get_user_objects(uid, "CharacterBase").unwrap_or_default();
    if let Some(mut b) = bases
        .into_iter()
        .find(|x| x.get("characterBaseMasterId").and_then(|v| v.as_i64()) == Some(base_id))
    {
        let rid = b.get("id").and_then(|v| v.as_i64()).unwrap_or(1);
        let pts = b.get("totalStarPoint").and_then(|v| v.as_i64()).unwrap_or(0)
            + cfg.constants.lesson_star_points;
        b.as_object_mut()
            .unwrap()
            .insert("totalStarPoint".to_string(), json!(pts));
        let _ = st.db.upsert_user_object(uid, "CharacterBase", rid, &b);
    }
    let _ = grant_rank_xp(&st.db, &st.masterdata, &cfg, uid, cfg.constants.lesson_rank_xp).await;
    if let Some(mut dl) = st.db.get_user_objects(uid, "DailyLimit").unwrap_or_default().into_iter().next() {
        let rid = dl.get("id").and_then(|v| v.as_i64()).unwrap_or(1);
        let times = dl.get("dailyLessonTimes").and_then(|v| v.as_i64()).unwrap_or(0) + 1;
        dl.as_object_mut()
            .unwrap()
            .insert("dailyLessonTimes".to_string(), json!(times));
        let _ = st.db.upsert_user_object(uid, "DailyLimit", rid, &dl);
    }
    let _ = st.db.delete_user_kv(uid, "active_lesson");
    let present = build_present(
        &st.db,
        uid,
        &[
            PresentSpec::All("CharacterLesson"),
            PresentSpec::All("CharacterBase"),
            PresentSpec::All("User"),
            PresentSpec::All("DailyLimit"),
        ],
    )
    .unwrap_or_default();
    resp_bool(&cfg, true, present)
}

// ---- Parties ----

async fn party_change_name(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(party_id): Path<i64>,
    body: Bytes,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_bool(&cfg, false, Vec::new());
    };
    let payload = decode_payload(&body, "ChangeNamePayload").await;
    let raw_name = payload.get("name").and_then(|v| v.as_str()).unwrap_or("");
    let Ok(name) = check_sensitive_text(&st, raw_name) else {
        let present = build_present(&st.db, uid, &[PresentSpec::Ids("Party", vec![party_id])]).unwrap_or_default();
        return resp_bool(&cfg, false, present);
    };
    if let Ok(Some(mut p)) = st.db.get_user_object(uid, "Party", party_id) {
        p.as_object_mut()
            .unwrap()
            .insert("name".to_string(), json!(name));
        let _ = st.db.upsert_user_object(uid, "Party", party_id, &p);
    }
    let present = build_present(&st.db, uid, &[PresentSpec::Ids("Party", vec![party_id])]).unwrap_or_default();
    resp_bool(&cfg, true, present)
}

async fn party_copy(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path((_src, _dest)): Path<(i64, i64)>,
) -> Response {
    let cfg = st.config.read().await.clone();
    let uid = current_user_id(&headers, &cfg.jwt_secret).unwrap_or(0);
    let present = build_present(
        &st.db,
        uid,
        &[PresentSpec::All("Party"), PresentSpec::All("PartySlot")],
    )
    .unwrap_or_default();
    resp_bool(&cfg, true, present)
}

async fn party_edit(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(party_id): Path<i64>,
    body: Bytes,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_bool(&cfg, false, Vec::new());
    };
    let payload = decode_payload(&body, "EditPartyPayload").await;
    if let Some(slots_arr) = payload
        .get("party_slots")
        .or_else(|| payload.get("slots"))
        .and_then(|v| v.as_array())
    {
        let existing_slots = st.db.get_user_objects(uid, "PartySlot").unwrap_or_default();
        for s_in in slots_arr {
            let slot_id = s_in.get("u_party_slot_id").and_then(|v| v.as_i64());
            let pos = s_in.get("position").and_then(|v| v.as_i64()).unwrap_or(0);
            if let Some(mut old) = existing_slots
                .iter()
                .find(|x| {
                    if let Some(sid) = slot_id {
                        x.get("id").and_then(|v| v.as_i64()) == Some(sid)
                    } else {
                        x.get("partyId")
                            .or_else(|| x.get("uPartyId"))
                            .and_then(|v| v.as_i64())
                            == Some(party_id)
                            && x.get("position").and_then(|v| v.as_i64()) == Some(pos)
                    }
                })
                .cloned()
            {
                let rid = old.get("id").and_then(|v| v.as_i64()).unwrap_or(1);
                if let Some(m) = old.as_object_mut() {
                    if let Some(cid) = s_in.get("u_character_id") {
                        m.insert("characterId".to_string(), cid.clone());
                    }
                    if let Some(pid) = s_in.get("u_poster_id") {
                        m.insert("posterId".to_string(), pid.clone());
                    }
                    if let Some(aid) = s_in.get("u_accessory_id") {
                        m.insert("accessoryId".to_string(), aid.clone());
                    }
                    if let Some(flags) = s_in.get("bonus_ability_enable_flags") {
                        m.insert("bonusAbilityEnableFlags".to_string(), flags.clone());
                    }
                }
                let _ = st.db.upsert_user_object(uid, "PartySlot", rid, &old);
            }
        }
    }
    if let Some(leader_pos) = payload.get("leader_position").and_then(|v| v.as_i64()) {
        if let Ok(Some(mut p)) = st.db.get_user_object(uid, "Party", party_id) {
            p.as_object_mut()
                .unwrap()
                .insert("leaderPosition".to_string(), json!(leader_pos));
            let _ = st.db.upsert_user_object(uid, "Party", party_id, &p);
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

async fn party_edit_position(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(party_id): Path<i64>,
    body: Bytes,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_bool(&cfg, false, Vec::new());
    };
    let _payload = decode_payload(&body, "EditPositionPayload").await;
    let present = build_present(
        &st.db,
        uid,
        &[PresentSpec::Ids("Party", vec![party_id]), PresentSpec::All("PartySlot")],
    )
    .unwrap_or_default();
    resp_bool(&cfg, true, present)
}

async fn party_set_leader(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path((party_id, pos)): Path<(i64, i64)>,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_bool(&cfg, false, Vec::new());
    };
    if let Ok(Some(mut p)) = st.db.get_user_object(uid, "Party", party_id) {
        p.as_object_mut()
            .unwrap()
            .insert("leaderPosition".to_string(), json!(pos));
        let _ = st.db.upsert_user_object(uid, "Party", party_id, &p);
    }
    let present = build_present(&st.db, uid, &[PresentSpec::Ids("Party", vec![party_id])]).unwrap_or_default();
    resp_bool(&cfg, true, present)
}

async fn party_set_multi(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(party_id): Path<i64>,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_bool(&cfg, false, Vec::new());
    };
    if let Ok(Some(mut pref)) = st.db.get_user_object(uid, "UserPreference", uid) {
        pref.as_object_mut()
            .unwrap()
            .insert("multiPartyId".to_string(), json!(party_id));
        let _ = st.db.upsert_user_object(uid, "UserPreference", uid, &pref);
    }
    let present = build_present(&st.db, uid, &[PresentSpec::All("UserPreference")]).unwrap_or_default();
    resp_bool(&cfg, true, present)
}

fn ensure_tc_party(db: &Db, uid: i64, order: i64) -> JsonValue {
    let list = db.get_user_objects(uid, "TripleCastParty").unwrap_or_default();
    if let Some(p) = list
        .into_iter()
        .find(|x| x.get("order").and_then(|v| v.as_i64()) == Some(order))
    {
        return p;
    }
    let obj = json!({
        "id": order,
        "order": order,
        "name": format!("TripleCast {order}"),
        "leaderPosition": 1
    });
    let _ = db.upsert_user_object(uid, "TripleCastParty", order, &obj);
    obj
}

async fn party_tc_change_name(
    State(st): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<TripleCastQuery>,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_bool(&cfg, false, Vec::new());
    };
    let order = q.partyOrder.unwrap_or(1);
    let raw_name = q.newName.unwrap_or_default();
    let Ok(filtered_name) = check_sensitive_text(&st, &raw_name) else {
        let present = build_present(&st.db, uid, &[PresentSpec::All("TripleCastParty")]).unwrap_or_default();
        return resp_bool(&cfg, false, present);
    };
    let mut party = ensure_tc_party(&st.db, uid, order);
    let rid = party.get("id").and_then(|v| v.as_i64()).unwrap_or(order);
    party
        .as_object_mut()
        .unwrap()
        .insert("name".to_string(), json!(filtered_name));
    let _ = st.db.upsert_user_object(uid, "TripleCastParty", rid, &party);
    let present = build_present(&st.db, uid, &[PresentSpec::All("TripleCastParty")]).unwrap_or_default();
    resp_bool(&cfg, true, present)
}

async fn party_tc_edit_basic(
    State(st): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<TripleCastQuery>,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_bool(&cfg, false, Vec::new());
    };
    let mut basic = st
        .db
        .get_user_objects(uid, "TripleCastBasic")
        .unwrap_or_default()
        .into_iter()
        .next()
        .unwrap_or_else(|| {
            json!({
                "id": uid,
                "starEnrollCount": 0,
                "daiStarEnrollCount": 0,
                "currentClassType": 1,
                "bestClassType": 1,
                "lastJoinedTripleCastSeasonMasterId": 1,
                "partyOrder1": 1,
                "partyOrder2": 2,
                "partyOrder3": 3
            })
        });
    let rid = basic.get("id").and_then(|v| v.as_i64()).unwrap_or(uid);
    let field = match q.tripleCastGroupOrder.unwrap_or(1) {
        2 => "partyOrder2",
        3 => "partyOrder3",
        _ => "partyOrder1",
    };
    basic
        .as_object_mut()
        .unwrap()
        .insert(field.to_string(), json!(q.partyOrder.unwrap_or(1)));
    let _ = st.db.upsert_user_object(uid, "TripleCastBasic", rid, &basic);
    let present = build_present(&st.db, uid, &[PresentSpec::All("TripleCastBasic")]).unwrap_or_default();
    resp_bool(&cfg, true, present)
}

async fn party_tc_edit_party(
    State(st): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<TripleCastQuery>,
    body: Bytes,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_bool(&cfg, false, Vec::new());
    };
    let order = q.partyOrder.unwrap_or(1);
    let mut party = ensure_tc_party(&st.db, uid, order);
    let party_id = party.get("id").and_then(|v| v.as_i64()).unwrap_or(order);
    let payload = decode_payload(&body, "EditPartyPayload").await;
    if let Some(lp) = payload.get("leader_position").and_then(|v| v.as_i64()) {
        party
            .as_object_mut()
            .unwrap()
            .insert("leaderPosition".to_string(), json!(lp));
        let _ = st.db.upsert_user_object(uid, "TripleCastParty", party_id, &party);
    }
    if let Some(slots) = payload.get("party_slots").and_then(|v| v.as_array()) {
        let existing = st.db.get_user_objects(uid, "TripleCastPartySlot").unwrap_or_default();
        for (idx, s) in slots.iter().enumerate() {
            let sid = s
                .get("u_party_slot_id")
                .and_then(|v| v.as_i64())
                .filter(|&x| x > 0)
                .unwrap_or(party_id * 10 + (idx as i64) + 1);
            let mut old = existing
                .iter()
                .find(|x| x.get("id").and_then(|v| v.as_i64()) == Some(sid))
                .cloned()
                .unwrap_or_else(|| json!({ "id": sid, "partyId": party_id, "position": (idx + 1) as i64 }));
            let obj = old.as_object_mut().unwrap();
            if let Some(v) = s.get("u_character_id") {
                obj.insert("characterId".to_string(), v.clone());
            }
            if let Some(v) = s.get("u_poster_id") {
                obj.insert("posterId".to_string(), v.clone());
            }
            if let Some(v) = s.get("u_accessory_id") {
                obj.insert("accessoryId".to_string(), v.clone());
            }
            if let Some(v) = s.get("bonus_ability_enable_flags") {
                obj.insert("bonusAbilityEnableFlags".to_string(), v.clone());
            }
            let _ = st.db.upsert_user_object(uid, "TripleCastPartySlot", sid, &old);
        }
    }
    let present = build_present(
        &st.db,
        uid,
        &[
            PresentSpec::All("TripleCastParty"),
            PresentSpec::All("TripleCastPartySlot"),
        ],
    )
    .unwrap_or_default();
    resp_bool(&cfg, true, present)
}

async fn party_tc_edit_position(
    State(st): State<AppState>,
    headers: HeaderMap,
    Query(_q): Query<TripleCastQuery>,
    body: Bytes,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_bool(&cfg, false, Vec::new());
    };
    let payload = decode_payload(&body, "EditPositionPayload").await;
    if let Some(slots) = payload.get("slots").and_then(|v| v.as_array()) {
        for s in slots {
            let sid = s.get("u_party_slot_id").and_then(|v| v.as_i64()).unwrap_or(0);
            let pos = s.get("position").and_then(|v| v.as_i64()).unwrap_or(1);
            if sid > 0 {
                if let Ok(Some(mut slot)) = st.db.get_user_object(uid, "TripleCastPartySlot", sid) {
                    slot.as_object_mut()
                        .unwrap()
                        .insert("position".to_string(), json!(pos));
                    let _ = st.db.upsert_user_object(uid, "TripleCastPartySlot", sid, &slot);
                }
            }
        }
    }
    let present = build_present(&st.db, uid, &[PresentSpec::All("TripleCastPartySlot")]).unwrap_or_default();
    resp_bool(&cfg, true, present)
}

async fn party_tc_set_leader(
    State(st): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<TripleCastQuery>,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_bool(&cfg, false, Vec::new());
    };
    let order = q.partyOrder.unwrap_or(1);
    let mut party = ensure_tc_party(&st.db, uid, order);
    let rid = party.get("id").and_then(|v| v.as_i64()).unwrap_or(order);
    party
        .as_object_mut()
        .unwrap()
        .insert("leaderPosition".to_string(), json!(q.leaderPosition.unwrap_or(1)));
    let _ = st.db.upsert_user_object(uid, "TripleCastParty", rid, &party);
    let present = build_present(&st.db, uid, &[PresentSpec::All("TripleCastParty")]).unwrap_or_default();
    resp_bool(&cfg, true, present)
}

// ---- Characters ----

async fn char_add_exp(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(char_id): Path<i64>,
    body: Bytes,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_bool(&cfg, false, Vec::new());
    };
    let payload = decode_payload(&body, "UseExperienceItemsPayload").await;
    let mut gained_exp = 0i64;
    if let Some(items) = payload.get("items").and_then(|v| v.as_array()) {
        for it in items {
            let item_id = it.get("item_master_id").and_then(|v| v.as_i64()).unwrap_or(0);
            let qty = it.get("quantity").and_then(|v| v.as_i64()).unwrap_or(0);
            if pay_item(&st.db, uid, item_id, qty).unwrap_or(false) {
                gained_exp += qty * 500;
            }
        }
    }
    if let Ok(Some(mut ch)) = st.db.get_user_object(uid, "Character", char_id) {
        let cur_exp = ch.get("experience").and_then(|v| v.as_i64()).unwrap_or(0) + gained_exp.max(500);
        let cur_lv = ch.get("level").and_then(|v| v.as_i64()).unwrap_or(1);
        let new_lv = (cur_lv + (gained_exp.max(500) / 500)).min(80);
        let m = ch.as_object_mut().unwrap();
        m.insert("experience".to_string(), json!(cur_exp));
        m.insert("level".to_string(), json!(new_lv));
        let _ = st.db.upsert_user_object(uid, "Character", char_id, &ch);
    }
    let present = build_present(
        &st.db,
        uid,
        &[PresentSpec::Ids("Character", vec![char_id]), PresentSpec::All("Item")],
    )
    .unwrap_or_default();
    resp_bool(&cfg, true, present)
}

async fn char_bulk_level_up(
    State(st): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_bool(&cfg, false, Vec::new());
    };
    let mut updated_ids = Vec::new();
    if let Ok(MpValue::Array(arr)) = unpack_request(&body) {
        for entry in arr {
            let p = crate::server::helpers::msgpack_wire::from_wire_model(
                "BulkLevelUpPayload",
                &entry,
                Schema::get(),
            );
            if let Some(cid) = p.get("u_character_id").and_then(|v| v.as_i64()) {
                let target_lv = p.get("level_to").and_then(|v| v.as_i64()).unwrap_or(1);
                if let Ok(Some(mut ch)) = st.db.get_user_object(uid, "Character", cid) {
                    ch.as_object_mut()
                        .unwrap()
                        .insert("level".to_string(), json!(target_lv));
                    let _ = st.db.upsert_user_object(uid, "Character", cid, &ch);
                    updated_ids.push(cid);
                }
            }
        }
    }
    let present = build_present(
        &st.db,
        uid,
        &[
            PresentSpec::Ids("Character", updated_ids),
            PresentSpec::All("Item"),
        ],
    )
    .unwrap_or_default();
    resp_bool(&cfg, true, present)
}

async fn char_awaken(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(char_id): Path<i64>,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_bool(&cfg, false, Vec::new());
    };
    if let Ok(Some(mut ch)) = st.db.get_user_object(uid, "Character", char_id) {
        let phase = ch
            .get("awakeningPhase")
            .and_then(|v| v.as_i64())
            .unwrap_or(0)
            + 1;
        ch.as_object_mut()
            .unwrap()
            .insert("awakeningPhase".to_string(), json!(phase.min(2)));
        let _ = st.db.upsert_user_object(uid, "Character", char_id, &ch);
    }
    let present =
        build_present(&st.db, uid, &[PresentSpec::Ids("Character", vec![char_id])]).unwrap_or_default();
    resp_bool(&cfg, true, present)
}

async fn char_bloom(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path((char_id, stage_to)): Path<(i64, i64)>,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_bool(&cfg, false, Vec::new());
    };
    if let Ok(Some(mut ch)) = st.db.get_user_object(uid, "Character", char_id) {
        ch.as_object_mut()
            .unwrap()
            .insert("talentStage".to_string(), json!(stage_to));
        let _ = st.db.upsert_user_object(uid, "Character", char_id, &ch);
    }
    let present =
        build_present(&st.db, uid, &[PresentSpec::Ids("Character", vec![char_id])]).unwrap_or_default();
    resp_bool(&cfg, true, present)
}

async fn char_sense_up(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path((char_id, level_to)): Path<(i64, i64)>,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_bool(&cfg, false, Vec::new());
    };
    if let Ok(Some(mut ch)) = st.db.get_user_object(uid, "Character", char_id) {
        ch.as_object_mut()
            .unwrap()
            .insert("senseLevel".to_string(), json!(level_to));
        let _ = st.db.upsert_user_object(uid, "Character", char_id, &ch);
    }
    let present =
        build_present(&st.db, uid, &[PresentSpec::Ids("Character", vec![char_id])]).unwrap_or_default();
    resp_bool(&cfg, true, present)
}

async fn char_release_side_story(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(char_master_id): Path<i64>,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_bool(&cfg, false, Vec::new());
    };
    let chars = st.db.get_user_objects(uid, "Character").unwrap_or_default();
    let mut updated = Vec::new();
    if let Some(mut ch) = chars
        .into_iter()
        .find(|c| c.get("characterMasterId").and_then(|v| v.as_i64()) == Some(char_master_id))
    {
        let rid = ch.get("id").and_then(|v| v.as_i64()).unwrap_or(1);
        let next = ch
            .get("releasedEpisodeOrder")
            .and_then(|v| v.as_i64())
            .unwrap_or(0)
            + 1;
        ch.as_object_mut()
            .unwrap()
            .insert("releasedEpisodeOrder".to_string(), json!(next.min(2)));
        let _ = st.db.upsert_user_object(uid, "Character", rid, &ch);
        updated.push(rid);
    }
    let present =
        build_present(&st.db, uid, &[PresentSpec::Ids("Character", updated)]).unwrap_or_default();
    resp_bool(&cfg, true, present)
}

async fn char_switch_awakening(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(char_id): Path<i64>,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_bool(&cfg, false, Vec::new());
    };
    if let Ok(Some(mut ch)) = st.db.get_user_object(uid, "Character", char_id) {
        let cur = ch
            .get("displayAwakeningStatus")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        ch.as_object_mut()
            .unwrap()
            .insert("displayAwakeningStatus".to_string(), json!(!cur));
        let _ = st.db.upsert_user_object(uid, "Character", char_id, &ch);
    }
    let present =
        build_present(&st.db, uid, &[PresentSpec::Ids("Character", vec![char_id])]).unwrap_or_default();
    resp_bool(&cfg, true, present)
}

async fn char_set_favorite(
    State(st): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_bool(&cfg, false, Vec::new());
    };
    let payload = decode_payload(&body, "CharacterFavoritePayload").await;
    let cid = payload
        .get("u_character_id")
        .and_then(|v| v.as_i64())
        .unwrap_or(0);
    let fav = payload
        .get("is_favorite")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    if let Ok(Some(mut ch)) = st.db.get_user_object(uid, "Character", cid) {
        ch.as_object_mut()
            .unwrap()
            .insert("isFavorite".to_string(), json!(fav));
        let _ = st.db.upsert_user_object(uid, "Character", cid, &ch);
    }
    let present =
        build_present(&st.db, uid, &[PresentSpec::Ids("Character", vec![cid])]).unwrap_or_default();
    resp_bool(&cfg, true, present)
}

async fn char_set_portal(
    State(st): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_bool(&cfg, false, Vec::new());
    };
    let payload = decode_payload(&body, "ActorPortalCharacterPayload").await;
    let cid = payload
        .get("u_character_id")
        .and_then(|v| v.as_i64())
        .unwrap_or(0);
    if let Ok(Some(mut prof)) = st.db.get_user_object(uid, "UserProfile", uid) {
        prof.as_object_mut()
            .unwrap()
            .insert("mainUCharacterId".to_string(), json!(cid));
        let _ = st.db.upsert_user_object(uid, "UserProfile", uid, &prof);
    }
    let present = build_present(&st.db, uid, &[PresentSpec::All("UserProfile")]).unwrap_or_default();
    resp_bool(&cfg, true, present)
}

#[derive(Deserialize, Default)]
#[allow(non_snake_case)]
struct CharSelQuery {
    selectionType: Option<i64>,
}

#[derive(Deserialize, Default)]
#[allow(non_snake_case)]
struct LinkCharQuery {
    mCharacterBaseId: Option<i64>,
    linkedMCharacterBaseId: Option<i64>,
}

#[derive(Deserialize, Default)]
#[allow(non_snake_case)]
struct AccQuery {
    toPhase: Option<i64>,
    rarityFlag: Option<i64>,
}

async fn char_update_sel(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(char_id): Path<i64>,
    Query(q): Query<CharSelQuery>,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_bool(&cfg, false, Vec::new());
    };
    let sel = q.selectionType.unwrap_or(1);
    if let Ok(Some(mut ch)) = st.db.get_user_object(uid, "Character", char_id) {
        ch.as_object_mut()
            .unwrap()
            .insert("selectionType".to_string(), json!(sel));
        let _ = st.db.upsert_user_object(uid, "Character", char_id, &ch);
    }
    let present =
        build_present(&st.db, uid, &[PresentSpec::Ids("Character", vec![char_id])]).unwrap_or_default();
    resp_bool(&cfg, true, present)
}

async fn char_update_sel_body(State(st): State<AppState>) -> Response {
    let cfg = st.config.read().await;
    resp_bool(&cfg, true, Vec::new())
}

async fn char_link(
    State(st): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<LinkCharQuery>,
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
    let base_id = q.mCharacterBaseId.unwrap_or(1);
    let linked_id = q.linkedMCharacterBaseId.unwrap_or(0);
    let _ = st.db.upsert_user_object(
        uid,
        "LinkCharacter",
        base_id,
        &json!({
            "id": base_id,
            "characterBaseMasterId": base_id,
            "companyMasterId": 1,
            "linkedCharacterBaseMasterId": linked_id,
            "rewardReceivedMaxRank": 0
        }),
    );
    let present = build_present(&st.db, uid, &[PresentSpec::All("LinkCharacter")]).unwrap_or_default();
    common_response(
        &cfg.feature_maintenance_flags,
        MpValue::Array(Vec::new()),
        Vec::new(),
        present,
        Vec::new(),
        Vec::new(),
    )
}

async fn char_link_reward(
    State(st): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<LinkCharQuery>,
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
    let base_id = q.mCharacterBaseId.unwrap_or(1);
    if let Ok(Some(mut lc)) = st.db.get_user_object(uid, "LinkCharacter", base_id) {
        let prev = lc.get("rewardReceivedMaxRank").and_then(|v| v.as_i64()).unwrap_or(0);
        lc.as_object_mut()
            .unwrap()
            .insert("rewardReceivedMaxRank".to_string(), json!(prev + 1));
        let _ = st.db.upsert_user_object(uid, "LinkCharacter", base_id, &lc);
    }
    let (rec, _) = grant_things(&st.db, &st.masterdata, uid, &[(13, 0, 50)])
        .await
        .unwrap_or_default();
    let present = build_present(
        &st.db,
        uid,
        &[PresentSpec::All("LinkCharacter"), PresentSpec::All("Currency")],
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

async fn char_set_costume(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path((base_id, costume_id)): Path<(i64, i64)>,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_bool(&cfg, false, Vec::new());
    };
    let bases = st.db.get_user_objects(uid, "CharacterBase").unwrap_or_default();
    let mut updated = Vec::new();
    if let Some(mut b) = bases
        .into_iter()
        .find(|x| x.get("characterBaseMasterId").and_then(|v| v.as_i64()) == Some(base_id))
    {
        let rid = b.get("id").and_then(|v| v.as_i64()).unwrap_or(1);
        b.as_object_mut()
            .unwrap()
            .insert("costumeMasterId".to_string(), json!(costume_id));
        let _ = st.db.upsert_user_object(uid, "CharacterBase", rid, &b);
        updated.push(rid);
    }
    let present =
        build_present(&st.db, uid, &[PresentSpec::Ids("CharacterBase", updated)]).unwrap_or_default();
    resp_bool(&cfg, true, present)
}

// ---- Accessories & Posters ----

async fn acc_level_up(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path((acc_id, level_to)): Path<(i64, i64)>,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_bool(&cfg, false, Vec::new());
    };
    let _ = pay_coin(&st.db, uid, 100);
    if let Ok(Some(mut acc)) = st.db.get_user_object(uid, "Accessory", acc_id) {
        acc.as_object_mut()
            .unwrap()
            .insert("level".to_string(), json!(level_to));
        let _ = st.db.upsert_user_object(uid, "Accessory", acc_id, &acc);
    }
    let present = build_present(
        &st.db,
        uid,
        &[
            PresentSpec::Ids("Accessory", vec![acc_id]),
            PresentSpec::All("Currency"),
        ],
    )
    .unwrap_or_default();
    resp_bool(&cfg, true, present)
}

async fn acc_switch_lock(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(acc_id): Path<i64>,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_bool(&cfg, false, Vec::new());
    };
    if let Ok(Some(mut acc)) = st.db.get_user_object(uid, "Accessory", acc_id) {
        let locked = acc.get("isLocked").and_then(|v| v.as_bool()).unwrap_or(false);
        acc.as_object_mut()
            .unwrap()
            .insert("isLocked".to_string(), json!(!locked));
        let _ = st.db.upsert_user_object(uid, "Accessory", acc_id, &acc);
    }
    let present =
        build_present(&st.db, uid, &[PresentSpec::Ids("Accessory", vec![acc_id])]).unwrap_or_default();
    resp_bool(&cfg, true, present)
}

async fn acc_sell(
    State(st): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_bool(&cfg, false, Vec::new());
    };
    let payload = decode_payload(&body, "SellAccessoryPayload").await;
    let ids: Vec<i64> = payload
        .get("u_accessory_ids")
        .and_then(|v| v.as_array())
        .map(|a| a.iter().filter_map(|x| x.as_i64()).collect())
        .unwrap_or_default();
    let mut sold_count = 0i64;
    for id in ids {
        if let Ok(Some(acc)) = st.db.get_user_object(uid, "Accessory", id) {
            let locked = acc
                .get("locked")
                .or_else(|| acc.get("isLocked"))
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            if !locked {
                let _ = st.db.delete_user_object(uid, "Accessory", id);
                sold_count += 1;
            }
        }
    }
    if sold_count > 0 {
        let _ = grant_things(&st.db, &st.masterdata, uid, &[(12, 0, sold_count * 500)]).await;
    }
    let present = build_present(
        &st.db,
        uid,
        &[PresentSpec::All("Currency"), PresentSpec::All("User")],
    )
    .unwrap_or_default();
    resp_bool(&cfg, true, present)
}

async fn acc_set_favorite(
    State(st): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_bool(&cfg, false, Vec::new());
    };
    let payload = decode_payload(&body, "AccessoryFavoritePayload").await;
    let acc_id = payload.get("accessory_id").and_then(|v| v.as_i64()).unwrap_or(0);
    let fav = payload.get("set_favorite").and_then(|v| v.as_bool()).unwrap_or(true);
    if let Ok(Some(mut acc)) = st.db.get_user_object(uid, "Accessory", acc_id) {
        acc.as_object_mut()
            .unwrap()
            .insert("isFavorite".to_string(), json!(fav));
        let _ = st.db.upsert_user_object(uid, "Accessory", acc_id, &acc);
    }
    let present =
        build_present(&st.db, uid, &[PresentSpec::Ids("Accessory", vec![acc_id])]).unwrap_or_default();
    resp_bool(&cfg, true, present)
}

async fn acc_increase_limit(
    State(st): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<AccQuery>,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_bool(&cfg, false, Vec::new());
    };
    let phase = q.toPhase.unwrap_or(1);
    let _ = pay_jewel(&st.db, uid, 50);
    let mut lim = st
        .db
        .get_user_object(uid, "Limit", uid)
        .ok()
        .flatten()
        .unwrap_or_else(|| {
            json!({
                "id": uid,
                "additionalAcquirablePhotoLimit": 0,
                "acquirablePhotoLimitIncreasedTimes": 0,
                "additionalAcquirableAccessoryLimit": 0,
                "acquirableAccessoryLimitIncreasedTimes": 0
            })
        });
    let obj = lim.as_object_mut().unwrap();
    obj.insert("additionalAcquirableAccessoryLimit".to_string(), json!(phase * 50));
    obj.insert("acquirableAccessoryLimitIncreasedTimes".to_string(), json!(phase));
    let _ = st.db.upsert_user_object(uid, "Limit", uid, &lim);
    let present = build_present(
        &st.db,
        uid,
        &[PresentSpec::All("Limit"), PresentSpec::All("Currency")],
    )
    .unwrap_or_default();
    resp_bool(&cfg, true, present)
}

async fn acc_set_auto_sell(
    State(st): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<AccQuery>,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_bool(&cfg, false, Vec::new());
    };
    let flag = q.rarityFlag.unwrap_or(0);
    let _ = st.db.upsert_user_object(
        uid,
        "AccessoryAutoSell",
        uid,
        &json!({ "id": uid, "autoSellRarity": flag }),
    );
    let present = build_present(&st.db, uid, &[PresentSpec::All("AccessoryAutoSell")]).unwrap_or_default();
    resp_bool(&cfg, true, present)
}

async fn poster_level_up(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path((poster_id, level_to)): Path<(i64, i64)>,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_bool(&cfg, false, Vec::new());
    };
    if let Ok(Some(mut p)) = st.db.get_user_object(uid, "Poster", poster_id) {
        p.as_object_mut()
            .unwrap()
            .insert("level".to_string(), json!(level_to));
        let _ = st.db.upsert_user_object(uid, "Poster", poster_id, &p);
    }
    let present =
        build_present(&st.db, uid, &[PresentSpec::Ids("Poster", vec![poster_id])]).unwrap_or_default();
    resp_bool(&cfg, true, present)
}

async fn poster_breakthrough(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path((poster_id, phase_to)): Path<(i64, i64)>,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_bool(&cfg, false, Vec::new());
    };
    if let Ok(Some(mut p)) = st.db.get_user_object(uid, "Poster", poster_id) {
        p.as_object_mut()
            .unwrap()
            .insert("breakthroughPhase".to_string(), json!(phase_to));
        let _ = st.db.upsert_user_object(uid, "Poster", poster_id, &p);
    }
    let present =
        build_present(&st.db, uid, &[PresentSpec::Ids("Poster", vec![poster_id])]).unwrap_or_default();
    resp_bool(&cfg, true, present)
}

async fn poster_release_story(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path((poster_id, ep_type)): Path<(i64, i64)>,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_bool(&cfg, false, Vec::new());
    };
    if let Ok(Some(mut p)) = st.db.get_user_object(uid, "Poster", poster_id) {
        p.as_object_mut()
            .unwrap()
            .insert("releasedPosterStory".to_string(), json!(ep_type));
        let _ = st.db.upsert_user_object(uid, "Poster", poster_id, &p);
    }
    let present =
        build_present(&st.db, uid, &[PresentSpec::Ids("Poster", vec![poster_id])]).unwrap_or_default();
    resp_bool(&cfg, true, present)
}

async fn poster_alt_image(
    State(st): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_bool(&cfg, false, Vec::new());
    };
    let payload = decode_payload(&body, "PosterAlternativeImagePayload").await;
    let pid = payload.get("poster_id").and_then(|v| v.as_i64()).unwrap_or(0);
    let pattern = payload.get("pattern").and_then(|v| v.as_i64()).unwrap_or(0);
    if let Ok(Some(mut p)) = st.db.get_user_object(uid, "Poster", pid) {
        p.as_object_mut()
            .unwrap()
            .insert("useAlternativeImage".to_string(), json!(pattern != 0));
        let _ = st.db.upsert_user_object(uid, "Poster", pid, &p);
    }
    let present =
        build_present(&st.db, uid, &[PresentSpec::Ids("Poster", vec![pid])]).unwrap_or_default();
    resp_bool(&cfg, true, present)
}

async fn poster_favorite(
    State(st): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_bool(&cfg, false, Vec::new());
    };
    let payload = decode_payload(&body, "PosterFavoritePayload").await;
    let pid = payload.get("poster_id").and_then(|v| v.as_i64()).unwrap_or(0);
    let fav = payload.get("set_favorite").and_then(|v| v.as_bool()).unwrap_or(true);
    if let Ok(Some(mut p)) = st.db.get_user_object(uid, "Poster", pid) {
        p.as_object_mut()
            .unwrap()
            .insert("isFavorite".to_string(), json!(fav));
        let _ = st.db.upsert_user_object(uid, "Poster", pid, &p);
    }
    let present =
        build_present(&st.db, uid, &[PresentSpec::Ids("Poster", vec![pid])]).unwrap_or_default();
    resp_bool(&cfg, true, present)
}
