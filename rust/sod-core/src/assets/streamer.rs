use crate::assets::cache::AssetCache;
use crate::assets::indexer::apply_mirror;
use crate::assets::zip_parser::parse_local_header;
use crate::config::AppConfig;
use crate::db::{AssetZipEntryRecord, Db};
use crate::log_bus::LogBus;
use crate::telemetry::LiveTelemetry;
use anyhow::{bail, Result};
use async_compression::tokio::bufread::DeflateDecoder;
use bytes::Bytes;
use crc32fast::Hasher as Crc32;
use futures_util::{Stream, StreamExt};
use reqwest::header::{ACCEPT_ENCODING, RANGE, USER_AGENT};
use std::io::{Error as IoError, ErrorKind, SeekFrom};
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt, BufReader};
use tokio::sync::RwLock;
use tokio_util::io::{ReaderStream, StreamReader};

pub type ByteStream = Pin<Box<dyn Stream<Item = Result<Bytes, IoError>> + Send>>;

const CHUNK_SIZE: usize = 32 * 1024;
const LFH_SLACK: u64 = 256;

#[derive(Clone)]
pub struct AssetStreamer {
    config: Arc<RwLock<AppConfig>>,
    db: Db,
    cache: AssetCache,
    client: reqwest::Client,
    logs: LogBus,
    telemetry: LiveTelemetry,
    tmp_dir: PathBuf,
    mirror_cooldown: Arc<Mutex<(String, u64)>>,
}

impl AssetStreamer {
    pub fn new(
        config: Arc<RwLock<AppConfig>>,
        db: Db,
        cache: AssetCache,
        tmp_dir: PathBuf,
        logs: LogBus,
        telemetry: LiveTelemetry,
    ) -> Self {
        let _ = std::fs::create_dir_all(&tmp_dir);
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(15))
            .read_timeout(Duration::from_secs(25))
            .build()
            .expect("reqwest client");
        Self {
            config,
            db,
            cache,
            client,
            logs,
            telemetry,
            tmp_dir,
            mirror_cooldown: Arc::new(Mutex::new((String::new(), 0))),
        }
    }

    fn now_unix_secs() -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0)
    }

    fn should_use_mirror(&self, mirror: &str) -> bool {
        let trimmed = mirror.trim();
        if trimmed.is_empty() {
            return false;
        }
        if let Ok(guard) = self.mirror_cooldown.lock() {
            if guard.0 == trimmed && Self::now_unix_secs() < guard.1 {
                return false;
            }
        }
        true
    }

    fn mark_mirror_failed(&self, mirror: &str) {
        let trimmed = mirror.trim();
        if trimmed.is_empty() {
            return;
        }
        if let Ok(mut guard) = self.mirror_cooldown.lock() {
            *guard = (trimmed.to_string(), Self::now_unix_secs() + 300);
        }
    }

    pub async fn current_github_mirror(&self) -> String {
        self.config.read().await.github_mirror.clone()
    }

    pub fn lookup_bundle(
        &self,
        kind: &str,
        platform: &str,
        rel_path: &str,
    ) -> Result<Option<AssetZipEntryRecord>> {
        let plat = platform.to_ascii_lowercase();
        let rel = rel_path.trim_start_matches('/');
        if let Some(hit) = self.db.find_asset_entry(kind, &plat, rel)? {
            return Ok(Some(hit));
        }
        // Probe across kinds in exact server-of-dreams order
        for k in ["2d-assets", "3d-assets", "cri-assets"] {
            if k != kind {
                if let Some(hit) = self.db.find_asset_entry(k, &plat, rel)? {
                    return Ok(Some(hit));
                }
            }
        }
        Ok(None)
    }

    pub fn lookup_exact(
        &self,
        category: &str,
        platform: &str,
        rel_path: &str,
    ) -> Result<Option<AssetZipEntryRecord>> {
        let rel = rel_path.trim_start_matches('/');
        self.db
            .find_asset_entry(category, &platform.to_ascii_lowercase(), rel)
    }

    fn cache_key(entry: &AssetZipEntryRecord) -> String {
        format!(
            "{}:{}:{}:{}",
            entry.category, entry.platform, entry.rel_path, entry.crc32
        )
    }

    /// Read entire small entry into memory (used for catalog.json and masterdata JSON tables).
    pub async fn read_all_bytes(&self, entry: &AssetZipEntryRecord) -> Result<Vec<u8>> {
        let (expected_len, mut stream) = self.open_stream(entry).await?;
        let mut out = Vec::with_capacity(expected_len as usize);
        while let Some(chunk) = stream.next().await {
            out.extend_from_slice(&chunk?);
        }
        Ok(out)
    }

    /// Read and verify a full entry using parallel 1 MiB HTTP Range chunks (for remote entries)
    /// without bloating the LRU disk cache, retrying/falling back to direct GitHub per chunk.
    pub async fn read_all_bytes_uncached(&self, entry: &AssetZipEntryRecord) -> Result<Vec<u8>> {
        use std::io::Read as _;
        use std::sync::atomic::{AtomicU64, Ordering};
        use tokio::sync::Semaphore;

        let label = format!("{}/{}", entry.category, entry.rel_path);
        if entry.source_kind == "local" {
            self.telemetry.begin_stream(&label, "本地 ZIP 缓存构建");
            let mut stream = self.open_local_decompressed(entry).await?;
            let mut out = Vec::with_capacity(entry.uncomp_size as usize);
            let mut hasher = Crc32::new();
            while let Some(chunk) = stream.next().await {
                match chunk {
                    Ok(c) => {
                        if !c.is_empty() {
                            hasher.update(&c);
                            out.extend_from_slice(&c);
                            self.telemetry.update_stream(
                                &label,
                                c.len() as u64,
                                out.len() as u64,
                                entry.uncomp_size,
                            );
                        }
                    }
                    Err(e) => {
                        self.telemetry.end_stream();
                        return Err(e.into());
                    }
                }
            }
            self.telemetry.end_stream();
            if entry.uncomp_size > 0 && out.len() as u64 != entry.uncomp_size {
                bail!("本地 {label} 大小不匹配: {}/{}", out.len(), entry.uncomp_size);
            }
            let crc = hasher.finalize();
            if entry.crc32 != 0 && crc != entry.crc32 {
                bail!("本地 {label} CRC32 不匹配: {crc:#x}/{:#x}", entry.crc32);
            }
            return Ok(out);
        }

        let mirror = self.current_github_mirror().await;
        let primary = if self.should_use_mirror(&mirror) {
            apply_mirror(&entry.zip_location, &mirror)
        } else {
            entry.zip_location.clone()
        };
        let direct = entry.zip_location.clone();
        let header_urls: Vec<String> = if primary != direct {
            vec![primary.clone(), direct.clone()]
        } else {
            vec![direct.clone()]
        };

        let hdr_end = entry.lh_offset + 30 + LFH_SLACK - 1;
        let mut hdr_bytes = None;
        let mut hdr_err = None;
        for url in &header_urls {
            let is_mirror = url == &primary && primary != direct;
            let fut = async {
                self.client
                    .get(url)
                    .header(USER_AGENT, "Sirius")
                    .header(ACCEPT_ENCODING, "identity")
                    .header(RANGE, format!("bytes={}-{hdr_end}", entry.lh_offset))
                    .send()
                    .await?
                    .error_for_status()?
                    .bytes()
                    .await
            };
            let res = if is_mirror {
                match tokio::time::timeout(Duration::from_secs(6), fut).await {
                    Ok(r) => r.map_err(anyhow::Error::from),
                    Err(_) => Err(anyhow::anyhow!("镜像请求超时 (>6s)")),
                }
            } else {
                fut.await.map_err(anyhow::Error::from)
            };
            match res {
                Ok(b) if b.len() >= 30 => {
                    hdr_bytes = Some(b);
                    break;
                }
                Ok(b) => {
                    if is_mirror {
                        self.mark_mirror_failed(&mirror);
                    }
                    hdr_err = Some(anyhow::anyhow!("LFH 长度不足: {}", b.len()));
                }
                Err(e) => {
                    if is_mirror {
                        self.mark_mirror_failed(&mirror);
                    }
                    hdr_err = Some(e);
                }
            }
        }
        let hdr_bytes = hdr_bytes
            .ok_or_else(|| hdr_err.unwrap_or_else(|| anyhow::anyhow!("读取 {label} LFH 失败")))?;
        let lfh = parse_local_header(&hdr_bytes)?;
        let exact_start = entry.lh_offset + lfh.data_offset_in_slice as u64;

        let comp_buf = if entry.comp_size == 0 {
            Vec::new()
        } else {
            const CHUNK_RANGE_BYTES: u64 = 1024 * 1024;
            let mut ranges = Vec::new();
            let mut off = 0u64;
            while off < entry.comp_size {
                let len = (entry.comp_size - off).min(CHUNK_RANGE_BYTES);
                ranges.push((ranges.len(), exact_start + off, len));
                off += len;
            }

            let effective_primary = if self.should_use_mirror(&mirror) {
                primary.clone()
            } else {
                direct.clone()
            };
            let attempts: Vec<String> = if effective_primary != direct {
                vec![effective_primary, direct, primary]
            } else {
                vec![direct.clone(), direct]
            };

            let chunk_count = ranges.len();
            let sem = Arc::new(Semaphore::new(4));
            let done_bytes = Arc::new(AtomicU64::new(0));
            let total_comp = entry.comp_size;
            self.telemetry.begin_stream(&label, "4路并发构建缓存");

            let mut handles = Vec::with_capacity(chunk_count);
            for (idx, start, len) in ranges {
                let sem = sem.clone();
                let client = self.client.clone();
                let attempts = attempts.clone();
                let done_bytes = done_bytes.clone();
                let telemetry = self.telemetry.clone();
                let logs = self.logs.clone();
                let label = label.clone();
                handles.push(tokio::spawn(async move {
                    let _permit = sem.acquire().await.map_err(|e| anyhow::anyhow!("{e}"))?;
                    let end = start + len - 1;
                    let range_hdr = format!("bytes={start}-{end}");
                    let mut last_err: Option<anyhow::Error> = None;
                    for (a_idx, url) in attempts.iter().enumerate() {
                        match client
                            .get(url)
                            .header(USER_AGENT, "Sirius")
                            .header(ACCEPT_ENCODING, "identity")
                            .header(RANGE, &range_hdr)
                            .send()
                            .await
                            .and_then(|r| r.error_for_status())
                        {
                            Ok(resp) => match resp.bytes().await {
                                Ok(b) if b.len() as u64 == len => {
                                    let done = done_bytes.fetch_add(len, Ordering::Relaxed) + len;
                                    telemetry.update_stream(&label, len, done, total_comp);
                                    return Ok::<(usize, Bytes), anyhow::Error>((idx, b));
                                }
                                Ok(b) => {
                                    last_err = Some(anyhow::anyhow!(
                                        "分片长度不完整: {}/{} B",
                                        b.len(),
                                        len
                                    ));
                                }
                                Err(e) => last_err = Some(e.into()),
                            },
                            Err(e) => last_err = Some(e.into()),
                        }
                        if a_idx + 1 < attempts.len() {
                            logs.warn(
                                "assets",
                                format!(
                                    "{label} 分片 #{idx} 第 {} 次失败，切换直连/重试",
                                    a_idx + 1
                                ),
                            );
                        }
                    }
                    Err(last_err.unwrap_or_else(|| anyhow::anyhow!("{label} 分片 #{idx} 失败")))
                }));
            }

            let mut slots: Vec<Option<Bytes>> = vec![None; chunk_count];
            let mut first_err: Option<anyhow::Error> = None;
            for h in handles {
                match h.await {
                    Ok(Ok((idx, bytes))) => slots[idx] = Some(bytes),
                    Ok(Err(e)) => {
                        if first_err.is_none() {
                            first_err = Some(e);
                        }
                    }
                    Err(e) => {
                        if first_err.is_none() {
                            first_err = Some(anyhow::anyhow!("分片任务异常: {e}"));
                        }
                    }
                }
            }
            self.telemetry.end_stream();
            if let Some(e) = first_err {
                return Err(e);
            }
            let mut merged = Vec::with_capacity(entry.comp_size as usize);
            for slot in slots {
                let b = slot.ok_or_else(|| anyhow::anyhow!("缺少分片数据"))?;
                merged.extend_from_slice(&b);
            }
            merged
        };

        let method = entry.method;
        let expected_size = entry.uncomp_size;
        let expected_crc = entry.crc32;
        let label_bg = label.clone();
        tokio::task::spawn_blocking(move || -> Result<Vec<u8>> {
            let out = match method {
                0 => comp_buf,
                8 => {
                    let mut dec = flate2::read::DeflateDecoder::new(&comp_buf[..]);
                    let mut buf = Vec::with_capacity(expected_size as usize);
                    dec.read_to_end(&mut buf)?;
                    buf
                }
                m => bail!("不支持的 ZIP 压缩方式: {m}"),
            };
            if expected_size > 0 && out.len() as u64 != expected_size {
                bail!(
                    "{label_bg} 解压大小不匹配: {}/{} B",
                    out.len(),
                    expected_size
                );
            }
            if expected_crc != 0 {
                let mut h = Crc32::new();
                h.update(&out);
                let actual = h.finalize();
                if actual != expected_crc {
                    bail!("{label_bg} CRC32 不匹配: {actual:#x}/{expected_crc:#x}");
                }
            }
            Ok(out)
        })
        .await?
    }

    /// Open a streaming decompressed stream for an indexed ZIP entry.
    pub async fn open_stream(&self, entry: &AssetZipEntryRecord) -> Result<(u64, ByteStream)> {
        let cache_key = Self::cache_key(entry);
        if let Some(hit_path) = self.cache.get_hit(&cache_key) {
            let f = tokio::fs::File::open(&hit_path).await?;
            let len = f.metadata().await?.len();
            self.telemetry
                .inc_cache_hit(&format!("{}/{}", entry.category, entry.rel_path), len);
            self.logs.info(
                "assets",
                format!("缓存命中 {}/{} ({} B)", entry.category, entry.rel_path, len),
            );
            let rs = ReaderStream::with_capacity(f, CHUNK_SIZE);
            return Ok((len, Box::pin(rs)));
        }

        let source_label = if entry.source_kind == "local" {
            "本地 ZIP"
        } else {
            "远程流解压"
        };
        let label = format!("{}/{}", entry.category, entry.rel_path);
        self.telemetry.begin_stream(&label, source_label);

        let raw_stream = if entry.source_kind == "local" {
            self.open_local_decompressed(entry).await?
        } else {
            self.open_remote_decompressed(entry).await?
        };

        let expected_size = entry.uncomp_size;
        let expected_crc = entry.crc32;
        let cache = self.cache.clone();
        let part_path = if cache.enabled() {
            Some(
                self.tmp_dir
                    .join(format!("{}_{}.part", uuid_like_id(), entry.crc32)),
            )
        } else {
            None
        };
        let logs = self.logs.clone();
        let telemetry = self.telemetry.clone();

        let wrapped = async_stream_tee(
            raw_stream,
            expected_size,
            expected_crc,
            cache,
            cache_key,
            part_path,
            label,
            logs,
            telemetry,
        );
        Ok((expected_size, wrapped))
    }

    async fn open_local_decompressed(&self, entry: &AssetZipEntryRecord) -> Result<ByteStream> {
        let mut file = tokio::fs::File::open(&entry.zip_location).await?;
        file.seek(SeekFrom::Start(entry.lh_offset)).await?;
        let mut hdr = [0u8; 30];
        file.read_exact(&mut hdr).await?;
        let lfh = parse_local_header(&hdr)?;
        let skip = (lfh.data_offset_in_slice - 30) as u64;
        if skip > 0 {
            file.seek(SeekFrom::Current(skip as i64)).await?;
        }
        let limited = file.take(entry.comp_size);
        let stream: ByteStream = match entry.method {
            0 => Box::pin(ReaderStream::with_capacity(limited, CHUNK_SIZE)),
            8 => {
                let dec = DeflateDecoder::new(BufReader::with_capacity(CHUNK_SIZE, limited));
                Box::pin(ReaderStream::with_capacity(dec, CHUNK_SIZE))
            }
            m => bail!("不支持的 ZIP 压缩方式: {m}"),
        };
        Ok(stream)
    }

    async fn open_remote_decompressed(&self, entry: &AssetZipEntryRecord) -> Result<ByteStream> {
        let mirror = self.config.read().await.github_mirror.clone();
        let primary = if self.should_use_mirror(&mirror) {
            apply_mirror(&entry.zip_location, &mirror)
        } else {
            entry.zip_location.clone()
        };
        if primary != entry.zip_location {
            match tokio::time::timeout(
                Duration::from_secs(6),
                self.open_remote_decompressed_url(entry, &primary),
            )
            .await
            {
                Ok(Ok(s)) => Ok(s),
                Ok(Err(e)) => {
                    self.mark_mirror_failed(&mirror);
                    self.logs.warn(
                        "assets",
                        format!(
                            "GitHub 镜像流式读取 {} 失败({e})，5分钟内改用直连 GitHub",
                            entry.rel_path
                        ),
                    );
                    self.open_remote_decompressed_url(entry, &entry.zip_location).await
                }
                Err(_) => {
                    self.mark_mirror_failed(&mirror);
                    self.logs.warn(
                        "assets",
                        format!(
                            "GitHub 镜像流式读取 {} 超时(>6s)，5分钟内改用直连 GitHub",
                            entry.rel_path
                        ),
                    );
                    self.open_remote_decompressed_url(entry, &entry.zip_location).await
                }
            }
        } else {
            self.open_remote_decompressed_url(entry, &entry.zip_location).await
        }
    }

    async fn open_remote_decompressed_url(
        &self,
        entry: &AssetZipEntryRecord,
        url: &str,
    ) -> Result<ByteStream> {
        // Fetch LFH + slack + compressed data in a single HTTP Range request!
        let range_end = entry.lh_offset + 30 + LFH_SLACK + entry.comp_size - 1;
        let resp = self
            .client
            .get(url)
            .header(USER_AGENT, "Sirius")
            .header(ACCEPT_ENCODING, "identity")
            .header(RANGE, format!("bytes={}-{}", entry.lh_offset, range_end))
            .send()
            .await?
            .error_for_status()?;

        let mut net_stream = resp
            .bytes_stream()
            .map(|res| res.map_err(|e| IoError::new(ErrorKind::Other, e)));

        let mut preface = Vec::with_capacity(512);
        while preface.len() < 30 {
            match net_stream.next().await {
                Some(Ok(chunk)) => preface.extend_from_slice(&chunk),
                Some(Err(e)) => return Err(e.into()),
                None => bail!("远程 Range 响应提前结束 (header)"),
            }
        }
        let lfh = parse_local_header(&preface)?;
        let data_offset = lfh.data_offset_in_slice;

        if data_offset > preface.len() {
            // Pull remaining header bytes if filename+extra exceeded the initial chunk
            while preface.len() < data_offset {
                match net_stream.next().await {
                    Some(Ok(chunk)) => preface.extend_from_slice(&chunk),
                    Some(Err(e)) => return Err(e.into()),
                    None => break,
                }
            }
        }

        if data_offset > (30 + LFH_SLACK as usize) {
            // Extra field exceeded LFH_SLACK -> issue exact Range for compressed payload
            let exact_start = entry.lh_offset + data_offset as u64;
            let exact_end = exact_start + entry.comp_size - 1;
            let resp2 = self
                .client
                .get(url)
                .header(USER_AGENT, "Sirius")
                .header(ACCEPT_ENCODING, "identity")
                .header(RANGE, format!("bytes={exact_start}-{exact_end}"))
                .send()
                .await?
                .error_for_status()?;
            let s2 = resp2
                .bytes_stream()
                .map(|res| res.map_err(|e| IoError::new(ErrorKind::Other, e)));
            let reader = StreamReader::new(s2).take(entry.comp_size);
            return build_decoder_stream(reader, entry.method);
        }

        let leftover = Bytes::copy_from_slice(&preface[data_offset..]);
        let combined = Box::pin(
            futures_util::stream::once(futures_util::future::ready(Ok::<Bytes, IoError>(leftover)))
                .chain(net_stream),
        );
        let reader = StreamReader::new(combined).take(entry.comp_size);
        build_decoder_stream(reader, entry.method)
    }
}

fn build_decoder_stream<R: tokio::io::AsyncRead + Unpin + Send + 'static>(
    reader: R,
    method: u16,
) -> Result<ByteStream> {
    match method {
        0 => Ok(Box::pin(ReaderStream::with_capacity(reader, CHUNK_SIZE))),
        8 => {
            let dec = DeflateDecoder::new(BufReader::with_capacity(CHUNK_SIZE, reader));
            Ok(Box::pin(ReaderStream::with_capacity(dec, CHUNK_SIZE)))
        }
        m => bail!("不支持的 ZIP 压缩方式: {m}"),
    }
}

#[allow(clippy::too_many_arguments)]
fn async_stream_tee(
    inner: ByteStream,
    expected_size: u64,
    expected_crc: u32,
    cache: AssetCache,
    cache_key: String,
    part_path: Option<PathBuf>,
    label: String,
    logs: LogBus,
    telemetry: LiveTelemetry,
) -> ByteStream {
    let stream = futures_util::stream::unfold(
        Some((inner, part_path, None::<tokio::fs::File>, Crc32::new(), 0u64, false)),
        move |state| {
            let cache = cache.clone();
            let cache_key = cache_key.clone();
            let label = label.clone();
            let logs = logs.clone();
            let telemetry = telemetry.clone();
            async move {
                let (mut inner, part_path, mut file_opt, mut hasher, mut total, mut errored) =
                    state?;

                match inner.next().await {
                    Some(Ok(chunk)) => {
                        if !chunk.is_empty() {
                            hasher.update(&chunk);
                            total += chunk.len() as u64;
                            telemetry.update_stream(&label, chunk.len() as u64, total, expected_size);
                            if let Some(ref p) = part_path {
                                if file_opt.is_none() && !errored {
                                    match tokio::fs::File::create(p).await {
                                        Ok(f) => file_opt = Some(f),
                                        Err(_) => errored = true,
                                    }
                                }
                                if let Some(ref mut f) = file_opt {
                                    if f.write_all(&chunk).await.is_err() {
                                        errored = true;
                                    }
                                }
                            }
                        }
                        Some((
                            Ok(chunk),
                            Some((inner, part_path, file_opt, hasher, total, errored)),
                        ))
                    }
                    Some(Err(e)) => {
                        telemetry.end_stream();
                        drop(file_opt);
                        if let Some(ref p) = part_path {
                            let _ = tokio::fs::remove_file(p).await;
                        }
                        logs.error("assets", format!("流式解压 {label} 出错: {e}"));
                        Some((Err(e), None))
                    }
                    None => {
                        telemetry.end_stream();
                        let actual_crc = hasher.finalize();
                        let crc_ok = expected_crc == 0 || actual_crc == expected_crc;
                        let size_ok = total == expected_size;
                        if let Some(mut f) = file_opt {
                            let _ = f.flush().await;
                        }
                        if let Some(ref p) = part_path {
                            if !errored && crc_ok && size_ok {
                                let p_clone = p.clone();
                                let c_clone = cache.clone();
                                let k_clone = cache_key.clone();
                                let _ = tokio::task::spawn_blocking(move || {
                                    let _ = c_clone.commit_part(&k_clone, &p_clone);
                                })
                                .await;
                            } else {
                                let _ = tokio::fs::remove_file(p).await;
                            }
                        }
                        if !crc_ok || !size_ok {
                            logs.warn(
                                "assets",
                                format!(
                                    "校验警告 {label}: size {total}/{expected_size}, crc {actual_crc:#x}/{expected_crc:#x}"
                                ),
                            );
                        } else {
                            logs.info(
                                "assets",
                                format!("流解压完成 {label} ({total} B)"),
                            );
                        }
                        None
                    }
                }
            }
        },
    );
    Box::pin(stream)
}

fn uuid_like_id() -> u64 {
    rand::random::<u64>()
}
