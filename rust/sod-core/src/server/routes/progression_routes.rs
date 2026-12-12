use crate::assets::masterdata::MasterDataStore;
use crate::db::{Db, GachaUserStateRecord};
use crate::server::helpers::auth::current_user_id;
use crate::server::helpers::game_ops::{
    adjust_stamina, build_present, grant_things, most_recent_reset_micros, now_micros, pay_coin,
    pay_item, pay_jewel, PresentSpec,
};
use crate::server::helpers::msgpack_wire::{
    common_response, data_object_wire, from_wire_model, pack_mp, to_wire_model, unpack_request,
};
use crate::server::helpers::schema::Schema;
use crate::server::routes::core_routes::{decode_payload, resp_bool, resp_model, AppState};
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::Router;
use rand::seq::SliceRandom;
use rand::Rng;
use rmpv::Value as MpValue;
use serde::Deserialize;
use serde_json::{json, Value as JsonValue};
use std::collections::{HashMap, HashSet};

pub fn router(state: AppState) -> Router {
    Router::new()
        // Gachas
        .route("/api/Gachas", get(gachas_available))
        .route("/api/Gachas/Roll/:detail_id", post(gachas_roll))
        .route("/api/Gachas/ReRoll", post(gachas_reroll))
        .route("/api/Gachas/ReRollGacha", post(gachas_reroll))
        .route("/api/Gachas/GetReRollGachaResults", post(gachas_reroll_results))
        .route("/api/Gachas/DecideReRollGacha", post(gachas_decide_reroll))
        .route("/api/Gachas/GetGachaHistories", post(gachas_histories))
        .route("/api/Gachas/CharacterLineup/:gacha_id", get(gachas_char_lineup))
        .route("/api/Gachas/PosterLineup/:gacha_id", get(gachas_poster_lineup))
        .route("/api/Gachas/:gacha_id/SelectedThings", get(gachas_selected_things))
        .route("/api/Gachas/:gacha_id/SetSelectedThings", post(gachas_set_selected_things))
        // Shops
        .route("/api/Shops/ExchangeMusic/:music_id", post(shops_exchange_music))
        .route(
            "/api/Shops/ExchangeMusicScore/:live_id",
            post(shops_exchange_music_score),
        )
        .route("/api/Shops/ExchangeShopThing/:thing_id/:qty", post(shops_exchange_thing))
        .route("/api/Shops/ExchangeShopThings", post(shops_exchange_things))
        .route(
            "/api/Shops/ExchangePermanentMarketThing/:id",
            post(shops_exchange_perm),
        )
        .route("/api/Shops/ExchangeMarketThing/:num", post(shops_exchange_market))
        .route("/api/Shops/ExchangeMarketThings", post(shops_exchange_market_multi))
        .route("/api/Shops/GetOrRefreshMarket", post(shops_get_market))
        .route("/api/Shops/RefreshMarketWithJewel", post(shops_refresh_market))
        .route("/api/Shops/Purchase", post(shops_purchase))
        .route("/api/Shops/UpdateLastViewedAt", post(shops_viewed))
        .route("/api/Shops/ViewPage", post(shops_view_page))
        // Episodes & Scenes
        .route("/master-data/production/scenes/:filename", get(episodes_scene_bin))
        .route("/api/Episodes/:eid/Read", post(episodes_read))
        .route("/api/Episodes/:eid/ReadAll", post(episodes_read_all))
        .route("/api/Episodes/:eid/GetDetails", post(episodes_details))
        // Comics, Missions, Possessions, Inbox, Items
        .route("/api/Comics/Read/:comic_ep_id", post(comics_read))
        .route("/api/Missions/receiveRewards", post(missions_receive))
        .route(
            "/api/Missions/:mission_id/receiveCurrentRewards",
            post(missions_receive_one),
        )
        .route("/api/Missions/ExchangeMissionPoint", post(missions_exchange_point))
        .route(
            "/api/Missions/MissionPassReceiveRewards/:id",
            post(missions_pass_receive),
        )
        .route(
            "/api/Missions/PickupActor/receiveRewards/:pickup_id/:detail_id",
            post(missions_pickup_receive),
        )
        .route(
            "/api/Missions/PickupActor/bulkReceiveRewards/:pickup_id",
            post(missions_pickup_bulk_receive),
        )
        .route(
            "/api/CharacterMissions/checkInitializeMissions",
            post(char_missions_init),
        )
        .route(
            "/api/CharacterMissions/:base_id/receiveAllMission",
            post(char_missions_receive_all),
        )
        .route(
            "/api/CharacterMissions/:base_id/receiveKeyMission",
            post(char_missions_receive_key),
        )
        .route(
            "/api/CharacterMissions/BulkReceiveAllMission",
            post(char_missions_bulk),
        )
        .route("/api/Possessions/SetFavorite", post(possessions_set_favorite))
        .route(
            "/api/Possessions/AddFavoriteStamp/:stamp_id",
            post(possessions_add_fav_stamp),
        )
        .route(
            "/api/Possessions/RemoveFavoriteStamp/:stamp_id",
            post(possessions_remove_fav_stamp),
        )
        .route(
            "/api/Possessions/SortFavoriteStamps",
            post(possessions_sort_fav_stamps),
        )
        .route("/api/Inboxes/BulkReceive", post(inboxes_bulk_receive))
        .route("/api/Inboxes/CheckPackagesAsync", post(inboxes_check_packages))
        .route("/api/Inboxes/:inbox_id/Receive", post(inboxes_receive_one))
        .route("/api/Inbox/Receive", post(inbox_receive))
        .route("/api/Inbox/ReceiveAll", post(inbox_receive_all))
        .route("/api/Items/UseStaminaRecoveryItems", post(items_use_stamina))
        .route("/api/Items/UseStaminaRecoveryItem", post(items_use_stamina))
        .route("/api/Items/ExchangeCharacterPiece", post(items_exchange_char_piece))
        .route("/api/Items/UseBuffItem/:item_id", post(items_use_buff))
        .with_state(state)
}

fn master_id(v: &JsonValue) -> i64 {
    v.get("id")
        .or_else(|| v.get("id_"))
        .and_then(|x| x.as_i64())
        .unwrap_or(0)
}

#[derive(Deserialize, Default)]
#[allow(non_snake_case)]
struct GachaQuery {
    gachaDetailMasterId: Option<i64>,
    cardType: Option<i64>,
}

#[derive(Clone)]
struct PoolEntry {
    #[allow(dead_code)]
    gacha_thing_id: i64,
    thing_type: i64,
    thing_id: i64,
    quantity: i64,
    rarity_tier: i64, // 4 = 4*/SSR, 3 = 3*/SR, 2 = 2*/R, 1 = 1*
    is_pickup: bool,
}

async fn find_gacha_and_detail(
    masterdata: &MasterDataStore,
    detail_id: i64,
) -> (Option<JsonValue>, Option<JsonValue>) {
    let gachas = masterdata.get_table("GachaMaster").await;
    for g in &gachas {
        if let Some(arr) = g.get("gacha_details").and_then(|v| v.as_array()) {
            if let Some(d) = arr.iter().find(|d| master_id(d) == detail_id) {
                return (Some(g.clone()), Some(d.clone()));
            }
        }
    }
    let details = masterdata.get_table("GachaDetailMaster").await;
    if let Some(d) = details.into_iter().find(|d| master_id(d) == detail_id) {
        let gid = d
            .get("gacha_master_id")
            .and_then(|v| v.as_i64())
            .unwrap_or(1);
        let g = gachas.into_iter().find(|g| master_id(g) == gid);
        return (g, Some(d));
    }
    (gachas.into_iter().next(), None)
}

async fn build_gacha_pool(
    masterdata: &MasterDataStore,
    gacha: Option<&JsonValue>,
    selected_ids: &HashSet<i64>,
) -> (i64, Vec<PoolEntry>) {
    let card_type = gacha
        .and_then(|g| g.get("card_type").and_then(|v| v.as_i64()))
        .unwrap_or(1);
    let chars = masterdata.get_table("CharacterMaster").await;
    let posters = masterdata.get_table("PosterMaster").await;
    let char_rarity: HashMap<i64, i64> = chars
        .iter()
        .map(|c| {
            (
                master_id(c),
                c.get("rarity").and_then(|v| v.as_i64()).unwrap_or(2),
            )
        })
        .collect();
    let poster_rarity: HashMap<i64, i64> = posters
        .iter()
        .map(|p| {
            // PossessionRarities: 1=R (2*), 2=SR (3*), 3=SSR (4*)
            let r = p.get("rarity").and_then(|v| v.as_i64()).unwrap_or(1);
            let tier = match r {
                3 => 4,
                2 => 3,
                _ => 2,
            };
            (master_id(p), tier)
        })
        .collect();

    let mut pool = Vec::new();
    if let Some(things) = gacha.and_then(|g| g.get("things").and_then(|v| v.as_array())) {
        for t in things {
            let gtid = master_id(t);
            let tt = t.get("thing_type").and_then(|v| v.as_i64()).unwrap_or(if card_type == 2 { 3 } else { 2 });
            let tid = t.get("thing_id").and_then(|v| v.as_i64()).unwrap_or(0);
            if tid <= 0 {
                continue;
            }
            let qty = t.get("thing_quantity").and_then(|v| v.as_i64()).unwrap_or(1).max(1);
            let pickup_order = t.get("pickup_order").and_then(|v| v.as_i64()).unwrap_or(0);
            let is_pickup = pickup_order > 0 || selected_ids.contains(&gtid) || selected_ids.contains(&tid);
            let tier = match tt {
                3 => poster_rarity.get(&tid).copied().unwrap_or(2),
                _ => char_rarity.get(&tid).copied().unwrap_or(2),
            };
            pool.push(PoolEntry {
                gacha_thing_id: gtid,
                thing_type: tt,
                thing_id: tid,
                quantity: qty,
                rarity_tier: tier.clamp(2, 4),
                is_pickup,
            });
        }
    }

    if pool.is_empty() {
        if card_type == 2 && !posters.is_empty() {
            for p in &posters {
                let tid = master_id(p);
                if tid > 0 {
                    let tier = poster_rarity.get(&tid).copied().unwrap_or(2);
                    pool.push(PoolEntry {
                        gacha_thing_id: tid,
                        thing_type: 3,
                        thing_id: tid,
                        quantity: 1,
                        rarity_tier: tier.clamp(2, 4),
                        is_pickup: selected_ids.contains(&tid),
                    });
                }
            }
        } else {
            for c in &chars {
                let tid = master_id(c);
                if tid > 0 {
                    let tier = char_rarity.get(&tid).copied().unwrap_or(2);
                    pool.push(PoolEntry {
                        gacha_thing_id: tid,
                        thing_type: 2,
                        thing_id: tid,
                        quantity: 1,
                        rarity_tier: tier.clamp(2, 4),
                        is_pickup: selected_ids.contains(&tid),
                    });
                }
            }
        }
    }

    // Fallback dummy pool if MasterData isn't downloaded yet
    if pool.is_empty() {
        pool.push(PoolEntry {
            gacha_thing_id: 110010,
            thing_type: 2,
            thing_id: 110010,
            quantity: 1,
            rarity_tier: 3,
            is_pickup: false,
        });
    }

    (card_type, pool)
}

fn pick_from_tier<'a>(rng: &mut impl Rng, pool: &'a [PoolEntry], tier: i64) -> Option<&'a PoolEntry> {
    let tier_items: Vec<&PoolEntry> = pool.iter().filter(|e| e.rarity_tier == tier).collect();
    let candidates: Vec<&PoolEntry> = if tier_items.is_empty() {
        let higher: Vec<&PoolEntry> = pool.iter().filter(|e| e.rarity_tier >= tier).collect();
        if higher.is_empty() {
            pool.iter().collect()
        } else {
            higher
        }
    } else {
        tier_items
    };
    if candidates.is_empty() {
        return None;
    }
    let pickups: Vec<&PoolEntry> = candidates.iter().copied().filter(|e| e.is_pickup).collect();
    let non_pickups: Vec<&PoolEntry> = candidates.iter().copied().filter(|e| !e.is_pickup).collect();
    if !pickups.is_empty() && !non_pickups.is_empty() {
        if rng.gen_bool(0.5) {
            return pickups.choose(rng).copied();
        } else {
            return non_pickups.choose(rng).copied();
        }
    }
    candidates.choose(rng).copied()
}

fn draw_gacha_entries(pool: &[PoolEntry], roll_count: usize, fixed_count: usize) -> Vec<PoolEntry> {
    let mut rng = rand::thread_rng();
    let mut drawn = Vec::with_capacity(roll_count);
    let has_guarantee = fixed_count > 0 || roll_count >= 10;
    let normal_count = if has_guarantee {
        roll_count.saturating_sub(fixed_count.max(1))
    } else {
        roll_count
    };

    let mut had_sr_or_higher = false;
    for _ in 0..normal_count {
        let roll: u32 = rng.gen_range(0..10000);
        let tier = if roll < 300 {
            4
        } else if roll < 1500 {
            3
        } else {
            2
        };
        if tier >= 3 {
            had_sr_or_higher = true;
        }
        if let Some(entry) = pick_from_tier(&mut rng, pool, tier) {
            drawn.push(entry.clone());
        }
    }

    for _ in normal_count..roll_count {
        let roll: u32 = rng.gen_range(0..10000);
        let tier = if roll < 300 || !had_sr_or_higher && roll < 300 {
            4
        } else {
            3
        };
        had_sr_or_higher = true;
        if let Some(entry) = pick_from_tier(&mut rng, pool, tier) {
            drawn.push(entry.clone());
        }
    }
    drawn
}

async fn grant_gacha_entries(
    db: &Db,
    masterdata: &MasterDataStore,
    uid: i64,
    drawn: &[PoolEntry],
) -> (Vec<MpValue>, bool) {
    let owned_chars: HashSet<i64> = db
        .get_user_objects(uid, "Character")
        .unwrap_or_default()
        .into_iter()
        .filter_map(|c| c.get("characterMasterId").and_then(|v| v.as_i64()))
        .collect();
    let pieces = masterdata.get_table("CharacterPieceMaster").await;
    let piece_by_char: HashMap<i64, i64> = pieces
        .iter()
        .filter_map(|p| {
            let cid = p.get("character_master_id").and_then(|v| v.as_i64())?;
            let iid = p.get("item_master_id").and_then(|v| v.as_i64())?;
            Some((cid, iid))
        })
        .collect();

    let mut seen_chars = owned_chars;
    let mut gacha_things = Vec::with_capacity(drawn.len());
    let mut got_4star = false;
    let schema = Schema::get();

    for entry in drawn {
        if entry.rarity_tier >= 4 {
            got_4star = true;
        }
        let is_dup_char = entry.thing_type == 2 && seen_chars.contains(&entry.thing_id);
        let _ = grant_things(
            db,
            masterdata,
            uid,
            &[(entry.thing_type, entry.thing_id, entry.quantity)],
        )
        .await;

        let rt = if is_dup_char {
            let piece_id = piece_by_char.get(&entry.thing_id).copied().unwrap_or(110001);
            to_wire_model(
                "ReceivedThing",
                &json!({
                    "type": 1,
                    "id_": piece_id,
                    "quantity": 10,
                    "original_type": 2,
                    "original_id": entry.thing_id,
                    "after_phase": JsonValue::Null,
                    "sent_inbox": false
                }),
                schema,
            )
        } else {
            if entry.thing_type == 2 {
                seen_chars.insert(entry.thing_id);
            }
            to_wire_model(
                "ReceivedThing",
                &json!({
                    "type": entry.thing_type,
                    "id_": entry.thing_id,
                    "quantity": entry.quantity,
                    "original_type": JsonValue::Null,
                    "original_id": JsonValue::Null,
                    "after_phase": JsonValue::Null,
                    "sent_inbox": false
                }),
                schema,
            )
        };
        gacha_things.push(MpValue::Array(vec![
            MpValue::Array(vec![rt]),
            MpValue::Array(Vec::new()),
            MpValue::from(0),
        ]));
    }
    (gacha_things, got_4star)
}

fn build_gacha_roll_wire(gacha_id: i64, gacha_things: Vec<MpValue>) -> MpValue {
    MpValue::Array(vec![
        MpValue::from(gacha_id),
        MpValue::Array(gacha_things),
        MpValue::Array(Vec::new()),
        MpValue::Array(Vec::new()),
        MpValue::Array(Vec::new()),
    ])
}

fn gacha_detail_roll_limit(d: &JsonValue, drawn_total: i64) -> Option<JsonValue> {
    let did = master_id(d);
    if did <= 0 {
        return None;
    }
    let daily = d.get("daily_roll_limit").and_then(|v| v.as_i64()).filter(|&v| v > 0);
    let overall = d
        .get("overall_roll_limit")
        .or_else(|| d.get("roll_limit"))
        .and_then(|v| v.as_i64())
        .filter(|&v| v > 0);
    let lim = match (daily, overall) {
        (Some(a), Some(b)) => a.min(b),
        (Some(a), None) => a,
        (None, Some(b)) => b,
        (None, None) => return None,
    };
    let left = (lim - drawn_total).max(0);
    Some(json!({
        "gacha_detail_master_id": did,
        "roll_left": left
    }))
}

fn is_gacha_active_at(g: &JsonValue, now: chrono::DateTime<chrono::Utc>) -> bool {
    let start_raw = g.get("start_date").and_then(|v| v.as_str()).map(str::trim).unwrap_or("");
    let end_raw = g.get("end_date").and_then(|v| v.as_str()).map(str::trim).unwrap_or("");
    if start_raw.is_empty() || end_raw.is_empty() {
        return true;
    }
    let Ok(start) = chrono::DateTime::parse_from_rfc3339(start_raw) else {
        return false;
    };
    let Ok(end) = chrono::DateTime::parse_from_rfc3339(end_raw) else {
        return false;
    };
    let now_fixed = now.fixed_offset();
    start <= now_fixed && now_fixed <= end
}

async fn gachas_available(State(st): State<AppState>, headers: HeaderMap) -> Response {
    let cfg = st.config.read().await.clone();
    let uid = current_user_id(&headers, &cfg.jwt_secret);
    let gachas = st.masterdata.get_table("GachaMaster").await;
    let details = st.masterdata.get_table("GachaDetailMaster").await;
    let schema = Schema::get();
    let now = chrono::Utc::now();

    let mut active: Vec<(i64, i64, JsonValue)> = gachas
        .into_iter()
        .filter_map(|g| {
            let gid = master_id(&g);
            if gid <= 0 || !is_gacha_active_at(&g, now) {
                return None;
            }
            let order = g.get("order").and_then(|v| v.as_i64()).unwrap_or(0);
            Some((order, gid, g))
        })
        .collect();
    active.sort_by_key(|(order, gid, _)| (*order, *gid));

    let mut out = Vec::with_capacity(active.len());
    for (_, gid, g) in active {
        let drawn_total = uid
            .and_then(|u| st.db.get_gacha_user_state(u, gid).ok().flatten())
            .map(|s| s.total_draws)
            .unwrap_or(0);
        let embedded_details = g.get("gacha_details").and_then(|v| v.as_array());
        let limits: Vec<JsonValue> = if let Some(arr) = embedded_details {
            arr.iter()
                .filter_map(|d| gacha_detail_roll_limit(d, drawn_total))
                .collect()
        } else {
            details
                .iter()
                .filter(|d| d.get("gacha_master_id").and_then(|v| v.as_i64()) == Some(gid))
                .filter_map(|d| gacha_detail_roll_limit(d, drawn_total))
                .collect()
        };
        out.push(to_wire_model(
            "GachaInfoResult",
            &json!({
                "id_": gid,
                "roll_limits": limits,
                "normal_emission_flags": 7,
                "fixed_emission_flags": 6
            }),
            schema,
        ));
    }
    common_response(
        &cfg.feature_maintenance_flags,
        MpValue::Array(out),
        Vec::new(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
    )
}

async fn gachas_roll(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(detail_id): Path<i64>,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_model(&cfg, "GachaRollResult", &json!({}), Vec::new());
    };
    let (gacha_opt, detail_opt) = find_gacha_and_detail(&st.masterdata, detail_id).await;
    let gacha_id = gacha_opt.as_ref().map(master_id).unwrap_or(1);
    let roll_count = detail_opt
        .as_ref()
        .and_then(|d| {
            d.get("prize_count")
                .or_else(|| d.get("roll_count"))
                .and_then(|v| v.as_i64())
        })
        .unwrap_or(10)
        .clamp(1, 20) as usize;
    let fixed_count = detail_opt
        .as_ref()
        .and_then(|d| d.get("fixed_prize_count").and_then(|v| v.as_i64()))
        .unwrap_or(0)
        .max(0) as usize;

    let is_free = detail_opt
        .as_ref()
        .and_then(|d| d.get("is_free").and_then(|v| v.as_bool()))
        .unwrap_or(false);
    if !is_free {
        if let Some(d) = &detail_opt {
            let ticket_id = d
                .get("required_ticket_m_item_id")
                .and_then(|v| v.as_i64())
                .unwrap_or(0);
            let ticket_qty = d
                .get("required_ticket_quantity")
                .and_then(|v| v.as_i64())
                .unwrap_or(0);
            let free_jewel = d.get("free_jewel_amount").and_then(|v| v.as_i64()).unwrap_or(0);
            let paid_jewel = d.get("paid_jewel_amount").and_then(|v| v.as_i64()).unwrap_or(0);
            let cost_val = d.get("cost_value").and_then(|v| v.as_i64()).unwrap_or(0);
            if ticket_id > 0 && ticket_qty > 0 {
                let _ = pay_item(&st.db, uid, ticket_id, ticket_qty);
            } else if free_jewel + paid_jewel > 0 {
                let _ = pay_jewel(&st.db, uid, free_jewel + paid_jewel);
            } else if cost_val > 0 {
                let _ = pay_jewel(&st.db, uid, cost_val);
            }
        }
    }

    let mut state_rec = st
        .db
        .get_gacha_user_state(uid, gacha_id)
        .ok()
        .flatten()
        .unwrap_or(GachaUserStateRecord {
            user_id: uid,
            gacha_master_id: gacha_id,
            total_draws: 0,
            pity_count: 0,
            exchange_points: 0,
            daily_free_used_at: 0,
            reroll_results_json: "[]".to_string(),
            selected_things_json: "[]".to_string(),
            updated_at: 0,
        });
    let selected_ids: HashSet<i64> = serde_json::from_str::<Vec<i64>>(&state_rec.selected_things_json)
        .unwrap_or_default()
        .into_iter()
        .collect();

    let (_card_type, pool) =
        build_gacha_pool(&st.masterdata, gacha_opt.as_ref(), &selected_ids).await;
    let drawn = draw_gacha_entries(&pool, roll_count, fixed_count);
    let (gacha_things, got_4star) = grant_gacha_entries(&st.db, &st.masterdata, uid, &drawn).await;

    let now = now_micros();
    let hist_items: Vec<JsonValue> = drawn
        .iter()
        .map(|e| {
            json!({
                "thing_type": e.thing_type,
                "thing_id": e.thing_id,
                "quantity": e.quantity,
                "rarity": e.rarity_tier
            })
        })
        .collect();
    let _ = st.db.add_gacha_history(
        uid,
        gacha_id,
        roll_count as i64,
        &serde_json::to_string(&hist_items).unwrap_or_else(|_| "[]".to_string()),
        now,
    );

    state_rec.total_draws += roll_count as i64;
    state_rec.exchange_points += roll_count as i64;
    state_rec.pity_count = if got_4star {
        0
    } else {
        state_rec.pity_count + roll_count as i64
    };
    if is_free {
        state_rec.daily_free_used_at = now;
    }
    state_rec.updated_at = now;
    let _ = st.db.upsert_gacha_user_state(&state_rec);

    // Update user Gacha object if present
    let g_rows = st.db.get_user_objects(uid, "Gacha").unwrap_or_default();
    if let Some(mut gr) = g_rows
        .into_iter()
        .find(|x| x.get("gachaMasterId").and_then(|v| v.as_i64()) == Some(gacha_id))
    {
        let rid = gr.get("id").and_then(|v| v.as_i64()).unwrap_or(gacha_id);
        gr.as_object_mut()
            .unwrap()
            .insert("rollCount".to_string(), json!(state_rec.total_draws));
        let _ = st.db.upsert_user_object(uid, "Gacha", rid, &gr);
    }

    let present = build_present(
        &st.db,
        uid,
        &[
            PresentSpec::All("Character"),
            PresentSpec::All("CharacterBase"),
            PresentSpec::All("Poster"),
            PresentSpec::All("Item"),
            PresentSpec::All("Currency"),
            PresentSpec::All("User"),
        ],
    )
    .unwrap_or_default();
    st.logs.info(
        "api",
        format!("Gacha Roll userId={uid} gachaId={gacha_id} detailId={detail_id} count={roll_count}"),
    );
    common_response(
        &cfg.feature_maintenance_flags,
        build_gacha_roll_wire(gacha_id, gacha_things),
        Vec::new(),
        present,
        Vec::new(),
        Vec::new(),
    )
}

async fn gachas_reroll(
    State(st): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<GachaQuery>,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_model(&cfg, "GachaRollResult", &json!({}), Vec::new());
    };
    let detail_id = q.gachaDetailMasterId.unwrap_or(1);
    let (gacha_opt, detail_opt) = find_gacha_and_detail(&st.masterdata, detail_id).await;
    let gacha_id = gacha_opt.as_ref().map(master_id).unwrap_or(1);
    let roll_count = detail_opt
        .as_ref()
        .and_then(|d| {
            d.get("prize_count")
                .or_else(|| d.get("roll_count"))
                .and_then(|v| v.as_i64())
        })
        .unwrap_or(10)
        .clamp(1, 20) as usize;
    let fixed_count = detail_opt
        .as_ref()
        .and_then(|d| d.get("fixed_prize_count").and_then(|v| v.as_i64()))
        .unwrap_or(1) as usize;

    let mut state_rec = st
        .db
        .get_gacha_user_state(uid, gacha_id)
        .ok()
        .flatten()
        .unwrap_or(GachaUserStateRecord {
            user_id: uid,
            gacha_master_id: gacha_id,
            total_draws: 0,
            pity_count: 0,
            exchange_points: 0,
            daily_free_used_at: 0,
            reroll_results_json: "[]".to_string(),
            selected_things_json: "[]".to_string(),
            updated_at: 0,
        });
    let selected_ids: HashSet<i64> = serde_json::from_str::<Vec<i64>>(&state_rec.selected_things_json)
        .unwrap_or_default()
        .into_iter()
        .collect();
    let (_ct, pool) = build_gacha_pool(&st.masterdata, gacha_opt.as_ref(), &selected_ids).await;
    let drawn = draw_gacha_entries(&pool, roll_count, fixed_count);

    let saved: Vec<JsonValue> = drawn
        .iter()
        .map(|e| {
            json!({
                "thing_type": e.thing_type,
                "thing_id": e.thing_id,
                "quantity": e.quantity,
                "rarity": e.rarity_tier
            })
        })
        .collect();
    state_rec.reroll_results_json = serde_json::to_string(&saved).unwrap_or_else(|_| "[]".to_string());
    state_rec.updated_at = now_micros();
    let _ = st.db.upsert_gacha_user_state(&state_rec);

    let schema = Schema::get();
    let gacha_things: Vec<MpValue> = drawn
        .iter()
        .map(|e| {
            let rt = to_wire_model(
                "ReceivedThing",
                &json!({
                    "type": e.thing_type,
                    "id_": e.thing_id,
                    "quantity": e.quantity,
                    "original_type": JsonValue::Null,
                    "original_id": JsonValue::Null,
                    "after_phase": JsonValue::Null,
                    "sent_inbox": false
                }),
                schema,
            );
            MpValue::Array(vec![
                MpValue::Array(vec![rt]),
                MpValue::Array(Vec::new()),
                MpValue::from(0),
            ])
        })
        .collect();
    common_response(
        &cfg.feature_maintenance_flags,
        build_gacha_roll_wire(gacha_id, gacha_things),
        Vec::new(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
    )
}

async fn gachas_reroll_results(
    State(st): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<GachaQuery>,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_model(&cfg, "GachaRollResult", &json!({}), Vec::new());
    };
    let detail_id = q.gachaDetailMasterId.unwrap_or(1);
    let (gacha_opt, _) = find_gacha_and_detail(&st.masterdata, detail_id).await;
    let gacha_id = gacha_opt.as_ref().map(master_id).unwrap_or(1);

    let saved: Vec<JsonValue> = st
        .db
        .get_gacha_user_state(uid, gacha_id)
        .ok()
        .flatten()
        .and_then(|s| serde_json::from_str(&s.reroll_results_json).ok())
        .unwrap_or_default();
    let schema = Schema::get();
    let gacha_things: Vec<MpValue> = saved
        .iter()
        .map(|e| {
            let rt = to_wire_model(
                "ReceivedThing",
                &json!({
                    "type": e.get("thing_type").and_then(|v| v.as_i64()).unwrap_or(2),
                    "id_": e.get("thing_id").and_then(|v| v.as_i64()).unwrap_or(0),
                    "quantity": e.get("quantity").and_then(|v| v.as_i64()).unwrap_or(1),
                    "original_type": JsonValue::Null,
                    "original_id": JsonValue::Null,
                    "after_phase": JsonValue::Null,
                    "sent_inbox": false
                }),
                schema,
            );
            MpValue::Array(vec![
                MpValue::Array(vec![rt]),
                MpValue::Array(Vec::new()),
                MpValue::from(0),
            ])
        })
        .collect();
    common_response(
        &cfg.feature_maintenance_flags,
        build_gacha_roll_wire(gacha_id, gacha_things),
        Vec::new(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
    )
}

async fn gachas_decide_reroll(
    State(st): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<GachaQuery>,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_bool(&cfg, false, Vec::new());
    };
    let detail_id = q.gachaDetailMasterId.unwrap_or(1);
    let (gacha_opt, _) = find_gacha_and_detail(&st.masterdata, detail_id).await;
    let gacha_id = gacha_opt.as_ref().map(master_id).unwrap_or(1);

    let mut state_rec = st
        .db
        .get_gacha_user_state(uid, gacha_id)
        .ok()
        .flatten()
        .unwrap_or(GachaUserStateRecord {
            user_id: uid,
            gacha_master_id: gacha_id,
            total_draws: 0,
            pity_count: 0,
            exchange_points: 0,
            daily_free_used_at: 0,
            reroll_results_json: "[]".to_string(),
            selected_things_json: "[]".to_string(),
            updated_at: 0,
        });
    let saved: Vec<JsonValue> =
        serde_json::from_str(&state_rec.reroll_results_json).unwrap_or_default();
    let things: Vec<(i64, i64, i64)> = saved
        .iter()
        .filter_map(|e| {
            let tt = e.get("thing_type").and_then(|v| v.as_i64())?;
            let tid = e.get("thing_id").and_then(|v| v.as_i64())?;
            let qty = e.get("quantity").and_then(|v| v.as_i64()).unwrap_or(1);
            Some((tt, tid, qty))
        })
        .collect();
    if !things.is_empty() {
        let _ = grant_things(&st.db, &st.masterdata, uid, &things).await;
        let now = now_micros();
        let _ = st.db.add_gacha_history(
            uid,
            gacha_id,
            things.len() as i64,
            &state_rec.reroll_results_json,
            now,
        );
        state_rec.total_draws += things.len() as i64;
        state_rec.reroll_results_json = "[]".to_string();
        state_rec.updated_at = now;
        let _ = st.db.upsert_gacha_user_state(&state_rec);
    }
    let _ = st.db.upsert_user_object(
        uid,
        "GachaReRoll",
        gacha_id,
        &json!({ "id": gacha_id, "gachaMasterId": gacha_id, "rollCount": state_rec.total_draws, "isDecided": true }),
    );
    let present = build_present(
        &st.db,
        uid,
        &[
            PresentSpec::All("Character"),
            PresentSpec::All("CharacterBase"),
            PresentSpec::All("Poster"),
            PresentSpec::All("GachaReRoll"),
        ],
    )
    .unwrap_or_default();
    resp_bool(&cfg, true, present)
}

async fn gachas_histories(
    State(st): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<GachaQuery>,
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
    let rows = st.db.list_gacha_histories(uid, 50).unwrap_or_default();
    let gachas = st.masterdata.get_table("GachaMaster").await;
    let card_types: HashMap<i64, i64> = gachas
        .iter()
        .filter_map(|g| Some((master_id(g), g.get("card_type").and_then(|v| v.as_i64())?)))
        .collect();
    let schema = Schema::get();
    let mut out: Vec<MpValue> = Vec::new();
    for h in rows {
        let gacha_card_type = card_types.get(&h.gacha_master_id).copied().unwrap_or(1);
        let items: Vec<JsonValue> =
            serde_json::from_str(&h.results_json).unwrap_or_default();
        for item in items {
            let thing_id = item.get("thing_id").and_then(|v| v.as_i64()).unwrap_or(0);
            if thing_id <= 0 {
                continue;
            }
            let item_card_type = match item.get("thing_type").and_then(|v| v.as_i64()).unwrap_or(0) {
                2 => 1, // Character
                3 => 2, // Poster
                _ => gacha_card_type,
            };
            if let Some(ct) = q.cardType {
                if item_card_type != ct {
                    continue;
                }
            }
            out.push(to_wire_model(
                "GachaHistoryResult",
                &json!({
                    "master_id": thing_id,
                    "created_at": h.created_at
                }),
                schema,
            ));
            if out.len() >= 100 {
                break;
            }
        }
        if out.len() >= 100 {
            break;
        }
    }
    common_response(
        &cfg.feature_maintenance_flags,
        MpValue::Array(out),
        Vec::new(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
    )
}

async fn gachas_char_lineup(
    State(st): State<AppState>,
    Path(gacha_id): Path<i64>,
) -> Response {
    let cfg = st.config.read().await.clone();
    let gachas = st.masterdata.get_table("GachaMaster").await;
    let gacha = gachas.into_iter().find(|g| master_id(g) == gacha_id);
    let (_ct, pool) = build_gacha_pool(&st.masterdata, gacha.as_ref(), &HashSet::new()).await;

    let mut by_tier: HashMap<i64, Vec<&PoolEntry>> = HashMap::new();
    for e in &pool {
        by_tier.entry(e.rarity_tier).or_default().push(e);
    }
    let tier_rate = |tier: i64, fixed: bool| -> f64 {
        match (tier, fixed) {
            (4, _) => 3.0,
            (3, true) => 97.0,
            (3, false) => 12.0,
            (2, false) => 85.0,
            _ => 0.0,
        }
    };
    let mut normal_items = Vec::new();
    let mut fixed_items = Vec::new();
    for (tier, list) in &by_tier {
        let count = list.len().max(1) as f64;
        let np = tier_rate(*tier, false) / count;
        let fp = tier_rate(*tier, true) / count;
        for e in list {
            if np > 0.0 {
                normal_items.push(json!({ "id_": e.thing_id, "probability": np }));
            }
            if fp > 0.0 {
                fixed_items.push(json!({ "id_": e.thing_id, "probability": fp }));
            }
        }
    }
    resp_model(
        &cfg,
        "CharacterLineupResult",
        &json!({
            "normal_probabilities": [
                { "rarity": 4, "probability": 3.0 },
                { "rarity": 3, "probability": 12.0 },
                { "rarity": 2, "probability": 85.0 }
            ],
            "fixed_probabilities": [
                { "rarity": 4, "probability": 3.0 },
                { "rarity": 3, "probability": 97.0 }
            ],
            "normal_lineup_items": normal_items,
            "fixed_lineup_items": fixed_items
        }),
        Vec::new(),
    )
}

async fn gachas_poster_lineup(
    State(st): State<AppState>,
    Path(gacha_id): Path<i64>,
) -> Response {
    let cfg = st.config.read().await.clone();
    let gachas = st.masterdata.get_table("GachaMaster").await;
    let gacha = gachas.into_iter().find(|g| master_id(g) == gacha_id);
    let (_ct, pool) = build_gacha_pool(&st.masterdata, gacha.as_ref(), &HashSet::new()).await;

    let mut by_tier: HashMap<i64, Vec<&PoolEntry>> = HashMap::new();
    for e in &pool {
        by_tier.entry(e.rarity_tier).or_default().push(e);
    }
    let tier_rate = |tier: i64, fixed: bool| -> f64 {
        match (tier, fixed) {
            (4, _) => 3.0,
            (3, true) => 97.0,
            (3, false) => 12.0,
            (2, false) => 85.0,
            _ => 0.0,
        }
    };
    let mut normal_items = Vec::new();
    let mut fixed_items = Vec::new();
    for (tier, list) in &by_tier {
        let count = list.len().max(1) as f64;
        let np = tier_rate(*tier, false) / count;
        let fp = tier_rate(*tier, true) / count;
        for e in list {
            if np > 0.0 {
                normal_items.push(json!({ "id_": e.thing_id, "probability": np }));
            }
            if fp > 0.0 {
                fixed_items.push(json!({ "id_": e.thing_id, "probability": fp }));
            }
        }
    }
    resp_model(
        &cfg,
        "PosterLineupResult",
        &json!({
            "normal_probabilities": [
                { "rarity": 3, "probability": 3.0 },
                { "rarity": 2, "probability": 12.0 },
                { "rarity": 1, "probability": 85.0 }
            ],
            "fixed_probabilities": [
                { "rarity": 3, "probability": 3.0 },
                { "rarity": 2, "probability": 97.0 }
            ],
            "normal_lineup_items": normal_items,
            "fixed_lineup_items": fixed_items
        }),
        Vec::new(),
    )
}

async fn gachas_selected_things(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(gacha_id): Path<i64>,
) -> Response {
    let cfg = st.config.read().await.clone();
    let ids: Vec<i64> = current_user_id(&headers, &cfg.jwt_secret)
        .and_then(|uid| st.db.get_gacha_user_state(uid, gacha_id).ok().flatten())
        .and_then(|s| serde_json::from_str(&s.selected_things_json).ok())
        .unwrap_or_default();
    resp_model(
        &cfg,
        "GachaSelectedThingsResult",
        &json!({ "selected_gacha_thing_ids": ids }),
        Vec::new(),
    )
}

async fn gachas_set_selected_things(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(gacha_id): Path<i64>,
    body: Bytes,
) -> Response {
    let cfg = st.config.read().await.clone();
    let payload = decode_payload(&body, "SetSelectedThingsPayload").await;
    let ids: Vec<i64> = payload
        .get("gacha_thing_ids")
        .and_then(|v| v.as_array())
        .map(|arr| arr.iter().filter_map(|x| x.as_i64()).collect())
        .unwrap_or_default();
    if let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) {
        let now = now_micros();
        let mut rec = st
            .db
            .get_gacha_user_state(uid, gacha_id)
            .ok()
            .flatten()
            .unwrap_or(GachaUserStateRecord {
                user_id: uid,
                gacha_master_id: gacha_id,
                total_draws: 0,
                pity_count: 0,
                exchange_points: 0,
                daily_free_used_at: 0,
                reroll_results_json: "[]".to_string(),
                selected_things_json: "[]".to_string(),
                updated_at: now,
            });
        rec.selected_things_json = serde_json::to_string(&ids).unwrap_or_else(|_| "[]".to_string());
        rec.updated_at = now;
        let _ = st.db.upsert_gacha_user_state(&rec);
        let _ = st.db.upsert_user_object(
            uid,
            "GachaSelectedThing",
            gacha_id,
            &json!({ "id": gacha_id, "gachaMasterId": gacha_id, "gachaThingIds": ids }),
        );
    }
    resp_model(
        &cfg,
        "GachaSelectedThingsResult",
        &json!({ "selected_gacha_thing_ids": ids }),
        Vec::new(),
    )
}

// ---- Shops ----

#[derive(Deserialize, Default)]
#[allow(non_snake_case)]
struct PermMarketQuery {
    permanentMarketThingMasterId: Option<i64>,
    quantity: Option<i64>,
}

async fn deduct_cost(db: &Db, uid: i64, req_type: i64, req_id: i64, req_qty: i64) -> bool {
    if req_qty <= 0 {
        return true;
    }
    match req_type {
        12 => pay_coin(db, uid, req_qty).unwrap_or(false),
        13 => pay_jewel(db, uid, req_qty).unwrap_or(false),
        1 => pay_item(db, uid, req_id, req_qty).unwrap_or(false),
        _ => true,
    }
}

async fn shops_exchange_music(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(music_id): Path<i64>,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_bool(&cfg, false, Vec::new());
    };
    let _ = pay_item(&st.db, uid, 130001, 1);
    let (received, _) = grant_things(&st.db, &st.masterdata, uid, &[(14, music_id, 1)])
        .await
        .unwrap_or_default();
    let present = build_present(
        &st.db,
        uid,
        &[PresentSpec::All("Music"), PresentSpec::All("Item")],
    )
    .unwrap_or_default();
    let wire = received.into_iter().next().unwrap_or(MpValue::Nil);
    common_response(
        &cfg.feature_maintenance_flags,
        wire,
        Vec::new(),
        present,
        Vec::new(),
        Vec::new(),
    )
}

async fn shops_exchange_music_score(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(live_id): Path<i64>,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_bool(&cfg, false, Vec::new());
    };
    let lives = st.masterdata.get_table("LiveMaster").await;
    let music_id = lives
        .iter()
        .find(|l| master_id(l) == live_id)
        .and_then(|l| l.get("music_master_id").and_then(|v| v.as_i64()))
        .unwrap_or(0);
    if music_id > 0 {
        let mut musics = st.db.get_user_objects(uid, "Music").unwrap_or_default();
        if let Some(m) = musics
            .iter_mut()
            .find(|x| x.get("musicMasterId").and_then(|v| v.as_i64()) == Some(music_id))
        {
            let rid = m.get("id").and_then(|v| v.as_i64()).unwrap_or(1);
            m.as_object_mut()
                .unwrap()
                .insert("olivierReleaseStatus".to_string(), json!(3));
            let _ = st.db.upsert_user_object(uid, "Music", rid, m);
        }
    }
    let present = build_present(&st.db, uid, &[PresentSpec::All("Music")]).unwrap_or_default();
    resp_bool(&cfg, true, present)
}

async fn apply_shop_thing_exchange(
    st: &AppState,
    uid: i64,
    thing_id: i64,
    qty: i64,
    shop_things: &[JsonValue],
) -> (Vec<MpValue>, HashSet<String>) {
    let q = qty.max(1);
    if let Some(st_master) = shop_things.iter().find(|x| master_id(x) == thing_id) {
        let req_item = st_master
            .get("required_item_master_id")
            .and_then(|v| v.as_i64())
            .unwrap_or(0);
        let req_qty = st_master
            .get("required_quantity")
            .and_then(|v| v.as_i64())
            .unwrap_or(0)
            * q;
        if req_item > 0 && req_qty > 0 {
            let _ = pay_item(&st.db, uid, req_item, req_qty);
        }
        let tt = st_master.get("thing_type").and_then(|v| v.as_i64()).unwrap_or(1);
        let ti = st_master.get("thing_id").and_then(|v| v.as_i64()).unwrap_or(0);
        let tq = st_master
            .get("thing_quantity")
            .and_then(|v| v.as_i64())
            .unwrap_or(1)
            * q;
        return grant_things(&st.db, &st.masterdata, uid, &[(tt, ti, tq)])
            .await
            .unwrap_or_default();
    }
    (Vec::new(), HashSet::new())
}

async fn shops_exchange_thing(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path((thing_id, qty)): Path<(i64, i64)>,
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
    let shop_things = st.masterdata.get_table("ExchangeShopThingMaster").await;
    let (received, mut updated) =
        apply_shop_thing_exchange(&st, uid, thing_id, qty, &shop_things).await;
    updated.insert("Item".to_string());
    let specs: Vec<PresentSpec<'_>> = updated.iter().map(|s| PresentSpec::All(s.as_str())).collect();
    let present = build_present(&st.db, uid, &specs).unwrap_or_default();
    common_response(
        &cfg.feature_maintenance_flags,
        MpValue::Array(received),
        Vec::new(),
        present,
        Vec::new(),
        Vec::new(),
    )
}

async fn shops_exchange_things(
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
    let shop_things = st.masterdata.get_table("ExchangeShopThingMaster").await;
    let schema = Schema::get();
    let mut all_received = Vec::new();
    let mut all_updated = HashSet::new();
    if let Ok(MpValue::Array(arr)) = unpack_request(&body) {
        for entry in arr {
            let p = from_wire_model("ExchangeShopThingPayload", &entry, schema);
            let tid = p
                .get("m_exchange_shop_thing_id")
                .and_then(|v| v.as_i64())
                .unwrap_or(0);
            let qty = p.get("quantity").and_then(|v| v.as_i64()).unwrap_or(1);
            if tid > 0 {
                let (rec, upd) =
                    apply_shop_thing_exchange(&st, uid, tid, qty, &shop_things).await;
                all_received.extend(rec);
                all_updated.extend(upd);
            }
        }
    }
    all_updated.insert("Item".to_string());
    let specs: Vec<PresentSpec<'_>> = all_updated
        .iter()
        .map(|s| PresentSpec::All(s.as_str()))
        .collect();
    let present = build_present(&st.db, uid, &specs).unwrap_or_default();
    common_response(
        &cfg.feature_maintenance_flags,
        MpValue::Array(all_received),
        Vec::new(),
        present,
        Vec::new(),
        Vec::new(),
    )
}

async fn shops_exchange_perm(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Query(q): Query<PermMarketQuery>,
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
    let perm_id = q.permanentMarketThingMasterId.unwrap_or(id);
    let qty = q.quantity.unwrap_or(1).max(1);
    let perms = st.masterdata.get_table("PermanentMarketThingMaster").await;
    let mut received = Vec::new();
    let mut updated = HashSet::new();
    if let Some(pm) = perms.into_iter().find(|x| master_id(x) == perm_id) {
        let req_type = pm.get("required_thing_type").and_then(|v| v.as_i64()).unwrap_or(12);
        let req_id = pm.get("required_thing_id").and_then(|v| v.as_i64()).unwrap_or(0);
        let req_qty = pm.get("required_thing_quantity").and_then(|v| v.as_i64()).unwrap_or(0) * qty;
        let _ = deduct_cost(&st.db, uid, req_type, req_id, req_qty).await;

        let tt = pm.get("thing_type").and_then(|v| v.as_i64()).unwrap_or(1);
        let ti = pm.get("thing_id").and_then(|v| v.as_i64()).unwrap_or(0);
        let tq = pm.get("thing_quantity").and_then(|v| v.as_i64()).unwrap_or(1) * qty;
        (received, updated) = grant_things(&st.db, &st.masterdata, uid, &[(tt, ti, tq)])
            .await
            .unwrap_or_default();

        let existing = st.db.get_user_objects(uid, "PermanentMarketThing").unwrap_or_default();
        let mut row = existing
            .into_iter()
            .find(|r| r.get("permanentMarketThingMasterId").and_then(|v| v.as_i64()) == Some(perm_id))
            .unwrap_or_else(|| json!({ "id": perm_id, "permanentMarketThingMasterId": perm_id, "purchaseCount": 0 }));
        let prev_cnt = row.get("purchaseCount").and_then(|v| v.as_i64()).unwrap_or(0);
        row.as_object_mut().unwrap().insert("purchaseCount".to_string(), json!(prev_cnt + qty));
        let rid = row.get("id").and_then(|v| v.as_i64()).unwrap_or(perm_id);
        let _ = st.db.upsert_user_object(uid, "PermanentMarketThing", rid, &row);
        updated.insert("PermanentMarketThing".to_string());
    }
    updated.insert("Currency".to_string());
    updated.insert("Item".to_string());
    let specs: Vec<PresentSpec<'_>> = updated.iter().map(|s| PresentSpec::All(s.as_str())).collect();
    let present = build_present(&st.db, uid, &specs).unwrap_or_default();
    common_response(
        &cfg.feature_maintenance_flags,
        MpValue::Array(received),
        Vec::new(),
        present,
        Vec::new(),
        Vec::new(),
    )
}

async fn generate_market_slots(masterdata: &MasterDataStore) -> Vec<JsonValue> {
    let frame_things = masterdata.get_table("MarketFrameThingMaster").await;
    let mut rng = rand::thread_rng();
    let mut slots = Vec::new();
    if frame_things.is_empty() {
        for i in 1..=6 {
            slots.push(json!({
                "frame_number": i,
                "market_frame_thing_master_id": i,
                "has_purchased": false,
                "discount_percent": 0
            }));
        }
        return slots;
    }
    let chosen: Vec<&JsonValue> = frame_things.choose_multiple(&mut rng, 6.min(frame_things.len())).collect();
    for (idx, item) in chosen.into_iter().enumerate() {
        slots.push(json!({
            "frame_number": (idx + 1) as i64,
            "market_frame_thing_master_id": master_id(item),
            "has_purchased": false,
            "discount_percent": 0
        }));
    }
    slots
}

async fn ensure_or_refresh_market(st: &AppState, uid: i64, force_jewel_refresh: bool) -> (Vec<JsonValue>, i64) {
    let now = now_micros();
    let reset = most_recent_reset_micros(now);
    let mut market_obj = st
        .db
        .get_user_object(uid, "Market", uid)
        .ok()
        .flatten()
        .unwrap_or_else(|| json!({ "id": uid, "lastRefreshedAt": 0, "refreshTimes": 0 }));
    let last = market_obj.get("lastRefreshedAt").and_then(|v| v.as_i64()).unwrap_or(0);
    let mut refresh_times = market_obj.get("refreshTimes").and_then(|v| v.as_i64()).unwrap_or(0);
    let mut slots: Vec<JsonValue> = st
        .db
        .get_user_kv(uid, "daily_market_slots")
        .ok()
        .flatten()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();

    if last < reset || slots.is_empty() || force_jewel_refresh {
        if last < reset {
            refresh_times = 0;
        } else if force_jewel_refresh {
            refresh_times += 1;
        }
        slots = generate_market_slots(&st.masterdata).await;
        if let Some(m) = market_obj.as_object_mut() {
            m.insert("lastRefreshedAt".to_string(), json!(now));
            m.insert("refreshTimes".to_string(), json!(refresh_times));
        }
        let _ = st.db.upsert_user_object(uid, "Market", uid, &market_obj);
        let _ = st.db.set_user_kv(
            uid,
            "daily_market_slots",
            &serde_json::to_string(&slots).unwrap_or_else(|_| "[]".to_string()),
        );
    }
    let next_jewel = 50 * (refresh_times + 1);
    (slots, next_jewel)
}

async fn shops_get_market(State(st): State<AppState>, headers: HeaderMap) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_model(&cfg, "MarketResult", &json!({ "things": [], "required_jewel_for_refresh": 50 }), Vec::new());
    };
    let (slots, req_jewel) = ensure_or_refresh_market(&st, uid, false).await;
    let present = build_present(&st.db, uid, &[PresentSpec::All("Market")]).unwrap_or_default();
    resp_model(
        &cfg,
        "MarketResult",
        &json!({ "things": slots, "required_jewel_for_refresh": req_jewel }),
        present,
    )
}

async fn shops_refresh_market(State(st): State<AppState>, headers: HeaderMap) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_model(&cfg, "MarketResult", &json!({ "things": [], "required_jewel_for_refresh": 50 }), Vec::new());
    };
    let _ = pay_jewel(&st.db, uid, 50);
    let (slots, req_jewel) = ensure_or_refresh_market(&st, uid, true).await;
    let present = build_present(
        &st.db,
        uid,
        &[PresentSpec::All("Market"), PresentSpec::All("Currency"), PresentSpec::All("User")],
    )
    .unwrap_or_default();
    resp_model(
        &cfg,
        "MarketResult",
        &json!({ "things": slots, "required_jewel_for_refresh": req_jewel }),
        present,
    )
}

async fn exchange_market_numbers(st: &AppState, uid: i64, numbers: &[i64]) -> (Vec<MpValue>, HashSet<String>) {
    let (mut slots, _) = ensure_or_refresh_market(st, uid, false).await;
    let frame_things = st.masterdata.get_table("MarketFrameThingMaster").await;
    let mut all_received = Vec::new();
    let mut all_updated = HashSet::new();
    let mut changed = false;

    for &num in numbers {
        if let Some(slot) = slots
            .iter_mut()
            .find(|s| s.get("frame_number").and_then(|v| v.as_i64()) == Some(num))
        {
            if slot.get("has_purchased").and_then(|v| v.as_bool()).unwrap_or(false) {
                continue;
            }
            let mft_id = slot
                .get("market_frame_thing_master_id")
                .and_then(|v| v.as_i64())
                .unwrap_or(0);
            if let Some(mft) = frame_things.iter().find(|x| master_id(x) == mft_id) {
                let req_type = mft.get("required_thing_type").and_then(|v| v.as_i64()).unwrap_or(12);
                let req_id = mft.get("required_thing_id").and_then(|v| v.as_i64()).unwrap_or(0);
                let req_qty = mft.get("required_thing_quantity").and_then(|v| v.as_i64()).unwrap_or(0);
                let _ = deduct_cost(&st.db, uid, req_type, req_id, req_qty).await;

                let tt = mft.get("thing_type").and_then(|v| v.as_i64()).unwrap_or(1);
                let ti = mft.get("thing_id").and_then(|v| v.as_i64()).unwrap_or(0);
                let tq = mft.get("thing_quantity").and_then(|v| v.as_i64()).unwrap_or(1);
                let (rec, upd) = grant_things(&st.db, &st.masterdata, uid, &[(tt, ti, tq)])
                    .await
                    .unwrap_or_default();
                all_received.extend(rec);
                all_updated.extend(upd);
            }
            slot.as_object_mut().unwrap().insert("has_purchased".to_string(), json!(true));
            changed = true;
        }
    }
    if changed {
        let _ = st.db.set_user_kv(
            uid,
            "daily_market_slots",
            &serde_json::to_string(&slots).unwrap_or_else(|_| "[]".to_string()),
        );
    }
    (all_received, all_updated)
}

async fn shops_exchange_market(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(num): Path<i64>,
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
    let (rec, mut upd) = exchange_market_numbers(&st, uid, &[num]).await;
    upd.insert("Currency".to_string());
    upd.insert("Item".to_string());
    let specs: Vec<PresentSpec<'_>> = upd.iter().map(|s| PresentSpec::All(s.as_str())).collect();
    let present = build_present(&st.db, uid, &specs).unwrap_or_default();
    common_response(
        &cfg.feature_maintenance_flags,
        MpValue::Array(rec),
        Vec::new(),
        present,
        Vec::new(),
        Vec::new(),
    )
}

async fn shops_exchange_market_multi(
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
    let nums: Vec<i64> = match unpack_request(&body) {
        Ok(MpValue::Array(arr)) => arr.iter().filter_map(|v| v.as_i64()).collect(),
        _ => Vec::new(),
    };
    let (rec, mut upd) = exchange_market_numbers(&st, uid, &nums).await;
    upd.insert("Currency".to_string());
    upd.insert("Item".to_string());
    let specs: Vec<PresentSpec<'_>> = upd.iter().map(|s| PresentSpec::All(s.as_str())).collect();
    let present = build_present(&st.db, uid, &specs).unwrap_or_default();
    common_response(
        &cfg.feature_maintenance_flags,
        MpValue::Array(rec),
        Vec::new(),
        present,
        Vec::new(),
        Vec::new(),
    )
}

async fn shops_purchase(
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
    let payload = decode_payload(&body, "PurchaseItemPayload").await;
    let item_id = payload
        .get("m_jewel_shop_item_id")
        .and_then(|v| v.as_i64())
        .unwrap_or(0);
    let items = st.masterdata.get_table("JewelShopItemMaster").await;
    let mut to_grant = Vec::new();
    if let Some(m) = items.into_iter().find(|x| master_id(x) == item_id) {
        let p_type = m.get("purchase_type").and_then(|v| v.as_i64()).unwrap_or(0);
        let p_val = m.get("purchase_value").and_then(|v| v.as_i64()).unwrap_or(0);
        if p_type == 1 {
            let _ = pay_jewel(&st.db, uid, p_val);
        } else if p_type == 2 {
            let _ = pay_coin(&st.db, uid, p_val);
        }
        let give_paid = m.get("give_paid_jewel").and_then(|v| v.as_i64()).unwrap_or(0);
        if give_paid > 0 {
            to_grant.push((13, 0, give_paid));
        }
        if let Some(lineup) = m.get("lineup").and_then(|v| v.as_array()) {
            for t in lineup {
                let tt = t.get("thing_type").and_then(|v| v.as_i64()).unwrap_or(1);
                let ti = t.get("thing_id").and_then(|v| v.as_i64()).unwrap_or(0);
                let tq = t.get("thing_quantity").and_then(|v| v.as_i64()).unwrap_or(1);
                to_grant.push((tt, ti, tq));
            }
        }
    }
    let (rec, mut upd) = grant_things(&st.db, &st.masterdata, uid, &to_grant)
        .await
        .unwrap_or_default();
    let existing = st.db.get_user_objects(uid, "JewelShop").unwrap_or_default();
    let mut js = existing
        .into_iter()
        .find(|r| r.get("jewelShopItemMasterId").and_then(|v| v.as_i64()) == Some(item_id))
        .unwrap_or_else(|| json!({ "id": item_id, "jewelShopItemMasterId": item_id, "purchaseCount": 0, "totalPurchaseCount": 0, "rePurchaseDate": now_micros() }));
    let pc = js.get("purchaseCount").and_then(|v| v.as_i64()).unwrap_or(0);
    let tc = js.get("totalPurchaseCount").and_then(|v| v.as_i64()).unwrap_or(0);
    let obj = js.as_object_mut().unwrap();
    obj.insert("purchaseCount".to_string(), json!(pc + 1));
    obj.insert("totalPurchaseCount".to_string(), json!(tc + 1));
    obj.insert("rePurchaseDate".to_string(), json!(now_micros()));
    let rid = obj.get("id").and_then(|v| v.as_i64()).unwrap_or(item_id);
    let _ = st.db.upsert_user_object(uid, "JewelShop", rid, &js);
    upd.insert("JewelShop".to_string());
    upd.insert("Currency".to_string());
    let specs: Vec<PresentSpec<'_>> = upd.iter().map(|s| PresentSpec::All(s.as_str())).collect();
    let present = build_present(&st.db, uid, &specs).unwrap_or_default();
    common_response(
        &cfg.feature_maintenance_flags,
        MpValue::Array(rec),
        Vec::new(),
        present,
        Vec::new(),
        Vec::new(),
    )
}

async fn shops_viewed(
    State(st): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = st.config.read().await.clone();
    if let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) {
        let payload = decode_payload(&body, "UpdateLastViewedAtPayload").await;
        let now = now_micros();
        let cats = payload
            .get("viewed_shop_category_types")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        for c in cats {
            if let Some(cat) = c.as_i64() {
                let _ = st.db.upsert_user_object(
                    uid,
                    "ViewedShop",
                    cat,
                    &json!({
                        "id": cat,
                        "exchangeShopMasterId": JsonValue::Null,
                        "lastViewedAt": now,
                        "viewedShopCategory": cat
                    }),
                );
            }
        }
        let present = build_present(&st.db, uid, &[PresentSpec::All("ViewedShop")]).unwrap_or_default();
        return resp_bool(&cfg, true, present);
    }
    resp_bool(&cfg, true, Vec::new())
}

async fn shops_view_page(State(st): State<AppState>) -> Response {
    let cfg = st.config.read().await;
    resp_model(
        &cfg,
        "ViewShopResult",
        &json!({ "converted_things": [] }),
        Vec::new(),
    )
}

// ---- Episodes & Scene Bins ----

async fn episodes_scene_bin(
    State(st): State<AppState>,
    Path(filename): Path<String>,
) -> Response {
    if !filename.ends_with(".bin") {
        return StatusCode::NOT_FOUND.into_response();
    }
    let name = &filename[..filename.len() - 4];
    let Some((id_str, _)) = name.split_once('_') else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let schema = Schema::get();
    if schema.episode_bin_hashes.get(id_str).map(String::as_str) != Some(name) {
        return StatusCode::NOT_FOUND.into_response();
    }
    let entry = st
        .streamer
        .lookup_exact("scenes", "shared", &format!("{id_str}.json"))
        .ok()
        .flatten()
        .or_else(|| {
            st.streamer
                .lookup_exact("scenes", "shared", &filename)
                .ok()
                .flatten()
        });

    let Some(entry) = entry else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let Ok(raw) = st.streamer.read_all_bytes(&entry).await else {
        return StatusCode::BAD_GATEWAY.into_response();
    };
    let body = if entry.rel_path.ends_with(".json") {
        let Ok(json_val) = serde_json::from_slice::<JsonValue>(&raw) else {
            return StatusCode::BAD_GATEWAY.into_response();
        };
        let details = json_val
            .get("EpisodeDetail")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        let packed: Vec<MpValue> = details
            .iter()
            .map(|d| to_wire_model("EpisodeDetailResult", d, schema))
            .collect();
        pack_mp(&MpValue::Array(packed))
    } else {
        raw
    };
    let mut headers = HeaderMap::new();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/octet-stream"),
    );
    headers.insert(
        header::CONTENT_LENGTH,
        HeaderValue::from_str(&body.len().to_string()).unwrap(),
    );
    (StatusCode::OK, headers, body).into_response()
}

async fn episodes_read(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(eid): Path<i64>,
) -> Response {
    handle_episode_read(st, headers, eid, false).await
}

async fn episodes_read_all(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(eid): Path<i64>,
) -> Response {
    handle_episode_read(st, headers, eid, true).await
}

async fn handle_episode_read(
    st: AppState,
    headers: HeaderMap,
    eid: i64,
    read_all: bool,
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
    let existing = st.db.get_user_object(uid, "Episode", eid).ok().flatten();
    if existing.is_none() {
        let _ = st.db.upsert_user_object(
            uid,
            "Episode",
            eid,
            &json!({ "id": eid, "userId": uid, "episodeMasterId": eid, "hasReadAll": read_all }),
        );
    } else if read_all {
        let mut row = existing.unwrap();
        row.as_object_mut()
            .unwrap()
            .insert("hasReadAll".to_string(), json!(true));
        let _ = st.db.upsert_user_object(uid, "Episode", eid, &row);
    }
    let (received, _) = grant_things(&st.db, &st.masterdata, uid, &[(13, 0, 50)])
        .await
        .unwrap_or_default();
    let present = build_present(
        &st.db,
        uid,
        &[PresentSpec::Ids("Episode", vec![eid]), PresentSpec::All("Currency")],
    )
    .unwrap_or_default();
    common_response(
        &cfg.feature_maintenance_flags,
        MpValue::Array(received),
        Vec::new(),
        present,
        Vec::new(),
        Vec::new(),
    )
}

async fn episodes_details(
    State(st): State<AppState>,
    Path(eid): Path<i64>,
) -> Response {
    let cfg = st.config.read().await.clone();
    let schema = Schema::get();
    if let Some(bin_name) = schema.episode_bin_hashes.get(&eid.to_string()) {
        let uri = format!("https://assets-e.wds-stellarium.com/master-data/production/scenes/{bin_name}.bin");
        return resp_model(
            &cfg,
            "EpisodeResult",
            &json!({
                "episode_master_id": eid,
                "episode_details_uri": uri,
                "episode_details": []
            }),
            Vec::new(),
        );
    }
    resp_model(&cfg, "EpisodeResult", &json!({}), Vec::new())
}

// ---- Comics, Missions, Possessions, Inbox, Items ----

async fn comics_read(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(comic_ep_id): Path<i64>,
) -> Response {
    let cfg = st.config.read().await.clone();
    if let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) {
        let _ = st.db.upsert_user_object(
            uid,
            "Comic",
            comic_ep_id,
            &json!({ "id": comic_ep_id, "userId": uid, "comicEpisodeMasterId": comic_ep_id }),
        );
        let (received, _) = grant_things(&st.db, &st.masterdata, uid, &[(13, 0, 10)])
            .await
            .unwrap_or_default();
        let present = build_present(
            &st.db,
            uid,
            &[PresentSpec::Ids("Comic", vec![comic_ep_id]), PresentSpec::All("Currency")],
        )
        .unwrap_or_default();
        return common_response(
            &cfg.feature_maintenance_flags,
            MpValue::Array(received),
            Vec::new(),
            present,
            Vec::new(),
            Vec::new(),
        );
    }
    common_response(
        &cfg.feature_maintenance_flags,
        MpValue::Array(Vec::new()),
        Vec::new(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
    )
}

#[derive(Deserialize, Default)]
#[allow(non_snake_case)]
struct MissionQuery {
    missionCategory: Option<i64>,
    unit: Option<i64>,
}

fn mission_stage_rewards(
    mission_masters: &[JsonValue],
    mission_master_id: i64,
    stage_master_id: i64,
) -> (Vec<(i64, i64, i64)>, Option<i64>) {
    if let Some(mm) = mission_masters.iter().find(|m| master_id(m) == mission_master_id) {
        if let Some(stages) = mm.get("stages").and_then(|v| v.as_array()) {
            let idx = stages
                .iter()
                .position(|s| master_id(s) == stage_master_id)
                .unwrap_or(0);
            if let Some(stage) = stages.get(idx) {
                let mut rw = Vec::new();
                if let Some(r_arr) = stage.get("rewards").and_then(|v| v.as_array()) {
                    for r in r_arr {
                        let tt = r.get("thing_type").and_then(|v| v.as_i64()).unwrap_or(13);
                        let ti = r.get("thing_id").and_then(|v| v.as_i64()).unwrap_or(0);
                        let tq = r.get("thing_quantity").and_then(|v| v.as_i64()).unwrap_or(10);
                        rw.push((tt, ti, tq));
                    }
                }
                let next_stage = stages.get(idx + 1).map(master_id);
                return (rw, next_stage);
            }
        }
    }
    (vec![(13, 0, 50)], None)
}

async fn missions_receive(
    State(st): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<MissionQuery>,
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
    let mm_table = st.masterdata.get_table("MissionMaster").await;
    let cat_map: HashMap<i64, i64> = mm_table
        .iter()
        .filter_map(|m| Some((master_id(m), m.get("mission_category").and_then(|v| v.as_i64())?)))
        .collect();
    let missions = st.db.get_user_objects(uid, "Mission").unwrap_or_default();
    let mut to_grant = Vec::new();
    let mut updated_ids = Vec::new();

    for mut m in missions {
        let cleared = m.get("isCleared").and_then(|v| v.as_bool()).unwrap_or(false);
        let received = m.get("isRewardReceived").and_then(|v| v.as_bool()).unwrap_or(false);
        if !cleared || received {
            continue;
        }
        let mmid = m.get("missionMasterId").and_then(|v| v.as_i64()).unwrap_or(0);
        if let Some(cat) = q.missionCategory {
            if cat > 0 && cat_map.get(&mmid).copied().unwrap_or(cat) != cat {
                continue;
            }
        }
        let stage_id = m.get("currentMissionStageMasterId").and_then(|v| v.as_i64()).unwrap_or(0);
        let (rw, next_stage) = mission_stage_rewards(&mm_table, mmid, stage_id);
        to_grant.extend(rw);
        let rid = m.get("id").and_then(|v| v.as_i64()).unwrap_or(mmid);
        let obj = m.as_object_mut().unwrap();
        if let Some(ns) = next_stage {
            obj.insert("currentMissionStageMasterId".to_string(), json!(ns));
            obj.insert("isCleared".to_string(), json!(false));
            obj.insert("isRewardReceived".to_string(), json!(false));
        } else {
            obj.insert("isRewardReceived".to_string(), json!(true));
        }
        let _ = st.db.upsert_user_object(uid, "Mission", rid, &m);
        updated_ids.push(rid);
    }

    let pts: i64 = st
        .db
        .get_user_kv(uid, "mission_points")
        .ok()
        .flatten()
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    if !updated_ids.is_empty() {
        let _ = st.db.set_user_kv(uid, "mission_points", &(pts + updated_ids.len() as i64 * 10).to_string());
    }

    let (rec_mp, mut upd_types) = grant_things(&st.db, &st.masterdata, uid, &to_grant)
        .await
        .unwrap_or_default();
    if !updated_ids.is_empty() {
        upd_types.insert("Mission".to_string());
    }
    let specs: Vec<PresentSpec<'_>> = upd_types.iter().map(|s| PresentSpec::All(s.as_str())).collect();
    let present = build_present(&st.db, uid, &specs).unwrap_or_default();
    common_response(
        &cfg.feature_maintenance_flags,
        MpValue::Array(rec_mp),
        Vec::new(),
        present,
        Vec::new(),
        Vec::new(),
    )
}

async fn missions_receive_one(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(mission_id): Path<i64>,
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
    let mm_table = st.masterdata.get_table("MissionMaster").await;
    let missions = st.db.get_user_objects(uid, "Mission").unwrap_or_default();
    let mut to_grant = Vec::new();
    let mut updated_ids = Vec::new();

    if let Some(mut m) = missions.into_iter().find(|x| {
        x.get("id").and_then(|v| v.as_i64()) == Some(mission_id)
            || x.get("missionMasterId").and_then(|v| v.as_i64()) == Some(mission_id)
    }) {
        let mmid = m.get("missionMasterId").and_then(|v| v.as_i64()).unwrap_or(mission_id);
        let stage_id = m.get("currentMissionStageMasterId").and_then(|v| v.as_i64()).unwrap_or(0);
        let (rw, next_stage) = mission_stage_rewards(&mm_table, mmid, stage_id);
        to_grant.extend(rw);
        let rid = m.get("id").and_then(|v| v.as_i64()).unwrap_or(mission_id);
        let obj = m.as_object_mut().unwrap();
        if let Some(ns) = next_stage {
            obj.insert("currentMissionStageMasterId".to_string(), json!(ns));
            obj.insert("isCleared".to_string(), json!(false));
            obj.insert("isRewardReceived".to_string(), json!(false));
        } else {
            obj.insert("isCleared".to_string(), json!(true));
            obj.insert("isRewardReceived".to_string(), json!(true));
        }
        let _ = st.db.upsert_user_object(uid, "Mission", rid, &m);
        updated_ids.push(rid);
    }
    let (rec_mp, mut upd_types) = grant_things(&st.db, &st.masterdata, uid, &to_grant)
        .await
        .unwrap_or_default();
    if !updated_ids.is_empty() {
        upd_types.insert("Mission".to_string());
    }
    let specs: Vec<PresentSpec<'_>> = upd_types.iter().map(|s| PresentSpec::All(s.as_str())).collect();
    let present = build_present(&st.db, uid, &specs).unwrap_or_default();
    common_response(
        &cfg.feature_maintenance_flags,
        MpValue::Array(rec_mp),
        Vec::new(),
        present,
        Vec::new(),
        Vec::new(),
    )
}

async fn missions_exchange_point(
    State(st): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<MissionQuery>,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_bool(&cfg, false, Vec::new());
    };
    let unit = q.unit.unwrap_or(1).max(1);
    let pts: i64 = st
        .db
        .get_user_kv(uid, "mission_points")
        .ok()
        .flatten()
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    let _ = st
        .db
        .set_user_kv(uid, "mission_points", &(pts - unit * 100).max(0).to_string());
    let _ = grant_things(&st.db, &st.masterdata, uid, &[(13, 0, unit * 50)]).await;
    let present = build_present(&st.db, uid, &[PresentSpec::All("Currency"), PresentSpec::All("User")]).unwrap_or_default();
    resp_bool(&cfg, true, present)
}

async fn missions_pass_receive(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(pass_id): Path<i64>,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_model(&cfg, "MissionPassRewardsResult", &json!({ "mission_pass_rewards": [], "reward_result": JsonValue::Null }), Vec::new());
    };
    let passes = st.db.get_user_objects(uid, "MissionPass").unwrap_or_default();
    let mut pass = passes
        .into_iter()
        .find(|p| p.get("id").and_then(|v| v.as_i64()) == Some(pass_id) || p.get("missionPassMasterId").and_then(|v| v.as_i64()) == Some(pass_id))
        .unwrap_or_else(|| json!({ "id": pass_id, "missionPassMasterId": pass_id, "paid": false, "freeRewardReceivedPhase": 0, "spRewardReceivedPhase": 0, "terminated": false }));
    let rid = pass.get("id").and_then(|v| v.as_i64()).unwrap_or(pass_id);
    let prev_free = pass.get("freeRewardReceivedPhase").and_then(|v| v.as_i64()).unwrap_or(0);
    let next_free = prev_free + 1;
    let paid = pass.get("paid").and_then(|v| v.as_bool()).unwrap_or(false);
    pass.as_object_mut()
        .unwrap()
        .insert("freeRewardReceivedPhase".to_string(), json!(next_free));
    if paid {
        let prev_sp = pass.get("spRewardReceivedPhase").and_then(|v| v.as_i64()).unwrap_or(0);
        pass.as_object_mut()
            .unwrap()
            .insert("spRewardReceivedPhase".to_string(), json!(prev_sp + 1));
    }
    let _ = st.db.upsert_user_object(uid, "MissionPass", rid, &pass);
    let (rec_mp, mut upd_types) = grant_things(&st.db, &st.masterdata, uid, &[(13, 0, 50)])
        .await
        .unwrap_or_default();
    upd_types.insert("MissionPass".to_string());
    let specs: Vec<PresentSpec<'_>> = upd_types.iter().map(|s| PresentSpec::All(s.as_str())).collect();
    let present = build_present(&st.db, uid, &specs).unwrap_or_default();
    let schema = Schema::get();
    let mut res_wire = to_wire_model(
        "MissionPassRewardsResult",
        &json!({ "mission_pass_rewards": [], "reward_result": JsonValue::Null }),
        schema,
    );
    if let MpValue::Array(ref mut arr) = res_wire {
        if !arr.is_empty() {
            arr[0] = MpValue::Array(rec_mp);
        }
    }
    common_response(
        &cfg.feature_maintenance_flags,
        res_wire,
        Vec::new(),
        present,
        Vec::new(),
        Vec::new(),
    )
}

async fn receive_pickup_details(
    st: &AppState,
    uid: i64,
    pickup_id: i64,
    detail_ids: &[i64],
) -> (Vec<MpValue>, Vec<MpValue>) {
    let existing = st.db.get_user_objects(uid, "PickupCharacterMission").unwrap_or_default();
    let mut row = existing
        .into_iter()
        .find(|r| r.get("pickupCharacterMissionMasterId").and_then(|v| v.as_i64()) == Some(pickup_id))
        .unwrap_or_else(|| json!({ "id": pickup_id, "pickupCharacterMissionMasterId": pickup_id, "receivedDetailMasterIds": [] }));
    let mut rec_ids: Vec<i64> = row
        .get("receivedDetailMasterIds")
        .and_then(|v| v.as_array())
        .map(|a| a.iter().filter_map(|x| x.as_i64()).collect())
        .unwrap_or_default();
    let mut to_grant = Vec::new();
    let details_tbl = st.masterdata.get_table("PickupCharacterMissionDetailMaster").await;
    for &did in detail_ids {
        if !rec_ids.contains(&did) {
            rec_ids.push(did);
            if let Some(d) = details_tbl.iter().find(|x| master_id(x) == did) {
                if let Some(rws) = d.get("rewards").and_then(|v| v.as_array()) {
                    for r in rws {
                        let tt = r.get("thing_type").and_then(|v| v.as_i64()).unwrap_or(13);
                        let ti = r.get("thing_id").and_then(|v| v.as_i64()).unwrap_or(0);
                        let tq = r.get("thing_quantity").and_then(|v| v.as_i64()).unwrap_or(10);
                        to_grant.push((tt, ti, tq));
                    }
                    continue;
                }
            }
            to_grant.push((13, 0, 50));
        }
    }
    row.as_object_mut()
        .unwrap()
        .insert("receivedDetailMasterIds".to_string(), json!(rec_ids));
    let rid = row.get("id").and_then(|v| v.as_i64()).unwrap_or(pickup_id);
    let _ = st.db.upsert_user_object(uid, "PickupCharacterMission", rid, &row);
    let (rec_mp, mut upd_types) = grant_things(&st.db, &st.masterdata, uid, &to_grant)
        .await
        .unwrap_or_default();
    upd_types.insert("PickupCharacterMission".to_string());
    let specs: Vec<PresentSpec<'_>> = upd_types.iter().map(|s| PresentSpec::All(s.as_str())).collect();
    let present = build_present(&st.db, uid, &specs).unwrap_or_default();
    (rec_mp, present)
}

async fn missions_pickup_receive(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path((pickup_id, detail_id)): Path<(i64, i64)>,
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
    let (rec_mp, present) = receive_pickup_details(&st, uid, pickup_id, &[detail_id]).await;
    common_response(
        &cfg.feature_maintenance_flags,
        MpValue::Array(rec_mp),
        Vec::new(),
        present,
        Vec::new(),
        Vec::new(),
    )
}

async fn missions_pickup_bulk_receive(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(pickup_id): Path<i64>,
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
    let pickups = st.masterdata.get_table("PickupCharacterMissionMaster").await;
    let groups = st.masterdata.get_table("PickupCharacterMissionDetailGroupMaster").await;
    let mut detail_ids = Vec::new();
    if let Some(pm) = pickups.into_iter().find(|x| master_id(x) == pickup_id) {
        let gid = pm
            .get("pickup_character_mission_detail_group_master_id")
            .and_then(|v| v.as_i64())
            .unwrap_or(0);
        if let Some(g) = groups.into_iter().find(|x| master_id(x) == gid) {
            if let Some(arr) = g.get("details").and_then(|v| v.as_array()) {
                for d in arr {
                    let did = master_id(d);
                    if did > 0 {
                        detail_ids.push(did);
                    }
                }
            }
        }
    }
    let (rec_mp, present) = receive_pickup_details(&st, uid, pickup_id, &detail_ids).await;
    common_response(
        &cfg.feature_maintenance_flags,
        MpValue::Array(rec_mp),
        Vec::new(),
        present,
        Vec::new(),
        Vec::new(),
    )
}

async fn char_missions_init(State(st): State<AppState>, headers: HeaderMap) -> Response {
    let cfg = st.config.read().await.clone();
    if let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) {
        let bases = st.db.get_user_objects(uid, "CharacterBase").unwrap_or_default();
        let existing = st.db.get_user_objects(uid, "CharacterMission").unwrap_or_default();
        let cm_masters = st.masterdata.get_table("CharacterMissionMaster").await;
        let mut present_keys: HashSet<(i64, i64)> = existing
            .iter()
            .filter_map(|m| {
                Some((
                    m.get("characterBaseMasterId")?.as_i64()?,
                    m.get("characterMissionMasterId")?.as_i64()?,
                ))
            })
            .collect();
        let mut next_id = existing
            .iter()
            .filter_map(|m| m.get("id").and_then(|v| v.as_i64()))
            .max()
            .unwrap_or(0)
            + 1;
        let mut batch = Vec::new();
        for b in &bases {
            let bid = b.get("characterBaseMasterId").and_then(|v| v.as_i64()).unwrap_or(0);
            if bid <= 0 {
                continue;
            }
            for cm in &cm_masters {
                let cmid = master_id(cm);
                if cmid <= 0 || present_keys.contains(&(bid, cmid)) {
                    continue;
                }
                let first_stage = cm
                    .get("stages")
                    .and_then(|v| v.as_array())
                    .and_then(|a| a.first())
                    .map(master_id)
                    .unwrap_or(0);
                batch.push((
                    "CharacterMission".to_string(),
                    next_id,
                    json!({
                        "id": next_id,
                        "characterBaseMasterId": bid,
                        "characterMissionMasterId": cmid,
                        "currentStageMasterId": first_stage,
                        "currentCount": 0,
                        "clearedStageOrder": 0,
                        "rewardReceivedStageOrder": 0,
                        "completedLevel": 0
                    }),
                ));
                present_keys.insert((bid, cmid));
                next_id += 1;
            }
        }
        if !batch.is_empty() {
            let _ = st.db.upsert_user_objects_batch(uid, &batch);
        }
        let present = build_present(&st.db, uid, &[PresentSpec::All("CharacterMission")]).unwrap_or_default();
        return resp_bool(&cfg, true, present);
    }
    resp_bool(&cfg, true, Vec::new())
}

fn receive_char_missions_for_base(db: &Db, uid: i64, base_id: i64, is_key: bool) -> JsonValue {
    let mut bases = db.get_user_objects(uid, "CharacterBase").unwrap_or_default();
    let mut before_rank = 0i64;
    let mut after_rank = 0i64;
    let mut before_pts = 0i64;
    let mut after_pts = 0i64;
    let mut acquired = 0i64;

    if is_key {
        acquired = 50;
    } else {
        let missions = db.get_user_objects(uid, "CharacterMission").unwrap_or_default();
        for mut m in missions {
            if m.get("characterBaseMasterId").and_then(|v| v.as_i64()) != Some(base_id) {
                continue;
            }
            let cleared = m.get("clearedStageOrder").and_then(|v| v.as_i64()).unwrap_or(0);
            let recv = m.get("rewardReceivedStageOrder").and_then(|v| v.as_i64()).unwrap_or(0);
            if cleared > recv {
                let diff = cleared - recv;
                acquired += diff * 25;
                m.as_object_mut()
                    .unwrap()
                    .insert("rewardReceivedStageOrder".to_string(), json!(cleared));
                let rid = m.get("id").and_then(|v| v.as_i64()).unwrap_or(1);
                let _ = db.upsert_user_object(uid, "CharacterMission", rid, &m);
            }
        }
    }

    if let Some(b) = bases
        .iter_mut()
        .find(|x| x.get("characterBaseMasterId").and_then(|v| v.as_i64()) == Some(base_id))
    {
        before_rank = b.get("starRank").and_then(|v| v.as_i64()).unwrap_or(0);
        before_pts = b.get("totalStarPoint").and_then(|v| v.as_i64()).unwrap_or(0);
        after_pts = before_pts + acquired;
        after_rank = (after_pts / 100).max(before_rank);
        let obj = b.as_object_mut().unwrap();
        obj.insert("totalStarPoint".to_string(), json!(after_pts));
        obj.insert("starRank".to_string(), json!(after_rank));
        if is_key {
            let kml = obj.get("keyMissionLevel").and_then(|v| v.as_i64()).unwrap_or(0);
            obj.insert("keyMissionLevel".to_string(), json!(kml + 1));
        }
        let rid = obj.get("id").and_then(|v| v.as_i64()).unwrap_or(1);
        let _ = db.upsert_user_object(uid, "CharacterBase", rid, b);
    }

    json!({
        "rank_before": before_rank,
        "rank_after": after_rank,
        "star_point_before": before_pts,
        "star_point_after": after_pts,
        "star_point_acquired": acquired,
        "received_reward": []
    })
}

async fn char_missions_receive_all(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(base_id): Path<i64>,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_model(&cfg, "StarPointResult", &json!({}), Vec::new());
    };
    let sp = receive_char_missions_for_base(&st.db, uid, base_id, false);
    let present = build_present(
        &st.db,
        uid,
        &[PresentSpec::All("CharacterBase"), PresentSpec::All("CharacterMission")],
    )
    .unwrap_or_default();
    resp_model(&cfg, "StarPointResult", &sp, present)
}

async fn char_missions_receive_key(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(base_id): Path<i64>,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_model(&cfg, "StarPointResult", &json!({}), Vec::new());
    };
    let sp = receive_char_missions_for_base(&st.db, uid, base_id, true);
    let present = build_present(&st.db, uid, &[PresentSpec::All("CharacterBase")]).unwrap_or_default();
    resp_model(&cfg, "StarPointResult", &sp, present)
}

async fn char_missions_bulk(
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
    let base_ids: Vec<i64> = match unpack_request(&body) {
        Ok(MpValue::Array(arr)) => arr.iter().filter_map(|v| v.as_i64()).collect(),
        _ => Vec::new(),
    };
    let schema = Schema::get();
    let results: Vec<MpValue> = base_ids
        .into_iter()
        .map(|bid| {
            let sp = receive_char_missions_for_base(&st.db, uid, bid, false);
            to_wire_model(
                "CharacterBaseStarPointResult",
                &json!({
                    "character_base_master_id": bid,
                    "star_point_result": sp,
                    "link_character_received_reward": []
                }),
                schema,
            )
        })
        .collect();
    let present = build_present(
        &st.db,
        uid,
        &[PresentSpec::All("CharacterBase"), PresentSpec::All("CharacterMission")],
    )
    .unwrap_or_default();
    common_response(
        &cfg.feature_maintenance_flags,
        MpValue::Array(results),
        Vec::new(),
        present,
        Vec::new(),
        Vec::new(),
    )
}

async fn possessions_set_favorite(
    State(st): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = st.config.read().await.clone();
    if let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) {
        let payload = decode_payload(&body, "CostumeFavoritePayload").await;
        let cmid = payload.get("costume_master_id").and_then(|v| v.as_i64()).unwrap_or(0);
        let fav = payload.get("set_favorite").and_then(|v| v.as_bool()).unwrap_or(true);
        let mut costumes = st.db.get_user_objects(uid, "Costume").unwrap_or_default();
        if let Some(c) = costumes
            .iter_mut()
            .find(|x| x.get("costumeMasterId").and_then(|v| v.as_i64()) == Some(cmid))
        {
            let rid = c.get("id").and_then(|v| v.as_i64()).unwrap_or(1);
            c.as_object_mut().unwrap().insert("isFavorite".to_string(), json!(fav));
            let _ = st.db.upsert_user_object(uid, "Costume", rid, c);
        }
        let present = build_present(&st.db, uid, &[PresentSpec::All("Costume")]).unwrap_or_default();
        return resp_bool(&cfg, true, present);
    }
    resp_bool(&cfg, true, Vec::new())
}

async fn update_favorite_stamps(
    st: &AppState,
    uid: i64,
    f: impl FnOnce(&mut Vec<i64>),
) -> Vec<MpValue> {
    let mut row = st
        .db
        .get_user_object(uid, "Stamp", uid)
        .ok()
        .flatten()
        .or_else(|| st.db.get_user_objects(uid, "Stamp").ok()?.into_iter().next())
        .unwrap_or_else(|| {
            json!({
                "id": uid,
                "userId": uid,
                "stampMasterIds": [],
                "favoriteStampMasterIds": []
            })
        });
    let mut favs: Vec<i64> = row
        .get("favoriteStampMasterIds")
        .and_then(|v| v.as_array())
        .map(|arr| arr.iter().filter_map(|x| x.as_i64()).collect())
        .unwrap_or_default();
    f(&mut favs);
    row.as_object_mut()
        .unwrap()
        .insert("favoriteStampMasterIds".to_string(), json!(favs));
    let rid = row.get("id").and_then(|v| v.as_i64()).unwrap_or(uid);
    let _ = st.db.upsert_user_object(uid, "Stamp", rid, &row);
    build_present(&st.db, uid, &[PresentSpec::All("Stamp")]).unwrap_or_default()
}

async fn possessions_add_fav_stamp(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(stamp_id): Path<i64>,
) -> Response {
    let cfg = st.config.read().await.clone();
    if let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) {
        let present = update_favorite_stamps(&st, uid, |favs| {
            if !favs.contains(&stamp_id) {
                favs.push(stamp_id);
            }
        })
        .await;
        return resp_bool(&cfg, true, present);
    }
    resp_bool(&cfg, true, Vec::new())
}

async fn possessions_remove_fav_stamp(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(stamp_id): Path<i64>,
) -> Response {
    let cfg = st.config.read().await.clone();
    if let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) {
        let present = update_favorite_stamps(&st, uid, |favs| {
            favs.retain(|&x| x != stamp_id);
        })
        .await;
        return resp_bool(&cfg, true, present);
    }
    resp_bool(&cfg, true, Vec::new())
}

async fn possessions_sort_fav_stamps(
    State(st): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = st.config.read().await.clone();
    if let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) {
        let payload = decode_payload(&body, "FavoriteStampOrderPayload").await;
        let order: Vec<i64> = payload
            .get("stamp_master_ids")
            .and_then(|v| v.as_array())
            .map(|a| a.iter().filter_map(|x| x.as_i64()).collect())
            .unwrap_or_default();
        let present = update_favorite_stamps(&st, uid, |favs| {
            *favs = order;
        })
        .await;
        return resp_bool(&cfg, true, present);
    }
    resp_bool(&cfg, true, Vec::new())
}

// ---- Inbox ----

fn inbox_is_received(ib: &JsonValue) -> bool {
    ib.get("hasReceived")
        .and_then(|v| v.as_bool())
        .or_else(|| ib.get("isReceived").and_then(|v| v.as_bool()))
        .unwrap_or(false)
}

async fn respond_inboxes_receive(st: AppState, uid: Option<i64>, inbox_ids: &[i64]) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = uid else {
        return resp_model(
            &cfg,
            "InboxReceiveResult",
            &json!({
                "received_things": [],
                "has_not_receive_things": false
            }),
            Vec::new(),
        );
    };
    if inbox_ids.is_empty() {
        return resp_model(
            &cfg,
            "InboxReceiveResult",
            &json!({
                "received_things": [],
                "has_not_receive_things": false
            }),
            Vec::new(),
        );
    }
    let now = now_micros();
    let mut valid_things = Vec::new();
    let mut received_ids = Vec::new();
    let mut has_not_receive = false;

    for &id in inbox_ids {
        let Ok(Some(mut inbox)) = st.db.get_user_object(uid, "Inbox", id) else {
            continue;
        };
        if inbox_is_received(&inbox) {
            continue;
        }
        let limit = inbox
            .get("receiveLimitAt")
            .and_then(|v| v.as_i64())
            .unwrap_or(0);
        if limit > 0 && limit < now {
            has_not_receive = true;
            continue;
        }
        let tt = inbox.get("thingType").and_then(|v| v.as_i64()).unwrap_or(0);
        let ti = inbox.get("thingId").and_then(|v| v.as_i64()).unwrap_or(0);
        let tq = inbox
            .get("thingQuantity")
            .and_then(|v| v.as_i64())
            .unwrap_or(0);
        valid_things.push((tt, ti, tq));
        if let Some(m) = inbox.as_object_mut() {
            m.insert("hasReceived".to_string(), json!(true));
            m.insert("receivedAt".to_string(), json!(now));
            m.insert("checked".to_string(), json!(true));
        }
        let _ = st.db.upsert_user_object(uid, "Inbox", id, &inbox);
        received_ids.push(id);
    }

    let (received_mp, mut updated_types) =
        grant_things(&st.db, &st.masterdata, uid, &valid_things)
            .await
            .unwrap_or_default();
    if updated_types.contains("Currency") {
        updated_types.insert("User".to_string());
    }
    let mut specs: Vec<PresentSpec<'_>> = updated_types
        .iter()
        .map(|s| PresentSpec::All(s.as_str()))
        .collect();
    if !received_ids.is_empty() {
        specs.push(PresentSpec::Ids("Inbox", received_ids));
    }
    let present = build_present(&st.db, uid, &specs).unwrap_or_default();

    let schema = Schema::get();
    let mut res_wire = to_wire_model(
        "InboxReceiveResult",
        &json!({
            "received_things": [],
            "has_not_receive_things": has_not_receive
        }),
        schema,
    );
    if let MpValue::Array(ref mut arr) = res_wire {
        if !arr.is_empty() {
            arr[0] = MpValue::Array(received_mp);
        }
    }
    common_response(
        &cfg.feature_maintenance_flags,
        res_wire,
        Vec::new(),
        present,
        Vec::new(),
        Vec::new(),
    )
}

async fn inboxes_bulk_receive(
    State(st): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let secret = st.config.read().await.jwt_secret.clone();
    let uid = current_user_id(&headers, &secret);
    let payload = decode_payload(&body, "BulkReceivePayload").await;
    let ids: Vec<i64> = payload
        .get("inbox_ids")
        .and_then(|v| v.as_array())
        .map(|arr| arr.iter().filter_map(|x| x.as_i64()).collect())
        .unwrap_or_default();
    respond_inboxes_receive(st, uid, &ids).await
}

async fn inboxes_check_packages(State(st): State<AppState>, headers: HeaderMap) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_bool(&cfg, true, Vec::new());
    };
    let schema = Schema::get();
    let inboxes = st.db.get_user_objects(uid, "Inbox").unwrap_or_default();
    let mut present = Vec::new();
    for mut ib in inboxes {
        let checked = ib.get("checked").and_then(|v| v.as_bool()).unwrap_or(false);
        if !inbox_is_received(&ib) && !checked {
            if let Some(wire) = data_object_wire("Inbox", &ib, schema) {
                present.push(wire);
            }
            let rid = ib.get("id").and_then(|v| v.as_i64()).unwrap_or(0);
            if let Some(m) = ib.as_object_mut() {
                m.insert("checked".to_string(), json!(true));
            }
            if rid > 0 {
                let _ = st.db.upsert_user_object(uid, "Inbox", rid, &ib);
            }
        }
    }
    resp_bool(&cfg, true, present)
}

async fn inboxes_receive_one(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(inbox_id): Path<i64>,
) -> Response {
    let secret = st.config.read().await.jwt_secret.clone();
    let uid = current_user_id(&headers, &secret);
    respond_inboxes_receive(st, uid, &[inbox_id]).await
}

async fn inbox_receive(
    State(st): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let secret = st.config.read().await.jwt_secret.clone();
    let uid = current_user_id(&headers, &secret);
    let payload = decode_payload(&body, "ReceiveInboxPayload").await;
    let id = payload.get("inbox_id").and_then(|v| v.as_i64()).unwrap_or(0);
    respond_inboxes_receive(st, uid, &[id]).await
}

async fn inbox_receive_all(State(st): State<AppState>, headers: HeaderMap) -> Response {
    let secret = st.config.read().await.jwt_secret.clone();
    let uid = current_user_id(&headers, &secret);
    let ids: Vec<i64> = if let Some(u) = uid {
        st.db
            .get_user_objects(u, "Inbox")
            .unwrap_or_default()
            .into_iter()
            .filter(|ib| !inbox_is_received(ib))
            .filter_map(|ib| ib.get("id").and_then(|v| v.as_i64()))
            .collect()
    } else {
        Vec::new()
    };
    respond_inboxes_receive(st, uid, &ids).await
}

// ---- Items ----

async fn items_use_stamina(
    State(st): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_bool(&cfg, false, Vec::new());
    };
    let payload = decode_payload(&body, "UseStaminaRecoveryItemsPayload").await;
    let rec_master = st.masterdata.get_table("StaminaRecoveryItemMaster").await;
    let mut total_recover = 0i64;
    if let Some(items) = payload.get("items").and_then(|v| v.as_array()) {
        for it in items {
            let item_id = it.get("item_master_id").and_then(|v| v.as_i64()).unwrap_or(0);
            let qty = it.get("quantity").and_then(|v| v.as_i64()).unwrap_or(0);
            if item_id > 0 && qty > 0 && pay_item(&st.db, uid, item_id, qty).unwrap_or(false) {
                let per_item = rec_master
                    .iter()
                    .find(|m| m.get("item_master_id").and_then(|v| v.as_i64()) == Some(item_id))
                    .and_then(|m| m.get("recovery_amount").and_then(|v| v.as_i64()))
                    .unwrap_or(50);
                total_recover += per_item * qty;
            }
        }
    }
    if total_recover > 0 {
        let _ = adjust_stamina(&st.db, &st.masterdata, &cfg, uid, total_recover, true).await;
    }
    let present = build_present(
        &st.db,
        uid,
        &[PresentSpec::All("User"), PresentSpec::All("Item")],
    )
    .unwrap_or_default();
    resp_bool(&cfg, true, present)
}

async fn items_exchange_char_piece(
    State(st): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_model(&cfg, "ReceivedThing", &json!({}), Vec::new());
    };
    let item_ids: Vec<i64> = match unpack_request(&body) {
        Ok(MpValue::Array(arr)) => arr.iter().filter_map(|v| v.as_i64()).collect(),
        _ => Vec::new(),
    };
    let pieces = st.masterdata.get_table("CharacterPieceMaster").await;
    let mut total_converted = 0i64;
    for iid in item_ids {
        let items = st.db.get_user_objects(uid, "Item").unwrap_or_default();
        let stock = items
            .iter()
            .find(|i| i.get("itemMasterId").and_then(|v| v.as_i64()) == Some(iid))
            .and_then(|i| i.get("stock").and_then(|v| v.as_i64()))
            .unwrap_or(0);
        if stock > 0 && pay_item(&st.db, uid, iid, stock).unwrap_or(false) {
            let _ = pieces.iter().find(|p| p.get("item_master_id").and_then(|v| v.as_i64()) == Some(iid));
            total_converted += stock;
        }
    }
    let (rec, _) = grant_things(&st.db, &st.masterdata, uid, &[(1, 120001, total_converted.max(1))])
        .await
        .unwrap_or_default();
    let present = build_present(&st.db, uid, &[PresentSpec::All("Item")]).unwrap_or_default();
    let wire = rec.into_iter().next().unwrap_or(MpValue::Nil);
    common_response(
        &cfg.feature_maintenance_flags,
        wire,
        Vec::new(),
        present,
        Vec::new(),
        Vec::new(),
    )
}

async fn items_use_buff(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(item_id): Path<i64>,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_bool(&cfg, false, Vec::new());
    };
    let _ = pay_item(&st.db, uid, item_id, 1);
    if let Ok(Some(mut ub)) = st.db.get_user_object(uid, "UserBonus", uid) {
        let cur = ub.get("experienceBonus").and_then(|v| v.as_f64()).unwrap_or(0.0);
        ub.as_object_mut()
            .unwrap()
            .insert("experienceBonus".to_string(), json!(cur + 0.5));
        let _ = st.db.upsert_user_object(uid, "UserBonus", uid, &ub);
    }
    let present = build_present(
        &st.db,
        uid,
        &[PresentSpec::All("Item"), PresentSpec::All("UserBonus")],
    )
    .unwrap_or_default();
    resp_bool(&cfg, true, present)
}
