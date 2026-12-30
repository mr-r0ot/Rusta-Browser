use crate::model::StoredDownload;
use std::fs;
use std::path::PathBuf;
use windows::core::PCWSTR;
use windows::Win32::Storage::FileSystem::{MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH};

fn journal_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("RustaBrowser").join("downloads")
}

fn marker() -> PathBuf {
    journal_dir().join(".journal_v1")
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn atomic_write(path: &PathBuf, bytes: &[u8]) -> bool {
    let Some(parent) = path.parent() else { return false };
    if fs::create_dir_all(parent).is_err() {
        return false;
    }
    let tmp = path.with_extension("json.tmp");
    if fs::write(&tmp, bytes).is_err() {
        return false;
    }
    if let Ok(f) = fs::OpenOptions::new().write(true).open(&tmp) {
        let _ = f.sync_all();
    }
    let src = wide(&tmp.to_string_lossy());
    let dst = wide(&path.to_string_lossy());
    let ok = unsafe {
        MoveFileExW(
            PCWSTR(src.as_ptr()),
            PCWSTR(dst.as_ptr()),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    }
    .is_ok();
    if !ok {
        let _ = fs::remove_file(&tmp);
    }
    ok
}

fn row_path(id: u64) -> PathBuf {
    journal_dir().join(format!("{id}.json"))
}

fn valid_row(row: &StoredDownload) -> bool {
    row.id > 0 && !row.path.is_empty() && row.state != "canceled"
}

fn load_all() -> Vec<StoredDownload> {
    let mut rows = Vec::new();
    let Ok(rd) = fs::read_dir(journal_dir()) else {
        return rows;
    };
    for ent in rd.flatten() {
        let p = ent.path();
        if p.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        if let Ok(bytes) = fs::read(&p) {
            match serde_json::from_slice::<StoredDownload>(&bytes) {
                Ok(row) if valid_row(&row) => rows.push(row),
                _ => {
                    let bak = p.with_extension("json.bak");
                    if let Ok(bytes) = fs::read(&bak) {
                        if let Ok(row) = serde_json::from_slice::<StoredDownload>(&bytes) {
                            if valid_row(&row) {
                                rows.push(row);
                            }
                        }
                    }
                }
            }
        }
    }
    rows.sort_by_key(|r| r.id);
    dedupe_ids(&mut rows);
    rows
}

fn dedupe_ids(rows: &mut Vec<StoredDownload>) {
    let mut seen = std::collections::HashSet::new();
    let max_id = rows.iter().map(|r| r.id).max().unwrap_or(0);
    let mut next = max_id.saturating_add(1);
    for r in rows.iter_mut() {
        if !seen.insert(r.id) {
            r.id = next;
            next += 1;
            seen.insert(r.id);
        }
    }
}

/// First run after upgrading from state.json-only metadata migrates rows into the durable
/// journal. Afterwards the journal is the single source of truth, so deleted/cancelled rows
/// can never resurrect from an older state.json snapshot.
pub fn load_or_migrate(legacy: &[StoredDownload]) -> Vec<StoredDownload> {
    if marker().exists() {
        return load_all();
    }
    let mut rows: Vec<StoredDownload> = legacy
        .iter()
        .filter(|r| valid_row(r))
        .cloned()
        .collect();
    rows.sort_by_key(|r| r.id);
    dedupe_ids(&mut rows);
    let _ = fs::create_dir_all(journal_dir());
    for row in &rows {
        save(row);
    }
    let _ = atomic_write(&marker(), b"1");
    rows
}

pub fn save(row: &StoredDownload) -> bool {
    if !valid_row(row) {
        return false;
    }
    let Ok(bytes) = serde_json::to_vec_pretty(row) else {
        return false;
    };
    let path = row_path(row.id);
    let _ = fs::write(path.with_extension("json.bak"), &bytes);
    atomic_write(&path, &bytes)
}

pub fn remove(id: u64) -> bool {
    let path = row_path(id);
    let _ = fs::remove_file(path.with_extension("json"));
    let _ = fs::remove_file(path.with_extension("json.bak"));
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: u64, state: &str) -> StoredDownload {
        StoredDownload {
            id,
            url: "https://example.com/file.bin".into(),
            path: format!("C:/tmp/file{id}.bin"),
            temp_path: String::new(),
            file_name: format!("file{id}.bin"),
            total: 0,
            state: state.into(),
            cookie_blob: None,
            created_at: 0,
            managed: true,
            source_kind: String::new(),
            page_url: String::new(),
            referer: String::new(),
            user_agent: String::new(),
            error: String::new(),
            completed_at: 0,
            retry_count: 0,
        }
    }

    #[test]
    fn valid_and_invalid_rows() {
        assert!(valid_row(&row(1, "active")));
        assert!(!valid_row(&row(0, "active")));
        assert!(!valid_row(&row(2, "canceled")));
    }

    #[test]
    fn dedupe_ids_reassigns_duplicates() {
        let mut rows = vec![row(1, "done"), row(1, "done"), row(5, "paused")];
        dedupe_ids(&mut rows);
        let mut ids: Vec<u64> = rows.iter().map(|r| r.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), 3);
    }
}
