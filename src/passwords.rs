use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
struct StoredEntry {
    origin: String,
    username: String,
    blob: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct EntrySummary {
    pub origin: String,
    pub username: String,
}

fn vault_path() -> PathBuf {
    if let Some(p) = std::env::var_os("RUSTA_VAULT_PATH") {
        return PathBuf::from(p);
    }
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("RustaBrowser").join("passwords.json")
}

fn load_entries() -> Vec<StoredEntry> {
    fs::read(vault_path())
        .ok()
        .and_then(|b| serde_json::from_slice::<Vec<StoredEntry>>(&b).ok())
        .unwrap_or_default()
}

fn store_entries(entries: &[StoredEntry]) -> bool {
    let path = vault_path();
    let Some(parent) = path.parent() else { return false };
    if fs::create_dir_all(parent).is_err() {
        return false;
    }
    let Ok(bytes) = serde_json::to_vec_pretty(entries) else { return false };
    let tmp = path.with_extension("json.tmp");
    if fs::write(&tmp, &bytes).is_err() {
        return false;
    }
    if let Ok(f) = fs::OpenOptions::new().write(true).open(&tmp) {
        let _ = f.sync_all();
    }
    let bak = path.with_extension("json.bak");
    let _ = fs::copy(&path, &bak);
    let _ = fs::remove_file(&path);
    fs::rename(&tmp, &path).is_ok()
}

pub fn normalize_origin(origin: &str) -> Option<String> {
    let u = url::Url::parse(origin).ok()?;
    if u.scheme() != "http" && u.scheme() != "https" {
        return None;
    }
    let host = u.host_str()?;
    Some(match u.port() {
        Some(p) => format!("{}://{}:{p}", u.scheme(), host),
        None => format!("{}://{}", u.scheme(), host),
    })
}

pub fn summaries_for(origin: &str) -> Vec<EntrySummary> {
    let Some(origin) = normalize_origin(origin) else { return Vec::new() };
    load_entries()
        .into_iter()
        .filter(|e| e.origin == origin)
        .map(|e| EntrySummary { origin: e.origin, username: e.username })
        .collect()
}

/// Store or update an entry. Returns true if a new entry was added (or changed).
pub fn save(origin: &str, username: &str, password: &str) -> bool {
    let Some(origin) = normalize_origin(origin) else { return false };
    if password.is_empty() {
        return false;
    }
    let username = username.trim().chars().take(200).collect::<String>();
    let Some(blob) = crate::model::dpapi_protect(password.as_bytes()) else { return false };
    let mut entries = load_entries();
    if let Some(e) = entries.iter_mut().find(|e| e.origin == origin && e.username == username) {
        // Only rewrite if the password actually changed.
        let same = crate::model::dpapi_unprotect(&e.blob)
            .map(|p| p == password.as_bytes())
            .unwrap_or(false);
        if same {
            return false;
        }
        e.blob = blob;
    } else {
        entries.push(StoredEntry { origin, username, blob });
    }
    store_entries(&entries)
}

/// Look up credentials for an exact origin (never a different scheme/host/port).
pub fn find(origin: &str, username: Option<&str>) -> Option<(String, String)> {
    let origin = normalize_origin(origin)?;
    let entries = load_entries();
    let entry = match username {
        Some(u) if !u.is_empty() => entries.iter().find(|e| e.origin == origin && e.username == u),
        _ => entries.iter().find(|e| e.origin == origin),
    }?;
    let pw = crate::model::dpapi_unprotect(&entry.blob)?;
    Some((entry.username.clone(), String::from_utf8(pw).ok()?))
}

pub fn delete(origin: &str, username: &str) -> bool {
    let Some(origin) = normalize_origin(origin) else { return false };
    let mut entries = load_entries();
    let before = entries.len();
    entries.retain(|e| !(e.origin == origin && e.username == username));
    if entries.len() == before {
        return false;
    }
    store_entries(&entries)
}

pub fn delete_all() -> bool {
    store_entries(&[])
}

pub fn delete_all_for(origin: &str) -> bool {
    let Some(origin) = normalize_origin(origin) else { return false };
    let mut entries = load_entries();
    entries.retain(|e| e.origin != origin);
    store_entries(&entries)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn origin_normalization_is_strict() {
        assert_eq!(normalize_origin("https://example.com/login?x=1"), Some("https://example.com".into()));
        assert_eq!(normalize_origin("https://example.com:443").unwrap(), "https://example.com");
        assert!(normalize_origin("javascript:alert(1)").is_none());
        assert_ne!(normalize_origin("http://example.com"), normalize_origin("https://example.com"));
    }
}

#[cfg(test)]
mod security_tests {
    use super::*;

    #[test]
    fn vault_roundtrip_and_encryption() {
        let path = std::env::temp_dir().join("rusta-test-vault.json");
        let _ = fs::remove_file(&path);
        std::env::set_var("RUSTA_VAULT_PATH", &path);
        assert!(save("https://example.com", "alice", "s3cret-pass"));
        let raw = fs::read(&path).unwrap_or_default();
        assert!(!raw.is_empty());
        assert!(!String::from_utf8_lossy(&raw).contains("s3cret-pass"));
        let got = find("https://example.com", Some("alice")).unwrap();
        assert_eq!(got, ("alice".into(), "s3cret-pass".into()));
        assert!(find("https://evil.example", Some("alice")).is_none());
        assert!(delete_all());
        assert!(find("https://example.com", Some("alice")).is_none());
        let _ = fs::remove_file(&path);
        std::env::remove_var("RUSTA_VAULT_PATH");
    }
}
