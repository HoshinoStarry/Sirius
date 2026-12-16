use anyhow::{bail, Context, Result};

const RES_XML_TYPE: u16 = 0x0003;
const RES_STRING_POOL_TYPE: u16 = 0x0001;
const RES_XML_START_ELEMENT_TYPE: u16 = 0x0102;
const RES_XML_END_ELEMENT_TYPE: u16 = 0x0103;

const STRIP_MANIFEST_ATTRS: &[&str] = &["requiredSplitTypes", "splitTypes"];
const STRIP_METADATA_NAMES: &[&str] = &[
    "com.android.vending.splits.required",
    "com.android.vending.splits",
    "com.android.vending.derived.apk.id",
    "com.android.stamp.source",
    "com.android.stamp.type",
];

fn read_u16_le(buf: &[u8], off: usize) -> Result<u16> {
    let b: [u8; 2] = buf
        .get(off..off + 2)
        .context("unexpected EOF reading u16")?
        .try_into()?;
    Ok(u16::from_le_bytes(b))
}

fn read_u32_le(buf: &[u8], off: usize) -> Result<u32> {
    let b: [u8; 4] = buf
        .get(off..off + 4)
        .context("unexpected EOF reading u32")?
        .try_into()?;
    Ok(u32::from_le_bytes(b))
}

fn read_i32_le(buf: &[u8], off: usize) -> Result<i32> {
    Ok(read_u32_le(buf, off)? as i32)
}

fn parse_string_pool(buf: &[u8], off: usize) -> Result<(Vec<String>, usize)> {
    let ctype = read_u16_le(buf, off)?;
    if ctype != RES_STRING_POOL_TYPE {
        bail!("expected RES_STRING_POOL_TYPE (0x0001), got 0x{ctype:04x}");
    }
    let chunk_size = read_u32_le(buf, off + 4)? as usize;
    let str_count = read_u32_le(buf, off + 8)? as usize;
    let _style_count = read_u32_le(buf, off + 12)?;
    let flags = read_u32_le(buf, off + 16)?;
    let str_start = read_u32_le(buf, off + 20)? as usize;
    let is_utf8 = (flags & 0x100) != 0;

    let mut strings = Vec::with_capacity(str_count);
    let base = off + str_start;
    for i in 0..str_count {
        let str_off = read_u32_le(buf, off + 28 + i * 4)? as usize;
        let mut p = base + str_off;
        if is_utf8 {
            // UTF-16 char len (1 or 2 bytes)
            let b0 = *buf.get(p).context("EOF in utf8 string pool")?;
            p += 1;
            if (b0 & 0x80) != 0 {
                p += 1;
            }
            // UTF-8 byte len (1 or 2 bytes)
            let b1 = *buf.get(p).context("EOF in utf8 string pool len")?;
            p += 1;
            let slen = if (b1 & 0x80) != 0 {
                let b2 = *buf.get(p).context("EOF in utf8 string pool len2")?;
                p += 1;
                (((b1 & 0x7f) as usize) << 8) | (b2 as usize)
            } else {
                b1 as usize
            };
            let slice = buf
                .get(p..p + slen)
                .context("utf8 string pool slice out of bounds")?;
            strings.push(String::from_utf8_lossy(slice).into_owned());
        } else {
            let mut slen = read_u16_le(buf, p)? as usize;
            p += 2;
            if (slen & 0x8000) != 0 {
                let low = read_u16_le(buf, p)? as usize;
                p += 2;
                slen = ((slen & 0x7fff) << 16) | low;
            }
            let byte_len = slen * 2;
            let slice = buf
                .get(p..p + byte_len)
                .context("utf16 string pool slice out of bounds")?;
            let units: Vec<u16> = slice
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect();
            strings.push(String::from_utf16_lossy(&units));
        }
    }
    Ok((strings, off + chunk_size))
}

fn string_at(strings: &[String], idx: i32) -> Option<&str> {
    if idx < 0 {
        return None;
    }
    strings.get(idx as usize).map(String::as_str)
}

pub fn strip_split_requirements(axml: &[u8]) -> Result<Vec<u8>> {
    if axml.len() < 16 {
        bail!("AXML too short");
    }
    let root_type = read_u16_le(axml, 0)?;
    let root_hdr_size = read_u16_le(axml, 2)? as usize;
    if root_type != RES_XML_TYPE {
        bail!("unexpected AXML root type 0x{root_type:04x}");
    }

    let (strings, pool_end) = parse_string_pool(axml, root_hdr_size)?;
    let mut out = Vec::with_capacity(axml.len());
    out.extend_from_slice(&axml[..pool_end]);

    let mut pos = pool_end;
    let mut skip_depth: usize = 0;

    while pos < axml.len() {
        let ctype = read_u16_le(axml, pos)?;
        let _hsize = read_u16_le(axml, pos + 2)? as usize;
        let csize = read_u32_le(axml, pos + 4)? as usize;
        if csize < 8 || pos + csize > axml.len() {
            bail!("invalid AXML chunk size {csize} at offset {pos}");
        }
        let chunk = &axml[pos..pos + csize];

        if skip_depth > 0 {
            if ctype == RES_XML_START_ELEMENT_TYPE {
                skip_depth += 1;
            } else if ctype == RES_XML_END_ELEMENT_TYPE {
                skip_depth -= 1;
            }
            pos += csize;
            continue;
        }

        if ctype == RES_XML_START_ELEMENT_TYPE {
            let name_idx = read_i32_le(chunk, 20)?;
            let tag_name = string_at(&strings, name_idx).unwrap_or("");
            let attr_start = read_u16_le(chunk, 24)? as usize;
            let attr_size = read_u16_le(chunk, 26)? as usize;
            let attr_count = read_u16_le(chunk, 28)? as usize;
            let attrs_base = 16 + attr_start;

            if tag_name == "meta-data" && attr_size >= 20 {
                let mut should_drop = false;
                for i in 0..attr_count {
                    let ap = attrs_base + i * attr_size;
                    let a_name_idx = read_i32_le(chunk, ap + 4)?;
                    let a_type = *chunk.get(ap + 15).context("EOF reading attr type")?;
                    let a_data = read_i32_le(chunk, ap + 16)?;
                    let a_name = string_at(&strings, a_name_idx).unwrap_or("");
                    if a_name == "name" && a_type == 0x03 {
                        if let Some(val) = string_at(&strings, a_data) {
                            if STRIP_METADATA_NAMES.contains(&val) {
                                should_drop = true;
                                break;
                            }
                        }
                    }
                }
                if should_drop {
                    skip_depth = 1;
                    pos += csize;
                    continue;
                }
            }

            if tag_name == "manifest" && attr_size >= 20 {
                let mut kept_attrs: Vec<&[u8]> = Vec::with_capacity(attr_count);
                for i in 0..attr_count {
                    let ap = attrs_base + i * attr_size;
                    let a_name_idx = read_i32_le(chunk, ap + 4)?;
                    let a_name = string_at(&strings, a_name_idx).unwrap_or("");
                    if !STRIP_MANIFEST_ATTRS.contains(&a_name) {
                        kept_attrs.push(&chunk[ap..ap + attr_size]);
                    }
                }
                if kept_attrs.len() != attr_count {
                    let new_chunk_size = attrs_base + kept_attrs.len() * attr_size;
                    let mut patched_chunk = Vec::with_capacity(new_chunk_size);
                    patched_chunk.extend_from_slice(&chunk[..attrs_base]);
                    for a in &kept_attrs {
                        patched_chunk.extend_from_slice(a);
                    }
                    // Update chunk size & attributeCount
                    patched_chunk[4..8].copy_from_slice(&(new_chunk_size as u32).to_le_bytes());
                    patched_chunk[28..30]
                        .copy_from_slice(&(kept_attrs.len() as u16).to_le_bytes());
                    out.extend_from_slice(&patched_chunk);
                    pos += csize;
                    continue;
                }
            }
        }

        out.extend_from_slice(chunk);
        pos += csize;
    }

    let total_len = out.len() as u32;
    out[4..8].copy_from_slice(&total_len.to_le_bytes());
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encode_utf8_string_pool(strs: &[&str]) -> Vec<u8> {
        let mut str_data = Vec::new();
        let mut offsets = Vec::with_capacity(strs.len());
        for s in strs {
            offsets.push(str_data.len() as u32);
            let bytes = s.as_bytes();
            str_data.push(bytes.len() as u8);
            str_data.push(bytes.len() as u8);
            str_data.extend_from_slice(bytes);
            str_data.push(0);
        }
        while str_data.len() % 4 != 0 {
            str_data.push(0);
        }
        let header_size = 28u32;
        let str_start = header_size + (strs.len() as u32) * 4;
        let chunk_size = str_start + str_data.len() as u32;

        let mut out = Vec::new();
        out.extend_from_slice(&RES_STRING_POOL_TYPE.to_le_bytes());
        out.extend_from_slice(&(header_size as u16).to_le_bytes());
        out.extend_from_slice(&chunk_size.to_le_bytes());
        out.extend_from_slice(&(strs.len() as u32).to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes()); // styleCount
        out.extend_from_slice(&0x100u32.to_le_bytes()); // UTF-8
        out.extend_from_slice(&str_start.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes()); // styleStart
        for o in offsets {
            out.extend_from_slice(&o.to_le_bytes());
        }
        out.extend_from_slice(&str_data);
        out
    }

    fn make_start_elem(name_idx: i32, attrs: &[(i32, u8, i32)]) -> Vec<u8> {
        let chunk_size = 36 + attrs.len() * 20;
        let mut out = Vec::with_capacity(chunk_size);
        out.extend_from_slice(&RES_XML_START_ELEMENT_TYPE.to_le_bytes());
        out.extend_from_slice(&16u16.to_le_bytes());
        out.extend_from_slice(&(chunk_size as u32).to_le_bytes());
        out.extend_from_slice(&1u32.to_le_bytes()); // lineNumber
        out.extend_from_slice(&(-1i32).to_le_bytes()); // comment
        out.extend_from_slice(&(-1i32).to_le_bytes()); // ns
        out.extend_from_slice(&name_idx.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes()); // attrStart
        out.extend_from_slice(&20u16.to_le_bytes()); // attrSize
        out.extend_from_slice(&(attrs.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // idIdx
        out.extend_from_slice(&0u16.to_le_bytes()); // classIdx
        out.extend_from_slice(&0u16.to_le_bytes()); // styleIdx
        for &(aname, atype, adata) in attrs {
            out.extend_from_slice(&(-1i32).to_le_bytes()); // ns
            out.extend_from_slice(&aname.to_le_bytes());
            out.extend_from_slice(&(-1i32).to_le_bytes()); // rawValue
            out.extend_from_slice(&8u16.to_le_bytes());
            out.push(0);
            out.push(atype);
            out.extend_from_slice(&adata.to_le_bytes());
        }
        out
    }

    fn make_end_elem(name_idx: i32) -> Vec<u8> {
        let mut out = Vec::with_capacity(24);
        out.extend_from_slice(&RES_XML_END_ELEMENT_TYPE.to_le_bytes());
        out.extend_from_slice(&16u16.to_le_bytes());
        out.extend_from_slice(&24u32.to_le_bytes());
        out.extend_from_slice(&1u32.to_le_bytes());
        out.extend_from_slice(&(-1i32).to_le_bytes());
        out.extend_from_slice(&(-1i32).to_le_bytes());
        out.extend_from_slice(&name_idx.to_le_bytes());
        out
    }

    #[test]
    fn strips_split_attrs_and_vending_metadata() {
        let strs = [
            "manifest",                            // 0
            "package",                             // 1
            "com.kms.worlddaistar",                // 2
            "requiredSplitTypes",                  // 3
            "base__abi",                           // 4
            "splitTypes",                          // 5
            "meta-data",                           // 6
            "name",                                // 7
            "com.android.vending.splits.required", // 8
            "com.kms.custom",                      // 9
        ];
        let pool = encode_utf8_string_pool(&strs);
        let manifest_start = make_start_elem(0, &[(1, 0x03, 2), (3, 0x03, 4), (5, 0x03, 4)]);
        let bad_meta_start = make_start_elem(6, &[(7, 0x03, 8)]);
        let bad_meta_end = make_end_elem(6);
        let good_meta_start = make_start_elem(6, &[(7, 0x03, 9)]);
        let good_meta_end = make_end_elem(6);
        let manifest_end = make_end_elem(0);

        let mut axml = Vec::new();
        axml.extend_from_slice(&RES_XML_TYPE.to_le_bytes());
        axml.extend_from_slice(&8u16.to_le_bytes());
        axml.extend_from_slice(&0u32.to_le_bytes());
        axml.extend_from_slice(&pool);
        axml.extend_from_slice(&manifest_start);
        axml.extend_from_slice(&bad_meta_start);
        axml.extend_from_slice(&bad_meta_end);
        axml.extend_from_slice(&good_meta_start);
        axml.extend_from_slice(&good_meta_end);
        axml.extend_from_slice(&manifest_end);
        let orig_len = axml.len() as u32;
        axml[4..8].copy_from_slice(&orig_len.to_le_bytes());

        let stripped = strip_split_requirements(&axml).unwrap();
        assert_eq!(read_u32_le(&stripped, 4).unwrap() as usize, stripped.len());
        // manifest should now only have 1 attr (package) instead of 3, and bad_meta removed
        let expected_removed = 2 * 20 + bad_meta_start.len() + bad_meta_end.len();
        assert_eq!(stripped.len(), axml.len() - expected_removed);

        // Parse back chunks to verify only good_meta remains
        let (_, pool_end) = parse_string_pool(&stripped, 8).unwrap();
        let mut p = pool_end;
        let mut tags = Vec::new();
        while p < stripped.len() {
            let ct = read_u16_le(&stripped, p).unwrap();
            let cs = read_u32_le(&stripped, p + 4).unwrap() as usize;
            if ct == RES_XML_START_ELEMENT_TYPE {
                let ni = read_i32_le(&stripped, p + 20).unwrap();
                let ac = read_u16_le(&stripped, p + 28).unwrap();
                tags.push((strs[ni as usize], ac));
            }
            p += cs;
        }
        assert_eq!(tags, vec![("manifest", 1), ("meta-data", 1)]);
    }
}
