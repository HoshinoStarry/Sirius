use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct TelemetrySnapshot {
    pub active_streams: u64,
    pub current_asset: String,
    pub current_asset_progress: f64,
    pub current_source_kind: String,
    pub bytes_per_sec: u64,
    pub total_streamed_bytes: u64,
    pub cache_hits: u64,
    pub api_requests: u64,
    pub dns_intercepted: u64,
    pub lan_dns_running: bool,
    pub lan_ip: String,
    pub lan_dns_port: u16,
}

#[derive(Clone)]
pub struct LiveTelemetry {
    active_streams: Arc<AtomicU64>,
    total_streamed_bytes: Arc<AtomicU64>,
    cache_hits: Arc<AtomicU64>,
    api_requests: Arc<AtomicU64>,
    dns_intercepted: Arc<AtomicU64>,
    inner: Arc<Mutex<InnerState>>,
}

struct InnerState {
    current_asset: String,
    current_asset_progress: f64,
    current_source_kind: String,
    lan_dns_running: bool,
    lan_ip: String,
    lan_dns_port: u16,
    last_bytes: u64,
    last_sample: Instant,
    bytes_per_sec: u64,
}

impl Default for LiveTelemetry {
    fn default() -> Self {
        Self::new()
    }
}

impl LiveTelemetry {
    pub fn new() -> Self {
        Self {
            active_streams: Arc::new(AtomicU64::new(0)),
            total_streamed_bytes: Arc::new(AtomicU64::new(0)),
            cache_hits: Arc::new(AtomicU64::new(0)),
            api_requests: Arc::new(AtomicU64::new(0)),
            dns_intercepted: Arc::new(AtomicU64::new(0)),
            inner: Arc::new(Mutex::new(InnerState {
                current_asset: String::new(),
                current_asset_progress: 0.0,
                current_source_kind: String::new(),
                lan_dns_running: false,
                lan_ip: String::new(),
                lan_dns_port: 0,
                last_bytes: 0,
                last_sample: Instant::now(),
                bytes_per_sec: 0,
            })),
        }
    }

    pub fn inc_api(&self) {
        self.api_requests.fetch_add(1, Ordering::Relaxed);
    }

    pub fn inc_dns(&self) {
        self.dns_intercepted.fetch_add(1, Ordering::Relaxed);
    }

    pub fn inc_cache_hit(&self, asset: &str, bytes: u64) {
        self.cache_hits.fetch_add(1, Ordering::Relaxed);
        self.total_streamed_bytes.fetch_add(bytes, Ordering::Relaxed);
        let mut g = self.inner.lock().unwrap();
        g.current_asset = asset.to_string();
        g.current_asset_progress = 1.0;
        g.current_source_kind = "缓存命中".to_string();
    }

    pub fn begin_stream(&self, asset: &str, source_kind: &str) {
        self.active_streams.fetch_add(1, Ordering::Relaxed);
        let mut g = self.inner.lock().unwrap();
        g.current_asset = asset.to_string();
        g.current_asset_progress = 0.0;
        g.current_source_kind = source_kind.to_string();
    }

    pub fn update_stream(&self, asset: &str, chunk_len: u64, done: u64, expected: u64) {
        self.total_streamed_bytes
            .fetch_add(chunk_len, Ordering::Relaxed);
        let prog = if expected > 0 {
            (done as f64 / expected as f64).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let mut g = self.inner.lock().unwrap();
        g.current_asset = asset.to_string();
        g.current_asset_progress = prog;
    }

    pub fn end_stream(&self) {
        let _ = self
            .active_streams
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |v| {
                Some(v.saturating_sub(1))
            });
    }

    pub fn set_lan_dns(&self, running: bool, ip: &str, port: u16) {
        let mut g = self.inner.lock().unwrap();
        g.lan_dns_running = running;
        g.lan_ip = ip.to_string();
        g.lan_dns_port = port;
    }

    pub fn snapshot(&self) -> TelemetrySnapshot {
        let total = self.total_streamed_bytes.load(Ordering::Relaxed);
        let mut g = self.inner.lock().unwrap();
        let elapsed = g.last_sample.elapsed();
        if elapsed >= Duration::from_millis(500) {
            let delta = total.saturating_sub(g.last_bytes);
            g.bytes_per_sec = ((delta as f64) / elapsed.as_secs_f64()) as u64;
            g.last_bytes = total;
            g.last_sample = Instant::now();
        }
        TelemetrySnapshot {
            active_streams: self.active_streams.load(Ordering::Relaxed),
            current_asset: g.current_asset.clone(),
            current_asset_progress: g.current_asset_progress,
            current_source_kind: g.current_source_kind.clone(),
            bytes_per_sec: g.bytes_per_sec,
            total_streamed_bytes: total,
            cache_hits: self.cache_hits.load(Ordering::Relaxed),
            api_requests: self.api_requests.load(Ordering::Relaxed),
            dns_intercepted: self.dns_intercepted.load(Ordering::Relaxed),
            lan_dns_running: g.lan_dns_running,
            lan_ip: g.lan_ip.clone(),
            lan_dns_port: g.lan_dns_port,
        }
    }
}
