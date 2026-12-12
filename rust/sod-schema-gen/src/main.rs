use anyhow::{Context, Result};
use regex::Regex;
use serde::Serialize;
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

#[derive(Serialize)]
struct KeyField {
    key: usize,
    attr: String,
    base: String,
    is_array: bool,
    kind: String,
    nullable: bool,
}

fn parse_keys_py(src: &str) -> Result<BTreeMap<String, Vec<KeyField>>> {
    let model_start_re = Regex::new(r#"(?m)^    "([^"]+)": \("#)?;
    let field_re = Regex::new(
        r#"(?s)\(\s*(\d+)\s*,\s*"([^"]+)"\s*,\s*"([^"]+)"\s*,\s*(True|False)\s*,\s*"([^"]+)"\s*,\s*(True|False)\s*,?\s*\)"#,
    )?;

    let matches: Vec<(usize, String)> = model_start_re
        .captures_iter(src)
        .map(|c| {
            let m = c.get(0).unwrap();
            (m.end(), c[1].to_string())
        })
        .collect();

    let mut out: BTreeMap<String, Vec<KeyField>> = BTreeMap::new();
    for i in 0..matches.len() {
        let (start, ref model) = matches[i];
        let end = if i + 1 < matches.len() {
            matches[i + 1].0
        } else {
            src.len()
        };
        let body = &src[start..end];
        let mut fields = Vec::new();
        for fcap in field_re.captures_iter(body) {
            fields.push(KeyField {
                key: fcap[1].parse()?,
                attr: fcap[2].to_string(),
                base: fcap[3].to_string(),
                is_array: &fcap[4] == "True",
                kind: fcap[5].to_string(),
                nullable: &fcap[6] == "True",
            });
        }
        out.insert(model.clone(), fields);
    }
    Ok(out)
}

fn parse_unions_py(src: &str) -> Result<(BTreeMap<String, i64>, BTreeMap<String, i64>)> {
    let block_re = Regex::new(r#"(?s)(IDATA_OBJECT|INOTIFICATION_OBJECT)\s*=\s*\{(.*?)\}"#)?;
    let entry_re = Regex::new(r#"(\d+)\s*:\s*"([^"]+)""#)?;

    let mut idata = BTreeMap::new();
    let mut inotif = BTreeMap::new();

    for bcap in block_re.captures_iter(src) {
        let name = &bcap[1];
        let body = &bcap[2];
        let target = if name == "IDATA_OBJECT" {
            &mut idata
        } else {
            &mut inotif
        };
        for ecap in entry_re.captures_iter(body) {
            let id: i64 = ecap[1].parse()?;
            let tname = ecap[2].to_string();
            target.insert(tname, id);
        }
    }
    Ok((idata, inotif))
}

fn parse_master_tables_py(src: &str) -> Result<BTreeMap<String, String>> {
    let field_re = Regex::new(
        r#"(?s)List\[\s*([A-Za-z0-9_]+)\s*\]\s*=\s*\(?\s*Field\([^)]*alias="([^"]+)""#,
    )?;
    let mut tables = BTreeMap::new();
    let in_master_data = src
        .split("class MasterData(BaseModel):")
        .nth(1)
        .context("MasterData class not found")?
        .split("TABLES = {")
        .next()
        .unwrap_or("");
    for cap in field_re.captures_iter(in_master_data) {
        tables.insert(cap[2].to_string(), cap[1].to_string());
    }
    Ok(tables)
}

fn parse_enums_py(src: &str) -> Result<BTreeMap<String, BTreeMap<String, i64>>> {
    let class_re = Regex::new(r#"(?m)^class\s+([A-Za-z0-9_]+)\((?:_Enum|IntEnum)\):\s*$"#)?;
    let val_re = Regex::new(r#"^\s+([A-Za-z0-9_]+)\s*=\s*(-?\d+)\s*(?:#.*)?$"#)?;

    let mut out: BTreeMap<String, BTreeMap<String, i64>> = BTreeMap::new();
    let mut current: Option<String> = None;

    for line in src.lines() {
        if let Some(cap) = class_re.captures(line) {
            let name = cap[1].to_string();
            out.entry(name.clone()).or_default();
            current = Some(name);
            continue;
        }
        if !line.is_empty() && !line.starts_with(' ') && !line.starts_with('\t') {
            current = None;
        }
        if let Some(ref name) = current {
            if let Some(cap) = val_re.captures(line) {
                let v: i64 = cap[2].parse()?;
                out.get_mut(name).unwrap().insert(cap[1].to_string(), v);
            }
        }
    }
    Ok(out)
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();
    if args.len() != 3 {
        anyhow::bail!("Usage: sod-schema-gen <upstream_dir> <output_dir>");
    }
    let upstream = PathBuf::from(&args[1]);
    let out_dir = PathBuf::from(&args[2]);
    fs::create_dir_all(&out_dir)?;

    let keys_src = fs::read_to_string(upstream.join("models/keys.py"))?;
    let keys = parse_keys_py(&keys_src)?;
    fs::write(out_dir.join("keys.json"), serde_json::to_string(&keys)?)?;
    println!("Generated keys.json ({} models)", keys.len());

    let unions_src = fs::read_to_string(upstream.join("models/unions.py"))?;
    let (idata, inotif) = parse_unions_py(&unions_src)?;
    fs::write(out_dir.join("unions.json"), serde_json::to_string_pretty(&idata)?)?;
    fs::write(
        out_dir.join("notification_unions.json"),
        serde_json::to_string_pretty(&inotif)?,
    )?;
    println!(
        "Generated unions.json ({} data, {} notification)",
        idata.len(),
        inotif.len()
    );

    let md_src = fs::read_to_string(upstream.join("models/master_data/__init__.py"))?;
    let tables = parse_master_tables_py(&md_src)?;
    fs::write(
        out_dir.join("master_tables.json"),
        serde_json::to_string_pretty(&tables)?,
    )?;
    println!("Generated master_tables.json ({} tables)", tables.len());

    let enums_src = fs::read_to_string(upstream.join("models/enums.py"))?;
    let enums = parse_enums_py(&enums_src)?;
    fs::write(out_dir.join("enums.json"), serde_json::to_string(&enums)?)?;
    println!("Generated enums.json ({} enums)", enums.len());

    let default_acct = fs::read_to_string(upstream.join("db/default_account.json"))?;
    let val: serde_json::Value = serde_json::from_str(&default_acct)?;
    fs::write(
        out_dir.join("default_account.json"),
        serde_json::to_string(&val)?,
    )?;
    println!("Copied default_account.json ({} bytes)", default_acct.len());

    let constants_yml = fs::read_to_string(upstream.join("constants.yml"))?;
    let cval: serde_yaml::Value = serde_yaml::from_str(&constants_yml)?;
    fs::write(
        out_dir.join("constants.json"),
        serde_json::to_string_pretty(&cval)?,
    )?;
    println!("Generated constants.json");

    let bin_hashes = fs::read_to_string(upstream.join("_data/episodes/bin_hashes.json"))?;
    let bval: serde_json::Value = serde_json::from_str(&bin_hashes)?;
    fs::write(
        out_dir.join("episode_bin_hashes.json"),
        serde_json::to_string(&bval)?,
    )?;
    println!("Copied episode_bin_hashes.json");

    Ok(())
}
