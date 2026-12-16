use flate2::write::DeflateEncoder;
use flate2::Compression;
use futures_util::StreamExt;
use rmpv::Value as MpValue;
use sod_core::assets::indexer::{
    apply_mirror, index_remote_zip, sync_all_sources, SyncProgress, ZipTarget,
};
use sod_core::assets::spookyhash::hash128_hex_le;
use sod_core::config::{AppConfig, AssetSourceConfig};
use sod_core::engine::SodEngine;
use sod_core::realtime::{fnv1a32, wrap_grpc_frame};
use sod_core::server::helpers::crypto::decrypt_notation;
use sod_core::server::helpers::msgpack_wire::{
    from_wire_model, pack_mp, to_wire_model, unpack_request,
};
use sod_core::server::helpers::schema::Schema;
use sod_core::telemetry::LiveTelemetry;
use sod_core::vpn::lan_dns::run_lan_dns_server;
use std::collections::HashMap;
use std::io::{Cursor, Write};
use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::{watch, RwLock};

fn temp_dir(name: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("sod_test_{name}_{}", rand::random::<u32>()));
    let _ = std::fs::remove_dir_all(&p);
    std::fs::create_dir_all(&p).unwrap();
    p
}

fn build_test_zip(files: &[(&str, &[u8])]) -> Vec<u8> {
    // Minimal valid DEFLATE ZIP builder for testing local ZIP streaming
    let mut out = Vec::new();
    struct Rec {
        name: Vec<u8>,
        crc: u32,
        comp_len: u32,
        uncomp_len: u32,
        lh_off: u32,
    }
    let mut recs = Vec::new();
    for (name, data) in files {
        let mut enc = DeflateEncoder::new(Vec::new(), Compression::default());
        enc.write_all(data).unwrap();
        let comp = enc.finish().unwrap();
        let crc = crc32fast::hash(data);
        let lh_off = out.len() as u32;
        let nb = name.as_bytes();
        // LFH
        out.extend_from_slice(&[0x50, 0x4b, 0x03, 0x04]);
        out.extend_from_slice(&20u16.to_le_bytes()); // version
        out.extend_from_slice(&0u16.to_le_bytes()); // flags
        out.extend_from_slice(&8u16.to_le_bytes()); // deflate
        out.extend_from_slice(&0u16.to_le_bytes()); // time
        out.extend_from_slice(&0u16.to_le_bytes()); // date
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&(comp.len() as u32).to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(nb.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // extra len
        out.extend_from_slice(nb);
        out.extend_from_slice(&comp);
        recs.push(Rec {
            name: nb.to_vec(),
            crc,
            comp_len: comp.len() as u32,
            uncomp_len: data.len() as u32,
            lh_off,
        });
    }
    let cd_off = out.len() as u32;
    for r in &recs {
        out.extend_from_slice(&[0x50, 0x4b, 0x01, 0x02]);
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&8u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&r.crc.to_le_bytes());
        out.extend_from_slice(&r.comp_len.to_le_bytes());
        out.extend_from_slice(&r.uncomp_len.to_le_bytes());
        out.extend_from_slice(&(r.name.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&r.lh_off.to_le_bytes());
        out.extend_from_slice(&r.name);
    }
    let cd_size = (out.len() as u32) - cd_off;
    out.extend_from_slice(&[0x50, 0x4b, 0x05, 0x06]);
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&(recs.len() as u16).to_le_bytes());
    out.extend_from_slice(&(recs.len() as u16).to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_off.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

#[test]
fn msgpack_wire_roundtrip_and_lz4() {
    let schema = Schema::get();
    let payload = serde_json::json!({ "name": "Kokona" });
    let wire = to_wire_model("RegisterPayload", &payload, schema);
    let back = from_wire_model("RegisterPayload", &wire, schema);
    assert_eq!(back.get("name").and_then(|v| v.as_str()), Some("Kokona"));

    // Test LZ4Block (Ext 99) request decompression
    let raw = pack_mp(&wire);
    let mut len_buf = Vec::new();
    rmpv::encode::write_value(&mut len_buf, &MpValue::from(raw.len() as u64)).unwrap();
    let mut ext_payload = len_buf;
    ext_payload.extend_from_slice(&lz4_flex::block::compress(&raw));
    let wrapped = pack_mp(&MpValue::Ext(99, ext_payload));
    let unpacked = unpack_request(&wrapped).unwrap();
    let decoded = from_wire_model("RegisterPayload", &unpacked, schema);
    assert_eq!(decoded.get("name").and_then(|v| v.as_str()), Some("Kokona"));
}

#[test]
fn local_zip_streaming_and_lru_cache_hit() {
    let dir = temp_dir("local_zip");
    let zips_dir = dir.join("zips");
    std::fs::create_dir_all(&zips_dir).unwrap();

    let payload = b"hello world streaming deflate from local zip! ".repeat(500);
    let zip_bytes = build_test_zip(&[("1/1.enc", &payload)]);
    std::fs::write(zips_dir.join("notations.zip"), &zip_bytes).unwrap();

    let mut cfg = AppConfig::default_with_data_dir(&dir);
    cfg.asset_sources = vec![AssetSourceConfig::LocalZipDir {
        id: "local".into(),
        name: "local".into(),
        path: zips_dir.to_string_lossy().to_string(),
        enabled: true,
    }];
    cfg.save().unwrap();

    let engine = SodEngine::init_with_config(cfg).unwrap();
    let count = engine.sync_assets_blocking().unwrap();
    assert_eq!(count, 1);

    let entry = engine
        .state
        .streamer
        .lookup_exact("Notations", "shared", "1/1.enc")
        .unwrap()
        .expect("indexed entry");

    let out1 = engine
        .rt
        .block_on(engine.state.streamer.read_all_bytes(&entry))
        .unwrap();
    assert_eq!(out1, payload);

    // Second read should hit LRU disk cache!
    assert!(engine.state.streamer_cache_bytes() > 0);
    let (len2, mut s2) = engine
        .rt
        .block_on(engine.state.streamer.open_stream(&entry))
        .unwrap();
    assert_eq!(len2 as usize, payload.len());
    let mut out2 = Vec::new();
    engine.rt.block_on(async {
        while let Some(c) = s2.next().await {
            out2.extend_from_slice(&c.unwrap());
        }
    });
    assert_eq!(out2, payload);
    let _ = std::fs::remove_dir_all(&dir);
}


#[test]
fn live_github_release_notations_and_spookyhash_catalog_check() {
    let dir = temp_dir("gh_live");
    let mut cfg = AppConfig::default_with_data_dir(&dir);
    cfg.asset_sources = Vec::new();
    let engine = SodEngine::init_with_config(cfg).unwrap();

    let client = reqwest::Client::new();
    // 1. Live Range test on asset-of-dreams 1.96.0-7 notations.zip -> 1/1.enc
    let target = ZipTarget {
        source_id: "gh".into(),
        source_kind: "remote".into(),
        category: "Notations".into(),
        platform: "shared".into(),
        zip_name: "notations.zip".into(),
        location: "https://github.com/Ryota537/asset-of-dreams/releases/download/1.96.0-7/notations.zip".into(),
        size_hint: None,
        auth_token: None,
    };
    let entries = engine
        .rt
        .block_on(index_remote_zip(&client, &target))
        .expect("remote CD index");
    assert_eq!(entries.len(), 1982);
    engine.state.db.insert_asset_entries(&entries).unwrap();

    let entry = engine
        .state
        .streamer
        .lookup_exact("Notations", "shared", "1/1.enc")
        .unwrap()
        .unwrap();
    assert_eq!(entry.uncomp_size, 1088);
    let bytes = engine
        .rt
        .block_on(engine.state.streamer.read_all_bytes(&entry))
        .unwrap();
    assert_eq!(bytes.len(), 1088);
    assert_eq!(crc32fast::hash(&bytes), entry.crc32);

    // 2. Verify SpookyHash V2 against real 1.96.0-7 2d-assets Android catalog.json hash!
    let cat_target = ZipTarget {
        source_id: "gh".into(),
        source_kind: "remote".into(),
        category: "2d-assets".into(),
        platform: "android".into(),
        zip_name: "2d-assets-android-1.zip".into(),
        location: "https://github.com/Ryota537/asset-of-dreams/releases/download/1.96.0-7/2d-assets-android-1.zip".into(),
        size_hint: None,
        auth_token: None,
    };
    let cat_entries = engine
        .rt
        .block_on(index_remote_zip(&client, &cat_target))
        .expect("2d-assets-android-1 CD index");
    let cat_entry = cat_entries
        .into_iter()
        .find(|e| e.rel_path == "catalog.json")
        .expect("catalog.json in 2d-assets-android-1.zip");
    let cat_bytes = engine
        .rt
        .block_on(engine.state.streamer.read_all_bytes(&cat_entry))
        .unwrap();
    assert_eq!(
        hash128_hex_le(&cat_bytes),
        "d666648796a39dc3a04ac650118c7c45",
        "SpookyHash V2 must match asset-of-dreams 1.96.0-7 2d-assets Android Catalog Hash!"
    );

    let _ = std::fs::remove_dir_all(&dir);
}


#[test]
fn end_to_end_api_realtime_h2c_and_vpn_dns() {
    let dir = temp_dir("e2e");
    let mut cfg = AppConfig::default_with_data_dir(&dir);
    cfg.asset_sources.clear();
    cfg.http_port = 0;
    cfg.https_port = 0;
    cfg.realtime_port = 0;
    cfg.asset_sources = Vec::new();
    cfg.save().unwrap();

    // Seed a local notation zip so we can test HTTP asset streaming route too
    let zips_dir = dir.join("zips");
    std::fs::create_dir_all(&zips_dir).unwrap();
    let enc_data = b"encrypted_chart_bytes_0123456789".repeat(20);
    std::fs::write(
        zips_dir.join("notations.zip"),
        build_test_zip(&[("1/1.enc", &enc_data)]),
    )
    .unwrap();
    {
        let mut c = cfg.clone();
        c.asset_sources = vec![AssetSourceConfig::LocalZipDir {
            id: "l".into(),
            name: "l".into(),
            path: zips_dir.to_string_lossy().to_string(),
            enabled: true,
        }];
        let eng_tmp = SodEngine::init_with_config(c).unwrap();
        let _ = eng_tmp.sync_assets_blocking().unwrap();
        // Reload using same dir
    }

    let engine = SodEngine::init(&dir).unwrap();
    let (http_p, https_p, rt_p) = engine.start_server().unwrap();

    engine.rt.block_on(async {
        let client = reqwest::Client::builder()
            .danger_accept_invalid_certs(true)
            .build()
            .unwrap();

        // 1. HTTPS (HTTP/2 / HTTP/1.1) POST /api/Environment
        let r_env = client
            .post(format!(
                "https://127.0.0.1:{https_p}/api/Environment?applicationVersion=2.31.3&gameVersion=2"
            ))
            .send()
            .await
            .unwrap();
        assert_eq!(r_env.status(), 200);
        assert_eq!(r_env.headers().get("X-FM").unwrap(), "0");
        let env_bytes = r_env.bytes().await.unwrap();
        // Parse 5-part CommonResponse
        let mut cur = Cursor::new(&env_bytes[..]);
        let faults = rmpv::decode::read_value(&mut cur).unwrap();
        let result = rmpv::decode::read_value(&mut cur).unwrap();
        assert_eq!(faults.as_array().unwrap().len(), 0);
        let env_json = from_wire_model("EnvironmentResult", &result, Schema::get());
        let expected_api = format!("https://lb-api.wds-stellarium.com:{https_p}");
        assert_eq!(
            env_json.get("api_endpoint").and_then(|v| v.as_str()),
            Some(expected_api.as_str())
        );
        assert_eq!(
            env_json
                .get("multi_real_time_server_url")
                .and_then(|v| v.as_str()),
            Some("https://lb-realtime.wds-stellarium.com:8443")
        );

        // 2. Register -> Authenticate -> Login -> UserData
        let reg_body = pack_mp(&to_wire_model(
            "RegisterPayload",
            &serde_json::json!({ "name": "Yae" }),
            Schema::get(),
        ));
        let r_reg = client
            .post(format!("https://127.0.0.1:{https_p}/api/Account/Register"))
            .body(reg_body)
            .send()
            .await
            .unwrap();
        assert_eq!(r_reg.status(), 200);
        let b = r_reg.bytes().await.unwrap();
        let mut c2 = Cursor::new(&b[..]);
        let _ = rmpv::decode::read_value(&mut c2).unwrap();
        let reg_res = from_wire_model(
            "AccountRegistResult",
            &rmpv::decode::read_value(&mut c2).unwrap(),
            Schema::get(),
        );
        let reg_token = reg_res.get("token").unwrap().as_str().unwrap().to_string();
        assert!(!reg_token.is_empty());

        let auth_body = pack_mp(&to_wire_model(
            "AuthenticatePayload",
            &serde_json::json!({ "login_token": reg_token }),
            Schema::get(),
        ));
        let r_auth = client
            .post(format!("https://127.0.0.1:{https_p}/api/Account/Authenticate"))
            .body(auth_body)
            .send()
            .await
            .unwrap();
        let b = r_auth.bytes().await.unwrap();
        let mut c3 = Cursor::new(&b[..]);
        let _ = rmpv::decode::read_value(&mut c3).unwrap();
        let auth_res = from_wire_model(
            "AuthenticateResult",
            &rmpv::decode::read_value(&mut c3).unwrap(),
            Schema::get(),
        );
        let session_token = auth_res.get("token").unwrap().as_str().unwrap().to_string();
        assert!(!session_token.is_empty());

        let r_login = client
            .post(format!("https://127.0.0.1:{https_p}/api/Login"))
            .header("Authorization", format!("Bearer {session_token}"))
            .send()
            .await
            .unwrap();
        assert_eq!(r_login.status(), 200);

        let r_user = client
            .get(format!("https://127.0.0.1:{https_p}/api/data/user"))
            .header("Authorization", format!("Bearer {session_token}"))
            .send()
            .await
            .unwrap();
        assert_eq!(r_user.status(), 200);
        let ub = r_user.bytes().await.unwrap();
        let mut cu = Cursor::new(&ub[..]);
        let _ = rmpv::decode::read_value(&mut cu).unwrap();
        let user_objs = rmpv::decode::read_value(&mut cu).unwrap();
        assert!(!user_objs.as_array().unwrap().is_empty());

        // 3. Streaming asset route GET /production/Notations/1/1.enc
        let r_not = client
            .get(format!("http://127.0.0.1:{http_p}/production/Notations/1/1.enc"))
            .send()
            .await
            .unwrap();
        assert_eq!(r_not.status(), 200);
        let got_not = r_not.bytes().await.unwrap();
        assert_eq!(&got_not[..], &enc_data[..]);

        // 4. Realtime h2c MagicOnion handshake
        let tcp = tokio::net::TcpStream::connect(("127.0.0.1", rt_p))
            .await
            .unwrap();
        let (mut h2_send, conn) = h2::client::handshake(tcp).await.unwrap();
        tokio::spawn(async move {
            let _ = conn.await;
        });
        let req = http::Request::builder()
            .method("POST")
            .uri("/ICircleHub/Connect")
            .header("content-type", "application/grpc")
            .body(())
            .unwrap();
        let (resp_fut, mut req_stream) = h2_send.send_request(req, false).unwrap();
        let resp = resp_fut.await.unwrap();
        assert_eq!(resp.status(), 200);
        let mut body = resp.into_body();
        let first_frame = body.data().await.unwrap().unwrap();
        // Expect 5-byte gRPC header + [0x93, 0xFF, 0x00, 0x0C]
        assert_eq!(&first_frame[5..9], &[0x93, 0xFF, 0x00, 0x0C]);

        let call = pack_mp(&MpValue::Array(vec![
            MpValue::from(1),
            MpValue::from(fnv1a32("GetChatsAsync")),
            MpValue::Nil,
        ]));
        req_stream
            .send_data(wrap_grpc_frame(&call), true)
            .unwrap();
        let reply_frame = body.data().await.unwrap().unwrap();
        let reply_val = unpack_request(&reply_frame[5..]).unwrap();
        assert_eq!(reply_val.as_array().unwrap()[0].as_i64(), Some(1));
    });

    engine.stop_server();
    let _ = std::fs::remove_dir_all(&dir);
}


#[test]
fn lan_dns_server_resolves_to_lan_ip() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let probe = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
        let port = probe.local_addr().unwrap().port();
        drop(probe);

        let (sd_tx, sd_rx) = watch::channel(false);
        let logs = sod_core::log_bus::LogBus::new();
        let tel = LiveTelemetry::new();
        let lan_ip = Ipv4Addr::new(192, 168, 31, 88);
        tokio::spawn(run_lan_dns_server(
            std::net::SocketAddr::new(Ipv4Addr::new(127, 0, 0, 1).into(), port),
            lan_ip,
            Arc::new(RwLock::new("223.5.5.5:53".to_string())),
            Arc::new(RwLock::new(HashMap::new())),
            logs,
            tel.clone(),
            sd_rx,
        ));
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;

        let client = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let mut q = vec![
            0x22, 0x33, 0x01, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        ];
        for label in ["lb-api", "wds-stellarium", "com"] {
            q.push(label.len() as u8);
            q.extend_from_slice(label.as_bytes());
        }
        q.push(0);
        q.extend_from_slice(&1u16.to_be_bytes());
        q.extend_from_slice(&1u16.to_be_bytes());

        client.send_to(&q, ("127.0.0.1", port)).await.unwrap();
        let mut buf = [0u8; 512];
        let n = tokio::time::timeout(std::time::Duration::from_secs(2), client.recv(&mut buf))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(&buf[n - 4..n], &[192, 168, 31, 88]);
        assert!(tel.snapshot().dns_intercepted >= 1);
        let _ = sd_tx.send(true);
    });
}

#[test]
fn unused_imports_check() {
    let _ = SyncProgress::default();
    let _ = sync_all_sources;
}

#[test]
fn user_maintenance_mail_unlock_music_and_export_import() {
    let dir = temp_dir("user_maint");
    let mut cfg = AppConfig::default_with_data_dir(&dir);
    cfg.asset_sources.clear();
    cfg.http_port = 0;
    cfg.https_port = 0;
    cfg.realtime_port = 0;
    cfg.lan_enabled = false;
    let engine = SodEngine::init_with_config(cfg).unwrap();
    let (http_p, _, _) = engine.start_server().unwrap();
    let base = format!("http://127.0.0.1:{http_p}");

    // Seed sample Notations entries into asset_zip_index for music unlock test
    engine
        .state
        .db
        .insert_asset_entries(&[
            sod_core::db::AssetZipEntryRecord {
                id: None,
                source_id: "test".to_string(),
                source_kind: "local".to_string(),
                category: "Notations".to_string(),
                platform: "shared".to_string(),
                rel_path: "1/1.enc".to_string(),
                zip_location: "/tmp/none.zip".to_string(),
                zip_name: "notations.zip".to_string(),
                lh_offset: 0,
                comp_size: 10,
                uncomp_size: 10,
                method: 8,
                crc32: 0,
            },
            sod_core::db::AssetZipEntryRecord {
                id: None,
                source_id: "test".to_string(),
                source_kind: "local".to_string(),
                category: "Notations".to_string(),
                platform: "shared".to_string(),
                rel_path: "2/4.enc".to_string(),
                zip_location: "/tmp/none.zip".to_string(),
                zip_name: "notations.zip".to_string(),
                lh_offset: 0,
                comp_size: 10,
                uncomp_size: 10,
                method: 8,
                crc32: 0,
            },
        ])
        .unwrap();

    engine.rt.block_on(async {
        let client = reqwest::Client::new();

        // 1. Create 2 users
        let u1_resp: serde_json::Value = client
            .post(format!("{base}/_sod/users"))
            .json(&serde_json::json!({ "name": "Kokona" }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(u1_resp["ok"], true);
        let uid1 = u1_resp["user"]["user_id"].as_i64().unwrap();

        let u2_resp: serde_json::Value = client
            .post(format!("{base}/_sod/users"))
            .json(&serde_json::json!({ "name": "Shizuka" }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let uid2 = u2_resp["user"]["user_id"].as_i64().unwrap();
        assert_ne!(uid1, uid2);

        // 2. Patch user 1 fields & verify User + Currency stay in sync
        let patch_resp: serde_json::Value = client
            .patch(format!("{base}/_sod/users/{uid1}"))
            .json(&serde_json::json!({
                "name": "Kokona-Updated",
                "coin": 12345,
                "free_jewel": 6789,
                "current_stamina": 333
            }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(patch_resp["summary"]["name"], "Kokona-Updated");
        assert_eq!(patch_resp["summary"]["coin"], 12345);
        assert_eq!(patch_resp["summary"]["free_jewel"], 6789);
        assert_eq!(patch_resp["summary"]["current_stamina"], 333);

        // 3. Send single mail & broadcast mail
        let mail_resp: serde_json::Value = client
            .post(format!("{base}/_sod/users/{uid1}/mail"))
            .json(&serde_json::json!({
                "items": [
                    { "thing_type": 13, "thing_id": 0, "quantity": 1000 },
                    { "thing_type": 15, "thing_id": 0, "quantity": 50 }
                ],
                "title": "Admin Gift",
                "description": "Enjoy!",
                "expire_days": 30
            }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(mail_resp["sent_count"], 2);
        let first_inbox_id = mail_resp["created"][0]["id"].as_i64().unwrap();
        let second_inbox_id = mail_resp["created"][1]["id"].as_i64().unwrap();

        let bc_resp: serde_json::Value = client
            .post(format!("{base}/_sod/users/broadcast-mail"))
            .json(&serde_json::json!({
                "thing_type": 12,
                "thing_id": 0,
                "quantity": 5000,
                "title": "Broadcast Coin"
            }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(bc_resp["recipient_count"], 2);
        assert_eq!(bc_resp["sent_count"], 2);

        // 4. Authenticate as game client and claim via real /api/Inboxes/* endpoints
        let acct1 = engine.state.db.get_account_by_id(uid1).unwrap().unwrap();
        let schema = Schema::get();
        let auth_payload = to_wire_model(
            "AuthenticatePayload",
            &serde_json::json!({
                "login_token": acct1.api_token.unwrap(),
            }),
            schema,
        );
        let auth_bytes = client
            .post(format!("{base}/api/Account/Authenticate"))
            .header("Content-Type", "application/vnd.msgpack")
            .body(pack_mp(&auth_payload))
            .send()
            .await
            .unwrap()
            .bytes()
            .await
            .unwrap();
        let mut c_auth = Cursor::new(&auth_bytes[..]);
        let _faults = rmpv::decode::read_value(&mut c_auth).unwrap();
        let auth_res_mp = rmpv::decode::read_value(&mut c_auth).unwrap();
        let auth_result = from_wire_model("AuthenticateResult", &auth_res_mp, schema);
        let session_jwt = auth_result["token"].as_str().unwrap().to_string();

        // CheckPackagesAsync returns unchecked gifts
        let chk_bytes = client
            .post(format!("{base}/api/Inboxes/CheckPackagesAsync"))
            .header("Authorization", format!("Bearer {session_jwt}"))
            .send()
            .await
            .unwrap()
            .bytes()
            .await
            .unwrap();
        let mut c_chk = Cursor::new(&chk_bytes[..]);
        let _ = rmpv::decode::read_value(&mut c_chk).unwrap();
        let _ = rmpv::decode::read_value(&mut c_chk).unwrap();
        let chk_present_val = rmpv::decode::read_value(&mut c_chk).unwrap();
        let chk_present = chk_present_val.as_array().unwrap();
        assert!(chk_present.len() >= 3);

        // Receive one via /api/Inboxes/:id/Receive
        let _ = client
            .post(format!("{base}/api/Inboxes/{first_inbox_id}/Receive"))
            .header("Authorization", format!("Bearer {session_jwt}"))
            .send()
            .await
            .unwrap();

        // BulkReceive second gift
        let bulk_payload = to_wire_model(
            "BulkReceivePayload",
            &serde_json::json!({ "inbox_ids": [second_inbox_id] }),
            schema,
        );
        let _ = client
            .post(format!("{base}/api/Inboxes/BulkReceive"))
            .header("Authorization", format!("Bearer {session_jwt}"))
            .header("Content-Type", "application/x-msgpack")
            .body(pack_mp(&bulk_payload))
            .send()
            .await
            .unwrap();

        // Assert credits landed
        let cur1 = engine
            .state
            .db
            .get_user_object(uid1, "Currency", uid1)
            .unwrap()
            .unwrap();
        assert_eq!(cur1["freeJewel"], 6789 + 1000);
        let inbox_row1 = engine
            .state
            .db
            .get_user_object(uid1, "Inbox", first_inbox_id)
            .unwrap()
            .unwrap();
        assert_eq!(inbox_row1["hasReceived"], true);
        assert!(!inbox_row1["receivedAt"].is_null());

        // 5. Unlock all music
        let unlock_resp: serde_json::Value = client
            .post(format!("{base}/_sod/users/{uid1}/unlock-all-music"))
            .json(&serde_json::json!({ "unlock_difficulties": true, "unlock_videos": true }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(unlock_resp["ok"], true);
        assert!(unlock_resp["report"]["total_music"].as_u64().unwrap() >= 2);
        let musics = engine.state.db.get_user_objects(uid1, "Music").unwrap();
        assert!(musics.len() >= 2);
        assert!(musics.iter().all(|m| {
            m["isPossession"] == true
                && m["stellaReleased"] == true
                && m["olivierReleaseStatus"] == 3
        }));

        // 6. Export JSON, ZIP, SQLite snapshot & test import
        let exp_json: serde_json::Value = client
            .get(format!("{base}/_sod/users/{uid1}/export?format=json"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(exp_json["format"], "sod_user_export_v1");

        let exp_zip = client
            .get(format!("{base}/_sod/users/{uid1}/export?format=zip"))
            .send()
            .await
            .unwrap()
            .bytes()
            .await
            .unwrap();
        assert_eq!(&exp_zip[..4], b"PK\x03\x04");

        let full_sqlite = client
            .get(format!("{base}/_sod/export/all?format=sqlite"))
            .send()
            .await
            .unwrap()
            .bytes()
            .await
            .unwrap();
        assert!(full_sqlite.starts_with(b"SQLite format 3\0"));
        let check_db_path = dir.join("verify_snapshot.db");
        std::fs::write(&check_db_path, &full_sqlite).unwrap();
        let snap_db = sod_core::db::Db::open(&check_db_path).unwrap();
        assert_eq!(snap_db.list_account_ids().unwrap().len(), 2);

        let disk_exp: serde_json::Value = client
            .post(format!("{base}/_sod/users/{uid1}/export-to-disk"))
            .json(&serde_json::json!({ "format": "zip" }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(disk_exp["ok"], true);
        assert!(std::path::Path::new(disk_exp["path"].as_str().unwrap()).is_file());

        // Import as new account
        let imp_resp: serde_json::Value = client
            .post(format!("{base}/_sod/users/import?mode=new"))
            .json(&exp_json)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(imp_resp["ok"], true);
        let uid3 = imp_resp["user_id"].as_i64().unwrap();
        assert_ne!(uid3, uid1);
        let cur3 = engine
            .state
            .db
            .get_user_object(uid3, "Currency", uid3)
            .unwrap()
            .unwrap();
        assert_eq!(cur3["coin"], 12345);

        // 7. Export raw SQLite DB, mutate DB, restore via POST /_sod/db/import
        let db_export_bytes = client
            .get(format!("{base}/_sod/db/export"))
            .send()
            .await
            .unwrap()
            .bytes()
            .await
            .unwrap();
        assert!(db_export_bytes.starts_with(b"SQLite format 3\0"));

        // Mutate after export: create a 4th user
        let extra_user: serde_json::Value = client
            .post(format!("{base}/_sod/users"))
            .json(&serde_json::json!({ "name": "TempUser" }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(extra_user["ok"], true);
        assert_eq!(engine.state.db.list_account_ids().unwrap().len(), 4);

        // Import pre-mutation SQLite snapshot
        let db_import_resp: serde_json::Value = client
            .post(format!("{base}/_sod/db/import"))
            .header("Content-Type", "application/octet-stream")
            .body(db_export_bytes)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(db_import_resp["ok"], true);
        assert_eq!(engine.state.db.list_account_ids().unwrap().len(), 3);
    });

    engine.stop_server();
    let _ = std::fs::remove_dir_all(&dir);
}


#[test]
fn custom_charts_custom_events_and_admin_auth() {
    let dir = temp_dir("custom_content");
    let web_dir = dir.join("mock_web");
    std::fs::create_dir_all(&web_dir).unwrap();
    std::fs::write(web_dir.join("index.html"), "<html><body>SOD Web Admin</body></html>").unwrap();

    let mut cfg = AppConfig::default_with_data_dir(&dir);
    cfg.asset_sources.clear();
    cfg.http_port = 0;
    cfg.https_port = 0;
    cfg.realtime_port = 0;
    cfg.lan_enabled = false;
    cfg.web_dir = web_dir.to_string_lossy().to_string();
    let engine = SodEngine::init_with_config(cfg).unwrap();
    let (http_p, _, _) = engine.start_server().unwrap();
    let base = format!("http://127.0.0.1:{http_p}");

    engine.rt.block_on(async {
        let client = reqwest::Client::new();

        // 1. Upload plaintext custom chart and verify live /production/Notations/<id>/<diff>.enc delivery
        let sample_chart = "# Test Custom Chart\n0.000,1,4,0\n1.500,7,4,0\n";
        let chart_resp: serde_json::Value = client
            .post(format!("{base}/_sod/custom-charts"))
            .json(&serde_json::json!({
                "music_id": 9001,
                "difficulty": 4,
                "title": "Test Custom Stella",
                "composer": "Tester",
                "level": 31,
                "chart_text": sample_chart,
                "auto_unlock": true
            }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(chart_resp["ok"], true);
        let chart_id = chart_resp["id"].as_i64().unwrap();

        let enc_resp = client
            .get(format!("{base}/production/Notations/9001/4.enc"))
            .send()
            .await
            .unwrap();
        assert_eq!(enc_resp.status(), 200);
        assert_eq!(
            enc_resp
                .headers()
                .get("x-sod-source")
                .and_then(|v| v.to_str().ok()),
            Some("custom-chart")
        );
        let enc_bytes = enc_resp.bytes().await.unwrap();
        let plain = decrypt_notation(&enc_bytes).unwrap();
        assert_eq!(String::from_utf8(plain).unwrap(), sample_chart);

        let prev_resp: serde_json::Value = client
            .get(format!("{base}/_sod/custom-charts/{chart_id}/preview"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(prev_resp["text"], sample_chart);

        // Toggle off -> returns 404
        client
            .patch(format!("{base}/_sod/custom-charts/{chart_id}/toggle"))
            .json(&serde_json::json!({ "enabled": false }))
            .send()
            .await
            .unwrap();
        let disabled_status = client
            .get(format!("{base}/production/Notations/9001/4.enc"))
            .send()
            .await
            .unwrap()
            .status();
        assert_eq!(disabled_status, 404);

        // 2. Create user & custom event with milestone + ranking rewards
        let u_resp: serde_json::Value = client
            .post(format!("{base}/_sod/users"))
            .json(&serde_json::json!({ "name": "EventTester" }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let uid = u_resp["user"]["user_id"].as_i64().unwrap();

        let ev_resp: serde_json::Value = client
            .post(format!("{base}/_sod/custom-events"))
            .json(&serde_json::json!({
                "name": "Custom Festival",
                "event_type": 20,
                "duration_days": 7,
                "point_multiplier": 2.0,
                "featured_music_ids": [9001],
                "point_rewards": [
                    { "id": 1, "required_point": 1000, "thing_type": 13, "thing_id": 0, "thing_quantity": 500 }
                ],
                "ranking_rewards": [
                    {
                        "id": 1,
                        "target_highest_rank": 1,
                        "target_lowest_rank": 5,
                        "rewards": [
                            { "thing_type": 13, "thing_id": 0, "thing_quantity": 3000 }
                        ]
                    }
                ]
            }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(ev_resp["ok"], true);
        let eid = ev_resp["event_id"].as_i64().unwrap();

        // /api/Events/GetAvailableEvents returns our custom EventMaster
        let avail_bytes = client
            .get(format!("{base}/api/Events/GetAvailableEvents"))
            .send()
            .await
            .unwrap()
            .bytes()
            .await
            .unwrap();
        let mut c_avail = Cursor::new(&avail_bytes[..]);
        let _ = rmpv::decode::read_value(&mut c_avail).unwrap();
        let avail_res = rmpv::decode::read_value(&mut c_avail).unwrap();
        let ev_arr = avail_res.as_array().unwrap();
        assert_eq!(ev_arr.len(), 1);
        let first_ev = from_wire_model("EventMaster", &ev_arr[0], Schema::get());
        assert_eq!(first_ev["id_"], eid);

        // Grant points crossing milestone -> sends milestone gift to Inbox
        let gp_resp: serde_json::Value = client
            .post(format!("{base}/_sod/custom-events/{eid}/grant-points"))
            .json(&serde_json::json!({ "user_id": uid, "points": 1200 }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(gp_resp["total_points"], 1200);
        assert_eq!(gp_resp["rewards_sent"], 1);

        // Distribute ranking -> sends rank 1 reward to Inbox
        let dist_resp: serde_json::Value = client
            .post(format!("{base}/_sod/custom-events/{eid}/distribute-ranking"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(dist_resp["recipient_count"], 1);
        assert_eq!(dist_resp["mail_count"], 1);

        let inboxes = engine.state.db.get_user_objects(uid, "Inbox").unwrap();
        assert!(inboxes
            .iter()
            .any(|ib| ib["title"].as_str() == Some("[活动奖励] Custom Festival")));
        assert!(inboxes
            .iter()
            .any(|ib| ib["title"].as_str() == Some("[排名结算] Custom Festival")));

        // 3. Static Flutter Web Admin serving check
        let web_html = client
            .get(format!("{base}/admin/"))
            .send()
            .await
            .unwrap()
            .text()
            .await
            .unwrap();
        assert!(web_html.contains("SOD Web Admin"));

        // 4. Enable admin_token and verify auth guard on /_sod/* without affecting /api/*
        let mut cfg_now = client
            .get(format!("{base}/_sod/config"))
            .send()
            .await
            .unwrap()
            .json::<serde_json::Value>()
            .await
            .unwrap();
        cfg_now["admin_token"] = serde_json::json!("secret-token-123");
        client
            .post(format!("{base}/_sod/config"))
            .json(&cfg_now)
            .send()
            .await
            .unwrap();

        let unauth_status = client
            .get(format!("{base}/_sod/users"))
            .send()
            .await
            .unwrap()
            .status();
        assert_eq!(unauth_status, 401);

        let auth_status = client
            .get(format!("{base}/_sod/users"))
            .header("X-Admin-Token", "secret-token-123")
            .send()
            .await
            .unwrap()
            .status();
        assert_eq!(auth_status, 200);

        let game_ping = client
            .get(format!("{base}/api/Environment/Ping"))
            .send()
            .await
            .unwrap()
            .status();
        assert_eq!(game_ping, 200);
    });

    engine.stop_server();
    let _ = std::fs::remove_dir_all(&dir);
}


#[test]
fn http_proxy_mitm_connect_and_plain_http_end_to_end() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::{TcpListener, TcpStream};

    let dir = temp_dir("http_proxy_e2e");
    let mut cfg = AppConfig::default_with_data_dir(&dir);
    cfg.asset_sources.clear();
    cfg.http_port = 0;
    cfg.https_port = 0;
    cfg.realtime_port = 0;
    cfg.proxy_port = 0;
    cfg.lan_enabled = false;

    let engine = SodEngine::init_with_config(cfg).unwrap();
    let proxy_port = engine.start_proxy_vpn().unwrap();

    engine.rt.block_on(async {
        // 1. Plain HTTP MITM
        {
            let mut s = TcpStream::connect(("127.0.0.1", proxy_port)).await.unwrap();
            s.write_all(
                b"GET http://lb-api.wds-stellarium.com/api/Environment/Ping HTTP/1.1\r\nHost: lb-api.wds-stellarium.com\r\nConnection: close\r\n\r\n",
            )
            .await
            .unwrap();
            let mut resp = Vec::new();
            s.read_to_end(&mut resp).await.unwrap();
            let text = String::from_utf8_lossy(&resp);
            assert!(
                text.starts_with("HTTP/1.1 200 OK"),
                "Expected plain HTTP MITM 200 OK, got: {text:?}"
            );
            assert!(engine.state.telemetry.snapshot().api_requests >= 1);
            assert!(engine.state.telemetry.snapshot().dns_intercepted >= 1);
        }

        // 2. HTTPS CONNECT MITM on port 443 + TLS handshake + POST /api/Environment
        {
            let mut s = TcpStream::connect(("127.0.0.1", proxy_port)).await.unwrap();
            s.write_all(
                b"CONNECT lb-api.wds-stellarium.com:443 HTTP/1.1\r\nHost: lb-api.wds-stellarium.com:443\r\n\r\n",
            )
            .await
            .unwrap();
            let mut hdr = vec![0u8; 256];
            let n = s.read(&mut hdr).await.unwrap();
            let hdr_str = String::from_utf8_lossy(&hdr[..n]);
            assert!(
                hdr_str.contains("200 Connection Established"),
                "Expected 200 Connection Established, got: {hdr_str:?}"
            );

            let ca_pem = engine.state.ca_cert_pem.read().await.clone();
            let mut reader = std::io::BufReader::new(ca_pem.as_bytes());
            let certs: Vec<_> = rustls_pemfile::certs(&mut reader)
                .collect::<Result<Vec<_>, _>>()
                .unwrap();
            let mut roots = tokio_rustls::rustls::RootCertStore::empty();
            for c in certs {
                roots.add(c).unwrap();
            }
            let tls_cfg = Arc::new(
                tokio_rustls::rustls::ClientConfig::builder()
                    .with_root_certificates(roots)
                    .with_no_client_auth(),
            );
            let connector = tokio_rustls::TlsConnector::from(tls_cfg);
            let server_name = tokio_rustls::rustls::pki_types::ServerName::try_from(
                "lb-api.wds-stellarium.com",
            )
            .unwrap()
            .to_owned();
            let mut tls_stream = connector.connect(server_name, s).await.unwrap();
            tls_stream
                .write_all(
                    b"POST /api/Environment?applicationVersion=2.31.3 HTTP/1.1\r\nHost: lb-api.wds-stellarium.com\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                )
                .await
                .unwrap();
            let mut resp = Vec::new();
            tls_stream.read_to_end(&mut resp).await.unwrap();
            let resp_head = String::from_utf8_lossy(&resp[..resp.len().min(512)]);
            assert!(
                resp_head.contains("200 OK") && resp_head.contains("application/vnd.msgpack"),
                "Expected HTTPS MITM 200 OK msgpack, got: {resp_head:?}"
            );
        }

        // 3. Transparent non-game passthrough via CONNECT
        {
            let echo_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let echo_port = echo_listener.local_addr().unwrap().port();
            let echo_task = tokio::spawn(async move {
                if let Ok((mut c, _)) = echo_listener.accept().await {
                    let mut buf = [0u8; 64];
                    if let Ok(n) = c.read(&mut buf).await {
                        let _ = c.write_all(&buf[..n]).await;
                    }
                }
            });

            let mut s = TcpStream::connect(("127.0.0.1", proxy_port)).await.unwrap();
            let req = format!(
                "CONNECT 127.0.0.1:{echo_port} HTTP/1.1\r\nHost: 127.0.0.1:{echo_port}\r\n\r\n"
            );
            s.write_all(req.as_bytes()).await.unwrap();
            let mut hdr = vec![0u8; 256];
            let n = s.read(&mut hdr).await.unwrap();
            assert!(String::from_utf8_lossy(&hdr[..n]).contains("200 Connection Established"));

            s.write_all(b"hello-passthrough").await.unwrap();
            let mut echo = vec![0u8; 32];
            let en = s.read(&mut echo).await.unwrap();
            assert_eq!(&echo[..en], b"hello-passthrough");
            let _ = echo_task.await;
        }
    });

    engine.stop_vpn();
    engine.stop_server();
    let _ = std::fs::remove_dir_all(&dir);
}


#[test]
fn apply_mirror_only_rewrites_github_urls_and_avoids_double_prefix() {
    let dir = temp_dir("github_mirror_cfg");
    let cfg = AppConfig::default_with_data_dir(&dir);
    assert_eq!(cfg.github_mirror, "https://gh-proxy.com/");

    assert_eq!(
        apply_mirror(
            "https://github.com/Ryota537/asset-of-dreams/releases/download/v1/Notations.zip",
            "https://gh-proxy.com/"
        ),
        "https://gh-proxy.com/https://github.com/Ryota537/asset-of-dreams/releases/download/v1/Notations.zip"
    );
    assert_eq!(
        apply_mirror(
            "https://github.com/Ryota537/asset-of-dreams/releases/download/v1/Notations.zip",
            "https://gh-proxy.com"
        ),
        "https://gh-proxy.com/https://github.com/Ryota537/asset-of-dreams/releases/download/v1/Notations.zip"
    );
    assert_eq!(
        apply_mirror(
            "https://gh-proxy.com/https://github.com/Ryota537/asset-of-dreams/releases/download/v1/Notations.zip",
            "https://gh-proxy.com/"
        ),
        "https://gh-proxy.com/https://github.com/Ryota537/asset-of-dreams/releases/download/v1/Notations.zip"
    );
    assert_eq!(
        apply_mirror("https://cdn.example.com/a/b.zip", "https://gh-proxy.com/"),
        "https://cdn.example.com/a/b.zip"
    );
    assert_eq!(
        apply_mirror("https://github.com/a/b.zip", ""),
        "https://github.com/a/b.zip"
    );

    let _ = std::fs::remove_dir_all(&dir);
}


#[test]
fn tun_stack_dns_and_tcp_http_and_https_end_to_end() {
    use smoltcp::iface::{Config as IfaceConfig, Interface, SocketSet};
    use smoltcp::phy::{Device, DeviceCapabilities, Medium, RxToken, TxToken};
    use smoltcp::socket::tcp::{self, SocketBuffer};
    use smoltcp::time::Instant as SmolInstant;
    use smoltcp::wire::{HardwareAddress, IpAddress, IpCidr, IpEndpoint, Ipv4Address};
    use sod_core::vpn::tun_stack::build_ipv4_udp_packet;
    use std::collections::VecDeque;
    use std::io::Read as _;

    struct ClientRx(Vec<u8>);
    impl RxToken for ClientRx {
        fn consume<R, F>(mut self, f: F) -> R
        where
            F: FnOnce(&mut [u8]) -> R,
        {
            f(&mut self.0)
        }
    }
    struct ClientTx(Arc<SodEngine>);
    impl TxToken for ClientTx {
        fn consume<R, F>(self, len: usize, f: F) -> R
        where
            F: FnOnce(&mut [u8]) -> R,
        {
            let mut buf = vec![0u8; len];
            let res = f(&mut buf);
            self.0.push_vpn_packet(&buf);
            res
        }
    }
    struct MockClientTun {
        rx_queue: VecDeque<Vec<u8>>,
        engine: Arc<SodEngine>,
    }
    impl Device for MockClientTun {
        type RxToken<'a> = ClientRx where Self: 'a;
        type TxToken<'a> = ClientTx where Self: 'a;
        fn receive(
            &mut self,
            _ts: SmolInstant,
        ) -> Option<(Self::RxToken<'_>, Self::TxToken<'_>)> {
            let p = self.rx_queue.pop_front()?;
            Some((ClientRx(p), ClientTx(self.engine.clone())))
        }
        fn transmit(&mut self, _ts: SmolInstant) -> Option<Self::TxToken<'_>> {
            Some(ClientTx(self.engine.clone()))
        }
        fn capabilities(&self) -> DeviceCapabilities {
            let mut caps = DeviceCapabilities::default();
            caps.medium = Medium::Ip;
            caps.max_transmission_unit = 1500;
            caps
        }
    }

    let dir = temp_dir("tun_stack_e2e");
    let mut cfg = AppConfig::default_with_data_dir(&dir);
    cfg.asset_sources.clear();
    cfg.http_port = 0;
    cfg.https_port = 0;
    cfg.realtime_port = 0;
    cfg.proxy_port = 0;
    cfg.lan_enabled = false;

    let engine = SodEngine::init_with_config(cfg).unwrap();
    let (tun_out_tx, mut tun_out_rx) = tokio::sync::mpsc::unbounded_channel::<Vec<u8>>();
    engine
        .start_vpn_with_writer(move |pkt| {
            let _ = tun_out_tx.send(pkt.to_vec());
        })
        .unwrap();

    engine.rt.block_on(async {
        // 1. Verify DNS over TUN (10.8.0.2 -> 10.8.0.1:53 -> 198.18.0.1)
        let mut dns_q = Vec::new();
        dns_q.extend_from_slice(&[0x12, 0x34, 0x01, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00]);
        for label in ["lb-api", "wds-stellarium", "com"] {
            dns_q.push(label.len() as u8);
            dns_q.extend_from_slice(label.as_bytes());
        }
        dns_q.push(0);
        dns_q.extend_from_slice(&[0x00, 0x01, 0x00, 0x01]);
        let udp_pkt = build_ipv4_udp_packet(
            Ipv4Addr::new(10, 8, 0, 2),
            53530,
            Ipv4Addr::new(10, 8, 0, 1),
            53,
            &dns_q,
        );
        engine.push_vpn_packet(&udp_pkt);

        let dns_reply = tokio::time::timeout(std::time::Duration::from_secs(3), async {
            loop {
                if let Some(pkt) = tun_out_rx.recv().await {
                    if pkt.len() >= 28 && pkt[9] == 17 {
                        return pkt;
                    }
                }
            }
        })
        .await
        .expect("timed out waiting for TUN DNS reply");
        assert!(dns_reply.ends_with(&[198, 18, 0, 1]));
        assert!(engine.state.telemetry.snapshot().dns_intercepted >= 1);

        // Set up smoltcp client interface for TCP tests
        let mut dev = MockClientTun {
            rx_queue: VecDeque::new(),
            engine: engine.clone(),
        };
        let mut iface = Interface::new(
            IfaceConfig::new(HardwareAddress::Ip),
            &mut dev,
            SmolInstant::now(),
        );
        iface.update_ip_addrs(|a| {
            let _ = a.push(IpCidr::new(IpAddress::v4(10, 8, 0, 2), 24));
        });
        iface
            .routes_mut()
            .add_default_ipv4_route(Ipv4Address::new(10, 8, 0, 1))
            .unwrap();
        let mut sockets = SocketSet::new(vec![]);

        // 2. HTTP over TUN -> 198.18.0.1:80
        {
            let rx_buf = SocketBuffer::new(vec![0; 32768]);
            let tx_buf = SocketBuffer::new(vec![0; 32768]);
            let mut sock = tcp::Socket::new(rx_buf, tx_buf);
            sock.connect(
                iface.context(),
                IpEndpoint::new(IpAddress::v4(198, 18, 0, 1), 80),
                41001,
            )
            .unwrap();
            let handle = sockets.add(sock);

            let mut sent = false;
            let mut resp = Vec::new();
            let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
            while tokio::time::Instant::now() < deadline {
                while let Ok(pkt) = tun_out_rx.try_recv() {
                    dev.rx_queue.push_back(pkt);
                }
                iface.poll(SmolInstant::now(), &mut dev, &mut sockets);
                let s = sockets.get_mut::<tcp::Socket>(handle);
                if s.can_send() && !sent {
                    s.send_slice(b"GET /api/Environment/Ping HTTP/1.1\r\nHost: lb-api.wds-stellarium.com\r\nConnection: close\r\n\r\n").unwrap();
                    sent = true;
                }
                if s.can_recv() {
                    let mut tmp = [0u8; 4096];
                    if let Ok(n) = s.recv_slice(&mut tmp) {
                        resp.extend_from_slice(&tmp[..n]);
                    }
                }
                if sent && !s.is_active() && resp.windows(4).any(|w| w == b"\r\n\r\n") {
                    break;
                }
                if String::from_utf8_lossy(&resp).contains("HTTP/1.1 200 OK")
                    && resp.contains(&b'}')
                {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(2)).await;
            }
            let text = String::from_utf8_lossy(&resp);
            assert!(
                text.contains("HTTP/1.1 200 OK"),
                "Expected TUN HTTP 200 OK, got: {text:?}"
            );
            assert!(engine.state.telemetry.snapshot().api_requests >= 1);
            sockets.remove(handle);
        }

        // 3. HTTPS/TLS over TUN -> 198.18.0.1:443 with generated CA cert
        {
            let ca_pem = engine.state.ca_cert_pem.read().await.clone();
            let mut reader = std::io::BufReader::new(ca_pem.as_bytes());
            let certs: Vec<_> = rustls_pemfile::certs(&mut reader)
                .collect::<Result<Vec<_>, _>>()
                .unwrap();
            let mut roots = tokio_rustls::rustls::RootCertStore::empty();
            for c in certs {
                roots.add(c).unwrap();
            }
            let tls_cfg = Arc::new(
                tokio_rustls::rustls::ClientConfig::builder()
                    .with_root_certificates(roots)
                    .with_no_client_auth(),
            );
            let server_name = tokio_rustls::rustls::pki_types::ServerName::try_from(
                "lb-api.wds-stellarium.com",
            )
            .unwrap()
            .to_owned();
            let mut tls_conn =
                tokio_rustls::rustls::ClientConnection::new(tls_cfg, server_name).unwrap();

            let rx_buf = SocketBuffer::new(vec![0; 65536]);
            let tx_buf = SocketBuffer::new(vec![0; 65536]);
            let mut sock = tcp::Socket::new(rx_buf, tx_buf);
            sock.connect(
                iface.context(),
                IpEndpoint::new(IpAddress::v4(198, 18, 0, 1), 443),
                41002,
            )
            .unwrap();
            let handle = sockets.add(sock);

            let mut http_req_written = false;
            let mut tls_plain = Vec::new();
            let mut tls_out_pending = VecDeque::<u8>::new();
            let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(6);
            while tokio::time::Instant::now() < deadline {
                while let Ok(pkt) = tun_out_rx.try_recv() {
                    dev.rx_queue.push_back(pkt);
                }
                iface.poll(SmolInstant::now(), &mut dev, &mut sockets);
                let s = sockets.get_mut::<tcp::Socket>(handle);
                if s.is_active() && s.may_send() {
                    if !http_req_written && !tls_conn.is_handshaking() {
                        tls_conn
                            .writer()
                            .write_all(b"POST /api/Environment?applicationVersion=2.31.3 HTTP/1.1\r\nHost: lb-api.wds-stellarium.com\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                            .unwrap();
                        http_req_written = true;
                    }
                    while tls_conn.wants_write() {
                        let _ = tls_conn.write_tls(&mut tls_out_pending);
                    }
                    while !tls_out_pending.is_empty() && s.can_send() {
                        let (front, _) = tls_out_pending.as_slices();
                        if front.is_empty() {
                            break;
                        }
                        match s.send_slice(front) {
                            Ok(n) if n > 0 => {
                                tls_out_pending.drain(..n);
                            }
                            _ => break,
                        }
                    }
                }
                if s.can_recv() {
                    let mut tmp = [0u8; 8192];
                    if let Ok(n) = s.recv_slice(&mut tmp) {
                        if n > 0 {
                            let mut cur = Cursor::new(&tmp[..n]);
                            while cur.position() < n as u64 {
                                match tls_conn.read_tls(&mut cur) {
                                    Ok(0) => break,
                                    Ok(_) => {
                                        let _ = tls_conn.process_new_packets().unwrap();
                                    }
                                    Err(_) => break,
                                }
                            }
                        }
                    }
                }
                let mut plain_buf = [0u8; 4096];
                while let Ok(n) = tls_conn.reader().read(&mut plain_buf) {
                    if n == 0 {
                        break;
                    }
                    tls_plain.extend_from_slice(&plain_buf[..n]);
                }
                if String::from_utf8_lossy(&tls_plain).contains("application/vnd.msgpack") {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(2)).await;
            }
            let head = String::from_utf8_lossy(&tls_plain[..tls_plain.len().min(512)]);
            assert!(
                head.contains("200 OK") && head.contains("application/vnd.msgpack"),
                "Expected TUN HTTPS 200 OK msgpack, got: {head:?}"
            );
            sockets.remove(handle);
        }
    });

    engine.stop_vpn();
    engine.stop_server();
    let _ = std::fs::remove_dir_all(&dir);
}


#[cfg(unix)]
#[test]
fn nonblocking_tun_fd_dns_roundtrip() {
    use sod_core::vpn::tun_stack::build_ipv4_udp_packet;
    use std::os::unix::io::IntoRawFd;
    use std::os::unix::net::UnixDatagram;

    let dir = temp_dir("nb_tun_fd");
    let mut cfg = AppConfig::default_with_data_dir(&dir);
    cfg.asset_sources.clear();
    cfg.http_port = 0;
    cfg.https_port = 0;
    cfg.realtime_port = 0;
    cfg.proxy_port = 0;
    cfg.lan_enabled = false;

    let engine = SodEngine::init_with_config(cfg).unwrap();
    let (tun_sock, peer_sock) = UnixDatagram::pair().unwrap();
    tun_sock.set_nonblocking(true).unwrap();
    peer_sock.set_nonblocking(true).unwrap();
    peer_sock
        .set_read_timeout(Some(std::time::Duration::from_secs(3)))
        .unwrap();

    engine.start_vpn_fd(tun_sock.into_raw_fd()).unwrap();

    // Sleep briefly while the fd is empty so any reader that exits on EAGAIN/WouldBlock fails here.
    std::thread::sleep(std::time::Duration::from_millis(40));

    let mut dns_q = Vec::new();
    dns_q.extend_from_slice(&[0x56, 0x78, 0x01, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00]);
    for label in ["lb-api", "wds-stellarium", "com"] {
        dns_q.push(label.len() as u8);
        dns_q.extend_from_slice(label.as_bytes());
    }
    dns_q.push(0);
    dns_q.extend_from_slice(&[0x00, 0x01, 0x00, 0x01]);
    let udp_pkt = build_ipv4_udp_packet(
        Ipv4Addr::new(10, 8, 0, 2),
        54321,
        Ipv4Addr::new(10, 8, 0, 1),
        53,
        &dns_q,
    );
    peer_sock.send(&udp_pkt).unwrap();

    let mut reply_buf = [0u8; 2048];
    let mut got = None;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    while std::time::Instant::now() < deadline {
        match peer_sock.recv(&mut reply_buf) {
            Ok(n) if n >= 28 => {
                got = Some(reply_buf[..n].to_vec());
                break;
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            Err(e) => panic!("unexpected peer recv error: {e}"),
            Ok(_) => {}
        }
    }

    let reply = got.expect("expected DNS reply from non-blocking TUN fd");
    assert!(reply.ends_with(&[198, 18, 0, 1]));
    assert!(engine.state.telemetry.snapshot().dns_intercepted >= 1);

    engine.stop_vpn();
    engine.stop_server();
    let _ = std::fs::remove_dir_all(&dir);
}


#[test]
fn authenticate_auto_provisions_external_login_token() {
    let dir = temp_dir("ext_auth");
    let mut cfg = AppConfig::default_with_data_dir(&dir);
    cfg.asset_sources.clear();
    cfg.http_port = 0;
    cfg.https_port = 0;
    cfg.realtime_port = 0;
    cfg.proxy_port = 0;
    cfg.lan_enabled = false;

    let engine = SodEngine::init_with_config(cfg).unwrap();
    let (http_p, _, _) = engine.start_server().unwrap();
    let base = format!("http://127.0.0.1:{http_p}");

    engine.rt.block_on(async {
        let client = reqwest::Client::new();
        let ext_token = "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.external_official_login_token.sig";

        let call_auth = || {
            let client = client.clone();
            let base = base.clone();
            async move {
                let auth_body = pack_mp(&to_wire_model(
                    "AuthenticatePayload",
                    &serde_json::json!({
                        "login_token": ext_token,
                        "game_version": "Android",
                        "application_version": "2.31.3"
                    }),
                    Schema::get(),
                ));
                let resp = client
                    .post(format!("{base}/api/Account/Authenticate"))
                    .body(auth_body)
                    .send()
                    .await
                    .unwrap();
                assert_eq!(resp.status(), 200);
                let b = resp.bytes().await.unwrap();
                let mut cur = Cursor::new(&b[..]);
                let _ = rmpv::decode::read_value(&mut cur).unwrap();
                let res = from_wire_model(
                    "AuthenticateResult",
                    &rmpv::decode::read_value(&mut cur).unwrap(),
                    Schema::get(),
                );
                res.get("token").unwrap().as_str().unwrap().to_string()
            }
        };

        let s1 = call_auth().await;
        assert!(!s1.is_empty());
        assert_eq!(engine.state.db.list_account_ids().unwrap().len(), 1);

        let s2 = call_auth().await;
        assert!(!s2.is_empty());
        assert_eq!(engine.state.db.list_account_ids().unwrap().len(), 1);

        let r_login = client
            .post(format!("{base}/api/Login"))
            .header("Authorization", format!("Bearer {s2}"))
            .send()
            .await
            .unwrap();
        assert_eq!(r_login.status(), 200);

        let r_user = client
            .get(format!("{base}/api/data/user"))
            .header("Authorization", format!("Bearer {s2}"))
            .send()
            .await
            .unwrap();
        assert_eq!(r_user.status(), 200);
    });

    engine.stop_server();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn catalog_prebuild_concurrent_and_multi_chunk_range_download() {
    use axum::extract::State;
    use axum::http::{header, HeaderMap, StatusCode};
    use axum::response::IntoResponse;
    use axum::routing::get;
    use axum::Router;
    use std::sync::atomic::{AtomicUsize, Ordering};

    // Pseudo-random ~2.6 MiB payload so DEFLATE compressed size exceeds 2 MiB (triggers 3+ Range chunks)
    let mut big_payload = Vec::with_capacity(2_600_000);
    let mut x: u64 = 0x9e37_79b9_7f4a_7c15;
    while big_payload.len() < 2_600_000 {
        x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        big_payload.extend_from_slice(&x.to_le_bytes());
    }
    let small_2d = br#"{"m_LocatorId":"2d"}"#.to_vec();
    let small_cri = br#"{"m_LocatorId":"cri"}"#.to_vec();

    let zip_3d = Arc::new(build_test_zip(&[("catalog.json", &big_payload)]));
    let zip_cri = Arc::new(build_test_zip(&[("catalog.json", &small_cri)]));

    let dir = temp_dir("catalog_prebuild");
    let local_zip_path = dir.join("2d-assets-android.zip");
    std::fs::write(&local_zip_path, build_test_zip(&[("catalog.json", &small_2d)])).unwrap();

    let mut cfg = AppConfig::default_with_data_dir(&dir);
    cfg.asset_sources.clear();
    cfg.http_port = 0;
    cfg.https_port = 0;
    cfg.realtime_port = 0;
    cfg.proxy_port = 0;
    cfg.lan_enabled = false;
    let engine = SodEngine::init_with_config(cfg).unwrap();

    let range_hits = Arc::new(AtomicUsize::new(0));
    engine.rt.block_on(async {
        #[derive(Clone)]
        struct RangeMock {
            z3d: Arc<Vec<u8>>,
            zcri: Arc<Vec<u8>>,
            hits: Arc<AtomicUsize>,
        }
        fn serve_slice(data: &[u8], hdrs: &HeaderMap, hits: &AtomicUsize) -> impl IntoResponse {
            if let Some(r) = hdrs.get(header::RANGE).and_then(|v| v.to_str().ok()) {
                hits.fetch_add(1, Ordering::Relaxed);
                let spec = r.trim_start_matches("bytes=");
                let (s_str, e_str) = spec.split_once('-').unwrap();
                let s: usize = s_str.parse().unwrap();
                let e: usize = e_str.parse::<usize>().unwrap().min(data.len() - 1);
                return (
                    StatusCode::PARTIAL_CONTENT,
                    [
                        (
                            header::CONTENT_RANGE,
                            format!("bytes {s}-{e}/{}", data.len()),
                        ),
                        (header::CONTENT_LENGTH, (e - s + 1).to_string()),
                    ],
                    data[s..=e].to_vec(),
                )
                    .into_response();
            }
            (StatusCode::OK, data.to_vec()).into_response()
        }

        let app = Router::new()
            .route(
                "/3d.zip",
                get(|State(st): State<RangeMock>, hdrs: HeaderMap| async move {
                    serve_slice(&st.z3d, &hdrs, &st.hits)
                }),
            )
            .route(
                "/cri.zip",
                get(|State(st): State<RangeMock>, hdrs: HeaderMap| async move {
                    serve_slice(&st.zcri, &hdrs, &st.hits)
                }),
            )
            .with_state(RangeMock {
                z3d: zip_3d.clone(),
                zcri: zip_cri.clone(),
                hits: range_hits.clone(),
            });

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server_task = tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });

        let client = reqwest::Client::new();
        let t2d = ZipTarget {
            source_id: "local".into(),
            source_kind: "local".into(),
            category: "2d-assets".into(),
            platform: "android".into(),
            zip_name: "2d-assets-android.zip".into(),
            location: local_zip_path.to_string_lossy().to_string(),
            size_hint: None,
            auth_token: None,
        };
        let t3d = ZipTarget {
            source_id: "mock".into(),
            source_kind: "remote".into(),
            category: "3d-assets".into(),
            platform: "android".into(),
            zip_name: "3d-assets-android.zip".into(),
            location: format!("http://{addr}/3d.zip"),
            size_hint: Some(zip_3d.len() as u64),
            auth_token: None,
        };
        let tcri = ZipTarget {
            source_id: "mock".into(),
            source_kind: "remote".into(),
            category: "cri-assets".into(),
            platform: "android".into(),
            zip_name: "cri-assets-android.zip".into(),
            location: format!("http://{addr}/cri.zip"),
            size_hint: Some(zip_cri.len() as u64),
            auth_token: None,
        };

        let mut entries = sod_core::assets::indexer::index_local_zip(&t2d).await.unwrap();
        entries.extend(index_remote_zip(&client, &t3d).await.unwrap());
        entries.extend(index_remote_zip(&client, &tcri).await.unwrap());
        engine.state.db.insert_asset_entries(&entries).unwrap();

        let hits_before_build = range_hits.load(Ordering::Relaxed);
        let built = engine
            .state
            .catalog
            .prebuild_all(
                &["android".to_string()],
                Some(engine.state.sync_progress.clone()),
            )
            .await
            .unwrap();
        assert_eq!(built, 3);
        let hits_during_build = range_hits.load(Ordering::Relaxed) - hits_before_build;
        assert!(
            hits_during_build >= 4,
            "expected >=4 Range requests (LFH + multi-chunk 3d + cri), got {hits_during_build}"
        );

        let cached = engine.state.catalog.cached_catalogs();
        assert_eq!(
            cached,
            vec![
                "2d-assets/android".to_string(),
                "3d-assets/android".to_string(),
                "cri-assets/android".to_string(),
            ]
        );
        // Raw JSON is not kept on disk and LRU cache is not bloated by catalogs
        assert!(!dir.join("catalog_cache/3d-assets_android.json").exists());
        assert!(dir.join("catalog_cache/3d-assets_android.json.br").exists());
        assert!(dir.join("catalog_cache/3d-assets_android.hash").exists());
        assert_eq!(engine.state.db.total_cache_bytes().unwrap(), 0);

        let (h_bytes, _) = engine
            .state
            .catalog
            .catalog_hash("3d-assets", "android")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            String::from_utf8(h_bytes).unwrap(),
            hash128_hex_le(&big_payload)
        );
        let (br_bytes, _) = engine
            .state
            .catalog
            .catalog_br("3d-assets", "android")
            .await
            .unwrap()
            .unwrap();
        assert!(!br_bytes.is_empty());

        server_task.abort();
    });

    let _ = std::fs::remove_dir_all(&dir);
}


#[test]
fn tun_stack_handles_simultaneous_syn_burst_without_rst() {
    use smoltcp::iface::{Config as IfaceConfig, Interface, SocketSet};
    use smoltcp::phy::{Device, DeviceCapabilities, Medium, RxToken, TxToken};
    use smoltcp::socket::tcp::{self, SocketBuffer};
    use smoltcp::time::Instant as SmolInstant;
    use smoltcp::wire::{HardwareAddress, IpAddress, IpCidr, IpEndpoint, Ipv4Address};
    use std::collections::VecDeque;

    struct ClientRx(Vec<u8>);
    impl RxToken for ClientRx {
        fn consume<R, F>(mut self, f: F) -> R
        where
            F: FnOnce(&mut [u8]) -> R,
        {
            f(&mut self.0)
        }
    }
    struct ClientTx(Arc<SodEngine>);
    impl TxToken for ClientTx {
        fn consume<R, F>(self, len: usize, f: F) -> R
        where
            F: FnOnce(&mut [u8]) -> R,
        {
            let mut buf = vec![0u8; len];
            let res = f(&mut buf);
            self.0.push_vpn_packet(&buf);
            res
        }
    }
    struct MockClientTun {
        rx_queue: VecDeque<Vec<u8>>,
        engine: Arc<SodEngine>,
    }
    impl Device for MockClientTun {
        type RxToken<'a> = ClientRx where Self: 'a;
        type TxToken<'a> = ClientTx where Self: 'a;
        fn receive(&mut self, _ts: SmolInstant) -> Option<(Self::RxToken<'_>, Self::TxToken<'_>)> {
            let p = self.rx_queue.pop_front()?;
            Some((ClientRx(p), ClientTx(self.engine.clone())))
        }
        fn transmit(&mut self, _ts: SmolInstant) -> Option<Self::TxToken<'_>> {
            Some(ClientTx(self.engine.clone()))
        }
        fn capabilities(&self) -> DeviceCapabilities {
            let mut caps = DeviceCapabilities::default();
            caps.medium = Medium::Ip;
            caps.max_transmission_unit = 1500;
            caps
        }
    }

    let dir = temp_dir("tun_syn_burst");
    let mut cfg = AppConfig::default_with_data_dir(&dir);
    cfg.asset_sources.clear();
    cfg.http_port = 0;
    cfg.https_port = 0;
    cfg.realtime_port = 0;
    cfg.proxy_port = 0;
    cfg.lan_enabled = false;

    let engine = SodEngine::init_with_config(cfg).unwrap();
    let (tun_out_tx, mut tun_out_rx) = tokio::sync::mpsc::unbounded_channel::<Vec<u8>>();
    engine
        .start_vpn_with_writer(move |pkt| {
            let _ = tun_out_tx.send(pkt.to_vec());
        })
        .unwrap();

    engine.rt.block_on(async {
        let mut dev = MockClientTun {
            rx_queue: VecDeque::new(),
            engine: engine.clone(),
        };
        let mut iface = Interface::new(
            IfaceConfig::new(HardwareAddress::Ip),
            &mut dev,
            SmolInstant::now(),
        );
        iface.update_ip_addrs(|a| {
            let _ = a.push(IpCidr::new(IpAddress::v4(10, 8, 0, 2), 24));
        });
        iface
            .routes_mut()
            .add_default_ipv4_route(Ipv4Address::new(10, 8, 0, 1))
            .unwrap();
        let mut sockets = SocketSet::new(vec![]);

        let mut handles = Vec::new();
        for port in [42001u16, 42002, 42003] {
            let mut sock = tcp::Socket::new(
                SocketBuffer::new(vec![0; 16384]),
                SocketBuffer::new(vec![0; 16384]),
            );
            sock.connect(
                iface.context(),
                IpEndpoint::new(IpAddress::v4(198, 18, 0, 2), 80),
                port,
            )
            .unwrap();
            handles.push((sockets.add(sock), false, Vec::<u8>::new()));
        }

        // Emit all 3 SYNs in one tight burst before processing replies
        iface.poll(SmolInstant::now(), &mut dev, &mut sockets);

        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(6);
        while tokio::time::Instant::now() < deadline {
            while let Ok(pkt) = tun_out_rx.try_recv() {
                dev.rx_queue.push_back(pkt);
            }
            iface.poll(SmolInstant::now(), &mut dev, &mut sockets);

            let mut all_ok = true;
            for (h, sent, resp) in handles.iter_mut() {
                let s = sockets.get_mut::<tcp::Socket>(*h);
                if s.can_send() && !*sent {
                    s.send_slice(b"GET /api/Environment/Ping HTTP/1.1\r\nHost: assets-e.wds-stellarium.com\r\nConnection: close\r\n\r\n").unwrap();
                    *sent = true;
                }
                if s.can_recv() {
                    let mut tmp = [0u8; 4096];
                    if let Ok(n) = s.recv_slice(&mut tmp) {
                        resp.extend_from_slice(&tmp[..n]);
                    }
                }
                if !(String::from_utf8_lossy(resp).contains("HTTP/1.1 200 OK") && resp.contains(&b'}')) {
                    all_ok = false;
                }
            }
            if all_ok {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(2)).await;
        }

        for (i, (_, _, resp)) in handles.iter().enumerate() {
            let text = String::from_utf8_lossy(resp);
            assert!(
                text.contains("HTTP/1.1 200 OK"),
                "Socket #{i} failed in SYN burst, got: {text:?}"
            );
        }
    });

    engine.stop_vpn();
    engine.stop_server();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn auth_game_versions_game_hint_and_tutorial_order() {
    use sod_core::server::helpers::game_ops::user_data_array;

    let dir = temp_dir("auth_hint_tut");
    let mut cfg = AppConfig::default_with_data_dir(&dir);
    cfg.asset_sources.clear();
    cfg.http_port = 0;
    cfg.https_port = 0;
    cfg.realtime_port = 0;
    cfg.proxy_port = 0;
    cfg.lan_enabled = false;

    let engine = SodEngine::init_with_config(cfg).unwrap();
    let (_, https_p, _) = engine.start_server().unwrap();
    let db = engine.state.db.clone();
    let schema = Schema::get();

    engine.rt.block_on(async {
        let client = reqwest::Client::builder()
            .danger_accept_invalid_certs(true)
            .build()
            .unwrap();

        // 1. Authenticate with external login_token & GameVersions: 1=AppStore, 2=GooglePlay
        let auth1 = pack_mp(&to_wire_model(
            "AuthenticatePayload",
            &serde_json::json!({ "login_token": "ext-ios-tok", "game_version": 1 }),
            schema,
        ));
        let r1 = client
            .post(format!("https://127.0.0.1:{https_p}/api/Account/Authenticate"))
            .body(auth1)
            .send()
            .await
            .unwrap();
        assert_eq!(r1.status(), 200);
        let b1 = r1.bytes().await.unwrap();
        let mut c1 = Cursor::new(&b1[..]);
        let _ = rmpv::decode::read_value(&mut c1).unwrap();
        let ar1 = from_wire_model("AuthenticateResult", &rmpv::decode::read_value(&mut c1).unwrap(), schema);
        let tok1 = ar1.get("token").unwrap().as_str().unwrap().to_string();
        assert!(!tok1.is_empty());
        // Decode JWT payload to check pf/gv = AppStore
        let payload1_b64 = tok1.split('.').nth(1).unwrap();
        use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64URL, Engine as _};
        let claims1: serde_json::Value =
            serde_json::from_slice(&B64URL.decode(payload1_b64).unwrap()).unwrap();
        assert_eq!(claims1.get("pf").and_then(|v| v.as_str()), Some("AppStore"));
        let uid1: i64 = claims1.get("uid").unwrap().as_str().unwrap().parse().unwrap();

        let auth2 = pack_mp(&to_wire_model(
            "AuthenticatePayload",
            &serde_json::json!({ "login_token": "ext-android-tok", "game_version": 2 }),
            schema,
        ));
        let r2 = client
            .post(format!("https://127.0.0.1:{https_p}/api/Account/Authenticate"))
            .body(auth2)
            .send()
            .await
            .unwrap();
        let b2 = r2.bytes().await.unwrap();
        let mut c2 = Cursor::new(&b2[..]);
        let _ = rmpv::decode::read_value(&mut c2).unwrap();
        let ar2 = from_wire_model("AuthenticateResult", &rmpv::decode::read_value(&mut c2).unwrap(), schema);
        let tok2 = ar2.get("token").unwrap().as_str().unwrap().to_string();
        let payload2_b64 = tok2.split('.').nth(1).unwrap();
        let claims2: serde_json::Value =
            serde_json::from_slice(&B64URL.decode(payload2_b64).unwrap()).unwrap();
        assert_eq!(claims2.get("pf").and_then(|v| v.as_str()), Some("GooglePlay"));

        // 2. GameHint: insert a legacy corrupt row and call UpdateGameHintRead with categories [1, 13]
        db.upsert_user_object(
            uid1,
            "GameHint",
            999,
            &serde_json::json!({ "id": 999, "userId": uid1, "gameHintMasterId": 1 }),
        )
        .unwrap();

        let hint_body = pack_mp(&to_wire_model(
            "UpdateGameHintPayload",
            &serde_json::json!({ "categories": [1, 13] }),
            schema,
        ));
        let r_hint = client
            .post(format!("https://127.0.0.1:{https_p}/api/Player/UpdateGameHintRead"))
            .header("Authorization", format!("Bearer {tok1}"))
            .body(hint_body)
            .send()
            .await
            .unwrap();
        assert_eq!(r_hint.status(), 200);
        let hb = r_hint.bytes().await.unwrap();
        let mut ch = Cursor::new(&hb[..]);
        let _ = rmpv::decode::read_value(&mut ch).unwrap();
        let hr = from_wire_model("BooleanResult", &rmpv::decode::read_value(&mut ch).unwrap(), schema);
        assert_eq!(hr.get("is_success").and_then(|v| v.as_bool()), Some(true));

        let hint_rows = db.get_user_objects(uid1, "GameHint").unwrap();
        let cat13 = hint_rows
            .iter()
            .find(|r| r.get("id").and_then(|v| v.as_i64()) == Some(13))
            .expect("GameHint id=13 saved");
        assert_eq!(cat13.get("pageCategory").and_then(|v| v.as_i64()), Some(13));
        assert_eq!(cat13.get("hasAlreadyRead").and_then(|v| v.as_bool()), Some(true));

        // user_data_array must skip corrupt row id=999 (missing pageCategory) and keep 1 & 13
        let all_wire = user_data_array(&db, uid1).unwrap();
        let gh_union = *schema.unions.get("GameHint").unwrap();
        let gh_entries: Vec<_> = all_wire
            .iter()
            .filter_map(|v| v.as_array())
            .filter(|a| a.first().and_then(|x| x.as_i64()) == Some(gh_union))
            .collect();
        assert_eq!(gh_entries.len(), 2);
        for entry in &gh_entries {
            let fields = entry[1].as_array().unwrap();
            let id_val = fields[0].as_i64().unwrap();
            let cat_val = fields[1].as_i64().unwrap();
            let read_val = fields[2].as_bool().unwrap();
            assert!(id_val == 1 || id_val == 13);
            assert_eq!(cat_val, id_val);
            assert!(read_val);
        }

        // 3. UpdateTutorial monotonic order [0, 1, 2, 3, 4, 5, 6, 99]
        let mut u = db.get_user_object(uid1, "User", uid1).unwrap().unwrap();
        u.as_object_mut().unwrap().insert("tutorialStatus".to_string(), serde_json::json!(0));
        db.upsert_user_object(uid1, "User", uid1, &u).unwrap();

        let call_tut = |status_val: i64| {
            let client = client.clone();
            let tok1 = tok1.clone();
            async move {
                let body = pack_mp(&to_wire_model(
                    "UpdateTutorialPayload",
                    &serde_json::json!({ "tutorial_status": status_val }),
                    schema,
                ));
                let r = client
                    .post(format!("https://127.0.0.1:{https_p}/api/Player/UpdateTutorial"))
                    .header("Authorization", format!("Bearer {tok1}"))
                    .body(body)
                    .send()
                    .await
                    .unwrap();
                let b = r.bytes().await.unwrap();
                let mut cur = Cursor::new(&b[..]);
                let _ = rmpv::decode::read_value(&mut cur).unwrap();
                let res = from_wire_model("BooleanResult", &rmpv::decode::read_value(&mut cur).unwrap(), schema);
                res.get("is_success").and_then(|v| v.as_bool()).unwrap_or(false)
            }
        };

        assert!(call_tut(4).await);
        assert!(call_tut(99).await);
        assert!(!call_tut(4).await);
        let u_after = db.get_user_object(uid1, "User", uid1).unwrap().unwrap();
        assert_eq!(u_after.get("tutorialStatus").and_then(|v| v.as_i64()), Some(99));

        // 4. Verify SupportCompanyInformation & TimedConfirmationCode wire encoding
        let sup_bytes = client
            .get(format!("https://127.0.0.1:{https_p}/api/Circles/GetSupportAndTheaterLevelInformation"))
            .header("Authorization", format!("Bearer {tok1}"))
            .send()
            .await
            .unwrap()
            .bytes()
            .await
            .unwrap();
        let mut sup_cur = Cursor::new(&sup_bytes[..]);
        let _ = rmpv::decode::read_value(&mut sup_cur).unwrap();
        let sup_res = from_wire_model(
            "SupportCompanyInformation",
            &rmpv::decode::read_value(&mut sup_cur).unwrap(),
            schema,
        );
        assert_eq!(sup_res["sirius"]["level"], 1);
        assert_eq!(sup_res["eden"]["level"], 1);
        assert_eq!(sup_res["gingaza"]["level"], 1);
        assert_eq!(sup_res["denki"]["level"], 1);

        let cc_bytes = client
            .post(format!("https://127.0.0.1:{https_p}/api/Account/GetConfirmationCode"))
            .header("Authorization", format!("Bearer {tok1}"))
            .send()
            .await
            .unwrap()
            .bytes()
            .await
            .unwrap();
        let mut cc_cur = Cursor::new(&cc_bytes[..]);
        let _ = rmpv::decode::read_value(&mut cc_cur).unwrap();
        let cc_res = from_wire_model(
            "TimedConfirmationCode",
            &rmpv::decode::read_value(&mut cc_cur).unwrap(),
            schema,
        );
        assert!(!cc_res["confirmation_code"].as_str().unwrap().is_empty());
        assert_eq!(cc_res["remaining_seconds"], 300);
    });

    engine.stop_server();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn lazy_masterdata_store_and_streaming_pack() {
    use sod_core::assets::masterdata::MasterDataStore;
    use sod_core::db::Db;
    use sod_core::log_bus::LogBus;

    let dir = temp_dir("lazy_masterdata");
    let md_dir = dir.join("masterdata");
    std::fs::create_dir_all(&md_dir).unwrap();

    // Write 2 valid MasterData tables (MusicMaster and PlayerRankMaster) directly to disk
    std::fs::write(
        md_dir.join("MusicMaster.json"),
        serde_json::json!([{
            "id": 1001,
            "name": "Lazy Song",
            "description": "desc",
            "reward_rule_master_id": 1,
            "pronounce_name": "lazy",
            "lyric_writer": "a",
            "composer": "b",
            "arranger": "c",
            "unlock_text": "",
            "is_long_version": false,
            "released_at": "2024-01-01T00:00:00+00:00",
            "stamina_consumption": 10,
            "music_time_second": 120,
            "invisible": false,
            "sample_start_seconds": 0,
            "sample_end_seconds": 30,
            "delay_seconds": 0.0,
            "vocal_versions": [],
            "unlock_condition_type": 1,
            "unlock_condition_value": 0,
            "music_video_type": 0,
            "music_cover_type": 1,
            "story_event_master_id": 0,
            "story_master_id": 0,
            "event_master_id": 0
        }])
        .to_string(),
    )
    .unwrap();
    std::fs::write(
        md_dir.join("PlayerRankMaster.json"),
        serde_json::json!([
            { "id": 1, "experience": 0, "max_stamina": 200 },
            { "id": 2, "experience": 100, "max_stamina": 205 }
        ])
        .to_string(),
    )
    .unwrap();

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let db = Db::open(&dir.join("sirius.db")).unwrap();
    let store = MasterDataStore::new(&dir, LogBus::new());

    rt.block_on(async {
        let count = store.load_from_disk().await.unwrap();
        assert_eq!(count, 2);
        assert_eq!(store.table_count().await, 2);

        // On-demand get_table loads the requested table cleanly
        let music = store.get_table("MusicMaster").await;
        assert_eq!(music.len(), 1);
        assert_eq!(music[0].get("name").and_then(|v| v.as_str()), Some("Lazy Song"));

        // rebuild_with_overlays streams from disk into a valid MessagePack mastermemory.db
        assert!(store.rebuild_with_overlays(&db).await.unwrap());
        let blob = std::fs::read(store.blob_path()).unwrap();
        assert!(!blob.is_empty());
        let mut cur = Cursor::new(&blob[..]);
        let header = rmpv::decode::read_value(&mut cur).unwrap();
        let hdr_map = header.as_map().expect("mastermemory header map");
        let keys: Vec<_> = hdr_map
            .iter()
            .filter_map(|(k, _)| k.as_str())
            .collect();
        assert!(keys.contains(&"MusicMaster"));
        assert!(keys.contains(&"PlayerRankMaster"));
    });

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn live_start_and_finish_wire_schema() {
    let dir = temp_dir("live_start_finish");
    let mut cfg = AppConfig::default_with_data_dir(&dir);
    cfg.http_port = 0;
    cfg.https_port = 0;
    cfg.realtime_port = 0;
    cfg.proxy_port = 0;
    cfg.lan_enabled = false;
    cfg.asset_sources.clear();
    let engine = SodEngine::init_with_config(cfg).unwrap();
    let (http_p, _, _) = engine.start_server().unwrap();
    let base = format!("http://127.0.0.1:{http_p}");

    engine.rt.block_on(async {
        let client = reqwest::Client::new();
        let schema = Schema::get();

        // Provision account and authenticate
        let create_resp: serde_json::Value = client
            .post(format!("{base}/_sod/users"))
            .json(&serde_json::json!({ "name": "LiveTester" }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let uid = create_resp["user"]["user_id"].as_i64().unwrap();
        let acct = engine.state.db.get_account_by_id(uid).unwrap().unwrap();

        let auth_payload = to_wire_model(
            "AuthenticatePayload",
            &serde_json::json!({ "login_token": acct.api_token.unwrap() }),
            schema,
        );
        let auth_bytes = client
            .post(format!("{base}/api/Account/Authenticate"))
            .header("Content-Type", "application/vnd.msgpack")
            .body(pack_mp(&auth_payload))
            .send()
            .await
            .unwrap()
            .bytes()
            .await
            .unwrap();
        let mut cur = Cursor::new(&auth_bytes[..]);
        let _ = rmpv::decode::read_value(&mut cur).unwrap();
        let auth_res = from_wire_model("AuthenticateResult", &rmpv::decode::read_value(&mut cur).unwrap(), schema);
        let tok = auth_res["token"].as_str().unwrap().to_string();

        // Call POST /api/Lives/Start with StartLivePayload
        let start_payload = to_wire_model(
            "StartLivePayload",
            &serde_json::json!({
                "party_id": 65591949,
                "live_master_id": 6005,
                "use_stamina": false,
                "stamina_consumption_ratio": 1,
                "live_setting_master_id": 1,
                "is_auto_play": false
            }),
            schema,
        );
        let start_bytes = client
            .post(format!("{base}/api/Lives/Start"))
            .header("Authorization", format!("Bearer {tok}"))
            .header("Content-Type", "application/x-msgpack")
            .body(pack_mp(&start_payload))
            .send()
            .await
            .unwrap()
            .bytes()
            .await
            .unwrap();
        let mut s_cur = Cursor::new(&start_bytes[..]);
        let _faults = rmpv::decode::read_value(&mut s_cur).unwrap();
        let live_unit_mp = rmpv::decode::read_value(&mut s_cur).unwrap();

        // Verify Dictionary<int, Actor> uses integer keys on the wire
        let top_arr = live_unit_mp.as_array().expect("LiveUnit wire array");
        let actors_map = top_arr[0].as_map().expect("actors Dictionary map");
        assert_eq!(actors_map.len(), 5, "expected 5 party actors in LiveUnit");
        assert!(actors_map.iter().all(|(k, v)| k.as_i64().is_some() && v.as_array().is_some()));
        let time_events_map = top_arr[1].as_map().expect("time_events Dictionary map");
        assert!(time_events_map.is_empty());

        let decoded_unit = from_wire_model("LiveUnit", &live_unit_mp, schema);
        assert!(decoded_unit["u_active_live_id"].as_i64().unwrap() > 0);
        assert!(decoded_unit["total_status"].as_i64().unwrap() >= 3000);
        assert_eq!(decoded_unit["actors"].as_object().unwrap().len(), 5);
        assert!((decoded_unit["base_score_difficulty_auto_coefficient"].as_f64().unwrap() - 0.95).abs() < 1e-6);

        // Verify POST /api/ReceivedRequest returns valid common response
        let req_resp = client
            .post(format!("{base}/api/ReceivedRequest"))
            .header("Authorization", format!("Bearer {tok}"))
            .send()
            .await
            .unwrap();
        assert_eq!(req_resp.status(), 200);

        // Verify POST /api/Lives/FinishAndValidate returns full FinishLiveResult schema
        let mut base_blocks = Vec::new();
        let mut running_hash = 0i64;
        for i in 1..=3i64 {
            let b_score = 1000i64;
            let b_life = 1000i64;
            let b_timing = 6i64; // PERFECT_STAR
            running_hash += b_score + b_life + i + b_timing + i;
            base_blocks.push(serde_json::json!({
                "score": b_score,
                "life": b_life,
                "note_id": i,
                "timing_type": b_timing,
                "combo": i,
                "hash": running_hash
            }));
        }
        let finish_payload = to_wire_model(
            "FinishLivePayload",
            &serde_json::json!({
                "score": 0,
                "max_combo": 0,
                "is_cleared": false,
                "base_score_blocks": base_blocks,
                "sense_score_blocks": [],
                "star_act_score_blocks": [],
                "multi_live_additional_score_blocks": []
            }),
            schema,
        );
        let finish_bytes = client
            .post(format!("{base}/api/Lives/FinishAndValidate"))
            .header("Authorization", format!("Bearer {tok}"))
            .header("Content-Type", "application/x-msgpack")
            .body(pack_mp(&finish_payload))
            .send()
            .await
            .unwrap()
            .bytes()
            .await
            .unwrap();
        let mut f_cur = Cursor::new(&finish_bytes[..]);
        let finish_faults = rmpv::decode::read_value(&mut f_cur).unwrap();
        assert_eq!(finish_faults.as_array().unwrap().len(), 0, "expected no faults on FinishAndValidate");
        let finish_res_mp = rmpv::decode::read_value(&mut f_cur).unwrap();
        let finish_res = from_wire_model("FinishLiveResult", &finish_res_mp, schema);

        assert_eq!(finish_res["clear_lamp"], 6);
        assert_eq!(finish_res["rate_grade"], 9);
        assert_eq!(finish_res["is_high_score"], true);
        let rate_res = finish_res["rate_result"].as_object().expect("rate_result object");
        assert!((rate_res["achievement_rate_result"]["this_time"].as_f64().unwrap() - 101.0).abs() < 1e-4);
        assert!(rate_res["live_rate_result"].is_object());
        assert!(rate_res["total_rate_before"].is_number());
        assert!(rate_res["total_rate_after"].is_number());

        let rank_res = finish_res["player_rank_point_result"].as_object().expect("player_rank_point_result object");
        assert!(rank_res["rank_before"].as_i64().unwrap() >= 1);
        assert!(rank_res["rank_after"].as_i64().unwrap() >= 1);
        assert!(rank_res["rank_point_acquired"].as_i64().unwrap() > 0);
        assert!(rank_res["stamina_before"].as_i64().unwrap() > 0);

        for arr_key in [
            "league_rewards",
            "audition_rewards",
            "story_event_rewards",
            "live_drop_things",
            "accessory_auto_sell_convert_things",
        ] {
            assert!(finish_res[arr_key].is_array(), "expected array for {arr_key}");
        }

        let live_rows = engine.state.db.get_user_objects(uid, "Live").unwrap();
        let live_row = live_rows
            .iter()
            .find(|r| r["liveMasterId"] == 6005)
            .expect("persisted Live row for 6005");
        assert_eq!(live_row["timesCompleted"], 1);
        assert_eq!(live_row["clearLamp"], 6);
        assert!((live_row["achievementRate"].as_f64().unwrap() - 101.0).abs() < 1e-3);
    });

    engine.stop_server();
    let _ = std::fs::remove_dir_all(&dir);
}
#[test]
fn pipelined_sync_and_prebuilt_github_source() {
    use sod_core::assets::indexer::{sync_all_sources_pipelined, PrebuildPipeline};
    use sod_core::config::AssetSourceConfig;

    let dir = temp_dir("prebuilt_pipelined");
    let local_dir = dir.join("local_zips");
    std::fs::create_dir_all(&local_dir).unwrap();
    let cat_json = br#"{"m_LocatorId":"custom_local"}"#;
    std::fs::write(
        local_dir.join("2d-assets-android.zip"),
        build_test_zip(&[("catalog.json", cat_json)]),
    )
    .unwrap();

    let mut cfg = AppConfig::default_with_data_dir(&dir);
    cfg.http_port = 0;
    cfg.https_port = 0;
    cfg.realtime_port = 0;
    cfg.proxy_port = 0;
    cfg.lan_enabled = false;
    cfg.asset_sources.clear();
    let engine = SodEngine::init_with_config(cfg).unwrap();

    let sources = vec![
        AssetSourceConfig::GitHubRelease {
            id: "gh".into(),
            name: "asset-of-dreams".into(),
            repo: "Ryota537/asset-of-dreams".into(),
            tag: "1.96.0-7".into(),
            mirror_prefix: String::new(),
            token: String::new(),
            platforms: vec!["android".into()],
            enabled: true,
        },
        AssetSourceConfig::LocalZipDir {
            id: "loc".into(),
            name: "LocalOverride".into(),
            path: local_dir.to_string_lossy().to_string(),
            enabled: true,
        },
    ];

    engine.rt.block_on(async {
        let pb = PrebuildPipeline {
            catalog: engine.state.catalog.clone(),
            masterdata: engine.state.masterdata.clone(),
            streamer: engine.state.streamer.clone(),
            platforms: vec!["android".into()],
        };
        let total = sync_all_sources_pipelined(
            engine.state.db.clone(),
            sources,
            String::new(),
            engine.state.sync_progress.clone(),
            engine.state.logs.clone(),
            Some(pb),
        )
        .await
        .unwrap();

        // Prebuilt GitHub Android+shared (~40k+ entries) + local mock ZIP (1 entry)
        assert!(total > 35_000, "expected >35k indexed entries, got {total}");
        let cached = engine.state.catalog.cached_catalogs();
        assert!(cached.contains(&"2d-assets/android".to_string()));
        assert!(cached.contains(&"3d-assets/android".to_string()));
        assert!(cached.contains(&"cri-assets/android".to_string()));

        // Local override won 2d-assets/android/catalog.json and was serialized concurrently during pipeline
        let (br, _) = engine
            .state
            .catalog
            .catalog_br("2d-assets", "android")
            .await
            .unwrap()
            .unwrap();
        let mut dec = Vec::new();
        std::io::Read::read_to_end(&mut brotli::Decompressor::new(&br[..], 4096), &mut dec).unwrap();
        assert_eq!(dec, cat_json);
    });

    engine.stop_server();
    let _ = std::fs::remove_dir_all(&dir);
}
#[test]
fn local_unpacked_assets_dir_serves_and_blocks_traversal() {
    let dir = temp_dir("local_unpacked");
    let local_assets = dir.join("unpacked_assets");
    std::fs::create_dir_all(local_assets.join("Notations/999")).unwrap();
    std::fs::create_dir_all(local_assets.join("2d-assets/android/testgroup")).unwrap();
    std::fs::create_dir_all(local_assets.join("2d-assets/ios")).unwrap();
    std::fs::create_dir_all(local_assets.join("cri-assets/android/segroup")).unwrap();
    std::fs::write(local_assets.join("Notations/999/5.enc"), b"chart-bytes-999").unwrap();
    let sample_catalog_json = br#"{"m_LocatorId":"AddressablesMainContentCatalog"}"#;
    std::fs::write(
        local_assets.join("2d-assets/ios/catalog.json"),
        sample_catalog_json,
    )
    .unwrap();
    std::fs::write(
        local_assets.join("2d-assets/android/testgroup/sample.bundle"),
        b"bundle-bytes",
    )
    .unwrap();
    std::fs::write(
        local_assets.join("cri-assets/android/segroup/voice.bundle"),
        b"cri-voice-bytes",
    )
    .unwrap();
    std::fs::write(dir.join("secret.txt"), b"do-not-leak").unwrap();

    let mut cfg = AppConfig::default_with_data_dir(&dir);
    cfg.http_port = 0;
    cfg.https_port = 0;
    cfg.realtime_port = 0;
    cfg.proxy_port = 0;
    cfg.lan_enabled = false;
    cfg.asset_sources.clear();
    cfg.disable_zip_streaming = true;
    cfg.local_assets_dir = local_assets.to_string_lossy().to_string();

    let engine = SodEngine::init_with_config(cfg).unwrap();
    let (http_p, _, _) = engine.start_server().unwrap();
    let base = format!("http://127.0.0.1:{http_p}");

    engine.rt.block_on(async {
        let client = reqwest::Client::new();
        let r1 = client
            .get(format!("{base}/production/Notations/999/5.enc"))
            .send()
            .await
            .unwrap();
        assert_eq!(r1.status(), 200);
        assert!(r1.headers().contains_key("content-md5"));
        assert_eq!(r1.bytes().await.unwrap().as_ref(), b"chart-bytes-999");

        let r2 = client
            .get(format!(
                "{base}/production/2d-assets/Android/1.96.0/testgroup/sample.bundle"
            ))
            .send()
            .await
            .unwrap();
        assert_eq!(r2.status(), 200);
        assert_eq!(r2.bytes().await.unwrap().as_ref(), b"bundle-bytes");

        // Cross-kind probe (requested under 2d-assets, stored under cri-assets)
        let r2b = client
            .get(format!(
                "{base}/production/2d-assets/Android/1.96.0/segroup/voice.bundle"
            ))
            .send()
            .await
            .unwrap();
        assert_eq!(r2b.status(), 200);
        assert_eq!(r2b.bytes().await.unwrap().as_ref(), b"cri-voice-bytes");

        // Unpacked catalog.json must serve versioned .hash and .json.br even with disable_zip_streaming = true
        let r_cat_hash = client
            .get(format!(
                "{base}/production/2d-assets/iOS/1.96.0/catalog_1.96.0.hash"
            ))
            .send()
            .await
            .unwrap();
        assert_eq!(r_cat_hash.status(), 200);
        let hash_text = r_cat_hash.text().await.unwrap();
        assert_eq!(hash_text.len(), 32);
        assert!(hash_text.chars().all(|c| c.is_ascii_hexdigit()));

        let r_cat_br = client
            .get(format!(
                "{base}/production/2d-assets/iOS/1.96.0/catalog_1.96.0.json.br"
            ))
            .send()
            .await
            .unwrap();
        assert_eq!(r_cat_br.status(), 200);
        let br_bytes = r_cat_br.bytes().await.unwrap();
        let mut decompressed = Vec::new();
        brotli::BrotliDecompress(&mut &br_bytes[..], &mut decompressed).unwrap();
        assert_eq!(decompressed.as_slice(), sample_catalog_json);

        // Send raw HTTP/1.1 requests so client URL normalization doesn't strip `..` before reaching the server
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        for raw_path in [
            "/production/static-assets/../../secret.txt",
            "/production/static-assets/%2e%2e/%2e%2e/secret.txt",
            "/production/Notations/%2e%2e/secret.txt",
        ] {
            let mut s = tokio::net::TcpStream::connect(("127.0.0.1", http_p))
                .await
                .unwrap();
            let req = format!("GET {raw_path} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n");
            s.write_all(req.as_bytes()).await.unwrap();
            let mut buf = Vec::new();
            s.read_to_end(&mut buf).await.unwrap();
            let head = String::from_utf8_lossy(&buf);
            assert!(
                head.starts_with("HTTP/1.1 404") || head.starts_with("HTTP/1.1 400"),
                "expected 404/400 for {raw_path}, got: {}",
                head.lines().next().unwrap_or("")
            );
            assert!(!head.contains("do-not-leak"));
        }

        // Normalized /secret.txt hits SPA fallback rather than reading dir/secret.txt
        let r3c = client
            .get(format!("{base}/production/static-assets/../../secret.txt"))
            .send()
            .await
            .unwrap();
        let body3c = r3c.bytes().await.unwrap();
        assert_ne!(body3c.as_ref(), b"do-not-leak");
    });

    engine.stop_server();
    let _ = std::fs::remove_dir_all(&dir);
}
// =====================================================================
// Wave 3 Comprehensive Verification: M1-M5, Remote Forward, Unpacked Storage & MySQL DDL
// =====================================================================

async fn decode_common_resp(resp: reqwest::Response) -> (u16, Vec<MpValue>, MpValue, Vec<MpValue>) {
    let status = resp.status().as_u16();
    let bytes = resp.bytes().await.unwrap();
    let mut cur = Cursor::new(&bytes[..]);
    let faults = rmpv::decode::read_value(&mut cur)
        .ok()
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default();
    let result = rmpv::decode::read_value(&mut cur).unwrap_or(MpValue::Nil);
    let present = rmpv::decode::read_value(&mut cur)
        .ok()
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default();
    (status, faults, result, present)
}

async fn call_mp_post(
    client: &reqwest::Client,
    base: &str,
    path: &str,
    token: Option<&str>,
    model_name: Option<&str>,
    payload: serde_json::Value,
) -> (u16, Vec<MpValue>, MpValue, Vec<MpValue>) {
    let mut req = client.post(format!("{base}{path}"));
    if let Some(tok) = token {
        req = req.header("Authorization", format!("Bearer {tok}"));
    }
    if let Some(m) = model_name {
        let wire = to_wire_model(m, &payload, Schema::get());
        req = req
            .header("Content-Type", "application/x-msgpack")
            .body(pack_mp(&wire));
    }
    let resp = req.send().await.unwrap();
    decode_common_resp(resp).await
}

async fn create_and_auth_game_user(
    client: &reqwest::Client,
    base: &str,
    _admin_tok: Option<&str>,
    name: &str,
) -> (i64, String, String) {
    let schema = Schema::get();
    let (st_reg, faults_reg, reg_mp, _) = call_mp_post(
        client,
        base,
        "/api/Account/Register",
        None,
        Some("RegisterPayload"),
        serde_json::json!({ "name": name }),
    )
    .await;
    assert_eq!(st_reg, 200);
    assert!(faults_reg.is_empty());
    let reg_res = from_wire_model("AccountRegistResult", &reg_mp, schema);
    let login_token = reg_res["token"].as_str().unwrap().to_string();
    assert!(!login_token.is_empty());

    let (st, faults, auth_mp, _) = call_mp_post(
        client,
        base,
        "/api/Account/Authenticate",
        None,
        Some("AuthenticatePayload"),
        serde_json::json!({ "login_token": login_token }),
    )
    .await;
    assert_eq!(st, 200);
    assert!(faults.is_empty());
    let auth_res = from_wire_model("AuthenticateResult", &auth_mp, schema);
    let jwt = auth_res["token"].as_str().unwrap().to_string();
    assert!(!jwt.is_empty());

    let code_resp = client
        .post(format!("{base}/api/Account/GetConfirmationCode"))
        .header("Authorization", format!("Bearer {jwt}"))
        .send()
        .await
        .unwrap();
    let (_, _, code_mp, _) = decode_common_resp(code_resp).await;
    let code_res = from_wire_model("TimedConfirmationCode", &code_mp, schema);
    let hash_uid = code_res["confirmation_code"].as_str().unwrap().to_string();
    let uid = sod_core::server::helpers::user_hash::unhash_id(&hash_uid).unwrap();
    (uid, jwt, hash_uid)
}

async fn register_web_portal_user(
    client: &reqwest::Client,
    base: &str,
    username: &str,
    password: &str,
) -> (i64, String) {
    let r: serde_json::Value = client
        .post(format!("{base}/_player/auth/register"))
        .json(&serde_json::json!({
            "username": username,
            "password": password,
            "display_name": username
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(r["ok"], true, "web register {username}: {r}");
    (
        r["web_user"]["web_user_id"].as_i64().unwrap(),
        r["token"].as_str().unwrap().to_string(),
    )
}

fn seed_m1_masterdata(data_dir: &std::path::Path) {
    let md = data_dir.join("masterdata");
    std::fs::create_dir_all(&md).unwrap();

    std::fs::write(
        md.join("CharacterMaster.json"),
        serde_json::to_string(&serde_json::json!([
            { "id": 110010, "name": "Kokona", "rarity": 2, "character_base_master_id": 1 },
            { "id": 110020, "name": "Shizuka", "rarity": 3, "character_base_master_id": 2 },
            { "id": 110030, "name": "Yae", "rarity": 4, "character_base_master_id": 3 },
            { "id": 110040, "name": "Kathrina", "rarity": 4, "character_base_master_id": 4 }
        ]))
        .unwrap(),
    )
    .unwrap();

    std::fs::write(
        md.join("CharacterPieceMaster.json"),
        serde_json::to_string(&serde_json::json!([
            { "id": 1, "character_master_id": 110010, "item_master_id": 120001 },
            { "id": 2, "character_master_id": 110020, "item_master_id": 120002 },
            { "id": 3, "character_master_id": 110030, "item_master_id": 120003 },
            { "id": 4, "character_master_id": 110040, "item_master_id": 120004 }
        ]))
        .unwrap(),
    )
    .unwrap();

    std::fs::write(
        md.join("PosterMaster.json"),
        serde_json::to_string(&serde_json::json!([
            { "id": 210010, "name": "Poster R", "rarity": 1 },
            { "id": 210020, "name": "Poster SR", "rarity": 2 },
            { "id": 210030, "name": "Poster SSR", "rarity": 3 }
        ]))
        .unwrap(),
    )
    .unwrap();

    let things = serde_json::json!([
        { "id": 1, "thing_type": 2, "thing_id": 110010, "thing_quantity": 1, "pickup_order": 0 },
        { "id": 2, "thing_type": 2, "thing_id": 110020, "thing_quantity": 1, "pickup_order": 0 },
        { "id": 3, "thing_type": 2, "thing_id": 110030, "thing_quantity": 1, "pickup_order": 1 },
        { "id": 4, "thing_type": 2, "thing_id": 110040, "thing_quantity": 1, "pickup_order": 0 }
    ]);
    std::fs::write(
        md.join("GachaMaster.json"),
        serde_json::to_string(&serde_json::json!([
            {
                "id": 1,
                "name": "Sirius Launch Gacha",
                "card_type": 1,
                "start_date": "2023-01-01T00:00:00+00:00",
                "end_date": "2100-01-01T00:00:00+00:00",
                "order": 1,
                "gacha_details": [
                    { "id": 101, "prize_count": 10, "fixed_prize_count": 1, "free_jewel_amount": 3000, "overall_roll_limit": 0 },
                    { "id": 102, "prize_count": 1, "fixed_prize_count": 0, "free_jewel_amount": 50, "daily_roll_limit": 1 }
                ],
                "things": things
            },
            {
                "id": 2,
                "name": "ReRoll Welcome Gacha",
                "card_type": 1,
                "start_date": "2023-01-01T00:00:00+00:00",
                "end_date": "2100-01-01T00:00:00+00:00",
                "order": 2,
                "gacha_details": [
                    { "id": 201, "prize_count": 10, "fixed_prize_count": 1, "is_free": true }
                ],
                "things": things
            },
            {
                "id": 99,
                "name": "Expired Movie Gacha",
                "card_type": 1,
                "has_movie": true,
                "start_date": "2023-01-01T00:00:00+00:00",
                "end_date": "2023-07-31T17:00:00+00:00",
                "order": 3,
                "gacha_details": [
                    { "id": 9901, "prize_count": 10, "fixed_prize_count": 1, "free_jewel_amount": 3000 }
                ],
                "things": things
            }
        ]))
        .unwrap(),
    )
    .unwrap();

    let market_slots: Vec<serde_json::Value> = (1..=6)
        .map(|i| {
            serde_json::json!({
                "id": i,
                "required_thing_type": 12,
                "required_thing_id": 0,
                "required_thing_quantity": 100,
                "thing_type": 1,
                "thing_id": 10001,
                "thing_quantity": 5
            })
        })
        .collect();
    std::fs::write(
        md.join("MarketFrameThingMaster.json"),
        serde_json::to_string(&market_slots).unwrap(),
    )
    .unwrap();

    std::fs::write(
        md.join("ExchangeShopThingMaster.json"),
        serde_json::to_string(&serde_json::json!([
            {
                "id": 501,
                "required_item_master_id": 130001,
                "required_quantity": 1,
                "thing_type": 1,
                "thing_id": 10002,
                "thing_quantity": 3
            }
        ]))
        .unwrap(),
    )
    .unwrap();

    std::fs::write(
        md.join("PermanentMarketThingMaster.json"),
        serde_json::to_string(&serde_json::json!([
            {
                "id": 601,
                "required_thing_type": 12,
                "required_thing_id": 0,
                "required_thing_quantity": 200,
                "thing_type": 1,
                "thing_id": 10003,
                "thing_quantity": 2
            }
        ]))
        .unwrap(),
    )
    .unwrap();

    std::fs::write(
        md.join("MissionMaster.json"),
        serde_json::to_string(&serde_json::json!([
            {
                "id": 701,
                "mission_category": 1,
                "stages": [
                    {
                        "id": 7011,
                        "rewards": [{ "thing_type": 13, "thing_id": 0, "thing_quantity": 150 }]
                    }
                ]
            }
        ]))
        .unwrap(),
    )
    .unwrap();

    std::fs::write(
        md.join("CharacterMissionMaster.json"),
        serde_json::to_string(&serde_json::json!([
            { "id": 801, "stages": [{ "id": 8011 }] }
        ]))
        .unwrap(),
    )
    .unwrap();

    std::fs::write(
        md.join("MusicMaster.json"),
        serde_json::to_string(&serde_json::json!([
            { "id": 1, "title": "Original Song", "composer": "Sirius" }
        ]))
        .unwrap(),
    )
    .unwrap();

    std::fs::write(
        md.join("LiveMaster.json"),
        serde_json::to_string(&serde_json::json!([
            { "id": 10001, "music_master_id": 1, "difficulty": 4, "level": 26 },
            { "id": 10002, "music_master_id": 1, "difficulty": 3, "level": 20 }
        ]))
        .unwrap(),
    )
    .unwrap();
}

#[test]
fn m1_announcements_login_bonus_cdkey_gacha_market_missions() {
    let dir = temp_dir("m1_core");
    seed_m1_masterdata(&dir);

    let mut cfg = AppConfig::default_with_data_dir(&dir);
    cfg.http_port = 0;
    cfg.https_port = 0;
    cfg.realtime_port = 0;
    cfg.proxy_port = 0;
    cfg.lan_enabled = false;
    cfg.asset_sources.clear();

    let engine = SodEngine::init_with_config(cfg).unwrap();
    let (http_p, _, _) = engine.start_server().unwrap();
    let base = format!("http://127.0.0.1:{http_p}");

    engine.rt.block_on(async {
        let client = reqwest::Client::new();
        let schema = Schema::get();

        let (uid1, jwt1, hash1) = create_and_auth_game_user(&client, &base, None, "M1Player1").await;
        let (_uid2, jwt2, hash2) = create_and_auth_game_user(&client, &base, None, "M1Player2").await;

        // Bind both to Web users for CDKey redemption tests
        let (_, _, _, _) = call_mp_post(
            &client,
            &base,
            "/api/Account/RegisterTakeOverPassword",
            Some(&jwt1),
            Some("RegisterTakeOverPasswordPayload"),
            serde_json::json!({ "password": "pw1" }),
        )
        .await;
        let (_, _, _, _) = call_mp_post(
            &client,
            &base,
            "/api/Account/RegisterTakeOverPassword",
            Some(&jwt2),
            Some("RegisterTakeOverPasswordPayload"),
            serde_json::json!({ "password": "pw2" }),
        )
        .await;
        let (wid1, web_jwt1) = register_web_portal_user(&client, &base, "m1web1", "pass1234").await;
        engine.state.db.set_web_user_role(wid1, "admin").unwrap();
        let (_, web_jwt2) = register_web_portal_user(&client, &base, "m1web2", "pass1234").await;
        let b1 = client
            .post(format!("{base}/_player/bindings/link"))
            .header("Authorization", format!("Bearer {web_jwt1}"))
            .json(&serde_json::json!({ "linkage_code": hash1, "password": "pw1" }))
            .send()
            .await
            .unwrap();
        assert_eq!(b1.status(), 200);
        let b2 = client
            .post(format!("{base}/_player/bindings/link"))
            .header("Authorization", format!("Bearer {web_jwt2}"))
            .json(&serde_json::json!({ "linkage_code": hash2, "password": "pw2" }))
            .send()
            .await
            .unwrap();
        assert_eq!(b2.status(), 200);

        // 1. Announcements CRUD + GetNotificationsAsync + detail + read time
        let ann_create: serde_json::Value = client
            .post(format!("{base}/_sod/announcements"))
            .header("Authorization", format!("Bearer {web_jwt1}"))
            .json(&serde_json::json!({
                "title": "Sirius Launch Notice",
                "body": "Welcome to Sirius!",
                "notification_tab_category": 1,
                "notification_category": 2,
                "is_confirmation": true,
                "sort_order": 1,
                "enabled": true
            }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(ann_create["ok"], true);
        let ann_id = ann_create["id"].as_i64().unwrap();

        let ann_list: serde_json::Value = client
            .get(format!("{base}/_sod/announcements"))
            .header("Authorization", format!("Bearer {web_jwt1}"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert!(ann_list["announcements"]
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a["id"] == ann_id));

        let (_, _, notifs_mp, _) = call_mp_post(
            &client,
            &base,
            "/api/Home/GetNotificationsAsync",
            Some(&jwt1),
            None,
            serde_json::json!({}),
        )
        .await;
        let notifs_arr = notifs_mp.as_array().unwrap();
        assert_eq!(notifs_arr.len(), 1);
        let notif_decoded = from_wire_model("NotificationResult", &notifs_arr[0], schema);
        assert_eq!(notif_decoded["id_"], ann_id);
        assert_eq!(notif_decoded["title"], "Sirius Launch Notice");

        let (_, _, detail_mp, _) = call_mp_post(
            &client,
            &base,
            &format!("/api/Home/GetNotificationsAsync/{ann_id}"),
            Some(&jwt1),
            None,
            serde_json::json!({}),
        )
        .await;
        let detail_decoded = from_wire_model("NotificationContentResult", &detail_mp, schema);
        assert_eq!(detail_decoded["id_"], ann_id);
        let detail_body_arr: Vec<serde_json::Value> =
            serde_json::from_str(detail_decoded["body"].as_str().unwrap()).unwrap();
        assert_eq!(detail_body_arr[0]["Element"], 4);
        assert_eq!(detail_body_arr[0]["Data"], "Welcome to Sirius!");

        let (_, _, read_mp, _) = call_mp_post(
            &client,
            &base,
            "/api/Home/UpdateNotificationReadTime",
            Some(&jwt1),
            Some("ReadNotificationPayload"),
            serde_json::json!({ "tab_category": 1, "read_at": "2026-12-11T00:00:00Z" }),
        )
        .await;
        assert_eq!(
            from_wire_model("BooleanResult", &read_mp, schema)["is_success"],
            true
        );

        let del_ann = client
            .delete(format!("{base}/_sod/announcements/{ann_id}"))
            .header("Authorization", format!("Bearer {web_jwt1}"))
            .send()
            .await
            .unwrap();
        assert_eq!(del_ann.status(), 200);
        let (_, _, notifs_after, _) = call_mp_post(
            &client,
            &base,
            "/api/Home/GetNotificationsAsync",
            Some(&jwt1),
            None,
            serde_json::json!({}),
        )
        .await;
        assert!(notifs_after.as_array().unwrap().is_empty());

        // 2. LoginBonus (JST 05:00 reset, first claim grants, second same-day call is empty)
        let lb_create: serde_json::Value = client
            .post(format!("{base}/_sod/login-bonuses"))
            .header("Authorization", format!("Bearer {web_jwt1}"))
            .json(&serde_json::json!({
                "title": "Launch Bonus",
                "total_days": 7,
                "send_to_inbox": false,
                "enabled": true,
                "details": [
                    { "login_count": 1, "thing_type": 13, "thing_id": 0, "thing_quantity": 500 }
                ]
            }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(lb_create["ok"], true);

        let before_jewels = engine
            .state
            .db
            .get_user_object(uid1, "Currency", uid1)
            .unwrap()
            .unwrap()["freeJewel"]
            .as_i64()
            .unwrap();

        let (_, _, lb_mp, _) = call_mp_post(
            &client,
            &base,
            "/api/Home/CheckReceiveLoginBonus",
            Some(&jwt1),
            None,
            serde_json::json!({}),
        )
        .await;
        let lb_arr = lb_mp.as_array().unwrap();
        assert_eq!(lb_arr.len(), 1);
        let lb_res = from_wire_model("LoginBonusResult", &lb_arr[0], schema);
        assert_eq!(lb_res["current_login_count"], 1);
        let after_lb_jewels = engine
            .state
            .db
            .get_user_object(uid1, "Currency", uid1)
            .unwrap()
            .unwrap()["freeJewel"]
            .as_i64()
            .unwrap();
        assert_eq!(after_lb_jewels, before_jewels + 500);

        let (_, _, lb_mp2, _) = call_mp_post(
            &client,
            &base,
            "/api/Home/CheckReceiveLoginBonus",
            Some(&jwt1),
            None,
            serde_json::json!({}),
        )
        .await;
        assert!(lb_mp2.as_array().unwrap().is_empty());

        // 3. CDKey redeem: success, dedup, max_uses, expiry
        client
            .post(format!("{base}/_sod/cdkeys"))
            .header("Authorization", format!("Bearer {web_jwt1}"))
            .json(&serde_json::json!({
                "code": "SOD-LIMIT1",
                "title": "Limit 1 Key",
                "max_uses": 1,
                "per_user_limit": 1,
                "rewards": [{ "thing_type": 13, "thing_id": 0, "thing_quantity": 250 }],
                "enabled": true
            }))
            .send()
            .await
            .unwrap();
        client
            .post(format!("{base}/_sod/cdkeys"))
            .header("Authorization", format!("Bearer {web_jwt1}"))
            .json(&serde_json::json!({
                "code": "SOD-EXPIRED",
                "title": "Expired Key",
                "max_uses": 10,
                "expires_at": 1_000_000i64,
                "rewards": [{ "thing_type": 13, "thing_id": 0, "thing_quantity": 100 }],
                "enabled": true
            }))
            .send()
            .await
            .unwrap();

        let cd1 = client
            .post(format!("{base}/_player/me/cdkey/redeem"))
            .header("Authorization", format!("Bearer {web_jwt1}"))
            .json(&serde_json::json!({ "code": "SOD-LIMIT1" }))
            .send()
            .await
            .unwrap();
        assert_eq!(cd1.status(), 200);
        let after_cd_jewels = engine
            .state
            .db
            .get_user_object(uid1, "Currency", uid1)
            .unwrap()
            .unwrap()["freeJewel"]
            .as_i64()
            .unwrap();
        assert_eq!(after_cd_jewels, after_lb_jewels + 250);

        // Dedup by same user
        let cd1_dup = client
            .post(format!("{base}/_player/me/cdkey/redeem"))
            .header("Authorization", format!("Bearer {web_jwt1}"))
            .json(&serde_json::json!({ "code": "SOD-LIMIT1" }))
            .send()
            .await
            .unwrap();
        assert_eq!(cd1_dup.status(), 400);

        // Max uses reached for second user
        let cd2_max = client
            .post(format!("{base}/_player/me/cdkey/redeem"))
            .header("Authorization", format!("Bearer {web_jwt2}"))
            .json(&serde_json::json!({ "code": "SOD-LIMIT1" }))
            .send()
            .await
            .unwrap();
        assert_eq!(cd2_max.status(), 400);

        // Expired key
        let cd_exp = client
            .post(format!("{base}/_player/me/cdkey/redeem"))
            .header("Authorization", format!("Bearer {web_jwt1}"))
            .json(&serde_json::json!({ "code": "SOD-EXPIRED" }))
            .send()
            .await
            .unwrap();
        assert_eq!(cd_exp.status(), 400);

        // 4. Gacha: SetSelectedThings, Roll + duplicate-to-piece, ReRoll, Histories, Lineup
        client
            .patch(format!("{base}/_sod/users/{uid1}"))
            .header("Authorization", format!("Bearer {web_jwt1}"))
            .json(&serde_json::json!({ "free_jewel": 50_000, "coin": 100_000 }))
            .send()
            .await
            .unwrap();

        // Pre-own all 4 pool characters so every roll deterministically triggers duplicate-to-piece
        for cid in [110010i64, 110020, 110030, 110040] {
            engine
                .state
                .db
                .upsert_user_object(
                    uid1,
                    "Character",
                    cid,
                    &serde_json::json!({ "id": cid, "characterMasterId": cid, "level": 1 }),
                )
                .unwrap();
        }

        let (_, _, sel_mp, _) = call_mp_post(
            &client,
            &base,
            "/api/Gachas/1/SetSelectedThings",
            Some(&jwt1),
            Some("SetSelectedThingsPayload"),
            serde_json::json!({ "gacha_thing_ids": [110030] }),
        )
        .await;
        let sel_res = from_wire_model("GachaSelectedThingsResult", &sel_mp, schema);
        assert_eq!(sel_res["selected_gacha_thing_ids"], serde_json::json!([110030]));

        let g_get = client
            .get(format!("{base}/api/Gachas/1/SelectedThings"))
            .header("Authorization", format!("Bearer {jwt1}"))
            .send()
            .await
            .unwrap();
        let (_, _, sel_get_mp, _) = decode_common_resp(g_get).await;
        assert_eq!(
            from_wire_model("GachaSelectedThingsResult", &sel_get_mp, schema)["selected_gacha_thing_ids"],
            serde_json::json!([110030])
        );

        let g_avail = client
            .get(format!("{base}/api/Gachas"))
            .header("Authorization", format!("Bearer {jwt1}"))
            .send()
            .await
            .unwrap();
        let (_, _, avail_mp, _) = decode_common_resp(g_avail).await;
        let avail_arr = avail_mp.as_array().unwrap();
        assert_eq!(avail_arr.len(), 2, "expired banner #99 must be excluded");
        let g1_info = from_wire_model("GachaInfoResult", &avail_arr[0], schema);
        assert_eq!(g1_info["id_"], 1);
        assert_eq!(g1_info["normal_emission_flags"], 7);
        assert_eq!(g1_info["fixed_emission_flags"], 6);
        let g1_limits = g1_info["roll_limits"].as_array().unwrap();
        assert_eq!(g1_limits.len(), 1, "unlimited detail 101 omitted, limited detail 102 kept");
        assert_eq!(g1_limits[0]["gacha_detail_master_id"], 102);
        assert_eq!(g1_limits[0]["roll_left"], 1);
        let g2_info = from_wire_model("GachaInfoResult", &avail_arr[1], schema);
        assert_eq!(g2_info["id_"], 2);
        assert!(g2_info["roll_limits"].as_array().unwrap().is_empty());

        let (roll_st, _, roll_mp, _) = call_mp_post(
            &client,
            &base,
            "/api/Gachas/Roll/101",
            Some(&jwt1),
            None,
            serde_json::json!({}),
        )
        .await;
        assert_eq!(roll_st, 200);
        let roll_arr = roll_mp.as_array().unwrap();
        assert_eq!(roll_arr[0].as_i64(), Some(1));
        let drawn_items = roll_arr[1].as_array().unwrap();
        assert_eq!(drawn_items.len(), 10);
        // Every drawn entry converted to piece (type=1, quantity=10, original_type=2)
        for entry in drawn_items {
            let rt_mp = &entry.as_array().unwrap()[0].as_array().unwrap()[0];
            let rt = from_wire_model("ReceivedThing", rt_mp, schema);
            assert_eq!(rt["type"], 1);
            assert_eq!(rt["quantity"], 10);
            assert_eq!(rt["original_type"], 2);
        }

        // ReRoll -> GetReRollGachaResults -> DecideReRollGacha
        let (_, _, rr_mp, _) = call_mp_post(
            &client,
            &base,
            "/api/Gachas/ReRoll?gachaDetailMasterId=201",
            Some(&jwt1),
            None,
            serde_json::json!({}),
        )
        .await;
        let rr_items = rr_mp.as_array().unwrap()[1].as_array().unwrap().clone();
        assert_eq!(rr_items.len(), 10);

        let (_, _, rr_get_mp, _) = call_mp_post(
            &client,
            &base,
            "/api/Gachas/GetReRollGachaResults?gachaDetailMasterId=201",
            Some(&jwt1),
            None,
            serde_json::json!({}),
        )
        .await;
        assert_eq!(rr_get_mp.as_array().unwrap()[1].as_array().unwrap().len(), 10);

        let (_, _, decide_mp, _) = call_mp_post(
            &client,
            &base,
            "/api/Gachas/DecideReRollGacha?gachaDetailMasterId=201",
            Some(&jwt1),
            None,
            serde_json::json!({}),
        )
        .await;
        assert_eq!(
            from_wire_model("BooleanResult", &decide_mp, schema)["is_success"],
            true
        );

        let (_, _, hist_mp, _) = call_mp_post(
            &client,
            &base,
            "/api/Gachas/GetGachaHistories?cardType=1",
            Some(&jwt1),
            None,
            serde_json::json!({}),
        )
        .await;
        let hist_arr = hist_mp.as_array().unwrap();
        assert_eq!(hist_arr.len(), 20);
        for item in hist_arr {
            let h = from_wire_model("GachaHistoryResult", item, schema);
            let mid = h["master_id"].as_i64().unwrap();
            assert!(
                [110010, 110020, 110030, 110040].contains(&mid),
                "expected CharacterMaster id in GachaHistoryResult, got {mid}"
            );
        }

        let (_, _, hist_poster_mp, _) = call_mp_post(
            &client,
            &base,
            "/api/Gachas/GetGachaHistories?cardType=2",
            Some(&jwt1),
            None,
            serde_json::json!({}),
        )
        .await;
        assert!(hist_poster_mp.as_array().unwrap().is_empty());

        let lineup_c = client
            .get(format!("{base}/api/Gachas/CharacterLineup/1"))
            .send()
            .await
            .unwrap();
        assert_eq!(lineup_c.status(), 200);
        let lineup_p = client
            .get(format!("{base}/api/Gachas/PosterLineup/1"))
            .send()
            .await
            .unwrap();
        assert_eq!(lineup_p.status(), 200);

        // 5. Daily market refresh & shop exchanges
        let (_, _, mkt_mp, _) = call_mp_post(
            &client,
            &base,
            "/api/Shops/GetOrRefreshMarket",
            Some(&jwt1),
            None,
            serde_json::json!({}),
        )
        .await;
        let mkt = from_wire_model("MarketResult", &mkt_mp, schema);
        assert_eq!(mkt["things"].as_array().unwrap().len(), 6);
        assert_eq!(mkt["required_jewel_for_refresh"], 50);

        let (_, _, ex1_mp, _) = call_mp_post(
            &client,
            &base,
            "/api/Shops/ExchangeMarketThing/1",
            Some(&jwt1),
            None,
            serde_json::json!({}),
        )
        .await;
        assert_eq!(ex1_mp.as_array().unwrap().len(), 1);

        let multi_mkt_body = pack_mp(&MpValue::Array(vec![MpValue::from(2), MpValue::from(3)]));
        let ex_multi = client
            .post(format!("{base}/api/Shops/ExchangeMarketThings"))
            .header("Authorization", format!("Bearer {jwt1}"))
            .header("Content-Type", "application/x-msgpack")
            .body(multi_mkt_body)
            .send()
            .await
            .unwrap();
        let (_, _, exm_mp, _) = decode_common_resp(ex_multi).await;
        assert_eq!(exm_mp.as_array().unwrap().len(), 2);

        let (_, _, ref_mp, _) = call_mp_post(
            &client,
            &base,
            "/api/Shops/RefreshMarketWithJewel",
            Some(&jwt1),
            None,
            serde_json::json!({}),
        )
        .await;
        let mkt_ref = from_wire_model("MarketResult", &ref_mp, schema);
        assert_eq!(mkt_ref["required_jewel_for_refresh"], 100);

        let (_, _, sh_mp, _) = call_mp_post(
            &client,
            &base,
            "/api/Shops/ExchangeShopThing/501/2",
            Some(&jwt1),
            None,
            serde_json::json!({}),
        )
        .await;
        assert_eq!(sh_mp.as_array().unwrap().len(), 1);

        let (_, _, pm_mp, _) = call_mp_post(
            &client,
            &base,
            "/api/Shops/ExchangePermanentMarketThing/601",
            Some(&jwt1),
            None,
            serde_json::json!({}),
        )
        .await;
        assert_eq!(pm_mp.as_array().unwrap().len(), 1);

        // 6. Missions & CharacterMissions
        engine
            .state
            .db
            .upsert_user_object(
                uid1,
                "Mission",
                701,
                &serde_json::json!({
                    "id": 701,
                    "missionMasterId": 701,
                    "currentMissionStageMasterId": 7011,
                    "isCleared": true,
                    "isRewardReceived": false
                }),
            )
            .unwrap();
        let jewels_before_mission = engine
            .state
            .db
            .get_user_object(uid1, "Currency", uid1)
            .unwrap()
            .unwrap()["freeJewel"]
            .as_i64()
            .unwrap();

        let (_, _, mis_mp, _) = call_mp_post(
            &client,
            &base,
            "/api/Missions/receiveRewards?missionCategory=1",
            Some(&jwt1),
            None,
            serde_json::json!({}),
        )
        .await;
        assert_eq!(mis_mp.as_array().unwrap().len(), 1);
        let jewels_after_mission = engine
            .state
            .db
            .get_user_object(uid1, "Currency", uid1)
            .unwrap()
            .unwrap()["freeJewel"]
            .as_i64()
            .unwrap();
        assert_eq!(jewels_after_mission, jewels_before_mission + 150);

        let (_, _, cm_mp, _) = call_mp_post(
            &client,
            &base,
            "/api/CharacterMissions/checkInitializeMissions",
            Some(&jwt1),
            None,
            serde_json::json!({}),
        )
        .await;
        assert_eq!(
            from_wire_model("BooleanResult", &cm_mp, schema)["is_success"],
            true
        );
        assert!(!engine
            .state
            .db
            .get_user_objects(uid1, "CharacterMission")
            .unwrap()
            .is_empty());
    });

    engine.stop_server();
    let _ = std::fs::remove_dir_all(&dir);
}
#[test]
fn m2_realtime_multilive_circle_and_common_hubs() {
    let dir = temp_dir("m2_realtime");
    let mut cfg = AppConfig::default_with_data_dir(&dir);
    cfg.http_port = 0;
    cfg.https_port = 0;
    cfg.realtime_port = 0;
    cfg.proxy_port = 0;
    cfg.lan_enabled = false;
    cfg.asset_sources.clear();

    let engine = SodEngine::init_with_config(cfg).unwrap();
    let (http_p, _, rt_p) = engine.start_server().unwrap();
    let base = format!("http://127.0.0.1:{http_p}");

    engine.rt.block_on(async {
        let client = reqwest::Client::new();
        let schema = Schema::get();

        let (_uid1, jwt1, _hash1) = create_and_auth_game_user(&client, &base, None, "HostAlice").await;
        let (_uid2, jwt2, hash2) = create_and_auth_game_user(&client, &base, None, "GuestBob").await;

        // Put both users in the same circle via HTTP API
        let (_, _, cc_mp, _) = call_mp_post(
            &client,
            &base,
            "/api/Circles/Create",
            Some(&jwt1),
            Some("CirclePayload"),
            serde_json::json!({ "name": "SiriusHubCircle", "comment": "hi" }),
        )
        .await;
        let circle_id = from_wire_model("CreateCircleResult", &cc_mp, schema)["circle_hashed_id"]
            .as_str()
            .unwrap()
            .to_string();
        let _ = call_mp_post(
            &client,
            &base,
            &format!("/api/Circles/Join?circleId={circle_id}"),
            Some(&jwt2),
            None,
            serde_json::json!({}),
        )
        .await;

        async fn read_next_msg(
            body: &mut h2::RecvStream,
            buf: &mut Vec<u8>,
        ) -> MpValue {
            loop {
                if buf.len() >= 5 {
                    let len = u32::from_be_bytes([buf[1], buf[2], buf[3], buf[4]]) as usize;
                    if buf.len() >= 5 + len {
                        let payload = buf[5..5 + len].to_vec();
                        buf.drain(..5 + len);
                        return unpack_request(&payload).unwrap();
                    }
                }
                let chunk = tokio::time::timeout(
                    std::time::Duration::from_secs(5),
                    body.data(),
                )
                .await
                .expect("timed out waiting for h2 frame")
                .unwrap()
                .unwrap();
                let _ = body.flow_control().release_capacity(chunk.len());
                buf.extend_from_slice(&chunk);
            }
        }

        async fn recv_rpc_reply(
            body: &mut h2::RecvStream,
            buf: &mut Vec<u8>,
            msg_id: i64,
            broadcasts: &mut Vec<(i32, MpValue)>,
        ) -> MpValue {
            loop {
                let val = read_next_msg(body, buf).await;
                let arr = val.as_array().unwrap();
                if arr.len() >= 3 && arr[0].as_i64() == Some(msg_id) {
                    return arr[2].clone();
                } else if arr.len() == 2 {
                    if let Some(m) = arr[0].as_i64() {
                        broadcasts.push((m as i32, arr[1].clone()));
                    }
                }
            }
        }

        async fn wait_broadcast(
            body: &mut h2::RecvStream,
            buf: &mut Vec<u8>,
            method_name: &str,
            broadcasts: &mut Vec<(i32, MpValue)>,
        ) -> MpValue {
            let target = fnv1a32(method_name);
            if let Some(pos) = broadcasts.iter().position(|(m, _)| *m == target) {
                return broadcasts.remove(pos).1;
            }
            loop {
                let val = read_next_msg(body, buf).await;
                let arr = val.as_array().unwrap();
                if arr.len() == 2 {
                    if let Some(m) = arr[0].as_i64() {
                        if (m as i32) == target {
                            return arr[1].clone();
                        }
                        broadcasts.push((m as i32, arr[1].clone()));
                    }
                }
            }
        }

        fn send_hub_rpc(
            req_stream: &mut h2::SendStream<bytes::Bytes>,
            msg_id: i64,
            method: &str,
            arg: MpValue,
        ) {
            let call = pack_mp(&MpValue::Array(vec![
                MpValue::from(msg_id),
                MpValue::from(fnv1a32(method)),
                arg,
            ]));
            req_stream.send_data(wrap_grpc_frame(&call), false).unwrap();
        }

        // ---- 1. Dual-client IMultiLiveHub full lifecycle ----
        let tcp1 = tokio::net::TcpStream::connect(("127.0.0.1", rt_p)).await.unwrap();
        let (mut h2_1, conn1) = h2::client::handshake(tcp1).await.unwrap();
        tokio::spawn(async move { let _ = conn1.await; });
        let req1 = http::Request::builder()
            .method("POST")
            .uri("/IMultiLiveHub/Connect")
            .header("content-type", "application/grpc")
            .header("authorization", format!("Bearer {jwt1}"))
            .body(())
            .unwrap();
        let (resp1_f, mut req1_stream) = h2_1.send_request(req1, false).unwrap();
        let resp1 = resp1_f.await.unwrap();
        let mut body1 = resp1.into_body();
        let m1 = body1.data().await.unwrap().unwrap();
        assert_eq!(&m1[5..9], &[0x93, 0xFF, 0x00, 0x0C]);

        let tcp2 = tokio::net::TcpStream::connect(("127.0.0.1", rt_p)).await.unwrap();
        let (mut h2_2, conn2) = h2::client::handshake(tcp2).await.unwrap();
        tokio::spawn(async move { let _ = conn2.await; });
        let req2 = http::Request::builder()
            .method("POST")
            .uri("/IMultiLiveHub/Connect")
            .header("content-type", "application/grpc")
            .header("authorization", format!("Bearer {jwt2}"))
            .body(())
            .unwrap();
        let (resp2_f, mut req2_stream) = h2_2.send_request(req2, false).unwrap();
        let resp2 = resp2_f.await.unwrap();
        let mut body2 = resp2.into_body();
        let m2 = body2.data().await.unwrap().unwrap();
        assert_eq!(&m2[5..9], &[0x93, 0xFF, 0x00, 0x0C]);

        let mut buf1 = Vec::new();
        let mut buf2 = Vec::new();
        let mut bc1 = Vec::new();
        let mut bc2 = Vec::new();

        // CreatePrivateHallAsync -> 5-field check
        send_hub_rpc(
            &mut req1_stream,
            1,
            "CreatePrivateHallAsync",
            MpValue::Array(vec![
                MpValue::from(11),
                MpValue::from(1),
                MpValue::String("HostAlice".into()),
                MpValue::from(1),
                MpValue::Array(Vec::new()),
            ]),
        );
        let create_res = recv_rpc_reply(&mut body1, &mut buf1, 1, &mut bc1).await;
        let c_arr = create_res.as_array().unwrap();
        assert_eq!(c_arr.len(), 5, "CreatePrivateHallResult must have 5 fields");
        assert_eq!(c_arr[0].as_bool(), Some(true));
        let hall_id = c_arr[1].as_str().unwrap().to_string();
        assert_eq!(c_arr[2].as_i64(), Some(1));
        let key_code = c_arr[3].as_i64().unwrap();
        assert!(key_code >= 100_000);

        // JoinPrivateHallWithKeyCodeAsync -> OnJoin
        send_hub_rpc(
            &mut req2_stream,
            1,
            "JoinPrivateHallWithKeyCodeAsync",
            MpValue::Array(vec![
                MpValue::from(key_code),
                MpValue::String("GuestBob".into()),
                MpValue::from(2),
                MpValue::Array(Vec::new()),
            ]),
        );
        let join_res = recv_rpc_reply(&mut body2, &mut buf2, 1, &mut bc2).await;
        let j_arr = join_res.as_array().unwrap();
        assert_eq!(j_arr.len(), 6);
        assert_eq!(j_arr[0].as_i64(), Some(0));
        assert_eq!(j_arr[1].as_str(), Some(hall_id.as_str()));
        let on_join = wait_broadcast(&mut body1, &mut buf1, "OnJoin", &mut bc1).await;
        assert_eq!(on_join.as_array().unwrap()[1].as_str(), Some("GuestBob"));

        // SelectMusicAsync -> OnLotMusic
        for (req_s, body_s, buf_s, bc_s, mid) in [
            (&mut req1_stream, &mut body1, &mut buf1, &mut bc1, 2i64),
            (&mut req2_stream, &mut body2, &mut buf2, &mut bc2, 2i64),
        ] {
            send_hub_rpc(
                req_s,
                mid,
                "SelectMusicAsync",
                MpValue::Array(vec![
                    MpValue::from(10001),
                    MpValue::Boolean(false),
                    MpValue::Boolean(false),
                ]),
            );
            let _ = recv_rpc_reply(body_s, buf_s, mid, bc_s).await;
        }
        let lot1 = wait_broadcast(&mut body1, &mut buf1, "OnLotMusic", &mut bc1).await;
        let lot2 = wait_broadcast(&mut body2, &mut buf2, "OnLotMusic", &mut bc2).await;
        assert_eq!(lot1.as_array().unwrap()[0].as_i64(), Some(10001));
        assert_eq!(lot2.as_array().unwrap()[0].as_i64(), Some(10001));

        // SelectDifficultyAsync -> OnGoGame
        for (req_s, body_s, buf_s, bc_s) in [
            (&mut req1_stream, &mut body1, &mut buf1, &mut bc1),
            (&mut req2_stream, &mut body2, &mut buf2, &mut bc2),
        ] {
            send_hub_rpc(
                req_s,
                3,
                "SelectDifficultyAsync",
                MpValue::Array(vec![MpValue::from(4), MpValue::Boolean(false)]),
            );
            let _ = recv_rpc_reply(body_s, buf_s, 3, bc_s).await;
        }
        let _ = wait_broadcast(&mut body1, &mut buf1, "OnGoGame", &mut bc1).await;
        let _ = wait_broadcast(&mut body2, &mut buf2, "OnGoGame", &mut bc2).await;

        // StartGameAsync -> OnPlayGame
        for (req_s, body_s, buf_s, bc_s) in [
            (&mut req1_stream, &mut body1, &mut buf1, &mut bc1),
            (&mut req2_stream, &mut body2, &mut buf2, &mut bc2),
        ] {
            send_hub_rpc(req_s, 4, "StartGameAsync", MpValue::Nil);
            let _ = recv_rpc_reply(body_s, buf_s, 4, bc_s).await;
        }
        let _ = wait_broadcast(&mut body1, &mut buf1, "OnPlayGame", &mut bc1).await;
        let _ = wait_broadcast(&mut body2, &mut buf2, "OnPlayGame", &mut bc2).await;

        // SyncInGameStatusAsync -> OnSyncInGameStatus on peer
        send_hub_rpc(
            &mut req1_stream,
            5,
            "SyncInGameStatusAsync",
            MpValue::Array(vec![MpValue::from(77), MpValue::from(2), MpValue::from(980)]),
        );
        let _ = recv_rpc_reply(&mut body1, &mut buf1, 5, &mut bc1).await;
        let sync_bc = wait_broadcast(&mut body2, &mut buf2, "OnSyncInGameStatus", &mut bc2).await;
        assert_eq!(sync_bc.as_array().unwrap()[1].as_i64(), Some(77));

        // ExitGameAsync -> OnExitAllGames
        for (req_s, body_s, buf_s, bc_s, sc) in [
            (&mut req1_stream, &mut body1, &mut buf1, &mut bc1, 950_000i64),
            (&mut req2_stream, &mut body2, &mut buf2, &mut bc2, 910_000i64),
        ] {
            send_hub_rpc(
                req_s,
                6,
                "ExitGameAsync",
                MpValue::Array(vec![
                    MpValue::from(sc),
                    MpValue::from(6),
                    MpValue::Map(Vec::new()),
                    MpValue::from(400),
                ]),
            );
            let _ = recv_rpc_reply(body_s, buf_s, 6, bc_s).await;
        }
        let exit1 = wait_broadcast(&mut body1, &mut buf1, "OnExitAllGames", &mut bc1).await;
        let exit2 = wait_broadcast(&mut body2, &mut buf2, "OnExitAllGames", &mut bc2).await;
        // HostAlice had higher score -> MVP member_id 1
        assert_eq!(
            exit1.as_array().unwrap()[0].as_array().unwrap()[0].as_i64(),
            Some(1)
        );
        assert_eq!(
            exit2.as_array().unwrap()[0].as_array().unwrap()[0].as_i64(),
            Some(1)
        );

        // ---- 2. ICircleHub chat send / broadcast / delete ----
        let tcp_c1 = tokio::net::TcpStream::connect(("127.0.0.1", rt_p)).await.unwrap();
        let (mut h2_c1, conn_c1) = h2::client::handshake(tcp_c1).await.unwrap();
        tokio::spawn(async move { let _ = conn_c1.await; });
        let (rc1_f, mut rc1_stream) = h2_c1
            .send_request(
                http::Request::builder()
                    .method("POST")
                    .uri("/ICircleHub/Connect")
                    .header("content-type", "application/grpc")
                    .header("authorization", format!("Bearer {jwt1}"))
                    .body(())
                    .unwrap(),
                false,
            )
            .unwrap();
        let mut bc_c1 = rc1_f.await.unwrap().into_body();
        let _ = bc_c1.data().await.unwrap().unwrap();

        let tcp_c2 = tokio::net::TcpStream::connect(("127.0.0.1", rt_p)).await.unwrap();
        let (mut h2_c2, conn_c2) = h2::client::handshake(tcp_c2).await.unwrap();
        tokio::spawn(async move { let _ = conn_c2.await; });
        let (rc2_f, mut rc2_stream) = h2_c2
            .send_request(
                http::Request::builder()
                    .method("POST")
                    .uri("/ICircleHub/Connect")
                    .header("content-type", "application/grpc")
                    .header("authorization", format!("Bearer {jwt2}"))
                    .body(())
                    .unwrap(),
                false,
            )
            .unwrap();
        let mut bc_c2 = rc2_f.await.unwrap().into_body();
        let _ = bc_c2.data().await.unwrap().unwrap();

        let mut cbuf1 = Vec::new();
        let mut cbuf2 = Vec::new();
        let mut cbc1 = Vec::new();
        let mut cbc2 = Vec::new();

        send_hub_rpc(&mut rc1_stream, 1, "JoinAsync", MpValue::Nil);
        let _ = recv_rpc_reply(&mut bc_c1, &mut cbuf1, 1, &mut cbc1).await;
        let _ = wait_broadcast(&mut bc_c1, &mut cbuf1, "OnJoin", &mut cbc1).await;

        send_hub_rpc(&mut rc2_stream, 1, "JoinAsync", MpValue::Nil);
        let _ = recv_rpc_reply(&mut bc_c2, &mut cbuf2, 1, &mut cbc2).await;
        let _ = wait_broadcast(&mut bc_c2, &mut cbuf2, "OnJoin", &mut cbc2).await;

        send_hub_rpc(
            &mut rc1_stream,
            2,
            "TrySendChatAsync",
            MpValue::Array(vec![
                MpValue::String("Hello Circle!".into()),
                MpValue::Nil,
                MpValue::String("HostAlice".into()),
                MpValue::from(110010),
                MpValue::Boolean(false),
                MpValue::Nil,
                MpValue::from(190001),
            ]),
        );
        let send_chat_res = recv_rpc_reply(&mut bc_c1, &mut cbuf1, 2, &mut cbc1).await;
        assert_eq!(send_chat_res.as_array().unwrap()[0].as_i64(), Some(0));

        let recv_c2 = wait_broadcast(&mut bc_c2, &mut cbuf2, "OnReceiveChat", &mut cbc2).await;
        let chat_arr = recv_c2.as_array().unwrap();
        let chat_id = chat_arr[0].as_i64().unwrap();
        assert_eq!(chat_arr[2].as_str(), Some("Hello Circle!"));

        send_hub_rpc(&mut rc1_stream, 3, "DeleteChatAsync", MpValue::from(chat_id));
        let _ = recv_rpc_reply(&mut bc_c1, &mut cbuf1, 3, &mut cbc1).await;
        let del_c2 = wait_broadcast(&mut bc_c2, &mut cbuf2, "OnDeleteChat", &mut cbc2).await;
        assert_eq!(del_c2.as_i64(), Some(chat_id));

        // ---- 3. ICommonHub friend invite push ----
        let tcp_cm = tokio::net::TcpStream::connect(("127.0.0.1", rt_p)).await.unwrap();
        let (mut h2_cm, conn_cm) = h2::client::handshake(tcp_cm).await.unwrap();
        tokio::spawn(async move { let _ = conn_cm.await; });
        let (cm_f, mut cm_stream) = h2_cm
            .send_request(
                http::Request::builder()
                    .method("POST")
                    .uri("/ICommonHub/Connect")
                    .header("content-type", "application/grpc")
                    .header("authorization", format!("Bearer {jwt2}"))
                    .body(())
                    .unwrap(),
                false,
            )
            .unwrap();
        let mut bc_cm = cm_f.await.unwrap().into_body();
        let _ = bc_cm.data().await.unwrap().unwrap();
        let mut cmbuf = Vec::new();
        let mut cmbc = Vec::new();

        send_hub_rpc(&mut cm_stream, 1, "JoinAsync", MpValue::Nil);
        let _ = recv_rpc_reply(&mut bc_cm, &mut cmbuf, 1, &mut cmbc).await;
        let _ = wait_broadcast(&mut bc_cm, &mut cmbuf, "OnJoin", &mut cmbc).await;

        // Re-create a recruiting hall for HostAlice and invite GuestBob
        send_hub_rpc(
            &mut req1_stream,
            7,
            "CreatePrivateHallAsync",
            MpValue::Array(vec![
                MpValue::from(11),
                MpValue::from(1),
                MpValue::String("HostAlice".into()),
                MpValue::from(1),
                MpValue::Array(Vec::new()),
            ]),
        );
        let new_hall = recv_rpc_reply(&mut body1, &mut buf1, 7, &mut bc1).await;
        let new_hall_id = new_hall.as_array().unwrap()[1].as_str().unwrap().to_string();

        send_hub_rpc(
            &mut req1_stream,
            8,
            "NotifyFriendsAsync",
            MpValue::Array(vec![
                MpValue::Array(vec![MpValue::String(hash2.clone().into())]),
                MpValue::from(110010),
                MpValue::Boolean(false),
                MpValue::from(10),
                MpValue::Nil,
                MpValue::Nil,
                MpValue::Nil,
                MpValue::from(190001),
            ]),
        );
        let _ = recv_rpc_reply(&mut body1, &mut buf1, 8, &mut bc1).await;
        let inv_push = wait_broadcast(
            &mut bc_cm,
            &mut cmbuf,
            "OnNotifyInviteMultiLiveFromFriend",
            &mut cmbc,
        )
        .await;
        assert_eq!(
            inv_push.as_array().unwrap()[1].as_str(),
            Some(new_hall_id.as_str())
        );

        send_hub_rpc(
            &mut cm_stream,
            2,
            "GetMultiLiveInvitationsFromFriendAsync",
            MpValue::Nil,
        );
        let inv_list = recv_rpc_reply(&mut bc_cm, &mut cmbuf, 2, &mut cmbc).await;
        assert_eq!(inv_list.as_array().unwrap().len(), 1);
        assert_eq!(
            inv_list.as_array().unwrap()[0].as_array().unwrap().len(),
            13
        );
    });

    engine.stop_server();
    let _ = std::fs::remove_dir_all(&dir);
}
#[test]
fn m3_friends_circles_multirooms_photos_events_leagues_courses_auditions() {
    let dir = temp_dir("m3_social");
    seed_m1_masterdata(&dir);
    let mut cfg = AppConfig::default_with_data_dir(&dir);
    cfg.http_port = 0;
    cfg.https_port = 0;
    cfg.realtime_port = 0;
    cfg.proxy_port = 0;
    cfg.lan_enabled = false;
    cfg.asset_sources.clear();

    let engine = SodEngine::init_with_config(cfg).unwrap();
    let (http_p, _, _) = engine.start_server().unwrap();
    let base = format!("http://127.0.0.1:{http_p}");

    engine.rt.block_on(async {
        let client = reqwest::Client::new();
        let schema = Schema::get();

        let (uid1, jwt1, hash1) = create_and_auth_game_user(&client, &base, None, "M3One").await;
        let (_uid2, jwt2, hash2) = create_and_auth_game_user(&client, &base, None, "M3Two").await;

        // 1. Friends & FriendInvitations
        let (_, _, srch_mp, _) = call_mp_post(
            &client,
            &base,
            &format!("/api/Friends/Search?targetUserId={hash2}"),
            Some(&jwt1),
            None,
            serde_json::json!({}),
        )
        .await;
        assert_eq!(from_wire_model("FriendSearchResult", &srch_mp, schema)["result_status"], 3);

        let (_, _, send_mp, _) = call_mp_post(
            &client,
            &base,
            &format!("/api/Friends/SendRequest?targetUserId={hash2}"),
            Some(&jwt1),
            None,
            serde_json::json!({}),
        )
        .await;
        assert_eq!(from_wire_model("FriendRequestResult", &send_mp, schema)["result_status"], 1);

        let (_, _, acc_mp, _) = call_mp_post(
            &client,
            &base,
            &format!("/api/Friends/AcceptRequest?fromUserId={hash1}"),
            Some(&jwt2),
            None,
            serde_json::json!({}),
        )
        .await;
        assert_eq!(from_wire_model("FriendAcceptResult", &acc_mp, schema)["result_status"], 1);

        let fl_resp = client
            .get(format!("{base}/api/Friends"))
            .header("Authorization", format!("Bearer {jwt1}"))
            .send()
            .await
            .unwrap();
        let (_, _, fl_mp, _) = decode_common_resp(fl_resp).await;
        assert_eq!(
            from_wire_model("FriendListResult", &fl_mp, schema)["current_friend_count"],
            1
        );

        let inv1 = engine
            .state
            .db
            .get_user_objects(uid1, "FriendInvitation")
            .unwrap()[0]["invitationCode"]
            .as_str()
            .unwrap()
            .to_string();
        let chk_inv = client
            .get(format!("{base}/api/FriendInvitation/Check?invitationCode={inv1}"))
            .header("Authorization", format!("Bearer {jwt2}"))
            .send()
            .await
            .unwrap();
        let (_, _, chk_inv_mp, _) = decode_common_resp(chk_inv).await;
        assert_eq!(
            from_wire_model("FriendInvitationUserInfoResult", &chk_inv_mp, schema)["result_status"],
            0
        );
        let (_, _, inp_mp, _) = call_mp_post(
            &client,
            &base,
            &format!("/api/FriendInvitation/Input?invitationCode={inv1}"),
            Some(&jwt2),
            None,
            serde_json::json!({}),
        )
        .await;
        assert_eq!(
            from_wire_model("BooleanResult", &inp_mp, schema)["is_success"],
            true
        );

        // 2. Circles create / donate / stamina / rankings
        let (_, _, cc_mp, _) = call_mp_post(
            &client,
            &base,
            "/api/Circles/Create",
            Some(&jwt1),
            Some("CirclePayload"),
            serde_json::json!({ "name": "M3Circle", "comment": "Go" }),
        )
        .await;
        let cid = from_wire_model("CreateCircleResult", &cc_mp, schema)["circle_hashed_id"]
            .as_str()
            .unwrap()
            .to_string();
        assert!(!cid.is_empty());

        let (_, _, don_mp, _) = call_mp_post(
            &client,
            &base,
            "/api/Circles/DonateSupportCompany",
            Some(&jwt1),
            Some("DonateSupportLevelLimitPayload"),
            serde_json::json!({ "company": 1, "coin_quantity": 500 }),
        )
        .await;
        assert_eq!(
            from_wire_model("DonateSupportCompanyResult", &don_mp, schema)["result_status"],
            0
        );

        let (_, _, stam_mp, _) = call_mp_post(
            &client,
            &base,
            "/api/Circles/ReceiveTheaterStamina",
            Some(&jwt1),
            None,
            serde_json::json!({}),
        )
        .await;
        assert_eq!(from_wire_model("BooleanResult", &stam_mp, schema)["is_success"], true);

        let rk_daily = client
            .get(format!("{base}/api/Circles/Ranking/Daily"))
            .header("Authorization", format!("Bearer {jwt1}"))
            .send()
            .await
            .unwrap();
        assert_eq!(rk_daily.status(), 200);

        // 3. MultiRooms
        let (_, _, mr_create_mp, _) = call_mp_post(
            &client,
            &base,
            "/api/MultiRooms/Create",
            Some(&jwt1),
            Some("CreateMultiRoomPayload"),
            serde_json::json!({
                "room_name": "M3 Room",
                "password": "",
                "can_join_max_member": 4,
                "play_mode": 1,
                "live_master_id1": 10001
            }),
        )
        .await;
        let mr_res = from_wire_model("MultiRoomCreateResult", &mr_create_mp, schema);
        let rid = mr_res["hashed_multi_room_id"].as_str().unwrap().to_string();
        assert!(!rid.is_empty());

        let (_, _, mr_join_mp, _) = call_mp_post(
            &client,
            &base,
            "/api/MultiRooms/Join",
            Some(&jwt2),
            Some("JoinMultiRoomPayload"),
            serde_json::json!({ "hashed_room_id": rid, "password": "" }),
        )
        .await;
        assert_eq!(from_wire_model("BooleanResult", &mr_join_mp, schema)["is_success"], true);

        let mr_list = client
            .get(format!("{base}/api/MultiRooms"))
            .header("Authorization", format!("Bearer {jwt1}"))
            .send()
            .await
            .unwrap();
        let (_, _, mr_list_mp, _) = decode_common_resp(mr_list).await;
        assert!(!mr_list_mp.as_array().unwrap().is_empty());

        // 4. Photo / Album + static media .gz fallback
        let png_stub: Vec<i64> = vec![0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A];
        let (_, _, ph_mp, _) = call_mp_post(
            &client,
            &base,
            "/api/Photos/GeneratePhoto",
            Some(&jwt1),
            Some("GeneratePhotoPayload"),
            serde_json::json!({ "item_master_id": 0, "image_data": png_stub }),
        )
        .await;
        let ph_res = from_wire_model("GeneratePhotoResult", &ph_mp, schema);
        let fname = ph_res["file_name"].as_str().unwrap();
        let ph_http = client
            .get(format!("{base}/photos/{fname}"))
            .send()
            .await
            .unwrap();
        assert_eq!(ph_http.status(), 200);
        assert_eq!(&ph_http.bytes().await.unwrap()[..4], &[0x89, 0x50, 0x4E, 0x47]);

        let (_, _, alb_set, _) = call_mp_post(
            &client,
            &base,
            "/api/Photo/AlbumSimpleArranging",
            Some(&jwt1),
            Some("AlbumArrangingPayload"),
            serde_json::json!({ "page": 1, "publishing": true, "m_album_theme_id": 1, "items": [] }),
        )
        .await;
        assert_eq!(from_wire_model("BooleanResult", &alb_set, schema)["is_success"], true);
        let (_, _, alb_get, _) = call_mp_post(
            &client,
            &base,
            "/api/Photo/GetAlbumMainPage",
            Some(&jwt1),
            None,
            serde_json::json!({}),
        )
        .await;
        assert_eq!(
            from_wire_model("AlbumPageSearchResult", &alb_get, schema)["is_success"],
            true
        );

        // Static media upload + remove raw file to force .gz decompression serving
        use base64::Engine as _;
        let static_b64 = base64::engine::general_purpose::STANDARD.encode(b"gz-static-media-payload");
        let up_static: serde_json::Value = client
            .post(format!("{base}/_sod/static-media"))
            .json(&serde_json::json!({ "name": "banner.txt", "data_base64": static_b64 }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(up_static["ok"], true);
        std::fs::remove_file(dir.join("static_uploads").join("banner.txt")).unwrap();
        let static_resp = client
            .get(format!("{base}/production/static-assets/banner.txt"))
            .send()
            .await
            .unwrap();
        assert_eq!(static_resp.status(), 200);
        assert_eq!(
            static_resp.bytes().await.unwrap().as_ref(),
            b"gz-static-media-payload"
        );

        // 5. BoxGacha / Roulette / Leagues / Courses / Auditions
        let (st_box, _, _, _) = call_mp_post(
            &client,
            &base,
            "/api/Events/BoxGacha/Roll/1",
            Some(&jwt1),
            None,
            serde_json::json!({}),
        )
        .await;
        assert_eq!(st_box, 200);
        let (st_box_r, _, box_rst_mp, _) = call_mp_post(
            &client,
            &base,
            "/api/Events/BoxGacha/Reset/1",
            Some(&jwt1),
            None,
            serde_json::json!({}),
        )
        .await;
        assert_eq!(st_box_r, 200);
        assert_eq!(from_wire_model("BooleanResult", &box_rst_mp, schema)["is_success"], true);

        let (_, _, rou_mp, _) = call_mp_post(
            &client,
            &base,
            "/api/Roulettes/Roll?mRouletteId=1&rollCount=2",
            Some(&jwt1),
            None,
            serde_json::json!({}),
        )
        .await;
        assert_eq!(
            from_wire_model("RouletteRollResult", &rou_mp, schema)["roll_results"]
                .as_array()
                .unwrap()
                .len(),
            2
        );

        let (_, _, lg_mp, _) = call_mp_post(
            &client,
            &base,
            "/api/Leagues/TopMenuInformation",
            Some(&jwt1),
            None,
            serde_json::json!({}),
        )
        .await;
        assert_eq!(
            from_wire_model("LeagueTopMenuInformationResult", &lg_mp, schema)["enrolled_group_number"],
            1
        );

        let (_, _, crs_mp, _) = call_mp_post(
            &client,
            &base,
            "/api/Lives/SelectMusicCourseRandomMusic",
            Some(&jwt1),
            Some("SelectMusicCourseRandomMusicPayload"),
            serde_json::json!({}),
        )
        .await;
        assert_eq!(
            from_wire_model("MusicCourseRandomSelectResult", &crs_mp, schema)["details"]
                .as_array()
                .unwrap()
                .len(),
            2
        );

        let aud_resp = client
            .get(format!("{base}/api/Auditions/1"))
            .header("Authorization", format!("Bearer {jwt1}"))
            .send()
            .await
            .unwrap();
        assert_eq!(aud_resp.status(), 200);
    });

    engine.stop_server();
    let _ = std::fs::remove_dir_all(&dir);
}
#[test]
fn m4_ops_admin_endpoints() {
    let dir = temp_dir("m4_ops_admin");
    seed_m1_masterdata(&dir);
    let mut cfg = AppConfig::default_with_data_dir(&dir);
    cfg.http_port = 0;
    cfg.https_port = 0;
    cfg.realtime_port = 0;
    cfg.proxy_port = 0;
    cfg.lan_enabled = false;
    cfg.admin_token = "adm-secret-42".into();
    cfg.player_portal.auto_approve_custom_charts = false;
    cfg.asset_sources.clear();

    let engine = SodEngine::init_with_config(cfg).unwrap();
    let (http_p, _, rt_p) = engine.start_server().unwrap();
    let base = format!("http://127.0.0.1:{http_p}");
    let adm = "adm-secret-42";

    engine.rt.block_on(async {
        let client = reqwest::Client::new();
        let (uid, jwt, hash_uid) = create_and_auth_game_user(&client, &base, Some(adm), "M4Game").await;
        let (_, _, _, _) = call_mp_post(
            &client,
            &base,
            "/api/Account/RegisterTakeOverPassword",
            Some(&jwt),
            Some("RegisterTakeOverPasswordPayload"),
            serde_json::json!({ "password": "pw4" }),
        )
        .await;
        let (wid, web_jwt) = register_web_portal_user(&client, &base, "m4web", "pass1234").await;
        client
            .post(format!("{base}/_player/bindings/link"))
            .header("Authorization", format!("Bearer {web_jwt}"))
            .json(&serde_json::json!({ "linkage_code": hash_uid, "password": "pw4" }))
            .send()
            .await
            .unwrap();

        // 1. MasterData tables, search, patch, and delete patch
        let tbls: serde_json::Value = client
            .get(format!("{base}/_sod/masterdata/tables"))
            .header("X-Admin-Token", adm)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert!(tbls["tables"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t == "MusicMaster"));

        let srch1: serde_json::Value = client
            .get(format!("{base}/_sod/masterdata/table/MusicMaster?q=Original"))
            .header("X-Admin-Token", adm)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(srch1["count"], 1);

        let patch_ok: serde_json::Value = client
            .post(format!("{base}/_sod/masterdata/patches"))
            .header("X-Admin-Token", adm)
            .json(&serde_json::json!({
                "table_name": "MusicMaster",
                "row_id": 1,
                "patch": { "title": "Patched Sirius Song" }
            }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(patch_ok["ok"], true);

        let srch2: serde_json::Value = client
            .get(format!("{base}/_sod/masterdata/table/MusicMaster?q=Patched"))
            .header("X-Admin-Token", adm)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(srch2["rows"][0]["title"], "Patched Sirius Song");

        let del_patch = client
            .delete(format!("{base}/_sod/masterdata/patches/MusicMaster/1"))
            .header("X-Admin-Token", adm)
            .send()
            .await
            .unwrap();
        assert_eq!(del_patch.status(), 200);

        // 2. Custom chart submit -> approve -> reject
        let sub: serde_json::Value = client
            .post(format!("{base}/_player/me/charts/submit"))
            .header("Authorization", format!("Bearer {web_jwt}"))
            .json(&serde_json::json!({
                "music_id": 9100,
                "difficulty": 4,
                "title": "Pending Chart",
                "content": "#TITLE:Pending\n1,0,0"
            }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(sub["approval_status"], "pending");
        let chart_id = sub["id"].as_i64().unwrap();

        let app: serde_json::Value = client
            .post(format!("{base}/_sod/custom-charts/{chart_id}/approve"))
            .header("X-Admin-Token", adm)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(app["approval_status"], "approved");
        assert_eq!(app["enabled"], true);

        let rej: serde_json::Value = client
            .post(format!("{base}/_sod/custom-charts/{chart_id}/reject"))
            .header("X-Admin-Token", adm)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(rej["approval_status"], "rejected");
        assert_eq!(rej["enabled"], false);

        // 3. Debug quick-actions
        for act in [
            "max_currency",
            "refill_stamina",
            "grant_music_tickets",
            "complete_tutorial",
        ] {
            let qa: serde_json::Value = client
                .post(format!("{base}/_sod/users/{uid}/quick-action"))
                .header("X-Admin-Token", adm)
                .json(&serde_json::json!({ "action": act }))
                .send()
                .await
                .unwrap()
                .json()
                .await
                .unwrap();
            assert_eq!(qa["ok"], true, "quick_action {act}");
        }

        // 4. Web-users management
        let wu_list: serde_json::Value = client
            .get(format!("{base}/_sod/web-users"))
            .header("X-Admin-Token", adm)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(wu_list["web_users"][0]["web_user_id"], wid);

        let dis: serde_json::Value = client
            .post(format!("{base}/_sod/web-users/{wid}/toggle-disable"))
            .header("X-Admin-Token", adm)
            .json(&serde_json::json!({ "disabled": true }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(dis["disabled"], true);

        let rst: serde_json::Value = client
            .post(format!("{base}/_sod/web-users/{wid}/reset-password"))
            .header("X-Admin-Token", adm)
            .json(&serde_json::json!({ "password": "newpass99" }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(rst["ok"], true);

        let unb = client
            .delete(format!("{base}/_sod/web-users/{wid}/bindings/{uid}"))
            .header("X-Admin-Token", adm)
            .send()
            .await
            .unwrap();
        assert_eq!(unb.status(), 200);

        // 5. Realtime rooms list & force close
        let tcp = tokio::net::TcpStream::connect(("127.0.0.1", rt_p)).await.unwrap();
        let (mut h2_s, conn) = h2::client::handshake(tcp).await.unwrap();
        tokio::spawn(async move { let _ = conn.await; });
        let (r_f, mut req_s) = h2_s
            .send_request(
                http::Request::builder()
                    .method("POST")
                    .uri("/IMultiLiveHub/Connect")
                    .header("content-type", "application/grpc")
                    .header("authorization", format!("Bearer {jwt}"))
                    .body(())
                    .unwrap(),
                false,
            )
            .unwrap();
        let mut r_body = r_f.await.unwrap().into_body();
        let _ = r_body.data().await.unwrap().unwrap();
        let call = pack_mp(&MpValue::Array(vec![
            MpValue::from(1),
            MpValue::from(fnv1a32("CreatePrivateHallAsync")),
            MpValue::Array(vec![
                MpValue::from(11),
                MpValue::from(1),
                MpValue::String("M4Host".into()),
                MpValue::from(1),
                MpValue::Array(Vec::new()),
            ]),
        ]));
        req_s.send_data(wrap_grpc_frame(&call), false).unwrap();
        let reply_frame = r_body.data().await.unwrap().unwrap();
        let reply_val = unpack_request(&reply_frame[5..]).unwrap();
        let hall_id = reply_val.as_array().unwrap()[2].as_array().unwrap()[1]
            .as_str()
            .unwrap()
            .to_string();

        let rooms_j: serde_json::Value = client
            .get(format!("{base}/_sod/realtime/rooms"))
            .header("X-Admin-Token", adm)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert!(rooms_j["rooms"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["room_id"] == hall_id));

        let cls_j: serde_json::Value = client
            .delete(format!("{base}/_sod/realtime/rooms/{hall_id}"))
            .header("X-Admin-Token", adm)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(cls_j["closed"], true);

        let rooms_after: serde_json::Value = client
            .get(format!("{base}/_sod/realtime/rooms"))
            .header("X-Admin-Token", adm)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert!(!rooms_after["rooms"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["room_id"] == hall_id));
    });

    engine.stop_server();
    let _ = std::fs::remove_dir_all(&dir);
}
#[test]
fn m5_security_isolation_bindings_and_config_secrets() {
    let dir = temp_dir("m5_security");
    let mut cfg = AppConfig::default_with_data_dir(&dir);
    cfg.http_port = 0;
    cfg.https_port = 0;
    cfg.realtime_port = 0;
    cfg.proxy_port = 0;
    cfg.lan_enabled = false;
    cfg.admin_token = "adm-m5-secret".into();
    cfg.player_portal.allow_self_grant_resources = false;
    cfg.webdav_assets.password = "dav-real-pass".into();
    cfg.s3_assets.secret_access_key = "s3-real-secret".into();
    cfg.asset_sources.clear();

    let engine = SodEngine::init_with_config(cfg).unwrap();
    let (http_p, _, _) = engine.start_server().unwrap();
    let base = format!("http://127.0.0.1:{http_p}");
    let adm = "adm-m5-secret";

    engine.rt.block_on(async {
        engine.state.config.write().await.database_url =
            "mysql://soduser:dbsecret@127.0.0.1:3306/sod".into();
        let client = reqwest::Client::new();
        let (uid1, game_jwt1, hash1) =
            create_and_auth_game_user(&client, &base, Some(adm), "M5Game1").await;
        let (uid2, game_jwt2, hash2) =
            create_and_auth_game_user(&client, &base, Some(adm), "M5Game2").await;

        for (jwt, pw) in [(&game_jwt1, "tkpw1"), (&game_jwt2, "tkpw2")] {
            call_mp_post(
                &client,
                &base,
                "/api/Account/RegisterTakeOverPassword",
                Some(jwt),
                Some("RegisterTakeOverPasswordPayload"),
                serde_json::json!({ "password": pw }),
            )
            .await;
        }

        let (_, web_jwt1) = register_web_portal_user(&client, &base, "m5alice", "webpass1").await;
        let (_, web_jwt2) = register_web_portal_user(&client, &base, "m5bob", "webpass2").await;

        // Web login verification
        let login_resp: serde_json::Value = client
            .post(format!("{base}/_player/auth/login"))
            .json(&serde_json::json!({ "username": "m5alice", "password": "webpass1" }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(login_resp["ok"], true);

        // 1. JWT Isolation: Web JWT rejected (401) on /api/*; player-role Web JWT (403) & Game JWT (401) on /_sod/*; Game JWT (401) on /_player/*
        let r_web_on_api = client
            .get(format!("{base}/api/data/user"))
            .header("Authorization", format!("Bearer {web_jwt1}"))
            .send()
            .await
            .unwrap();
        assert_eq!(r_web_on_api.status(), 401);

        let r_web_on_sod = client
            .get(format!("{base}/_sod/status"))
            .header("Authorization", format!("Bearer {web_jwt1}"))
            .send()
            .await
            .unwrap();
        assert_eq!(r_web_on_sod.status(), 403);

        let r_game_on_sod = client
            .get(format!("{base}/_sod/status"))
            .header("Authorization", format!("Bearer {game_jwt1}"))
            .send()
            .await
            .unwrap();
        assert_eq!(r_game_on_sod.status(), 401);

        let r_game_on_player = client
            .get(format!("{base}/_player/auth/me"))
            .header("Authorization", format!("Bearer {game_jwt1}"))
            .send()
            .await
            .unwrap();
        assert_eq!(r_game_on_player.status(), 401);

        // 2. Guest takeover code is ONLY for Web binding (never in-game new-device takeover); 1 game account per web user
        let (_, _, guest_tk_before, _) = call_mp_post(
            &client,
            &base,
            "/api/Account/GetTakeOverAccount",
            None,
            Some("TakeOverAccountPayload"),
            serde_json::json!({ "linkage_code": hash1, "password": "tkpw1" }),
        )
        .await;
        assert_eq!(guest_tk_before.as_array().and_then(|a| a.first()).and_then(|v| v.as_bool()), Some(false));

        let bad_pw = client
            .post(format!("{base}/_player/bindings/link"))
            .header("Authorization", format!("Bearer {web_jwt1}"))
            .json(&serde_json::json!({ "linkage_code": hash1, "password": "wrong" }))
            .send()
            .await
            .unwrap();
        assert_eq!(bad_pw.status(), 401);

        let ok1 = client
            .post(format!("{base}/_player/bindings/link"))
            .header("Authorization", format!("Bearer {web_jwt1}"))
            .json(&serde_json::json!({ "linkage_code": hash1, "password": "tkpw1" }))
            .send()
            .await
            .unwrap();
        assert_eq!(ok1.status(), 200);

        // Once bound, previously created guest takeover password is revoked for both device takeover and web re-link
        let (_, _, guest_tk_after, _) = call_mp_post(
            &client,
            &base,
            "/api/Account/GetTakeOverAccount",
            None,
            Some("TakeOverAccountPayload"),
            serde_json::json!({ "linkage_code": hash1, "password": "tkpw1" }),
        )
        .await;
        assert_eq!(guest_tk_after.as_array().and_then(|a| a.first()).and_then(|v| v.as_bool()), Some(false));

        let relink_old_pw = client
            .post(format!("{base}/_player/bindings/link"))
            .header("Authorization", format!("Bearer {web_jwt1}"))
            .json(&serde_json::json!({ "linkage_code": hash1, "password": "tkpw1" }))
            .send()
            .await
            .unwrap();
        assert_eq!(relink_old_pw.status(), 401);

        let dup = client
            .post(format!("{base}/_player/bindings/link"))
            .header("Authorization", format!("Bearer {web_jwt2}"))
            .json(&serde_json::json!({ "linkage_code": hash1, "password": "tkpw1" }))
            .send()
            .await
            .unwrap();
        assert!(dup.status() == 401 || dup.status() == 409);

        // Second game account for same web user rejected (409), until unbinding first
        let second_reject = client
            .post(format!("{base}/_player/bindings/link"))
            .header("Authorization", format!("Bearer {web_jwt1}"))
            .json(&serde_json::json!({ "linkage_code": hash2, "password": "tkpw2" }))
            .send()
            .await
            .unwrap();
        assert_eq!(second_reject.status(), 409);

        let unb = client
            .delete(format!("{base}/_player/bindings/{uid1}"))
            .header("Authorization", format!("Bearer {web_jwt1}"))
            .send()
            .await
            .unwrap();
        assert_eq!(unb.status(), 200);

        let ok2 = client
            .post(format!("{base}/_player/bindings/link"))
            .header("Authorization", format!("Bearer {web_jwt1}"))
            .json(&serde_json::json!({ "linkage_code": hash2, "password": "tkpw2" }))
            .send()
            .await
            .unwrap();
        assert_eq!(ok2.status(), 200);

        let me_sum: serde_json::Value = client
            .get(format!("{base}/_player/me/summary"))
            .header("Authorization", format!("Bearer {web_jwt1}"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(me_sum["game_user_id"], uid2);

        // 3. Sandbox action: 403 when disabled, 200 when enabled
        let sb_off = client
            .post(format!("{base}/_player/me/sandbox-action"))
            .header("Authorization", format!("Bearer {web_jwt1}"))
            .json(&serde_json::json!({ "action": "grant_resources" }))
            .send()
            .await
            .unwrap();
        assert_eq!(sb_off.status(), 403);

        client
            .post(format!("{base}/_sod/config"))
            .header("X-Admin-Token", adm)
            .json(&serde_json::json!({
                "player_portal": { "allow_self_grant_resources": true }
            }))
            .send()
            .await
            .unwrap();

        let sb_on = client
            .post(format!("{base}/_player/me/sandbox-action"))
            .header("Authorization", format!("Bearer {web_jwt1}"))
            .json(&serde_json::json!({ "action": "grant_resources" }))
            .send()
            .await
            .unwrap();
        assert_eq!(sb_on.status(), 200);

        // 4. GET /_sod/config masks secrets and POST /_sod/config preserves "***"
        let got_cfg: serde_json::Value = client
            .get(format!("{base}/_sod/config"))
            .header("X-Admin-Token", adm)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(got_cfg["webdav_assets"]["password"], "***");
        assert_eq!(got_cfg["s3_assets"]["secret_access_key"], "***");
        assert_eq!(got_cfg["database_url"], "mysql://soduser:***@127.0.0.1:3306/sod");

        let save_masked = client
            .post(format!("{base}/_sod/config"))
            .header("X-Admin-Token", adm)
            .json(&serde_json::json!({
                "database_url": got_cfg["database_url"],
                "webdav_assets": { "enabled": false, "password": "***" },
                "s3_assets": { "enabled": false, "secret_access_key": "***" }
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(save_masked.status(), 200);

        let live_cfg = engine.state.config.read().await.clone();
        assert_eq!(live_cfg.webdav_assets.password, "dav-real-pass");
        assert_eq!(live_cfg.s3_assets.secret_access_key, "s3-real-secret");
        assert_eq!(live_cfg.database_url, "mysql://soduser:dbsecret@127.0.0.1:3306/sod");
    });

    engine.stop_server();
    let _ = std::fs::remove_dir_all(&dir);
}
#[test]
fn remote_forward_unpacked_storage_and_mysql_ddl() {
    use axum::{
        body::Body,
        extract::Request as AxumRequest,
        http::{HeaderMap as AxumHeaderMap, StatusCode as AxumStatus},
        response::IntoResponse as _,
        routing::any,
        Router as AxumRouter,
    };
    use base64::Engine as _;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let dir = temp_dir("rf_storage_ddl");
    let local_assets = dir.join("unpacked");
    std::fs::create_dir_all(local_assets.join("Notations/111")).unwrap();
    std::fs::write(local_assets.join("Notations/111/1.enc"), b"local-111").unwrap();

    let mut cfg = AppConfig::default_with_data_dir(&dir);
    cfg.http_port = 0;
    cfg.https_port = 0;
    cfg.realtime_port = 0;
    cfg.proxy_port = 0;
    cfg.lan_enabled = false;
    cfg.disable_zip_streaming = true;
    cfg.local_assets_dir = local_assets.to_string_lossy().to_string();
    cfg.asset_sources.clear();

    let engine = SodEngine::init_with_config(cfg).unwrap();
    let (http_p, _, rt_p) = engine.start_server().unwrap();
    let base = format!("http://127.0.0.1:{http_p}");

    engine.rt.block_on(async {
        let client = reqwest::Client::new();

        // 1. Mock Remote HTTP Server + Mock WebDAV/S3 Server + Mock Realtime TCP Server
        let expected_basic = format!(
            "Basic {}",
            base64::engine::general_purpose::STANDARD.encode("davuser:davpass")
        );
        let mock_http_app = AxumRouter::new()
            .route(
                "/api/Environment/Ping",
                any(|| async { (AxumStatus::OK, "pong").into_response() }),
            )
            .route(
                "/api/Environment",
                any(|| async { (AxumStatus::OK, Body::from("remote-api-ok")).into_response() }),
            )
            .route(
                "/production/Notations/77/1.enc",
                any(|| async { (AxumStatus::OK, Body::from("remote-asset-ok")).into_response() }),
            )
            .route(
                "/davroot",
                any(move |hdrs: AxumHeaderMap, req: AxumRequest| {
                    let expected = expected_basic.clone();
                    async move {
                        let auth = hdrs
                            .get("authorization")
                            .and_then(|v| v.to_str().ok())
                            .unwrap_or("");
                        if auth != expected {
                            return AxumStatus::UNAUTHORIZED.into_response();
                        }
                        if req.method().as_str() == "PROPFIND" {
                            return (AxumStatus::MULTI_STATUS, "<multistatus/>").into_response();
                        }
                        AxumStatus::OK.into_response()
                    }
                }),
            )
            .route(
                "/davroot/Notations/888/1.enc",
                any(move |hdrs: AxumHeaderMap| {
                    let expected = format!(
                        "Basic {}",
                        base64::engine::general_purpose::STANDARD.encode("davuser:davpass")
                    );
                    async move {
                        let auth = hdrs
                            .get("authorization")
                            .and_then(|v| v.to_str().ok())
                            .unwrap_or("");
                        if auth != expected {
                            return AxumStatus::UNAUTHORIZED.into_response();
                        }
                        (AxumStatus::OK, Body::from("webdav-chart-888")).into_response()
                    }
                }),
            )
            .route(
                "/mybucket",
                any(|hdrs: AxumHeaderMap| async move {
                    let auth = hdrs
                        .get("authorization")
                        .and_then(|v| v.to_str().ok())
                        .unwrap_or("");
                    if !auth.starts_with("AWS4-HMAC-SHA256 ")
                        || !hdrs.contains_key("x-amz-date")
                        || !hdrs.contains_key("x-amz-content-sha256")
                    {
                        return AxumStatus::FORBIDDEN.into_response();
                    }
                    (AxumStatus::OK, "<ListBucketResult/>").into_response()
                }),
            )
            .route(
                "/mybucket/s3pfx/Notations/999/1.enc",
                any(|hdrs: AxumHeaderMap| async move {
                    let auth = hdrs
                        .get("authorization")
                        .and_then(|v| v.to_str().ok())
                        .unwrap_or("");
                    if !auth.starts_with("AWS4-HMAC-SHA256 ")
                        || !hdrs.contains_key("x-amz-date")
                        || !hdrs.contains_key("x-amz-content-sha256")
                    {
                        return AxumStatus::FORBIDDEN.into_response();
                    }
                    (AxumStatus::OK, Body::from("s3-chart-999")).into_response()
                }),
            );

        let mock_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mock_http_addr = mock_listener.local_addr().unwrap();
        let mock_base = format!("http://{mock_http_addr}");
        tokio::spawn(async move {
            let _ = axum::serve(mock_listener, mock_http_app).await;
        });

        let mock_rt_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mock_rt_addr = mock_rt_listener.local_addr().unwrap();
        tokio::spawn(async move {
            while let Ok((mut s, _)) = mock_rt_listener.accept().await {
                tokio::spawn(async move {
                    let mut buf = [0u8; 4];
                    if s.read_exact(&mut buf).await.is_ok() && &buf == b"PING" {
                        let _ = s.write_all(b"PONG").await;
                    }
                });
            }
        });

        // 2. Test /_sod/remote-forward/test & Remote Forward API + Assets + Realtime TCP relay
        let rf_test: serde_json::Value = client
            .post(format!("{base}/_sod/remote-forward/test"))
            .json(&serde_json::json!({ "api_url": mock_base, "allow_insecure_tls": true }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(rf_test["ok"], true);
        assert_eq!(rf_test["status"], 200);

        client
            .post(format!("{base}/_sod/config"))
            .json(&serde_json::json!({
                "remote_forward": {
                    "enabled": true,
                    "api_url": mock_base,
                    "asset_url": mock_base,
                    "realtime_target": format!("{mock_rt_addr}"),
                    "forward_assets": true,
                    "forward_realtime": true,
                    "allow_insecure_tls": true
                }
            }))
            .send()
            .await
            .unwrap();

        let rf_api = client
            .post(format!("{base}/api/Environment"))
            .send()
            .await
            .unwrap();
        assert_eq!(rf_api.status(), 200);
        assert_eq!(rf_api.text().await.unwrap(), "remote-api-ok");

        let rf_asset = client
            .get(format!("{base}/production/Notations/77/1.enc"))
            .send()
            .await
            .unwrap();
        assert_eq!(rf_asset.status(), 200);
        assert_eq!(rf_asset.text().await.unwrap(), "remote-asset-ok");

        let mut rt_stream = tokio::net::TcpStream::connect(("127.0.0.1", rt_p))
            .await
            .unwrap();
        rt_stream.write_all(b"PING").await.unwrap();
        let mut pong = [0u8; 4];
        rt_stream.read_exact(&mut pong).await.unwrap();
        assert_eq!(&pong, b"PONG");

        // Turn off remote forward for storage tests
        client
            .post(format!("{base}/_sod/config"))
            .json(&serde_json::json!({
                "remote_forward": { "enabled": false }
            }))
            .send()
            .await
            .unwrap();

        // 3. Unpacked Storage: disable_zip_streaming = true, local_assets_dir, WebDAV, S3
        let loc_test: serde_json::Value = client
            .post(format!("{base}/_sod/assets/storage/test"))
            .json(&serde_json::json!({
                "kind": "local",
                "local_assets_dir": local_assets.to_string_lossy()
            }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(loc_test["ok"], true);

        let loc_hit = client
            .get(format!("{base}/production/Notations/111/1.enc"))
            .send()
            .await
            .unwrap();
        assert_eq!(loc_hit.status(), 200);
        assert_eq!(loc_hit.bytes().await.unwrap().as_ref(), b"local-111");

        // Missing entry with disable_zip_streaming = true returns 404
        let miss = client
            .get(format!("{base}/production/Notations/999999/1.enc"))
            .send()
            .await
            .unwrap();
        assert_eq!(miss.status(), 404);

        // WebDAV test + serve
        let dav_cfg = serde_json::json!({
            "enabled": true,
            "base_url": format!("{mock_base}/davroot"),
            "username": "davuser",
            "password": "davpass",
            "root_prefix": "",
            "allow_insecure_tls": true
        });
        let dav_test: serde_json::Value = client
            .post(format!("{base}/_sod/assets/storage/test"))
            .json(&serde_json::json!({ "kind": "webdav", "webdav_assets": dav_cfg }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(dav_test["ok"], true, "webdav test: {dav_test}");

        client
            .post(format!("{base}/_sod/config"))
            .json(&serde_json::json!({ "webdav_assets": dav_cfg }))
            .send()
            .await
            .unwrap();
        let dav_fetch = client
            .get(format!("{base}/production/Notations/888/1.enc"))
            .send()
            .await
            .unwrap();
        assert_eq!(dav_fetch.status(), 200);
        assert_eq!(dav_fetch.bytes().await.unwrap().as_ref(), b"webdav-chart-888");

        // S3 SigV4 test + serve
        let s3_cfg = serde_json::json!({
            "enabled": true,
            "endpoint": mock_base,
            "region": "us-east-1",
            "bucket": "mybucket",
            "prefix": "s3pfx",
            "access_key_id": "AKIA_TEST",
            "secret_access_key": "SECRET_TEST",
            "path_style": true,
            "public_base_url": "",
            "allow_insecure_tls": true
        });
        let s3_test: serde_json::Value = client
            .post(format!("{base}/_sod/assets/storage/test"))
            .json(&serde_json::json!({ "kind": "s3", "s3_assets": s3_cfg }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(s3_test["ok"], true, "s3 test: {s3_test}");

        client
            .post(format!("{base}/_sod/config"))
            .json(&serde_json::json!({
                "webdav_assets": { "enabled": false },
                "s3_assets": s3_cfg
            }))
            .send()
            .await
            .unwrap();
        let s3_fetch = client
            .get(format!("{base}/production/Notations/999/1.enc"))
            .send()
            .await
            .unwrap();
        assert_eq!(s3_fetch.status(), 200);
        assert_eq!(s3_fetch.bytes().await.unwrap().as_ref(), b"s3-chart-999");

        // 4. MySQL DDL completeness & syntax sanity (+ live MySQL if SOD_TEST_MYSQL_URL is set)
        let ddls = sod_core::db::mysql_schema_ddl();
        assert!(ddls.len() >= 35, "expected >=35 DDL statements, got {}", ddls.len());
        let joined = ddls.join("\n");
        for tbl in [
            "kv_state",
            "accounts",
            "hash_user_id",
            "user_objects",
            "user_kv",
            "friends",
            "circles",
            "circle_members",
            "asset_zip_index",
            "asset_cache_lru",
            "custom_charts",
            "custom_events",
            "custom_event_progress",
            "web_users",
            "web_user_game_bindings",
            "announcements",
            "login_bonuses",
            "user_login_bonus_progress",
            "cdkeys",
            "cdkey_redemptions",
            "web_shop_offers",
            "web_shop_claims",
            "gacha_histories",
            "gacha_user_state",
            "league_seasons",
            "league_scores",
            "audition_clear_parties",
            "masterdata_patches",
            "circle_chats",
            "circle_read_state",
            "circle_activity_logs",
            "circle_invites",
            "circle_requests",
            "multi_rooms",
            "multi_room_members",
            "user_photos",
            "user_albums",
            "developer_applications",
            "developer_api_keys",
            "user_custom_chart_pushes",
        ] {
            assert!(
                joined.contains(&format!("CREATE TABLE IF NOT EXISTS {tbl} ")),
                "missing MySQL DDL for {tbl}"
            );
        }
        for stmt in ddls {
            let trimmed = stmt.trim();
            assert!(trimmed.starts_with("CREATE TABLE IF NOT EXISTS "));
            assert!(
                trimmed.contains("ENGINE=InnoDB")
                    && trimmed.ends_with("DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci"),
                "unexpected DDL ending: {trimmed}"
            );
            let opens = trimmed.chars().filter(|&c| c == '(').count();
            let closes = trimmed.chars().filter(|&c| c == ')').count();
            assert_eq!(opens, closes, "unbalanced parens in DDL: {trimmed}");
        }

        if let Ok(mysql_url) = std::env::var("SOD_TEST_MYSQL_URL") {
            if !mysql_url.trim().is_empty() {
                let mut mcfg = AppConfig::default_with_data_dir(&dir);
                mcfg.database_url = mysql_url;
                let mdb = sod_core::db::Db::open_with_config(&mcfg).unwrap();
                let uid = mdb.create_account("mysql_test_cred", "Android", 100).unwrap();
                assert!(uid > 0);
                let _ = mdb.delete_account_completely(uid);
            }
        }
    });

    engine.stop_server();
    let _ = std::fs::remove_dir_all(&dir);
}

fn build_test_pcm16_wav(sample_rate: u32, num_samples: usize) -> Vec<u8> {
    let channels: u16 = 1;
    let bits_per_sample: u16 = 16;
    let byte_rate = sample_rate * u32::from(channels) * u32::from(bits_per_sample / 8);
    let block_align = channels * (bits_per_sample / 8);
    let data_size = (num_samples * 2) as u32;
    let mut buf = Vec::with_capacity(44 + data_size as usize);
    buf.extend_from_slice(b"RIFF");
    buf.extend_from_slice(&(36 + data_size).to_le_bytes());
    buf.extend_from_slice(b"WAVEfmt ");
    buf.extend_from_slice(&16u32.to_le_bytes());
    buf.extend_from_slice(&1u16.to_le_bytes());
    buf.extend_from_slice(&channels.to_le_bytes());
    buf.extend_from_slice(&sample_rate.to_le_bytes());
    buf.extend_from_slice(&byte_rate.to_le_bytes());
    buf.extend_from_slice(&block_align.to_le_bytes());
    buf.extend_from_slice(&bits_per_sample.to_le_bytes());
    buf.extend_from_slice(b"data");
    buf.extend_from_slice(&data_size.to_le_bytes());
    for i in 0..num_samples {
        let sample: i16 = if (i / 32) % 2 == 0 { 1200 } else { -1200 };
        buf.extend_from_slice(&sample.to_le_bytes());
    }
    buf
}

#[test]
fn step2_web_admin_role_open_api_privacy_and_chart_push() {
    use serde_json::Value;
    let dir = temp_dir("step2_all");
    let mut cfg = AppConfig::default_with_data_dir(&dir);
    cfg.http_port = 0;
    cfg.https_port = 0;
    cfg.realtime_port = 0;
    cfg.admin_token = "step2-admin-secret".to_string();
    cfg.player_portal.allow_chart_submissions = true;

    let engine = SodEngine::init_with_config(cfg).unwrap();
    let (http_p, _, _) = engine.start_server().unwrap();
    let base = format!("http://127.0.0.1:{http_p}");

    engine.rt.block_on(async {
        let client = reqwest::Client::new();
        let (uid, game_jwt, hash_uid) =
            create_and_auth_game_user(&client, &base, Some("step2-admin-secret"), "Step2Player")
                .await;
        call_mp_post(
            &client,
            &base,
            "/api/Account/RegisterTakeOverPassword",
            Some(&game_jwt),
            Some("RegisterTakeOverPasswordPayload"),
            serde_json::json!({ "password": "step2pass" }),
        )
        .await;

        let (wid, web_jwt) = register_web_portal_user(&client, &base, "step2dev", "pass1234").await;
        let bind_resp: Value = client
            .post(format!("{base}/_player/bindings/link"))
            .header("Authorization", format!("Bearer {web_jwt}"))
            .json(&serde_json::json!({ "linkage_code": hash_uid, "password": "step2pass" }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(bind_resp["ok"], true);

        // 1. Web Admin Role assignment & enforcement
        let denied = client
            .get(format!("{base}/_sod/status"))
            .header("Authorization", format!("Bearer {web_jwt}"))
            .send()
            .await
            .unwrap();
        assert_eq!(denied.status(), 403);

        let promote = client
            .post(format!("{base}/_sod/web-users/{wid}/role"))
            .header("X-Admin-Token", "step2-admin-secret")
            .json(&serde_json::json!({ "role": "admin" }))
            .send()
            .await
            .unwrap();
        assert_eq!(promote.status(), 200);

        let allowed_check: Value = client
            .get(format!("{base}/_sod/auth/check"))
            .header("Authorization", format!("Bearer {web_jwt}"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(allowed_check["ok"], true);
        assert_eq!(allowed_check["mode"], "web_admin");

        // Disable while admin -> 403, then re-enable and demote to player -> 403
        let toggle_dis = client
            .post(format!("{base}/_sod/web-users/{wid}/toggle-disable"))
            .header("X-Admin-Token", "step2-admin-secret")
            .json(&serde_json::json!({ "disabled": true }))
            .send()
            .await
            .unwrap();
        assert_eq!(toggle_dis.status(), 200);
        let disabled_check = client
            .get(format!("{base}/_sod/status"))
            .header("Authorization", format!("Bearer {web_jwt}"))
            .send()
            .await
            .unwrap();
        assert_eq!(disabled_check.status(), 403);
        let toggle_en = client
            .post(format!("{base}/_sod/web-users/{wid}/toggle-disable"))
            .header("X-Admin-Token", "step2-admin-secret")
            .json(&serde_json::json!({ "disabled": false }))
            .send()
            .await
            .unwrap();
        assert_eq!(toggle_en.status(), 200);

        let demote = client
            .post(format!("{base}/_sod/web-users/{wid}/role"))
            .header("X-Admin-Token", "step2-admin-secret")
            .json(&serde_json::json!({ "role": "player" }))
            .send()
            .await
            .unwrap();
        assert_eq!(demote.status(), 200);

        let denied_again = client
            .get(format!("{base}/_sod/status"))
            .header("Authorization", format!("Bearer {web_jwt}"))
            .send()
            .await
            .unwrap();
        assert_eq!(denied_again.status(), 403);

        // 2. Developer Open API & User Privacy Opt-In
        let apply_resp: Value = client
            .post(format!("{base}/_player/developer/apply"))
            .header("Authorization", format!("Bearer {web_jwt}"))
            .json(&serde_json::json!({
                "app_name": "Step2ScoreViewer",
                "description": "Integration test app",
                "contact": "dev@example.com",
                "requested_scopes": ["profile", "scores", "box"]
            }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(apply_resp["ok"], true);
        let app_id = apply_resp["application"]["id"].as_i64().unwrap();

        let approve_app: Value = client
            .post(format!("{base}/_sod/developers/applications/{app_id}/approve"))
            .header("X-Admin-Token", "step2-admin-secret")
            .json(&serde_json::json!({
                "review_note": "approved for test",
                "scopes": "profile",
                "rate_limit_per_min": 5
            }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(approve_app["ok"], true);
        assert_eq!(approve_app["status"], "approved");

        let key_resp: Value = client
            .post(format!("{base}/_player/developer/keys"))
            .header("Authorization", format!("Bearer {web_jwt}"))
            .json(&serde_json::json!({ "app_id": app_id, "name": "CI Key" }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(key_resp["ok"], true);
        let key_id = key_resp["key_id"].as_i64().unwrap();
        let api_key = key_resp["api_key"].as_str().unwrap().to_string();
        assert!(api_key.starts_with("sod_dev_"));

        let ping: Value = client
            .get(format!("{base}/open/v1/ping"))
            .header("X-Api-Key", &api_key)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(ping["ok"], true);
        assert_eq!(ping["app_id"], app_id);

        // Default privacy opt-in is disabled -> 403 THIRD_PARTY_ACCESS_DENIED
        let denied_open = client
            .get(format!("{base}/open/v1/users/{hash_uid}/summary"))
            .header("X-Api-Key", &api_key)
            .send()
            .await
            .unwrap();
        assert_eq!(denied_open.status(), 403);
        let denied_body: Value = denied_open.json().await.unwrap();
        assert_eq!(denied_body["code"], "THIRD_PARTY_ACCESS_DENIED");

        // Opt-in to profile + scores (NOT box)
        let priv_resp: Value = client
            .post(format!("{base}/_player/me/privacy"))
            .header("Authorization", format!("Bearer {web_jwt}"))
            .json(&serde_json::json!({
                "allow_third_party_read": true,
                "scopes": ["profile", "scores"]
            }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(priv_resp["ok"], true);
        assert_eq!(priv_resp["allow_third_party_read"], true);

        let open_sum = client
            .get(format!("{base}/open/v1/users/{hash_uid}/summary"))
            .header("X-Api-Key", &api_key)
            .send()
            .await
            .unwrap();
        assert_eq!(open_sum.status(), 200);
        assert_eq!(
            open_sum
                .headers()
                .get("access-control-allow-origin")
                .and_then(|v| v.to_str().ok()),
            Some("*")
        );
        let sum_json: Value = open_sum.json().await.unwrap();
        assert_eq!(sum_json["ok"], true);
        assert_eq!(sum_json["user_id"], uid);

        let open_scores_denied = client
            .get(format!("{base}/open/v1/users/{hash_uid}/scores"))
            .header("X-Api-Key", &api_key)
            .send()
            .await
            .unwrap();
        assert_eq!(open_scores_denied.status(), 403);
        let scores_err: Value = open_scores_denied.json().await.unwrap();
        assert_eq!(scores_err["code"], "INSUFFICIENT_SCOPE");

        // Trigger rate limit (rate_limit_per_min = 5; 3 calls already made -> 2 more succeed, 6th returns 429)
        for _ in 0..2 {
            let _ = client
                .get(format!("{base}/open/v1/ping"))
                .header("X-Api-Key", &api_key)
                .send()
                .await
                .unwrap();
        }
        let rate_limited = client
            .get(format!("{base}/open/v1/ping"))
            .header("X-Api-Key", &api_key)
            .send()
            .await
            .unwrap();
        assert_eq!(rate_limited.status(), 429);

        // Revoke key -> 401 on /open/v1/ping
        let revoke_key: Value = client
            .delete(format!("{base}/_player/developer/keys/{key_id}"))
            .header("Authorization", format!("Bearer {web_jwt}"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(revoke_key["ok"], true);
        let ping_revoked = client
            .get(format!("{base}/open/v1/ping"))
            .header("X-Api-Key", &api_key)
            .send()
            .await
            .unwrap();
        assert_eq!(ping_revoked.status(), 401);

        // 3. Custom Chart Audio -> Criware (.acb + .awb), Public CORS, & Targeted Push
        use base64::Engine as _;
        let wav_b64 = base64::engine::general_purpose::STANDARD
            .encode(build_test_pcm16_wav(44100, 2048));
        let submit_resp: Value = client
            .post(format!("{base}/_player/me/charts/submit"))
            .header("Authorization", format!("Bearer {web_jwt}"))
            .json(&serde_json::json!({
                "music_id": 9101,
                "difficulty": 4,
                "title": "Step2 Custom Song",
                "level": 28,
                "content": "#BPM 150\n1.0 tap 1\n",
                "audio_base64": wav_b64,
                "audio_filename": "song.wav"
            }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(submit_resp["ok"], true);
        assert_eq!(submit_resp["approval_status"], "pending");
        let chart_id = submit_resp["id"].as_i64().unwrap();

        // Unapproved chart must NOT be served via public chart/audio or /production/cri-assets/
        let pending_raw = client
            .get(format!("{base}/_player/public/charts/{chart_id}/raw"))
            .send()
            .await
            .unwrap();
        assert_ne!(pending_raw.status(), 200);
        let pending_cri = client
            .get(format!("{base}/production/cri-assets/Android/1.0/Music_9101.acb"))
            .send()
            .await
            .unwrap();
        assert_ne!(pending_cri.status(), 200);

        let approve_chart: Value = client
            .post(format!("{base}/_sod/custom-charts/{chart_id}/approve"))
            .header("X-Admin-Token", "step2-admin-secret")
            .json(&serde_json::json!({}))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(approve_chart["ok"], true);

        let pub_raw = client
            .get(format!("{base}/_player/public/charts/{chart_id}/raw"))
            .send()
            .await
            .unwrap();
        assert_eq!(pub_raw.status(), 200);
        assert_eq!(
            pub_raw
                .headers()
                .get("access-control-allow-origin")
                .and_then(|v| v.to_str().ok()),
            Some("*")
        );
        assert!(pub_raw.text().await.unwrap().contains("#BPM 150"));

        let pub_audio = client
            .get(format!("{base}/_player/public/charts/{chart_id}/audio"))
            .send()
            .await
            .unwrap();
        assert_eq!(pub_audio.status(), 200);
        assert_eq!(
            pub_audio
                .headers()
                .get("access-control-allow-origin")
                .and_then(|v| v.to_str().ok()),
            Some("*")
        );
        assert!(!pub_audio.bytes().await.unwrap().is_empty());

        let acb_resp = client
            .get(format!("{base}/_sod/custom-charts/{chart_id}/audio?kind=acb"))
            .header("X-Admin-Token", "step2-admin-secret")
            .send()
            .await
            .unwrap();
        assert_eq!(acb_resp.status(), 200);
        let acb_bytes = acb_resp.bytes().await.unwrap();
        assert!(acb_bytes.starts_with(b"@UTF"));

        let awb_resp = client
            .get(format!("{base}/_sod/custom-charts/{chart_id}/audio?kind=awb"))
            .header("X-Admin-Token", "step2-admin-secret")
            .send()
            .await
            .unwrap();
        assert_eq!(awb_resp.status(), 200);
        let awb_bytes = awb_resp.bytes().await.unwrap();
        assert!(awb_bytes.starts_with(b"AFS2"));

        let prod_acb = client
            .get(format!("{base}/production/cri-assets/Android/1.0/Music_9101.acb"))
            .send()
            .await
            .unwrap();
        assert_eq!(prod_acb.status(), 200);
        assert!(prod_acb.bytes().await.unwrap().starts_with(b"@UTF"));

        let prod_awb = client
            .get(format!("{base}/production/cri-assets/Android/1.0/Music_9101.awb"))
            .send()
            .await
            .unwrap();
        assert_eq!(prod_awb.status(), 200);
        assert!(prod_awb.bytes().await.unwrap().starts_with(b"AFS2"));

        // Create second game account and assert push ONLY unlocks music 9101 on targeted uid
        let (other_uid, _, _) =
            create_and_auth_game_user(&client, &base, Some("step2-admin-secret"), "OtherUser").await;

        // Targeted chart push
        let push_resp: Value = client
            .post(format!("{base}/_player/me/charts/{chart_id}/push"))
            .header("Authorization", format!("Bearer {web_jwt}"))
            .json(&serde_json::json!({ "game_user_id": uid }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(push_resp["ok"], true);
        assert_eq!(push_resp["music_id"], 9101);
        assert!(engine
            .state
            .db
            .get_user_objects(uid, "Music")
            .unwrap()
            .iter()
            .any(|m| m.get("musicMasterId").and_then(|v| v.as_i64()) == Some(9101)));
        assert!(!engine
            .state
            .db
            .get_user_objects(other_uid, "Music")
            .unwrap()
            .iter()
            .any(|m| m.get("musicMasterId").and_then(|v| v.as_i64()) == Some(9101)));

        let pushed_list: Value = client
            .get(format!("{base}/_player/me/charts/pushed"))
            .header("Authorization", format!("Bearer {web_jwt}"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(pushed_list["ok"], true);
        assert!(pushed_list["pushes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["chart_id"] == chart_id && p["game_user_id"] == uid));

        let unpush: Value = client
            .delete(format!(
                "{base}/_player/me/charts/{chart_id}/push?game_user_id={uid}"
            ))
            .header("Authorization", format!("Bearer {web_jwt}"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(unpush["ok"], true);
        assert_eq!(unpush["removed"], true);
    });

    engine.stop_server();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn step3_no_guest_totp_takeover_and_save_import() {
    use serde_json::Value;
    let dir = temp_dir("step3_totp");
    let mut cfg = AppConfig::default_with_data_dir(&dir);
    cfg.http_port = 0;
    cfg.https_port = 0;
    cfg.realtime_port = 0;
    cfg.admin_token = "step3-admin-secret".to_string();
    cfg.require_web_takeover_login = true;

    let engine = SodEngine::init_with_config(cfg).unwrap();
    let (http_p, _, _) = engine.start_server().unwrap();
    let base = format!("http://127.0.0.1:{http_p}");

    engine.rt.block_on(async {
        let client = reqwest::Client::new();

        // 1. public/info exposes require_web_takeover_login = true
        let pub_info: Value = client
            .get(format!("{base}/_player/public/info"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(pub_info["require_web_takeover_login"], true);

        // 2. Guest registration via /api/Account/Register returns maintenance prompt (403 + X-Maintenance) when require_web_takeover_login = true
        let reg_wire = to_wire_model(
            "RegisterPayload",
            &serde_json::json!({ "name": "BlockedGuest" }),
            Schema::get(),
        );
        let reg_resp = client
            .post(format!("{base}/api/Account/Register"))
            .header("Content-Type", "application/x-msgpack")
            .body(pack_mp(&reg_wire))
            .send()
            .await
            .unwrap();
        assert_eq!(reg_resp.status(), 403);
        assert_eq!(
            reg_resp
                .headers()
                .get("X-Maintenance")
                .and_then(|v| v.to_str().ok()),
            Some("1")
        );
        let reg_msg_b64 = reg_resp
            .headers()
            .get("X-Maintenance-Message")
            .and_then(|v| v.to_str().ok())
            .unwrap()
            .to_string();
        use base64::Engine as _;
        let reg_msg = String::from_utf8(
            base64::engine::general_purpose::STANDARD
                .decode(reg_msg_b64)
                .unwrap(),
        )
        .unwrap();
        assert!(reg_msg.contains("注册"));
        assert!(reg_msg.contains("建立新游戏档案"));
        assert!(reg_msg.contains("引继码"));
        assert!(reg_msg.contains("データ連携"));
        assert!(reg_msg.contains("http"));

        let set_url_resp: Value = client
            .post(format!("{base}/_sod/config"))
            .header("X-Admin-Token", "step3-admin-secret")
            .json(&serde_json::json!({
                "player_portal": { "public_portal_url": "https://portal.example.com" }
            }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(set_url_resp["ok"], true);
        let reg_resp2 = client
            .post(format!("{base}/api/Account/Register"))
            .header("Content-Type", "application/x-msgpack")
            .body(pack_mp(&reg_wire))
            .send()
            .await
            .unwrap();
        assert_eq!(reg_resp2.status(), 403);
        let reg_msg2_b64 = reg_resp2
            .headers()
            .get("X-Maintenance-Message")
            .and_then(|v| v.to_str().ok())
            .unwrap()
            .to_string();
        let reg_msg2 = String::from_utf8(
            base64::engine::general_purpose::STANDARD
                .decode(reg_msg2_b64)
                .unwrap(),
        )
        .unwrap();
        assert!(reg_msg2.contains("https://portal.example.com"));

        // 3. Web user creates a bound game account & fetches 10-min (600s) 6-digit TOTP takeover code
        let (_wid1, web_jwt1) =
            register_web_portal_user(&client, &base, "totpplayer1", "pass1234").await;
        let created: Value = client
            .post(format!("{base}/_player/bindings/create-game-account"))
            .header("Authorization", format!("Bearer {web_jwt1}"))
            .json(&serde_json::json!({ "name": "TotpStar" }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(created["ok"], true);
        let gid1 = created["game_user_id"].as_i64().unwrap();
        let linkage1 = created["linkage_code"].as_str().unwrap().to_string();
        let totp1 = created["totp_code"].as_str().unwrap().to_string();
        assert_eq!(totp1.len(), 8);
        assert!(totp1.bytes().all(|b| b.is_ascii_digit()));
        assert_eq!(created["period_seconds"], 600);
        assert!(created["remaining_seconds"].as_i64().unwrap() >= 1);

        let fetched: Value = client
            .get(format!("{base}/_player/bindings/{gid1}/takeover-code"))
            .header("Authorization", format!("Bearer {web_jwt1}"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(fetched["ok"], true);
        assert_eq!(fetched["linkage_code"], linkage1);
        assert_eq!(fetched["period_seconds"], 600);
        let live_totp = fetched["totp_code"].as_str().unwrap().to_string();
        assert_eq!(live_totp.len(), 8);

        // 4. In-game GetTakeOverAccount rejects wrong TOTP and accepts valid 8-digit TOTP with full 5-field result
        let (_, _, tk_bad, _) = call_mp_post(
            &client,
            &base,
            "/api/Account/GetTakeOverAccount",
            None,
            Some("TakeOverAccountPayload"),
            serde_json::json!({ "linkage_code": linkage1, "password": "00000000" }),
        )
        .await;
        if let Some(arr) = tk_bad.as_array() {
            if let Some(ok_v) = arr.first().and_then(|v| v.as_bool()) {
                assert!(!ok_v);
            }
        }

        let (st_tk, _faults_tk, tk_ok, _) = call_mp_post(
            &client,
            &base,
            "/api/Account/GetTakeOverAccount",
            None,
            Some("TakeOverAccountPayload"),
            serde_json::json!({ "linkage_code": linkage1, "password": live_totp }),
        )
        .await;
        assert_eq!(st_tk, 200);
        let tk_arr = tk_ok.as_array().unwrap();
        assert_eq!(tk_arr[0].as_bool(), Some(true));
        assert_eq!(tk_arr[1].as_str(), Some(linkage1.as_str()));
        assert_eq!(tk_arr[2].as_str(), Some("TotpStar"));
        assert!(tk_arr[3].as_i64().unwrap_or(0) >= 1);
        let login_token = tk_arr[4].as_str().unwrap();
        assert!(!login_token.is_empty());

        // 5. login-with-takeover signs in directly for already-bound account
        let lwt_bound: Value = client
            .post(format!("{base}/_player/auth/login-with-takeover"))
            .json(&serde_json::json!({
                "linkage_code": linkage1,
                "takeover_password": live_totp
            }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(lwt_bound["ok"], true);
        assert!(lwt_bound["token"].as_str().unwrap().len() > 10);

        // 6. Live-toggle require_web_takeover_login = false via /_sod/config -> guest register succeeds -> unbound guest upgrades via login-with-takeover + register
        let toggle_off: Value = client
            .post(format!("{base}/_sod/config"))
            .header("X-Admin-Token", "step3-admin-secret")
            .json(&serde_json::json!({ "require_web_takeover_login": false }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(toggle_off["ok"], true);

        let (_guest_uid, guest_jwt, guest_hash) =
            create_and_auth_game_user(&client, &base, Some("step3-admin-secret"), "LegacyGuest")
                .await;
        let (_, _, reg_tk_unbound, _) = call_mp_post(
            &client,
            &base,
            "/api/Account/RegisterTakeOverPassword",
            Some(&guest_jwt),
            Some("RegisterTakeOverPasswordPayload"),
            serde_json::json!({ "password": "legacy99" }),
        )
        .await;
        let tk_unbound_decoded = from_wire_model("TakeOverCodeResult", &reg_tk_unbound, Schema::get());
        assert_eq!(tk_unbound_decoded["is_success"], true);
        assert_eq!(tk_unbound_decoded["linkage_code"], guest_hash);

        // Guest takeover password cannot be used to bind a new game device even before Web binding
        let (_, _, guest_device_tk, _) = call_mp_post(
            &client,
            &base,
            "/api/Account/GetTakeOverAccount",
            None,
            Some("TakeOverAccountPayload"),
            serde_json::json!({ "linkage_code": guest_hash, "password": "legacy99" }),
        )
        .await;
        assert_eq!(
            guest_device_tk
                .as_array()
                .and_then(|a| a.first())
                .and_then(|v| v.as_bool()),
            Some(false)
        );

        let lwt_unbound: Value = client
            .post(format!("{base}/_player/auth/login-with-takeover"))
            .json(&serde_json::json!({
                "linkage_code": guest_hash,
                "takeover_password": "legacy99"
            }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(lwt_unbound["ok"], false);
        assert_eq!(lwt_unbound["needs_web_registration"], true);
        assert_eq!(lwt_unbound["name"], "LegacyGuest");

        let reg_with_guest: Value = client
            .post(format!("{base}/_player/auth/register"))
            .json(&serde_json::json!({
                "username": "migratedguest",
                "password": "webpass123",
                "linkage_code": guest_hash,
                "takeover_password": "legacy99"
            }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(reg_with_guest["ok"], true);
        let migrated_jwt = reg_with_guest["token"].as_str().unwrap().to_string();

        // After Web binding, legacy99 stays revoked & bound guest cannot call RegisterTakeOverPassword in-game
        let (_, _, guest_device_after, _) = call_mp_post(
            &client,
            &base,
            "/api/Account/GetTakeOverAccount",
            None,
            Some("TakeOverAccountPayload"),
            serde_json::json!({ "linkage_code": guest_hash, "password": "legacy99" }),
        )
        .await;
        assert_eq!(
            guest_device_after
                .as_array()
                .and_then(|a| a.first())
                .and_then(|v| v.as_bool()),
            Some(false)
        );
        let (_, faults_tk_bound, reg_tk_bound, _) = call_mp_post(
            &client,
            &base,
            "/api/Account/RegisterTakeOverPassword",
            Some(&guest_jwt),
            Some("RegisterTakeOverPasswordPayload"),
            serde_json::json!({ "password": "newgame99" }),
        )
        .await;
        let tk_bound_decoded = from_wire_model("TakeOverCodeResult", &reg_tk_bound, Schema::get());
        assert_eq!(tk_bound_decoded["is_success"], false);
        assert!(faults_tk_bound.iter().any(|f| {
            from_wire_model("Fault", f, Schema::get())["error_code"] == "TAKEOVER_MANAGED_BY_WEB"
        }));

        // 7. Export save JSON from player 1; migrated_jwt already owns 1 account so gets 409, fresh web user succeeds
        let save_bundle: Value = client
            .get(format!("{base}/_player/me/export?format=json"))
            .header("Authorization", format!("Bearer {web_jwt1}"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();

        let dup_import = client
            .post(format!("{base}/_player/bindings/import-save"))
            .header("Authorization", format!("Bearer {migrated_jwt}"))
            .json(&serde_json::json!({ "save_json": save_bundle }))
            .send()
            .await
            .unwrap();
        assert_eq!(dup_import.status(), 409);

        let (_wid_imp, importer_jwt) =
            register_web_portal_user(&client, &base, "importeruser", "pass1234").await;
        let imported: Value = client
            .post(format!("{base}/_player/bindings/import-save"))
            .header("Authorization", format!("Bearer {importer_jwt}"))
            .json(&serde_json::json!({ "save_json": save_bundle }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(imported["ok"], true);
        let imported_gid = imported["game_user_id"].as_i64().unwrap();
        assert_ne!(imported_gid, gid1);
        assert!(!imported["linkage_code"].as_str().unwrap().is_empty());
    });

    engine.stop_server();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn sensitive_words_takeover_password_and_announcement_images_flow() {
    use base64::Engine as _;
    use serde_json::Value;

    let dir = temp_dir("sw_tk_ann_flow");
    let mut cfg = AppConfig::default_with_data_dir(&dir);
    cfg.http_port = 0;
    cfg.https_port = 0;
    cfg.realtime_port = 0;
    cfg.admin_token = "flow-admin-secret".to_string();

    let engine = SodEngine::init_with_config(cfg).unwrap();
    let (http_p, _, _) = engine.start_server().unwrap();
    let base = format!("http://127.0.0.1:{http_p}");

    engine.rt.block_on(async {
        let client = reqwest::Client::new();
        let adm = "flow-admin-secret";
        let schema = Schema::get();

        // 1. Sensitive words: enable + reject + custom/whitelist + .txt import/export + test + mask
        let sw_enable: Value = client
            .post(format!("{base}/_sod/config"))
            .header("X-Admin-Token", adm)
            .json(&serde_json::json!({
                "sensitive_word_filter": {
                    "enabled": true,
                    "action": "reject",
                    "enable_builtin_cn_lexicon": true
                }
            }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(sw_enable["ok"], true);

        let add_custom: Value = client
            .post(format!("{base}/_sod/sensitive-words/words"))
            .header("X-Admin-Token", adm)
            .json(&serde_json::json!({
                "list": "custom",
                "mode": "add",
                "words": ["BadTestWord"]
            }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(add_custom["ok"], true);

        let test_hit: Value = client
            .post(format!("{base}/_sod/sensitive-words/test"))
            .header("X-Admin-Token", adm)
            .json(&serde_json::json!({ "text": "hello BadTestWord world" }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(test_hit["hit"], true);

        let reg_blocked = client
            .post(format!("{base}/_player/auth/register"))
            .json(&serde_json::json!({
                "username": "cleanname1",
                "display_name": "BadTestWordUser",
                "password": "password123"
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(reg_blocked.status(), 400);

        let whitelist_add: Value = client
            .post(format!("{base}/_sod/sensitive-words/words"))
            .header("X-Admin-Token", adm)
            .json(&serde_json::json!({
                "list": "whitelist",
                "mode": "add",
                "words": ["BadTestWord"]
            }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(whitelist_add["ok"], true);

        let test_white: Value = client
            .post(format!("{base}/_sod/sensitive-words/test"))
            .header("X-Admin-Token", adm)
            .json(&serde_json::json!({ "text": "hello BadTestWord world" }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(test_white["hit"], false);

        let import_txt: Value = client
            .post(format!("{base}/_sod/sensitive-words/import-file"))
            .header("X-Admin-Token", adm)
            .json(&serde_json::json!({ "content": "FileBanToken\n", "append": false }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(import_txt["ok"], true);
        let export_txt = client
            .get(format!("{base}/_sod/sensitive-words/export-file"))
            .header("X-Admin-Token", adm)
            .send()
            .await
            .unwrap()
            .text()
            .await
            .unwrap();
        assert!(export_txt.contains("FileBanToken"));

        // Switch to mask mode & verify game user profile edit masks FileBanToken
        client
            .post(format!("{base}/_sod/config"))
            .header("X-Admin-Token", adm)
            .json(&serde_json::json!({
                "sensitive_word_filter": { "action": "mask" }
            }))
            .send()
            .await
            .unwrap();
        let (_wid, web_jwt) =
            register_web_portal_user(&client, &base, "cleanwebuser", "password123").await;
        let acc_created: Value = client
            .post(format!("{base}/_player/bindings/create-game-account"))
            .header("Authorization", format!("Bearer {web_jwt}"))
            .json(&serde_json::json!({ "name": "StarActor" }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let gid = acc_created["game_user_id"].as_i64().unwrap();
        let linkage = acc_created["linkage_code"].as_str().unwrap().to_string();

        let prof_upd: Value = client
            .post(format!("{base}/_player/me/profile"))
            .header("Authorization", format!("Bearer {web_jwt}"))
            .json(&serde_json::json!({ "introduction": "Hi FileBanToken!" }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(prof_upd["ok"], true);
        let sum_after: Value = client
            .get(format!("{base}/_player/me/summary"))
            .header("Authorization", format!("Bearer {web_jwt}"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let intro = sum_after["profile"]["introduction"].as_str().unwrap_or("");
        assert!(!intro.contains("FileBanToken"));
        assert!(intro.contains('*'));

        // 2. Admin & player takeover code (8-digit TOTP) + 8-16 alphanumeric static takeover password
        let adm_tk: Value = client
            .get(format!("{base}/_sod/users/{gid}/takeover-code"))
            .header("X-Admin-Token", adm)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(adm_tk["ok"], true);
        assert_eq!(adm_tk["totp_code"].as_str().unwrap().len(), 8);

        let short_pw = client
            .post(format!("{base}/_sod/users/{gid}/takeover-password"))
            .header("X-Admin-Token", adm)
            .json(&serde_json::json!({ "password": "abc" }))
            .send()
            .await
            .unwrap();
        assert_eq!(short_pw.status(), 400);

        let gen_pw: Value = client
            .post(format!("{base}/_sod/users/{gid}/takeover-password"))
            .header("X-Admin-Token", adm)
            .json(&serde_json::json!({}))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(gen_pw["ok"], true);
        let auto_pw = gen_pw["static_password"].as_str().unwrap().to_string();
        assert_eq!(auto_pw.len(), 8);
        assert!(auto_pw.bytes().all(|b| b.is_ascii_alphanumeric()));

        let player_set: Value = client
            .post(format!("{base}/_player/bindings/{gid}/takeover-password"))
            .header("Authorization", format!("Bearer {web_jwt}"))
            .json(&serde_json::json!({ "password": "WebStatic88" }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(player_set["ok"], true);
        assert_eq!(player_set["static_password"], "WebStatic88");

        let (st_dev, _, dev_tk, _) = call_mp_post(
            &client,
            &base,
            "/api/Account/GetTakeOverAccount",
            None,
            Some("TakeOverAccountPayload"),
            serde_json::json!({ "linkage_code": linkage, "password": "WebStatic88" }),
        )
        .await;
        assert_eq!(st_dev, 200);
        assert_eq!(dev_tk.as_array().and_then(|a| a.first()).and_then(|v| v.as_bool()), Some(true));

        // 3. Static media upload -> /static/<file> + announcement toggle/pin + Markdown->JSON body with Element:6 + ASTC .astc.gz
        let mut png_bytes = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut png_bytes, 6, 6);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let mut writer = enc.write_header().unwrap();
            let pixels = [200u8, 80, 120, 255].repeat(36);
            writer.write_image_data(&pixels).unwrap();
        }
        let b64 = base64::engine::general_purpose::STANDARD.encode(&png_bytes);
        let up_media: Value = client
            .post(format!("{base}/_sod/static-media"))
            .header("X-Admin-Token", adm)
            .json(&serde_json::json!({ "name": "hero_banner.JPG", "data_base64": b64 }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(up_media["ok"], true);
        assert!(up_media["astc_gz_size_bytes"].as_u64().unwrap_or(0) > 16);
        assert_eq!(client.get(format!("{base}/static/hero_banner.JPG")).send().await.unwrap().status(), 200);
        assert_eq!(
            client
                .get(format!("{base}/production/static-assets/Resources/Textures/Banners/hero_banner.png"))
                .send()
                .await
                .unwrap()
                .status(),
            200
        );
        let astc_resp = client
            .get(format!("{base}/production/static-assets/Resources/Textures/Banners/hero_banner.astc.gz"))
            .send()
            .await
            .unwrap();
        assert_eq!(astc_resp.status(), 200);
        let astc_gz_bytes = astc_resp.bytes().await.unwrap();
        let mut gz_dec = flate2::read::GzDecoder::new(&astc_gz_bytes[..]);
        let mut astc_raw = Vec::new();
        std::io::Read::read_to_end(&mut gz_dec, &mut astc_raw).unwrap();
        assert_eq!(&astc_raw[..7], &[0x13, 0xAB, 0xA1, 0x5C, 6, 6, 1]);

        let ann_res: Value = client
            .post(format!("{base}/_sod/announcements"))
            .header("X-Admin-Token", adm)
            .json(&serde_json::json!({
                "title": "Image Notice",
                "banner_path": "/static/hero_banner.JPG",
                "body": "Intro text\n\n![hero](/static/hero_banner.JPG)\n",
                "notification_tab_category": 1,
                "notification_category": 2,
                "enabled": true
            }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let ann_id = ann_res["id"].as_i64().unwrap();

        let pin_res: Value = client
            .post(format!("{base}/_sod/announcements/{ann_id}/pin"))
            .header("X-Admin-Token", adm)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert!(pin_res["announcement"]["sort_order"].as_i64().unwrap() < 0);

        let (_, _, detail_mp, _) = call_mp_post(
            &client,
            &base,
            &format!("/api/Home/GetNotificationsAsync/{ann_id}"),
            Some(dev_tk.as_array().unwrap()[4].as_str().unwrap()),
            None,
            serde_json::json!({}),
        )
        .await;
        let detail = from_wire_model("NotificationContentResult", &detail_mp, schema);
        assert_eq!(detail["banner_path"], "hero_banner");
        let elems: Vec<Value> = serde_json::from_str(detail["body"].as_str().unwrap()).unwrap();
        assert_eq!(elems.len(), 2);
        assert_eq!(elems[0]["Element"], 4);
        assert_eq!(elems[1]["Element"], 6);
        assert_eq!(elems[1]["Data"], "hero_banner");

        let tog_res: Value = client
            .post(format!("{base}/_sod/announcements/{ann_id}/toggle"))
            .header("X-Admin-Token", adm)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(tog_res["announcement"]["enabled"], false);
    });

    engine.stop_server();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn device_login_management_and_revocation_flow() {
    use serde_json::Value;

    let dir = temp_dir("dev_mgmt_flow");
    let mut cfg = AppConfig::default_with_data_dir(&dir);
    cfg.http_port = 0;
    cfg.https_port = 0;
    cfg.realtime_port = 0;
    cfg.admin_token = "dev-admin-secret".to_string();

    let engine = SodEngine::init_with_config(cfg).unwrap();
    let (http_p, _, _) = engine.start_server().unwrap();
    let base = format!("http://127.0.0.1:{http_p}");

    engine.rt.block_on(async {
        let client = reqwest::Client::new();
        let adm = "dev-admin-secret";
        let schema = Schema::get();

        let (_wid, web_jwt) =
            register_web_portal_user(&client, &base, "deviceowner", "pass1234").await;
        let created: Value = client
            .post(format!("{base}/_player/bindings/create-game-account"))
            .header("Authorization", format!("Bearer {web_jwt}"))
            .json(&serde_json::json!({ "name": "DeviceStar" }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let gid = created["game_user_id"].as_i64().unwrap();
        let linkage = created["linkage_code"].as_str().unwrap().to_string();
        let totp = created["totp_code"].as_str().unwrap().to_string();

        // 1. Log in 2 devices via GetTakeOverAccount + Authenticate
        let mut dev_tokens = Vec::new();
        let mut dev_sessions = Vec::new();
        for (ua, gv) in [("UnityPlayer-iPhone/1.0", "AppStore"), ("UnityPlayer-Pixel/1.0", "GooglePlay")] {
            let (_, _, tk_mp, _) = call_mp_post(
                &client,
                &base,
                "/api/Account/GetTakeOverAccount",
                None,
                Some("TakeOverAccountPayload"),
                serde_json::json!({ "linkage_code": linkage, "password": totp }),
            )
            .await;
            let login_tok = tk_mp.as_array().unwrap()[4].as_str().unwrap().to_string();

            let auth_wire = to_wire_model(
                "AuthenticatePayload",
                &serde_json::json!({ "login_token": login_tok, "game_version": gv }),
                schema,
            );
            let auth_resp = client
                .post(format!("{base}/api/Account/Authenticate"))
                .header("User-Agent", ua)
                .header("Content-Type", "application/x-msgpack")
                .body(pack_mp(&auth_wire))
                .send()
                .await
                .unwrap();
            let (_, _, auth_mp, _) = decode_common_resp(auth_resp).await;
            let sess_tok = from_wire_model("AuthenticateResult", &auth_mp, schema)["token"]
                .as_str()
                .unwrap()
                .to_string();
            assert!(!sess_tok.is_empty());
            dev_tokens.push(login_tok);
            dev_sessions.push(sess_tok);
        }

        // 2. Both devices appear on /_player/me/devices and /_sod/users/:id/devices
        let p_devs: Value = client
            .get(format!("{base}/_player/me/devices"))
            .header("Authorization", format!("Bearer {web_jwt}"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let devs_arr = p_devs["devices"].as_array().unwrap();
        assert_eq!(devs_arr.len(), 2);
        let did1 = devs_arr[0]["device_id"].as_str().unwrap().to_string();
        let did2 = devs_arr[1]["device_id"].as_str().unwrap().to_string();
        assert_ne!(did1, did2);

        let a_devs: Value = client
            .get(format!("{base}/_sod/users/{gid}/devices"))
            .header("X-Admin-Token", adm)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(a_devs["devices"].as_array().unwrap().len(), 2);

        // Identify which session token corresponds to did1
        let (idx1, idx2) = {
            let mut matched = None;
            for (i, d) in devs_arr.iter().enumerate() {
                if d["platform"].as_str() == Some("AppStore") {
                    matched = Some(i);
                }
            }
            if matched == Some(0) { (0, 1) } else { (1, 0) }
        };
        let target_did = devs_arr[matched_idx(devs_arr, "AppStore")]["device_id"]
            .as_str()
            .unwrap()
            .to_string();
        fn matched_idx(arr: &[Value], pf: &str) -> usize {
            arr.iter()
                .position(|d| d["platform"].as_str() == Some(pf))
                .unwrap_or(0)
        }
        let _ = idx1;
        let _ = idx2;

        // Rename target device
        let renamed: Value = client
            .post(format!("{base}/_player/me/devices/{target_did}/rename"))
            .header("Authorization", format!("Bearer {web_jwt}"))
            .json(&serde_json::json!({ "label": "My iPad Pro" }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert!(renamed["devices"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["device_id"] == target_did && d["label"] == "My iPad Pro"));

        // 3. Revoke device 0 (AppStore) -> active session gets 401 and Authenticate returns DEVICE_REVOKED, while device 1 stays active
        let rev1: Value = client
            .post(format!("{base}/_player/me/devices/{target_did}/revoke"))
            .header("Authorization", format!("Bearer {web_jwt}"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(rev1["ok"], true);

        let st_revoked_api = client
            .get(format!("{base}/api/data/user"))
            .header("Authorization", format!("Bearer {}", dev_sessions[0]))
            .send()
            .await
            .unwrap()
            .status();
        assert_eq!(st_revoked_api, 401);

        let st_other_api = client
            .get(format!("{base}/api/data/user"))
            .header("Authorization", format!("Bearer {}", dev_sessions[1]))
            .send()
            .await
            .unwrap()
            .status();
        assert_eq!(st_other_api, 200);

        let (_, faults_reauth, auth_rev_mp, _) = call_mp_post(
            &client,
            &base,
            "/api/Account/Authenticate",
            None,
            Some("AuthenticatePayload"),
            serde_json::json!({ "login_token": dev_tokens[0], "game_version": "AppStore" }),
        )
        .await;
        assert_eq!(
            from_wire_model("AuthenticateResult", &auth_rev_mp, schema)["token"],
            ""
        );
        assert!(faults_reauth.iter().any(|f| {
            from_wire_model("Fault", f, schema)["error_code"] == "DEVICE_REVOKED"
        }));

        // 4. Admin revoke-all kicks device 1 as well
        let rev_all: Value = client
            .post(format!("{base}/_sod/users/{gid}/devices/revoke-all"))
            .header("X-Admin-Token", adm)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(rev_all["ok"], true);

        let st_other_after = client
            .get(format!("{base}/api/data/user"))
            .header("Authorization", format!("Bearer {}", dev_sessions[1]))
            .send()
            .await
            .unwrap()
            .status();
        assert_eq!(st_other_after, 401);

        let (_, faults_all, _, _) = call_mp_post(
            &client,
            &base,
            "/api/Account/Authenticate",
            None,
            Some("AuthenticatePayload"),
            serde_json::json!({ "login_token": dev_tokens[1], "game_version": "GooglePlay" }),
        )
        .await;
        assert!(faults_all.iter().any(|f| {
            from_wire_model("Fault", f, schema)["error_code"] == "DEVICE_REVOKED"
        }));

        // Fresh login via TOTP succeeds cleanly
        let (_, _, tk3, _) = call_mp_post(
            &client,
            &base,
            "/api/Account/GetTakeOverAccount",
            None,
            Some("TakeOverAccountPayload"),
            serde_json::json!({ "linkage_code": linkage, "password": totp }),
        )
        .await;
        assert_eq!(tk3.as_array().unwrap()[0].as_bool(), Some(true));
    });

    engine.stop_server();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn admin_auth_follows_user_login_league_and_portal_sensitive_words() {
    use serde_json::Value;

    let dir = temp_dir("admin_auth_league_sw");
    let mut cfg = AppConfig::default_with_data_dir(&dir);
    cfg.http_port = 0;
    cfg.https_port = 0;
    cfg.realtime_port = 0;
    // Note: admin_token is intentionally empty to verify web user auth enforcement!
    cfg.admin_token = String::new();
    cfg.sensitive_word_filter.enabled = true;
    cfg.sensitive_word_filter.action = "reject".to_string();

    let engine = SodEngine::init_with_config(cfg).unwrap();
    let (http_p, _, _) = engine.start_server().unwrap();
    let base = format!("http://127.0.0.1:{http_p}");

    engine.rt.block_on(async {
        let client = reqwest::Client::new();
        let schema = Schema::get();

        // 1. Before any web user exists + empty admin_token -> bootstrap open mode
        let open_chk: Value = client
            .get(format!("{base}/_sod/auth/check"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(open_chk["ok"], true);
        assert_eq!(open_chk["mode"], "open");

        // 2. Register a normal player web user and an admin web user
        let (_p_wid, player_jwt) =
            register_web_portal_user(&client, &base, "normalplayer1", "pass1234").await;
        let (a_wid, admin_jwt) =
            register_web_portal_user(&client, &base, "siteadmin1", "pass1234").await;
        engine.state.db.set_web_user_role(a_wid, "admin").unwrap();

        // Once web users exist, unauthenticated /_sod/* returns 401!
        let unauth_resp = client
            .get(format!("{base}/_sod/auth/check"))
            .send()
            .await
            .unwrap();
        assert_eq!(unauth_resp.status(), 401);
        let unauth_status_resp = client
            .get(format!("{base}/_sod/status"))
            .send()
            .await
            .unwrap();
        assert_eq!(unauth_status_resp.status(), 401);

        // Player JWT gets 403 ADMIN_ROLE_REQUIRED
        let player_resp = client
            .get(format!("{base}/_sod/auth/check"))
            .header("Authorization", format!("Bearer {player_jwt}"))
            .send()
            .await
            .unwrap();
        assert_eq!(player_resp.status(), 403);
        let player_json: Value = player_resp.json().await.unwrap();
        assert_eq!(player_json["error_code"], "ADMIN_ROLE_REQUIRED");
        assert_eq!(player_json["username"], "normalplayer1");

        // Admin JWT gets 200 web_admin
        let admin_chk: Value = client
            .get(format!("{base}/_sod/auth/check"))
            .header("Authorization", format!("Bearer {admin_jwt}"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(admin_chk["ok"], true);
        assert_eq!(admin_chk["mode"], "web_admin");

        // 3. Portal public sensitive-word check endpoint & form enforcement
        let sw_hit: Value = client
            .post(format!("{base}/_player/public/sensitive-words/check"))
            .json(&serde_json::json!({ "text": "测试法轮功文本" }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(sw_hit["ok"], true);
        assert_eq!(sw_hit["enabled"], true);
        assert_eq!(sw_hit["clean"], false);
        assert!(sw_hit.get("matched").is_none());

        let sw_bad_reg = client
            .post(format!("{base}/_player/auth/register"))
            .json(&serde_json::json!({
                "username": "gooduser99",
                "password": "password123",
                "display_name": "法轮功玩家"
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(sw_bad_reg.status(), 400);
        let sw_bad_json: Value = sw_bad_reg.json().await.unwrap();
        assert_eq!(sw_bad_json["error_code"], "SENSITIVE_WORD_BLOCKED");
        assert_eq!(sw_bad_json["error"], "操作失败");
        assert!(sw_bad_json.get("matched").is_none());

        // Verify partial /_sod/config updates preserve custom_words and toggle sensitive-word blocking live
        let add_word_resp: Value = client
            .post(format!("{base}/_sod/sensitive-words/words"))
            .header("Authorization", format!("Bearer {admin_jwt}"))
            .json(&serde_json::json!({
                "list": "custom",
                "mode": "add",
                "words": ["测试屏蔽词"]
            }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(add_word_resp["ok"], true);

        let disable_resp: Value = client
            .post(format!("{base}/_sod/config"))
            .header("Authorization", format!("Bearer {admin_jwt}"))
            .json(&serde_json::json!({
                "sensitive_word_filter": { "enabled": false }
            }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(disable_resp["ok"], true);

        let chk_off: Value = client
            .post(format!("{base}/_player/public/sensitive-words/check"))
            .json(&serde_json::json!({ "text": "测试屏蔽词 习近平" }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(chk_off["enabled"], false);
        assert_eq!(chk_off["clean"], true);

        // Player creates game account and can save while filter is OFF, then is blocked once turned back ON
        let create_acct: Value = client
            .post(format!("{base}/_player/bindings/create-game-account"))
            .header("Authorization", format!("Bearer {player_jwt}"))
            .json(&serde_json::json!({ "name": "NormalPlayer" }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(create_acct["ok"], true);

        let prof_off_resp = client
            .post(format!("{base}/_player/me/profile"))
            .header("Authorization", format!("Bearer {player_jwt}"))
            .json(&serde_json::json!({ "name": "习近平" }))
            .send()
            .await
            .unwrap();
        assert_eq!(prof_off_resp.status(), 200);

        let enable_resp: Value = client
            .post(format!("{base}/_sod/config"))
            .header("Authorization", format!("Bearer {admin_jwt}"))
            .json(&serde_json::json!({
                "sensitive_word_filter": { "enabled": true }
            }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(enable_resp["ok"], true);
        let custom_kept = enable_resp["config"]["sensitive_word_filter"]["custom_words"]
            .as_array()
            .unwrap();
        assert!(custom_kept.iter().any(|w| w.as_str() == Some("测试屏蔽词")));

        let chk_on: Value = client
            .post(format!("{base}/_player/public/sensitive-words/check"))
            .json(&serde_json::json!({ "text": "测试屏蔽词" }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(chk_on["enabled"], true);
        assert_eq!(chk_on["clean"], false);

        let prof_on_resp = client
            .post(format!("{base}/_player/me/profile"))
            .header("Authorization", format!("Bearer {player_jwt}"))
            .json(&serde_json::json!({ "name": "习近平" }))
            .send()
            .await
            .unwrap();
        assert_eq!(prof_on_resp.status(), 400);
        let prof_on_json: Value = prof_on_resp.json().await.unwrap();
        assert_eq!(prof_on_json["error_code"], "SENSITIVE_WORD_BLOCKED");
        assert_eq!(prof_on_json["error"], "操作失败");
        assert!(prof_on_json.get("matched").is_none());

        // 4. Theatre League Error 81 fix: user has LeagueBasic + TripleCastBasic & counting_start_at in future
        let (_, _, reg_mp, _) = call_mp_post(
            &client,
            &base,
            "/api/Account/Register",
            None,
            Some("RegisterPayload"),
            serde_json::json!({ "name": "LeagueTester" }),
        )
        .await;
        let reg_tk = reg_mp.as_array().unwrap()[0].as_str().unwrap().to_string();
        let (_, _, auth_mp, _) = call_mp_post(
            &client,
            &base,
            "/api/Account/Authenticate",
            None,
            Some("AuthenticatePayload"),
            serde_json::json!({ "login_token": reg_tk, "game_version": "AppStore" }),
        )
        .await;
        let sess_tk = from_wire_model("AuthenticateResult", &auth_mp, schema)["token"]
            .as_str()
            .unwrap()
            .to_string();

        let (du_st, _, du_mp, _) = call_mp_post_or_get(
            &client,
            &base,
            "/api/data/user",
            Some(&sess_tk),
        )
        .await;
        assert_eq!(du_st, 200);
        let du_arr = du_mp.as_array().unwrap();
        // Union keys: LeagueBasic = 100, TripleCastBasic = 168
        assert!(du_arr.iter().any(|item| {
            matches!(item, rmpv::Value::Ext(99, _) | rmpv::Value::Array(_))
                && matches!(item.as_array().and_then(|a| a.first()).and_then(|v| v.as_i64()), Some(100))
        }), "GET /api/data/user should include LeagueBasic (union 100)");
        assert!(du_arr.iter().any(|item| {
            matches!(item.as_array().and_then(|a| a.first()).and_then(|v| v.as_i64()), Some(168))
        }), "GET /api/data/user should include TripleCastBasic (union 168)");

        let (tm_st, _, tm_mp, tm_pres) = call_mp_post(
            &client,
            &base,
            "/api/Leagues/TopMenuInformation",
            Some(&sess_tk),
            None,
            serde_json::json!({}),
        )
        .await;
        assert_eq!(tm_st, 200);
        let tm = from_wire_model("LeagueTopMenuInformationResult", &tm_mp, schema);
        let counting_start = chrono::DateTime::parse_from_rfc3339(
            tm["counting_start_at"].as_str().unwrap(),
        )
        .unwrap();
        assert!(
            counting_start > chrono::Utc::now(),
            "counting_start_at should be in the future so IsCounting=false"
        );
        assert!(!tm_pres.is_empty(), "present should contain LeagueBasic");

        // 5. Game-side POST /api/Profiles/Edit blocks sensitive word and reverts UserProfile in present
        let (pe_st, _, pe_mp, pe_pres) = call_mp_post(
            &client,
            &base,
            "/api/Profiles/Edit",
            Some(&sess_tk),
            Some("EditUserProfilePayload"),
            serde_json::json!({ "name": "习近平" }),
        )
        .await;
        assert_eq!(pe_st, 200);
        assert_eq!(pe_mp.as_array().and_then(|a| a.first()).and_then(|v| v.as_bool()), Some(false));
        assert!(!pe_pres.is_empty(), "rejected profile edit must return unchanged UserProfile in present");
        let prof_wire = pe_pres[0].as_array().unwrap();
        let prof_name = from_wire_model("UserProfile", &prof_wire[1], schema)["name"]
            .as_str()
            .unwrap()
            .to_string();
        assert_eq!(prof_name, "LeagueTester");

        // 6. Game maintenance mode enforcement (403 + X-Maintenance + X-Maintenance-Message + X-FM)
        let maint_on: Value = client
            .post(format!("{base}/_sod/config"))
            .header("Authorization", format!("Bearer {admin_jwt}"))
            .json(&serde_json::json!({
                "maintenance": true,
                "maintenance_message": "系统维护中",
                "feature_maintenance_flags": "16"
            }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(maint_on["ok"], true);

        let env_maint_resp = client
            .post(format!("{base}/api/Environment?applicationVersion=2.31.3"))
            .send()
            .await
            .unwrap();
        assert_eq!(env_maint_resp.status(), 200);
        let env_msg_hdr = env_maint_resp
            .headers()
            .get("X-Maintenance-Message")
            .and_then(|v| v.to_str().ok())
            .unwrap()
            .to_string();
        use base64::Engine as _;
        let decoded_msg = String::from_utf8(
            base64::engine::general_purpose::STANDARD
                .decode(env_msg_hdr)
                .unwrap(),
        )
        .unwrap();
        assert_eq!(decoded_msg, "系统维护中");
        let (_, _, env_mp, _) = decode_common_resp(env_maint_resp).await;
        assert_eq!(
            from_wire_model("EnvironmentResult", &env_mp, schema)["is_maintenance"],
            true
        );

        let title_notif = client
            .get(format!("{base}/api/Home/GetNotificationsInTitleAsync"))
            .send()
            .await
            .unwrap();
        assert_eq!(title_notif.status(), 200);

        let login_blocked = client
            .post(format!("{base}/api/Login"))
            .header("Authorization", format!("Bearer {sess_tk}"))
            .send()
            .await
            .unwrap();
        assert_eq!(login_blocked.status(), 403);
        assert_eq!(
            login_blocked
                .headers()
                .get("X-Maintenance")
                .and_then(|v| v.to_str().ok()),
            Some("1")
        );
        assert_eq!(
            login_blocked
                .headers()
                .get("X-FM")
                .and_then(|v| v.to_str().ok()),
            Some("16")
        );
        let blocked_msg_b64 = login_blocked
            .headers()
            .get("X-Maintenance-Message")
            .and_then(|v| v.to_str().ok())
            .unwrap();
        assert_eq!(
            String::from_utf8(
                base64::engine::general_purpose::STANDARD
                    .decode(blocked_msg_b64)
                    .unwrap()
            )
            .unwrap(),
            "系统维护中"
        );

        let maint_off: Value = client
            .post(format!("{base}/_sod/config"))
            .header("Authorization", format!("Bearer {admin_jwt}"))
            .json(&serde_json::json!({ "maintenance": false }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(maint_off["ok"], true);
        let du_after = client
            .get(format!("{base}/api/data/user"))
            .header("Authorization", format!("Bearer {sess_tk}"))
            .send()
            .await
            .unwrap();
        assert_eq!(du_after.status(), 200);
    });

    engine.stop_server();
    let _ = std::fs::remove_dir_all(&dir);
}

async fn call_mp_post_or_get(
    client: &reqwest::Client,
    base: &str,
    path: &str,
    token: Option<&str>,
) -> (u16, Vec<rmpv::Value>, rmpv::Value, Vec<rmpv::Value>) {
    let mut rb = client.get(format!("{base}{path}"));
    if let Some(t) = token {
        rb = rb.header("Authorization", format!("Bearer {t}"));
    }
    let resp = rb.send().await.unwrap();
    decode_common_resp(resp).await
}

#[test]
fn custom_chart_mastermemory_is_sorted_and_has_valid_defaults() {
    use sod_core::assets::masterdata::MasterDataStore;
    use sod_core::db::{CustomChartRecord, CustomEventRecord, Db};
    use sod_core::log_bus::LogBus;

    let dir = temp_dir("custom_chart_mastermemory_sorted");
    let md_dir = dir.join("masterdata");
    std::fs::create_dir_all(&md_dir).unwrap();

    std::fs::write(
        md_dir.join("MusicMaster.json"),
        serde_json::json!([
            {
                "id": 1,
                "name": "First Official Song",
                "description": "",
                "reward_rule_master_id": 1,
                "pronounce_name": "first",
                "lyric_writer": "a",
                "composer": "b",
                "arranger": "c",
                "unlock_text": null,
                "is_long_version": false,
                "released_at": "2023-01-01T00:00:00+00:00",
                "stamina_consumption": 25,
                "music_time_second": 93,
                "invisible": false,
                "sample_start_seconds": 0.0,
                "sample_end_seconds": 0.0,
                "delay_seconds": 0.0,
                "vocal_versions": [],
                "unlock_condition_type": 1,
                "unlock_condition_value": null,
                "music_video_type": 2,
                "music_cover_type": 1,
                "story_event_master_id": null,
                "story_master_id": null,
                "event_master_id": null
            },
            {
                "id": 10249,
                "name": "High Id Official Song",
                "description": "",
                "reward_rule_master_id": 1,
                "pronounce_name": "high",
                "lyric_writer": "a",
                "composer": "b",
                "arranger": "c",
                "unlock_text": null,
                "is_long_version": false,
                "released_at": "2024-01-01T00:00:00+00:00",
                "stamina_consumption": 25,
                "music_time_second": 100,
                "invisible": false,
                "sample_start_seconds": 0.0,
                "sample_end_seconds": 0.0,
                "delay_seconds": 0.0,
                "vocal_versions": [],
                "unlock_condition_type": 1,
                "unlock_condition_value": null,
                "music_video_type": 0,
                "music_cover_type": 1,
                "story_event_master_id": null,
                "story_master_id": null,
                "event_master_id": null
            }
        ])
        .to_string(),
    )
    .unwrap();

    std::fs::write(
        md_dir.join("LiveMaster.json"),
        serde_json::json!([
            {
                "id": 101,
                "difficulty": 1,
                "music_master_id": 1,
                "level": 7,
                "note_count": 0,
                "unlock_condition": 0,
                "unlock_value": null,
                "start_date": "2023-01-01T00:00:00+00:00",
                "end_date": "2100-01-01T00:00:00+00:00"
            },
            {
                "id": 1024901,
                "difficulty": 1,
                "music_master_id": 10249,
                "level": 10,
                "note_count": 100,
                "unlock_condition": 0,
                "unlock_value": null,
                "start_date": "2024-01-01T00:00:00+00:00",
                "end_date": "2100-01-01T00:00:00+00:00"
            }
        ])
        .to_string(),
    )
    .unwrap();

    std::fs::write(
        md_dir.join("MusicVocalVersionMaster.json"),
        serde_json::json!([
            {
                "id": 101,
                "music_master_id": 1,
                "vocal_version": 1,
                "singer": "Tester",
                "name": "First Official Song",
                "music_time_second": 93,
                "sample_start_seconds": 0.0,
                "sample_end_seconds": 0.0,
                "music_video_type": 2,
                "characters": []
            }
        ])
        .to_string(),
    )
    .unwrap();

    std::fs::write(
        md_dir.join("EventMaster.json"),
        serde_json::json!([
            {
                "id": 35013,
                "event_type": 20,
                "start_date": "2026-07-20T17:00:00+00:00",
                "end_date": "2026-07-29T22:00:00+00:00",
                "force_end_date": "2026-07-31T17:00:00+00:00",
                "name": "Official Event",
                "is_aside_live_button": false,
                "event_point_item_master_id": null,
                "bonus_attribute": null,
                "bonus_category_master_id10": null,
                "bonus_category_master_id20": null,
                "bonuses": [],
                "point_rewards": [],
                "ranking_rewards": [],
                "exchange_shop_master_id": null,
                "aside_live_button_type": 0,
                "secondary_bonus_attribute": null
            }
        ])
        .to_string(),
    )
    .unwrap();

    std::fs::write(
        md_dir.join("StoryEventMaster.json"),
        serde_json::json!([
            {
                "id": 35013,
                "category": 5,
                "bonus_attribute": 2,
                "title": "Official Event",
                "exchange_shop_master_id": 35013,
                "event_point_item_master_id": 4235013,
                "start_date": "2026-07-20T17:00:00+00:00",
                "end_date": "2026-07-29T22:00:00+00:00",
                "force_end_date": "2026-07-31T17:00:00+00:00",
                "bonus_category_master_id10": 6015,
                "bonus_category_master_id20": 6015,
                "secondary_bonus_attribute": 4
            }
        ])
        .to_string(),
    )
    .unwrap();

    std::fs::write(
        md_dir.join("StoryEventBonusCharacterBaseMaster.json"),
        serde_json::json!([
            {
                "id": 3501304,
                "story_event_master_id": 35013,
                "bonus_target_type": 2,
                "bonus_target_id": 201
            }
        ])
        .to_string(),
    )
    .unwrap();

    let db = Db::open(&dir.join("sod.db")).unwrap();
    let recent_created_at = chrono::Utc::now().timestamp_micros() - 120_000_000;
    db.upsert_custom_chart(&CustomChartRecord {
        id: 0,
        music_id: 9001,
        difficulty: 4,
        filename: "4.enc".to_string(),
        title: "TWiNKLE CiRCLE".to_string(),
        composer: "Tester".to_string(),
        lyric_writer: String::new(),
        arranger: String::new(),
        level: 26,
        note_count: 777,
        enabled: true,
        file_path: dir.join("4.enc").to_string_lossy().to_string(),
        music_override_json: "{}".to_string(),
        live_override_json: "{}".to_string(),
        created_at: recent_created_at,
        updated_at: recent_created_at,
    })
    .unwrap();
    db.upsert_custom_chart(&CustomChartRecord {
        id: 0,
        music_id: 9001,
        difficulty: 5,
        filename: "5.enc".to_string(),
        title: "TWiNKLE CiRCLE".to_string(),
        composer: "Tester".to_string(),
        lyric_writer: String::new(),
        arranger: String::new(),
        level: 30,
        note_count: 935,
        enabled: true,
        file_path: dir.join("5.enc").to_string_lossy().to_string(),
        music_override_json: "{}".to_string(),
        live_override_json: "{}".to_string(),
        created_at: recent_created_at,
        updated_at: recent_created_at,
    })
    .unwrap();

    db.upsert_custom_event(&CustomEventRecord {
        event_id: 900001,
        name: "星耀祭典".to_string(),
        description: String::new(),
        event_type: 20,
        start_date: "2026-12-12T00:00:00+00:00".to_string(),
        end_date: "2026-12-26T00:00:00+00:00".to_string(),
        enabled: true,
        bonus_attribute: 0,
        point_multiplier: 1.0,
        featured_music_ids_json: "[]".to_string(),
        point_rewards_json: "[]".to_string(),
        ranking_rewards_json: "[]".to_string(),
        master_override_json: "{}".to_string(),
        created_at: recent_created_at,
        updated_at: recent_created_at,
    })
    .unwrap();

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let store = MasterDataStore::new(&dir, LogBus::new());

    rt.block_on(async {
        assert!(store.rebuild_with_overlays(&db).await.unwrap());
        let blob = std::fs::read(store.blob_path()).unwrap();
        let mut cur = Cursor::new(&blob[..]);
        let header = rmpv::decode::read_value(&mut cur).unwrap();
        let body_off = cur.position() as usize;
        let hdr_map = header.as_map().expect("mastermemory header map");

        let unpack_table = |name: &str| -> Vec<MpValue> {
            let entry = hdr_map
                .iter()
                .find(|(k, _)| k.as_str() == Some(name))
                .unwrap_or_else(|| panic!("missing table {name}"));
            let arr = entry.1.as_array().unwrap();
            let off = arr[0].as_u64().unwrap() as usize;
            let len = arr[1].as_u64().unwrap() as usize;
            let slice = &blob[body_off + off..body_off + off + len];
            let mut tc = Cursor::new(slice);
            let val = rmpv::decode::read_value(&mut tc).unwrap();
            let raw_val = match val {
                MpValue::Ext(99, payload) => {
                    let mut pc = Cursor::new(&payload[..]);
                    let ulen = rmpv::decode::read_value(&mut pc).unwrap().as_u64().unwrap() as usize;
                    let comp = &payload[pc.position() as usize..];
                    let raw = lz4_flex::block::decompress(comp, ulen).unwrap();
                    let mut rc = Cursor::new(&raw[..]);
                    rmpv::decode::read_value(&mut rc).unwrap()
                }
                other => other,
            };
            raw_val.as_array().unwrap().clone()
        };

        let schema = Schema::get();

        let music_rows = unpack_table("MusicMaster");
        let music_decoded: Vec<serde_json::Value> = music_rows
            .iter()
            .map(|r| from_wire_model("MusicMaster", r, schema))
            .collect();
        let music_ids: Vec<i64> = music_decoded
            .iter()
            .map(|r| r["id_"].as_i64().unwrap())
            .collect();
        assert_eq!(music_ids, vec![1, 9001, 10249]);
        let custom_music = &music_decoded[1];
        assert!(!custom_music["vocal_versions"].as_array().unwrap().is_empty());
        assert!(custom_music["unlock_condition_value"].is_null());
        assert!(custom_music["story_event_master_id"].is_null());
        assert!(custom_music["story_master_id"].is_null());
        assert!(custom_music["event_master_id"].is_null());
        assert!(custom_music["released_at"].as_str().unwrap() > "2026-07-20");

        let live_rows = unpack_table("LiveMaster");
        let live_decoded: Vec<serde_json::Value> = live_rows
            .iter()
            .map(|r| from_wire_model("LiveMaster", r, schema))
            .collect();
        let live_ids: Vec<i64> = live_decoded
            .iter()
            .map(|r| r["id_"].as_i64().unwrap())
            .collect();
        assert_eq!(live_ids, vec![101, 900104, 900105, 1024901]);
        assert!(live_decoded[1]["unlock_value"].is_null());
        assert_eq!(live_decoded[2]["level"].as_i64().unwrap(), 106);

        let vocal_rows = unpack_table("MusicVocalVersionMaster");
        let vocal_decoded: Vec<serde_json::Value> = vocal_rows
            .iter()
            .map(|r| from_wire_model("MusicVocalVersionMaster", r, schema))
            .collect();
        let vocal_ids: Vec<i64> = vocal_decoded
            .iter()
            .map(|r| r["id_"].as_i64().unwrap())
            .collect();
        assert_eq!(vocal_ids, vec![101, 900101]);

        let se_bonus_rows = unpack_table("StoryEventBonusCharacterBaseMaster");
        let se_bonus_decoded: Vec<serde_json::Value> = se_bonus_rows
            .iter()
            .map(|r| from_wire_model("StoryEventBonusCharacterBaseMaster", r, schema))
            .collect();
        let se_bonus_ids: Vec<i64> = se_bonus_decoded
            .iter()
            .map(|r| r["id_"].as_i64().unwrap())
            .collect();
        assert_eq!(se_bonus_ids, vec![3501304, 90000101]);
        assert_eq!(
            se_bonus_decoded[1]["story_event_master_id"].as_i64().unwrap(),
            900001
        );
    });

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn custom_chart_allocate_music_id_starts_above_master_and_20001() {
    let dir = temp_dir("custom_chart_alloc_id");
    let md_dir = dir.join("masterdata");
    std::fs::create_dir_all(&md_dir).unwrap();
    std::fs::write(
        md_dir.join("MusicMaster.json"),
        serde_json::json!([
            { "id": 1, "name": "Song 1" },
            { "id": 10249, "name": "Long Ver Max" }
        ])
        .to_string(),
    )
    .unwrap();

    let mut cfg = AppConfig::default_with_data_dir(&dir);
    cfg.asset_sources.clear();
    cfg.http_port = 0;
    cfg.https_port = 0;
    cfg.realtime_port = 0;
    cfg.lan_enabled = false;
    let engine = SodEngine::init_with_config(cfg).unwrap();
    let (http_p, _, _) = engine.start_server().unwrap();
    let base = format!("http://127.0.0.1:{http_p}");

    engine.rt.block_on(async {
        let client = reqwest::Client::new();
        let r1: serde_json::Value = client
            .post(format!("{base}/_sod/custom-charts"))
            .json(&serde_json::json!({
                "music_id": 0,
                "difficulty": 4,
                "title": "Auto One",
                "chart_text": "1.0000,-1.0,10,1,2,0,0\n",
            }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(r1["ok"], true);
        assert_eq!(r1["music_id"].as_i64(), Some(20001));

        let r2: serde_json::Value = client
            .post(format!("{base}/_sod/custom-charts"))
            .json(&serde_json::json!({
                "music_id": 0,
                "difficulty": 4,
                "title": "Auto Two",
                "chart_text": "1.0000,-1.0,10,1,2,0,0\n",
            }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(r2["ok"], true);
        assert_eq!(r2["music_id"].as_i64(), Some(20002));
    });

    engine.stop_server();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn custom_chart_whole_song_push_and_download_disabled() {
    use base64::Engine as _;
    use serde_json::Value;

    let dir = temp_dir("custom_chart_whole_push");
    let mut cfg = AppConfig::default_with_data_dir(&dir);
    cfg.asset_sources.clear();
    cfg.http_port = 0;
    cfg.https_port = 0;
    cfg.realtime_port = 0;
    cfg.lan_enabled = false;
    cfg.admin_token = "push-test-admin".to_string();
    cfg.player_portal.allow_chart_submissions = true;
    let engine = SodEngine::init_with_config(cfg).unwrap();
    let (http_p, _, _) = engine.start_server().unwrap();
    let base = format!("http://127.0.0.1:{http_p}");

    engine.rt.block_on(async {
        let client = reqwest::Client::new();
        let (uid, game_jwt, hash_uid) =
            create_and_auth_game_user(&client, &base, Some("push-test-admin"), "WholePushUser")
                .await;
        call_mp_post(
            &client,
            &base,
            "/api/Account/RegisterTakeOverPassword",
            Some(&game_jwt),
            Some("RegisterTakeOverPasswordPayload"),
            serde_json::json!({ "password": "pushtestpass" }),
        )
        .await;

        let (_wid, web_jwt) =
            register_web_portal_user(&client, &base, "wholepusher", "pass1234").await;
        let bind_resp: Value = client
            .post(format!("{base}/_player/bindings/link"))
            .header("Authorization", format!("Bearer {web_jwt}"))
            .json(&serde_json::json!({ "linkage_code": hash_uid, "password": "pushtestpass" }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(bind_resp["ok"], true);

        let wav_b64 =
            base64::engine::general_purpose::STANDARD.encode(build_test_pcm16_wav(44100, 1024));
        let submit_res: Value = client
            .post(format!("{base}/_player/me/charts/submit"))
            .header("Authorization", format!("Bearer {web_jwt}"))
            .json(&serde_json::json!({
                "title": "Whole Song Pack",
                "composer": "Tester",
                "difficulty": 4,
                "charts": [
                    { "difficulty": 3, "level": 20, "content": "1.0000,-1.0,10,1,2,0,0\n" },
                    { "difficulty": 4, "level": 26, "content": "1.0000,-1.0,10,1,2,0,0\n" },
                    { "difficulty": 5, "level": 30, "content": "1.0000,-1.0,10,1,2,0,0\n" }
                ],
                "audio_base64": wav_b64,
                "audio_filename": "pack.wav"
            }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(submit_res["ok"], true);
        let ids: Vec<i64> = submit_res["ids"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_i64().unwrap())
            .collect();
        assert_eq!(ids.len(), 3);
        let first_id = ids[0];
        let music_id = submit_res["music_id"].as_i64().unwrap();

        for &cid in &ids {
            let ap = client
                .post(format!("{base}/_sod/custom-charts/{cid}/approve"))
                .header("X-Admin-Token", "push-test-admin")
                .send()
                .await
                .unwrap();
            assert_eq!(ap.status(), 200);
        }

        // Public downloads must be forbidden, while inline raw + source audio for 3D viewer work
        let dl_status = client
            .get(format!("{base}/_player/public/charts/{first_id}/download"))
            .send()
            .await
            .unwrap()
            .status();
        assert_eq!(dl_status, 403);

        let acb_dl_status = client
            .get(format!("{base}/_player/public/charts/{first_id}/audio?kind=acb"))
            .send()
            .await
            .unwrap()
            .status();
        assert_eq!(acb_dl_status, 403);

        let src_audio = client
            .get(format!("{base}/_player/public/charts/{first_id}/audio"))
            .send()
            .await
            .unwrap();
        assert_eq!(src_audio.status(), 200);

        // Push using first difficulty -> pushes ALL 3 difficulties of the song
        let push_res: Value = client
            .post(format!("{base}/_player/me/charts/{first_id}/push"))
            .header("Authorization", format!("Bearer {web_jwt}"))
            .json(&serde_json::json!({ "game_user_id": uid }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(push_res["ok"], true);
        assert_eq!(push_res["pushed_chart_ids"].as_array().unwrap().len(), 3);

        let user_music = engine
            .state
            .db
            .get_user_objects(uid, "Music")
            .unwrap()
            .into_iter()
            .find(|m| m.get("musicMasterId").and_then(|v| v.as_i64()) == Some(music_id))
            .unwrap();
        assert_eq!(user_music["stellaReleased"], true);
        assert_eq!(user_music["olivierReleaseStatus"], 3);

        // Auto-bookmark must add musicBookmarkFlag = 1
        let bookmarks = engine
            .state
            .db
            .get_user_objects(uid, "MusicBookmark")
            .unwrap();
        let bm = bookmarks
            .iter()
            .find(|b| b.get("musicMasterId").and_then(|v| v.as_i64()) == Some(music_id))
            .expect("push must auto-bookmark music");
        assert_eq!(bm["musicBookmarkFlag"], 1);

        // Search custom charts (?q=...)
        let search_hit: Value = client
            .get(format!("{base}/_player/public/charts?q=whole"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(search_hit["charts"].as_array().unwrap().len(), 3);
        assert_eq!(search_hit["total_songs"].as_u64(), Some(1));

        let search_miss: Value = client
            .get(format!("{base}/_player/public/charts?q=nonexistent_xyz"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(search_miss["charts"].as_array().unwrap().len(), 0);
        assert_eq!(search_miss["total_songs"].as_u64(), Some(0));

        // Pushed charts management endpoint returns song count, chart count, and grouped songs
        let pushed_res: Value = client
            .get(format!("{base}/_player/me/charts/pushed?game_user_id={uid}"))
            .header("Authorization", format!("Bearer {web_jwt}"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(pushed_res["ok"], true);
        assert_eq!(pushed_res["pushed_chart_count"].as_u64(), Some(3));
        assert_eq!(pushed_res["pushed_song_count"].as_u64(), Some(1));
        assert_eq!(pushed_res["pushed_songs"][0]["music_id"].as_i64(), Some(music_id));

        // Online device receives targeted HTTP 403 maintenance push after Web mutation
        let maint_resp = client
            .get(format!("{base}/api/Account/GetCurrentUserData"))
            .header("Authorization", format!("Bearer {game_jwt}"))
            .send()
            .await
            .unwrap();
        assert_eq!(maint_resp.status(), 403);
        assert_eq!(
            maint_resp
                .headers()
                .get("X-Maintenance")
                .and_then(|v| v.to_str().ok()),
            Some("1")
        );
        assert!(maint_resp.headers().contains_key("X-Maintenance-Message"));

        // Re-authenticating at Title succeeds and clears maintenance for the new session JWT
        let (_st, _faults, auth_wire, _present) = call_mp_post(
            &client,
            &base,
            "/api/Account/Authenticate",
            None,
            Some("AuthenticatePayload"),
            serde_json::json!({ "login_token": game_jwt, "game_version": 1 }),
        )
        .await;
        let auth_res = from_wire_model("AuthenticateResult", &auth_wire, Schema::get());
        let new_jwt = auth_res["token"].as_str().unwrap().to_string();
        assert!(!new_jwt.is_empty());

        let recovered_resp = client
            .get(format!("{base}/api/Account/GetCurrentUserData"))
            .header("Authorization", format!("Bearer {new_jwt}"))
            .send()
            .await
            .unwrap();
        assert_eq!(recovered_resp.status(), 200);

        // Unpush using first difficulty -> unpushes ALL 3 difficulties & removes auto-bookmark
        let unpush_res: Value = client
            .delete(format!(
                "{base}/_player/me/charts/{first_id}/push?game_user_id={uid}"
            ))
            .header("Authorization", format!("Bearer {web_jwt}"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(unpush_res["ok"], true);
        assert_eq!(unpush_res["removed"], true);
        assert_eq!(unpush_res["removed_count"].as_u64(), Some(3));
        let bookmarks_after = engine
            .state
            .db
            .get_user_objects(uid, "MusicBookmark")
            .unwrap();
        assert!(bookmarks_after
            .iter()
            .all(|b| b.get("musicMasterId").and_then(|v| v.as_i64()) != Some(music_id)));

        // Online device gets targeted maintenance again after Web unpush until re-auth
        let (eb_maint_status, _, _, _) = call_mp_post(
            &client,
            &base,
            "/api/Lives/Music/EditBookmark",
            Some(&new_jwt),
            Some("EditBookmarkPayload"),
            serde_json::json!({ "music_master_id": music_id, "bookmark_flag": 2 }),
        )
        .await;
        assert_eq!(eb_maint_status, 403);

        let (_st2, _f2, auth_wire2, _p2) = call_mp_post(
            &client,
            &base,
            "/api/Account/Authenticate",
            None,
            Some("AuthenticatePayload"),
            serde_json::json!({ "login_token": new_jwt, "game_version": 1 }),
        )
        .await;
        let auth_res2 = from_wire_model("AuthenticateResult", &auth_wire2, Schema::get());
        let new_jwt2 = auth_res2["token"].as_str().unwrap().to_string();

        // In-game EditBookmark preserves BookmarkFlag
        let (eb_ok_status, _, _, _) = call_mp_post(
            &client,
            &base,
            "/api/Lives/Music/EditBookmark",
            Some(&new_jwt2),
            Some("EditBookmarkPayload"),
            serde_json::json!({ "music_master_id": music_id, "bookmark_flag": 2 }),
        )
        .await;
        assert_eq!(eb_ok_status, 200);
        let bm_manual = engine
            .state
            .db
            .get_user_objects(uid, "MusicBookmark")
            .unwrap();
        assert_eq!(bm_manual.len(), 1);
        assert_eq!(bm_manual[0]["musicBookmarkFlag"], 2);
    });

    engine.stop_server();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn email_login_direct_button_link_and_single_use_code() {
    use axum::{extract::State, routing::post, Json, Router};
    use std::sync::Mutex;

    let dir = temp_dir("email_login_direct_button");
    let captured: Arc<Mutex<Vec<serde_json::Value>>> = Arc::new(Mutex::new(Vec::new()));
    let captured_hook = captured.clone();

    let rt_tmp = tokio::runtime::Runtime::new().unwrap();
    let hook_url = rt_tmp.block_on(async move {
        let app = Router::new()
            .route(
                "/hook",
                post(
                    |State(store): State<Arc<Mutex<Vec<serde_json::Value>>>>,
                     Json(body): Json<serde_json::Value>| async move {
                        store.lock().unwrap().push(body);
                        Json(serde_json::json!({ "ok": true }))
                    },
                ),
            )
            .with_state(captured_hook);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        format!("http://{addr}/hook")
    });

    let mut cfg = AppConfig::default_with_data_dir(&dir);
    cfg.asset_sources.clear();
    cfg.http_port = 0;
    cfg.https_port = 0;
    cfg.realtime_port = 0;
    cfg.lan_enabled = false;
    cfg.player_portal.public_portal_url = "https://portal.example.com".to_string();
    cfg.email_verification.enabled = true;
    cfg.email_verification.require_on_register = false;
    cfg.email_verification.provider = "http_webhook".to_string();
    cfg.email_verification.http_endpoint = hook_url;
    cfg.email_verification.from_email = "noreply@example.com".to_string();
    cfg.email_verification.resend_cooldown_seconds = 10;

    let engine = SodEngine::init_with_config(cfg).unwrap();
    let (http_p, _, _) = engine.start_server().unwrap();
    let base = format!("http://127.0.0.1:{http_p}");

    engine.rt.block_on(async {
        let client = reqwest::Client::new();
        let (wid1, _) = register_web_portal_user(&client, &base, "mail_user1", "pass1234").await;
        let (wid2, _) = register_web_portal_user(&client, &base, "mail_user2", "pass1234").await;

        let now_us = chrono::Utc::now().timestamp_micros();
        engine
            .state
            .db
            .update_web_user_email(wid1, "user1@gmail.com", "user1@gmail.com", now_us, now_us)
            .unwrap();
        engine
            .state
            .db
            .update_web_user_email(wid2, "user2@qq.com", "user2@qq.com", now_us, now_us)
            .unwrap();

        // 1) User 1 sends login email -> verify payload includes direct login button & code
        let send1 = client
            .post(format!("{base}/_player/auth/send-email-code"))
            .json(&serde_json::json!({
                "email": "user1@gmail.com",
                "purpose": "login"
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(send1.status(), 200);

        let mail1 = {
            let guard = captured.lock().unwrap();
            assert_eq!(guard.len(), 1);
            guard[0].clone()
        };
        let login_url1 = mail1["login_url"].as_str().unwrap();
        let code1 = mail1["code"].as_str().unwrap();
        let html1 = mail1["html"].as_str().unwrap();
        let text1 = mail1["text"].as_str().unwrap();
        assert!(login_url1.starts_with("https://portal.example.com/?email_login="));
        assert!(html1.contains(&format!("<a href=\"{login_url1}\"")));
        assert!(html1.contains(code1));
        assert!(text1.contains(login_url1));
        assert!(text1.contains(code1));

        let parsed1 = reqwest::Url::parse(login_url1).unwrap();
        let login_token1 = parsed1
            .query_pairs()
            .find(|(k, _)| k == "email_login")
            .map(|(_, v)| v.to_string())
            .unwrap();

        // Direct login via login_token succeeds
        let login1 = client
            .post(format!("{base}/_player/auth/login-email"))
            .json(&serde_json::json!({ "login_token": login_token1 }))
            .send()
            .await
            .unwrap();
        assert_eq!(login1.status(), 200);
        let login1_json: serde_json::Value = login1.json().await.unwrap();
        assert_eq!(login1_json["ok"], true);
        assert!(!login1_json["token"].as_str().unwrap().is_empty());
        assert_eq!(login1_json["web_user"]["web_user_id"].as_i64(), Some(wid1));

        // Replaying the same login_token fails
        let replay1 = client
            .post(format!("{base}/_player/auth/login-email"))
            .json(&serde_json::json!({ "login_token": login_token1 }))
            .send()
            .await
            .unwrap();
        assert_eq!(replay1.status(), 400);

        // Using the 6-digit code from the same email also fails (already consumed)
        let code_after_link = client
            .post(format!("{base}/_player/auth/login-email"))
            .json(&serde_json::json!({
                "email": "user1@gmail.com",
                "email_code": code1
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(code_after_link.status(), 400);

        // 2) User 2 logs in with the 6-digit code -> login_token from same email becomes invalid
        let send2 = client
            .post(format!("{base}/_player/auth/send-email-code"))
            .json(&serde_json::json!({
                "email": "user2@qq.com",
                "purpose": "login"
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(send2.status(), 200);

        let mail2 = {
            let guard = captured.lock().unwrap();
            assert_eq!(guard.len(), 2);
            guard[1].clone()
        };
        let login_url2 = mail2["login_url"].as_str().unwrap();
        let code2 = mail2["code"].as_str().unwrap();
        let parsed2 = reqwest::Url::parse(login_url2).unwrap();
        let login_token2 = parsed2
            .query_pairs()
            .find(|(k, _)| k == "email_login")
            .map(|(_, v)| v.to_string())
            .unwrap();

        let login2 = client
            .post(format!("{base}/_player/auth/login-email"))
            .json(&serde_json::json!({
                "email": "user2@qq.com",
                "email_code": code2
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(login2.status(), 200);
        let login2_json: serde_json::Value = login2.json().await.unwrap();
        assert_eq!(login2_json["ok"], true);
        assert_eq!(login2_json["web_user"]["web_user_id"].as_i64(), Some(wid2));

        let link_after_code = client
            .post(format!("{base}/_player/auth/login-email"))
            .json(&serde_json::json!({ "login_token": login_token2 }))
            .send()
            .await
            .unwrap();
        assert_eq!(link_after_code.status(), 400);
    });

    engine.stop_server();
    drop(rt_tmp);
    let _ = std::fs::remove_dir_all(&dir);
}
