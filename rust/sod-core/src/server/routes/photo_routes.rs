use crate::db::{UserAlbumRecord, UserPhotoRecord};
use crate::server::helpers::auth::current_user_id;
use crate::server::helpers::game_ops::{build_present, grant_things, now_micros, pay_item, pay_jewel, PresentSpec};
use crate::server::helpers::msgpack_wire::{common_response, to_wire_model, unpack_request};
use crate::server::helpers::schema::Schema;
use crate::server::helpers::sensitive_words::check_sensitive_text;
use crate::server::routes::core_routes::{decode_payload, resp_bool, resp_model, AppState};
use crate::server::routes::friends_routes::resolve_user_id_str;
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::response::Response;
use axum::routing::post;
use axum::Router;
use rand::Rng;
use rmpv::Value as MpValue;
use serde::Deserialize;
use serde_json::{json, Value as JsonValue};

pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/api/Photos/GeneratePhoto", post(photos_generate))
        .route("/api/Photos/GeneratePhotos", post(photos_generate_many))
        .route("/api/Photos/FinishGeneratePhoto", post(photos_finish_generate))
        .route("/api/Photos/RegeneratePhoto", post(photos_regenerate))
        .route("/api/Photos/PhotoLevelUp", post(photos_level_up))
        .route("/api/Photos/Sell", post(photos_sell))
        .route("/api/Photos/:photo_id/SwitchLock", post(photos_switch_lock))
        .route("/api/Photo/GetAlbumMainPage", post(album_main_page))
        .route("/api/Photo/AlbumSimpleArranging", post(album_simple_arranging))
        .route("/api/Photo/AlbumDetailArranging", post(album_detail_arranging))
        .route("/api/Photo/AlbumReset/:flag", post(album_reset))
        .route("/api/Photo/SetAlbumPublishing", post(album_set_publishing))
        .route("/api/Photo/SetCharacterBaseTags", post(photo_set_tags))
        .route("/api/Photo/Preset/Change/:order", post(album_preset_change))
        .route("/api/Photo/Preset/SetName/:order", post(album_preset_set_name))
        .route("/api/Photo/AbilityVarietyUp", post(photo_ability_variety_up))
        .route("/api/Photo/ChangePhotoAbility", post(photo_change_ability))
        .route(
            "/api/Photo/IncreaseAcquirablePhotoLimit",
            post(photo_increase_limit),
        )
        .route("/api/Photo/WatchMusicVideo", post(photo_watch_mv))
        .route("/api/Photo/WatchTheaterStory", post(photo_watch_theater))
        .with_state(state)
}

#[derive(Deserialize, Default)]
#[allow(non_snake_case)]
struct PhotoQuery {
    uPhotoId: Option<i64>,
    targetUserId: Option<String>,
    isAllReset: Option<bool>,
    presetOrder: Option<i64>,
    toPhase: Option<i64>,
    mMusicVideoId: Option<i64>,
    mTheaterStoryId: Option<i64>,
}

fn extract_byte_vec(v: Option<&JsonValue>) -> Vec<u8> {
    match v.and_then(|x| x.as_array()) {
        Some(arr) => arr
            .iter()
            .filter_map(|b| b.as_u64().map(|n| n as u8))
            .collect(),
        None => Vec::new(),
    }
}

async fn save_generated_photo(
    st: &AppState,
    uid: i64,
    payload: &JsonValue,
    overwrite_id: Option<i64>,
) -> JsonValue {
    let now = now_micros();
    let item_id = payload.get("item_master_id").and_then(|v| v.as_i64()).unwrap_or(0);
    if item_id > 0 {
        let _ = pay_item(&st.db, uid, item_id, 1);
    }
    let appeared: Vec<i64> = payload
        .get("appeared_characters")
        .and_then(|v| v.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|x| x.get("character_base_master_id").and_then(|id| id.as_i64()))
                .collect()
        })
        .unwrap_or_default();

    let rarity: i64 = {
        let mut rng = rand::thread_rng();
        match rng.gen_range(0..100) {
            0..=9 => 3,
            10..=39 => 2,
            _ => 1,
        }
    };
    let effects = st.masterdata.get_table("PhotoEffectMaster").await;
    let effect_id = effects
        .first()
        .and_then(|e| e.get("id").or_else(|| e.get("id_")).and_then(|v| v.as_i64()))
        .unwrap_or(1);
    let sign_id = 0i64;

    let now_id = st.db.upsert_user_photo(&UserPhotoRecord {
        photo_id: overwrite_id.unwrap_or(0),
        user_id: uid,
        title: format!("Photo {}", now / 1_000_000),
        file_path: String::new(),
        meta_json: "{}".to_string(),
        created_at: now,
        updated_at: now,
    });
    let photo_id = now_id.unwrap_or_else(|_| st.db.next_user_object_id(uid, "Photo").unwrap_or(1));

    let file_name = format!("u{uid}_p{photo_id}.png");
    let (photos_dir, ugc_cfg) = {
        let cfg = st.config.read().await;
        (cfg.photos_dir(), cfg.ugc_storage.clone())
    };
    let _ = tokio::fs::create_dir_all(&photos_dir).await;
    let img_bytes = extract_byte_vec(payload.get("image_data"));
    if !img_bytes.is_empty() {
        let _ = tokio::fs::write(photos_dir.join(&file_name), &img_bytes).await;
        crate::assets::ugc_storage::ugc_put_bytes_bg(
            ugc_cfg.clone(),
            format!("photos/{file_name}"),
            img_bytes,
            Some("image/png"),
        );
    }
    let thumb_bytes = extract_byte_vec(payload.get("thumbnail_image_data"));
    if !thumb_bytes.is_empty() {
        let thumb_name = format!("thumb_{file_name}");
        let _ = tokio::fs::write(photos_dir.join(&thumb_name), &thumb_bytes).await;
        crate::assets::ugc_storage::ugc_put_bytes_bg(
            ugc_cfg,
            format!("photos/{thumb_name}"),
            thumb_bytes,
            Some("image/png"),
        );
    }
    let meta_json = json!({
        "rarity": rarity,
        "effect_id": effect_id,
        "sign_id": sign_id,
        "appeared": appeared
    })
    .to_string();
    let _ = st.db.upsert_user_photo(&UserPhotoRecord {
        photo_id,
        user_id: uid,
        title: format!("Photo {}", now / 1_000_000),
        file_path: file_name.clone(),
        meta_json,
        created_at: now,
        updated_at: now,
    });

    let _ = st.db.upsert_user_object(
        uid,
        "Photo",
        photo_id,
        &json!({
            "id": photo_id,
            "fileName": file_name,
            "sasToken": "",
            "photoEffectMasterId": effect_id,
            "lock": false,
            "useAlbumPage": 0,
            "level": 1,
            "rarity": rarity,
            "signMasterId": sign_id,
            "generatedAt": now,
            "thumbnailSasToken": "",
            "appearedCharacterBaseMasterIds": appeared,
            "taggedCharacterBaseMasterIds": [],
            "useDecoPage": 0
        }),
    );

    json!({
        "photo_id": photo_id,
        "file_name": file_name,
        "sas_token": "",
        "rarity": rarity,
        "sign_master_id": sign_id,
        "photo_effect_master_id": effect_id
    })
}

async fn photos_generate(
    State(st): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_model(&cfg, "GeneratePhotoResult", &json!({}), Vec::new());
    };
    let payload = decode_payload(&body, "GeneratePhotoPayload").await;
    let res = save_generated_photo(&st, uid, &payload, None).await;
    let present = build_present(
        &st.db,
        uid,
        &[PresentSpec::All("Photo"), PresentSpec::All("Item")],
    )
    .unwrap_or_default();
    resp_model(&cfg, "GeneratePhotoResult", &res, present)
}

async fn photos_generate_many(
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
    let payload = decode_payload(&body, "GeneratePhotosPayload").await;
    let list = payload
        .get("payloads")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let schema = Schema::get();
    let mut results = Vec::new();
    for p in list {
        let res = save_generated_photo(&st, uid, &p, None).await;
        results.push(to_wire_model("GeneratePhotoResult", &res, schema));
    }
    let present = build_present(
        &st.db,
        uid,
        &[PresentSpec::All("Photo"), PresentSpec::All("Item")],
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

async fn photos_finish_generate(State(st): State<AppState>, headers: HeaderMap) -> Response {
    let cfg = st.config.read().await.clone();
    let present = current_user_id(&headers, &cfg.jwt_secret)
        .and_then(|uid| build_present(&st.db, uid, &[PresentSpec::All("Photo")]).ok())
        .unwrap_or_default();
    resp_bool(&cfg, true, present)
}

async fn photos_regenerate(
    State(st): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<PhotoQuery>,
    body: Bytes,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_model(&cfg, "GeneratePhotoResult", &json!({}), Vec::new());
    };
    let payload = decode_payload(&body, "GeneratePhotoPayload").await;
    let res = save_generated_photo(&st, uid, &payload, q.uPhotoId).await;
    let present = build_present(&st.db, uid, &[PresentSpec::All("Photo")]).unwrap_or_default();
    resp_model(&cfg, "GeneratePhotoResult", &res, present)
}

async fn photos_level_up(
    State(st): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_model(&cfg, "LevelUpPhotoResult", &json!({}), Vec::new());
    };
    let payload = decode_payload(&body, "LevelUpPhotoPayload").await;
    let pid = payload.get("photo_id").and_then(|v| v.as_i64()).unwrap_or(0);
    let after_lv = payload.get("after_level").and_then(|v| v.as_i64()).unwrap_or(1);
    let mut before_lv = 1i64;
    if let Ok(Some(mut photo)) = st.db.get_user_object(uid, "Photo", pid) {
        before_lv = photo.get("level").and_then(|v| v.as_i64()).unwrap_or(1);
        photo
            .as_object_mut()
            .unwrap()
            .insert("level".to_string(), json!(after_lv));
        let _ = st.db.upsert_user_object(uid, "Photo", pid, &photo);
    }
    let present = build_present(&st.db, uid, &[PresentSpec::Ids("Photo", vec![pid])]).unwrap_or_default();
    resp_model(
        &cfg,
        "LevelUpPhotoResult",
        &json!({ "photo_id": pid, "before_level": before_lv, "after_level": after_lv }),
        present,
    )
}

async fn photos_sell(
    State(st): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_bool(&cfg, false, Vec::new());
    };
    let ids: Vec<i64> = match unpack_request(&body) {
        Ok(MpValue::Array(arr)) => arr.iter().filter_map(|v| v.as_i64()).collect(),
        _ => Vec::new(),
    };
    let mut sold = 0i64;
    for pid in ids {
        if let Ok(Some(photo)) = st.db.get_user_object(uid, "Photo", pid) {
            if !photo.get("lock").and_then(|v| v.as_bool()).unwrap_or(false) {
                let _ = st.db.delete_user_object(uid, "Photo", pid);
                let _ = st.db.delete_user_photo(uid, pid);
                sold += 1;
            }
        }
    }
    if sold > 0 {
        let _ = grant_things(&st.db, &st.masterdata, uid, &[(12, 0, sold * 500)]).await;
    }
    let present = build_present(
        &st.db,
        uid,
        &[PresentSpec::All("Currency"), PresentSpec::All("User")],
    )
    .unwrap_or_default();
    resp_bool(&cfg, true, present)
}

async fn photos_switch_lock(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(pid): Path<i64>,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_bool(&cfg, false, Vec::new());
    };
    if let Ok(Some(mut photo)) = st.db.get_user_object(uid, "Photo", pid) {
        let locked = photo.get("lock").and_then(|v| v.as_bool()).unwrap_or(false);
        photo
            .as_object_mut()
            .unwrap()
            .insert("lock".to_string(), json!(!locked));
        let _ = st.db.upsert_user_object(uid, "Photo", pid, &photo);
    }
    let present = build_present(&st.db, uid, &[PresentSpec::Ids("Photo", vec![pid])]).unwrap_or_default();
    resp_bool(&cfg, true, present)
}

async fn album_main_page(
    State(st): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<PhotoQuery>,
) -> Response {
    let cfg = st.config.read().await.clone();
    let self_uid = current_user_id(&headers, &cfg.jwt_secret).unwrap_or(0);
    let target_uid = q
        .targetUserId
        .as_deref()
        .and_then(|s| resolve_user_id_str(&st.db, s))
        .unwrap_or(self_uid);
    if target_uid > 0 {
        let pages = st.db.get_user_objects(target_uid, "AlbumPage").unwrap_or_default();
        if let Some(page) = pages
            .iter()
            .find(|p| p.get("publishing").and_then(|v| v.as_bool()).unwrap_or(false))
            .or_else(|| pages.first())
        {
            let album = st.db.get_user_objects(target_uid, "Album").unwrap_or_default().into_iter().next();
            return resp_model(
                &cfg,
                "AlbumPageSearchResult",
                &json!({
                    "album_page_result": {
                        "album_page_id": page.get("id").and_then(|v| v.as_i64()).unwrap_or(1),
                        "album_id": album.as_ref().and_then(|a| a.get("id").and_then(|v| v.as_i64())).unwrap_or(target_uid),
                        "level": album.as_ref().and_then(|a| a.get("level").and_then(|v| v.as_i64())).unwrap_or(1),
                        "page": page.get("page").and_then(|v| v.as_i64()).unwrap_or(1),
                        "edit_type": page.get("editType").and_then(|v| v.as_i64()).unwrap_or(1),
                        "publishing": page.get("publishing").and_then(|v| v.as_bool()).unwrap_or(true),
                        "items": page.get("items").cloned().unwrap_or_else(|| json!([])),
                        "album_theme_master_id": page.get("albumThemeMasterId").and_then(|v| v.as_i64()).unwrap_or(1)
                    },
                    "is_success": true
                }),
                Vec::new(),
            );
        }
    }
    resp_model(
        &cfg,
        "AlbumPageSearchResult",
        &json!({ "album_page_result": JsonValue::Null, "is_success": false }),
        Vec::new(),
    )
}

async fn save_album_arrangement(
    st: &AppState,
    uid: i64,
    payload: &JsonValue,
    edit_type: i64,
) -> Vec<MpValue> {
    let page_num = payload.get("page").and_then(|v| v.as_i64()).unwrap_or(1).max(1);
    let publishing = payload.get("publishing").and_then(|v| v.as_bool()).unwrap_or(false);
    let theme_id = payload
        .get("m_album_theme_id")
        .and_then(|v| v.as_i64())
        .unwrap_or(1);
    let items = payload.get("items").cloned().unwrap_or_else(|| json!([]));
    let page_obj = json!({
        "id": page_num,
        "page": page_num,
        "editType": edit_type,
        "publishing": publishing,
        "items": items,
        "albumThemeMasterId": theme_id
    });
    let _ = st.db.upsert_user_object(uid, "AlbumPage", page_num, &page_obj);
    let _ = st.db.upsert_user_album(&UserAlbumRecord {
        album_id: page_num,
        user_id: uid,
        slot_index: page_num,
        photo_id: None,
        is_public: publishing,
        data_json: serde_json::to_string(&page_obj).unwrap_or_else(|_| "{}".to_string()),
        updated_at: now_micros(),
    });
    build_present(&st.db, uid, &[PresentSpec::All("AlbumPage")]).unwrap_or_default()
}

async fn album_simple_arranging(
    State(st): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_bool(&cfg, false, Vec::new());
    };
    let payload = decode_payload(&body, "AlbumArrangingPayload").await;
    let present = save_album_arrangement(&st, uid, &payload, 1).await;
    resp_bool(&cfg, true, present)
}

async fn album_detail_arranging(
    State(st): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_bool(&cfg, false, Vec::new());
    };
    let payload = decode_payload(&body, "AlbumArrangingPayload").await;
    let present = save_album_arrangement(&st, uid, &payload, 2).await;
    resp_bool(&cfg, true, present)
}

async fn album_reset(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(flag): Path<bool>,
    Query(q): Query<PhotoQuery>,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_bool(&cfg, false, Vec::new());
    };
    let all_reset = q.isAllReset.unwrap_or(flag);
    let pages = st.db.get_user_objects(uid, "AlbumPage").unwrap_or_default();
    for mut p in pages {
        let rid = p.get("id").and_then(|v| v.as_i64()).unwrap_or(1);
        if all_reset || rid == 1 {
            p.as_object_mut().unwrap().insert("items".to_string(), json!([]));
            let _ = st.db.upsert_user_object(uid, "AlbumPage", rid, &p);
        }
    }
    let present = build_present(&st.db, uid, &[PresentSpec::All("AlbumPage")]).unwrap_or_default();
    resp_bool(&cfg, true, present)
}

async fn album_set_publishing(
    State(st): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_bool(&cfg, false, Vec::new());
    };
    let payload = decode_payload(&body, "SetAlbumPublishingPayload").await;
    let publishing = payload.get("publishing").and_then(|v| v.as_bool()).unwrap_or(true);
    let page_num = payload
        .get("publish_page_number")
        .and_then(|v| v.as_i64())
        .unwrap_or(1);
    let mut album = st
        .db
        .get_user_objects(uid, "Album")
        .unwrap_or_default()
        .into_iter()
        .next()
        .unwrap_or_else(|| json!({ "id": uid, "level": 1, "publishPageNumber": page_num, "currentPresetOrder": 1 }));
    let aid = album.get("id").and_then(|v| v.as_i64()).unwrap_or(uid);
    album
        .as_object_mut()
        .unwrap()
        .insert("publishPageNumber".to_string(), json!(page_num));
    let _ = st.db.upsert_user_object(uid, "Album", aid, &album);

    if let Ok(Some(mut prof)) = st.db.get_user_object(uid, "UserProfile", uid) {
        prof.as_object_mut()
            .unwrap()
            .insert("isPublicAlbumMainPage".to_string(), json!(publishing));
        let _ = st.db.upsert_user_object(uid, "UserProfile", uid, &prof);
    }
    let present = build_present(
        &st.db,
        uid,
        &[PresentSpec::All("Album"), PresentSpec::All("UserProfile")],
    )
    .unwrap_or_default();
    resp_bool(&cfg, true, present)
}

async fn photo_set_tags(
    State(st): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_bool(&cfg, false, Vec::new());
    };
    let payload = decode_payload(&body, "SetPhotoTagPayload").await;
    let pid = payload.get("photo_id").and_then(|v| v.as_i64()).unwrap_or(0);
    let tags = payload
        .get("character_base_ids")
        .cloned()
        .unwrap_or_else(|| json!([]));
    if let Ok(Some(mut photo)) = st.db.get_user_object(uid, "Photo", pid) {
        photo
            .as_object_mut()
            .unwrap()
            .insert("taggedCharacterBaseMasterIds".to_string(), tags);
        let _ = st.db.upsert_user_object(uid, "Photo", pid, &photo);
    }
    let present = build_present(&st.db, uid, &[PresentSpec::Ids("Photo", vec![pid])]).unwrap_or_default();
    resp_bool(&cfg, true, present)
}

async fn album_preset_change(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(order): Path<i64>,
    Query(q): Query<PhotoQuery>,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_bool(&cfg, false, Vec::new());
    };
    let ord = q.presetOrder.unwrap_or(order);
    let mut album = st
        .db
        .get_user_objects(uid, "Album")
        .unwrap_or_default()
        .into_iter()
        .next()
        .unwrap_or_else(|| json!({ "id": uid, "level": 1, "publishPageNumber": 1, "currentPresetOrder": ord }));
    let aid = album.get("id").and_then(|v| v.as_i64()).unwrap_or(uid);
    album
        .as_object_mut()
        .unwrap()
        .insert("currentPresetOrder".to_string(), json!(ord));
    let _ = st.db.upsert_user_object(uid, "Album", aid, &album);
    let present = build_present(&st.db, uid, &[PresentSpec::All("Album")]).unwrap_or_default();
    resp_bool(&cfg, true, present)
}

async fn album_preset_set_name(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(order): Path<i64>,
    Query(q): Query<PhotoQuery>,
    body: Bytes,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_bool(&cfg, false, Vec::new());
    };
    let ord = q.presetOrder.unwrap_or(order);
    let raw_name = match unpack_request(&body) {
        Ok(MpValue::String(s)) => s.into_str().unwrap_or_default(),
        _ => format!("Preset {ord}"),
    };
    let Ok(name) = check_sensitive_text(&st, &raw_name) else {
        let present = build_present(&st.db, uid, &[PresentSpec::All("AlbumPreset")]).unwrap_or_default();
        return resp_bool(&cfg, false, present);
    };
    let presets = st.db.get_user_objects(uid, "AlbumPreset").unwrap_or_default();
    let mut preset = presets
        .into_iter()
        .find(|p| p.get("order").and_then(|v| v.as_i64()) == Some(ord))
        .unwrap_or_else(|| json!({ "id": ord, "order": ord, "name": name }));
    let rid = preset.get("id").and_then(|v| v.as_i64()).unwrap_or(ord);
    preset
        .as_object_mut()
        .unwrap()
        .insert("name".to_string(), json!(name));
    let _ = st.db.upsert_user_object(uid, "AlbumPreset", rid, &preset);
    let present = build_present(&st.db, uid, &[PresentSpec::All("AlbumPreset")]).unwrap_or_default();
    resp_bool(&cfg, true, present)
}

async fn photo_ability_variety_up(
    State(st): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_bool(&cfg, false, Vec::new());
    };
    let payload = decode_payload(&body, "AbilityVarietyUpPayload").await;
    let item_id = payload.get("item_master_id").and_then(|v| v.as_i64()).unwrap_or(0);
    if item_id > 0 {
        let _ = pay_item(&st.db, uid, item_id, 1);
    }
    let pid = payload.get("photo_id").and_then(|v| v.as_i64()).unwrap_or(0);
    let present = build_present(
        &st.db,
        uid,
        &[PresentSpec::Ids("Photo", vec![pid]), PresentSpec::All("Item")],
    )
    .unwrap_or_default();
    resp_bool(&cfg, true, present)
}

async fn photo_change_ability(
    State(st): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = st.config.read().await.clone();
    let Some(uid) = current_user_id(&headers, &cfg.jwt_secret) else {
        return resp_bool(&cfg, false, Vec::new());
    };
    let payload = decode_payload(&body, "ChangePhotoAbilityPayload").await;
    let item_id = payload.get("item_master_id").and_then(|v| v.as_i64()).unwrap_or(0);
    if item_id > 0 {
        let _ = pay_item(&st.db, uid, item_id, 1);
    }
    let pid = payload.get("photo_id").and_then(|v| v.as_i64()).unwrap_or(0);
    let eff_group = payload
        .get("photo_effect_type_group_master_id")
        .and_then(|v| v.as_i64())
        .unwrap_or(1);
    if let Ok(Some(mut photo)) = st.db.get_user_object(uid, "Photo", pid) {
        photo
            .as_object_mut()
            .unwrap()
            .insert("photoEffectMasterId".to_string(), json!(eff_group));
        let _ = st.db.upsert_user_object(uid, "Photo", pid, &photo);
    }
    let present = build_present(
        &st.db,
        uid,
        &[PresentSpec::Ids("Photo", vec![pid]), PresentSpec::All("Item")],
    )
    .unwrap_or_default();
    resp_bool(&cfg, true, present)
}

async fn photo_increase_limit(
    State(st): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<PhotoQuery>,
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
    obj.insert("additionalAcquirablePhotoLimit".to_string(), json!(phase * 50));
    obj.insert("acquirablePhotoLimitIncreasedTimes".to_string(), json!(phase));
    let _ = st.db.upsert_user_object(uid, "Limit", uid, &lim);
    let present = build_present(
        &st.db,
        uid,
        &[PresentSpec::All("Limit"), PresentSpec::All("Currency")],
    )
    .unwrap_or_default();
    resp_bool(&cfg, true, present)
}

async fn photo_watch_mv(
    State(st): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<PhotoQuery>,
) -> Response {
    let cfg = st.config.read().await.clone();
    if let (Some(uid), Some(mvid)) = (current_user_id(&headers, &cfg.jwt_secret), q.mMusicVideoId) {
        let _ = st.db.upsert_user_object(
            uid,
            "MusicVideo",
            mvid,
            &json!({ "id": mvid, "userId": uid, "musicVideoMasterId": mvid }),
        );
        let present = build_present(&st.db, uid, &[PresentSpec::All("MusicVideo")]).unwrap_or_default();
        return resp_bool(&cfg, true, present);
    }
    resp_bool(&cfg, true, Vec::new())
}

async fn photo_watch_theater(
    State(st): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<PhotoQuery>,
) -> Response {
    let cfg = st.config.read().await.clone();
    if let (Some(uid), Some(tsid)) = (current_user_id(&headers, &cfg.jwt_secret), q.mTheaterStoryId) {
        let _ = st.db.upsert_user_object(
            uid,
            "TheaterStory",
            tsid,
            &json!({ "id": tsid, "userId": uid, "theaterStoryMasterId": tsid }),
        );
        let present = build_present(&st.db, uid, &[PresentSpec::All("TheaterStory")]).unwrap_or_default();
        return resp_bool(&cfg, true, present);
    }
    resp_bool(&cfg, true, Vec::new())
}
