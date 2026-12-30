use crate::download::PendingDownload;
use crate::engine;
use crate::model::FormState;
use crate::window::{
    with_window, BrowserWindow, PendingNewWindow, Tab, TabState, WM_APP_DOWNLOADS,
    WM_APP_OPEN_EXTERNAL,
};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::*;
use windows::core::{w, Interface, BOOL, PCWSTR, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::{IStream, STREAM_SEEK_SET};
use windows::Win32::UI::WindowsAndMessaging::*;

fn cotask_string(p: PWSTR) -> String {
    if p.is_null() {
        return String::new();
    }
    CoTaskMemPWSTR::from(p).to_string()
}

fn take_pwstr<F: FnOnce(*mut PWSTR) -> windows::core::Result<()>>(f: F) -> String {
    let mut p = PWSTR::null();
    if f(&mut p).is_ok() {
        cotask_string(p)
    } else {
        String::new()
    }
}


fn read_istream(stream: &IStream) -> windows::core::Result<Vec<u8>> {
    unsafe {
        let _ = stream.Seek(0, STREAM_SEEK_SET, None);
        let mut out = Vec::new();
        let mut buf = [0u8; 8192];
        loop {
            let mut got = 0u32;
            let hr = stream.Read(buf.as_mut_ptr() as *mut core::ffi::c_void, buf.len() as u32, Some(&mut got));
            if hr.is_err() { break; }
            if got == 0 {
                break;
            }
            out.extend_from_slice(&buf[..got as usize]);
            if out.len() > 4_000_000 {
                break;
            }
        }
        Ok(out)
    }
}

fn is_allowed_scheme(scheme: &str) -> bool {
    matches!(
        scheme,
        "" | "http" | "https" | "file" | "about" | "data" | "blob" | "view-source" | "chrome" | "edge" | "javascript"
    )
}

fn scheme_of(uri: &str) -> String {
    uri.split(':').next().unwrap_or("").to_ascii_lowercase()
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn pump_once() {
    let mut msg = MSG::default();
    unsafe {
        if PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).0 != 0 {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        } else {
            std::thread::sleep(Duration::from_millis(2));
        }
    }
}

/// Synchronous capture used during shutdown, pumping the UI message queue while waiting.
pub fn capture_sync(webview: &ICoreWebView2, timeout: Duration) -> Option<FormState> {
    let slot: Rc<RefCell<Option<Option<FormState>>>> = Rc::new(RefCell::new(None));
    let slot2 = slot.clone();
    let handler = ExecuteScriptCompletedHandler::create(Box::new(move |result, json| {
        let parsed = if result.is_ok() {
            crate::window::parse_capture_json(&json)
        } else {
            None
        };
        *slot2.borrow_mut() = Some(parsed);
        Ok(())
    }));
    let script = wide(engine::CAPTURE_EXPR);
    if unsafe { webview.ExecuteScript(PCWSTR(script.as_ptr()), &handler) }.is_err() {
        return None;
    }
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(v) = slot.borrow_mut().take() {
            return v;
        }
        if Instant::now() >= deadline {
            return None;
        }
        pump_once();
    }
}

pub fn backup_cookies_sync(webview: &ICoreWebView2, timeout: Duration) -> Option<Vec<engine::StoredCookie>> {
    let slot: Rc<RefCell<Option<Vec<engine::StoredCookie>>>> = Rc::new(RefCell::new(None));
    let slot2 = slot.clone();
    let handler = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |result, json| {
        if result.is_ok() {
            *slot2.borrow_mut() = engine::parse_cdp_cookies(&json);
        }
        Ok(())
    }));
    if unsafe { webview.CallDevToolsProtocolMethod(w!("Network.getAllCookies"), w!("{}"), &handler) }.is_err() {
        return None;
    }
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(v) = slot.borrow_mut().take() {
            return Some(v);
        }
        if Instant::now() >= deadline {
            return None;
        }
        pump_once();
    }
}

pub fn backup_cookies_async(hwnd_raw: isize, webview: ICoreWebView2) {
    let handler = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |result, json| {
        with_window(hwnd_raw, |app| {
            if result.is_ok() {
                if let Some(cookies) = engine::parse_cdp_cookies(&json) {
                    app.on_cookies_backed_up(cookies);
                    return;
                }
            }
            app.on_cookie_backup_failed();
        });
        Ok(())
    }));
    if unsafe { webview.CallDevToolsProtocolMethod(w!("Network.getAllCookies"), w!("{}"), &handler) }.is_err() {
        with_window(hwnd_raw, |app| app.on_cookie_backup_failed());
    }
}

pub(crate) fn attach_events(
    hwnd_raw: isize,
    tab_id: u64,
    gen: u64,
    controller: &ICoreWebView2Controller,
    webview: &ICoreWebView2,
) {
    let mut token: i64 = 0;

    // NavigationStarting
    let h = hwnd_raw;
    let handler = NavigationStartingEventHandler::create(Box::new(move |_sender, args| {
        if let Some(args) = args {
            let uri = take_pwstr(|p| unsafe { args.Uri(p) });
            let scheme = scheme_of(&uri);
            if !uri.is_empty() && !is_allowed_scheme(&scheme) {
                let _ = unsafe { args.SetCancel(true) };
                with_window(h, |app| {
                    app.pending_external = Some(uri.clone());
                    let _ = unsafe { PostMessageW(Some(app.hwnd), WM_APP_OPEN_EXTERNAL, WPARAM(0), LPARAM(0)) };
                });
                return Ok(());
            }
            with_window(h, |app| app.on_nav_starting(tab_id, gen, &uri));
        }
        Ok(())
    }));
    let _ = unsafe { webview.add_NavigationStarting(&handler, &mut token) };

    // SourceChanged
    let h = hwnd_raw;
    let handler = SourceChangedEventHandler::create(Box::new(move |sender, _args| {
        if let Some(wv) = sender {
            let uri = take_pwstr(|p| unsafe { wv.Source(p) });
            if !uri.is_empty() {
                with_window(h, |app| app.on_source_changed(tab_id, gen, &uri));
            }
        }
        Ok(())
    }));
    let _ = unsafe { webview.add_SourceChanged(&handler, &mut token) };

    // NavigationCompleted
    let h = hwnd_raw;
    let handler = NavigationCompletedEventHandler::create(Box::new(move |_sender, args| {
        if let Some(args) = args {
            let mut ok: BOOL = BOOL(0);
            let _ = unsafe { args.IsSuccess(&mut ok) };
            let mut status = COREWEBVIEW2_WEB_ERROR_STATUS_UNKNOWN;
            let _ = unsafe { args.WebErrorStatus(&mut status) };
            let report_failure = ok.0 == 0
                && status != COREWEBVIEW2_WEB_ERROR_STATUS_OPERATION_CANCELED;
            with_window(h, |app| app.on_nav_completed(tab_id, gen, ok.0 != 0, report_failure));
        }
        Ok(())
    }));
    let _ = unsafe { webview.add_NavigationCompleted(&handler, &mut token) };

    // DocumentTitleChanged
    let h = hwnd_raw;
    let handler = DocumentTitleChangedEventHandler::create(Box::new(move |sender, _args| {
        if let Some(wv) = sender {
            let title = take_pwstr(|p| unsafe { wv.DocumentTitle(p) });
            with_window(h, |app| app.on_title_changed(tab_id, gen, &title));
        }
        Ok(())
    }));
    let _ = unsafe { webview.add_DocumentTitleChanged(&handler, &mut token) };

    // HistoryChanged
    let h = hwnd_raw;
    let handler = HistoryChangedEventHandler::create(Box::new(move |sender, _args| {
        if let Some(wv) = sender {
            let mut back: BOOL = BOOL(0);
            let mut fwd: BOOL = BOOL(0);
            let _ = unsafe { wv.CanGoBack(&mut back) };
            let _ = unsafe { wv.CanGoForward(&mut fwd) };
            with_window(h, |app| app.on_history_changed(tab_id, gen, back.0 != 0, fwd.0 != 0));
        }
        Ok(())
    }));
    let _ = unsafe { webview.add_HistoryChanged(&handler, &mut token) };

    // NewWindowRequested
    let h = hwnd_raw;
    let handler = NewWindowRequestedEventHandler::create(Box::new(move |_sender, args| {
        if let Some(args) = args {
            with_window(h, |app| app.on_new_window_requested(tab_id, gen, args));
        }
        Ok(())
    }));
    let _ = unsafe { webview.add_NewWindowRequested(&handler, &mut token) };

    // WindowCloseRequested
    let h = hwnd_raw;
    let handler = WindowCloseRequestedEventHandler::create(Box::new(move |_sender, _args| {
        with_window(h, |app| app.on_window_close_requested(tab_id, gen));
        Ok(())
    }));
    let _ = unsafe { webview.add_WindowCloseRequested(&handler, &mut token) };

    // ContainsFullScreenElementChanged
    let h = hwnd_raw;
    let handler = ContainsFullScreenElementChangedEventHandler::create(Box::new(move |sender, _args| {
        if let Some(wv) = sender {
            let mut full: BOOL = BOOL(0);
            let _ = unsafe { wv.ContainsFullScreenElement(&mut full) };
            with_window(h, |app| app.on_fullscreen_changed(tab_id, gen, full.0 != 0));
        }
        Ok(())
    }));
    let _ = unsafe { webview.add_ContainsFullScreenElementChanged(&handler, &mut token) };

    // ProcessFailed
    let h = hwnd_raw;
    let handler = ProcessFailedEventHandler::create(Box::new(move |_sender, args| {
        if let Some(args) = args {
            let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED;
            let _ = unsafe { args.ProcessFailedKind(&mut kind) };
            with_window(h, |app| app.on_process_failed(tab_id, gen, kind));
        }
        Ok(())
    }));
    let _ = unsafe { webview.add_ProcessFailed(&handler, &mut token) };

    // WebMessageReceived (checkpoint state from our injected helper)
    let h = hwnd_raw;
    let handler = WebMessageReceivedEventHandler::create(Box::new(move |_sender, args| {
        if let Some(args) = args {
            let mut p = PWSTR::null();
            if unsafe { args.TryGetWebMessageAsString(&mut p) }.is_ok() {
                let msg = cotask_string(p);
                with_window(h, |app| app.on_web_message(tab_id, gen, &msg));
            }
        }
        Ok(())
    }));
    let _ = unsafe { webview.add_WebMessageReceived(&handler, &mut token) };

    // DownloadStarting
    let h = hwnd_raw;
    let handler = DownloadStartingEventHandler::create(Box::new(move |sender, args| {
        if let Some(args) = args {
            with_window(h, |app| app.on_download_starting(sender, args));
        }
        Ok(())
    }));
    if let Ok(w4) = webview.cast::<ICoreWebView2_4>() {
        let _ = unsafe { w4.add_DownloadStarting(&handler, &mut token) };
    }

    // Full ad/tracker blocker: every http(s) request is checked against the bundled uBO/EasyList/
    // PersianBlocker filter set. Cosmetic rules are injected separately on navigation.
    let filters = ["http://*", "https://*"];
    if let Ok(w22) = webview.cast::<ICoreWebView2_22>() {
        for pat in &filters {
            let wp = wide(pat);
            let _ = unsafe {
                w22.AddWebResourceRequestedFilterWithRequestSourceKinds(
                    PCWSTR(wp.as_ptr()),
                    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
                    COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL,
                )
            };
        }
    } else {
        for pat in &filters {
            let wp = wide(pat);
            let _ = unsafe {
                webview.AddWebResourceRequestedFilter(
                    PCWSTR(wp.as_ptr()),
                    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
                )
            };
        }
    }
    let adblock_handler = WebResourceRequestedEventHandler::create(Box::new(move |_sender, args| {
        if let Some(args) = args {
            if crate::window::current_settings().adblock {
                if let Ok(req) = unsafe { args.Request() } {
                    let url = take_pwstr(|p| unsafe { req.Uri(p) });
                    let mut ctx = COREWEBVIEW2_WEB_RESOURCE_CONTEXT_OTHER;
                    let _ = unsafe { args.ResourceContext(&mut ctx) };
                    let req_type = match ctx {
                        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT => "document",
                        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_STYLESHEET => "stylesheet",
                        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_IMAGE => "image",
                        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_MEDIA => "media",
                        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FONT => "font",
                        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_SCRIPT => "script",
                        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_XMLHTTPREQUEST => "xmlhttprequest",
                        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_WEBSOCKET => "websocket",
                        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_MANIFEST => "other",
                        _ => "other",
                    };
                    let mut source = String::new();
                    with_window(hwnd_raw, |app| {
                        source = app.document_url_for_tab(tab_id).unwrap_or_default();
                    });
                    if crate::adblock::check(&url, &source, req_type, "GET") {
                        if let Ok(Some(env)) = engine::environment() {
                            if let Ok(resp) = unsafe {
                                env.CreateWebResourceResponse(None, 403, w!("Blocked"), PCWSTR::null())
                            } {
                                let _ = unsafe { args.SetResponse(&resp) };
                            }
                        }
                    }
                }
            }
        }
        Ok(())
    }));
    let _ = unsafe { webview.add_WebResourceRequested(&adblock_handler, &mut token) };

    // Accelerator keys while the page has focus.
    let h = hwnd_raw;
    let handler = AcceleratorKeyPressedEventHandler::create(Box::new(move |_sender, args| {
        if let Some(args) = args {
            let mut kind = COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN;
            let _ = unsafe { args.KeyEventKind(&mut kind) };
            if kind == COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN || kind == COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN {
                let mut vk: u32 = 0;
                let _ = unsafe { args.VirtualKey(&mut vk) };
                let ctrl = unsafe { (windows::Win32::UI::Input::KeyboardAndMouse::GetKeyState(windows::Win32::UI::Input::KeyboardAndMouse::VK_CONTROL.0 as i32) as u16 & 0x8000) != 0 };
                let shift = unsafe { (windows::Win32::UI::Input::KeyboardAndMouse::GetKeyState(windows::Win32::UI::Input::KeyboardAndMouse::VK_SHIFT.0 as i32) as u16 & 0x8000) != 0 };
                let alt = unsafe { (windows::Win32::UI::Input::KeyboardAndMouse::GetKeyState(windows::Win32::UI::Input::KeyboardAndMouse::VK_MENU.0 as i32) as u16 & 0x8000) != 0 };
                let mut handled = false;
                with_window(h, |app| {
                    handled = app.on_shortcut(vk, ctrl, shift, alt);
                });
                if handled {
                    let _ = unsafe { args.SetHandled(true) };
                }
            }
        }
        Ok(())
    }));
    let _ = unsafe { controller.add_AcceleratorKeyPressed(&handler, &mut token) };
}

impl BrowserWindow {
    pub(crate) fn on_nav_starting(&mut self, tab_id: u64, gen: u64, uri: &str) {
        let Some(i) = self.tab_index_by_id(tab_id) else { return };
        if self.tabs[i].gen != gen || self.tabs[i].state == TabState::Error {
            return;
        }
        let uri = if uri.is_empty() { "about:blank".to_string() } else { uri.to_string() };
        if i == self.active && self.tabs[i].url != uri {
            // A new document: old form/scroll state no longer applies.
            let t = &mut self.tabs[i];
            t.form_state = None;
            t.form_blob = None;
            t.needs_restore = false;
            t.protected = false;
            t.sx = 0.0;
            t.sy = 0.0;
        }
        {
            let t = &mut self.tabs[i];
            t.url = uri.clone();
            t.loading = true;
            t.can_back = false;
            t.can_forward = false;
            t.error = None;
            if t.title.is_empty() || t.state == TabState::Cold || t.state == TabState::Creating {
                t.title = crate::window::url_title(&uri);
            }
        }
        if i == self.active {
            if let Some(t) = self.tabs.get_mut(i) {
                t.state = TabState::Live;
            }
            self.update_omnibox_text();
            self.update_window_title();
            self.invalidate();
        }
        self.persist_async();
    }

    pub(crate) fn on_source_changed(&mut self, tab_id: u64, gen: u64, uri: &str) {
        let Some(i) = self.tab_index_by_id(tab_id) else { return };
        if self.tabs[i].gen != gen {
            return;
        }
        if self.tabs[i].url != uri {
            self.tabs[i].url = uri.to_string();
            self.tabs[i].favicon = None;
            if i == self.active {
                self.update_omnibox_text();
                self.update_window_title();
            }
            self.persist_async();
        }
        self.inject_adblock(i);
        self.inject_page_helpers(i);
    }

    pub(crate) fn inject_page_helpers(&mut self, idx: usize) {
        let Some(t) = self.tabs.get_mut(idx) else { return };
        if !t.is_web() || t.webview.is_none() {
            return;
        }
        let nonce = t.ensure_nonce();
        let enabled = !self.is_private && crate::window::current_settings().save_passwords;
        let script = crate::script::helper_script(&nonce, enabled);
        self.inject_js(idx, &script);
    }

    fn offer_saved_passwords(&mut self, idx: usize) {
        if self.is_private || !crate::window::current_settings().save_passwords {
            return;
        }
        let Some(t) = self.tabs.get(idx) else { return };
        if !t.is_web() || !t.url.starts_with("http") {
            return;
        }
        let Ok(u) = url::Url::parse(&t.url) else { return };
        let origin = match u.port() {
            Some(p) => format!("{}://{}:{p}", u.scheme(), u.host_str().unwrap_or("")),
            None => format!("{}://{}", u.scheme(), u.host_str().unwrap_or("")),
        };
        let entries = crate::passwords::summaries_for(&origin);
        if entries.is_empty() {
            return;
        }
        if self.pw_prompted.get(&t.id).map(|x| x == &origin).unwrap_or(false) {
            return;
        }
        self.pw_prompted.insert(t.id, origin);
        let payload = serde_json::json!({
            "title": format!("Saved login for {}", u.host_str().unwrap_or("this site")),
            "entries": entries.iter().map(|e| serde_json::json!({"username": e.username})).collect::<Vec<_>>(),
        });
        let js = format!(
            "try{{window.__rustaPwPrompt&&window.__rustaPwPrompt('fill', {})}}catch(e){{}}",
            payload
        );
        self.inject_js(idx, &js);
    }

    pub(crate) fn document_url_for_tab(&self, tab_id: u64) -> Option<String> {
        self.tab_index_by_id(tab_id)
            .and_then(|i| self.tabs.get(i))
            .map(|t| t.url.clone())
    }

    pub(crate) fn inject_adblock(&mut self, idx: usize) {
        if self.is_private || !crate::window::current_settings().adblock {
            return;
        }
        let Some(t) = self.tabs.get_mut(idx) else { return };
        if !t.is_web() {
            return;
        }
        let Some(w) = t.webview.clone() else { return };
        if t.url.is_empty() || !t.url.starts_with("http") {
            return;
        }
        let nonce = t.ensure_nonce();
        let url = t.url.clone();
        let script = crate::adblock::cosmetic_script(&url, &nonce);
        if script.is_empty() {
            return;
        }
        let wscript = wide(&script);
        let handler = ExecuteScriptCompletedHandler::create(Box::new(|_result, _json| Ok(())));
        let _ = unsafe { w.ExecuteScript(PCWSTR(wscript.as_ptr()), &handler) };
    }

    pub(crate) fn cleanup_adblock(&mut self, idx: usize) {
        let Some(t) = self.tabs.get(idx) else { return };
        let Some(w) = t.webview.clone() else { return };
        let script = wide(&crate::adblock::cleanup_script());
        let handler = ExecuteScriptCompletedHandler::create(Box::new(|_result, _json| Ok(())));
        let _ = unsafe { w.ExecuteScript(PCWSTR(script.as_ptr()), &handler) };
    }

    pub(crate) fn inject_js(&self, idx: usize, script: &str) {
        let Some(w) = self.tabs.get(idx).and_then(|t| t.webview.clone()) else { return };
        let ws = wide(script);
        let handler = ExecuteScriptCompletedHandler::create(Box::new(|_result, _json| Ok(())));
        let _ = unsafe { w.ExecuteScript(PCWSTR(ws.as_ptr()), &handler) };
    }

    pub(crate) fn on_nav_completed(&mut self, tab_id: u64, gen: u64, success: bool, report_failure: bool) {
        let Some(i) = self.tab_index_by_id(tab_id) else { return };
        if self.tabs[i].gen != gen || self.tabs[i].state == TabState::Error {
            return;
        }
        self.tabs[i].loading = false;
        if !success {
            if report_failure {
                let host = crate::window::url_title(&self.tabs[i].url);
                let t = &mut self.tabs[i];
                t.state = TabState::Error;
                t.favicon = None;
                t.error = Some(format!(
                    "Rusta couldn't open {host}.\nCheck your connection or VPN, then try again."
                ));
                if i == self.active {
                    self.update_window_title();
                    self.enforce_active_webview();
                    self.invalidate();
                }
                self.persist_async();
            }
            return;
        }
        if success && self.tabs[i].needs_restore {
            if let Some(state) = self.tabs[i].form_state.clone() {
                self.apply_restore(i, &state);
            }
            self.tabs[i].needs_restore = false;
        }
        if success {
            self.inject_adblock(i);
            self.inject_page_helpers(i);
            if !self.is_private {
                self.offer_saved_passwords(i);
            }
            self.record_history_for_tab(i);
            self.request_favicon(i);
        }
        if i == self.active {
            self.invalidate();
        }
        self.persist_async();
    }

    fn apply_restore(&mut self, idx: usize, state: &FormState) {
        let Some(w) = self.tabs.get(idx).and_then(|t| t.webview.clone()) else { return };
        let script = wide(&engine::restore_script(state));
        let handler = ExecuteScriptCompletedHandler::create(Box::new(|_result, _json| Ok(())));
        let _ = unsafe { w.ExecuteScript(PCWSTR(script.as_ptr()), &handler) };
    }

    pub(crate) fn on_title_changed(&mut self, tab_id: u64, gen: u64, title: &str) {
        let Some(i) = self.tab_index_by_id(tab_id) else { return };
        if self.tabs[i].gen != gen {
            return;
        }
        let t = title.trim().chars().take(200).collect::<String>();
        if t.is_empty() || self.tabs[i].title == t {
            return;
        }
        self.tabs[i].title = t;
        self.request_favicon(i);
        if i == self.active {
            self.update_window_title();
            self.invalidate();
        }
        self.persist_async();
    }

    pub(crate) fn on_history_changed(&mut self, tab_id: u64, gen: u64, back: bool, fwd: bool) {
        let Some(i) = self.tab_index_by_id(tab_id) else { return };
        if self.tabs[i].gen != gen {
            return;
        }
        self.tabs[i].can_back = back;
        self.tabs[i].can_forward = fwd;
        if i == self.active {
            self.invalidate();
        }
    }

    pub(crate) fn on_fullscreen_changed(&mut self, tab_id: u64, gen: u64, full: bool) {
        let Some(i) = self.tab_index_by_id(tab_id) else { return };
        if self.tabs[i].gen != gen || i != self.active {
            return;
        }
        self.set_fullscreen(full);
    }

    pub(crate) fn on_new_window_requested(
        &mut self,
        _tab_id: u64,
        _gen: u64,
        args: ICoreWebView2NewWindowRequestedEventArgs,
    ) {
        let Ok(deferral) = (unsafe { args.GetDeferral() }) else { return };
        let uri = take_pwstr(|p| unsafe { args.Uri(p) });
        let scheme = scheme_of(&uri);
        if !is_allowed_scheme(&scheme) {
            let _ = unsafe { args.SetHandled(true) };
            unsafe {
                deferral.Complete();
            }
            if !uri.is_empty() {
                self.pending_external = Some(uri);
                unsafe {
                    let _ = PostMessageW(Some(self.hwnd), WM_APP_OPEN_EXTERNAL, WPARAM(0), LPARAM(0));
                }
            }
            return;
        }
        let tick = self.tick_now();
        let mut t = Tab::new_web(if uri.is_empty() { "about:blank" } else { &uri }, false, None);
        t.title = if uri.is_empty() { "New Tab".into() } else { crate::window::url_title(&uri) };
        t.state = TabState::Cold;
        t.loading = true;
        t.last_used = tick;
        t.pending_new_window = Some(PendingNewWindow { deferral, args });
        self.tabs.push(t);
        let idx = self.tabs.len() - 1;
        self.select_tab(idx);
    }

    pub(crate) fn on_window_close_requested(&mut self, tab_id: u64, gen: u64) {
        let Some(i) = self.tab_index_by_id(tab_id) else { return };
        if self.tabs[i].gen == gen {
            self.close_tab(i);
        }
    }

    pub(crate) fn on_process_failed(&mut self, tab_id: u64, gen: u64, kind: COREWEBVIEW2_PROCESS_FAILED_KIND) {
        let Some(i) = self.tab_index_by_id(tab_id) else { return };
        if self.tabs[i].gen != gen {
            return;
        }
        let msg = match kind {
            COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED => {
                "The page's renderer stopped unexpectedly. Reload to restore this tab."
            }
            COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_UNRESPONSIVE => {
                "The page stopped responding. Reload to restore this tab."
            }
            COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED => {
                "The browser engine stopped unexpectedly. Reload to restore this tab."
            }
            _ => "Something went wrong while rendering this page. Reload to restore this tab.",
        };
        let keep_restore = self.tabs[i].form_state.is_some();
        // Detach the failed controller (closing it is safe here; the error card is drawn natively).
        let ctrl = self.tabs[i].controller.take();
        self.tabs[i].webview = None;
        self.tabs[i].loading = false;
        self.tabs[i].can_back = false;
        self.tabs[i].can_forward = false;
        self.tabs[i].needs_restore = keep_restore;
        self.tabs[i].error = Some(msg.into());
        self.tabs[i].state = TabState::Error;
        if let Some(c) = ctrl {
            unsafe {
                let _ = c.Close();
            }
        }
        if i == self.active {
            self.layout_edits();
            self.invalidate();
        }
        self.persist_async();
    }


    pub(crate) fn request_favicon(&mut self, idx: usize) {
        let Some(tab) = self.tabs.get(idx) else { return };
        let Some(wv) = tab.webview.clone() else { return };
        let Ok(w15) = wv.cast::<ICoreWebView2_15>() else { return };
        let tab_id = tab.id;
        let gen = tab.gen;
        let hwnd_raw = self.hwnd.0 as isize;
        let handler = GetFaviconCompletedHandler::create(Box::new(move |result, stream| {
            if result.is_ok() {
                if let Some(st) = stream {
                    if let Ok(bytes) = read_istream(&st) {
                        crate::debug::log(&format!("favicon bytes={} tab={tab_id}", bytes.len()));
                        with_window(hwnd_raw, |app| app.set_tab_favicon(tab_id, gen, &bytes));
                    }
                }
            }
            Ok(())
        }));
        let _ = unsafe { w15.GetFavicon(COREWEBVIEW2_FAVICON_IMAGE_FORMAT_PNG, &handler) };
    }
    pub(crate) fn eval_js_sync(&mut self, idx: usize, expr: &str, timeout: Duration) -> Option<String> {
        let w = self.tabs.get(idx).and_then(|t| t.webview.clone())?;
        let (tx, rx) = channel::<Option<String>>();
        let handler = ExecuteScriptCompletedHandler::create(Box::new(move |_err, json| {
            let val = if json.is_empty() {
                None
            } else {
                // ExecuteScript returns a JSON-encoded value; unbox string results.
                serde_json::from_str::<String>(&json).ok().or(Some(json))
            };
            let _ = tx.send(val);
            Ok(())
        }));
        let script = wide(expr);
        if unsafe { w.ExecuteScript(PCWSTR(script.as_ptr()), &handler) }.is_err() {
            return None;
        }
        let deadline = Instant::now() + timeout;
        loop {
            if let Ok(v) = rx.try_recv() {
                return v;
            }
            if Instant::now() >= deadline {
                return None;
            }
            unsafe {
                let mut msg = MSG::default();
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
            std::thread::sleep(Duration::from_millis(8));
        }
    }

    pub(crate) fn on_web_message(&mut self, tab_id: u64, gen: u64, msg: &str) {
        #[derive(serde::Deserialize)]
        struct StateMsg {
            rusta: String,
            #[serde(default)]
            state: Option<FormState>,
        }
        let Ok(m) = serde_json::from_str::<StateMsg>(msg) else { return };
        let Some(i) = self.tab_index_by_id(tab_id) else { return };
        if self.tabs[i].gen != gen {
            return;
        }
        let nonce = self.tabs[i].ensure_nonce();
        if m.rusta != nonce {
            return;
        }
        if let Some(state) = m.state {
            self.apply_captured_state(i, state, true);
            return;
        }
        // Adblock generic class/id bridge (cosmetic rules that depend on classes actually present
        // in the DOM). The nonce and tab generation tie the message to our injected script.
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(msg) {
            if let Some(ab) = v.get("ab") {
                let url = ab
                    .get("url")
                    .and_then(|x| x.as_str())
                    .filter(|u| u.starts_with("http"))
                    .unwrap_or("")
                    .to_string();
                let classes: Vec<String> = ab
                    .get("classes")
                    .and_then(|x| x.as_array())
                    .map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).take(700).collect())
                    .unwrap_or_default();
                let ids: Vec<String> = ab
                    .get("ids")
                    .and_then(|x| x.as_array())
                    .map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).take(300).collect())
                    .unwrap_or_default();
                // Only same-origin URLs are trusted for per-URL cosmetics.
                let base = self.tabs[i].url.clone();
                let use_url = match (url::Url::parse(&base), url::Url::parse(&url)) {
                    (Ok(a), Ok(b)) if a.host_str() == b.host_str() => url,
                    _ => base,
                };
                let css = crate::adblock::generic_css(&use_url, &classes, &ids);
                if !css.is_empty() {
                    let js = format!(
                        "try{{window.__rustaAbSetGeneric&&window.__rustaAbSetGeneric({})}}catch(e){{}}",
                        serde_json::to_string(&css).unwrap_or_else(|_| "\"\"".into())
                    );
                    self.inject_js(i, &js);
                }
            }
            if let Some(ctx) = v.get("ctx").cloned() {
                self.show_page_context_menu(tab_id, &ctx);
            }
            if let Some(pw) = v.get("pw").cloned() {
                self.handle_password_message(tab_id, &pw);
            }
        }
    }

    fn handle_password_message(&mut self, tab_id: u64, pw: &serde_json::Value) {
        if self.is_private || !crate::window::current_settings().save_passwords {
            return;
        }
        let Some(i) = self.tab_index_by_id(tab_id) else { return };
        let action = pw.get("action").and_then(|x| x.as_str()).unwrap_or("");
        match action {
            "capture" => {
                let origin = pw.get("origin").and_then(|x| x.as_str()).unwrap_or("");
                let Some(norm) = crate::passwords::normalize_origin(origin) else { return };
                // Bind to the actual tab origin so a forged message cannot save another site.
                let Ok(tab_u) = url::Url::parse(&self.tabs[i].url) else { return };
                let tab_origin = match tab_u.port() {
                    Some(p) => format!("{}://{}:{p}", tab_u.scheme(), tab_u.host_str().unwrap_or("")),
                    None => format!("{}://{}", tab_u.scheme(), tab_u.host_str().unwrap_or("")),
                };
                if norm != tab_origin {
                    return;
                }
                let username = pw.get("username").and_then(|x| x.as_str()).unwrap_or("").chars().take(200).collect::<String>();
                let password = pw.get("password").and_then(|x| x.as_str()).unwrap_or("").chars().take(1000).collect::<String>();
                if password.is_empty() {
                    return;
                }
                self.pending_pw.insert(
                    tab_id,
                    crate::window::PendingPassword { origin: norm, username: username.clone(), password },
                );
                let host = tab_u.host_str().unwrap_or("this site").to_string();
                let payload = serde_json::json!({"id": tab_id, "site": host, "username": username});
                let js = format!(
                    "try{{window.__rustaPwPrompt&&window.__rustaPwPrompt('save', {})}}catch(e){{}}",
                    payload
                );
                self.inject_js(i, &js);
            }
            "save_confirm" => {
                let id = pw.get("id").and_then(|x| x.as_u64()).unwrap_or(0);
                if id != tab_id {
                    return;
                }
                if let Some(p) = self.pending_pw.remove(&tab_id) {
                    if crate::passwords::save(&p.origin, &p.username, &p.password) {
                        self.show_notice("Password saved securely");
                    }
                }
            }
            "save_dismiss" => {
                let id = pw.get("id").and_then(|x| x.as_u64()).unwrap_or(0);
                if id == tab_id {
                    self.pending_pw.remove(&tab_id);
                }
            }
            "fill" => {
                let username = pw.get("username").and_then(|x| x.as_str()).unwrap_or("");
                let Ok(tab_u) = url::Url::parse(&self.tabs[i].url) else { return };
                let origin = pw.get("origin").and_then(|x| x.as_str()).unwrap_or("");
                let tab_origin = match tab_u.port() {
                    Some(p) => format!("{}://{}:{p}", tab_u.scheme(), tab_u.host_str().unwrap_or("")),
                    None => format!("{}://{}", tab_u.scheme(), tab_u.host_str().unwrap_or("")),
                };
                let Some(msg_origin) = crate::passwords::normalize_origin(origin) else { return };
                if msg_origin != tab_origin {
                    return;
                }
                if let Some((user, pass)) = crate::passwords::find(&tab_origin, Some(username)) {
                    let js = format!(
                        "try{{window.__rustaPwFill({}, {})}}catch(e){{}}",
                        serde_json::to_string(&user).unwrap_or_else(|_| "\"\"".into()),
                        serde_json::to_string(&pass).unwrap_or_else(|_| "\"\"".into()),
                    );
                    self.inject_js(i, &js);
                }
            }
            _ => {}
        }
    }

    pub(crate) fn on_download_starting(&mut self, sender: Option<ICoreWebView2>, args: ICoreWebView2DownloadStartingEventArgs) {
        let Ok(deferral) = (unsafe { args.GetDeferral() }) else { return };
        let Ok(op) = (unsafe { args.DownloadOperation() }) else {
            unsafe {
                let _ = deferral.Complete();
            }
            return;
        };
        let suggested = take_pwstr(|p| unsafe { args.ResultFilePath(p) });
        let url = take_pwstr(|p| unsafe { op.Uri(p) });
        let default_path = crate::window::default_download_path(&suggested);
        let managed = url.starts_with("http://") || url.starts_with("https://");
        self.download_seq += 1;
        let id = self.download_seq;
        let created_at = crate::model::now_unix();
        let pending = PendingDownload {
            id,
            deferral,
            args,
            op,
            url: url.clone(),
            default_path,
            cookie_header: String::new(),
            managed,
            created_at,
        };
        // Show the confirmation card immediately; cookies (if any) are attached asynchronously
        // while the user reviews the destination.
        self.enqueue_pending_download(pending);
        if managed {
            if let Some(wv) = sender {
                let hwnd_raw = self.hwnd.0 as isize;
                let url_for_cb = url.clone();
                let handler = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |result, json| {
                    if result.is_ok() {
                        if let Some(cookies) = engine::parse_cdp_cookies(&json) {
                            let header = cookie_header_for(&url_for_cb, &cookies);
                            if !header.is_empty() {
                                with_window(hwnd_raw, |app| app.set_download_cookie(id, header));
                            }
                        }
                    }
                    Ok(())
                }));
                let _ = unsafe {
                    wv.CallDevToolsProtocolMethod(w!("Network.getAllCookies"), w!("{}"), &handler)
                };
            }
        }
    }
    pub(crate) fn enqueue_pending_download(&mut self, p: PendingDownload) {
        self.pending_downloads.push(p);
        unsafe {
            let _ = PostMessageW(Some(self.hwnd), WM_APP_DOWNLOADS, WPARAM(0), LPARAM(0));
        }
    }

    pub(crate) fn process_download_queue(&mut self) {
        if self.closing || self.overlay != crate::overlay::Overlay::None || self.pending_downloads.is_empty() {
            return;
        }
        let p = self.pending_downloads.remove(0);
        self.open_confirm_download(p);
    }
}

pub(crate) fn cookie_header_for(url: &str, cookies: &[engine::StoredCookie]) -> String {
    let Ok(u) = url::Url::parse(url) else {
        return String::new();
    };
    let host = u.host_str().unwrap_or("").to_ascii_lowercase();
    let req_path = u.path();
    let secure = u.scheme() == "https";
    let now = crate::model::now_unix() as f64;
    let mut parts: Vec<String> = Vec::new();
    let mut total_len = 0usize;
    for c in cookies {
        if c.name.is_empty() {
            continue;
        }
        let dom = c.domain.trim_start_matches('.').to_ascii_lowercase();
        if dom.is_empty() {
            continue;
        }
        let host_ok = host == dom
            || (c.domain.starts_with('.') && host.ends_with(&dom) && host.len() > dom.len());
        if !host_ok {
            continue;
        }
        if c.secure && !secure {
            continue;
        }
        if c.expires > 0.0 && c.expires < now {
            continue;
        }
        let cpath = if c.path.is_empty() { "/" } else { c.path.as_str() };
        if !req_path.starts_with(cpath) {
            continue;
        }
        let pair = format!("{}={}", c.name, c.value);
        if total_len + pair.len() + 2 > 7000 {
            break;
        }
        total_len += pair.len() + 2;
        parts.push(pair);
    }
    parts.join("; ")
}

pub(crate) fn register_native_download_events(op: &ICoreWebView2DownloadOperation, dl_id: u64, hwnd_raw: isize) {
    let mut token: i64 = 0;
    let bytes = BytesReceivedChangedEventHandler::create(Box::new(move |sender, _args| {
        if let Some(op) = sender {
            native_download_update(hwnd_raw, dl_id, &op);
        }
        Ok(())
    }));
    let _ = unsafe { op.add_BytesReceivedChanged(&bytes, &mut token) };
    let state = StateChangedEventHandler::create(Box::new(move |sender, _args| {
        if let Some(op) = sender {
            native_download_update(hwnd_raw, dl_id, &op);
        }
        Ok(())
    }));
    let _ = unsafe { op.add_StateChanged(&state, &mut token) };
}

fn native_download_update(hwnd_raw: isize, id: u64, op: &ICoreWebView2DownloadOperation) {
    let mut rec: i64 = 0;
    let mut total: i64 = 0;
    let mut state = COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS;
    let _ = unsafe { op.BytesReceived(&mut rec) };
    let _ = unsafe { op.TotalBytesToReceive(&mut total) };
    let _ = unsafe { op.State(&mut state) };
    let finished = state == COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED;
    let interrupted = state == COREWEBVIEW2_DOWNLOAD_STATE_INTERRUPTED;
    with_window(hwnd_raw, |app| {
        app.apply_native_progress(id, rec.max(0) as u64, total.max(0) as u64, finished, interrupted);
    });
}


pub(crate) fn handle_controller_ready(
    app: &mut BrowserWindow,
    tab_id: u64,
    generation: u64,
    result: std::result::Result<(), String>,
    pair: Option<(ICoreWebView2Controller, ICoreWebView2)>,
) {
    let Some(i) = app.tab_index_by_id(tab_id) else {
        if let Some((c, _)) = pair {
            unsafe {
                let _ = c.Close();
            }
        }
        return;
    };
    if app.tabs[i].gen != generation || app.tabs[i].state != TabState::Creating {
        if let Some((c, _)) = pair {
            unsafe {
                let _ = c.Close();
            }
        }
        return;
    }
    let (controller, webview) = match (result, pair) {
        (Ok(()), Some(pair)) => pair,
        (Err(e), _) => {
            if let Some(pn) = app.tabs[i].pending_new_window.take() {
                let _ = unsafe {
                    pn.args.SetHandled(true);
                    pn.deferral.Complete();
                };
            }
            app.tabs[i].state = TabState::Error;
            app.tabs[i].error = Some(format!("The page could not be opened.\n{e}"));
            app.tabs[i].loading = false;
            if i == app.active {
                app.layout_edits();
                app.invalidate();
            }
            return;
        }
        _ => {
            app.tabs[i].state = TabState::Error;
            app.tabs[i].error = Some("The page could not be opened.".into());
            return;
        }
    };

    attach_events(app.hwnd.0 as isize, tab_id, generation, &controller, &webview);

    let pending_new = app.tabs[i].pending_new_window.take();
    app.tabs[i].controller = Some(controller.clone());
    app.tabs[i].webview = Some(webview.clone());
    app.tabs[i].state = TabState::Live;
    app.tabs[i].error = None;

    if let Some(pn) = pending_new {
        let _ = unsafe {
            pn.args.SetNewWindow(&webview);
            pn.args.SetHandled(true);
            pn.deferral.Complete();
        };
        if i == app.active {
            app.layout_edits();
        }
        app.enforce_active_webview();
        app.enforce_warm_cap();
        app.persist_async();
        app.invalidate();
        return;
    }

    // Restore session cookies once before the first normal navigation of this process.
    if !app.is_private && !app.cookies_restored {
        app.cookies_restored = true;
        if let Some(blob) = app.cookie_blob.clone() {
            let _ = engine::restore_session_cookies(&webview, &blob);
        }
    }

    let mut target = app.tabs[i].url.clone();
    if let Some(pending) = app.tabs[i].pending_url.take() {
        if !pending.is_empty() {
            target = pending;
        }
    }
    if target.is_empty() {
        target = "about:blank".into();
    }
    app.tabs[i].url = target.clone();
    app.tabs[i].loading = true;

    let is_active = i == app.active;
    app.enforce_active_webview();
    if is_active {
        app.layout_edits();
        app.update_omnibox_text();
        app.update_window_title();
        app.focus_page();
    }
    let wt = wide(&target);
    let _ = unsafe { webview.Navigate(PCWSTR(wt.as_ptr())) };
    app.invalidate();
    app.enforce_warm_cap();
    app.persist_async();
}

pub(crate) fn controller_ready_callback(
    hwnd_raw: isize,
    tab_id: u64,
    generation: u64,
    result: std::result::Result<(), String>,
    pair: Option<(ICoreWebView2Controller, ICoreWebView2)>,
) {
    with_window(hwnd_raw, |app| {
        handle_controller_ready(app, tab_id, generation, result, pair);
    });
}
