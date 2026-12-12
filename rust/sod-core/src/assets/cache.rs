use crate::db::Db;
use anyhow::Result;
use chrono::Utc;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

#[derive(Clone)]
pub struct AssetCache {
    dir: PathBuf,
    db: Db,
    max_bytes: u64,
}

impl AssetCache {
    pub fn new(dir: impl AsRef<Path>, db: Db, max_mb: u64) -> Self {
        let dir = dir.as_ref().to_path_buf();
        let _ = std::fs::create_dir_all(&dir);
        Self {
            dir,
            db,
            max_bytes: max_mb.saturating_mul(1024 * 1024),
        }
    }

    pub fn enabled(&self) -> bool {
        self.max_bytes > 0
    }

    pub fn key_path(&self, cache_key: &str) -> PathBuf {
        let mut h = Sha256::new();
        h.update(cache_key.as_bytes());
        let digest = hex::encode(h.finalize());
        self.dir.join(&digest[..2]).join(format!("{digest}.bin"))
    }

    pub fn get_hit(&self, cache_key: &str) -> Option<PathBuf> {
        if !self.enabled() {
            return None;
        }
        let path = self.key_path(cache_key);
        if path.is_file() {
            if let Ok(meta) = std::fs::metadata(&path) {
                let _ = self.db.touch_cache_entry(
                    cache_key,
                    &path.to_string_lossy(),
                    meta.len(),
                    Utc::now().timestamp(),
                );
                return Some(path);
            }
        }
        None
    }

    pub fn commit_part(&self, cache_key: &str, part_path: &Path) -> Result<PathBuf> {
        if !self.enabled() {
            let _ = std::fs::remove_file(part_path);
            return Ok(self.key_path(cache_key));
        }
        let final_path = self.key_path(cache_key);
        if let Some(parent) = final_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::rename(part_path, &final_path)?;
        let sz = std::fs::metadata(&final_path)?.len();
        self.db.touch_cache_entry(
            cache_key,
            &final_path.to_string_lossy(),
            sz,
            Utc::now().timestamp(),
        )?;
        let evicted = self.db.evict_lru_until(self.max_bytes)?;
        for p in evicted {
            let _ = std::fs::remove_file(p);
        }
        Ok(final_path)
    }

    pub fn total_bytes(&self) -> u64 {
        self.db.total_cache_bytes().unwrap_or(0)
    }

    pub fn clear(&self) -> Result<()> {
        let paths = self.db.clear_cache_table()?;
        for p in paths {
            let _ = std::fs::remove_file(p);
        }
        if self.dir.exists() {
            let _ = std::fs::remove_dir_all(&self.dir);
            let _ = std::fs::create_dir_all(&self.dir);
        }
        Ok(())
    }
}
