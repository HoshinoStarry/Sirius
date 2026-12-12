use crate::assets::routes::load_unpacked_asset_bytes;
use crate::config::AppConfig;
use crate::db::Db;
use anyhow::{anyhow, bail, Result};
use astc_decode::{astc_decode, Footprint};
use image::imageops::FilterType;
use md5::{Digest as _, Md5};
use rand::Rng;

#[derive(Debug, Clone)]
pub struct BundleNode {
    pub name: String,
    pub offset: usize,
    pub size: usize,
    pub flags: u32,
}

#[derive(Debug, Clone)]
pub struct ParsedTexture2D {
    pub path_id: i64,
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub texture_format: i32,
    pub mip_count: i32,
    pub raw_image_data: Vec<u8>,
}

pub struct UnityBundle {
    pub unity_version: String,
    pub unity_revision: String,
    pub nodes: Vec<BundleNode>,
    pub data: Vec<u8>,
}

impl UnityBundle {
    pub fn node_slice(&self, node: &BundleNode) -> Option<&[u8]> {
        let end = node.offset.checked_add(node.size)?;
        if end <= self.data.len() {
            Some(&self.data[node.offset..end])
        } else {
            None
        }
    }

    pub fn find_node_by_stream_path(&self, stream_path: &str) -> Option<&BundleNode> {
        let base = stream_path
            .trim()
            .rsplit('/')
            .next()
            .unwrap_or("")
            .trim();
        if base.is_empty() {
            return None;
        }
        self.nodes
            .iter()
            .find(|n| n.name == base || n.name.ends_with(base))
    }
}

fn read_cstr(buf: &[u8], pos: &mut usize) -> Result<String> {
    let start = *pos;
    if start >= buf.len() {
        bail!("unexpected EOF reading cstr");
    }
    let rel = buf[start..]
        .iter()
        .position(|&b| b == 0)
        .ok_or_else(|| anyhow!("unterminated cstr"))?;
    *pos = start + rel + 1;
    Ok(String::from_utf8_lossy(&buf[start..start + rel]).into_owned())
}

fn read_u16_be(buf: &[u8], pos: &mut usize) -> Result<u16> {
    let p = *pos;
    if p + 2 > buf.len() {
        bail!("EOF reading u16");
    }
    *pos = p + 2;
    Ok(u16::from_be_bytes([buf[p], buf[p + 1]]))
}

fn read_u32_be(buf: &[u8], pos: &mut usize) -> Result<u32> {
    let p = *pos;
    if p + 4 > buf.len() {
        bail!("EOF reading u32");
    }
    *pos = p + 4;
    Ok(u32::from_be_bytes([buf[p], buf[p + 1], buf[p + 2], buf[p + 3]]))
}

fn read_u64_be(buf: &[u8], pos: &mut usize) -> Result<u64> {
    let p = *pos;
    if p + 8 > buf.len() {
        bail!("EOF reading u64");
    }
    *pos = p + 8;
    Ok(u64::from_be_bytes(buf[p..p + 8].try_into().unwrap()))
}

fn read_u32_ed(buf: &[u8], pos: &mut usize, le: bool) -> Result<u32> {
    let p = *pos;
    if p + 4 > buf.len() {
        bail!("EOF reading u32");
    }
    *pos = p + 4;
    let b: [u8; 4] = buf[p..p + 4].try_into().unwrap();
    Ok(if le { u32::from_le_bytes(b) } else { u32::from_be_bytes(b) })
}

fn read_i32_ed(buf: &[u8], pos: &mut usize, le: bool) -> Result<i32> {
    Ok(read_u32_ed(buf, pos, le)? as i32)
}

fn read_u64_ed(buf: &[u8], pos: &mut usize, le: bool) -> Result<u64> {
    let p = *pos;
    if p + 8 > buf.len() {
        bail!("EOF reading u64");
    }
    *pos = p + 8;
    let b: [u8; 8] = buf[p..p + 8].try_into().unwrap();
    Ok(if le { u64::from_le_bytes(b) } else { u64::from_be_bytes(b) })
}

fn read_i64_ed(buf: &[u8], pos: &mut usize, le: bool) -> Result<i64> {
    Ok(read_u64_ed(buf, pos, le)? as i64)
}

fn decompress_unity_block(raw: &[u8], comp_type: u32, uncomp_size: usize) -> Result<Vec<u8>> {
    match comp_type {
        0 => Ok(raw.to_vec()),
        2 | 3 => lz4_flex::block::decompress(raw, uncomp_size)
            .map_err(|e| anyhow!("LZ4 block decompress failed: {e}")),
        other => bail!("unsupported UnityFS compression type: {other}"),
    }
}

pub fn parse_unity_fs(bytes: &[u8]) -> Result<UnityBundle> {
    let mut pos = 0usize;
    let sig = read_cstr(bytes, &mut pos)?;
    if sig != "UnityFS" {
        bail!("not a UnityFS bundle (sig={sig:?})");
    }
    let format_ver = read_u32_be(bytes, &mut pos)?;
    let unity_version = read_cstr(bytes, &mut pos)?;
    let unity_revision = read_cstr(bytes, &mut pos)?;
    let _total_size = read_u64_be(bytes, &mut pos)?;
    let comp_bi_sz = read_u32_be(bytes, &mut pos)? as usize;
    let uncomp_bi_sz = read_u32_be(bytes, &mut pos)? as usize;
    let flags = read_u32_be(bytes, &mut pos)?;

    if format_ver >= 7 {
        pos = (pos + 15) & !15;
    }

    let bi_comp = if (flags & 0x80) != 0 {
        if comp_bi_sz > bytes.len() {
            bail!("compressed blocksInfo exceeds bundle length");
        }
        &bytes[bytes.len() - comp_bi_sz..]
    } else {
        if pos + comp_bi_sz > bytes.len() {
            bail!("blocksInfo out of bounds");
        }
        let s = &bytes[pos..pos + comp_bi_sz];
        pos += comp_bi_sz;
        s
    };

    let bi = decompress_unity_block(bi_comp, flags & 0x3F, uncomp_bi_sz)?;
    if bi.len() < 20 {
        bail!("blocksInfo too short");
    }
    let mut bp = 16usize; // 16-byte hash
    let num_blocks = read_u32_be(&bi, &mut bp)? as usize;
    let mut blocks = Vec::with_capacity(num_blocks);
    for _ in 0..num_blocks {
        let u_sz = read_u32_be(&bi, &mut bp)? as usize;
        let c_sz = read_u32_be(&bi, &mut bp)? as usize;
        let bflags = read_u16_be(&bi, &mut bp)? as u32;
        blocks.push((u_sz, c_sz, bflags));
    }

    let num_nodes = read_u32_be(&bi, &mut bp)? as usize;
    let mut nodes = Vec::with_capacity(num_nodes);
    for _ in 0..num_nodes {
        let offset = read_u64_be(&bi, &mut bp)? as usize;
        let size = read_u64_be(&bi, &mut bp)? as usize;
        let nflags = read_u32_be(&bi, &mut bp)?;
        let name = read_cstr(&bi, &mut bp)?;
        nodes.push(BundleNode {
            name,
            offset,
            size,
            flags: nflags,
        });
    }

    if (flags & 0x200) != 0 {
        pos = (pos + 15) & !15;
    }

    let mut data = Vec::with_capacity(blocks.iter().map(|b| b.0).sum());
    for (u_sz, c_sz, bflags) in blocks {
        if pos + c_sz > bytes.len() {
            bail!("block chunk out of bounds");
        }
        let chunk = &bytes[pos..pos + c_sz];
        pos += c_sz;
        let decomp = decompress_unity_block(chunk, bflags & 0x3F, u_sz)?;
        data.extend_from_slice(&decomp);
    }

    Ok(UnityBundle {
        unity_version,
        unity_revision,
        nodes,
        data,
    })
}

fn align_up_16(v: &mut Vec<u8>) {
    while (v.len() & 15) != 0 {
        v.push(0);
    }
}

fn write_cstr(v: &mut Vec<u8>, s: &str) {
    v.extend_from_slice(s.as_bytes());
    v.push(0);
}

pub fn pack_unity_fs(bundle: &UnityBundle) -> Result<Vec<u8>> {
    const CHUNK_SZ: usize = 131_072;
    let mut blocks: Vec<(u32, u32, u16)> = Vec::new();
    let mut block_payload = Vec::new();

    if bundle.data.is_empty() {
        blocks.push((0, 0, 0));
    } else {
        for chunk in bundle.data.chunks(CHUNK_SZ) {
            let comp = lz4_flex::block::compress(chunk);
            if comp.len() < chunk.len() {
                blocks.push((chunk.len() as u32, comp.len() as u32, 0x0003));
                block_payload.extend_from_slice(&comp);
            } else {
                blocks.push((chunk.len() as u32, chunk.len() as u32, 0x0000));
                block_payload.extend_from_slice(chunk);
            }
        }
    }

    let mut bi_raw = Vec::new();
    bi_raw.extend_from_slice(&[0u8; 16]); // hash
    bi_raw.extend_from_slice(&(blocks.len() as u32).to_be_bytes());
    for (u_sz, c_sz, bflags) in &blocks {
        bi_raw.extend_from_slice(&u_sz.to_be_bytes());
        bi_raw.extend_from_slice(&c_sz.to_be_bytes());
        bi_raw.extend_from_slice(&bflags.to_be_bytes());
    }
    bi_raw.extend_from_slice(&(bundle.nodes.len() as u32).to_be_bytes());
    for node in &bundle.nodes {
        bi_raw.extend_from_slice(&(node.offset as u64).to_be_bytes());
        bi_raw.extend_from_slice(&(node.size as u64).to_be_bytes());
        bi_raw.extend_from_slice(&node.flags.to_be_bytes());
        write_cstr(&mut bi_raw, &node.name);
    }

    let bi_comp_lz4 = lz4_flex::block::compress(&bi_raw);
    let (bi_bytes, flags): (Vec<u8>, u32) = if bi_comp_lz4.len() < bi_raw.len() {
        (bi_comp_lz4, 0x243)
    } else {
        (bi_raw.clone(), 0x240)
    };

    let mut out = Vec::with_capacity(64 + bi_bytes.len() + block_payload.len() + 32);
    write_cstr(&mut out, "UnityFS");
    out.extend_from_slice(&8u32.to_be_bytes()); // format_ver = 8
    write_cstr(
        &mut out,
        if bundle.unity_version.is_empty() {
            "5.x.x"
        } else {
            &bundle.unity_version
        },
    );
    write_cstr(
        &mut out,
        if bundle.unity_revision.is_empty() {
            "2021.3.37f1"
        } else {
            &bundle.unity_revision
        },
    );
    let total_size_pos = out.len();
    out.extend_from_slice(&0u64.to_be_bytes()); // total_size placeholder
    out.extend_from_slice(&(bi_bytes.len() as u32).to_be_bytes());
    out.extend_from_slice(&(bi_raw.len() as u32).to_be_bytes());
    out.extend_from_slice(&flags.to_be_bytes());

    align_up_16(&mut out); // format_ver >= 7
    out.extend_from_slice(&bi_bytes);
    align_up_16(&mut out); // flags & 0x200
    out.extend_from_slice(&block_payload);

    let total_sz = out.len() as u64;
    out[total_size_pos..total_size_pos + 8].copy_from_slice(&total_sz.to_be_bytes());
    Ok(out)
}

pub fn custom_hex32(seed: &str) -> String {
    let digest = Md5::digest(seed.as_bytes());
    hex::encode(digest)
}

fn replace_ascii_same_len(buf: &mut [u8], needle: &[u8], replacement: &[u8]) -> usize {
    if needle.is_empty() || needle.len() != replacement.len() || buf.len() < needle.len() {
        return 0;
    }
    let mut count = 0usize;
    let mut i = 0usize;
    while i + needle.len() <= buf.len() {
        if &buf[i..i + needle.len()] == needle {
            buf[i..i + needle.len()].copy_from_slice(replacement);
            count += 1;
            i += needle.len();
        } else {
            i += 1;
        }
    }
    count
}

fn is_lower_hex_bytes(b: &[u8]) -> bool {
    b.iter().all(|&c| matches!(c, b'0'..=b'9' | b'a'..=b'f'))
}

fn find_32hex_bundle_name(sf: &[u8]) -> Option<String> {
    let suffix = b".bundle";
    if sf.len() < 32 + suffix.len() {
        return None;
    }
    for i in 0..=sf.len() - 32 - suffix.len() {
        let hex_part = &sf[i..i + 32];
        if &sf[i + 32..i + 32 + suffix.len()] == suffix && is_lower_hex_bytes(hex_part) {
            return Some(String::from_utf8_lossy(hex_part).into_owned());
        }
    }
    None
}

fn find_cri_ids_pair(sf: &[u8]) -> Option<(String, String)> {
    // Match `[u32 LE 32][32 hex bytes][u32 LE 32][32 hex bytes]` inside MonoBehaviour CriAddressableAssetImpl
    let need = 4 + 32 + 4 + 32;
    if sf.len() < need {
        return None;
    }
    for i in 0..=sf.len() - need {
        if &sf[i..i + 4] == &[0x20, 0, 0, 0]
            && is_lower_hex_bytes(&sf[i + 4..i + 36])
            && &sf[i + 36..i + 40] == &[0x20, 0, 0, 0]
            && is_lower_hex_bytes(&sf[i + 40..i + 72])
        {
            return Some((
                String::from_utf8_lossy(&sf[i + 4..i + 36]).into_owned(),
                String::from_utf8_lossy(&sf[i + 40..i + 72]).into_owned(),
            ));
        }
    }
    None
}

pub fn build_custom_jacket_bundle(
    template_bytes: &[u8],
    cover_img_bytes: &[u8],
    music_id: i64,
) -> Result<(Vec<u8>, String)> {
    let mut bundle = parse_unity_fs(template_bytes)?;
    let textures = extract_bundle_textures(&bundle)?;
    let tex = textures
        .first()
        .ok_or_else(|| anyhow!("jacket template has no Texture2D"))?;
    if astc_block_dims(tex.texture_format) != Some((6, 6)) {
        bail!(
            "unsupported template TextureFormat {} for jacket repacking (expected ASTC 6x6)",
            tex.texture_format
        );
    }
    let ress_idx = bundle
        .nodes
        .iter()
        .position(|n| n.name.ends_with(".resS"))
        .ok_or_else(|| anyhow!("jacket template missing .resS node"))?;
    let sf_idx = bundle
        .nodes
        .iter()
        .position(|n| !n.name.ends_with(".resS") && !n.name.ends_with(".resource"))
        .ok_or_else(|| anyhow!("jacket template missing SerializedFile node"))?;

    let dyn_img = image::load_from_memory(cover_img_bytes)
        .map_err(|e| anyhow!("failed to decode cover image: {e}"))?;
    let resized = dyn_img
        .resize_exact(tex.width, tex.height, FilterType::Triangle)
        .to_rgba8();
    let astc_file = crate::assets::astc_encode::encode_rgba_to_astc_6x6(
        tex.width,
        tex.height,
        resized.as_raw(),
    )?;
    if astc_file.len() < 16 {
        bail!("invalid ASTC output");
    }
    let raw_astc = &astc_file[16..];

    let ress_off = bundle.nodes[ress_idx].offset;
    let ress_sz = bundle.nodes[ress_idx].size;
    if raw_astc.len() != ress_sz || ress_off + ress_sz > bundle.data.len() {
        bail!(
            "ASTC payload size mismatch: encoded {} B vs template .resS {} B",
            raw_astc.len(),
            ress_sz
        );
    }
    bundle.data[ress_off..ress_off + ress_sz].copy_from_slice(raw_astc);

    let sf_off = bundle.nodes[sf_idx].offset;
    let sf_sz = bundle.nodes[sf_idx].size;
    let old_cab = bundle.nodes[sf_idx].name.clone();
    if !old_cab.starts_with("CAB-") || old_cab.len() != 36 {
        bail!("unexpected template CAB node name: {old_cab}");
    }
    let new_cab = format!("CAB-{}", custom_hex32(&format!("sod-jacket-cab-{music_id}")));
    let new_bundle_name = custom_hex32(&format!("sod-jacket-bnd-{music_id}"));
    let old_bundle_name = {
        let sf_slice = &bundle.data[sf_off..sf_off + sf_sz];
        find_32hex_bundle_name(sf_slice)
    };

    for node in &mut bundle.nodes {
        if node.name.starts_with(&old_cab) {
            node.name = node.name.replacen(&old_cab, &new_cab, 1);
        }
    }
    let sf_slice = &mut bundle.data[sf_off..sf_off + sf_sz];
    replace_ascii_same_len(sf_slice, old_cab.as_bytes(), new_cab.as_bytes());
    if let Some(old_bnd) = old_bundle_name {
        replace_ascii_same_len(
            sf_slice,
            old_bnd.as_bytes(),
            new_bundle_name.as_bytes(),
        );
    }

    let packed = pack_unity_fs(&bundle)?;
    Ok((packed, new_bundle_name))
}

pub fn build_custom_cri_wrapper_bundle(
    template_bytes: &[u8],
    music_id: i64,
    is_preview: bool,
    acb_bundle_name_32hex: &str,
) -> Result<(Vec<u8>, String)> {
    if acb_bundle_name_32hex.len() != 32 || !is_lower_hex_bytes(acb_bundle_name_32hex.as_bytes()) {
        bail!("acb_bundle_name must be 32 lowercase hex chars, got {acb_bundle_name_32hex:?}");
    }
    let mut bundle = parse_unity_fs(template_bytes)?;
    let sf_idx = bundle
        .nodes
        .iter()
        .position(|n| !n.name.ends_with(".resS") && !n.name.ends_with(".resource"))
        .ok_or_else(|| anyhow!("cri wrapper template missing SerializedFile node"))?;
    let sf_off = bundle.nodes[sf_idx].offset;
    let sf_sz = bundle.nodes[sf_idx].size;
    let old_cab = bundle.nodes[sf_idx].name.clone();
    if !old_cab.starts_with("CAB-") || old_cab.len() != 36 {
        bail!("unexpected template CAB node name: {old_cab}");
    }

    let tag = if is_preview { "preview" } else { "music" };
    let new_cab = format!("CAB-{}", custom_hex32(&format!("sod-{tag}-cab-{music_id}")));
    let new_wrap_bnd = custom_hex32(&format!("sod-{tag}-wrap-{music_id}"));
    let new_orig_id = custom_hex32(&format!("sod-{tag}-orig-{music_id}"));

    let (old_wrap_bnd, old_cri_pair) = {
        let sf_slice = &bundle.data[sf_off..sf_off + sf_sz];
        (find_32hex_bundle_name(sf_slice), find_cri_ids_pair(sf_slice))
    };
    let (old_orig_id, old_acb_bnd) = old_cri_pair
        .ok_or_else(|| anyhow!("cri wrapper template missing CriAddressableAssetImpl ids"))?;

    bundle.nodes[sf_idx].name = new_cab.clone();
    let sf_slice = &mut bundle.data[sf_off..sf_off + sf_sz];
    replace_ascii_same_len(sf_slice, old_cab.as_bytes(), new_cab.as_bytes());
    if let Some(old_bnd) = old_wrap_bnd {
        replace_ascii_same_len(sf_slice, old_bnd.as_bytes(), new_wrap_bnd.as_bytes());
    }
    replace_ascii_same_len(sf_slice, old_orig_id.as_bytes(), new_orig_id.as_bytes());
    replace_ascii_same_len(
        sf_slice,
        old_acb_bnd.as_bytes(),
        acb_bundle_name_32hex.as_bytes(),
    );

    let packed = pack_unity_fs(&bundle)?;
    Ok((packed, new_wrap_bnd))
}

pub fn extract_bundle_textures(bundle: &UnityBundle) -> Result<Vec<ParsedTexture2D>> {
    let mut out = Vec::new();
    for node in &bundle.nodes {
        if node.name.ends_with(".resS") || node.name.ends_with(".resource") {
            continue;
        }
        let Some(sf) = bundle.node_slice(node) else {
            continue;
        };
        if let Ok(mut texs) = parse_serialized_textures(bundle, sf) {
            out.append(&mut texs);
        }
    }
    Ok(out)
}

fn parse_serialized_textures(bundle: &UnityBundle, sf: &[u8]) -> Result<Vec<ParsedTexture2D>> {
    if sf.len() < 48 {
        bail!("SerializedFile too short");
    }
    let mut p = 0usize;
    let _old_meta = read_u32_be(sf, &mut p)?;
    let _old_file = read_u32_be(sf, &mut p)?;
    let sf_ver = read_u32_be(sf, &mut p)?;
    let old_data_off = read_u32_be(sf, &mut p)? as usize;

    let endian = sf[16];
    let le = endian == 0;
    let data_off = if sf_ver >= 22 {
        let mut hp = 20usize;
        let _meta_sz = read_u32_be(sf, &mut hp)?;
        let _file_sz = read_u64_be(sf, &mut hp)?;
        let doff = read_u64_be(sf, &mut hp)? as usize;
        p = 48;
        doff
    } else {
        p = 20;
        old_data_off
    };

    let _unity_ver = read_cstr(sf, &mut p)?;
    let _target_plat = read_i32_ed(sf, &mut p, le)?;
    let enable_tt = sf.get(p).copied().unwrap_or(0) != 0;
    p += 1;
    let type_cnt = read_u32_ed(sf, &mut p, le)? as usize;
    let mut types = Vec::with_capacity(type_cnt);
    for _ in 0..type_cnt {
        let cid = read_i32_ed(sf, &mut p, le)?;
        p += 3; // is_stripped(1) + script_idx(2)
        if cid == 114 {
            p += 16;
        }
        p += 16; // old_type_hash
        types.push(cid);
        if enable_tt {
            let nn_tt = read_u32_ed(sf, &mut p, le)? as usize;
            let sb_sz = read_u32_ed(sf, &mut p, le)? as usize;
            let node_sz = if sf_ver >= 19 { 32 } else { 24 };
            p += nn_tt * node_sz + sb_sz;
            if sf_ver >= 21 {
                let dep_cnt = read_u32_ed(sf, &mut p, le)? as usize;
                p += dep_cnt * 4;
            }
        }
    }

    let obj_cnt = read_u32_ed(sf, &mut p, le)? as usize;
    let mut out = Vec::new();
    for _ in 0..obj_cnt {
        p = (p + 3) & !3;
        let path_id = read_i64_ed(sf, &mut p, le)?;
        let byte_start = if sf_ver >= 22 {
            read_u64_ed(sf, &mut p, le)? as usize
        } else {
            read_u32_ed(sf, &mut p, le)? as usize
        };
        let byte_size = read_u32_ed(sf, &mut p, le)? as usize;
        let type_idx = read_i32_ed(sf, &mut p, le)? as usize;
        let Some(&cid) = types.get(type_idx) else {
            continue;
        };
        if cid != 28 {
            continue;
        }
        let abs_start = data_off.saturating_add(byte_start);
        let Some(obj) = sf.get(abs_start..abs_start + byte_size) else {
            continue;
        };
        if let Ok(tex) = parse_texture2d_object(bundle, path_id, obj, le) {
            out.push(tex);
        }
    }
    Ok(out)
}

fn parse_texture2d_object(
    bundle: &UnityBundle,
    path_id: i64,
    obj: &[u8],
    le: bool,
) -> Result<ParsedTexture2D> {
    let mut op = 0usize;
    let nlen = read_u32_ed(obj, &mut op, le)? as usize;
    if op + nlen > obj.len() {
        bail!("Texture2D name out of bounds");
    }
    let name = String::from_utf8_lossy(&obj[op..op + nlen]).into_owned();
    op += (nlen + 3) & !3;
    // Unity 2021.3+: m_ForcedFallbackFormat(4) + m_DownscaleFallback(1) + m_IsAlphaChannelOptional(1) + pad(2)
    op += 8;
    let width = read_i32_ed(obj, &mut op, le)?.max(0) as u32;
    let height = read_i32_ed(obj, &mut op, le)?.max(0) as u32;
    let _complete_image_size = read_i32_ed(obj, &mut op, le)?;
    let _mips_stripped = read_i32_ed(obj, &mut op, le)?;
    let texture_format = read_i32_ed(obj, &mut op, le)?;
    let mip_count = read_i32_ed(obj, &mut op, le)?;

    // Between mip_count and m_PlatformBlob / m_ImageData / m_StreamData:
    // Unity 2021.3 packs boolean flags into 4 bytes (48 bytes total before m_PlatformBlob),
    // while some Unity variants use 52 bytes. Probe 48 first, then 52.
    let mut img_bytes: Vec<u8> = Vec::new();
    for skip in [48usize, 52usize] {
        let mut cursor = op + skip;
        if cursor + 8 > obj.len() {
            continue;
        }
        let Ok(pblob_len) = read_u32_ed(obj, &mut cursor, le) else {
            continue;
        };
        let pblob_len = pblob_len as usize;
        if pblob_len > obj.len().saturating_sub(cursor) {
            continue;
        }
        cursor += (pblob_len + 3) & !3;
        if cursor + 4 > obj.len() {
            continue;
        }
        let Ok(inline_len) = read_u32_ed(obj, &mut cursor, le) else {
            continue;
        };
        let inline_len = inline_len as usize;
        if inline_len > 0 && cursor + inline_len <= obj.len() {
            img_bytes = obj[cursor..cursor + inline_len].to_vec();
            break;
        }
        cursor += (inline_len + 3) & !3;
        if cursor + 16 <= obj.len() {
            if let (Ok(s_off), Ok(s_sz), Ok(s_plen)) = (
                read_u64_ed(obj, &mut cursor, le),
                read_u32_ed(obj, &mut cursor, le),
                read_u32_ed(obj, &mut cursor, le),
            ) {
                let s_off = s_off as usize;
                let s_sz = s_sz as usize;
                let s_plen = s_plen as usize;
                if s_sz > 0 && cursor + s_plen <= obj.len() {
                    let s_path = String::from_utf8_lossy(&obj[cursor..cursor + s_plen]);
                    if let Some(res_node) = bundle.find_node_by_stream_path(&s_path) {
                        if let Some(slice) = bundle.node_slice(res_node) {
                            if s_off + s_sz <= slice.len() {
                                img_bytes = slice[s_off..s_off + s_sz].to_vec();
                                break;
                            }
                        }
                    }
                }
            }
        }
    }

    if img_bytes.is_empty() {
        bail!("Texture2D {name} has no inline or .resS image bytes");
    }

    Ok(ParsedTexture2D {
        path_id,
        name,
        width,
        height,
        texture_format,
        mip_count,
        raw_image_data: img_bytes,
    })
}

pub fn astc_block_dims(texture_format: i32) -> Option<(u32, u32)> {
    match texture_format {
        48 | 54 | 66 => Some((4, 4)),   // ASTC_RGB_4x4 / RGBA_4x4 / HDR_4x4
        49 | 55 | 67 => Some((5, 5)),   // ASTC_*_5x5
        50 | 56 | 68 => Some((6, 6)),   // ASTC_*_6x6
        51 | 57 | 69 => Some((8, 8)),   // ASTC_*_8x8
        52 | 58 | 70 => Some((10, 10)), // ASTC_*_10x10
        53 | 59 | 71 => Some((12, 12)), // ASTC_*_12x12
        _ => None,
    }
}

pub fn decode_texture_bytes_to_rgba(
    raw: &[u8],
    width: u32,
    height: u32,
    texture_format: i32,
) -> Result<Vec<u8>> {
    if width == 0 || height == 0 {
        bail!("invalid texture dimensions {width}x{height}");
    }
    let pixel_count = (width as usize) * (height as usize);
    let mut top_down = vec![0u8; pixel_count * 4];

    if let Some((bw, bh)) = astc_block_dims(texture_format) {
        let blocks_w = width.div_ceil(bw) as usize;
        let blocks_h = height.div_ceil(bh) as usize;
        let needed = blocks_w * blocks_h * 16;
        if raw.len() < needed {
            bail!(
                "ASTC {bw}x{bh} buffer too short: {} < {needed}",
                raw.len()
            );
        }
        astc_decode(
            &raw[..needed],
            width,
            height,
            Footprint::new(bw, bh),
            |x, y, rgba| {
                // Flip Y (Unity bottom-up -> PNG top-down)
                let dst_y = height - 1 - y;
                let idx = ((dst_y as usize) * (width as usize) + (x as usize)) * 4;
                top_down[idx..idx + 4].copy_from_slice(&rgba);
            },
        )
        .map_err(|e| anyhow!("ASTC decode error: {e}"))?;
        return Ok(top_down);
    }

    match texture_format {
        4 => {
            // RGBA32
            if raw.len() < pixel_count * 4 {
                bail!("RGBA32 buffer too short");
            }
            for y in 0..height as usize {
                let src_y = height as usize - 1 - y;
                let src_row = &raw[src_y * width as usize * 4..(src_y + 1) * width as usize * 4];
                top_down[y * width as usize * 4..(y + 1) * width as usize * 4]
                    .copy_from_slice(src_row);
            }
        }
        5 => {
            // ARGB32
            if raw.len() < pixel_count * 4 {
                bail!("ARGB32 buffer too short");
            }
            for y in 0..height as usize {
                let src_y = height as usize - 1 - y;
                for x in 0..width as usize {
                    let s = (src_y * width as usize + x) * 4;
                    let d = (y * width as usize + x) * 4;
                    top_down[d] = raw[s + 1];
                    top_down[d + 1] = raw[s + 2];
                    top_down[d + 2] = raw[s + 3];
                    top_down[d + 3] = raw[s];
                }
            }
        }
        14 => {
            // BGRA32
            if raw.len() < pixel_count * 4 {
                bail!("BGRA32 buffer too short");
            }
            for y in 0..height as usize {
                let src_y = height as usize - 1 - y;
                for x in 0..width as usize {
                    let s = (src_y * width as usize + x) * 4;
                    let d = (y * width as usize + x) * 4;
                    top_down[d] = raw[s + 2];
                    top_down[d + 1] = raw[s + 1];
                    top_down[d + 2] = raw[s];
                    top_down[d + 3] = raw[s + 3];
                }
            }
        }
        3 => {
            // RGB24
            if raw.len() < pixel_count * 3 {
                bail!("RGB24 buffer too short");
            }
            for y in 0..height as usize {
                let src_y = height as usize - 1 - y;
                for x in 0..width as usize {
                    let s = (src_y * width as usize + x) * 3;
                    let d = (y * width as usize + x) * 4;
                    top_down[d] = raw[s];
                    top_down[d + 1] = raw[s + 1];
                    top_down[d + 2] = raw[s + 2];
                    top_down[d + 3] = 255;
                }
            }
        }
        1 | 63 => {
            // Alpha8 / R8
            if raw.len() < pixel_count {
                bail!("R8/Alpha8 buffer too short");
            }
            for y in 0..height as usize {
                let src_y = height as usize - 1 - y;
                for x in 0..width as usize {
                    let v = raw[src_y * width as usize + x];
                    let d = (y * width as usize + x) * 4;
                    if texture_format == 1 {
                        top_down[d..d + 4].copy_from_slice(&[255, 255, 255, v]);
                    } else {
                        top_down[d..d + 4].copy_from_slice(&[v, v, v, 255]);
                    }
                }
            }
        }
        other => bail!("unsupported Unity TextureFormat: {other}"),
    }
    Ok(top_down)
}

pub fn resize_rgba_max_width(rgba: &[u8], w: u32, h: u32, max_w: u32) -> (u32, u32, Vec<u8>) {
    if max_w == 0 || w <= max_w || w == 0 || h == 0 {
        return (w, h, rgba.to_vec());
    }
    let new_w = max_w.max(1);
    let new_h = ((h as f64 * (new_w as f64 / w as f64)).round() as u32).max(1);
    let mut out = vec![0u8; (new_w as usize) * (new_h as usize) * 4];
    for ny in 0..new_h {
        let sy_f = (ny as f64 + 0.5) * (h as f64 / new_h as f64) - 0.5;
        let sy0 = (sy_f.floor().max(0.0) as u32).min(h - 1);
        let sy1 = (sy0 + 1).min(h - 1);
        let fy = (sy_f - sy0 as f64).clamp(0.0, 1.0);
        for nx in 0..new_w {
            let sx_f = (nx as f64 + 0.5) * (w as f64 / new_w as f64) - 0.5;
            let sx0 = (sx_f.floor().max(0.0) as u32).min(w - 1);
            let sx1 = (sx0 + 1).min(w - 1);
            let fx = (sx_f - sx0 as f64).clamp(0.0, 1.0);

            let i00 = ((sy0 as usize) * (w as usize) + (sx0 as usize)) * 4;
            let i10 = ((sy0 as usize) * (w as usize) + (sx1 as usize)) * 4;
            let i01 = ((sy1 as usize) * (w as usize) + (sx0 as usize)) * 4;
            let i11 = ((sy1 as usize) * (w as usize) + (sx1 as usize)) * 4;
            let d = ((ny as usize) * (new_w as usize) + (nx as usize)) * 4;
            for c in 0..4 {
                let top = rgba[i00 + c] as f64 * (1.0 - fx) + rgba[i10 + c] as f64 * fx;
                let bot = rgba[i01 + c] as f64 * (1.0 - fx) + rgba[i11 + c] as f64 * fx;
                out[d + c] = (top * (1.0 - fy) + bot * fy).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    (new_w, new_h, out)
}

pub fn encode_png_rgba(w: u32, h: u32, rgba: &[u8]) -> Result<Vec<u8>> {
    let mut buf = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut buf, w, h);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header()?;
        writer.write_image_data(rgba)?;
    }
    Ok(buf)
}

pub fn decode_texture_to_png(
    tex: &ParsedTexture2D,
    max_width: u32,
) -> Result<Vec<u8>> {
    let rgba = decode_texture_bytes_to_rgba(
        &tex.raw_image_data,
        tex.width,
        tex.height,
        tex.texture_format,
    )?;
    let (rw, rh, resized) = resize_rgba_max_width(&rgba, tex.width, tex.height, max_width);
    encode_png_rgba(rw, rh, &resized)
}

fn sanitize_id_seg(raw: &str) -> Option<String> {
    let clean: String = raw
        .trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .collect();
    if clean.is_empty() || clean.contains("..") {
        None
    } else {
        Some(clean)
    }
}

pub fn candidate_bundle_paths(kind: &str, id: &str, variant: u8) -> Vec<String> {
    let Some(clean_id) = sanitize_id_seg(id) else {
        return Vec::new();
    };
    let k = kind.to_ascii_lowercase();
    match k.as_str() {
        "jacket" => vec![format!("jacket_assets_jacket/{clean_id}.bundle")],
        "character" => {
            let v1 = if variant == 0 { 0 } else { 1 };
            let v2 = if v1 == 0 { 1 } else { 0 };
            vec![
                format!("charactercards_assets_charactercard/{clean_id}_{v1}.bundle"),
                format!("charactercards_assets_charactercard/{clean_id}_{v2}.bundle"),
                format!("charactercards_assets_charactercard/{clean_id}.bundle"),
            ]
        }
        "poster" => vec![format!("posters_assets_posters/{clean_id}.bundle")],
        "stamp" => vec![format!("stamps_assets_stamp/{clean_id}.bundle")],
        "event" => vec![
            format!("eventsdisplayimage_assets_events/displayimage_{clean_id}.bundle"),
            format!("eventsdisplayimage_assets_events/{clean_id}.bundle"),
        ],
        "gacha" => vec![
            format!("gachas_assets_gachas/background_{clean_id}.bundle"),
            format!("gachas_assets_gachas/{clean_id}.bundle"),
        ],
        "episode" => vec![format!("episodebanner_assets_episodebanner/{clean_id}.bundle")],
        "story" => vec![format!("storybanner_assets_storybanner/{clean_id}.bundle")],
        "nameplate" => vec![format!("nameplates_assets_nameplates/{clean_id}.bundle")],
        _ => Vec::new(),
    }
}

pub async fn render_game_image_png(
    cfg: &AppConfig,
    db: &Db,
    kind: &str,
    id: &str,
    variant: u8,
    max_w: u32,
    platform: &str,
) -> Option<Vec<u8>> {
    let clean_kind = sanitize_id_seg(kind)?.to_ascii_lowercase();
    let clean_id = sanitize_id_seg(id)?;
    let plat = if platform.eq_ignore_ascii_case("android") {
        "android"
    } else {
        "ios"
    };

    // Custom chart cover image check when kind == "jacket" and id is numeric
    if clean_kind == "jacket" {
        if let Ok(mid) = clean_id.parse::<i64>() {
            let charts = db.list_custom_charts().unwrap_or_default();
            if charts.iter().any(|c| c.music_id == mid) {
                let p_png = cfg.custom_charts_dir().join(mid.to_string()).join("cover.png");
                if let Ok(b) = tokio::fs::read(&p_png).await {
                    return Some(b);
                }
                let p_jpg = cfg.custom_charts_dir().join(mid.to_string()).join("cover.jpg");
                if let Ok(b) = tokio::fs::read(&p_jpg).await {
                    return Some(b);
                }
                let p_webp = cfg.custom_charts_dir().join(mid.to_string()).join("cover.webp");
                if let Ok(b) = tokio::fs::read(&p_webp).await {
                    return Some(b);
                }
            }
        }
    }

    let capped_w = if max_w == 0 {
        0
    } else {
        max_w.clamp(32, 2048)
    };
    let cache_dir = cfg.image_cache_dir();
    let cache_key = format!("{clean_kind}_{clean_id}_v{variant}_w{capped_w}.png");
    let cache_path = cache_dir.join(&cache_key);
    if let Ok(cached) = tokio::fs::read(&cache_path).await {
        if cached.starts_with(b"\x89PNG") {
            return Some(cached);
        }
    }

    let rel_candidates = candidate_bundle_paths(&clean_kind, &clean_id, variant);
    let mut bundle_bytes = None;
    for rel in &rel_candidates {
        if let Some(b) = load_unpacked_asset_bytes(cfg, "2d-assets", plat, rel).await {
            bundle_bytes = Some(b);
            break;
        }
    }
    let raw_bundle = bundle_bytes?;

    let png_bytes = tokio::task::spawn_blocking(move || -> Option<Vec<u8>> {
        let bundle = parse_unity_fs(&raw_bundle).ok()?;
        let mut textures = extract_bundle_textures(&bundle).ok()?;
        if textures.is_empty() {
            return None;
        }
        // Pick largest Texture2D (e.g. main poster _0 instead of side slice _2)
        textures.sort_by_key(|t| std::cmp::Reverse((t.width as u64) * (t.height as u64)));
        let tex = &textures[0];
        decode_texture_to_png(tex, capped_w).ok()
    })
    .await
    .ok()
    .flatten()?;

    let _ = tokio::fs::create_dir_all(&cache_dir).await;
    let _ = tokio::fs::write(&cache_path, &png_bytes).await;
    Some(png_bytes)
}

pub fn generate_takeover_password_token() -> String {
    const CHARSET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnpqrstuvwxyz23456789";
    let mut rng = rand::thread_rng();
    (0..8)
        .map(|_| CHARSET[rng.gen_range(0..CHARSET.len())] as char)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rgba32_vertical_flip_and_png_roundtrip() {
        // 2x2 RGBA32 in Unity bottom-up order:
        // bottom row (y=0 in Unity): Red, Green
        // top row    (y=1 in Unity): Blue, White
        let raw = vec![
            255, 0, 0, 255, 0, 255, 0, 255, // bottom
            0, 0, 255, 255, 255, 255, 255, 255, // top
        ];
        let rgba = decode_texture_bytes_to_rgba(&raw, 2, 2, 4).unwrap();
        // Top-left pixel in PNG should be Blue, bottom-left should be Red
        assert_eq!(&rgba[0..4], &[0, 0, 255, 255]);
        assert_eq!(&rgba[8..12], &[255, 0, 0, 255]);
        let png_bytes = encode_png_rgba(2, 2, &rgba).unwrap();
        assert!(png_bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
    }

    #[test]
    fn astc_6x6_decode_and_resize() {
        // Synthetic 16-byte ASTC 6x6 block for a 6x6 texture
        let block = [0u8; 16];
        let rgba = decode_texture_bytes_to_rgba(&block, 6, 6, 50).unwrap();
        assert_eq!(rgba.len(), 6 * 6 * 4);
        let (nw, nh, small) = resize_rgba_max_width(&rgba, 6, 6, 3);
        assert_eq!((nw, nh), (3, 3));
        assert_eq!(small.len(), 3 * 3 * 4);
        let png_bytes = encode_png_rgba(nw, nh, &small).unwrap();
        assert!(png_bytes.starts_with(b"\x89PNG"));
    }

    #[test]
    fn unity_fs_pack_roundtrip_preserves_nodes_and_data() {
        let bundle = UnityBundle {
            unity_version: "5.x.x".to_string(),
            unity_revision: "2021.3.37f1".to_string(),
            nodes: vec![
                BundleNode {
                    name: "CAB-0123456789abcdef0123456789abcdef".to_string(),
                    offset: 0,
                    size: 16,
                    flags: 4,
                },
                BundleNode {
                    name: "CAB-0123456789abcdef0123456789abcdef.resS".to_string(),
                    offset: 16,
                    size: 32,
                    flags: 0,
                },
            ],
            data: (0u8..48u8).collect(),
        };
        let packed = pack_unity_fs(&bundle).unwrap();
        let parsed = parse_unity_fs(&packed).unwrap();
        assert_eq!(parsed.unity_revision, "2021.3.37f1");
        assert_eq!(parsed.nodes.len(), 2);
        assert_eq!(parsed.nodes[0].name, bundle.nodes[0].name);
        assert_eq!(parsed.nodes[1].name, bundle.nodes[1].name);
        assert_eq!(parsed.data, bundle.data);
    }

    #[test]
    fn custom_jacket_and_cri_wrapper_repack_real_templates_if_present() {
        let scratch = std::path::Path::new(
            "/Users/hoshinostarry/.gemini/antigravity/brain/11aafcb2-ec8a-4115-a400-f9de0f270470/scratch",
        );
        let jacket_tmpl = scratch.join("jacket_1.bundle");
        if jacket_tmpl.is_file() {
            let tmpl = std::fs::read(&jacket_tmpl).unwrap();
            let rgba: Vec<u8> = [220u8, 60, 120, 255].repeat(64 * 64);
            let png = encode_png_rgba(64, 64, &rgba).unwrap();
            let (packed, bnd_name) = build_custom_jacket_bundle(&tmpl, &png, 20001).unwrap();
            assert_eq!(bnd_name, custom_hex32("sod-jacket-bnd-20001"));
            let parsed = parse_unity_fs(&packed).unwrap();
            assert_eq!(
                parsed.nodes[0].name,
                format!("CAB-{}", custom_hex32("sod-jacket-cab-20001"))
            );
            let texs = extract_bundle_textures(&parsed).unwrap();
            assert_eq!(texs.len(), 1);
            assert_eq!((texs[0].width, texs[0].height), (800, 800));
            let dec = decode_texture_to_png(&texs[0], 128).unwrap();
            assert!(dec.starts_with(b"\x89PNG"));
        }

        let music_tmpl = scratch.join("music_1.bundle");
        if music_tmpl.is_file() {
            let tmpl = std::fs::read(&music_tmpl).unwrap();
            let acb_bnd = custom_hex32("sod-music-acb-20001");
            let (packed, wrap_bnd) =
                build_custom_cri_wrapper_bundle(&tmpl, 20001, false, &acb_bnd).unwrap();
            assert_eq!(wrap_bnd, custom_hex32("sod-music-wrap-20001"));
            let parsed = parse_unity_fs(&packed).unwrap();
            let sf = &parsed.data[parsed.nodes[0].offset..parsed.nodes[0].offset + parsed.nodes[0].size];
            assert!(sf.windows(32).any(|w| w == acb_bnd.as_bytes()));
            assert!(sf.windows(32).any(|w| w == wrap_bnd.as_bytes()));
        }
    }
}
