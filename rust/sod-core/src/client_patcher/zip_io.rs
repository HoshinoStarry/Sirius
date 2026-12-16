use anyhow::{bail, Context, Result};
use flate2::read::DeflateDecoder;
use flate2::write::DeflateEncoder;
use flate2::Compression;
use std::io::{Cursor, Read, Seek, SeekFrom, Write};

#[derive(Debug, Clone)]
pub struct ZipEntryInfo {
    pub name: String,
    pub flags: u16,
    pub compression_method: u16,
    pub dos_time: u16,
    pub dos_date: u16,
    pub crc32: u32,
    pub compressed_size: u32,
    pub uncompressed_size: u32,
    pub external_attrs: u32,
    pub local_header_offset: u64,
}

impl ZipEntryInfo {
    pub fn is_dir(&self) -> bool {
        self.name.ends_with('/')
    }
}

pub struct ZipReader<R: Read + Seek> {
    reader: R,
    entries: Vec<ZipEntryInfo>,
}

impl ZipReader<Cursor<&[u8]>> {
    pub fn from_bytes(bytes: &[u8]) -> Result<ZipReader<Cursor<&[u8]>>> {
        ZipReader::new(Cursor::new(bytes))
    }
}

impl<R: Read + Seek> ZipReader<R> {
    pub fn new(mut reader: R) -> Result<Self> {
        let total_len = reader.seek(SeekFrom::End(0))?;
        if total_len < 22 {
            bail!("ZIP file too short ({total_len} bytes)");
        }
        let search_back = total_len.min(65535 + 22);
        let search_start = total_len - search_back;
        reader.seek(SeekFrom::Start(search_start))?;
        let mut tail = vec![0u8; search_back as usize];
        reader.read_exact(&mut tail)?;

        let mut eocd_rel = None;
        for i in (0..=tail.len().saturating_sub(22)).rev() {
            if tail[i..i + 4] == [0x50, 0x4b, 0x05, 0x06] {
                let comment_len = u16::from_le_bytes([tail[i + 20], tail[i + 21]]) as usize;
                if i + 22 + comment_len == tail.len() {
                    eocd_rel = Some(i);
                    break;
                }
            }
        }
        let eocd_rel = eocd_rel.context("ZIP EOCD signature not found")?;
        let eocd = &tail[eocd_rel..eocd_rel + 22];

        let total_entries = u16::from_le_bytes([eocd[10], eocd[11]]) as usize;
        let cd_size = u32::from_le_bytes(eocd[12..16].try_into()?) as usize;
        let cd_offset = u32::from_le_bytes(eocd[16..20].try_into()?) as u64;

        if cd_offset + cd_size as u64 > total_len {
            bail!("ZIP Central Directory out of bounds");
        }

        reader.seek(SeekFrom::Start(cd_offset))?;
        let mut cd_buf = vec![0u8; cd_size];
        reader.read_exact(&mut cd_buf)?;

        let mut entries = Vec::with_capacity(total_entries);
        let mut pos = 0usize;
        while pos + 46 <= cd_buf.len() {
            if cd_buf[pos..pos + 4] != [0x50, 0x4b, 0x01, 0x02] {
                bail!("invalid Central Directory header at {pos}");
            }
            let flags = u16::from_le_bytes([cd_buf[pos + 8], cd_buf[pos + 9]]);
            let compression_method = u16::from_le_bytes([cd_buf[pos + 10], cd_buf[pos + 11]]);
            let dos_time = u16::from_le_bytes([cd_buf[pos + 12], cd_buf[pos + 13]]);
            let dos_date = u16::from_le_bytes([cd_buf[pos + 14], cd_buf[pos + 15]]);
            let crc32 = u32::from_le_bytes(cd_buf[pos + 16..pos + 20].try_into()?);
            let compressed_size = u32::from_le_bytes(cd_buf[pos + 20..pos + 24].try_into()?);
            let uncompressed_size = u32::from_le_bytes(cd_buf[pos + 24..pos + 28].try_into()?);
            let fname_len = u16::from_le_bytes([cd_buf[pos + 28], cd_buf[pos + 29]]) as usize;
            let extra_len = u16::from_le_bytes([cd_buf[pos + 30], cd_buf[pos + 31]]) as usize;
            let comment_len = u16::from_le_bytes([cd_buf[pos + 32], cd_buf[pos + 33]]) as usize;
            let external_attrs = u32::from_le_bytes(cd_buf[pos + 38..pos + 42].try_into()?);
            let local_header_offset =
                u32::from_le_bytes(cd_buf[pos + 42..pos + 46].try_into()?) as u64;

            let name_start = pos + 46;
            let name_end = name_start + fname_len;
            let next_pos = name_end + extra_len + comment_len;
            if next_pos > cd_buf.len() {
                bail!("Central Directory entry truncated at {pos}");
            }
            let name = String::from_utf8_lossy(&cd_buf[name_start..name_end]).into_owned();
            entries.push(ZipEntryInfo {
                name,
                flags,
                compression_method,
                dos_time,
                dos_date,
                crc32,
                compressed_size,
                uncompressed_size,
                external_attrs,
                local_header_offset,
            });
            pos = next_pos;
        }

        Ok(Self { reader, entries })
    }

    pub fn entries(&self) -> &[ZipEntryInfo] {
        &self.entries
    }

    pub fn find_entry(&self, name: &str) -> Option<ZipEntryInfo> {
        self.entries.iter().find(|e| e.name == name).cloned()
    }

    pub fn read_raw_compressed(&mut self, entry: &ZipEntryInfo) -> Result<Vec<u8>> {
        self.reader.seek(SeekFrom::Start(entry.local_header_offset))?;
        let mut lfh = [0u8; 30];
        self.reader.read_exact(&mut lfh)?;
        if lfh[0..4] != [0x50, 0x4b, 0x03, 0x04] {
            bail!("invalid Local File Header for {}", entry.name);
        }
        let fname_len = u16::from_le_bytes([lfh[26], lfh[27]]) as i64;
        let extra_len = u16::from_le_bytes([lfh[28], lfh[29]]) as i64;
        self.reader
            .seek(SeekFrom::Current(fname_len + extra_len))?;

        let mut buf = vec![0u8; entry.compressed_size as usize];
        self.reader.read_exact(&mut buf)?;
        Ok(buf)
    }

    pub fn read_decompressed(&mut self, entry: &ZipEntryInfo) -> Result<Vec<u8>> {
        let raw = self.read_raw_compressed(entry)?;
        match entry.compression_method {
            0 => Ok(raw),
            8 => {
                let mut dec = DeflateDecoder::new(&raw[..]);
                let mut out = Vec::with_capacity(entry.uncompressed_size as usize);
                dec.read_to_end(&mut out)
                    .with_context(|| format!("deflate decompress failed for {}", entry.name))?;
                Ok(out)
            }
            other => bail!(
                "unsupported ZIP compression method {other} for {}",
                entry.name
            ),
        }
    }
}

#[derive(Debug, Clone)]
struct WrittenCdEntry {
    name: Vec<u8>,
    flags: u16,
    method: u16,
    dos_time: u16,
    dos_date: u16,
    crc32: u32,
    compressed_size: u32,
    uncompressed_size: u32,
    external_attrs: u32,
    local_header_offset: u32,
}

pub struct AlignedZipWriter<W: Write + Seek> {
    writer: W,
    pos: u64,
    entries: Vec<WrittenCdEntry>,
}

impl<W: Write + Seek> AlignedZipWriter<W> {
    pub fn new(mut writer: W) -> Result<Self> {
        writer.seek(SeekFrom::Start(0))?;
        Ok(Self {
            writer,
            pos: 0,
            entries: Vec::new(),
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn write_raw_entry(
        &mut self,
        name: &str,
        flags: u16,
        method: u16,
        crc32: u32,
        uncompressed_size: u32,
        raw_data: &[u8],
        dos_time: u16,
        dos_date: u16,
        external_attrs: u32,
        align_stored: usize,
    ) -> Result<()> {
        if self.pos > u32::MAX as u64 {
            bail!("ZIP archive exceeds 4 GiB 32-bit limit");
        }
        let name_bytes = name.as_bytes();
        // Clear bit 3 (data descriptor) since we always write exact crc/sizes in LFH
        let clean_flags = flags & !0x0008;
        let compressed_size = raw_data.len() as u32;

        let extra_pad_len = if method == 0 && align_stored > 1 {
            let header_end = self.pos + 30 + name_bytes.len() as u64;
            let rem = (header_end % align_stored as u64) as usize;
            if rem == 0 {
                0
            } else {
                align_stored - rem
            }
        } else {
            0
        };

        let lfh_offset = self.pos as u32;
        let mut lfh = Vec::with_capacity(30 + name_bytes.len() + extra_pad_len);
        lfh.extend_from_slice(&[0x50, 0x4b, 0x03, 0x04]);
        lfh.extend_from_slice(&20u16.to_le_bytes()); // version needed
        lfh.extend_from_slice(&clean_flags.to_le_bytes());
        lfh.extend_from_slice(&method.to_le_bytes());
        lfh.extend_from_slice(&dos_time.to_le_bytes());
        lfh.extend_from_slice(&dos_date.to_le_bytes());
        lfh.extend_from_slice(&crc32.to_le_bytes());
        lfh.extend_from_slice(&compressed_size.to_le_bytes());
        lfh.extend_from_slice(&uncompressed_size.to_le_bytes());
        lfh.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        lfh.extend_from_slice(&(extra_pad_len as u16).to_le_bytes());
        lfh.extend_from_slice(name_bytes);
        if extra_pad_len > 0 {
            lfh.resize(lfh.len() + extra_pad_len, 0);
        }

        self.writer.write_all(&lfh)?;
        self.writer.write_all(raw_data)?;
        self.pos += lfh.len() as u64 + raw_data.len() as u64;

        self.entries.push(WrittenCdEntry {
            name: name_bytes.to_vec(),
            flags: clean_flags,
            method,
            dos_time,
            dos_date,
            crc32,
            compressed_size,
            uncompressed_size,
            external_attrs,
            local_header_offset: lfh_offset,
        });
        Ok(())
    }

    pub fn write_stored_entry(
        &mut self,
        name: &str,
        data: &[u8],
        dos_time: u16,
        dos_date: u16,
        external_attrs: u32,
        align_stored: usize,
    ) -> Result<()> {
        let crc = crc32fast::hash(data);
        self.write_raw_entry(
            name,
            0,
            0,
            crc,
            data.len() as u32,
            data,
            dos_time,
            dos_date,
            external_attrs,
            align_stored,
        )
    }

    pub fn write_deflated_entry(
        &mut self,
        name: &str,
        data: &[u8],
        dos_time: u16,
        dos_date: u16,
        external_attrs: u32,
    ) -> Result<()> {
        let crc = crc32fast::hash(data);
        let mut enc = DeflateEncoder::new(Vec::new(), Compression::default());
        enc.write_all(data)?;
        let compressed = enc.finish()?;
        self.write_raw_entry(
            name,
            0,
            8,
            crc,
            data.len() as u32,
            &compressed,
            dos_time,
            dos_date,
            external_attrs,
            1,
        )
    }

    fn build_cd_and_eocd(&self) -> Result<(Vec<u8>, Vec<u8>)> {
        if self.entries.len() > u16::MAX as usize {
            bail!("too many ZIP entries ({})", self.entries.len());
        }
        let mut cd = Vec::new();
        for e in &self.entries {
            cd.extend_from_slice(&[0x50, 0x4b, 0x01, 0x02]);
            cd.extend_from_slice(&20u16.to_le_bytes()); // version made by
            cd.extend_from_slice(&20u16.to_le_bytes()); // version needed
            cd.extend_from_slice(&e.flags.to_le_bytes());
            cd.extend_from_slice(&e.method.to_le_bytes());
            cd.extend_from_slice(&e.dos_time.to_le_bytes());
            cd.extend_from_slice(&e.dos_date.to_le_bytes());
            cd.extend_from_slice(&e.crc32.to_le_bytes());
            cd.extend_from_slice(&e.compressed_size.to_le_bytes());
            cd.extend_from_slice(&e.uncompressed_size.to_le_bytes());
            cd.extend_from_slice(&(e.name.len() as u16).to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes()); // extra len
            cd.extend_from_slice(&0u16.to_le_bytes()); // comment len
            cd.extend_from_slice(&0u16.to_le_bytes()); // disk number start
            cd.extend_from_slice(&0u16.to_le_bytes()); // internal attrs
            cd.extend_from_slice(&e.external_attrs.to_le_bytes());
            cd.extend_from_slice(&e.local_header_offset.to_le_bytes());
            cd.extend_from_slice(&e.name);
        }

        let count = self.entries.len() as u16;
        let cd_size = cd.len() as u32;
        let cd_offset = self.pos as u32;
        let mut eocd = Vec::with_capacity(22);
        eocd.extend_from_slice(&[0x50, 0x4b, 0x05, 0x06]);
        eocd.extend_from_slice(&0u16.to_le_bytes());
        eocd.extend_from_slice(&0u16.to_le_bytes());
        eocd.extend_from_slice(&count.to_le_bytes());
        eocd.extend_from_slice(&count.to_le_bytes());
        eocd.extend_from_slice(&cd_size.to_le_bytes());
        eocd.extend_from_slice(&cd_offset.to_le_bytes());
        eocd.extend_from_slice(&0u16.to_le_bytes());

        Ok((cd, eocd))
    }

    pub fn finish_for_apk_signing(mut self) -> Result<(W, u64, Vec<u8>, Vec<u8>)> {
        let (cd, eocd) = self.build_cd_and_eocd()?;
        self.writer.flush()?;
        Ok((self.writer, self.pos, cd, eocd))
    }

    pub fn finish(mut self) -> Result<W> {
        let (cd, eocd) = self.build_cd_and_eocd()?;
        self.writer.write_all(&cd)?;
        self.writer.write_all(&eocd)?;
        self.writer.flush()?;
        Ok(self.writer)
    }
}
