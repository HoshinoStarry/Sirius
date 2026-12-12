use serde::Deserialize;
use serde_json::Value as JsonValue;
use std::collections::{BTreeMap, HashMap};
use std::sync::OnceLock;

#[derive(Debug, Clone, Deserialize)]
pub struct KeyField {
    pub key: usize,
    pub attr: String,
    pub base: String,
    pub is_array: bool,
    pub kind: String,
    pub nullable: bool,
}

#[derive(Debug, Clone)]
pub struct CompiledField {
    pub key: usize,
    pub attr: String,
    pub camel: String,
    pub base: String,
    pub is_array: bool,
    pub kind: String,
    pub nullable: bool,
}

#[derive(Debug)]
pub struct Schema {
    pub keys: HashMap<String, Vec<CompiledField>>,
    pub key_max_len: HashMap<String, usize>,
    pub unions: HashMap<String, i64>,
    pub notification_unions: HashMap<String, i64>,
    pub master_tables: BTreeMap<String, String>,
    pub enums: HashMap<String, HashMap<String, i64>>,
    pub default_account: JsonValue,
    pub episode_bin_hashes: HashMap<String, String>,
}

static SCHEMA: OnceLock<Schema> = OnceLock::new();

pub fn to_camel_case(attr: &str) -> String {
    let trimmed = attr.trim_end_matches('_');
    let mut parts = trimmed.split('_');
    let mut out = String::new();
    if let Some(first) = parts.next() {
        out.push_str(first);
    }
    for p in parts {
        let mut chars = p.chars();
        if let Some(c) = chars.next() {
            out.push(c.to_ascii_uppercase());
            out.push_str(chars.as_str());
        }
    }
    out
}

impl Schema {
    pub fn get() -> &'static Schema {
        SCHEMA.get_or_init(|| {
            let raw_keys: HashMap<String, Vec<KeyField>> =
                serde_json::from_str(include_str!("../../../assets/schema/keys.json"))
                    .expect("valid keys.json");
            let mut keys = HashMap::with_capacity(raw_keys.len());
            let mut key_max_len = HashMap::with_capacity(raw_keys.len());
            for (model, fields) in raw_keys {
                let max_len = fields.iter().map(|f| f.key + 1).max().unwrap_or(0);
                let compiled = fields
                    .into_iter()
                    .map(|f| {
                        let camel = to_camel_case(&f.attr);
                        CompiledField {
                            key: f.key,
                            attr: f.attr,
                            camel,
                            base: f.base,
                            is_array: f.is_array,
                            kind: f.kind,
                            nullable: f.nullable,
                        }
                    })
                    .collect();
                keys.insert(model.clone(), compiled);
                key_max_len.insert(model, max_len);
            }

            let unions: HashMap<String, i64> =
                serde_json::from_str(include_str!("../../../assets/schema/unions.json"))
                    .expect("valid unions.json");
            let notification_unions: HashMap<String, i64> = serde_json::from_str(include_str!(
                "../../../assets/schema/notification_unions.json"
            ))
            .expect("valid notification_unions.json");
            let master_tables: BTreeMap<String, String> = serde_json::from_str(include_str!(
                "../../../assets/schema/master_tables.json"
            ))
            .expect("valid master_tables.json");
            let enums: HashMap<String, HashMap<String, i64>> =
                serde_json::from_str(include_str!("../../../assets/schema/enums.json"))
                    .expect("valid enums.json");
            let default_account: JsonValue = serde_json::from_str(include_str!(
                "../../../assets/schema/default_account.json"
            ))
            .expect("valid default_account.json");
            let episode_bin_hashes: HashMap<String, String> = serde_json::from_str(include_str!(
                "../../../assets/schema/episode_bin_hashes.json"
            ))
            .expect("valid episode_bin_hashes.json");

            Schema {
                keys,
                key_max_len,
                unions,
                notification_unions,
                master_tables,
                enums,
                default_account,
                episode_bin_hashes,
            }
        })
    }
}
