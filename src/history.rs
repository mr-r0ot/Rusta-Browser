use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct HistoryEntry {
    pub url: String,
    pub title: String,
    pub visits: u32,
    pub last_used: u64,
}

#[derive(Serialize, Deserialize, Default)]
struct StoredHistory {
    entries: Vec<HistoryEntry>,
}

pub struct History {
    entries: Vec<HistoryEntry>,
    dirty: bool,
}

fn history_path() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    base.join("RustaBrowser").join("history.json")
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn normalize(url: &str) -> Option<String> {
    let mut u = url::Url::parse(url).ok()?;
    if u.scheme() != "http" && u.scheme() != "https" {
        return None;
    }
    u.set_fragment(None);
    Some(u.to_string())
}

impl History {
    pub fn empty() -> Self { Self { entries: Vec::new(), dirty: false } }

    pub fn load() -> Self {
        let entries = fs::read(history_path())
            .ok()
            .and_then(|b| serde_json::from_slice::<StoredHistory>(&b).ok())
            .map(|s| s.entries)
            .unwrap_or_default();
        Self { entries, dirty: false }
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.dirty = true;
        self.save();
        let _ = fs::remove_file(history_path());
    }

    pub fn record(&mut self, url: &str, title: &str) {
        let Some(url) = normalize(url) else { return };
        if title.trim().is_empty() && url == "about:blank" {
            return;
        }
        let title = title.trim().chars().take(200).collect::<String>();
        if let Some(e) = self.entries.iter_mut().find(|e| e.url == url) {
            e.visits = e.visits.saturating_add(1);
            e.last_used = now();
            if !title.is_empty() {
                e.title = title;
            }
        } else {
            self.entries.push(HistoryEntry { url, title, visits: 1, last_used: now() });
        }
        self.entries.sort_by(|a, b| b.last_used.cmp(&a.last_used));
        self.entries.truncate(500);
        self.dirty = true;
        self.save();
    }

    fn save(&mut self) {
        if !self.dirty {
            return;
        }
        self.dirty = false;
        let path = history_path();
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(bytes) = serde_json::to_vec(&StoredHistory { entries: self.entries.clone() }) {
            let tmp = path.with_extension("json.tmp");
            if fs::write(&tmp, &bytes).is_ok() {
                let _ = fs::remove_file(&path);
                let _ = fs::rename(&tmp, &path);
            }
        }
    }

    /// Up to `limit` learned destinations for the current address-bar prefix. Ordering favors
    /// host/title prefix matches and then visits/recency, but the best match always stays first.
    pub fn suggest(&self, query: &str, limit: usize) -> Vec<HistoryEntry> {
        let q = query.trim().to_lowercase();
        if q.is_empty() || limit == 0 {
            return Vec::new();
        }
        let mut scored: Vec<(i64, &HistoryEntry)> = Vec::new();
        for e in &self.entries {
            let host = url::Url::parse(&e.url)
                .ok()
                .and_then(|u| u.host_str().map(|h| h.trim_start_matches("www.").to_lowercase()))
                .unwrap_or_default();
            let title = e.title.to_lowercase();
            let url = e.url.to_lowercase();
            let mut score = 0i64;
            if !host.is_empty() && host.starts_with(&q) {
                score += 1000;
            }
            if title.starts_with(&q) {
                score += 800;
            }
            if title.contains(&q) {
                score += 400;
            }
            if host.contains(&q) {
                score += 300;
            }
            if url.contains(&q) {
                score += 100;
            }
            if score == 0 {
                continue;
            }
            score += (e.visits.min(50) as i64) * 5;
            // Favor recent entries lightly without letting old habits dominate prefix matches.
            let age_hours = now().saturating_sub(e.last_used) / 3600;
            score -= age_hours.min(2000) as i64 / 20;
            scored.push((score, e));
        }
        scored.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.last_used.cmp(&a.1.last_used)));
        scored.into_iter().take(limit).map(|(_, e)| e.clone()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suggests_learned_youtube_for_you() {
        let mut h = History { entries: Vec::new(), dirty: false };
        h.entries.push(HistoryEntry { url: "https://www.youtube.com/".into(), title: "YouTube".into(), visits: 5, last_used: 100 });
        let s = h.suggest("you", 3);
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].url, "https://www.youtube.com/");
        assert!(h.suggest("zzz", 3).is_empty());
    }
}
