use crate::model::{decrypt_json, FormState};
use crate::store::{bin_dir, webview_data_dir};
use crate::window::WM_APP_ENV_READY;
use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use std::ffi::c_void;
use std::fs;
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::*;
use windows::core::{Interface, HRESULT, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

const LOADER_BYTES: &[u8] = include_bytes!("../assets/WebView2Loader.dll");

pub const CAPTURE_EXPR: &str = "(function(){try{return (window.__rustaCapture?window.__rustaCapture():null)}catch(e){return null}})()";

pub const STATE_SCRIPT: &str = r#"(function(){
if (window.top !== window) return;
var NONCE = "__NONCE__";
function isEditableTop(el){ if(!el || !el.isContentEditable) return false; var p=el.parentElement; return !(p && p.isContentEditable); }
function fieldKey(el){
  if (el.id) return 'id:'+el.id;
  var tag=(el.tagName||'').toLowerCase();
  var type=(el.type||tag).toLowerCase();
  var name=el.name||'';
  var all=document.querySelectorAll('input,textarea,select');
  if (name) {
    var scope='doc';
    if (el.form) {
      if (el.form.id) scope='f:'+el.form.id;
      else if (el.form.name) scope='fn:'+el.form.name;
      else scope='fi:'+Array.prototype.indexOf.call(document.forms, el.form);
    }
    var same=0, idx=0;
    for (var i=0;i<all.length;i++) {
      var x=all[i];
      if ((x.name||'')===name && ((x.type||x.tagName.toLowerCase())===type)) { if (x===el) idx=same; same++; }
    }
    return scope+'|n:'+name+'|t:'+type+'|i:'+idx;
  }
  if (tag==='input' || tag==='textarea' || tag==='select') {
    var list=[]; for (var j=0;j<all.length;j++){ if(!(all[j].id||all[j].name)) list.push(all[j]); }
    var formIdx=el.form?Array.prototype.indexOf.call(document.forms, el.form):-1;
    return 'pos:'+formIdx+':'+type+':'+list.indexOf(el);
  }
  var ces=document.querySelectorAll('[contenteditable]'); var ci=-1;
  for (var c=0;c<ces.length;c++){ if(ces[c]===el){ci=c;break;} }
  return 'ce:'+ci;
}
function detectProtected(){
  try {
    var ce=document.querySelectorAll('[contenteditable]');
    for (var i=0;i<ce.length;i++){ if (ce[i].isContentEditable && (ce[i].innerText||'').trim()) return true; }
    var files=document.querySelectorAll('input[type=file]');
    for (var f=0;f<files.length;f++){ if (files[f].files && files[f].files.length>0) return true; }
    var media=document.querySelectorAll('video,audio');
    for (var m=0;m<media.length;m++){ try { if (media[m].srcObject) return true; } catch(e){} }
  } catch(e){}
  return false;
}
function collect(){
  var out={sx: Math.round(window.scrollX||0), sy: Math.round(window.scrollY||0), fields: [], protected: detectProtected()};
  var els=document.querySelectorAll('input,textarea,select,[contenteditable]');
  var count=0;
  for (var i=0;i<els.length && count<80;i++){
    var el=els[i], tag=(el.tagName||'').toLowerCase();
    if (tag==='input') {
      var type=(el.type||'text').toLowerCase();
      if (['password','file','hidden','submit','button','reset','image'].indexOf(type)>=0) continue;
      var ac=(el.autocomplete||'').toLowerCase();
      if (ac.indexOf('cc-')>=0 || ac.indexOf('password')>=0 || ac.indexOf('one-time-code')>=0) continue;
      if (!el.name && !el.id) continue;
      if (type==='checkbox' || type==='radio') out.fields.push({k:fieldKey(el), t:type, c:!!el.checked, m:false, v:''});
      else out.fields.push({k:fieldKey(el), t:type, v:String(el.value||'').slice(0,20000), c:false, m:false});
      count++;
    } else if (tag==='textarea') {
      if (!el.name && !el.id) continue;
      out.fields.push({k:fieldKey(el), t:'textarea', v:String(el.value||'').slice(0,50000), c:false, m:false});
      count++;
    } else if (tag==='select') {
      if (!el.name && !el.id) continue;
      if (el.multiple) out.fields.push({k:fieldKey(el), t:'select', v:Array.from(el.selectedOptions).map(function(o){return o.value;}).slice(0,200), c:false, m:true});
      else out.fields.push({k:fieldKey(el), t:'select', v:String(el.value||''), c:false, m:false});
      count++;
    } else if (isEditableTop(el)) {
      var txt=(el.innerText||'').trim();
      if (!txt) continue;
      out.fields.push({k:fieldKey(el), t:'ce', v:txt.slice(0,50000), c:false, m:false});
      count++;
    }
  }
  return out;
}
window.__rustaCapture = collect;
var timer=0;
function schedule(){
  clearTimeout(timer);
  timer=setTimeout(function(){
    try { window.chrome.webview.postMessage(JSON.stringify({rusta:NONCE, state:collect()})); } catch(e){}
  }, 500);
}
document.addEventListener('input', schedule, true);
document.addEventListener('change', schedule, true);
window.addEventListener('scroll', schedule, {capture:true, passive:true});
})();"#;

pub fn state_script(nonce: &str) -> String {
    STATE_SCRIPT.replace("__NONCE__", nonce)
}

pub fn restore_script(state: &FormState) -> String {
    let json = serde_json::to_string(state).unwrap_or_else(|_| "{}".into());
    format!(
        r#"(function(){{
if (window.top !== window) return;
var f = {json};
if (!f || window.__rustaRestored) return;
window.__rustaRestored = true;
function fieldKey(el){{
  if (el.id) return 'id:'+el.id;
  var tag=(el.tagName||'').toLowerCase();
  var type=(el.type||tag).toLowerCase();
  var name=el.name||'';
  var all=document.querySelectorAll('input,textarea,select');
  if (name) {{
    var scope='doc';
    if (el.form) {{
      if (el.form.id) scope='f:'+el.form.id;
      else if (el.form.name) scope='fn:'+el.form.name;
      else scope='fi:'+Array.prototype.indexOf.call(document.forms, el.form);
    }}
    var same=0, idx=0;
    for (var i=0;i<all.length;i++) {{
      var x=all[i];
      if ((x.name||'')===name && ((x.type||x.tagName.toLowerCase())===type)) {{ if (x===el) idx=same; same++; }}
    }}
    return scope+'|n:'+name+'|t:'+type+'|i:'+idx;
  }}
  if (tag==='input' || tag==='textarea' || tag==='select') {{
    var list=[]; for (var j=0;j<all.length;j++){{ if(!(all[j].id||all[j].name)) list.push(all[j]); }}
    var formIdx=el.form?Array.prototype.indexOf.call(document.forms, el.form):-1;
    return 'pos:'+formIdx+':'+type+':'+list.indexOf(el);
  }}
  var ces=document.querySelectorAll('[contenteditable]'); var ci=-1;
  for (var c=0;c<ces.length;c++){{ if(ces[c]===el){{ci=c;break;}} }}
  return 'ce:'+ci;
}}
function fire(el, ev){{ try {{ el.dispatchEvent(new Event(ev, {{bubbles:true}})); }} catch(e){{}} }}
function setNative(el, prop, value){{
  try {{ var d=Object.getOwnPropertyDescriptor(Object.getPrototypeOf(el), prop); if (d && d.set) d.set.call(el, value); else el[prop]=value; }}
  catch(e){{ try {{ el[prop]=value; }} catch(e2){{}} }}
}}
var els=document.querySelectorAll('input,textarea,select,[contenteditable]');
var byKey={{}};
for (var i=0;i<els.length;i++){{ try {{ byKey[fieldKey(els[i])] = els[i]; }} catch(e){{}} }}
for (var fi=0; fi<(f.fields||[]).length; fi++) {{
  var fd=f.fields[fi]; if(!fd || !fd.k) continue;
  var el=byKey[fd.k]; if(!el) continue;
  try {{
    if (fd.t==='checkbox' || fd.t==='radio') {{
      if (el.type==='checkbox' || el.type==='radio') {{ if (el.checked !== !!fd.c) {{ el.checked=!!fd.c; fire(el,'change'); fire(el,'input'); }} }}
    }} else if (fd.t==='select') {{
      if (fd.m && Array.isArray(fd.v)) {{
        var wanted=fd.v;
        for (var oi=0; oi<el.options.length; oi++) el.options[oi].selected = wanted.indexOf(el.options[oi].value)>=0;
      }} else if (typeof fd.v==='string' && !el.multiple) {{
        var has=false; for (var oi2=0; oi2<el.options.length; oi2++) if (el.options[oi2].value===fd.v) has=true;
        if (has) el.value=fd.v;
      }}
      fire(el,'change'); fire(el,'input');
    }} else if (fd.t==='ce') {{
      if (!el.innerText.trim() && fd.v) {{ el.innerText=fd.v; fire(el,'input'); fire(el,'change'); }}
    }} else if (typeof fd.v==='string') {{
      if (el.value && el.value!==fd.v) continue;
      setNative(el,'value',fd.v);
      fire(el,'input'); fire(el,'change');
      try {{ el.dispatchEvent(new Event('blur')); }} catch(e){{}}
    }}
  }} catch(e){{}}
}}
var targetX=Number(f.sx)||0, targetY=Number(f.sy)||0;
var userScrolled=false, programmatic=false;
window.addEventListener('scroll', function(){{ if(!programmatic) userScrolled=true; }}, {{passive:true}});
if (targetX || targetY) {{
  var delays=[0, 200, 600, 1200];
  for (var di=0; di<delays.length; di++) {{
    setTimeout(function(){{
      if (userScrolled) return;
      programmatic=true;
      try {{ window.scrollTo(targetX, targetY); }} catch(e){{}}
      setTimeout(function(){{ programmatic=false; }}, 60);
    }}, delays[di]);
  }}
}}
}})()"#
    )
}

// ---------------------------------------------------------------------------
// Dynamic WebView2Loader + shared environment
// ---------------------------------------------------------------------------

type CreateEnvFn = unsafe extern "system" fn(PCWSTR, PCWSTR, *mut c_void, *mut c_void) -> HRESULT;

thread_local! {
    static LOADER: RefCell<Option<std::result::Result<usize, String>>> = const { RefCell::new(None) };
    static ENV: RefCell<EnvState> = const {
        RefCell::new(EnvState {
            env: None,
            error: None,
            creating: false,
            waiters: Vec::new(),
        })
    };
    static RESTORED: RefCell<bool> = const { RefCell::new(false) };
}

#[derive(Default)]
struct EnvState {
    env: Option<ICoreWebView2Environment>,
    error: Option<String>,
    creating: bool,
    waiters: Vec<isize>,
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn load_loader() -> std::result::Result<usize, String> {
    let dir = bin_dir();
    let _ = fs::create_dir_all(&dir);
    let path = dir.join("WebView2Loader.dll");
    let needs_write = match fs::read(&path) {
        Ok(existing) => existing != LOADER_BYTES,
        Err(_) => true,
    };
    if needs_write {
        let tmp = dir.join("WebView2Loader.dll.tmp");
        fs::write(&tmp, LOADER_BYTES).map_err(|e| format!("Could not unpack WebView2 loader: {e}"))?;
        let _ = fs::remove_file(&path);
        fs::rename(&tmp, &path).map_err(|e| format!("Could not install WebView2 loader: {e}"))?;
    }
    let w = wide(&path.to_string_lossy());
    let h = unsafe { LoadLibraryW(PCWSTR(w.as_ptr())) }
        .map_err(|e| format!("WebView2 loader could not be loaded: {e}"))?;
    Ok(h.0 as usize)
}

fn create_env_fn() -> std::result::Result<CreateEnvFn, String> {
    LOADER.with(|cell| {
        let mut b = cell.borrow_mut();
        if b.is_none() {
            *b = Some(load_loader());
        }
        match b.as_ref().unwrap() {
            Ok(h) => unsafe {
                let proc = GetProcAddress(
                    windows::Win32::Foundation::HMODULE(*h as *mut c_void),
                    windows::core::s!("CreateCoreWebView2EnvironmentWithOptions"),
                )
                .ok_or_else(|| "WebView2 loader entry point is missing".to_string())?;
                Ok(std::mem::transmute::<unsafe extern "system" fn() -> isize, CreateEnvFn>(proc))
            },
            Err(e) => Err(e.clone()),
        }
    })
}

/// Returns Some(env) if ready, None while creating, Err on failure.
pub fn environment() -> std::result::Result<Option<ICoreWebView2Environment>, String> {
    ENV.with(|e| {
        let e = e.borrow();
        if let Some(err) = &e.error {
            return Err(err.clone());
        }
        Ok(e.env.clone())
    })
}

pub fn request_environment(hwnd: HWND, force_error_notify: bool) {
    let state = ENV.with(|e| {
        let e = e.borrow();
        (e.env.is_some(), e.error.clone(), e.creating)
    });
    if state.0 || state.1.is_some() || state.2 {
        if !state.2 || force_error_notify {
            unsafe {
                let _ = PostMessageW(Some(hwnd), WM_APP_ENV_READY, WPARAM(0), LPARAM(0));
            }
        }
        if !state.2 {
            return;
        }
    }
    ENV.with(|e| e.borrow_mut().waiters.push(hwnd.0 as isize));
    let start_now = ENV.with(|e| {
        let mut e = e.borrow_mut();
        if e.creating || e.env.is_some() || e.error.is_some() {
            false
        } else {
            e.creating = true;
            true
        }
    });
    if !start_now {
        return;
    }

    let func = match create_env_fn() {
        Ok(f) => f,
        Err(err) => {
            finish_env_error(err);
            return;
        }
    };

    let _ = fs::create_dir_all(webview_data_dir());
    let udf = wide(&webview_data_dir().to_string_lossy());
    let options: CoreWebView2EnvironmentOptions = CoreWebView2EnvironmentOptions::default();
    unsafe {
        options.set_enable_tracking_prevention(false);
        options.set_are_browser_extensions_enabled(false);
        // Let Chromium use the GPU for compositing/rasterisation when it can. WebView2 still
        // falls back to software automatically on machines with no usable GPU.
        options.set_additional_browser_arguments(
            "--enable-quic --enable-gpu-rasterization --enable-zero-copy --enable-accelerated-video-decode --ignore-gpu-blocklist --enable-gpu-memory-buffer-video-frames --enable-features=CanvasOopRasterization,PlatformVideoDecoder --proxy-server=socks5://127.0.0.1:10808".into(),
        );
    }
    let options: ICoreWebView2EnvironmentOptions = options.into();
    let handler = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(
        move |result: windows::core::Result<()>, env: Option<ICoreWebView2Environment>| {
            match (result, env) {
                (Ok(()), Some(env)) => finish_env_ok(env),
                (Err(e), _) => finish_env_error(format!("WebView2 could not start: {e}")),
                _ => finish_env_error("WebView2 did not return an environment".into()),
            }
            Ok(())
        },
    ));
    let hr = unsafe {
        func(
            PCWSTR::null(),
            PCWSTR(udf.as_ptr()),
            options.as_raw(),
            handler.as_raw(),
        )
    };
    if hr.is_err() {
        finish_env_error(format!(
            "WebView2 runtime is missing or failed to start ({hr:?}). Install the WebView2 Evergreen Runtime."
        ));
    }
}

fn take_waiters() -> Vec<isize> {
    ENV.with(|e| {
        let mut e = e.borrow_mut();
        e.creating = false;
        std::mem::take(&mut e.waiters)
    })
}

fn finish_env_ok(env: ICoreWebView2Environment) {
    ENV.with(|e| e.borrow_mut().env = Some(env));
    for w in take_waiters() {
        unsafe {
            let _ = PostMessageW(Some(HWND(w as *mut c_void)), WM_APP_ENV_READY, WPARAM(1), LPARAM(0));
        }
    }
}

fn finish_env_error(err: String) {
    ENV.with(|e| e.borrow_mut().error = Some(err));
    for w in take_waiters() {
        unsafe {
            let _ = PostMessageW(Some(HWND(w as *mut c_void)), WM_APP_ENV_READY, WPARAM(0), LPARAM(0));
        }
    }
}

pub fn env_error() -> Option<String> {
    ENV.with(|e| e.borrow().error.clone())
}

pub fn mark_cookies_restored() -> bool {
    RESTORED.with(|r| {
        let mut r = r.borrow_mut();
        if *r {
            false
        } else {
            *r = true;
            true
        }
    })
}

pub fn create_controller(
    env: &ICoreWebView2Environment,
    hwnd: HWND,
    private: bool,
    tab_id: u64,
    generation: u64,
    bounds: RECT,
    inject_script: Option<String>,
    bg_argb: u32,
) {
    let hwnd_raw = hwnd.0 as isize;
    let env10: ICoreWebView2Environment10 = match env.cast() {
        Ok(e) => e,
        Err(e) => {
            crate::events::controller_ready_callback(hwnd_raw, tab_id, generation, Err(format!("{e}")), None);
            return;
        }
    };
    let options = match unsafe { env10.CreateCoreWebView2ControllerOptions() } {
        Ok(o) => o,
        Err(e) => {
            crate::events::controller_ready_callback(hwnd_raw, tab_id, generation, Err(format!("{e}")), None);
            return;
        }
    };
    unsafe {
        if let Err(e) = options.SetIsInPrivateModeEnabled(private) {
            crate::events::controller_ready_callback(hwnd_raw, tab_id, generation, Err(format!("{e}")), None);
            return;
        }
    }
    let handler = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(
        move |result: windows::core::Result<()>, controller: Option<ICoreWebView2Controller>| {
            match result {
                Ok(()) => once_controller_ready(
                    hwnd_raw,
                    tab_id,
                    generation,
                    controller,
                    bounds,
                    inject_script,
                    bg_argb,
                ),
                Err(e) => crate::events::controller_ready_callback(
                    hwnd_raw,
                    tab_id,
                    generation,
                    Err(format!("{e}")),
                    None,
                ),
            }
            Ok(())
        },
    ));
    if let Err(e) = unsafe { env10.CreateCoreWebView2ControllerWithOptions(hwnd, &options, &handler) }
    {
        crate::events::controller_ready_callback(hwnd_raw, tab_id, generation, Err(format!("{e}")), None);
    }
}

fn once_controller_ready(
    hwnd_raw: isize,
    tab_id: u64,
    generation: u64,
    controller: Option<ICoreWebView2Controller>,
    bounds: RECT,
    inject_script: Option<String>,
    bg_argb: u32,
) {
    let Some(controller) = controller else {
        crate::events::controller_ready_callback(
            hwnd_raw,
            tab_id,
            generation,
            Err("WebView2 returned no controller".into()),
            None,
        );
        return;
    };
    unsafe {
        let _ = controller.SetBounds(bounds);
        let _ = controller.SetIsVisible(true);
        let webview = controller.CoreWebView2();
        match webview {
            Ok(webview) => {
                if let Ok(c2) = controller.cast::<ICoreWebView2Controller2>() {
                    // Opaque page background matching Rusta's theme avoids a transparent/black
                    // flash between controller creation and the first painted frame.
                    let bg = COREWEBVIEW2_COLOR {
                        A: 255,
                        R: ((bg_argb >> 16) & 0xFF) as u8,
                        G: ((bg_argb >> 8) & 0xFF) as u8,
                        B: (bg_argb & 0xFF) as u8,
                    };
                    let _ = c2.SetDefaultBackgroundColor(bg);
                }
                if let Ok(settings) = webview.Settings() {
                    let _ = settings.SetAreDevToolsEnabled(false);
                    let _ = settings.SetAreDefaultContextMenusEnabled(true);
                    let _ = settings.SetAreDefaultScriptDialogsEnabled(true);
                    let _ = settings.SetIsStatusBarEnabled(false);
                    let _ = settings.SetIsZoomControlEnabled(true);
                    let _ = settings.SetIsBuiltInErrorPageEnabled(false);
                }
                if let Some(script) = inject_script {
                    let w = wide(&script);
                    let _ = webview.AddScriptToExecuteOnDocumentCreated(
                        PCWSTR(w.as_ptr()),
                        &AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(Box::new(
                            |_ok, _id| Ok(()),
                        )),
                    );
                }
                crate::events::controller_ready_callback(
                    hwnd_raw,
                    tab_id,
                    generation,
                    Ok(()),
                    Some((controller, webview)),
                );
            }
            Err(e) => {
                let _ = controller.Close();
                crate::events::controller_ready_callback(hwnd_raw, tab_id, generation, Err(format!("{e}")), None);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Cookies
// ---------------------------------------------------------------------------

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct StoredCookie {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub value: String,
    #[serde(default)]
    pub domain: String,
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub expires: f64,
    #[serde(default)]
    pub http_only: bool,
    #[serde(default)]
    pub secure: bool,
    #[serde(default)]
    pub session: bool,
    #[serde(default)]
    pub same_site: String,
}

#[derive(Deserialize)]
struct RawCdpCookies {
    #[serde(default)]
    cookies: Vec<StoredCookie>,
}

/// Parse the CDP `Network.getAllCookies` result into our cookie list.
pub fn parse_cdp_cookies(json: &str) -> Option<Vec<StoredCookie>> {
    let cdp: RawCdpCookies = serde_json::from_str(json).ok()?;
    Some(cdp.cookies)
}

/// Restore session cookies from an encrypted backup into the shared normal profile.
/// Persistent cookies are owned by Chromium's profile and are never overwritten here.
// ---------------------------------------------------------------------------
// Lightweight built-in ad/tracker blocker
// ---------------------------------------------------------------------------

/// Conservative list of ad-serving and tracking endpoints. Deliberately excludes first-party
/// CDNs and general-purpose script hosts so ordinary sites keep working.
const AD_PATTERNS: &[(&str, &str)] = &[
    ("doubleclick.net", ""),
    ("googlesyndication.com", ""),
    ("googleadservices.com", ""),
    ("google-analytics.com", ""),
    ("googletagservices.com", ""),
    ("adservice.google.com", ""),
    ("adsystem.com", ""),
    ("amazon-adsystem.com", ""),
    ("taboola.com", ""),
    ("outbrain.com", ""),
    ("criteo.com", ""),
    ("criteo.net", ""),
    ("scorecardresearch.com", ""),
    ("quantserve.com", ""),
    ("pubmatic.com", ""),
    ("rubiconproject.com", ""),
    ("openx.net", ""),
    ("adnxs.com", ""),
    ("casalemedia.com", ""),
    ("moatads.com", ""),
    ("imrworldwide.com", ""),
    ("2mdn.net", ""),
    ("adcolony.com", ""),
    ("applovin.com", ""),
    ("inmobi.com", ""),
    ("unityads.unity3d.com", ""),
    ("yektanet.com", ""),
    ("tapsell.ir", ""),
    ("adivery.com", ""),
    ("sibche.com", ""),
    ("clarity.ms", ""),
    ("hotjar.com", ""),
    ("mixpanel.com", ""),
    ("segment.io", ""),
    ("appsflyer.com", ""),
    ("adjust.com", ""),
    ("analytics.tiktok.com", ""),
    ("ads.tiktok.com", ""),
    ("facebook.com", "/tr"),
    ("connect.facebook.net", "/en_US/fbevents.js"),
    ("google.com", "/ads"),
    ("google.com", "/pagead"),
    ("youtube.com", "/pagead"),
    ("youtube.com", "/api/stats/ads"),
    ("an.yandex.ru", ""),
];

/// URI patterns registered with WebView2's WebResourceRequested filters. Using host-specific
/// filters means the callback only fires for matching ad/tracker requests, not every resource.
pub fn adblock_filter_patterns() -> Vec<String> {
    let mut out = Vec::new();
    for (domain, path) in AD_PATTERNS {
        for scheme in ["https", "http"] {
            for host in [format!("*.{domain}"), (*domain).to_string()] {
                out.push(format!("{scheme}://{host}{path}*"));
            }
        }
    }
    out
}

fn host_matches(host: &str, domain: &str) -> bool {
    host == domain || (host.len() > domain.len() && host.ends_with(domain) && host.as_bytes()[host.len() - domain.len() - 1] == b'.')
}

pub fn is_adblocked_url(url: &str) -> bool {
    let Ok(u) = url::Url::parse(url) else { return false };
    let host = u.host_str().unwrap_or("").to_ascii_lowercase();
    if host.is_empty() {
        return false;
    }
    let path = u.path();
    AD_PATTERNS.iter().any(|(domain, p)| {
        host_matches(&host, domain) && (p.is_empty() || path.starts_with(p) || path.to_ascii_lowercase().starts_with(p))
    })
}

pub fn restore_session_cookies(webview: &ICoreWebView2, blob: &str) -> usize {
    let Some(cookies): Option<Vec<StoredCookie>> = decrypt_json(blob) else {
        return 0;
    };
    let Ok(w2) = webview.cast::<ICoreWebView2_2>() else {
        return 0;
    };
    let Ok(cm) = (unsafe { w2.CookieManager() }) else {
        return 0;
    };
    let mut restored = 0usize;
    for c in cookies.into_iter().filter(|c| c.session) {
        if c.name.is_empty() || c.domain.is_empty() {
            continue;
        }
        let (name, value, domain, path) = (
            wide(&c.name),
            wide(&c.value),
            wide(&c.domain),
            wide(if c.path.is_empty() { "/" } else { &c.path }),
        );
        let cookie = unsafe {
            cm.CreateCookie(
                PCWSTR(name.as_ptr()),
                PCWSTR(value.as_ptr()),
                PCWSTR(domain.as_ptr()),
                PCWSTR(path.as_ptr()),
            )
        };
        let Ok(cookie) = cookie else { continue };
        unsafe {
            let _ = cookie.SetIsHttpOnly(c.http_only);
            let _ = cookie.SetIsSecure(c.secure);
            let ss = match c.same_site.to_ascii_lowercase().as_str() {
                "strict" => COREWEBVIEW2_COOKIE_SAME_SITE_KIND_STRICT,
                "none" => COREWEBVIEW2_COOKIE_SAME_SITE_KIND_NONE,
                "lax" => COREWEBVIEW2_COOKIE_SAME_SITE_KIND_LAX,
                _ => COREWEBVIEW2_COOKIE_SAME_SITE_KIND_NONE,
            };
            let _ = cookie.SetSameSite(ss);
            if c.expires > 0.0 {
                let _ = cookie.SetExpires(c.expires);
            }
            if cm.AddOrUpdateCookie(&cookie).is_ok() {
                restored += 1;
            }
        }
    }
    restored
}

