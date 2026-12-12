use anyhow::{Context, Result};
use md5::{Digest as _, Md5};
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::process::Command;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CriwareConversionResult {
    pub acb_path: String,
    pub awb_path: String,
    pub format: String,
    pub sample_rate: u32,
    pub channels: u16,
    pub duration_ms: u64,
    pub encoder: String,
}

struct WavPcm {
    sample_rate: u32,
    channels: u16,
    samples_interleaved: Vec<i16>,
}

fn parse_wav_pcm16(bytes: &[u8]) -> Result<WavPcm> {
    if bytes.len() < 44 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        anyhow::bail!("Not a valid RIFF/WAVE file");
    }
    let mut pos = 12usize;
    let mut channels = 0u16;
    let mut sample_rate = 0u32;
    let mut bits_per_sample = 0u16;
    let mut audio_format = 0u16;
    let mut pcm_data: Option<&[u8]> = None;

    while pos + 8 <= bytes.len() {
        let chunk_id = &bytes[pos..pos + 4];
        let chunk_size =
            u32::from_le_bytes(bytes[pos + 4..pos + 8].try_into().unwrap()) as usize;
        let data_start = pos + 8;
        let data_end = data_start.saturating_add(chunk_size).min(bytes.len());
        if chunk_id == b"fmt " && data_end - data_start >= 16 {
            let fmt = &bytes[data_start..data_end];
            audio_format = u16::from_le_bytes([fmt[0], fmt[1]]);
            channels = u16::from_le_bytes([fmt[2], fmt[3]]);
            sample_rate = u32::from_le_bytes([fmt[4], fmt[5], fmt[6], fmt[7]]);
            bits_per_sample = u16::from_le_bytes([fmt[14], fmt[15]]);
        } else if chunk_id == b"data" {
            pcm_data = Some(&bytes[data_start..data_end]);
            break;
        }
        pos = data_start.saturating_add(chunk_size + (chunk_size & 1));
    }

    if audio_format != 1 {
        anyhow::bail!("Unsupported WAV audio_format={audio_format} (expected 1 PCM)");
    }
    if bits_per_sample != 16 {
        anyhow::bail!("Unsupported WAV bit depth={bits_per_sample} (expected 16-bit PCM)");
    }
    if channels == 0 || channels > 2 || sample_rate == 0 {
        anyhow::bail!("Invalid WAV channels={channels} sample_rate={sample_rate}");
    }
    let raw = pcm_data.ok_or_else(|| anyhow::anyhow!("WAV missing data chunk"))?;
    let mut samples_interleaved = Vec::with_capacity(raw.len() / 2);
    for chunk in raw.chunks_exact(2) {
        samples_interleaved.push(i16::from_le_bytes([chunk[0], chunk[1]]));
    }
    Ok(WavPcm {
        sample_rate,
        channels,
        samples_interleaved,
    })
}

fn adx_predictor_coefs(highpass_freq: u16, sample_rate: u32) -> (i32, i32) {
    let z = (2.0 * std::f64::consts::PI * (highpass_freq as f64) / (sample_rate as f64)).cos();
    let a = std::f64::consts::SQRT_2 - z;
    let b = std::f64::consts::SQRT_2 - 1.0;
    let inner = ((a + b) * (a - b)).max(0.0).sqrt();
    let c = (a - inner) / b;
    let coef1 = (2.0 * c * 4096.0).round() as i32;
    let coef2 = (-(c * c) * 4096.0).round() as i32;
    (coef1, coef2)
}

fn encode_wav_to_adx(wav: &WavPcm) -> (Vec<u8>, u32) {
    let channels = wav.channels as usize;
    let frames_total = wav.samples_interleaved.len() / channels;
    let total_samples = frames_total as u32;
    let highpass_freq = 500u16;
    let (coef1, coef2) = adx_predictor_coefs(highpass_freq, wav.sample_rate);

    let data_offset: u16 = 36; // audio starts at 36 + 4 = 40; (c)CRI at 34..40
    let mut out = Vec::with_capacity(40 + ((frames_total + 31) / 32) * 18 * channels + 4);
    // Magic 0x8000
    out.extend_from_slice(&[0x80, 0x00]);
    out.extend_from_slice(&data_offset.to_be_bytes());
    out.push(0x03); // encoding type = standard ADX
    out.push(18); // block size = 18 bytes
    out.push(4); // 4-bit ADPCM
    out.push(wav.channels as u8);
    out.extend_from_slice(&wav.sample_rate.to_be_bytes());
    out.extend_from_slice(&total_samples.to_be_bytes());
    out.extend_from_slice(&highpass_freq.to_be_bytes());
    out.push(0x03); // version 3
    out.push(0x00); // flags
    out.resize(34, 0x00);
    out.extend_from_slice(b"(c)CRI");

    let mut hist1 = vec![0i32; channels];
    let mut hist2 = vec![0i32; channels];

    let num_blocks = (frames_total + 31) / 32;
    for blk in 0..num_blocks {
        let base_sample = blk * 32;
        for ch in 0..channels {
            let mut block_samples = [0i32; 32];
            for i in 0..32 {
                let s_idx = base_sample + i;
                if s_idx < frames_total {
                    block_samples[i] = wav.samples_interleaved[s_idx * channels + ch] as i32;
                }
            }

            // Estimate optimal scale for this 32-sample block
            let mut est_h1 = hist1[ch];
            let mut est_h2 = hist2[ch];
            let mut max_pos = 0i32;
            let mut max_neg = 0i32;
            for &s in &block_samples {
                let pred = (coef1 * est_h1 + coef2 * est_h2) >> 12;
                let diff = s - pred;
                if diff > max_pos {
                    max_pos = diff;
                }
                if -diff > max_neg {
                    max_neg = -diff;
                }
                est_h2 = est_h1;
                est_h1 = s;
            }
            let req_pos = (max_pos + 6) / 7;
            let req_neg = (max_neg + 7) / 8;
            let scale = req_pos.max(req_neg).clamp(1, 0x7FFF);
            let scale_raw = ((scale - 1) as u16) & 0x7FFF;
            out.extend_from_slice(&scale_raw.to_be_bytes());

            let mut nibbles = [0u8; 32];
            for i in 0..32 {
                let pred = (coef1 * hist1[ch] + coef2 * hist2[ch]) >> 12;
                let diff = block_samples[i] - pred;
                let q = ((diff as f64) / (scale as f64)).round() as i32;
                let q_clamped = q.clamp(-8, 7);
                let recon = (q_clamped * scale + pred).clamp(-32768, 32767);
                hist2[ch] = hist1[ch];
                hist1[ch] = recon;
                nibbles[i] = (q_clamped as i8 as u8) & 0x0F;
            }
            for pair in nibbles.chunks_exact(2) {
                out.push((pair[0] << 4) | pair[1]);
            }
        }
    }

    // End-of-stream footer
    out.extend_from_slice(&[0x80, 0x01, 0x00, 0x00]);
    (out, total_samples)
}

pub fn parse_adx_header(adx: &[u8]) -> Result<(u32, u16, u32)> {
    if adx.len() < 20 || adx[0] != 0x80 || adx[1] != 0x00 {
        anyhow::bail!("Invalid ADX magic");
    }
    let channels = adx[7] as u16;
    let sample_rate = u32::from_be_bytes([adx[8], adx[9], adx[10], adx[11]]);
    let total_samples = u32::from_be_bytes([adx[12], adx[13], adx[14], adx[15]]);
    if channels == 0 || sample_rate == 0 {
        anyhow::bail!("Invalid ADX metadata");
    }
    Ok((sample_rate, channels, total_samples))
}

fn pack_afs2_awb(adx_bytes: &[u8]) -> Vec<u8> {
    pack_afs2_awb_v2(adx_bytes)
}

/// Pack single-track ADX/HCA bytes into CRI AFS2 container matching official format
/// (`version=2, offset_size=4, id_size=4, alignment=32`).
pub fn pack_afs2_awb_v2(adx_bytes: &[u8]) -> Vec<u8> {
    let entry_count: u32 = 1;
    let alignment: u32 = 32;
    let header_raw_len = 16 + 4 + 4 * 2; // 28 bytes
    let aligned_start = ((header_raw_len + alignment - 1) / alignment) * alignment; // 32
    let end_offset = aligned_start + adx_bytes.len() as u32;

    let mut out = Vec::with_capacity(end_offset as usize);
    out.extend_from_slice(b"AFS2");
    out.push(0x02); // version
    out.push(0x04); // offset size (4 bytes)
    out.push(0x04); // id size (4 bytes, matches official CRI)
    out.push(0x00); // reserved
    out.extend_from_slice(&entry_count.to_le_bytes());
    out.extend_from_slice(&alignment.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes()); // entry ID 0
    out.extend_from_slice(&aligned_start.to_le_bytes());
    out.extend_from_slice(&end_offset.to_le_bytes());
    out.resize(aligned_start as usize, 0x00);
    out.extend_from_slice(adx_bytes);
    out
}

pub fn extract_adx_from_awb(awb_bytes: &[u8]) -> Result<Vec<u8>> {
    if awb_bytes.len() < 24 || &awb_bytes[0..4] != b"AFS2" {
        anyhow::bail!("Not a valid AFS2 AWB file");
    }
    let off_sz = awb_bytes[5] as usize;
    let id_sz = awb_bytes[6] as usize;
    if off_sz != 4 || (id_sz != 2 && id_sz != 4) {
        anyhow::bail!("Unsupported AFS2 layout off_sz={off_sz} id_sz={id_sz}");
    }
    let entry_count = u32::from_le_bytes(awb_bytes[8..12].try_into().unwrap()) as usize;
    let alignment = u32::from_le_bytes(awb_bytes[12..16].try_into().unwrap()).max(1) as usize;
    if entry_count == 0 {
        anyhow::bail!("AFS2 AWB has 0 entries");
    }
    let off_pos = 16 + entry_count * id_sz;
    if off_pos + 8 > awb_bytes.len() {
        anyhow::bail!("Truncated AFS2 offset table");
    }
    let raw_start = u32::from_le_bytes(awb_bytes[off_pos..off_pos + 4].try_into().unwrap()) as usize;
    let end = u32::from_le_bytes(awb_bytes[off_pos + 4..off_pos + 8].try_into().unwrap()) as usize;
    let start = ((raw_start + alignment - 1) / alignment) * alignment;
    if start >= end || end > awb_bytes.len() {
        anyhow::bail!("Invalid AFS2 entry range {start}..{end} (len={})", awb_bytes.len());
    }
    Ok(awb_bytes[start..end].to_vec())
}

#[derive(Clone, Debug)]
pub enum UtfDynVal {
    U8(u8),
    I8(i8),
    U16(u16),
    I16(i16),
    U32(u32),
    I32(i32),
    U64(u64),
    I64(i64),
    F32(f32),
    F64(f64),
    Str(String),
    Bytes(Vec<u8>),
    Null,
}

impl UtfDynVal {
    fn from_u64_cast(&self) -> Option<u64> {
        match *self {
            UtfDynVal::U8(v) => Some(v as u64),
            UtfDynVal::I8(v) => Some(v as u64),
            UtfDynVal::U16(v) => Some(v as u64),
            UtfDynVal::I16(v) => Some(v as u64),
            UtfDynVal::U32(v) => Some(v as u64),
            UtfDynVal::I32(v) => Some(v as u64),
            UtfDynVal::U64(v) => Some(v),
            UtfDynVal::I64(v) => Some(v as u64),
            _ => None,
        }
    }

    fn coerced_to_type(&self, vtype: u8) -> Result<UtfDynVal> {
        match vtype {
            0x00 => Ok(UtfDynVal::U8(self.from_u64_cast().unwrap_or(0) as u8)),
            0x01 => Ok(UtfDynVal::I8(self.from_u64_cast().unwrap_or(0) as i8)),
            0x02 => Ok(UtfDynVal::U16(self.from_u64_cast().unwrap_or(0) as u16)),
            0x03 => Ok(UtfDynVal::I16(self.from_u64_cast().unwrap_or(0) as i16)),
            0x04 => Ok(UtfDynVal::U32(self.from_u64_cast().unwrap_or(0) as u32)),
            0x05 => Ok(UtfDynVal::I32(self.from_u64_cast().unwrap_or(0) as i32)),
            0x06 => Ok(UtfDynVal::U64(self.from_u64_cast().unwrap_or(0))),
            0x07 => Ok(UtfDynVal::I64(self.from_u64_cast().unwrap_or(0) as i64)),
            0x08 => match *self {
                UtfDynVal::F32(v) => Ok(UtfDynVal::F32(v)),
                UtfDynVal::F64(v) => Ok(UtfDynVal::F32(v as f32)),
                _ => Ok(UtfDynVal::F32(self.from_u64_cast().unwrap_or(0) as f32)),
            },
            0x09 => match *self {
                UtfDynVal::F64(v) => Ok(UtfDynVal::F64(v)),
                UtfDynVal::F32(v) => Ok(UtfDynVal::F64(v as f64)),
                _ => Ok(UtfDynVal::F64(self.from_u64_cast().unwrap_or(0) as f64)),
            },
            0x0A => match self {
                UtfDynVal::Str(s) => Ok(UtfDynVal::Str(s.clone())),
                _ => anyhow::bail!("cannot coerce non-string to UTF Str"),
            },
            0x0B => match self {
                UtfDynVal::Bytes(b) => Ok(UtfDynVal::Bytes(b.clone())),
                _ => anyhow::bail!("cannot coerce non-bytes to UTF Bytes"),
            },
            _ => anyhow::bail!("unsupported UTF column type {vtype:#x}"),
        }
    }
}

#[derive(Clone, Debug)]
pub struct ParsedUtfCol {
    pub flags: u8,
    pub vtype: u8,
    pub name: String,
    pub constant: Option<UtfDynVal>,
}

#[derive(Clone, Debug)]
pub struct ParsedUtfTable {
    pub encoding: u16,
    pub table_name: String,
    pub cols: Vec<ParsedUtfCol>,
    /// Stored values for EVERY column (if col is constant/empty, holds constant/Null).
    pub rows: Vec<Vec<UtfDynVal>>,
}

impl ParsedUtfTable {
    pub fn col_index(&self, name: &str) -> Option<usize> {
        self.cols.iter().position(|c| c.name == name)
    }

    pub fn get_bytes(&self, row_idx: usize, col_name: &str) -> Option<&[u8]> {
        let ci = self.col_index(col_name)?;
        match self.rows.get(row_idx)?.get(ci)? {
            UtfDynVal::Bytes(b) => Some(b.as_slice()),
            _ => None,
        }
    }

    pub fn get_str(&self, row_idx: usize, col_name: &str) -> Option<&str> {
        let ci = self.col_index(col_name)?;
        match self.rows.get(row_idx)?.get(ci)? {
            UtfDynVal::Str(s) => Some(s.as_str()),
            _ => None,
        }
    }

    pub fn set_cell(&mut self, row_idx: usize, col_name: &str, val: UtfDynVal) -> bool {
        let Some(ci) = self.col_index(col_name) else {
            return false;
        };
        if row_idx >= self.rows.len() {
            return false;
        }
        let vtype = self.cols[ci].vtype;
        let Ok(coerced) = val.coerced_to_type(vtype) else {
            return false;
        };
        if (self.cols[ci].flags & 0x40) == 0 {
            if self.rows.len() <= 1 && (self.cols[ci].flags & 0x20) != 0 {
                self.cols[ci].constant = Some(coerced.clone());
            } else {
                // Promote to per-row storage so editing one row doesn't affect others
                self.cols[ci].flags = (self.cols[ci].flags & !0x20) | 0x40;
                self.cols[ci].constant = None;
            }
        }
        self.rows[row_idx][ci] = coerced;
        true
    }
}

fn read_utf_cstr(buf: &[u8], base_str: usize, rel_off: u32) -> Result<String> {
    let start = base_str + rel_off as usize;
    if start >= buf.len() {
        anyhow::bail!("@UTF string offset out of bounds");
    }
    let end = buf[start..]
        .iter()
        .position(|&b| b == 0)
        .ok_or_else(|| anyhow::anyhow!("unterminated @UTF string"))?
        + start;
    Ok(String::from_utf8_lossy(&buf[start..end]).into_owned())
}

fn read_utf_val(
    buf: &[u8],
    pos: &mut usize,
    vtype: u8,
    base_str: usize,
    base_data: usize,
) -> Result<UtfDynVal> {
    let p = *pos;
    match vtype {
        0x00 => {
            *pos = p + 1;
            Ok(UtfDynVal::U8(*buf.get(p).ok_or_else(|| anyhow::anyhow!("EOF u8"))?))
        }
        0x01 => {
            *pos = p + 1;
            Ok(UtfDynVal::I8(*buf.get(p).ok_or_else(|| anyhow::anyhow!("EOF i8"))? as i8))
        }
        0x02 => {
            *pos = p + 2;
            Ok(UtfDynVal::U16(u16::from_be_bytes(buf[p..p + 2].try_into()?)))
        }
        0x03 => {
            *pos = p + 2;
            Ok(UtfDynVal::I16(i16::from_be_bytes(buf[p..p + 2].try_into()?)))
        }
        0x04 => {
            *pos = p + 4;
            Ok(UtfDynVal::U32(u32::from_be_bytes(buf[p..p + 4].try_into()?)))
        }
        0x05 => {
            *pos = p + 4;
            Ok(UtfDynVal::I32(i32::from_be_bytes(buf[p..p + 4].try_into()?)))
        }
        0x06 => {
            *pos = p + 8;
            Ok(UtfDynVal::U64(u64::from_be_bytes(buf[p..p + 8].try_into()?)))
        }
        0x07 => {
            *pos = p + 8;
            Ok(UtfDynVal::I64(i64::from_be_bytes(buf[p..p + 8].try_into()?)))
        }
        0x08 => {
            *pos = p + 4;
            Ok(UtfDynVal::F32(f32::from_be_bytes(buf[p..p + 4].try_into()?)))
        }
        0x09 => {
            *pos = p + 8;
            Ok(UtfDynVal::F64(f64::from_be_bytes(buf[p..p + 8].try_into()?)))
        }
        0x0A => {
            *pos = p + 4;
            let soff = u32::from_be_bytes(buf[p..p + 4].try_into()?);
            Ok(UtfDynVal::Str(read_utf_cstr(buf, base_str, soff)?))
        }
        0x0B => {
            *pos = p + 8;
            let doff = u32::from_be_bytes(buf[p..p + 4].try_into()?) as usize;
            let dlen = u32::from_be_bytes(buf[p + 4..p + 8].try_into()?) as usize;
            if dlen == 0 {
                Ok(UtfDynVal::Bytes(Vec::new()))
            } else {
                let s = base_data + doff;
                let e = s + dlen;
                if e > buf.len() {
                    anyhow::bail!("@UTF data slice out of bounds ({s}..{e} > {})", buf.len());
                }
                Ok(UtfDynVal::Bytes(buf[s..e].to_vec()))
            }
        }
        other => anyhow::bail!("unsupported @UTF column type {other:#x}"),
    }
}

pub fn parse_utf_table(buf: &[u8]) -> Result<ParsedUtfTable> {
    if buf.len() < 32 || &buf[0..4] != b"@UTF" {
        anyhow::bail!("not a @UTF table");
    }
    let _table_size = u32::from_be_bytes(buf[4..8].try_into()?);
    let encoding = u16::from_be_bytes(buf[8..10].try_into()?);
    let rows_off = u16::from_be_bytes(buf[10..12].try_into()?) as usize;
    let str_off = u32::from_be_bytes(buf[12..16].try_into()?) as usize;
    let data_off = u32::from_be_bytes(buf[16..20].try_into()?) as usize;
    let tname_off = u32::from_be_bytes(buf[20..24].try_into()?);
    let num_cols = u16::from_be_bytes(buf[24..26].try_into()?) as usize;
    let row_width = u16::from_be_bytes(buf[26..28].try_into()?) as usize;
    let num_rows = u32::from_be_bytes(buf[28..32].try_into()?) as usize;

    let base_str = 8 + str_off;
    let base_data = 8 + data_off;
    let table_name = read_utf_cstr(buf, base_str, tname_off)?;

    let mut pos = 32usize;
    let mut cols = Vec::with_capacity(num_cols);
    for _ in 0..num_cols {
        if pos >= buf.len() {
            anyhow::bail!("truncated @UTF schema");
        }
        let flags = buf[pos];
        pos += 1;
        let vtype = flags & 0x0F;
        let name = if (flags & 0x10) != 0 {
            let noff = u32::from_be_bytes(buf[pos..pos + 4].try_into()?);
            pos += 4;
            read_utf_cstr(buf, base_str, noff)?
        } else {
            String::new()
        };
        let constant = if (flags & 0x20) != 0 {
            Some(read_utf_val(buf, &mut pos, vtype, base_str, base_data)?)
        } else {
            None
        };
        cols.push(ParsedUtfCol {
            flags,
            vtype,
            name,
            constant,
        });
    }

    let mut rows = Vec::with_capacity(num_rows);
    for r in 0..num_rows {
        let mut rp = 8 + rows_off + r * row_width;
        let mut row = Vec::with_capacity(num_cols);
        for col in &cols {
            if (col.flags & 0x40) != 0 {
                row.push(read_utf_val(buf, &mut rp, col.vtype, base_str, base_data)?);
            } else if let Some(ref cv) = col.constant {
                row.push(cv.clone());
            } else {
                row.push(UtfDynVal::Null);
            }
        }
        rows.push(row);
    }

    Ok(ParsedUtfTable {
        encoding,
        table_name,
        cols,
        rows,
    })
}

fn utf_val_byte_width(vtype: u8) -> u16 {
    match vtype {
        0x00 | 0x01 => 1,
        0x02 | 0x03 => 2,
        0x04 | 0x05 | 0x08 | 0x0A => 4,
        0x06 | 0x07 | 0x09 | 0x0B => 8,
        _ => 4,
    }
}

pub fn serialize_utf_table(t: &ParsedUtfTable) -> Result<Vec<u8>> {
    let mut str_pool: Vec<u8> = Vec::from(&b"<NULL>\0"[..]);
    let mut intern_str = |s: &str| -> u32 {
        if s.is_empty() {
            return 0;
        }
        let off = str_pool.len() as u32;
        str_pool.extend_from_slice(s.as_bytes());
        str_pool.push(0);
        off
    };

    let mut data_pool: Vec<u8> = Vec::new();
    let mut add_bytes = |b: &[u8]| -> (u32, u32) {
        if b.is_empty() {
            return (0, 0);
        }
        // Align larger embedded blobs (e.g. AFS2 AwbFile / nested tables) to 32 bytes
        if b.len() >= 16 {
            while (data_pool.len() & 31) != 0 {
                data_pool.push(0);
            }
        }
        let off = data_pool.len() as u32;
        let len = b.len() as u32;
        data_pool.extend_from_slice(b);
        (off, len)
    };

    let write_val = |buf: &mut Vec<u8>,
                     v: &UtfDynVal,
                     vtype: u8,
                     intern_str: &mut dyn FnMut(&str) -> u32,
                     add_bytes: &mut dyn FnMut(&[u8]) -> (u32, u32)| {
        match v {
            UtfDynVal::U8(x) => buf.push(*x),
            UtfDynVal::I8(x) => buf.push(*x as u8),
            UtfDynVal::U16(x) => buf.extend_from_slice(&x.to_be_bytes()),
            UtfDynVal::I16(x) => buf.extend_from_slice(&x.to_be_bytes()),
            UtfDynVal::U32(x) => buf.extend_from_slice(&x.to_be_bytes()),
            UtfDynVal::I32(x) => buf.extend_from_slice(&x.to_be_bytes()),
            UtfDynVal::U64(x) => buf.extend_from_slice(&x.to_be_bytes()),
            UtfDynVal::I64(x) => buf.extend_from_slice(&x.to_be_bytes()),
            UtfDynVal::F32(x) => buf.extend_from_slice(&x.to_be_bytes()),
            UtfDynVal::F64(x) => buf.extend_from_slice(&x.to_be_bytes()),
            UtfDynVal::Str(s) => {
                let off = intern_str(s);
                buf.extend_from_slice(&off.to_be_bytes());
            }
            UtfDynVal::Bytes(b) => {
                let (off, len) = add_bytes(b);
                buf.extend_from_slice(&off.to_be_bytes());
                buf.extend_from_slice(&len.to_be_bytes());
            }
            UtfDynVal::Null => {
                buf.resize(buf.len() + utf_val_byte_width(vtype) as usize, 0);
            }
        }
    };

    let tname_off = intern_str(&t.table_name);
    let mut schema_buf = Vec::new();
    let mut row_width: u16 = 0;

    for col in &t.cols {
        schema_buf.push(col.flags);
        if (col.flags & 0x10) != 0 {
            let noff = intern_str(&col.name);
            schema_buf.extend_from_slice(&noff.to_be_bytes());
        }
        if (col.flags & 0x20) != 0 {
            let cv = col.constant.as_ref().unwrap_or(&UtfDynVal::Null);
            write_val(&mut schema_buf, cv, col.vtype, &mut intern_str, &mut add_bytes);
        }
        if (col.flags & 0x40) != 0 {
            row_width += utf_val_byte_width(col.vtype);
        }
    }

    let mut rows_buf = Vec::with_capacity(t.rows.len() * row_width as usize);
    for row in &t.rows {
        for (ci, col) in t.cols.iter().enumerate() {
            if (col.flags & 0x40) != 0 {
                let v = row.get(ci).unwrap_or(&UtfDynVal::Null);
                write_val(&mut rows_buf, v, col.vtype, &mut intern_str, &mut add_bytes);
            }
        }
    }

    let rows_off_u32 = 0x18 + schema_buf.len() as u32;
    if rows_off_u32 > u16::MAX as u32 {
        anyhow::bail!("@UTF rows_offset exceeds u16::MAX ({rows_off_u32})");
    }
    let strings_offset = rows_off_u32 + rows_buf.len() as u32;
    let raw_data_off = strings_offset + str_pool.len() as u32;
    // Align data section to 32-byte file boundary (8 + data_offset is divisible by 32)
    let abs_data = 8 + raw_data_off as usize;
    let padded_abs_data = (abs_data + 31) & !31;
    let data_pad = padded_abs_data - abs_data;
    let data_offset = raw_data_off + data_pad as u32;
    let table_size = data_offset + data_pool.len() as u32;

    let mut out = Vec::with_capacity(8 + table_size as usize);
    out.extend_from_slice(b"@UTF");
    out.extend_from_slice(&table_size.to_be_bytes());
    out.extend_from_slice(&t.encoding.to_be_bytes());
    out.extend_from_slice(&(rows_off_u32 as u16).to_be_bytes());
    out.extend_from_slice(&strings_offset.to_be_bytes());
    out.extend_from_slice(&data_offset.to_be_bytes());
    out.extend_from_slice(&tname_off.to_be_bytes());
    out.extend_from_slice(&(t.cols.len() as u16).to_be_bytes());
    out.extend_from_slice(&row_width.to_be_bytes());
    out.extend_from_slice(&(t.rows.len() as u32).to_be_bytes());
    out.extend_from_slice(&schema_buf);
    out.extend_from_slice(&rows_buf);
    out.extend_from_slice(&str_pool);
    out.resize(out.len() + data_pad, 0);
    out.extend_from_slice(&data_pool);
    Ok(out)
}

pub fn build_self_contained_acb_from_template(
    template_acb: &[u8],
    music_id: i64,
    is_preview: bool,
    adx_bytes: &[u8],
) -> Result<Vec<u8>> {
    let (sample_rate, channels, total_samples) = parse_adx_header(adx_bytes)?;
    let duration_ms = ((total_samples as u64) * 1000) / (sample_rate.max(1) as u64);
    let awb_bytes = pack_afs2_awb_v2(adx_bytes);

    let mut hdr = parse_utf_table(template_acb)?;
    if hdr.rows.is_empty() {
        anyhow::bail!("template ACB Header has no rows");
    }

    let cue_sheet_name = if is_preview {
        format!("INGAME_PREVIEW_{music_id}")
    } else {
        format!("Music_{music_id}")
    };
    let acb_guid = Md5::digest(
        format!(
            "sod-acb-{}-{music_id}",
            if is_preview { "preview" } else { "music" }
        )
        .as_bytes(),
    )
    .to_vec();

    // Update CueTable
    let cue_raw = hdr
        .get_bytes(0, "CueTable")
        .ok_or_else(|| anyhow::anyhow!("template ACB missing CueTable"))?
        .to_vec();
    let mut cue_tbl = parse_utf_table(&cue_raw)?;
    if !cue_tbl.rows.is_empty() {
        cue_tbl.set_cell(
            0,
            "Length",
            UtfDynVal::U32(duration_ms.min(u32::MAX as u64) as u32),
        );
    }
    let new_cue_raw = serialize_utf_table(&cue_tbl)?;

    // Update CueNameTable -> official client looks up CueName == musicId.ToString()
    let cn_raw = hdr
        .get_bytes(0, "CueNameTable")
        .ok_or_else(|| anyhow::anyhow!("template ACB missing CueNameTable"))?
        .to_vec();
    let mut cn_tbl = parse_utf_table(&cn_raw)?;
    if !cn_tbl.rows.is_empty() {
        cn_tbl.set_cell(0, "CueName", UtfDynVal::Str(music_id.to_string()));
        cn_tbl.set_cell(0, "CueIndex", UtfDynVal::U16(0));
    }
    let new_cn_raw = serialize_utf_table(&cn_tbl)?;

    // Update WaveformTable -> ADX memory AWB embedded directly inside ACB AwbFile
    let wf_raw = hdr
        .get_bytes(0, "WaveformTable")
        .ok_or_else(|| anyhow::anyhow!("template ACB missing WaveformTable"))?
        .to_vec();
    let mut wf_tbl = parse_utf_table(&wf_raw)?;
    if !wf_tbl.rows.is_empty() {
        wf_tbl.set_cell(0, "MemoryAwbId", UtfDynVal::U16(0));
        wf_tbl.set_cell(0, "EncodeType", UtfDynVal::U8(0)); // 0 = ADX
        wf_tbl.set_cell(0, "Streaming", UtfDynVal::U8(0)); // 0 = In-ACB AwbFile
        wf_tbl.set_cell(0, "NumChannels", UtfDynVal::U8(channels as u8));
        wf_tbl.set_cell(0, "LoopFlag", UtfDynVal::U8(if is_preview { 1 } else { 0 }));
        wf_tbl.set_cell(
            0,
            "SamplingRate",
            UtfDynVal::U16(sample_rate.min(u16::MAX as u32) as u16),
        );
        wf_tbl.set_cell(0, "NumSamples", UtfDynVal::U32(total_samples));
        wf_tbl.set_cell(0, "StreamAwbPortNo", UtfDynVal::U16(0xFFFF));
        wf_tbl.set_cell(0, "StreamAwbId", UtfDynVal::U16(0xFFFF));
    }
    let new_wf_raw = serialize_utf_table(&wf_tbl)?;

    hdr.set_cell(0, "Name", UtfDynVal::Str(cue_sheet_name));
    hdr.set_cell(0, "AcbGuid", UtfDynVal::Bytes(acb_guid));
    hdr.set_cell(0, "CueTable", UtfDynVal::Bytes(new_cue_raw));
    hdr.set_cell(0, "CueNameTable", UtfDynVal::Bytes(new_cn_raw));
    hdr.set_cell(0, "WaveformTable", UtfDynVal::Bytes(new_wf_raw));
    hdr.set_cell(0, "AwbFile", UtfDynVal::Bytes(awb_bytes));

    serialize_utf_table(&hdr)
}

#[derive(Clone)]
enum UtfVal {
    U8(u8),
    U16(u16),
    U32(u32),
    F32(f32),
    Str(String),
    Bytes(Vec<u8>),
}

impl UtfVal {
    #[allow(dead_code)]
    fn type_code(&self) -> u8 {
        match self {
            UtfVal::U8(_) => 0x00,
            UtfVal::U16(_) => 0x02,
            UtfVal::U32(_) => 0x04,
            UtfVal::F32(_) => 0x08,
            UtfVal::Str(_) => 0x0A,
            UtfVal::Bytes(_) => 0x0B,
        }
    }
}

struct UtfCol {
    name: &'static str,
    val_type: u8,
}

fn build_utf_table(table_name: &str, cols: &[UtfCol], rows: &[Vec<UtfVal>]) -> Vec<u8> {
    let mut str_pool: Vec<u8> = Vec::from(&b"<NULL>\0"[..]);
    let mut intern_str = |s: &str| -> u32 {
        if s.is_empty() {
            return 0;
        }
        let off = str_pool.len() as u32;
        str_pool.extend_from_slice(s.as_bytes());
        str_pool.push(0);
        off
    };

    let mut data_pool: Vec<u8> = Vec::new();
    let mut add_bytes = |b: &[u8]| -> (u32, u32) {
        if b.is_empty() {
            return (0, 0);
        }
        let off = data_pool.len() as u32;
        let len = b.len() as u32;
        data_pool.extend_from_slice(b);
        (off, len)
    };

    let table_name_off = intern_str(table_name);
    let mut schema_buf = Vec::new();
    let mut row_width: u16 = 0;

    for col in cols {
        // Storage flag 0x50 = per-row data
        schema_buf.push(0x50 | (col.val_type & 0x0F));
        let col_off = intern_str(col.name);
        schema_buf.extend_from_slice(&col_off.to_be_bytes());
        row_width += match col.val_type {
            0x00 | 0x01 => 1,
            0x02 | 0x03 => 2,
            0x04 | 0x05 | 0x08 | 0x0A => 4,
            0x06 | 0x07 | 0x09 | 0x0B => 8,
            _ => 4,
        };
    }

    let mut rows_buf = Vec::with_capacity(rows.len() * row_width as usize);
    for row in rows {
        for v in row {
            match v {
                UtfVal::U8(x) => rows_buf.push(*x),
                UtfVal::U16(x) => rows_buf.extend_from_slice(&x.to_be_bytes()),
                UtfVal::U32(x) => rows_buf.extend_from_slice(&x.to_be_bytes()),
                UtfVal::F32(x) => rows_buf.extend_from_slice(&x.to_be_bytes()),
                UtfVal::Str(s) => {
                    let off = intern_str(s);
                    rows_buf.extend_from_slice(&off.to_be_bytes());
                }
                UtfVal::Bytes(b) => {
                    let (off, len) = add_bytes(b);
                    rows_buf.extend_from_slice(&off.to_be_bytes());
                    rows_buf.extend_from_slice(&len.to_be_bytes());
                }
            }
        }
    }

    // Header inside @UTF payload (starts at file offset 0x08, header length = 0x18 bytes)
    let rows_offset: u32 = 0x18 + schema_buf.len() as u32;
    let strings_offset: u32 = rows_offset + rows_buf.len() as u32;
    let data_offset: u32 = strings_offset + str_pool.len() as u32;
    let table_size: u32 = data_offset + data_pool.len() as u32;

    let mut out = Vec::with_capacity(8 + table_size as usize);
    out.extend_from_slice(b"@UTF");
    out.extend_from_slice(&table_size.to_be_bytes());
    out.extend_from_slice(&1u16.to_be_bytes()); // UTF-8 encoding
    out.extend_from_slice(&(rows_offset as u16).to_be_bytes());
    out.extend_from_slice(&strings_offset.to_be_bytes());
    out.extend_from_slice(&data_offset.to_be_bytes());
    out.extend_from_slice(&table_name_off.to_be_bytes());
    out.extend_from_slice(&(cols.len() as u16).to_be_bytes());
    out.extend_from_slice(&row_width.to_be_bytes());
    out.extend_from_slice(&(rows.len() as u32).to_be_bytes());
    out.extend_from_slice(&schema_buf);
    out.extend_from_slice(&rows_buf);
    out.extend_from_slice(&str_pool);
    out.extend_from_slice(&data_pool);
    out
}

fn build_acb_utf(
    music_id: i64,
    sample_rate: u32,
    channels: u16,
    total_samples: u32,
    duration_ms: u64,
    awb_bytes: &[u8],
) -> Vec<u8> {
    let cue_sheet_name = format!("Music_{music_id}");
    let music_id_str = music_id.to_string();

    let cue_table = build_utf_table(
        "Cue",
        &[
            UtfCol { name: "CueId", val_type: 0x04 },
            UtfCol { name: "ReferenceType", val_type: 0x00 },
            UtfCol { name: "ReferenceIndex", val_type: 0x02 },
            UtfCol { name: "UserData", val_type: 0x0A },
            UtfCol { name: "WorkAisacStartNum", val_type: 0x02 },
            UtfCol { name: "WorkAisacNum", val_type: 0x00 },
            UtfCol { name: "Length", val_type: 0x04 },
            UtfCol { name: "NumCueLimit", val_type: 0x00 },
            UtfCol { name: "CuePriority", val_type: 0x00 },
            UtfCol { name: "HeaderVisibility", val_type: 0x00 },
            UtfCol { name: "NumRelatedWaveforms", val_type: 0x02 },
        ],
        &[vec![
            UtfVal::U32(1),
            UtfVal::U8(3), // Sequence
            UtfVal::U16(0),
            UtfVal::Str(String::new()),
            UtfVal::U16(0),
            UtfVal::U8(0),
            UtfVal::U32(duration_ms.min(u32::MAX as u64) as u32),
            UtfVal::U8(0),
            UtfVal::U8(0),
            UtfVal::U8(1),
            UtfVal::U16(1),
        ]],
    );

    let cue_name_table = build_utf_table(
        "CueName",
        &[
            UtfCol { name: "CueName", val_type: 0x0A },
            UtfCol { name: "CueIndex", val_type: 0x02 },
        ],
        &[
            vec![UtfVal::Str("1".to_string()), UtfVal::U16(0)],
            vec![UtfVal::Str(music_id_str), UtfVal::U16(0)],
        ],
    );

    let waveform_table = build_utf_table(
        "Waveform",
        &[
            UtfCol { name: "Id", val_type: 0x02 },
            UtfCol { name: "EncodeType", val_type: 0x00 },
            UtfCol { name: "Streaming", val_type: 0x00 },
            UtfCol { name: "NumChannels", val_type: 0x00 },
            UtfCol { name: "SamplingRate", val_type: 0x02 },
            UtfCol { name: "NumSamples", val_type: 0x04 },
            UtfCol { name: "LoopFlag", val_type: 0x00 },
            UtfCol { name: "StreamAwbPortNo", val_type: 0x02 },
            UtfCol { name: "StreamAwbId", val_type: 0x02 },
            UtfCol { name: "MemoryAwbId", val_type: 0x02 },
        ],
        &[vec![
            UtfVal::U16(0),
            UtfVal::U8(0), // ADX
            UtfVal::U8(1), // Stream from AWB
            UtfVal::U8(channels as u8),
            UtfVal::U16(sample_rate.min(u16::MAX as u32) as u16),
            UtfVal::U32(total_samples),
            UtfVal::U8(0),
            UtfVal::U16(0),
            UtfVal::U16(0),
            UtfVal::U16(0xFFFF),
        ]],
    );

    let synth_table = build_utf_table(
        "Synth",
        &[
            UtfCol { name: "Type", val_type: 0x00 },
            UtfCol { name: "ComplexType", val_type: 0x00 },
            UtfCol { name: "VoiceLimitGroupName", val_type: 0x0A },
            UtfCol { name: "CommandIndex", val_type: 0x02 },
            UtfCol { name: "ReferenceItems", val_type: 0x0B },
        ],
        &[vec![
            UtfVal::U8(0),
            UtfVal::U8(0),
            UtfVal::Str(String::new()),
            UtfVal::U16(0xFFFF),
            UtfVal::Bytes(vec![0x01, 0x00, 0x00, 0x00]),
        ]],
    );

    let track_table = build_utf_table(
        "Track",
        &[
            UtfCol { name: "EventIndex", val_type: 0x02 },
            UtfCol { name: "CommandIndex", val_type: 0x02 },
            UtfCol { name: "TargetType", val_type: 0x00 },
            UtfCol { name: "TargetName", val_type: 0x0A },
        ],
        &[vec![
            UtfVal::U16(0),
            UtfVal::U16(0xFFFF),
            UtfVal::U8(0),
            UtfVal::Str(String::new()),
        ]],
    );

    let sequence_table = build_utf_table(
        "Sequence",
        &[
            UtfCol { name: "NumTracks", val_type: 0x02 },
            UtfCol { name: "TrackIndex", val_type: 0x0B },
            UtfCol { name: "CommandIndex", val_type: 0x02 },
            UtfCol { name: "Type", val_type: 0x00 },
            UtfCol { name: "PlaybackRatio", val_type: 0x08 },
        ],
        &[vec![
            UtfVal::U16(1),
            UtfVal::Bytes(vec![0x00, 0x00]),
            UtfVal::U16(0xFFFF),
            UtfVal::U8(0),
            UtfVal::F32(1.0),
        ]],
    );

    let empty_table = |name: &str| {
        build_utf_table(
            name,
            &[UtfCol { name: "Id", val_type: 0x04 }],
            &[],
        )
    };

    let awb_md5 = Md5::digest(awb_bytes).to_vec();
    let stream_awb_hash_table = build_utf_table(
        "StreamAwb",
        &[
            UtfCol { name: "Name", val_type: 0x0A },
            UtfCol { name: "Hash", val_type: 0x0B },
        ],
        &[vec![UtfVal::Str(cue_sheet_name.clone()), UtfVal::Bytes(awb_md5)]],
    );

    let afs2_header_slice = awb_bytes[..awb_bytes.len().min(32)].to_vec();
    let stream_awb_afs2_header = build_utf_table(
        "StreamAwbAfs2Header",
        &[
            UtfCol { name: "AwbId", val_type: 0x02 },
            UtfCol { name: "Header", val_type: 0x0B },
        ],
        &[vec![UtfVal::U16(0), UtfVal::Bytes(afs2_header_slice)]],
    );

    let cols = [
        UtfCol { name: "FileIdentifier", val_type: 0x04 },
        UtfCol { name: "Size", val_type: 0x04 },
        UtfCol { name: "Version", val_type: 0x04 },
        UtfCol { name: "Type", val_type: 0x00 },
        UtfCol { name: "Target", val_type: 0x00 },
        UtfCol { name: "Name", val_type: 0x0A },
        UtfCol { name: "AcfMd5Hash", val_type: 0x0B },
        UtfCol { name: "CueTable", val_type: 0x0B },
        UtfCol { name: "CueNameTable", val_type: 0x0B },
        UtfCol { name: "WaveformTable", val_type: 0x0B },
        UtfCol { name: "AisacTable", val_type: 0x0B },
        UtfCol { name: "GraphTable", val_type: 0x0B },
        UtfCol { name: "GlobalAisacReferenceTable", val_type: 0x0B },
        UtfCol { name: "AisacNameTable", val_type: 0x0B },
        UtfCol { name: "SynthTable", val_type: 0x0B },
        UtfCol { name: "CommandTable", val_type: 0x0B },
        UtfCol { name: "TrackTable", val_type: 0x0B },
        UtfCol { name: "SequenceTable", val_type: 0x0B },
        UtfCol { name: "AwbFile", val_type: 0x0B },
        UtfCol { name: "StreamAwbHash", val_type: 0x0B },
        UtfCol { name: "StreamAwbAfs2Header", val_type: 0x0B },
    ];
    let row = vec![
        UtfVal::U32(0),
        UtfVal::U32(0),
        UtfVal::U32(0x0138_0000),
        UtfVal::U8(0),
        UtfVal::U8(0),
        UtfVal::Str(cue_sheet_name),
        UtfVal::Bytes(vec![0u8; 16]),
        UtfVal::Bytes(cue_table),
        UtfVal::Bytes(cue_name_table),
        UtfVal::Bytes(waveform_table),
        UtfVal::Bytes(empty_table("Aisac")),
        UtfVal::Bytes(empty_table("Graph")),
        UtfVal::Bytes(empty_table("GlobalAisacReference")),
        UtfVal::Bytes(empty_table("AisacName")),
        UtfVal::Bytes(synth_table),
        UtfVal::Bytes(empty_table("Command")),
        UtfVal::Bytes(track_table),
        UtfVal::Bytes(sequence_table),
        UtfVal::Bytes(Vec::new()),
        UtfVal::Bytes(stream_awb_hash_table),
        UtfVal::Bytes(stream_awb_afs2_header),
    ];
    build_utf_table("Header", &cols, &[row])
}

pub fn convert_audio_to_criware(
    input_path: &Path,
    output_dir: &Path,
    music_id: i64,
    custom_cmd: &str,
) -> Result<CriwareConversionResult> {
    if !input_path.is_file() {
        anyhow::bail!("Input audio file not found: {}", input_path.display());
    }
    std::fs::create_dir_all(output_dir)?;

    let acb_path = output_dir.join(format!("Music_{music_id}.acb"));
    let awb_path = output_dir.join(format!("Music_{music_id}.awb"));
    let ext = input_path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    if !custom_cmd.trim().is_empty() {
        let cmd_str = custom_cmd
            .replace("{input}", &input_path.to_string_lossy())
            .replace("{acb}", &acb_path.to_string_lossy())
            .replace("{awb}", &awb_path.to_string_lossy())
            .replace("{music_id}", &music_id.to_string());
        let status = Command::new("sh")
            .arg("-c")
            .arg(&cmd_str)
            .status()
            .with_context(|| format!("Failed to invoke custom Criware converter: {cmd_str}"))?;
        if !status.success() {
            anyhow::bail!("Custom Criware converter exited with {status}");
        }
        if !acb_path.is_file() || !awb_path.is_file() {
            anyhow::bail!("Custom Criware converter finished without producing .acb and .awb");
        }
        return Ok(CriwareConversionResult {
            acb_path: acb_path.to_string_lossy().to_string(),
            awb_path: awb_path.to_string_lossy().to_string(),
            format: if ext.is_empty() { "custom".to_string() } else { ext },
            sample_rate: 44100,
            channels: 2,
            duration_ms: 0,
            encoder: "custom_cmd".to_string(),
        });
    }

    let tmp_adx = output_dir.join(format!("Music_{music_id}.tmp.adx"));
    let mut encoder_used = "ffmpeg+adx";

    let ffmpeg_ok = Command::new("ffmpeg")
        .args([
            "-y",
            "-i",
            &input_path.to_string_lossy(),
            "-ar",
            "44100",
            "-ac",
            "2",
            "-c:a",
            "adpcm_adx",
            "-f",
            "adx",
            &tmp_adx.to_string_lossy(),
        ])
        .output()
        .map(|o| o.status.success() && tmp_adx.is_file())
        .unwrap_or(false);

    let (adx_bytes, sample_rate, channels, total_samples) = if ffmpeg_ok {
        let bytes = std::fs::read(&tmp_adx)?;
        let _ = std::fs::remove_file(&tmp_adx);
        let (sr, ch, samples) = parse_adx_header(&bytes)?;
        (bytes, sr, ch, samples)
    } else {
        let _ = std::fs::remove_file(&tmp_adx);
        let raw_in = std::fs::read(input_path)?;
        if raw_in.starts_with(b"RIFF") && raw_in.len() >= 12 && &raw_in[8..12] == b"WAVE" {
            encoder_used = "rust-wav-adx";
            let wav = parse_wav_pcm16(&raw_in)?;
            let (adx, samples) = encode_wav_to_adx(&wav);
            (adx, wav.sample_rate, wav.channels, samples)
        } else {
            anyhow::bail!(
                "ffmpeg is unavailable to decode '{ext}' audio; install ffmpeg or upload a 16-bit PCM .wav file"
            );
        }
    };

    let duration_ms = ((total_samples as u64) * 1000) / (sample_rate.max(1) as u64);
    let awb_bytes = pack_afs2_awb(&adx_bytes);
    let acb_bytes = build_acb_utf(
        music_id,
        sample_rate,
        channels,
        total_samples,
        duration_ms,
        &awb_bytes,
    );

    std::fs::write(&awb_path, &awb_bytes)?;
    std::fs::write(&acb_path, &acb_bytes)?;

    Ok(CriwareConversionResult {
        acb_path: acb_path.to_string_lossy().to_string(),
        awb_path: awb_path.to_string_lossy().to_string(),
        format: if ext.is_empty() { "adx".to_string() } else { ext },
        sample_rate,
        channels,
        duration_ms,
        encoder: encoder_used.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_synthetic_wav_440hz(sample_rate: u32, channels: u16, duration_ms: u64) -> Vec<u8> {
        let frames = ((sample_rate as u64 * duration_ms) / 1000) as usize;
        let data_bytes = frames * channels as usize * 2;
        let mut buf = Vec::with_capacity(44 + data_bytes);
        buf.extend_from_slice(b"RIFF");
        buf.extend_from_slice(&((36 + data_bytes) as u32).to_le_bytes());
        buf.extend_from_slice(b"WAVE");
        buf.extend_from_slice(b"fmt ");
        buf.extend_from_slice(&16u32.to_le_bytes());
        buf.extend_from_slice(&1u16.to_le_bytes()); // PCM
        buf.extend_from_slice(&channels.to_le_bytes());
        buf.extend_from_slice(&sample_rate.to_le_bytes());
        let byte_rate = sample_rate * channels as u32 * 2;
        buf.extend_from_slice(&byte_rate.to_le_bytes());
        buf.extend_from_slice(&(channels * 2).to_le_bytes());
        buf.extend_from_slice(&16u16.to_le_bytes());
        buf.extend_from_slice(b"data");
        buf.extend_from_slice(&(data_bytes as u32).to_le_bytes());

        for i in 0..frames {
            let t = (i as f64) / (sample_rate as f64);
            let sample = ((2.0 * std::f64::consts::PI * 440.0 * t).sin() * 12000.0) as i16;
            for _ in 0..channels {
                buf.extend_from_slice(&sample.to_le_bytes());
            }
        }
        buf
    }

    #[test]
    fn converts_synthetic_wav_to_valid_adx_awb_and_acb() {
        let dir = std::env::temp_dir().join(format!("sod_criware_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let wav_path = dir.join("sine440.wav");
        let wav_bytes = make_synthetic_wav_440hz(44100, 2, 250);
        std::fs::write(&wav_path, &wav_bytes).unwrap();

        // Test pure-Rust WAV -> ADX directly too
        let parsed = parse_wav_pcm16(&wav_bytes).unwrap();
        let (adx, samples) = encode_wav_to_adx(&parsed);
        assert_eq!(&adx[0..2], &[0x80, 0x00]);
        assert_eq!(&adx[34..40], b"(c)CRI");
        assert!(samples > 10000);

        // Test full conversion pipeline
        let out_dir = dir.join("out");
        let res = convert_audio_to_criware(&wav_path, &out_dir, 9001, "").unwrap();
        let awb = std::fs::read(&res.awb_path).unwrap();
        let acb = std::fs::read(&res.acb_path).unwrap();

        assert_eq!(&awb[0..4], b"AFS2");
        assert!(awb.len() > 64);
        assert_eq!(&acb[0..4], b"@UTF");
        assert!(acb.len() > 128);
        assert_eq!(res.channels, 2);
        assert_eq!(res.sample_rate, 44100);
        assert!(res.duration_ms >= 240);

        let extracted = extract_adx_from_awb(&awb).unwrap();
        assert_eq!(&extracted[0..2], &[0x80, 0x00]);
        let standalone_tbl = parse_utf_table(&acb).unwrap();
        assert_eq!(standalone_tbl.table_name, "Header");
        let patched = build_self_contained_acb_from_template(&acb, 20001, false, &extracted).unwrap();
        let patched_tbl = parse_utf_table(&patched).unwrap();
        assert_eq!(patched_tbl.get_str(0, "Name"), Some("Music_20001"));
        assert!(patched_tbl.get_bytes(0, "AwbFile").unwrap().starts_with(b"AFS2"));

        let cn_tbl = parse_utf_table(patched_tbl.get_bytes(0, "CueNameTable").unwrap()).unwrap();
        assert_eq!(cn_tbl.get_str(0, "CueName"), Some("20001"));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
