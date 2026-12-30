use crate::download;
use regex::Regex;
use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc::Sender, Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub struct CloneOutcome {
    pub zip_path: PathBuf,
    pub pages: usize,
    pub assets: usize,
    pub bytes: u64,
}

fn epoch() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn short_hash(s: &str) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{:08x}", (h ^ (h >> 32)) as u32)
}

fn sanitize_name(s: &str) -> String {
    let cleaned: String = s
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_' { c } else { '_' })
        .collect();
    let trimmed = cleaned.trim_matches('.').trim_matches('_');
    if trimmed.is_empty() { "file".into() } else { trimmed.chars().take(70).collect() }
}

fn resolve(base: &str, raw: &str) -> Option<String> {
    let raw = raw.trim().trim_matches(|c| c == '"' || c == '\'');
    if raw.is_empty()
        || raw.starts_with("data:")
        || raw.starts_with("blob:")
        || raw.starts_with("javascript:")
        || raw.starts_with("mailto:")
        || raw.starts_with("tel:")
        || raw.starts_with('#')
        || raw.starts_with("about:")
    {
        return None;
    }
    let base = url::Url::parse(base).ok()?;
    let mut u = base.join(raw).ok()?;
    if u.scheme() != "http" && u.scheme() != "https" {
        return None;
    }
    u.set_fragment(None);
    Some(u.to_string())
}

fn header(cookies: &str, referer: &str) -> String {
    let mut h = String::new();
    h.push_str("User-Agent: Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0 Safari/537.36\r\n");
    if !cookies.is_empty() {
        h.push_str(&format!("Cookie: {cookies}\r\n"));
    }
    if !referer.is_empty() {
        h.push_str(&format!("Referer: {referer}\r\n"));
    }
    h
}

struct Store {
    dir: PathBuf,
    cookies: String,
    map: HashMap<String, String>,
    css_pending: Vec<String>,
    shared: Arc<download::Shared>,
    ctrl: Arc<std::sync::atomic::AtomicU8>,
    max_assets: usize,
    max_bytes: u64,
    total_bytes: u64,
}

impl Store {
    fn new(dir: PathBuf, cookies: String, shared: Arc<download::Shared>, ctrl: Arc<std::sync::atomic::AtomicU8>, max_assets: usize) -> Self {
        let _ = fs::create_dir_all(dir.join("_assets"));
        Self { dir, cookies, map: HashMap::new(), css_pending: Vec::new(), shared, ctrl, max_assets, max_bytes: 3 * 1024 * 1024 * 1024, total_bytes: 0 }
    }

    fn cancelled(&self) -> bool {
        self.ctrl.load(Ordering::Relaxed) == download::CTRL_CANCEL
    }

    fn asset_file_name(&self, url: &str) -> String {
        let u = url::Url::parse(url).ok();
        let last = u
            .as_ref()
            .and_then(|u| u.path_segments().and_then(|mut s| s.next_back()))
            .filter(|s| !s.is_empty())
            .unwrap_or("asset");
        let name = sanitize_name(last);
        format!("{}-{}", &short_hash(url), name)
    }

    /// Download one asset and return its zip-relative path (`_assets/<file>`).
    fn fetch(&mut self, url: &str, referer: &str) -> Option<String> {
        if let Some(existing) = self.map.get(url) {
            return Some(existing.clone());
        }
        if self.cancelled() || self.map.len() >= self.max_assets || self.total_bytes > self.max_bytes {
            return None;
        }
        let (status, ctype, body) = download::http_get(url, &header(&self.cookies, referer), 20_000, 128 * 1024 * 1024).ok()?;
        if status < 200 || status >= 400 || body.is_empty() {
            return None;
        }
        let mut name = self.asset_file_name(url);
        let is_css = ctype.to_ascii_lowercase().contains("text/css") || url.split('?').next().unwrap_or("").to_ascii_lowercase().ends_with(".css");
        if is_css {
            if !name.to_ascii_lowercase().ends_with(".css") {
                name.push_str(".css");
            }
            self.css_pending.push(url.to_string());
        } else if !name.contains('.') {
            let ext = match ctype.split(';').next().unwrap_or("").trim().to_ascii_lowercase().as_str() {
                "image/png" => ".png",
                "image/jpeg" => ".jpg",
                "image/gif" => ".gif",
                "image/webp" => ".webp",
                "image/svg+xml" => ".svg",
                "font/woff2" => ".woff2",
                "font/woff" => ".woff",
                "application/javascript" | "text/javascript" => ".js",
                "text/html" => ".html",
                _ => "",
            };
            name.push_str(ext);
        }
        let rel = format!("_assets/{name}");
        let path = self.dir.join("_assets").join(&name);
        if fs::write(&path, &body).is_err() {
            return None;
        }
        self.total_bytes += body.len() as u64;
        self.shared.received.store(self.total_bytes, Ordering::Relaxed);
        self.map.insert(url.to_string(), rel.clone());
        Some(rel)
    }

    fn resolve_css(&mut self, css_url: &str) {
        let Some(rel) = self.map.get(css_url).cloned() else { return };
        let path = self.dir.join(&rel);
        let Ok(css) = fs::read_to_string(&path) else { return };
        let base = css_url.to_string();
        let rewritten = self.rewrite_css(&css, &base);
        let _ = fs::write(&path, rewritten);
    }

    fn rewrite_css(&mut self, css: &str, base: &str) -> String {
        let re = Regex::new(r#"(?i)url\(\s*(?:"([^"]+)"|'([^']+)'|([^)'"\s]+))\s*\)"#).unwrap();
        let mut out = String::with_capacity(css.len());
        let mut last = 0usize;
        for cap in re.captures_iter(css) {
            let m = cap.get(0).unwrap();
            out.push_str(&css[last..m.start()]);
            let raw = cap.get(1).or_else(|| cap.get(2)).or_else(|| cap.get(3)).map(|x| x.as_str()).unwrap_or("");
            let replacement = resolve(base, raw)
                .and_then(|abs| self.fetch(&abs, base))
                .map(|rel| format!("url(\"{}\")", rel.trim_start_matches("_assets/")))
                .unwrap_or_else(|| m.as_str().to_string());
            out.push_str(&replacement);
            last = m.end();
        }
        out.push_str(&css[last..]);
        // @import "file.css"; without url()
        let imp = Regex::new(r#"(?i)(@import\s+)(["'])([^"']+)(["'])"#).unwrap();
        let mut out2 = String::with_capacity(out.len());
        let mut last2 = 0usize;
        for cap in imp.captures_iter(&out) {
            let m = cap.get(0).unwrap();
            out2.push_str(&out[last2..m.start()]);
            let raw = cap.get(3).map(|x| x.as_str()).unwrap_or("");
            let rep = resolve(base, raw)
                .and_then(|abs| self.fetch(&abs, base))
                .map(|rel| format!("@import \"{}\";", rel.trim_start_matches("_assets/")))
                .unwrap_or_else(|| m.as_str().to_string());
            out2.push_str(&rep);
            last2 = m.end();
        }
        out2.push_str(&out[last2..]);
        out2
    }

    fn finish_css(&mut self) {
        let mut guard = 0;
        while !self.css_pending.is_empty() && guard < 10000 {
            guard += 1;
            let url = self.css_pending.remove(0);
            self.resolve_css(&url);
        }
    }
}

const ASSET_ATTRS: &str = r#"(?is)\b(src|poster|data-src|data-original|data-bg|data-background)="([^"]+)""#;
const SRCSET_ATTRS: &str = r#"(?is)\b(srcset|data-srcset)="([^"]+)""#;

fn collect_from_css_urls(css: &str, base: &str, out: &mut Vec<String>) {
    let re = Regex::new(r#"(?i)url\(\s*(?:"([^"]+)"|'([^']+)'|([^)'"\s]+))\s*\)"#).unwrap();
    for cap in re.captures_iter(css) {
        let raw = cap.get(1).or_else(|| cap.get(2)).or_else(|| cap.get(3)).map(|x| x.as_str()).unwrap_or("");
        if let Some(abs) = resolve(base, raw) {
            out.push(abs);
        }
    }
    let imp = Regex::new(r#"(?i)@import\s+["']([^"']+)["']"#).unwrap();
    for cap in imp.captures_iter(css) {
        if let Some(raw) = cap.get(1) {
            if let Some(abs) = resolve(base, raw.as_str()) {
                out.push(abs);
            }
        }
    }
}

fn collect_asset_urls(html: &str, base: &str) -> Vec<String> {
    let mut out = Vec::new();
    let re_attr = Regex::new(ASSET_ATTRS).unwrap();
    for cap in re_attr.captures_iter(html) {
        let attr = cap.get(1).map(|m| m.as_str().to_ascii_lowercase()).unwrap_or_default();
        // `data-bg` may hold a bare CSS color; only keep URLs.
        if attr.starts_with("data-") && !cap.get(2).map(|m| m.as_str().contains('/') || m.as_str().contains('.')).unwrap_or(false) {
            continue;
        }
        if let Some(raw) = cap.get(2) {
            if let Some(abs) = resolve(base, raw.as_str()) {
                out.push(abs);
            }
        }
    }
    let re_srcset = Regex::new(SRCSET_ATTRS).unwrap();
    for cap in re_srcset.captures_iter(html) {
        if let Some(list) = cap.get(2) {
            for part in list.as_str().split(',') {
                if let Some(raw) = part.trim().split_whitespace().next() {
                    if let Some(abs) = resolve(base, raw) {
                        out.push(abs);
                    }
                }
            }
        }
    }
    let re_link = Regex::new(r#"(?is)<link\b[^>]*>"#).unwrap();
    let re_href = Regex::new(r#"(?i)\bhref\s*=\s*"([^"]+)""#).unwrap();
    for tag in re_link.find_iter(html) {
        let t = tag.as_str();
        let rel_ok = Regex::new(r#"(?i)\brel\s*=\s*["'][^"']*(?:stylesheet|icon|preload|apple-touch)[^"']*["']"#).unwrap();
        if !rel_ok.is_match(t) {
            continue;
        }
        if let Some(cap) = re_href.captures(t) {
            if let Some(raw) = cap.get(1) {
                if let Some(abs) = resolve(base, raw.as_str()) {
                    out.push(abs);
                }
            }
        }
    }
    let re_style = Regex::new(r#"(?is)<style\b[^>]*>(.*?)</style>"#).unwrap();
    for cap in re_style.captures_iter(html) {
        if let Some(css) = cap.get(1) {
            collect_from_css_urls(css.as_str(), base, &mut out);
        }
    }
    let re_styleattr = Regex::new(r#"(?is)\bstyle="([^"]*)""#).unwrap();
    for cap in re_styleattr.captures_iter(html) {
        if let Some(css) = cap.get(1) {
            collect_from_css_urls(css.as_str(), base, &mut out);
        }
    }
    out.sort();
    out.dedup();
    out
}

fn rewrite_css_attr_fragment(s: &str, base: &str, store: &mut Store, asset_prefix: &str) -> String {
    let re = Regex::new(r#"(?i)url\(\s*(?:"([^"]+)"|'([^']+)'|([^)'"\s]+))\s*\)"#).unwrap();
    let mut out = String::new();
    let mut last = 0;
    for cap in re.captures_iter(s) {
        let m = cap.get(0).unwrap();
        out.push_str(&s[last..m.start()]);
        let raw = cap.get(1).or_else(|| cap.get(2)).or_else(|| cap.get(3)).map(|x| x.as_str()).unwrap_or("");
        let rep = resolve(base, raw)
            .and_then(|abs| store.fetch(&abs, base))
            .map(|rel| format!("url(\"{}{}\")", asset_prefix, rel))
            .unwrap_or_else(|| m.as_str().to_string());
        out.push_str(&rep);
        last = m.end();
    }
    out.push_str(&s[last..]);
    out
}

fn rewrite_html(html: &str, base: &str, store: &mut Store, asset_prefix: &str, link_rewriter: &mut dyn FnMut(&str) -> Option<String>) -> String {
    let mut out = html.to_string();
    // Offline pages must not retain a CSP/base tag or integrity hashes that reference the old origin.
    let re_csp = Regex::new(r#"(?is)<meta[^>]+http-equiv=["']?content-security-policy["']?[^>]*>"#).unwrap();
    out = re_csp.replace_all(&out, "").into_owned();
    let re_base = Regex::new(r#"(?is)<base[^>]*>"#).unwrap();
    out = re_base.replace_all(&out, "").into_owned();
    let re_integrity = Regex::new(r#"(?is)\s+integrity=["'][^"']*["']"#).unwrap();
    out = re_integrity.replace_all(&out, "").into_owned();
    let re_cross = Regex::new(r#"(?is)\s+crossorigin(?:=["'][^"']*["'])?"#).unwrap();
    out = re_cross.replace_all(&out, "").into_owned();
    let re_attr = Regex::new(ASSET_ATTRS).unwrap();
    out = re_attr
        .replace_all(&out, |caps: &regex::Captures| {
            let whole = caps.get(0).unwrap().as_str();
            let attr = caps.get(1).unwrap().as_str();
            let raw = caps.get(2).unwrap().as_str();
            let quote = if whole.contains("='") { "'" } else { "\"" };
            match resolve(base, raw).and_then(|abs| store.fetch(&abs, base)) {
                Some(rel) => format!("{attr}={quote}{asset_prefix}{rel}{quote}"),
                None => whole.to_string(),
            }
        })
        .into_owned();
    let re_srcset = Regex::new(SRCSET_ATTRS).unwrap();
    out = re_srcset
        .replace_all(&out, |caps: &regex::Captures| {
            let whole = caps.get(0).unwrap().as_str();
            let attr = caps.get(1).unwrap().as_str();
            let list = caps.get(2).unwrap().as_str();
            let parts: Vec<String> = list
                .split(',')
                .map(|part| {
                    let mut it = part.trim().splitn(2, char::is_whitespace);
                    let raw = it.next().unwrap_or("");
                    let desc = it.next().unwrap_or("");
                    match resolve(base, raw).and_then(|abs| store.fetch(&abs, base)) {
                        Some(rel) => format!("{}{}{}", asset_prefix, rel, if desc.is_empty() { String::new() } else { format!(" {desc}") }),
                        None => part.trim().to_string(),
                    }
                })
                .collect();
            if parts.is_empty() { whole.to_string() } else { format!("{attr}=\"{}\"", parts.join(", ")) }
        })
        .into_owned();
    let re_link = Regex::new(r#"(?is)<link\b[^>]*>"#).unwrap();
    let re_href = Regex::new(r#"(?is)\bhref\s*=\s*"([^"]+)""#).unwrap();
    let rel_ok = Regex::new(r#"(?i)\brel\s*=\s*["'][^"']*(?:stylesheet|icon|preload|apple-touch)[^"']*["']"#).unwrap();
    out = re_link
        .replace_all(&out, |caps: &regex::Captures| {
            let tag = caps.get(0).unwrap().as_str();
            if !rel_ok.is_match(tag) {
                return tag.to_string();
            }
            re_href
                .replace(tag, |h: &regex::Captures| {
                    let whole = h.get(0).unwrap().as_str();
                    let raw = h.get(1).unwrap().as_str();
                    match resolve(base, raw).and_then(|abs| store.fetch(&abs, base)) {
                        Some(rel) => format!("href=\"{asset_prefix}{rel}\""),
                        None => whole.to_string(),
                    }
                })
                .into_owned()
        })
        .into_owned();
    // inline style=""
    let re_styleattr = Regex::new(r#"(?is)\bstyle="([^"]*)""#).unwrap();
    let mut rebuilt = String::with_capacity(out.len());
    let mut last = 0;
    for cap in re_styleattr.captures_iter(&out) {
        let m = cap.get(0).unwrap();
        rebuilt.push_str(&out[last..m.start()]);
        let css = cap.get(1).unwrap().as_str();
        rebuilt.push_str(&format!("style=\"{}\"", rewrite_css_attr_fragment(css, base, store, asset_prefix)));
        last = m.end();
    }
    rebuilt.push_str(&out[last..]);
    out = rebuilt;
    // <style> blocks
    let re_style = Regex::new(r#"(?is)(<style\b[^>]*>)(.*?)(</style>)"#).unwrap();
    let mut rebuilt = String::with_capacity(out.len());
    let mut last = 0;
    for cap in re_style.captures_iter(&out) {
        let m = cap.get(0).unwrap();
        rebuilt.push_str(&out[last..m.start()]);
        let open = cap.get(1).unwrap().as_str();
        let css = cap.get(2).unwrap().as_str();
        let close = cap.get(3).unwrap().as_str();
        rebuilt.push_str(open);
        rebuilt.push_str(&rewrite_css_attr_fragment(css, base, store, asset_prefix));
        rebuilt.push_str(close);
        last = m.end();
    }
    rebuilt.push_str(&out[last..]);
    out = rebuilt;
    // anchors (site clone)
    let re_a = Regex::new(r#"(?is)<a\b[^>]*>"#).unwrap();
    let re_ahref = Regex::new(r#"(?is)\bhref\s*=\s*"([^"]+)""#).unwrap();
    out = re_a
        .replace_all(&out, |caps: &regex::Captures| {
            let tag = caps.get(0).unwrap().as_str();
            re_ahref
                .replace(tag, |h: &regex::Captures| {
                    let whole = h.get(0).unwrap().as_str();
                    let raw = h.get(1).unwrap().as_str();
                    let abs = resolve(base, raw).or_else(|| {
                        if raw.trim().starts_with('#') { Some(raw.to_string()) } else { None }
                    });
                    if let Some(abs) = abs {
                        if let Some(rep) = link_rewriter(&abs) {
                            return format!("href=\"{rep}\"");
                        }
                    }
                    whole.to_string()
                })
                .into_owned()
        })
        .into_owned();
    out
}

fn prefetch_parallel(store: &mut Store, urls: &[String], referer: &str, workers: usize) {
    let queue: Mutex<VecDeque<String>> = Mutex::new(urls.iter().cloned().collect());
    let dir = store.dir.join("_assets");
    let cookies = store.cookies.clone();
    let ctrl = store.ctrl.clone();
    let shared = store.shared.clone();
    let produced: Mutex<Vec<(String, String, String, bool)>> = Mutex::new(Vec::new());
    let max_assets = store.max_assets;
    std::thread::scope(|scope| {
        for _ in 0..workers.max(2).min(12) {
            let queue = &queue;
            let dir = &dir;
            let cookies = &cookies;
            let ctrl = &ctrl;
            let shared = &shared;
            let produced = &produced;
            let referer = referer.to_string();
            scope.spawn(move || loop {
                if ctrl.load(Ordering::Relaxed) == download::CTRL_CANCEL {
                    break;
                }
                let url = { queue.lock().unwrap().pop_front() };
                let Some(url) = url else { break };
                if produced.lock().unwrap().len() >= max_assets {
                    break;
                }
                let Ok((status, ctype, body)) = download::http_get(&url, &header(&cookies, &referer), 20_000, 128 * 1024 * 1024) else { continue };
                if status < 200 || status >= 400 || body.is_empty() {
                    continue;
                }
                let u = url::Url::parse(&url).ok();
                let last = u.as_ref().and_then(|u| u.path_segments().and_then(|mut s| s.next_back())).filter(|s| !s.is_empty()).unwrap_or("asset");
                let mut name = format!("{}-{}", &short_hash(&url), sanitize_name(last));
                let ctype_l = ctype.to_ascii_lowercase();
                let is_css = ctype_l.contains("text/css") || url.split('?').next().unwrap_or("").to_ascii_lowercase().ends_with(".css");
                if is_css {
                    if !name.to_ascii_lowercase().ends_with(".css") { name.push_str(".css"); }
                } else if !name.contains('.') {
                    let ext = match ctype_l.split(';').next().unwrap_or("").trim() {
                        "image/png" => ".png", "image/jpeg" => ".jpg", "image/gif" => ".gif", "image/webp" => ".webp", "image/svg+xml" => ".svg",
                        "font/woff2" => ".woff2", "font/woff" => ".woff", "application/javascript" | "text/javascript" => ".js", "text/html" => ".html", _ => "",
                    };
                    name.push_str(ext);
                }
                if fs::write(dir.join(&name), &body).is_ok() {
                    let rel = format!("_assets/{name}");
                    let len = body.len() as u64;
                    let total = shared.received.fetch_add(len, Ordering::Relaxed) + len;
                    shared.total.store(total, Ordering::Relaxed);
                    produced.lock().unwrap().push((url, rel, ctype_l, is_css));
                }
            });
        }
    });
    let rows = produced.into_inner().unwrap();
    store.total_bytes += store.shared.received.load(Ordering::Relaxed);
    for (url, rel, _ctype, is_css) in rows {
        store.map.insert(url.clone(), rel);
        if is_css {
            store.css_pending.push(url);
        }
    }
    store.finish_css();
}

fn write_zip(dir: &Path, zip_path: &Path) -> Result<(), String> {
    let file = fs::File::create(zip_path).map_err(|e| format!("Cannot create zip: {e}"))?;
    let mut zw = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    fn walk(base: &Path, dir: &Path, zw: &mut zip::ZipWriter<fs::File>, options: zip::write::SimpleFileOptions) -> Result<(), String> {
        let Ok(rd) = fs::read_dir(dir) else { return Ok(()) };
        for ent in rd.flatten() {
            let p = ent.path();
            if p.is_dir() {
                walk(base, &p, zw, options)?;
            } else {
                let rel = p.strip_prefix(base).unwrap_or(&p).to_string_lossy().replace('\\', "/");
                zw.start_file(rel, options).map_err(|e| e.to_string())?;
                let data = fs::read(&p).map_err(|e| e.to_string())?;
                zw.write_all(&data).map_err(|e| e.to_string())?;
            }
        }
        Ok(())
    }
    walk(dir, dir, &mut zw, options)?;
    zw.finish().map_err(|e| e.to_string())?;
    Ok(())
}

fn temp_dir(id: u64) -> PathBuf {
    let base = std::env::temp_dir().join("RustaClone");
    let d = base.join(format!("{id}-{}", epoch()));
    let _ = fs::create_dir_all(&d);
    d
}

fn zip_output_name(url: &str, kind: &str) -> String {
    let host = url::Url::parse(url).ok().and_then(|u| u.host_str().map(|h| h.to_string())).unwrap_or_else(|| "site".into());
    format!("{}-{}-{}.zip", sanitize_name(&host), kind, epoch())
}

/// Clone the rendered page currently open in the browser.
pub fn spawn_page_clone(
    id: u64,
    url: String,
    html: String,
    cookies: String,
    shared: Arc<download::Shared>,
    ctrl: Arc<std::sync::atomic::AtomicU8>,
    tx: Sender<Result<CloneOutcome, String>>,
) {
    std::thread::Builder::new()
        .name("rusta-clone-page".into())
        .spawn(move || {
            let result = (|| -> Result<CloneOutcome, String> {
                let dir = temp_dir(id);
                let mut store = Store::new(dir.clone(), cookies, shared, ctrl, 700);
                let base = url.clone();
                let urls = collect_asset_urls(&html, &base);
                prefetch_parallel(&mut store, &urls, &base, 10);
                let mut no_links = |_: &str| None::<String>;
                let out_html = rewrite_html(&html, &base, &mut store, "", &mut no_links);
                fs::write(dir.join("index.html"), out_html).map_err(|e| e.to_string())?;
                let out_dir = crate::window::downloads_dir();
                let _ = fs::create_dir_all(&out_dir);
                let zip_path = out_dir.join(zip_output_name(&url, "page"));
                write_zip(&dir, &zip_path)?;
                let bytes = fs::metadata(&zip_path).map(|m| m.len()).unwrap_or(0);
                let assets = store.map.len();
                let _ = fs::remove_dir_all(&dir);
                Ok(CloneOutcome { zip_path, pages: 1, assets, bytes })
            })();
            let _ = tx.send(result);
        })
        .ok();
}

fn site_key(raw: &str, base: &str) -> Option<String> {
    let mut u = url::Url::parse(&resolve(base, raw)?).ok()?;
    if u.scheme() != "http" && u.scheme() != "https" {
        return None;
    }
    u.set_fragment(None);
    Some(u.to_string())
}

fn same_site(a: &url::Url, b: &url::Url) -> bool {
    let norm = |h: &str| h.trim_start_matches("www.").to_ascii_lowercase();
    match (a.host_str(), b.host_str()) {
        (Some(x), Some(y)) => norm(x) == norm(y),
        _ => false,
    }
}

fn local_page_path(u: &url::Url) -> String {
    let mut segs: Vec<String> = Vec::new();
    if let Some(ps) = u.path_segments() {
        for s in ps {
            if s.is_empty() {
                continue;
            }
            let clean: String = s.chars().map(|c| if c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_' { c } else { '_' }).collect();
            if clean == "." || clean == ".." || clean.is_empty() {
                continue;
            }
            segs.push(clean.chars().take(100).collect());
        }
    }
    let mut path = segs.join("/");
    let has_ext = path.rsplit('/').next().map(|last| last.contains('.')).unwrap_or(false);
    if path.is_empty() {
        path = "index.html".into();
    } else if u.path().ends_with('/') && !path.to_ascii_lowercase().ends_with(".html") {
        path.push_str("/index.html");
    } else if !has_ext {
        path.push_str("/index.html");
    } else if !path.to_ascii_lowercase().ends_with(".html") && !path.to_ascii_lowercase().ends_with(".htm") {
        // Non-HTML page (e.g. .php) — keep a .html suffix so browsers open it locally as a page.
        path.push_str(".html");
    }
    if let Some(q) = u.query() {
        let h = short_hash(q);
        if let Some(pos) = path.rfind('.') {
            path.insert_str(pos, &format!("-{h}"));
        } else {
            path.push_str(&format!("-{h}.html"));
        }
    }
    path
}

fn rel_link(from_page: &str, to_page: &str) -> String {
    let from: Vec<&str> = from_page.split('/').collect();
    let to: Vec<&str> = to_page.split('/').collect();
    let mut i = 0;
    while i + 1 < from.len() && i + 1 < to.len() && from[i] == to[i] {
        i += 1;
    }
    let ups = from.len().saturating_sub(i + 1);
    let mut out = "../".repeat(ups);
    out.push_str(&to[i..].join("/"));
    if out.is_empty() { to.last().copied().unwrap_or("index.html").to_string() } else { out }
}

fn asset_prefix_for_page(page: &str) -> String {
    let depth = page.matches('/').count();
    "../".repeat(depth)
}

/// Crawl and download an entire static website into a browsable offline ZIP.
pub fn spawn_site_clone(
    id: u64,
    start_url: String,
    cookies: String,
    max_pages: usize,
    shared: Arc<download::Shared>,
    ctrl: Arc<std::sync::atomic::AtomicU8>,
    tx: Sender<Result<CloneOutcome, String>>,
) {
    std::thread::Builder::new()
        .name("rusta-clone-site".into())
        .spawn(move || {
            let result = (|| -> Result<CloneOutcome, String> {
                let start = url::Url::parse(&start_url).map_err(|_| "Invalid start URL".to_string())?;
                let dir = temp_dir(id);
                let mut store = Store::new(dir.clone(), cookies.clone(), shared.clone(), ctrl.clone(), 3500);
                let mut queue: VecDeque<String> = VecDeque::new();
                let mut seen: HashSet<String> = HashSet::new();
                let mut pages_written: HashSet<String> = HashSet::new();
                let start_s = start.to_string();
                seen.insert(start_s.clone());
                queue.push_back(start_s.clone());
                let mut pages = 0usize;
                let max_pages = max_pages.clamp(1, 2000);
                while let Some(url) = queue.pop_front() {
                    if pages >= max_pages || store.cancelled() {
                        break;
                    }
                    let Ok(u) = url::Url::parse(&url) else { continue };
                    if !same_site(&start, &u) {
                        continue;
                    }
                    let Ok((status, ctype, body)) = download::http_get(&url, &header(&cookies, &url), 25_000, 32 * 1024 * 1024) else { continue };
                    if status < 200 || status >= 400 {
                        continue;
                    }
                    let ctype_l = ctype.to_ascii_lowercase();
                    if !ctype_l.is_empty() && !ctype_l.contains("html") && !ctype_l.contains("xhtml") {
                        continue;
                    }
                    let mut html = String::from_utf8_lossy(&body).into_owned();
                    // Discovery: collect same-site links plus sitemap.
                    let page_path = local_page_path(&u);
                    let mut discovered: Vec<(String, String)> = Vec::new();
                    let re_a = Regex::new(r#"(?is)<a\b[^>]*>"#).unwrap();
                    let re_href = Regex::new(r#"(?i)\bhref\s*=\s*["']([^"']+)["']"#).unwrap();
                    for tag in re_a.find_iter(&html) {
                        if let Some(cap) = re_href.captures(tag.as_str()) {
                            if let Some(raw) = cap.get(1) {
                                if let Some(abs) = site_key(raw.as_str(), &url) {
                                    if let Ok(au) = url::Url::parse(&abs) {
                                        if same_site(&start, &au) {
                                            let lp = local_page_path(&au);
                                            if !discovered.iter().any(|(x, _)| x == &abs) {
                                                discovered.push((abs.clone(), lp.clone()));
                                            }
                                            if seen.insert(abs.clone()) && queue.len() + pages < max_pages.saturating_mul(2) {
                                                queue.push_back(abs);
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    // Rewrite assets for this page first.
                    let asset_urls = collect_asset_urls(&html, &url);
                    prefetch_parallel(&mut store, &asset_urls, &url, 8);
                    let prefix = asset_prefix_for_page(&page_path);
                    let mut link_rewriter = |abs: &str| -> Option<String> {
                        let au = url::Url::parse(abs).ok()?;
                        if !same_site(&start, &au) {
                            return None;
                        }
                        let target = local_page_path(&au);
                        Some(rel_link(&page_path, &target))
                    };
                    html = rewrite_html(&html, &url, &mut store, &prefix, &mut link_rewriter);
                    let out_path = dir.join(&page_path);
                    if let Some(parent) = out_path.parent() {
                        let _ = fs::create_dir_all(parent);
                    }
                    if fs::write(&out_path, html).is_ok() {
                        pages_written.insert(page_path);
                        pages += 1;
                        shared.received.store(store.total_bytes, Ordering::Relaxed);
                    }
                    // sitemap discovery once
                    if pages == 1 {
                        if let Ok((st, _, sm)) = download::http_get(&format!("{}://{}/sitemap.xml", start.scheme(), start.host_str().unwrap_or("")), &header(&cookies, ""), 10_000, 8 * 1024 * 1024) {
                            if st == 200 {
                                let sm = String::from_utf8_lossy(&sm);
                                let re_loc = Regex::new(r#"(?is)<loc>\s*([^<\s]+)\s*</loc>"#).unwrap();
                                for cap in re_loc.captures_iter(&sm) {
                                    if let Some(raw) = cap.get(1) {
                                        if let Some(abs) = site_key(raw.as_str(), &url) {
                                            if let Ok(au) = url::Url::parse(&abs) {
                                                if same_site(&start, &au) && seen.insert(abs.clone()) {
                                                    queue.push_back(abs);
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    let _ = ctrl.load(Ordering::Relaxed);
                }
                if pages == 0 {
                    let _ = fs::remove_dir_all(&dir);
                    return Err("Could not download any pages from this website".into());
                }
                let out_dir = crate::window::downloads_dir();
                let _ = fs::create_dir_all(&out_dir);
                let zip_path = out_dir.join(zip_output_name(&start_url, "website"));
                write_zip(&dir, &zip_path)?;
                let bytes = fs::metadata(&zip_path).map(|m| m.len()).unwrap_or(0);
                let assets = store.map.len();
                let _ = fs::remove_dir_all(&dir);
                let _ = pages_written.len();
                Ok(CloneOutcome { zip_path, pages, assets, bytes })
            })();
            let _ = tx.send(result);
        })
        .ok();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_relative_assets_and_rewrites_css() {
        let base = "https://example.com/a/b/page.html";
        assert_eq!(resolve(base, "img/x.png").as_deref(), Some("https://example.com/a/b/img/x.png"));
        assert_eq!(resolve(base, "/root.css").as_deref(), Some("https://example.com/root.css"));
        assert!(resolve(base, "data:image/png;base64,abc").is_none());
        assert!(resolve(base, "javascript:void(0)").is_none());
    }

    #[test]
    fn local_paths_and_links_are_stable() {
        let u = url::Url::parse("https://example.com/docs/guide").unwrap();
        assert_eq!(local_page_path(&u), "docs/guide/index.html");
        assert_eq!(rel_link("docs/guide/index.html", "index.html"), "../../index.html");
        assert_eq!(asset_prefix_for_page("docs/guide/index.html"), "../../");
    }
}

#[allow(dead_code)]
fn _unused(_: Duration, _: AtomicU64) {}
