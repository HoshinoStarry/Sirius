use anyhow::{bail, Context, Result};

const OFFICIAL_API_URL: &str = "https://lb-api.wds-stellarium.com";
const OFFICIAL_SUPPORT_URL: &str = "https://support.wds-stellarium.com";

#[derive(Debug, Clone)]
struct SerializedObjectEntry {
    table_offset: usize,
    path_id: i64,
    byte_start: u64,
    byte_size: i32,
    _type_id: i32,
}

#[derive(Debug, Clone)]
struct ParsedSerializedFile {
    little_endian: bool,
    data_offset: u64,
    file_size: u64,
    objects: Vec<SerializedObjectEntry>,
}

fn align4(n: usize) -> usize {
    (n + 3) & !3
}

fn align8(n: usize) -> usize {
    (n + 7) & !7
}

fn read_u32(buf: &[u8], off: usize, le: bool) -> Result<u32> {
    let bytes: [u8; 4] = buf
        .get(off..off + 4)
        .context("unexpected EOF reading u32")?
        .try_into()?;
    Ok(if le {
        u32::from_le_bytes(bytes)
    } else {
        u32::from_be_bytes(bytes)
    })
}

fn read_i32(buf: &[u8], off: usize, le: bool) -> Result<i32> {
    Ok(read_u32(buf, off, le)? as i32)
}

fn read_u16(buf: &[u8], off: usize, le: bool) -> Result<u16> {
    let bytes: [u8; 2] = buf
        .get(off..off + 2)
        .context("unexpected EOF reading u16")?
        .try_into()?;
    Ok(if le {
        u16::from_le_bytes(bytes)
    } else {
        u16::from_be_bytes(bytes)
    })
}

fn read_i16(buf: &[u8], off: usize, le: bool) -> Result<i16> {
    Ok(read_u16(buf, off, le)? as i16)
}

fn read_u64(buf: &[u8], off: usize, le: bool) -> Result<u64> {
    let bytes: [u8; 8] = buf
        .get(off..off + 8)
        .context("unexpected EOF reading u64")?
        .try_into()?;
    Ok(if le {
        u64::from_le_bytes(bytes)
    } else {
        u64::from_be_bytes(bytes)
    })
}

fn read_i64(buf: &[u8], off: usize, le: bool) -> Result<i64> {
    Ok(read_u64(buf, off, le)? as i64)
}

fn parse_serialized_file(data: &[u8]) -> Result<ParsedSerializedFile> {
    if data.len() < 48 {
        bail!("SerializedFile too short ({} bytes)", data.len());
    }
    let m_version = read_u32(data, 8, false)?;
    if m_version < 22 {
        bail!("Unsupported Unity SerializedFile version: {m_version}");
    }
    let endian = data[16];
    let little_endian = endian == 0;
    let _meta_size = read_u32(data, 20, false)?;
    let file_size = read_u64(data, 24, false)?;
    let data_offset = read_u64(data, 32, false)?;
    // bytes 40..48: unknown (u64)

    let mut pos = 48usize;
    // unityVersion null-terminated string
    let rel_end = data[pos..]
        .iter()
        .position(|&b| b == 0)
        .context("unterminated unityVersion string")?;
    pos += rel_end + 1;

    let _target_platform = read_i32(data, pos, little_endian)?;
    pos += 4;
    let enable_type_tree = *data.get(pos).context("EOF reading enable_type_tree")?;
    pos += 1;
    if enable_type_tree != 0 {
        bail!("SerializedFile with type tree is not supported for patching");
    }
    let type_count = read_i32(data, pos, little_endian)?;
    pos += 4;
    if type_count < 0 || type_count > 100_000 {
        bail!("Invalid type_count: {type_count}");
    }
    for _ in 0..type_count {
        let class_id = read_i32(data, pos, little_endian)?;
        pos += 4;
        let _is_stripped = *data.get(pos).context("EOF reading is_stripped")?;
        pos += 1;
        let script_type_idx = read_i16(data, pos, little_endian)?;
        pos += 2;
        if class_id == 114 || script_type_idx >= 0 {
            pos += 16; // m_ScriptID
        }
        pos += 16; // m_OldTypeHash
    }

    let obj_count = read_i32(data, pos, little_endian)?;
    pos += 4;
    if obj_count <= 0 || obj_count > 1_000_000 {
        bail!("Invalid obj_count: {obj_count}");
    }

    let mut objects = Vec::with_capacity(obj_count as usize);
    for _ in 0..obj_count {
        pos = align4(pos);
        if pos + 24 > data.len() {
            bail!("EOF reading object entry at {pos}");
        }
        let table_offset = pos;
        let path_id = read_i64(data, pos, little_endian)?;
        let byte_start = read_u64(data, pos + 8, little_endian)?;
        let byte_size = read_i32(data, pos + 16, little_endian)?;
        let type_id = read_i32(data, pos + 20, little_endian)?;
        pos += 24;
        objects.push(SerializedObjectEntry {
            table_offset,
            path_id,
            byte_start,
            byte_size,
            _type_id: type_id,
        });
    }

    Ok(ParsedSerializedFile {
        little_endian,
        data_offset,
        file_size,
        objects,
    })
}

fn find_unity_string_range(obj: &[u8], target: &str) -> Option<(usize, usize)> {
    let needle = target.as_bytes();
    let mut start = 4usize;
    while start + needle.len() <= obj.len() {
        let rel = obj[start..]
            .windows(needle.len())
            .position(|w| w == needle)?;
        let str_off = start + rel;
        let len = u32::from_le_bytes(obj[str_off - 4..str_off].try_into().ok()?) as usize;
        if len == needle.len() {
            let total_end = str_off + align4(len);
            if total_end <= obj.len() {
                return Some((str_off - 4, total_end));
            }
        }
        start = str_off + 1;
    }
    None
}

fn read_unity_string(obj: &[u8], off: usize) -> Result<(String, usize)> {
    if off + 4 > obj.len() {
        bail!("EOF reading Unity string length at {off}");
    }
    let len = u32::from_le_bytes(obj[off..off + 4].try_into()?) as usize;
    let str_start = off + 4;
    let str_end = str_start + len;
    let next_off = str_start + align4(len);
    if next_off > obj.len() {
        bail!("Unity string out of bounds at {off} (len={len})");
    }
    let s = std::str::from_utf8(&obj[str_start..str_end])
        .context("invalid UTF-8 in Unity string")?
        .to_string();
    Ok((s, next_off))
}

fn encode_unity_string(s: &str) -> Vec<u8> {
    let bytes = s.as_bytes();
    let padded = align4(bytes.len());
    let mut out = Vec::with_capacity(4 + padded);
    out.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(bytes);
    out.resize(4 + padded, 0);
    out
}

fn replace_range(buf: &[u8], range: (usize, usize), replacement: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(buf.len() - (range.1 - range.0) + replacement.len());
    out.extend_from_slice(&buf[..range.0]);
    out.extend_from_slice(replacement);
    out.extend_from_slice(&buf[range.1..]);
    out
}

/// Parse the known `ApplicationConfig` MonoBehaviour field sequence to locate
/// `(client_version, support_url_range, api_url_range)` reliably even if URLs were previously patched.
fn inspect_application_config_fields(
    obj: &[u8],
) -> Option<(Option<String>, (usize, usize), (usize, usize))> {
    // MonoBehaviour header: m_GameObject (12), m_Enabled (4), m_Script (12) => m_Name at 28
    if obj.len() < 60 {
        return None;
    }
    let (name, mut pos) = read_unity_string(obj, 28).ok()?;
    if name != "ApplicationConfig" {
        return None;
    }
    // isProductionEnvironment (4 bytes, int/bool aligned to 4)
    pos += 4;
    let (_product_name, p1) = read_unity_string(obj, pos).ok()?;
    let (_bundle_id, p2) = read_unity_string(obj, p1).ok()?;
    let (_android_key, p3) = read_unity_string(obj, p2).ok()?;
    let (client_ver, p4) = read_unity_string(obj, p3).ok()?;
    let (_build_num, p5) = read_unity_string(obj, p4).ok()?;
    let (_ver_with_build, p6) = read_unity_string(obj, p5).ok()?;
    let (support_str, p7) = read_unity_string(obj, p6).ok()?;
    let (api_str, p8) = read_unity_string(obj, p7).ok()?;
    if !(support_str.starts_with("http://") || support_str.starts_with("https://")) {
        return None;
    }
    if !(api_str.starts_with("http://") || api_str.starts_with("https://")) {
        return None;
    }
    let ver = if client_ver.trim().is_empty() {
        None
    } else {
        Some(client_ver)
    };
    Some((ver, (p6, p7), (p7, p8)))
}

pub fn patch_sharedassets0(
    data: &[u8],
    new_api_url: &str,
    new_support_url: Option<&str>,
) -> Result<(Vec<u8>, Option<String>)> {
    let clean_api = new_api_url.trim().trim_end_matches('/');
    if !(clean_api.starts_with("https://") || clean_api.starts_with("http://")) {
        bail!("api_url must start with http:// or https:// (got {clean_api:?})");
    }
    let clean_support = new_support_url
        .map(|s| s.trim().trim_end_matches('/'))
        .filter(|s| s.starts_with("https://") || s.starts_with("http://"));

    let parsed = parse_serialized_file(data)?;
    if parsed.file_size as usize != data.len() {
        bail!(
            "SerializedFile size mismatch: header={}, actual={}",
            parsed.file_size,
            data.len()
        );
    }

    let mut target_idx = None;
    for (idx, obj) in parsed.objects.iter().enumerate() {
        if obj.byte_size <= 0 {
            continue;
        }
        let abs_start = parsed.data_offset as usize + obj.byte_start as usize;
        let abs_end = abs_start + obj.byte_size as usize;
        let Some(slice) = data.get(abs_start..abs_end) else {
            continue;
        };
        if slice.windows(17).any(|w| w == b"ApplicationConfig")
            && (slice
                .windows(OFFICIAL_API_URL.len())
                .any(|w| w == OFFICIAL_API_URL.as_bytes())
                || inspect_application_config_fields(slice).is_some())
        {
            target_idx = Some(idx);
            break;
        }
    }

    let target_idx =
        target_idx.context("ApplicationConfig object not found in sharedassets0.assets")?;
    let target = &parsed.objects[target_idx];
    let abs_start = parsed.data_offset as usize + target.byte_start as usize;
    let old_size = target.byte_size as usize;
    let abs_end = abs_start + old_size;
    let orig_obj = &data[abs_start..abs_end];

    let (client_version, support_range, api_range) =
        if let Some((ver, sr, ar)) = inspect_application_config_fields(orig_obj) {
            (ver, Some(sr), ar)
        } else {
            let ar = find_unity_string_range(orig_obj, OFFICIAL_API_URL)
                .context("ApplicationConfig API endpoint field not found")?;
            let sr = find_unity_string_range(orig_obj, OFFICIAL_SUPPORT_URL);
            (None, sr, ar)
        };

    // Apply replacements from higher offset to lower offset (or rebuild cleanly)
    let mut new_obj = orig_obj.to_vec();
    if let Some(sup_url) = clean_support {
        if let Some(sr) = support_range {
            if sr.1 <= api_range.0 {
                // Replace higher offset first so lower offset stays valid
                new_obj = replace_range(&new_obj, api_range, &encode_unity_string(clean_api));
                new_obj = replace_range(&new_obj, sr, &encode_unity_string(sup_url));
            } else {
                new_obj = replace_range(&new_obj, sr, &encode_unity_string(sup_url));
                new_obj = replace_range(&new_obj, api_range, &encode_unity_string(clean_api));
            }
        } else {
            new_obj = replace_range(&new_obj, api_range, &encode_unity_string(clean_api));
        }
    } else {
        new_obj = replace_range(&new_obj, api_range, &encode_unity_string(clean_api));
    }

    let new_size = new_obj.len();
    let old_padded = align8(old_size);
    let new_padded = align8(new_size);
    let delta: i64 = new_padded as i64 - old_padded as i64;

    // Validate there is no overlap with adjacent objects in the original file
    let old_span_end = abs_start + old_padded;
    if old_span_end > data.len() {
        bail!("Target object padded span exceeds file length");
    }

    let new_file_size = (data.len() as i64 + delta) as u64;
    let mut out = Vec::with_capacity(new_file_size as usize);
    out.extend_from_slice(&data[..abs_start]);
    out.extend_from_slice(&new_obj);
    out.resize(abs_start + new_padded, 0);
    out.extend_from_slice(&data[old_span_end..]);

    // Update header m_FileSize (big-endian u64 at offset 24)
    out[24..32].copy_from_slice(&new_file_size.to_be_bytes());

    // Update target object's byte_size and shift subsequent objects' byte_start
    let le = parsed.little_endian;
    let write_i32 = |buf: &mut [u8], off: usize, v: i32| {
        let b = if le { v.to_le_bytes() } else { v.to_be_bytes() };
        buf[off..off + 4].copy_from_slice(&b);
    };
    let write_u64 = |buf: &mut [u8], off: usize, v: u64| {
        let b = if le { v.to_le_bytes() } else { v.to_be_bytes() };
        buf[off..off + 8].copy_from_slice(&b);
    };

    write_i32(&mut out, target.table_offset + 16, new_size as i32);
    for obj in &parsed.objects {
        if obj.byte_start > target.byte_start {
            let shifted = (obj.byte_start as i64 + delta) as u64;
            write_u64(&mut out, obj.table_offset + 8, shifted);
        }
    }

    verify_sharedassets0(&out, clean_api)?;
    Ok((out, client_version))
}

pub fn verify_sharedassets0(data: &[u8], expected_api_url: &str) -> Result<()> {
    let parsed = parse_serialized_file(data)?;
    if parsed.file_size as usize != data.len() {
        bail!(
            "verified m_FileSize ({}) != actual length ({})",
            parsed.file_size,
            data.len()
        );
    }

    let mut found_app_cfg = false;
    for obj in &parsed.objects {
        if obj.byte_size < 0 {
            bail!("negative byte_size for path_id {}", obj.path_id);
        }
        let abs_start = parsed.data_offset as usize + obj.byte_start as usize;
        let abs_end = abs_start + obj.byte_size as usize;
        if abs_end > data.len() {
            bail!(
                "object path_id {} out of bounds ({}..{} > {})",
                obj.path_id,
                abs_start,
                abs_end,
                data.len()
            );
        }
        let slice = &data[abs_start..abs_end];
        if slice.windows(17).any(|w| w == b"ApplicationConfig") {
            if let Some((_, _, api_range)) = inspect_application_config_fields(slice) {
                let (api_val, _) = read_unity_string(slice, api_range.0)?;
                if api_val != expected_api_url {
                    bail!(
                        "ApplicationConfig apiEndPoint mismatch: expected {expected_api_url:?}, got {api_val:?}"
                    );
                }
                found_app_cfg = true;
            } else if find_unity_string_range(slice, expected_api_url).is_some() {
                found_app_cfg = true;
            }
        }
    }
    if !found_app_cfg {
        bail!("ApplicationConfig with expected API URL not found after patching");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_synthetic_sharedassets0(api_url: &str, support_url: &str) -> Vec<u8> {
        // Object 0: dummy 16 bytes
        let obj0 = vec![0x11u8; 16];
        // Object 1: ApplicationConfig
        let mut obj1 = Vec::new();
        obj1.extend_from_slice(&[0u8; 12]);
        obj1.extend_from_slice(&1u32.to_le_bytes());
        obj1.extend_from_slice(&1u32.to_le_bytes());
        obj1.extend_from_slice(&467u64.to_le_bytes());
        obj1.extend_from_slice(&encode_unity_string("ApplicationConfig"));
        obj1.extend_from_slice(&1u32.to_le_bytes());
        obj1.extend_from_slice(&encode_unity_string("ユメステ"));
        obj1.extend_from_slice(&encode_unity_string("com.kms.worlddaistar"));
        obj1.extend_from_slice(&encode_unity_string("a1835f9510"));
        obj1.extend_from_slice(&encode_unity_string("2.31.3"));
        obj1.extend_from_slice(&encode_unity_string("425"));
        obj1.extend_from_slice(&encode_unity_string("2.31.3.425"));
        obj1.extend_from_slice(&encode_unity_string(support_url));
        obj1.extend_from_slice(&encode_unity_string(api_url));
        obj1.extend_from_slice(&[0xAAu8; 24]); // trailing fields

        // Object 2: dummy 32 bytes after ApplicationConfig
        let obj2 = vec![0x22u8; 32];

        // Build metadata
        let mut meta = Vec::new();
        meta.extend_from_slice(b"2022.3.62f2\0");
        meta.extend_from_slice(&13i32.to_le_bytes()); // platform
        meta.push(0u8); // enable_type_tree = false
        meta.extend_from_slice(&1i32.to_le_bytes()); // type_count = 1
        meta.extend_from_slice(&114i32.to_le_bytes()); // class_id = 114
        meta.push(0u8); // is_stripped
        meta.extend_from_slice(&0i16.to_le_bytes()); // script_type_idx
        meta.extend_from_slice(&[0x55u8; 16]); // script_id
        meta.extend_from_slice(&[0x66u8; 16]); // old_type_hash
        meta.extend_from_slice(&3i32.to_le_bytes()); // obj_count = 3

        let obj0_start = 0u64;
        let obj1_start = align8(obj0.len()) as u64;
        let obj2_start = obj1_start + align8(obj1.len()) as u64;

        let mut push_obj = |path_id: i64, start: u64, size: usize| {
            while (48 + meta.len()) % 4 != 0 {
                meta.push(0);
            }
            meta.extend_from_slice(&path_id.to_le_bytes());
            meta.extend_from_slice(&start.to_le_bytes());
            meta.extend_from_slice(&(size as i32).to_le_bytes());
            meta.extend_from_slice(&0i32.to_le_bytes());
        };
        push_obj(1, obj0_start, obj0.len());
        push_obj(2, obj1_start, obj1.len());
        push_obj(3, obj2_start, obj2.len());

        let meta_size = meta.len() as u32;
        let data_offset = align8(48 + meta.len()) as u64;
        let total_data = align8(obj0.len()) + align8(obj1.len()) + obj2.len();
        let file_size = data_offset + total_data as u64;

        let mut out = Vec::with_capacity(file_size as usize);
        out.extend_from_slice(&0u32.to_be_bytes());
        out.extend_from_slice(&0u32.to_be_bytes());
        out.extend_from_slice(&22u32.to_be_bytes()); // m_Version = 22
        out.extend_from_slice(&0u32.to_be_bytes());
        out.push(0u8); // endian = LE
        out.extend_from_slice(&[0u8; 3]);
        out.extend_from_slice(&meta_size.to_be_bytes());
        out.extend_from_slice(&file_size.to_be_bytes());
        out.extend_from_slice(&data_offset.to_be_bytes());
        out.extend_from_slice(&0u64.to_be_bytes());
        out.extend_from_slice(&meta);
        out.resize(data_offset as usize, 0);
        out.extend_from_slice(&obj0);
        out.resize(data_offset as usize + obj1_start as usize, 0);
        out.extend_from_slice(&obj1);
        out.resize(data_offset as usize + obj2_start as usize, 0);
        out.extend_from_slice(&obj2);
        out
    }

    #[test]
    fn patches_shorter_longer_and_same_length_urls() {
        let orig = build_synthetic_sharedassets0(OFFICIAL_API_URL, OFFICIAL_SUPPORT_URL);
        for target_api in [
            "https://a.io",
            "https://sirius.example.com:18443",
            "https://very-long-subdomain.sirius-private-server.example.org/api-root",
        ] {
            let (patched, ver) =
                patch_sharedassets0(&orig, target_api, Some("https://portal.example.com")).unwrap();
            assert_eq!(ver.as_deref(), Some("2.31.3"));
            verify_sharedassets0(&patched, target_api).unwrap();

            // Also verify object 2 shifted cleanly and kept its trailing 0x22 bytes
            let p = parse_serialized_file(&patched).unwrap();
            let obj2 = &p.objects[2];
            let s = p.data_offset as usize + obj2.byte_start as usize;
            assert_eq!(&patched[s..s + 32], &[0x22u8; 32]);

            // Verify re-patching an already-patched file works too
            let (repatched, _) =
                patch_sharedassets0(&patched, "https://new.example.net", None).unwrap();
            verify_sharedassets0(&repatched, "https://new.example.net").unwrap();
        }
    }
}
