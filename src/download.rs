use crate::model::StoredDownload;
use std::fs::{self, File, OpenOptions};
use std::io::{Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU32, AtomicU64, AtomicU8, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2DownloadOperation;
use windows::core::{w, PCWSTR};
use windows::Win32::Networking::WinHttp::*;

pub const CTRL_RUN: u8 = 0;
pub const CTRL_PAUSE: u8 = 1;
pub const CTRL_CANCEL: u8 = 2;

pub const ST_ACTIVE: u8 = 0;
pub const ST_DONE: u8 = 1;
pub const ST_RETRY: u8 = 2;
pub const ST_CANCELED: u8 = 3;
pub const ST_PAUSED: u8 = 4;
pub const ST_INTERRUPTED: u8 = 5;

pub struct Shared {
    pub received: AtomicU64,
    pub total: AtomicU64,
    pub status: AtomicU8,
    pub attempt: AtomicU32,
    pub retry_in_ms: AtomicU64,
}

impl Shared {
    pub fn new(received: u64, total: u64, status: u8) -> Arc<Self> {
        Arc::new(Self {
            received: AtomicU64::new(received),
            total: AtomicU64::new(total),
            status: AtomicU8::new(status),
            attempt: AtomicU32::new(0),
            retry_in_ms: AtomicU64::new(0),
        })
    }
}

pub struct ActiveDownload {
    pub meta: StoredDownload,
    pub shared: Arc<Shared>,
    pub ctrl: Option<Arc<AtomicU8>>,
    /// Present for blob:/data: downloads handled by WebView2 itself (UI-thread only).
    pub native_op: Option<ICoreWebView2DownloadOperation>,
    pub speed: f64,
    pub last_bytes: u64,
    pub last_sample: Instant,
    pub final_path: std::path::PathBuf,
    pub cookie_header: String,
    pub started: bool,
}

impl ActiveDownload {
    pub fn status(&self) -> u8 {
        self.shared.status.load(Ordering::Relaxed)
    }

    pub fn is_active(&self) -> bool {
        let st = self.status();
        st == ST_ACTIVE || st == ST_RETRY
    }

    pub fn is_done(&self) -> bool {
        self.status() == ST_DONE
    }

    pub fn received(&self) -> u64 {
        self.shared.received.load(Ordering::Relaxed)
    }

    pub fn total(&self) -> u64 {
        let t = self.shared.total.load(Ordering::Relaxed);
        if t > 0 {
            t
        } else {
            self.meta.total
        }
    }
}

pub struct PendingDownload {
    pub id: u64,
    pub deferral: webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Deferral,
    pub args: webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2DownloadStartingEventArgs,
    pub op: ICoreWebView2DownloadOperation,
    pub url: String,
    pub default_path: std::path::PathBuf,
    pub cookie_header: String,
    pub managed: bool,
    pub created_at: u64,
}

pub fn file_len(path: &Path) -> u64 {
    fs::metadata(path).map(|m| m.len()).unwrap_or(0)
}

pub fn part_path_for(final_path: &Path) -> std::path::PathBuf {
    part_path_for_id(final_path, 0)
}

/// Per-download partial file so two rows targeting the same filename can never delete each
/// other's progress.
pub fn part_path_for_id(final_path: &Path, id: u64) -> std::path::PathBuf {
    let mut p = final_path.as_os_str().to_os_string();
    if id == 0 {
        p.push(".rusta.part");
    } else {
        p.push(format!(".{id}.rusta.part"));
    }
    std::path::PathBuf::from(p)
}

/// Rebuild runtime download rows from persisted metadata. Managed downloads that were active
/// resume automatically (the worker picks up from the existing `.rusta.part` file).
pub fn restore_downloads(stored: &[StoredDownload]) -> Vec<ActiveDownload> {
    let mut out = Vec::new();
    for s in stored {
        if s.state == "canceled" {
            continue;
        }
        let final_path = std::path::PathBuf::from(&s.path);
        let mut meta = s.clone();
        if meta.temp_path.is_empty() {
            meta.temp_path = part_path_for_id(&final_path, s.id).to_string_lossy().into_owned();
        }
        if s.state == "done" {
            let len = file_len(&final_path);
            let total = if s.total > 0 { s.total } else { len };
            let mut done = meta;
            done.total = total;
            done.temp_path = String::new();
            done.error = String::new();
            out.push(ActiveDownload {
                meta: done,
                shared: Shared::new(len, total, ST_DONE),
                ctrl: None,
                native_op: None,
                speed: 0.0,
                last_bytes: len,
                last_sample: Instant::now(),
                final_path,
                cookie_header: String::new(),
                started: true,
            });
            continue;
        }
        if !s.managed {
            // WebView2-native (blob/data) transfers cannot be resumed across restarts, but the
            // row must stay visible as Interrupted instead of silently vanishing.
            let received = file_len(&final_path).min(meta.total);
            let mut interrupted = meta;
            interrupted.temp_path = String::new();
            if interrupted.error.is_empty() {
                interrupted.error = "Interrupted when Rusta closed".into();
            }
            out.push(ActiveDownload {
                meta: interrupted,
                shared: Shared::new(received, s.total, ST_INTERRUPTED),
                ctrl: None,
                native_op: None,
                speed: 0.0,
                last_bytes: received,
                last_sample: Instant::now(),
                final_path,
                cookie_header: String::new(),
                started: false,
            });
            continue;
        }
        if s.state == "interrupted" || s.state == "failed" || s.state == "canceled" {
            let temp = std::path::PathBuf::from(&meta.temp_path);
            let part = file_len(&temp);
            let mut interrupted = meta;
            interrupted.error = if s.state == "canceled" {
                "Canceled".into()
            } else {
                "Interrupted when Rusta closed".into()
            };
            out.push(ActiveDownload {
                meta: interrupted,
                shared: Shared::new(part, s.total, ST_INTERRUPTED),
                ctrl: Some(Arc::new(AtomicU8::new(CTRL_PAUSE))),
                native_op: None,
                speed: 0.0,
                last_bytes: part,
                last_sample: Instant::now(),
                final_path,
                cookie_header: String::new(),
                started: false,
            });
            continue;
        }
        let temp = std::path::PathBuf::from(&meta.temp_path);
        let part = file_len(&temp);
        let (st, ctrl_val) = if s.state == "paused" {
            (ST_PAUSED, CTRL_PAUSE)
        } else {
            (ST_ACTIVE, CTRL_RUN)
        };
        let cookie_header = s
            .cookie_blob
            .as_deref()
            .and_then(crate::model::dpapi_unprotect)
            .and_then(|b| String::from_utf8(b).ok())
            .unwrap_or_default();
        out.push(ActiveDownload {
            meta,
            shared: Shared::new(part, s.total, st),
            ctrl: Some(Arc::new(AtomicU8::new(ctrl_val))),
            native_op: None,
            speed: 0.0,
            last_bytes: part,
            last_sample: Instant::now(),
            final_path,
            cookie_header,
            started: false,
        });
    }
    out
}

pub fn spawn_worker(meta: StoredDownload, shared: Arc<Shared>, ctrl: Arc<AtomicU8>, cookie_header: String) -> Option<JoinHandle<()>> {
    thread::Builder::new()
        .name(format!("rusta-dl-{}", meta.id))
        .spawn(move || worker_loop(meta, shared, ctrl, cookie_header))
        .ok()
}

fn worker_loop(meta: StoredDownload, shared: Arc<Shared>, ctrl: Arc<AtomicU8>, cookie_header: String) {
    let temp = std::path::PathBuf::from(&meta.temp_path);
    let final_path = std::path::PathBuf::from(&meta.path);
    if let Some(parent) = final_path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Some(parent) = temp.parent() {
        let _ = fs::create_dir_all(parent);
    }
    // If the final file already exists but the part file is gone, a previous attempt finished
    // renaming right before a crash. Treat it as complete when sizes are consistent.
    if !temp.exists() && final_path.exists() {
        let flen = file_len(&final_path);
        if shared.total.load(Ordering::Relaxed) == 0 || flen >= shared.total.load(Ordering::Relaxed) {
            shared.received.store(flen, Ordering::Relaxed);
            shared.total.store(if flen > 0 { flen } else { shared.total.load(Ordering::Relaxed) }, Ordering::Relaxed);
            shared.status.store(ST_DONE, Ordering::Relaxed);
            return;
        }
    }
    let existing = file_len(&temp);
    shared.received.store(existing, Ordering::Relaxed);
    if shared.total.load(Ordering::Relaxed) == 0 {
        shared.total.store(meta.total, Ordering::Relaxed);
    }

    let mut backoff_ms: u64 = 1000;
    loop {
        match ctrl.load(Ordering::Relaxed) {
            CTRL_CANCEL => {
                let _ = fs::remove_file(&temp);
                shared.status.store(ST_CANCELED, Ordering::Relaxed);
                return;
            }
            CTRL_PAUSE => {
                shared.status.store(ST_PAUSED, Ordering::Relaxed);
                thread::sleep(Duration::from_millis(60));
                continue;
            }
            _ => {
                if shared.status.load(Ordering::Relaxed) == ST_PAUSED || shared.status.load(Ordering::Relaxed) == ST_RETRY {
                    shared.status.store(ST_ACTIVE, Ordering::Relaxed);
                }
            }
        }
        let before = file_len(&temp);
        match attempt_download(&meta, &cookie_header, &shared, &ctrl, &temp) {
            Ok(Attempt::Complete) => {
                let received = file_len(&temp);
                if final_path.exists() {
                    let _ = fs::remove_file(&final_path);
                }
                match fs::rename(&temp, &final_path) {
                    Ok(()) => {
                        shared.received.store(received, Ordering::Relaxed);
                        let total = shared.total.load(Ordering::Relaxed);
                        shared.total.store(if total > 0 { total } else { received }, Ordering::Relaxed);
                        shared.status.store(ST_DONE, Ordering::Relaxed);
                        shared.retry_in_ms.store(0, Ordering::Relaxed);
                        return;
                    }
                    Err(_) => {
                        // Keep the complete part file and retry the rename shortly.
                        let wait = 400;
                        if !wait_interruptible(&ctrl, &shared, wait) {
                            continue;
                        }
                        continue;
                    }
                }
            }
            Ok(Attempt::Paused) | Ok(Attempt::Canceled) => continue,
            Err(_e) => {
                let after = file_len(&temp);
                if after > before {
                    backoff_ms = 1000;
                }
                shared.status.store(ST_RETRY, Ordering::Relaxed);
                shared.attempt.fetch_add(1, Ordering::Relaxed);
                let wait = backoff_ms;
                backoff_ms = (backoff_ms * 2).min(10_000);
                shared.retry_in_ms.store(wait, Ordering::Relaxed);
                if !wait_interruptible(&ctrl, &shared, wait) {
                    continue;
                }
            }
        }
    }
}

fn wait_interruptible(ctrl: &Arc<AtomicU8>, shared: &Arc<Shared>, ms: u64) -> bool {
    let deadline = Instant::now() + Duration::from_millis(ms);
    loop {
        match ctrl.load(Ordering::Relaxed) {
            CTRL_CANCEL => return false,
            CTRL_PAUSE => {
                shared.status.store(ST_PAUSED, Ordering::Relaxed);
                thread::sleep(Duration::from_millis(60));
                if Instant::now() >= deadline {
                    return true;
                }
            }
            _ => {
                if shared.status.load(Ordering::Relaxed) == ST_PAUSED {
                    shared.status.store(ST_ACTIVE, Ordering::Relaxed);
                }
                if Instant::now() >= deadline {
                    return true;
                }
                thread::sleep(Duration::from_millis(50));
            }
        }
    }
}

enum Attempt {
    Complete,
    Paused,
    Canceled,
}

struct HttpHandle(*mut core::ffi::c_void);
impl Drop for HttpHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            let _ = unsafe { WinHttpCloseHandle(self.0) };
        }
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn agent_string() -> PCWSTR {
    PCWSTR(AGENT.with(|a| a.as_ptr()))
}

thread_local! {
    static AGENT: Vec<u16> = wide("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36 Edg/131.0.0.0");
}

fn query_u32(req: *mut core::ffi::c_void, level: u32) -> Option<u32> {
    let mut val: u32 = 0;
    let mut len: u32 = 4;
    let mut idx: u32 = 0;
    let ok = unsafe {
        WinHttpQueryHeaders(
            req,
            level | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some(&mut val as *mut u32 as *mut core::ffi::c_void),
            &mut len,
            &mut idx,
        )
    };
    ok.ok().map(|_| val)
}

fn query_str(req: *mut core::ffi::c_void, level: u32) -> Option<String> {
    let mut len: u32 = 0;
    let mut idx: u32 = 0;
    let _ = unsafe {
        WinHttpQueryHeaders::<PCWSTR>(
            req,
            level,
            PCWSTR::null(),
            None,
            &mut len,
            &mut idx,
        )
    };
    if len == 0 {
        return None;
    }
    let mut buf = vec![0u16; len as usize + 2];
    let mut len2: u32 = (buf.len() * 2) as u32;
    let ok = unsafe {
        WinHttpQueryHeaders::<PCWSTR>(
            req,
            level,
            PCWSTR::null(),
            Some(buf.as_mut_ptr() as *mut core::ffi::c_void),
            &mut len2,
            &mut idx,
        )
    };
    ok.ok()?;
    let chars = (len2 as usize / 2).min(buf.len());
    let s = String::from_utf16_lossy(&buf[..chars]);
    let s = s.trim_end_matches('\0').trim().to_string();
    if s.is_empty() {
        None
    } else {
        Some(s)
    }
}

fn parse_content_range_total(v: &str) -> Option<(u64, u64)> {
    // "bytes 100-199/1000"
    let rest = v.trim().strip_prefix("bytes")?.trim();
    let (range, total) = rest.split_once('/')?;
    let start = range.split('-').next()?.trim().parse::<u64>().ok()?;
    let total = total.trim().parse::<u64>().ok()?;
    Some((start, total))
}

fn attempt_download(
    meta: &StoredDownload,
    cookie_header: &str,
    shared: &Arc<Shared>,
    ctrl: &Arc<AtomicU8>,
    temp: &Path,
) -> Result<Attempt, String> {
    let url = url::Url::parse(&meta.url).map_err(|e| e.to_string())?;
    let scheme = url.scheme();
    if scheme != "http" && scheme != "https" {
        return Err(format!("Unsupported scheme {scheme}"));
    }
    let host = url.host_str().ok_or_else(|| "URL has no host".to_string())?;
    let port = url.port_or_known_default().unwrap_or(if scheme == "https" { 443 } else { 80 });
    let mut target = url.path().to_string();
    if target.is_empty() {
        target.push('/');
    }
    if let Some(q) = url.query() {
        target.push('?');
        target.push_str(q);
    }
    let secure = scheme == "https";
    let existing_initial = file_len(temp);
    if existing_initial == 0 {
        // A zero-byte part file may be left from an interrupted first attempt; harmless.
    }

    let session = unsafe {
        WinHttpOpen(
            agent_string(),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        )
    };
    if session.is_null() {
        return Err("WinHttpOpen failed".into());
    }
    let session = HttpHandle(session);
    unsafe {
        let _ = WinHttpSetTimeouts(session.0, 15_000, 15_000, 30_000, 30_000);
    }
    let whost = wide(host);
    let conn = unsafe { WinHttpConnect(session.0, PCWSTR(whost.as_ptr()), port, 0) };
    if conn.is_null() {
        return Err("WinHttpConnect failed".into());
    }
    let conn = HttpHandle(conn);
    let wtarget = wide(&target);
    let flags = if secure {
        WINHTTP_FLAG_SECURE
    } else {
        WINHTTP_OPEN_REQUEST_FLAGS(0)
    };
    let req = unsafe {
        WinHttpOpenRequest(
            conn.0,
            PCWSTR(w!("GET").as_ptr()),
            PCWSTR(wtarget.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            flags,
        )
    };
    if req.is_null() {
        return Err("WinHttpOpenRequest failed".into());
    }
    let req = HttpHandle(req);
    // Follow redirects (GitHub releases, CDNs, signed URLs, ...).
    let redirect: u32 = WINHTTP_OPTION_REDIRECT_POLICY_ALWAYS;
    unsafe {
        let _ = WinHttpSetOption(
            Some(req.0),
            WINHTTP_OPTION_REDIRECT_POLICY,
            Some(&redirect.to_ne_bytes()),
        );
    }

    let mut headers = String::new();
    headers.push_str("Accept-Encoding: identity\r\n");
    headers.push_str("Accept: */*\r\n");
    if existing_initial > 0 {
        headers.push_str(&format!("Range: bytes={existing_initial}-\r\n"));
    }
    if !cookie_header.trim().is_empty() {
        if cookie_header.contains("\r\n") {
            // Extra request headers (Referer / User-Agent / Cookie) passed as one block.
            headers.push_str(cookie_header.trim_end());
            headers.push_str("\r\n");
        } else {
            headers.push_str(&format!("Cookie: {}\r\n", cookie_header.trim()));
        }
    }
    let hwide: Vec<u16> = headers.encode_utf16().collect();
    let _ = unsafe {
        WinHttpAddRequestHeaders(
            req.0,
            &hwide,
            WINHTTP_ADDREQ_FLAG_ADD | WINHTTP_ADDREQ_FLAG_REPLACE,
        )
    };

    match ctrl.load(Ordering::Relaxed) {
        CTRL_CANCEL => return Ok(Attempt::Canceled),
        CTRL_PAUSE => return Ok(Attempt::Paused),
        _ => {}
    }
    if unsafe { WinHttpSendRequest(req.0, None, None, 0, 0, 0) }.is_err() {
        return Err("WinHttpSendRequest failed".into());
    }
    if unsafe { WinHttpReceiveResponse(req.0, std::ptr::null_mut()) }.is_err() {
        return Err("WinHttpReceiveResponse failed".into());
    }
    let status = query_u32(req.0, WINHTTP_QUERY_STATUS_CODE).unwrap_or(0);
    if status == 416 && existing_initial > 0 {
        let known = shared.total.load(Ordering::Relaxed);
        if known > 0 && existing_initial >= known {
            return Ok(Attempt::Complete);
        }
        // Our partial file no longer matches the remote resource. Start over next attempt.
        let _ = fs::remove_file(temp);
        shared.received.store(0, Ordering::Relaxed);
        return Err("HTTP 416: restarting from zero".into());
    }
    if status != 200 && status != 206 {
        return Err(format!("HTTP {status}"));
    }

    let mut existing = existing_initial;
    if status == 206 {
        let cr = query_str(req.0, WINHTTP_QUERY_CONTENT_RANGE).unwrap_or_default();
        match parse_content_range_total(&cr) {
            Some((start, total)) => {
                if existing > 0 && start != existing {
                    let _ = fs::remove_file(temp);
                    shared.received.store(0, Ordering::Relaxed);
                    return Err(format!("Range mismatch (wanted {existing}, got {start})"));
                }
                if total > 0 {
                    shared.total.store(total, Ordering::Relaxed);
                }
            }
            None => {
                return Err("Missing Content-Range for 206 response".into());
            }
        }
    } else {
        // Full response: any previous partial bytes are discarded.
        existing = 0;
        let clen = query_u32(req.0, WINHTTP_QUERY_CONTENT_LENGTH).unwrap_or(0);
        shared.total.store(clen as u64, Ordering::Relaxed);
        shared.received.store(0, Ordering::Relaxed);
    }
    let total = shared.total.load(Ordering::Relaxed);
    if total > 0 && existing > total {
        let _ = fs::remove_file(temp);
        shared.received.store(0, Ordering::Relaxed);
        return Err("Local partial file is larger than remote resource".into());
    }
    let already_complete = total > 0 && existing >= total;
    if already_complete {
        return Ok(Attempt::Complete);
    }

    let mut file = if status == 200 {
        OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(temp)
            .map_err(|e| e.to_string())?
    } else {
        let mut f = OpenOptions::new()
            .create(true)
            .write(true)
            .open(temp)
            .map_err(|e| e.to_string())?;
        let len = f.metadata().map(|m| m.len()).unwrap_or(0);
        if len > existing {
            f.set_len(existing).map_err(|e| e.to_string())?;
        }
        f.seek(SeekFrom::Start(existing)).map_err(|e| e.to_string())?;
        f
    };
    shared.received.store(existing, Ordering::Relaxed);
    shared.status.store(ST_ACTIVE, Ordering::Relaxed);
    shared.retry_in_ms.store(0, Ordering::Relaxed);

    let mut buf = vec![0u8; 64 * 1024];
    let mut last_sync = Instant::now();
    let mut since_sync: u64 = 0;
    let mut received = existing;
    loop {
        match ctrl.load(Ordering::Relaxed) {
            CTRL_CANCEL => {
                let _ = file.flush();
                return Ok(Attempt::Canceled);
            }
            CTRL_PAUSE => {
                let _ = file.flush();
                let _ = file.sync_data();
                return Ok(Attempt::Paused);
            }
            _ => {}
        }
        let mut avail: u32 = 0;
        if unsafe { WinHttpQueryDataAvailable(req.0, &mut avail) }.is_err() {
            let _ = file.flush();
            return Err("WinHttpQueryDataAvailable failed".into());
        }
        if avail == 0 {
            break;
        }
        let to_read = avail.min(buf.len() as u32);
        let mut got: u32 = 0;
        if unsafe {
            WinHttpReadData(
                req.0,
                buf.as_mut_ptr() as *mut core::ffi::c_void,
                to_read,
                &mut got,
            )
        }
        .is_err()
        {
            let _ = file.flush();
            return Err("WinHttpReadData failed".into());
        }
        if got == 0 {
            break;
        }
        if let Err(e) = file.write_all(&buf[..got as usize]) {
            let _ = file.flush();
            return Err(format!("disk write failed: {e}"));
        }
        received += got as u64;
        since_sync += got as u64;
        shared.received.store(received, Ordering::Relaxed);
        if last_sync.elapsed() >= Duration::from_secs(1) || since_sync >= 4 * 1024 * 1024 {
            let _ = file.sync_data();
            last_sync = Instant::now();
            since_sync = 0;
        }
    }
    let _ = file.flush();
    let _ = file.sync_data();
    if total > 0 && received < total {
        return Err(format!("Connection closed early at {received}/{total} bytes"));
    }
    Ok(Attempt::Complete)
}

static FETCH_PROXY: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// When Rusta VPN is connected, Rust-side fetches (channel lists, cloning, media metadata) are
/// routed through Xray's local HTTP inbound. `None` restores automatic/system proxy handling.
pub fn set_fetch_proxy(proxy: Option<&str>) {
    if let Ok(mut g) = FETCH_PROXY.lock() {
        *g = proxy.map(|s| s.to_string());
    }
}

/// Small synchronous HTTP GET used for cloning pages/sites and Telegram channel fetches.
/// Uses WinHTTP automatic proxy detection (system proxy / transparent VPN) and follows redirects.
pub fn http_get(url: &str, extra_headers: &str, timeout_ms: u32, max_bytes: usize) -> Result<(u16, String, Vec<u8>), String> {
    let u = url::Url::parse(url).map_err(|_| "Invalid URL".to_string())?;
    let scheme = u.scheme();
    if scheme != "http" && scheme != "https" {
        return Err("Only http/https URLs are supported".into());
    }
    let host = u.host_str().ok_or_else(|| "URL has no host".to_string())?;
    let port = u.port_or_known_default().unwrap_or(if scheme == "https" { 443 } else { 80 });
    let mut target = u.path().to_string();
    if target.is_empty() { target.push('/'); }
    if let Some(q) = u.query() { target.push('?'); target.push_str(q); }
    let whost = wide(host);
    let wtarget = wide(&target);
    unsafe {
        let proxy = FETCH_PROXY.lock().ok().and_then(|g| g.clone());
        let (access, proxy_w, bypass_w) = if let Some(p) = proxy.as_ref() {
            (WINHTTP_ACCESS_TYPE_NAMED_PROXY, Some(wide(p)), Some(wide("<local>")))
        } else {
            (WINHTTP_ACCESS_TYPE_NO_PROXY, None, None)
        };
        let session = WinHttpOpen(
            agent_string(),
            access,
            proxy_w.as_ref().map(|v| PCWSTR(v.as_ptr())).unwrap_or(PCWSTR::null()),
            bypass_w.as_ref().map(|v| PCWSTR(v.as_ptr())).unwrap_or(PCWSTR::null()),
            0,
        );
        if session.is_null() { return Err("WinHttpOpen failed".into()); }
        let session = HttpHandle(session);
        let _ = WinHttpSetTimeouts(session.0, timeout_ms as i32, timeout_ms as i32, timeout_ms as i32, timeout_ms as i32 * 2);
        let conn = WinHttpConnect(session.0, PCWSTR(whost.as_ptr()), port, 0);
        if conn.is_null() { return Err("WinHttpConnect failed".into()); }
        let conn = HttpHandle(conn);
        let flags = if scheme == "https" { WINHTTP_FLAG_SECURE } else { WINHTTP_OPEN_REQUEST_FLAGS(0) };
        let req = WinHttpOpenRequest(conn.0, PCWSTR(w!("GET").as_ptr()), PCWSTR(wtarget.as_ptr()), PCWSTR::null(), PCWSTR::null(), std::ptr::null(), flags);
        if req.is_null() { return Err("WinHttpOpenRequest failed".into()); }
        let req = HttpHandle(req);
        let redirect: u32 = WINHTTP_OPTION_REDIRECT_POLICY_ALWAYS;
        let _ = WinHttpSetOption(Some(req.0), WINHTTP_OPTION_REDIRECT_POLICY, Some(&redirect.to_ne_bytes()));
        let mut headers = String::from("Accept: */*\r\nAccept-Encoding: identity\r\n");
        headers.push_str(extra_headers);
        if !headers.ends_with("\r\n") { headers.push_str("\r\n"); }
        let hwide: Vec<u16> = headers.encode_utf16().collect();
        let _ = WinHttpAddRequestHeaders(req.0, &hwide, WINHTTP_ADDREQ_FLAG_ADD | WINHTTP_ADDREQ_FLAG_REPLACE);
        if WinHttpSendRequest(req.0, None, None, 0, 0, 0).is_err() { return Err("WinHttpSendRequest failed".into()); }
        if WinHttpReceiveResponse(req.0, std::ptr::null_mut()).is_err() { return Err("WinHttpReceiveResponse failed".into()); }
        let status = query_u32(req.0, WINHTTP_QUERY_STATUS_CODE).unwrap_or(0) as u16;
        let ctype = query_str(req.0, WINHTTP_QUERY_CONTENT_TYPE).unwrap_or_default();
        let mut body = Vec::new();
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            let mut avail: u32 = 0;
            if WinHttpQueryDataAvailable(req.0, &mut avail).is_err() { break; }
            if avail == 0 { break; }
            let to_read = avail.min(buf.len() as u32);
            let mut got: u32 = 0;
            if WinHttpReadData(req.0, buf.as_mut_ptr() as *mut core::ffi::c_void, to_read, &mut got).is_err() { break; }
            if got == 0 { break; }
            let got = got as usize;
            if body.len() + got > max_bytes {
                return Err(format!("Response too large (limit {max_bytes} bytes)"));
            }
            body.extend_from_slice(&buf[..got]);
        }
        Ok((status, ctype, body))
    }
}
