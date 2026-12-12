use anyhow::Result;
use sod_core::config::AppConfig;
use sod_core::engine::SodEngine;
use sod_core::vpn::lan_dns::detect_lan_ipv4;
use std::path::PathBuf;

fn arg_val(args: &[String], flag: &str) -> Option<String> {
    args.iter()
        .position(|a| a == flag)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn main() -> Result<()> {
    tracing_subscriber::fmt().with_env_filter("info").init();

    let args: Vec<String> = std::env::args().collect();
    let cmd = args
        .get(1)
        .filter(|s| !s.starts_with('-'))
        .map(String::as_str)
        .unwrap_or("serve");
    let data_dir = arg_val(&args, "--data-dir")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("./sod_data"));

    let mut cfg = AppConfig::load_or_create(&data_dir)?;
    if args.iter().any(|a| a == "--lan") {
        cfg.lan_enabled = true;
    }
    if let Some(ip) = arg_val(&args, "--lan-ip") {
        cfg.lan_ip_override = ip;
    }
    if let Some(p) = arg_val(&args, "--dns-port").and_then(|s| s.parse().ok()) {
        cfg.lan_dns_port = p;
    }
    if let Some(p) = arg_val(&args, "--http-port").and_then(|s| s.parse().ok()) {
        cfg.lan_http_port = p;
        cfg.http_port = p;
    }
    if let Some(p) = arg_val(&args, "--https-port").and_then(|s| s.parse().ok()) {
        cfg.lan_https_port = p;
        cfg.https_port = p;
    }
    if let Some(p) = arg_val(&args, "--realtime-port").and_then(|s| s.parse().ok()) {
        cfg.lan_realtime_port = p;
        cfg.realtime_port = p;
    }
    cfg.save()?;

    let lan_enabled = cfg.lan_enabled;
    let lan_ip = if cfg.lan_ip_override.is_empty() {
        detect_lan_ipv4().to_string()
    } else {
        cfg.lan_ip_override.clone()
    };
    let dns_port = cfg.lan_dns_port;

    let engine = SodEngine::init_with_config(cfg)?;

    match cmd {
        "sync-assets" => {
            let count = engine.sync_assets_blocking()?;
            println!("Synced {count} asset entries.");
        }
        "status" => {
            println!("{}", engine.status_json());
        }
        "prebuild-pack" => {
            use brotli::CompressorWriter;
            use flate2::read::GzDecoder;
            use sod_core::assets::spookyhash::hash128_hex_le;
            use std::io::{Read, Write};

            let in_dir = arg_val(&args, "--in").map(PathBuf::from).expect("--in required");
            let out_dir = arg_val(&args, "--out").map(PathBuf::from).expect("--out required");
            std::fs::create_dir_all(&out_dir)?;

            let gz_bytes = std::fs::read(in_dir.join("index.json.gz"))?;
            let mut dec = GzDecoder::new(&gz_bytes[..]);
            let mut raw_json = String::new();
            dec.read_to_string(&mut raw_json)?;
            let v: serde_json::Value = serde_json::from_str(&raw_json)?;

            let mut tsv = String::with_capacity(4 * 1024 * 1024);
            for (idx, z) in v["zips"].as_array().unwrap().iter().enumerate() {
                let arr = z.as_array().unwrap();
                tsv.push_str(&format!(
                    "Z\t{idx}\t{}\t{}\t{}\t{}\n",
                    arr[0].as_str().unwrap(),
                    arr[1].as_str().unwrap(),
                    arr[2].as_str().unwrap(),
                    arr[3].as_str().unwrap(),
                ));
            }
            for e in v["entries"].as_array().unwrap() {
                let arr = e.as_array().unwrap();
                tsv.push_str(&format!(
                    "E\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
                    arr[0].as_u64().unwrap(),
                    arr[1].as_str().unwrap().replace(['\t', '\n', '\r'], " "),
                    arr[2].as_u64().unwrap(),
                    arr[3].as_u64().unwrap(),
                    arr[4].as_u64().unwrap(),
                    arr[5].as_u64().unwrap(),
                    arr[6].as_u64().unwrap(),
                ));
            }
            let mut idx_br = Vec::new();
            {
                let mut w = CompressorWriter::new(&mut idx_br, 32 * 1024, 9, 22);
                w.write_all(tsv.as_bytes())?;
                w.flush()?;
            }
            std::fs::write(out_dir.join("index_1.96.0-7.tsv.br"), &idx_br)?;
            println!("Packed index_1.96.0-7.tsv.br: {} B", idx_br.len());

            for kind in ["2d-assets", "3d-assets", "cri-assets"] {
                for plat in ["android", "ios"] {
                    let src = in_dir.join(format!("{kind}_{plat}.json"));
                    if src.is_file() {
                        let raw = std::fs::read(&src)?;
                        let hash = hash128_hex_le(&raw);
                        let mut br = Vec::new();
                        {
                            let mut w = CompressorWriter::new(&mut br, 32 * 1024, 5, 22);
                            w.write_all(&raw)?;
                            w.flush()?;
                        }
                        std::fs::write(out_dir.join(format!("catalog_{kind}_{plat}.json.br")), &br)?;
                        std::fs::write(out_dir.join(format!("catalog_{kind}_{plat}.hash")), hash.as_bytes())?;
                        println!("Packed catalog_{kind}_{plat}: br={} B, hash={hash}", br.len());
                    }
                }
            }
        }
        _ => {
            let (http_p, https_p, rt_p) = engine.start_server()?;
            println!(
                "Sirius Mobile CLI running:\n  HTTP:  http://{}:{http_p}\n  HTTPS: https://{}:{https_p}\n  RT:    http://{}:{rt_p} (h2c)\n  Data:  {}",
                if lan_enabled { "0.0.0.0" } else { "127.0.0.1" },
                if lan_enabled { "0.0.0.0" } else { "127.0.0.1" },
                if lan_enabled { "0.0.0.0" } else { "127.0.0.1" },
                data_dir.display()
            );
            if lan_enabled {
                println!(
                    "  LAN DNS: {lan_ip}:{dns_port} (Set device Wi-Fi DNS to {lan_ip} when dns-port=53)"
                );
            }
            println!("Press Ctrl+C to stop...");
            engine.rt.block_on(async {
                let _ = tokio::signal::ctrl_c().await;
            });
            engine.stop_server();
        }
    }
    Ok(())
}
