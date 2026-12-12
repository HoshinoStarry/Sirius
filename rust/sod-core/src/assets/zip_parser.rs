use anyhow::{bail, Result};

#[derive(Debug, Clone)]
pub struct EocdInfo {
    pub cd_offset: u64,
    pub cd_size: u64,
    pub total_entries: u64,
}

#[derive(Debug, Clone)]
pub struct CdEntry {
    pub filename: String,
    pub method: u16,
    pub crc32: u32,
    pub comp_size: u64,
    pub uncomp_size: u64,
    pub lh_offset: u64,
}

#[derive(Debug, Clone)]
pub struct LocalHeaderInfo {
    pub data_offset_in_slice: usize,
    pub method: u16,
}

fn r_u16(b: &[u8], off: usize) -> u16 {
    u16::from_le_bytes([b[off], b[off + 1]])
}

fn r_u32(b: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
}

fn r_u64(b: &[u8], off: usize) -> u64 {
    u64::from_le_bytes([
        b[off],
        b[off + 1],
        b[off + 2],
        b[off + 3],
        b[off + 4],
        b[off + 5],
        b[off + 6],
        b[off + 7],
    ])
}

/// Parse EOCD (and ZIP64 EOCD if present within the tail buffer).
/// `tail_start` is the file offset corresponding to `tail[0]`.
pub fn parse_eocd(tail: &[u8], _tail_start: u64) -> Result<EocdInfo> {
    if tail.len() < 22 {
        bail!("tail buffer too small for EOCD");
    }
    let mut eocd_pos = None;
    let min_pos = tail.len().saturating_sub(65557);
    for i in (min_pos..=tail.len() - 22).rev() {
        if tail[i..i + 4] == [0x50, 0x4b, 0x05, 0x06] {
            let comment_len = r_u16(tail, i + 20) as usize;
            if i + 22 + comment_len == tail.len() || eocd_pos.is_none() {
                eocd_pos = Some(i);
                if i + 22 + comment_len == tail.len() {
                    break;
                }
            }
        }
    }
    let pos = eocd_pos.ok_or_else(|| anyhow::anyhow!("ZIP EOCD signature not found"))?;
    let entries_u16 = r_u16(tail, pos + 10);
    let cd_size_u32 = r_u32(tail, pos + 12);
    let cd_offset_u32 = r_u32(tail, pos + 16);

    if entries_u16 != u16::MAX && cd_size_u32 != u32::MAX && cd_offset_u32 != u32::MAX {
        return Ok(EocdInfo {
            cd_offset: cd_offset_u32 as u64,
            cd_size: cd_size_u32 as u64,
            total_entries: entries_u16 as u64,
        });
    }

    // Look for ZIP64 EOCD Locator right before EOCD (20 bytes: PK\x06\x07)
    if pos >= 20 && tail[pos - 20..pos - 16] == [0x50, 0x4b, 0x06, 0x07] {
        let zip64_eocd_offset = r_u64(tail, pos - 12);
        if zip64_eocd_offset >= _tail_start {
            let rel = (zip64_eocd_offset - _tail_start) as usize;
            if rel + 56 <= tail.len() && tail[rel..rel + 4] == [0x50, 0x4b, 0x06, 0x06] {
                let total_entries = r_u64(tail, rel + 32);
                let cd_size = r_u64(tail, rel + 40);
                let cd_offset = r_u64(tail, rel + 48);
                return Ok(EocdInfo {
                    cd_offset,
                    cd_size,
                    total_entries,
                });
            }
        }
        bail!("ZIP64 EOCD outside tail buffer; offset={zip64_eocd_offset}");
    }

    Ok(EocdInfo {
        cd_offset: cd_offset_u32 as u64,
        cd_size: cd_size_u32 as u64,
        total_entries: entries_u16 as u64,
    })
}

pub fn parse_central_directory(cd: &[u8]) -> Result<Vec<CdEntry>> {
    let mut entries = Vec::new();
    let mut pos = 0usize;
    while pos + 46 <= cd.len() {
        if cd[pos..pos + 4] != [0x50, 0x4b, 0x01, 0x02] {
            bail!("Invalid Central Directory signature at offset {pos}");
        }
        let method = r_u16(cd, pos + 10);
        let crc32 = r_u32(cd, pos + 16);
        let mut comp_size = r_u32(cd, pos + 20) as u64;
        let mut uncomp_size = r_u32(cd, pos + 24) as u64;
        let fn_len = r_u16(cd, pos + 28) as usize;
        let ex_len = r_u16(cd, pos + 30) as usize;
        let cm_len = r_u16(cd, pos + 32) as usize;
        let mut lh_offset = r_u32(cd, pos + 42) as u64;

        let end = pos + 46 + fn_len + ex_len + cm_len;
        if end > cd.len() {
            bail!("Truncated Central Directory entry at {pos}");
        }

        let filename = String::from_utf8_lossy(&cd[pos + 46..pos + 46 + fn_len]).to_string();

        // Parse ZIP64 extra field (0x0001) if any 32-bit field is 0xFFFFFFFF
        if comp_size == u32::MAX as u64
            || uncomp_size == u32::MAX as u64
            || lh_offset == u32::MAX as u64
        {
            let ex = &cd[pos + 46 + fn_len..pos + 46 + fn_len + ex_len];
            let mut ep = 0usize;
            while ep + 4 <= ex.len() {
                let tag = r_u16(ex, ep);
                let sz = r_u16(ex, ep + 2) as usize;
                ep += 4;
                if ep + sz > ex.len() {
                    break;
                }
                if tag == 0x0001 {
                    let mut p = ep;
                    if uncomp_size == u32::MAX as u64 && p + 8 <= ep + sz {
                        uncomp_size = r_u64(ex, p);
                        p += 8;
                    }
                    if comp_size == u32::MAX as u64 && p + 8 <= ep + sz {
                        comp_size = r_u64(ex, p);
                        p += 8;
                    }
                    if lh_offset == u32::MAX as u64 && p + 8 <= ep + sz {
                        lh_offset = r_u64(ex, p);
                    }
                    break;
                }
                ep += sz;
            }
        }

        if !filename.ends_with('/') {
            entries.push(CdEntry {
                filename,
                method,
                crc32,
                comp_size,
                uncomp_size,
                lh_offset,
            });
        }
        pos = end;
    }
    Ok(entries)
}

pub fn parse_local_header(buf: &[u8]) -> Result<LocalHeaderInfo> {
    if buf.len() < 30 {
        bail!("Local header too short ({} bytes)", buf.len());
    }
    if buf[0..4] != [0x50, 0x4b, 0x03, 0x04] {
        bail!("Invalid Local File Header signature");
    }
    let method = r_u16(buf, 8);
    let fn_len = r_u16(buf, 26) as usize;
    let ex_len = r_u16(buf, 28) as usize;
    let data_offset_in_slice = 30 + fn_len + ex_len;
    Ok(LocalHeaderInfo {
        data_offset_in_slice,
        method,
    })
}
