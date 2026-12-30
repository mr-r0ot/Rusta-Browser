use serde::{Deserialize, Serialize};
use std::time::{SystemTime, UNIX_EPOCH};
use url::Url;
use windows::core::PWSTR;
use windows::Win32::Foundation::{LocalFree, HLOCAL};
use windows::Win32::Security::Cryptography::{
    CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
};

pub const APP_NAME: &str = "Rusta";
pub const VERSION: u32 = 1;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Settings {
    #[serde(default = "default_engine")]
    pub search_engine: String,
    #[serde(default)]
    pub custom_search: String,
    #[serde(default = "default_new_tab")]
    pub new_tab_mode: String,
    #[serde(default)]
    pub homepage: String,
    #[serde(default = "default_adblock")]
    pub adblock: bool,
    #[serde(default = "default_true")]
    pub save_passwords: bool,
    #[serde(default = "default_true")]
    pub history_enabled: bool,
    #[serde(default = "default_translate_lang")]
    pub translate_lang: String,
}

fn default_true() -> bool {
    true
}
fn default_translate_lang() -> String {
    "fa".into()
}

fn default_adblock() -> bool {
    true
}

fn default_engine() -> String {
    "google".into()
}
fn default_new_tab() -> String {
    "start".into()
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            search_engine: default_engine(),
            custom_search: String::new(),
            new_tab_mode: default_new_tab(),
            homepage: String::new(),
            adblock: true,
            save_passwords: true,
            history_enabled: true,
            translate_lang: "fa".into(),
        }
    }
}

impl Settings {
    pub fn engine_name(&self) -> &'static str {
        match self.search_engine.as_str() {
            "bing" => "Bing",
            "ddg" => "DuckDuckGo",
            "custom" => "the web",
            _ => "Google",
        }
    }

    pub fn search_template(&self) -> &str {
        match self.search_engine.as_str() {
            "bing" => "https://www.bing.com/search?q=%s",
            "ddg" => "https://duckduckgo.com/?q=%s",
            "custom" if validate_search_template(&self.custom_search).is_ok() => {
                self.custom_search.as_str()
            }
            _ => "https://www.google.com/search?q=%s",
        }
    }

    pub fn custom_homepage(&self) -> Option<String> {
        if self.new_tab_mode == "custom" {
            validate_homepage(&self.homepage).ok()
        } else {
            None
        }
    }
}

pub fn validate_search_template(raw: &str) -> Result<String, String> {
    let t = raw.trim();
    if t.is_empty() {
        return Err("Enter a search URL containing %s".into());
    }
    let lower = t.to_ascii_lowercase();
    if !(lower.starts_with("https://") || lower.starts_with("http://")) {
        return Err("Search URL must start with https:// or http://".into());
    }
    if !t.contains("%s") {
        return Err("Search URL must contain %s where the query goes".into());
    }
    if Url::parse(&t.replace("%s", "test")).is_err() {
        return Err("That does not look like a valid URL".into());
    }
    Ok(t.to_string())
}

pub fn validate_homepage(raw: &str) -> Result<String, String> {
    let t = raw.trim();
    if t.is_empty() {
        return Err("Enter a homepage URL".into());
    }
    let u = Url::parse(t).map_err(|_| "Enter a full URL starting with https://".to_string())?;
    if u.scheme() != "http" && u.scheme() != "https" {
        return Err("Homepage must use http:// or https://".into());
    }
    if u.host_str().is_none() {
        return Err("Homepage needs a host name".into());
    }
    Ok(u.to_string())
}

pub fn percent_encode_query(q: &str) -> String {
    url::form_urlencoded::byte_serialize(q.as_bytes()).collect()
}

pub fn build_search_url(query: &str, settings: &Settings) -> String {
    let encoded = percent_encode_query(query.trim());
    settings.search_template().replace("%s", &encoded)
}

pub fn looks_like_scheme(input: &str) -> bool {
    let bytes = input.as_bytes();
    if bytes.is_empty() || !bytes[0].is_ascii_alphabetic() {
        return false;
    }
    let mut i = 1;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b':' {
            let rest = &input[i + 1..];
            // "localhost:3000" / "example.com:8080" are host:port, not schemes.
            let port_like = !rest.is_empty()
                && rest
                    .chars()
                    .take_while(|c| c.is_ascii_digit())
                    .count()
                    > 0
                && rest
                    .split('/')
                    .next()
                    .map(|p| p.chars().all(|c| c.is_ascii_digit()))
                    .unwrap_or(false);
            return !port_like;
        }
        if !(b.is_ascii_alphanumeric() || b == b'+' || b == b'-' || b == b'.') {
            return false;
        }
        i += 1;
    }
    false
}

/// Resolve omnibox / search-box text into a navigation target.
/// Returns None only for empty input.
pub fn resolve_input(raw: &str, settings: &Settings) -> Option<String> {
    let input: String = raw
        .chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .trim()
        .to_string();
    if input.is_empty() {
        return None;
    }

    let lower = input.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        if let Ok(u) = Url::parse(&input) {
            if u.host_str().is_some() {
                return Some(u.to_string());
            }
        }
        return Some(build_search_url(&input, settings));
    }
    if lower.starts_with("file://") || lower.starts_with("about:") || lower.starts_with("data:") {
        return Some(input);
    }
    if looks_like_scheme(&input) {
        // External protocol (mailto:, tel:, ...) or unknown scheme: pass through for the
        // engine's external-protocol confirmation path.
        if lower.starts_with("javascript:") || lower.starts_with("vbscript:") {
            return Some(build_search_url(&input, settings));
        }
        return Some(input);
    }

    let has_space = input.chars().any(|c| c.is_whitespace());
    if !has_space {
        let host_part = input.split('/').next().unwrap_or("");
        let host_no_port = host_part.split(':').next().unwrap_or("");
        let is_local = host_no_port.eq_ignore_ascii_case("localhost")
            || host_no_port == "127.0.0.1"
            || host_no_port == "[::1]"
            || host_no_port == "::1";
        let is_ip = host_no_port.parse::<std::net::Ipv4Addr>().is_ok();
        let hostish = is_local
            || is_ip
            || host_part.starts_with('[')
            || (host_no_port.contains('.') && !host_no_port.starts_with('.') && !host_no_port.ends_with('.'));
        if hostish {
            let scheme = if is_local { "http://" } else { "https://" };
            let candidate = format!("{scheme}{input}");
            if let Ok(u) = Url::parse(&candidate) {
                if u.host_str().is_some() {
                    return Some(u.to_string());
                }
            }
        }
    }

    Some(build_search_url(&input, settings))
}

pub fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[derive(Serialize, Deserialize, Clone, Default, Debug)]
pub struct WindowSnapshot {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub maximized: bool,
    pub active_tab: u64,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct StoredTab {
    pub id: u64,
    #[serde(default = "default_kind")]
    pub kind: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub sx: f64,
    #[serde(default)]
    pub sy: f64,
    #[serde(default)]
    pub form_blob: Option<String>,
    #[serde(default)]
    pub pinned: bool,
}

fn default_kind() -> String {
    "start".into()
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct StoredDownload {
    pub id: u64,
    pub url: String,
    pub path: String,
    pub temp_path: String,
    pub file_name: String,
    #[serde(default)]
    pub total: u64,
    #[serde(default = "default_dl_state")]
    pub state: String,
    #[serde(default)]
    pub cookie_blob: Option<String>,
    #[serde(default)]
    pub created_at: u64,
    #[serde(default = "default_managed")]
    pub managed: bool,
    #[serde(default)]
    pub source_kind: String,
    #[serde(default)]
    pub page_url: String,
    #[serde(default)]
    pub referer: String,
    #[serde(default)]
    pub user_agent: String,
    #[serde(default)]
    pub error: String,
    #[serde(default)]
    pub completed_at: u64,
    #[serde(default)]
    pub retry_count: u32,
}

fn default_dl_state() -> String {
    "active".into()
}
fn default_managed() -> bool {
    true
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct PersistedState {
    pub version: u32,
    pub settings: Settings,
    pub window: WindowSnapshot,
    pub tabs: Vec<StoredTab>,
    #[serde(default)]
    pub cookie_blob: Option<String>,
    #[serde(default)]
    pub downloads: Vec<StoredDownload>,
}

impl Default for PersistedState {
    fn default() -> Self {
        Self {
            version: VERSION,
            settings: Settings::default(),
            window: WindowSnapshot {
                x: 120,
                y: 80,
                w: 1240,
                h: 820,
                maximized: false,
                active_tab: 0,
            },
            tabs: Vec::new(),
            cookie_blob: None,
            downloads: Vec::new(),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct FormField {
    #[serde(default)]
    pub k: String,
    #[serde(default)]
    pub t: String,
    #[serde(default)]
    pub v: FieldValue,
    #[serde(default)]
    pub c: bool,
    #[serde(default)]
    pub m: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(untagged)]
pub enum FieldValue {
    Str(String),
    List(Vec<String>),
}

impl Default for FieldValue {
    fn default() -> Self {
        Self::Str(String::new())
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct FormState {
    #[serde(default)]
    pub sx: f64,
    #[serde(default)]
    pub sy: f64,
    #[serde(default)]
    pub fields: Vec<FormField>,
    #[serde(default)]
    pub protected: bool,
}

pub fn hex_encode(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2 + 6);
    s.push_str("dpapi:");
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut s, "{b:02x}");
    }
    s
}

pub fn hex_decode(s: &str) -> Option<Vec<u8>> {
    let body = s.strip_prefix("dpapi:")?;
    if body.len() % 2 != 0 {
        return None;
    }
    let mut out = Vec::with_capacity(body.len() / 2);
    let bytes = body.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let hi = (bytes[i] as char).to_digit(16)?;
        let lo = (bytes[i + 1] as char).to_digit(16)?;
        out.push(((hi << 4) | lo) as u8);
        i += 2;
    }
    Some(out)
}

fn blob_slice(blob: &CRYPT_INTEGER_BLOB) -> &[u8] {
    if blob.pbData.is_null() || blob.cbData == 0 {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(blob.pbData, blob.cbData as usize) }
    }
}

pub fn dpapi_protect(plain: &[u8]) -> Option<String> {
    unsafe {
        let input = CRYPT_INTEGER_BLOB {
            cbData: plain.len() as u32,
            pbData: plain.as_ptr() as *mut u8,
        };
        let mut output = CRYPT_INTEGER_BLOB::default();
        CryptProtectData(
            &input,
            PWSTR::null(),
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
        .ok()?;
        let bytes = blob_slice(&output).to_vec();
        let _ = LocalFree(Some(HLOCAL(output.pbData as *mut core::ffi::c_void)));
        Some(hex_encode(&bytes))
    }
}

pub fn dpapi_unprotect(text: &str) -> Option<Vec<u8>> {
    let data = hex_decode(text)?;
    unsafe {
        let input = CRYPT_INTEGER_BLOB {
            cbData: data.len() as u32,
            pbData: data.as_ptr() as *mut u8,
        };
        let mut output = CRYPT_INTEGER_BLOB::default();
        CryptUnprotectData(
            &input,
            None,
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
        .ok()?;
        let bytes = blob_slice(&output).to_vec();
        let _ = LocalFree(Some(HLOCAL(output.pbData as *mut core::ffi::c_void)));
        Some(bytes)
    }
}

pub fn encrypt_json<T: Serialize>(value: &T) -> Option<String> {
    let data = serde_json::to_vec(value).ok()?;
    dpapi_protect(&data)
}

pub fn decrypt_json<T: for<'de> Deserialize<'de>>(blob: &str) -> Option<T> {
    let data = dpapi_unprotect(blob)?;
    serde_json::from_slice(&data).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn omnibox_urls_and_searches() {
        let s = Settings::default();
        assert_eq!(
            resolve_input("example.com", &s).unwrap(),
            "https://example.com/"
        );
        assert_eq!(
            resolve_input("localhost:3000/a", &s).unwrap(),
            "http://localhost:3000/a"
        );
        assert_eq!(
            resolve_input("hello world", &s).unwrap(),
            "https://www.google.com/search?q=hello+world"
        );
        assert_eq!(
            resolve_input("mailto:a@b.com", &s).unwrap(),
            "mailto:a@b.com"
        );
        assert!(resolve_input("   ", &s).is_none());
        let mut custom = s.clone();
        custom.search_engine = "custom".into();
        custom.custom_search = "https://search.example/?q=%s".into();
        assert_eq!(
            resolve_input("rust browser", &custom).unwrap(),
            "https://search.example/?q=rust+browser"
        );
    }

    #[test]
    fn setting_validation() {
        assert!(validate_search_template("https://example.com/?q=%s").is_ok());
        assert!(validate_search_template("https://example.com/").is_err());
        assert!(validate_search_template("javascript:%s").is_err());
        assert!(validate_search_template("https://example.com/?q=%s").is_ok());
        assert!(validate_homepage("https://example.com").is_ok());
        assert!(validate_homepage("file:///c:/x").is_err());
    }

    #[test]
    fn hex_roundtrip_and_encryption() {
        let enc = dpapi_protect(b"secret").unwrap();
        assert!(enc.starts_with("dpapi:"));
        assert_eq!(dpapi_unprotect(&enc).unwrap(), b"secret");
        assert!(dpapi_unprotect("dpapi:zz").is_none());
        let fs = FormState {
            sx: 0.0,
            sy: 420.0,
            fields: vec![FormField {
                k: "id:email".into(),
                t: "email".into(),
                v: FieldValue::Str("a@b.c".into()),
                c: false,
                m: false,
            }],
            protected: false,
        };
        let blob = encrypt_json(&fs).unwrap();
        let back: FormState = decrypt_json(&blob).unwrap();
        assert_eq!(back.sy, 420.0);
        assert_eq!(back.fields.len(), 1);
    }
}
