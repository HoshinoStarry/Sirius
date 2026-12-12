use crate::server::helpers::schema::{CompiledField, Schema};
use anyhow::Result;
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, NaiveDateTime, Utc};
use rmpv::Value as MpValue;
use serde_json::Value as JsonValue;
use std::io::Cursor;

pub const DATETIME_MIN_SECS: i64 = -62135596800;
const JST_MICROS: i64 = 9 * 3600 * 1_000_000;
const LZ4_BLOCK_EXT: i8 = 99;
const LZ4_BLOCK_ARRAY_EXT: i8 = 98;

fn is_int_type(base: &str) -> bool {
    matches!(
        base,
        "byte" | "sbyte" | "short" | "ushort" | "int" | "uint" | "long" | "ulong" | "char"
    )
}

fn is_float_type(base: &str) -> bool {
    matches!(base, "float" | "double" | "decimal")
}

pub fn datetime_min_mp() -> MpValue {
    // MessagePack Timestamp ext (-1): 64-bit seconds (i64) when outside 32-bit range
    encode_timestamp_mp(DATETIME_MIN_SECS, 0)
}

pub fn encode_timestamp_mp(secs: i64, nanos: u32) -> MpValue {
    let nanos = nanos.min(999_999_999);
    if secs >= 0 && secs <= u32::MAX as i64 && nanos == 0 {
        MpValue::Ext(-1, (secs as u32).to_be_bytes().to_vec())
    } else if secs >= 0 && secs < (1i64 << 34) {
        let data64 = ((nanos as u64) << 34) | (secs as u64);
        MpValue::Ext(-1, data64.to_be_bytes().to_vec())
    } else {
        let mut buf = Vec::with_capacity(12);
        buf.extend_from_slice(&nanos.to_be_bytes());
        buf.extend_from_slice(&secs.to_be_bytes());
        MpValue::Ext(-1, buf)
    }
}

pub fn decode_timestamp_mp(data: &[u8]) -> Option<(i64, u32)> {
    match data.len() {
        4 => {
            let secs = u32::from_be_bytes(data.try_into().ok()?) as i64;
            Some((secs, 0))
        }
        8 => {
            let val = u64::from_be_bytes(data.try_into().ok()?);
            let nanos = (val >> 34) as u32;
            let secs = (val & ((1u64 << 34) - 1)) as i64;
            Some((secs, nanos))
        }
        12 => {
            let nanos = u32::from_be_bytes(data[..4].try_into().ok()?);
            let secs = i64::from_be_bytes(data[4..12].try_into().ok()?);
            Some((secs, nanos))
        }
        _ => None,
    }
}

pub fn iso_to_timestamp_mp(s: &str) -> MpValue {
    if s.is_empty() {
        return datetime_min_mp();
    }
    let normalized = if s.ends_with('Z') {
        s.replacen('Z', "+00:00", 1)
    } else {
        s.to_string()
    };
    if let Ok(dt) = DateTime::parse_from_rfc3339(&normalized) {
        let secs = dt.timestamp();
        let nanos = dt.timestamp_subsec_nanos();
        return encode_timestamp_mp(secs, nanos);
    }
    if let Ok(ndt) = NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S%.f") {
        let dt = ndt.and_utc();
        return encode_timestamp_mp(dt.timestamp(), dt.timestamp_subsec_nanos());
    }
    if let Ok(ndt) = NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S") {
        let dt = ndt.and_utc();
        return encode_timestamp_mp(dt.timestamp(), 0);
    }
    datetime_min_mp()
}

pub fn iso_to_micros(s: &str) -> Option<i64> {
    if s.is_empty() {
        return None;
    }
    let normalized = if s.ends_with('Z') {
        s.replacen('Z', "+00:00", 1)
    } else {
        s.to_string()
    };
    if let Ok(dt) = DateTime::parse_from_rfc3339(&normalized) {
        if dt.timestamp() == DATETIME_MIN_SECS {
            return None;
        }
        return Some(dt.timestamp() * 1_000_000 + (dt.timestamp_subsec_nanos() / 1000) as i64);
    }
    if let Ok(ndt) = NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S") {
        let ts = ndt.and_utc().timestamp();
        if ts == DATETIME_MIN_SECS {
            return None;
        }
        return Some(ts * 1_000_000);
    }
    None
}

pub fn timestamp_mp_to_iso(secs: i64, nanos: u32) -> String {
    if let Some(dt) = DateTime::<Utc>::from_timestamp(secs, nanos) {
        dt.to_rfc3339()
    } else {
        "0001-01-01T00:00:00+00:00".to_string()
    }
}

fn zero_value(base: &str, kind: &str) -> MpValue {
    if kind == "enum" || is_int_type(base) {
        return MpValue::from(0);
    }
    if base == "bool" {
        return MpValue::Boolean(false);
    }
    if is_float_type(base) {
        return MpValue::F64(0.0);
    }
    if base == "DateTime" {
        return datetime_min_mp();
    }
    MpValue::Nil
}

fn encode_field_val(
    base: &str,
    is_array: bool,
    kind: &str,
    nullable: bool,
    v: Option<&JsonValue>,
    schema: &Schema,
) -> MpValue {
    let Some(val) = v else {
        return if nullable {
            MpValue::Nil
        } else {
            zero_value(base, kind)
        };
    };
    if val.is_null() {
        return if nullable {
            MpValue::Nil
        } else {
            zero_value(base, kind)
        };
    }
    if is_array {
        if base == "byte" {
            if let Some(arr) = val.as_array() {
                let bytes: Vec<u8> = arr.iter().filter_map(|x| x.as_u64().map(|n| n as u8)).collect();
                return MpValue::Binary(bytes);
            }
            if let Some(s) = val.as_str() {
                return MpValue::Binary(s.as_bytes().to_vec());
            }
        }
        if let Some(arr) = val.as_array() {
            return MpValue::Array(
                arr.iter()
                    .map(|x| encode_field_val(base, false, kind, true, Some(x), schema))
                    .collect(),
            );
        }
        return MpValue::Array(Vec::new());
    }
    if kind == "model" {
        return to_wire_model(base, val, schema);
    }
    if kind == "enum" || is_int_type(base) {
        if let Some(i) = val.as_i64() {
            return MpValue::from(i);
        }
        if let Some(u) = val.as_u64() {
            return MpValue::from(u);
        }
        if let Some(f) = val.as_f64() {
            return MpValue::from(f as i64);
        }
        return MpValue::from(0);
    }
    if base == "bool" {
        return MpValue::Boolean(val.as_bool().unwrap_or(false));
    }
    if is_float_type(base) {
        return MpValue::F64(val.as_f64().unwrap_or(0.0));
    }
    if base == "DateTime" {
        if let Some(micros) = val.as_i64() {
            let secs = micros.div_euclid(1_000_000);
            let nanos = (micros.rem_euclid(1_000_000) * 1000) as u32;
            return encode_timestamp_mp(secs, nanos);
        }
        if let Some(s) = val.as_str() {
            return iso_to_timestamp_mp(s);
        }
        return datetime_min_mp();
    }
    if base == "string" {
        return match val.as_str() {
            Some(s) => MpValue::String(s.into()),
            None => MpValue::String(val.to_string().into()),
        };
    }
    json_to_mp(val)
}

pub fn json_to_mp(v: &JsonValue) -> MpValue {
    match v {
        JsonValue::Null => MpValue::Nil,
        JsonValue::Bool(b) => MpValue::Boolean(*b),
        JsonValue::Number(n) => {
            if let Some(i) = n.as_i64() {
                MpValue::from(i)
            } else if let Some(u) = n.as_u64() {
                MpValue::from(u)
            } else {
                MpValue::F64(n.as_f64().unwrap_or(0.0))
            }
        }
        JsonValue::String(s) => MpValue::String(s.as_str().into()),
        JsonValue::Array(arr) => MpValue::Array(arr.iter().map(json_to_mp).collect()),
        JsonValue::Object(map) => MpValue::Map(
            map.iter()
                .map(|(k, v)| (MpValue::String(k.as_str().into()), json_to_mp(v)))
                .collect(),
        ),
    }
}

pub fn mp_to_json(v: &MpValue) -> JsonValue {
    match v {
        MpValue::Nil => JsonValue::Null,
        MpValue::Boolean(b) => JsonValue::Bool(*b),
        MpValue::Integer(i) => {
            if let Some(n) = i.as_i64() {
                JsonValue::Number(n.into())
            } else if let Some(u) = i.as_u64() {
                JsonValue::Number(u.into())
            } else {
                JsonValue::Null
            }
        }
        MpValue::F32(f) => serde_json::Number::from_f64(*f as f64)
            .map(JsonValue::Number)
            .unwrap_or(JsonValue::Null),
        MpValue::F64(f) => serde_json::Number::from_f64(*f)
            .map(JsonValue::Number)
            .unwrap_or(JsonValue::Null),
        MpValue::String(s) => JsonValue::String(s.as_str().unwrap_or("").to_string()),
        MpValue::Binary(b) => JsonValue::Array(b.iter().map(|x| JsonValue::from(*x)).collect()),
        MpValue::Array(arr) => JsonValue::Array(arr.iter().map(mp_to_json).collect()),
        MpValue::Map(map) => {
            let mut obj = serde_json::Map::new();
            for (k, val) in map {
                let key_s = match k {
                    MpValue::String(s) => s.as_str().unwrap_or("").to_string(),
                    _ => format!("{k:?}"),
                };
                obj.insert(key_s, mp_to_json(val));
            }
            JsonValue::Object(obj)
        }
        MpValue::Ext(-1, data) => {
            if let Some((secs, nanos)) = decode_timestamp_mp(data) {
                JsonValue::String(timestamp_mp_to_iso(secs, nanos))
            } else {
                JsonValue::Null
            }
        }
        MpValue::Ext(_, _) => JsonValue::Null,
    }
}

fn is_jst_field(model: &str, camel: &str) -> bool {
    (model == "User" && camel == "maxStaminaRestoredAt")
        || (model == "JewelShop" && camel == "rePurchaseDate")
}

/// Encode a JSON object (snake_case OR camelCase fields) to a MessagePack-CSharp positional array.
pub fn to_wire_model(model: &str, obj: &JsonValue, schema: &Schema) -> MpValue {
    if obj.is_null() {
        return MpValue::Nil;
    }
    let Some(fields) = schema.keys.get(model) else {
        return json_to_mp(obj);
    };
    let len = *schema.key_max_len.get(model).unwrap_or(&0);
    let mut arr = vec![MpValue::Nil; len];
    let Some(map) = obj.as_object() else {
        return json_to_mp(obj);
    };

    for f in fields {
        if model == "AuditionClear" && f.camel == "userId" {
            continue;
        }
        let raw_val = map.get(&f.attr).or_else(|| map.get(&f.camel));
        if (model == "LiveUnit" || model == "LiveUnitWithOrder")
            && (f.attr == "actors" || f.attr == "time_events")
        {
            let val_model = if f.attr == "actors" {
                "Actor"
            } else {
                "TimingEvent"
            };
            arr[f.key] = match raw_val.and_then(|v| v.as_object()) {
                Some(dict) => MpValue::Map(
                    dict.iter()
                        .map(|(k, v)| {
                            let k_mp = k
                                .parse::<i64>()
                                .map(MpValue::from)
                                .unwrap_or_else(|_| MpValue::String(k.as_str().into()));
                            (k_mp, to_wire_model(val_model, v, schema))
                        })
                        .collect(),
                ),
                None => MpValue::Map(Vec::new()),
            };
            continue;
        }
        let mut raw_val = raw_val;
        let owned_jst: Option<JsonValue>;
        if let Some(v) = raw_val {
            if is_jst_field(model, &f.camel) {
                if let Some(micros) = v.as_i64() {
                    if micros > 0 {
                        owned_jst = Some(JsonValue::from(micros + JST_MICROS));
                        raw_val = owned_jst.as_ref();
                    }
                }
            }
        }
        arr[f.key] = encode_field_val(
            &f.base,
            f.is_array,
            &f.kind,
            f.nullable,
            raw_val,
            schema,
        );
    }
    MpValue::Array(arr)
}

fn decode_field_val(field: &CompiledField, val: &MpValue, schema: &Schema) -> JsonValue {
    if val.is_nil() {
        return JsonValue::Null;
    }
    if field.is_array {
        if field.base == "byte" {
            if let MpValue::Binary(b) = val {
                return JsonValue::Array(b.iter().map(|x| JsonValue::from(*x)).collect());
            }
        }
        if let MpValue::Array(items) = val {
            let single = CompiledField {
                key: field.key,
                attr: field.attr.clone(),
                camel: field.camel.clone(),
                base: field.base.clone(),
                is_array: false,
                kind: field.kind.clone(),
                nullable: true,
            };
            return JsonValue::Array(
                items
                    .iter()
                    .map(|x| decode_field_val(&single, x, schema))
                    .collect(),
            );
        }
    }
    if field.kind == "model" {
        return from_wire_model(&field.base, val, schema);
    }
    if field.base == "DateTime" {
        if let MpValue::Ext(-1, data) = val {
            if let Some((secs, nanos)) = decode_timestamp_mp(data) {
                return JsonValue::String(timestamp_mp_to_iso(secs, nanos));
            }
        }
    }
    mp_to_json(val)
}

pub fn from_wire_model(model: &str, val: &MpValue, schema: &Schema) -> JsonValue {
    let Some(fields) = schema.keys.get(model) else {
        return mp_to_json(val);
    };
    let MpValue::Array(arr) = val else {
        return mp_to_json(val);
    };
    let mut obj = serde_json::Map::new();
    for f in fields {
        if let Some(item) = arr.get(f.key) {
            if (model == "LiveUnit" || model == "LiveUnitWithOrder")
                && (f.attr == "actors" || f.attr == "time_events")
            {
                if let MpValue::Map(pairs) = item {
                    let val_model = if f.attr == "actors" {
                        "Actor"
                    } else {
                        "TimingEvent"
                    };
                    let mut dict_obj = serde_json::Map::new();
                    for (k, v) in pairs {
                        let key_str = match k {
                            MpValue::Integer(i) => i.to_string(),
                            MpValue::String(s) => s.as_str().unwrap_or("").to_string(),
                            other => format!("{other}"),
                        };
                        dict_obj.insert(key_str, from_wire_model(val_model, v, schema));
                    }
                    obj.insert(f.attr.clone(), JsonValue::Object(dict_obj));
                    continue;
                }
            }
            let decoded = decode_field_val(f, item, schema);
            if !decoded.is_null() {
                obj.insert(f.attr.clone(), decoded);
            }
        }
    }
    JsonValue::Object(obj)
}

fn decompress_mp(val: MpValue) -> Result<MpValue> {
    match val {
        MpValue::Ext(LZ4_BLOCK_EXT, data) => {
            let mut cur = Cursor::new(&data);
            let len_val = rmpv::decode::read_value(&mut cur)?;
            let uncomp_len = len_val.as_u64().unwrap_or(0) as usize;
            let pos = cur.position() as usize;
            let raw = lz4_flex::block::decompress(&data[pos..], uncomp_len)
                .map_err(|e| anyhow::anyhow!("LZ4 decompress error: {e}"))?;
            let inner = rmpv::decode::read_value(&mut Cursor::new(&raw))?;
            decompress_mp(inner)
        }
        MpValue::Array(ref items)
            if items.len() >= 2
                && matches!(items[0], MpValue::Ext(LZ4_BLOCK_ARRAY_EXT, _)) =>
        {
            let MpValue::Ext(_, ref hdr) = items[0] else {
                unreachable!()
            };
            let mut cur = Cursor::new(hdr);
            let mut lengths: Vec<usize> = Vec::new();
            while (cur.position() as usize) < hdr.len() {
                let v = rmpv::decode::read_value(&mut cur)?;
                if let MpValue::Array(arr) = v {
                    lengths = arr.iter().filter_map(|x| x.as_u64().map(|n| n as usize)).collect();
                    break;
                } else if let Some(n) = v.as_u64() {
                    lengths.push(n as usize);
                }
            }
            let mut out = Vec::new();
            for (len, block) in lengths.iter().zip(items[1..].iter()) {
                if let MpValue::Binary(b) = block {
                    let dec = lz4_flex::block::decompress(b, *len)
                        .map_err(|e| anyhow::anyhow!("LZ4BlockArray decompress error: {e}"))?;
                    out.extend_from_slice(&dec);
                }
            }
            let inner = rmpv::decode::read_value(&mut Cursor::new(&out))?;
            decompress_mp(inner)
        }
        other => Ok(other),
    }
}

pub fn unpack_request(bytes: &[u8]) -> Result<MpValue> {
    if bytes.is_empty() {
        return Ok(MpValue::Nil);
    }
    let val = rmpv::decode::read_value(&mut Cursor::new(bytes))?;
    decompress_mp(val)
}

pub fn pack_mp(val: &MpValue) -> Vec<u8> {
    let mut buf = Vec::new();
    let _ = rmpv::encode::write_value(&mut buf, val);
    buf
}

pub fn data_object_wire(type_name: &str, obj: &JsonValue, schema: &Schema) -> Option<MpValue> {
    let union_key = *schema.unions.get(type_name)?;
    let arr = to_wire_model(type_name, obj, schema);
    Some(MpValue::Array(vec![MpValue::from(union_key), arr]))
}

pub fn empty_data_object_wire(type_name: &str, schema: &Schema) -> Option<MpValue> {
    let union_key = *schema.unions.get(type_name)?;
    Some(MpValue::Array(vec![
        MpValue::from(union_key),
        MpValue::Array(Vec::new()),
    ]))
}

pub fn fault_wire(code: &str, message: &str) -> MpValue {
    MpValue::Array(vec![
        MpValue::String(code.into()),
        MpValue::String(message.into()),
        MpValue::String("".into()),
    ])
}

pub fn deleted_wire(type_name: &str, id: i64) -> MpValue {
    MpValue::Array(vec![MpValue::String(type_name.into()), MpValue::from(id)])
}

pub fn common_response_bytes(
    result: &MpValue,
    faults: &[MpValue],
    present: &[MpValue],
    deleted: &[MpValue],
    notifications: &[MpValue],
) -> Vec<u8> {
    let mut out = Vec::with_capacity(256);
    let _ = rmpv::encode::write_value(&mut out, &MpValue::Array(faults.to_vec()));
    let _ = rmpv::encode::write_value(&mut out, result);
    let _ = rmpv::encode::write_value(&mut out, &MpValue::Array(present.to_vec()));
    let _ = rmpv::encode::write_value(&mut out, &MpValue::Array(deleted.to_vec()));
    let _ = rmpv::encode::write_value(&mut out, &MpValue::Array(notifications.to_vec()));
    out
}

pub fn common_response(
    fm_flag: &str,
    result: MpValue,
    faults: Vec<MpValue>,
    present: Vec<MpValue>,
    deleted: Vec<MpValue>,
    notifications: Vec<MpValue>,
) -> Response {
    let body = common_response_bytes(&result, &faults, &present, &deleted, &notifications);
    let mut headers = HeaderMap::new();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/vnd.msgpack"),
    );
    if let Ok(v) = HeaderValue::from_str(fm_flag) {
        headers.insert("X-FM", v);
    }
    (StatusCode::OK, headers, body).into_response()
}
