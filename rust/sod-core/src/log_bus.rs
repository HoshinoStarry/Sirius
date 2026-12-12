use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LogEntry {
    pub id: u64,
    pub timestamp: String,
    pub level: String,
    pub category: String,
    pub message: String,
}

#[derive(Clone, Default)]
pub struct LogBus {
    inner: Arc<Mutex<LogInner>>,
}

#[derive(Default)]
struct LogInner {
    next_id: u64,
    entries: VecDeque<LogEntry>,
}

const MAX_LOGS: usize = 500;

impl LogBus {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&self, level: &str, category: &str, message: impl Into<String>) {
        let msg = message.into();
        tracing::info!("[{category}] {msg}");
        let mut guard = self.inner.lock().unwrap();
        guard.next_id += 1;
        let id = guard.next_id;
        if guard.entries.len() >= MAX_LOGS {
            guard.entries.pop_front();
        }
        guard.entries.push_back(LogEntry {
            id,
            timestamp: Utc::now().format("%H:%M:%S%.3f").to_string(),
            level: level.to_string(),
            category: category.to_string(),
            message: msg,
        });
    }

    pub fn info(&self, category: &str, message: impl Into<String>) {
        self.push("INFO", category, message);
    }

    pub fn warn(&self, category: &str, message: impl Into<String>) {
        self.push("WARN", category, message);
    }

    pub fn error(&self, category: &str, message: impl Into<String>) {
        self.push("ERROR", category, message);
    }

    pub fn list(&self, category: Option<&str>, since_id: u64) -> Vec<LogEntry> {
        let guard = self.inner.lock().unwrap();
        guard
            .entries
            .iter()
            .filter(|e| e.id > since_id)
            .filter(|e| category.map(|c| c == "all" || e.category == c).unwrap_or(true))
            .cloned()
            .collect()
    }

    pub fn clear(&self) {
        let mut guard = self.inner.lock().unwrap();
        guard.entries.clear();
    }
}
