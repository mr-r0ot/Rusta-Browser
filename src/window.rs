use crate::dialogs;
use crate::engine;
use crate::gfx::{self, Align, FontKind, Gfx, Palette};
use crate::model::*;
use crate::download::{self, ActiveDownload, PendingDownload};
use crate::overlay::Overlay;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use crate::store::{self, StateStore};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::*;
use windows::core::{w, Interface, PCWSTR, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Memory::*;
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const WM_APP_ENV_READY: u32 = WM_APP + 1;
pub const WM_APP_EDIT_SUBMIT: u32 = WM_APP + 2;
pub const WM_APP_EDIT_CANCEL: u32 = WM_APP + 3;
pub const WM_APP_OPEN_EXTERNAL: u32 = WM_APP + 4;
pub const WM_APP_SHORTCUT: u32 = WM_APP + 5;
pub const WM_APP_DOWNLOADS: u32 = WM_APP + 6;
pub const WM_APP_TRAY: u32 = WM_APP + 7;
pub const WM_APP_OVERLAY_TAB: u32 = WM_APP + 8;
const TRAY_UID: u32 = 1;

pub(crate) const OVERLAY_SEARCH_EDIT: usize = 3;
pub(crate) const OVERLAY_HOME_EDIT: usize = 4;
pub(crate) const CONFIRM_PATH_EDIT: usize = 5;

const TIMER_COOKIES: usize = 1;
const TIMER_ANIM: usize = 2;
const WARM_CAP: usize = 2;
const TAB_ROW: f32 = 42.0;
const TOOLBAR_H: f32 = 46.0;

static G_STORE: OnceLock<StateStore> = OnceLock::new();

thread_local! {
    static G_SETTINGS: RefCell<Settings> = RefCell::new(Settings::default());
    static G_OPEN_WINDOWS: Cell<usize> = const { Cell::new(0) };
    static G_TAB_SEQ: Cell<u64> = const { Cell::new(0) };
}

pub fn init_store() -> bool {
    let store = StateStore::start(store::data_dir());
    G_STORE.set(store).is_ok()
}

fn global_store() -> Option<&'static StateStore> {
    G_STORE.get()
}

pub fn current_settings() -> Settings {
    G_SETTINGS.with(|s| s.borrow().clone())
}

pub fn set_current_settings(s: Settings) {
    G_SETTINGS.with(|g| *g.borrow_mut() = s);
}

fn new_tab_seq() -> u64 {
    G_TAB_SEQ.with(|s| {
        let v = s.get() + 1;
        s.set(v);
        v
    })
}

pub fn new_tab_id() -> u64 {
    let base = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64 % 1_000_000_000)
        .unwrap_or(1);
    base.saturating_mul(1000).wrapping_add(new_tab_seq())
}

fn system_prefers_dark() -> bool {
    unsafe {
        let mut val: u32 = 1;
        let mut size = std::mem::size_of::<u32>() as u32;
        let r = RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut val as *mut u32 as *mut c_void),
            Some(&mut size),
        );
        r.is_ok() && val == 0
    }
}

pub(crate) fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn hinst() -> Option<HINSTANCE> {
    unsafe { GetModuleHandleW(None).ok().map(|h| HINSTANCE(h.0)) }
}

/// Loads the embedded Rusta icon (resource id 1) at the requested size.
fn load_app_icon(cx: i32, cy: i32) -> HICON {
    unsafe {
        match LoadImageW(
            hinst(),
            PCWSTR::from_raw(1 as *const u16),
            IMAGE_ICON,
            cx.max(16),
            cy.max(16),
            LR_DEFAULTCOLOR,
        ) {
            Ok(h) => HICON(h.0),
            Err(_) => HICON::default(),
        }
    }
}

pub fn with_window<F: FnOnce(&mut BrowserWindow)>(hwnd_raw: isize, f: F) {
    unsafe {
        let hwnd = HWND(hwnd_raw as *mut c_void);
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut BrowserWindow;
        if !ptr.is_null() {
            f(&mut *ptr);
        }
    }
}

pub fn register_window_class() {
    use std::sync::Once;
    static ONCE: Once = Once::new();
    ONCE.call_once(|| unsafe {
        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinst().unwrap_or_default(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hbrBackground: HBRUSH::default(),
            lpszClassName: w!("RustaBrowserMain"),
            ..Default::default()
        };
        RegisterClassW(&wc);
    });
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TabKind {
    Start,
    Web,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TabState {
    Cold,
    Creating,
    Live,
    Hidden,
    Hibernating,
    Error,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Hover {
    None,
    Tab(usize),
    TabClose(usize),
    NewTab,
    Back,
    Forward,
    Reload,
    Downloads,
    Adblock,
    Private,
    Settings,
    Min,
    Max,
    Close,
    ErrorRetry,
    StarLink,
    EngineChip(usize),
    NewTabChip(usize),
    SettingsSave,
    SettingsCancel,
    PwToggle,
    HistToggle,
    HistDelete,
    LangChip,
    PwDeleteAll,
    Vpn,
    VpnConnect,
    VpnFetch,
    VpnTunnel,
    VpnChannels,
    VpnClose,
    VpnLan,
    VpnServer(usize),
    ConfirmSave,
    ConfirmCancel,
}

pub struct PendingNewWindow {
    pub deferral: ICoreWebView2Deferral,
    pub args: ICoreWebView2NewWindowRequestedEventArgs,
}

pub struct CloneJob {
    pub id: u64,
    pub rx: std::sync::mpsc::Receiver<std::result::Result<crate::clone::CloneOutcome, String>>,
    pub ctrl: Arc<AtomicU8>,
}

pub struct PendingPassword {
    pub origin: String,
    pub username: String,
    pub password: String,
}

pub struct Tab {
    pub id: u64,
    pub kind: TabKind,
    pub url: String,
    pub title: String,
    pub sx: f64,
    pub sy: f64,
    pub form_state: Option<FormState>,
    pub form_blob: Option<String>,
    pub controller: Option<ICoreWebView2Controller>,
    pub webview: Option<ICoreWebView2>,
    pub state: TabState,
    pub gen: u64,
    pub nonce: String,
    pub loading: bool,
    pub can_back: bool,
    pub can_forward: bool,
    pub error: Option<String>,
    pub protected: bool,
    pub last_used: u64,
    pub needs_restore: bool,
    pub pending_url: Option<String>,
    pub pending_new_window: Option<PendingNewWindow>,
    pub pinned: bool,
    pub favicon: Option<Favicon>,
}

impl Tab {
    pub fn new_start() -> Self {
        Self {
            id: new_tab_id(),
            kind: TabKind::Start,
            url: String::new(),
            title: "New Tab".into(),
            sx: 0.0,
            sy: 0.0,
            form_state: None,
            form_blob: None,
            controller: None,
            webview: None,
            state: TabState::Cold,
            gen: 0,
            nonce: String::new(),
            loading: false,
            can_back: false,
            can_forward: false,
            error: None,
            protected: false,
            last_used: 0,
            needs_restore: false,
            pending_url: None,
            pending_new_window: None,
            pinned: false,
            favicon: None,
        }
    }

    pub fn new_web(url: &str, needs_restore: bool, form_state: Option<FormState>) -> Self {
        let mut t = Self::new_start();
        t.id = new_tab_id();
        t.kind = TabKind::Web;
        t.url = url.to_string();
        t.title = url_title(url);
        t.form_state = form_state;
        t.sx = t.form_state.as_ref().map(|f| f.sx).unwrap_or(0.0);
        t.sy = t.form_state.as_ref().map(|f| f.sy).unwrap_or(0.0);
        t.needs_restore = needs_restore;
        t
    }

    pub fn ensure_nonce(&mut self) -> String {
        if self.nonce.is_empty() {
            self.nonce = format!("{:x}{:x}", self.id, self.gen.wrapping_mul(0x9E3779B97F4A7C15));
        }
        self.nonce.clone()
    }

    pub fn is_web(&self) -> bool {
        self.kind == TabKind::Web
    }

    pub fn live_controller(&self) -> bool {
        self.controller.is_some()
    }
}


/// Decode any PNG/JPEG/ICO favicon into a 32px circular BGRA (premultiplied) badge. Masking on
/// the CPU guarantees the icon can never overflow the round tab badge at any source size.
fn decode_favicon(bytes: &[u8]) -> Option<Favicon> {
    let img = image::load_from_memory(bytes).ok()?;
    let rgba = img.to_rgba8();
    let size: u32 = 32;
    let resized = image::imageops::resize(&rgba, size, size, image::imageops::FilterType::Lanczos3);
    let mut bgra = vec![0u8; (size * size * 4) as usize];
    let center = (size as f32 - 1.0) / 2.0;
    let radius = size as f32 / 2.0 - 0.5;
    for y in 0..size {
        for x in 0..size {
            let p = resized.get_pixel(x, y);
            let dx = x as f32 - center;
            let dy = y as f32 - center;
            let d = (dx * dx + dy * dy).sqrt();
            let edge = ((radius - d) * 1.6).clamp(0.0, 1.0);
            let a = (p[3] as f32 / 255.0) * edge;
            let idx = ((y * size + x) * 4) as usize;
            bgra[idx] = ((p[2] as f32) * a) as u8;
            bgra[idx + 1] = ((p[1] as f32) * a) as u8;
            bgra[idx + 2] = ((p[0] as f32) * a) as u8;
            bgra[idx + 3] = (a * 255.0) as u8;
        }
    }
    Some(Favicon { width: size, height: size, bgra })
}

pub fn url_title(url: &str) -> String {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return "New Tab".into();
    }
    if let Ok(u) = url::Url::parse(trimmed) {
        if let Some(h) = u.host_str() {
            let h = h.strip_prefix("www.").unwrap_or(h);
            return h.to_string();
        }
        if u.scheme() == "file" {
            return "Local file".into();
        }
        if u.scheme() == "about" {
            return "New Tab".into();
        }
    }
    trimmed
        .split("://")
        .nth(1)
        .unwrap_or(trimmed)
        .split('/')
        .next()
        .unwrap_or("New Tab")
        .to_string()
}

fn display_title(tab: &Tab) -> String {
    if tab.kind == TabKind::Start {
        return "New Tab".into();
    }
    let t = tab.title.trim();
    if t.is_empty() {
        url_title(&tab.url)
    } else {
        t.chars().take(80).collect()
    }
}

fn monogram(tab: &Tab) -> String {
    let src = if tab.kind == TabKind::Start {
        "R".to_string()
    } else if let Ok(u) = url::Url::parse(&tab.url) {
        u.host_str()
            .unwrap_or("")
            .trim_start_matches("www.")
            .chars()
            .find(|c| c.is_alphanumeric())
            .map(|c| c.to_uppercase().to_string())
            .unwrap_or_else(|| "•".into())
    } else {
        display_title(tab)
            .chars()
            .find(|c| c.is_alphanumeric())
            .map(|c| c.to_uppercase().to_string())
            .unwrap_or_else(|| "•".into())
    };
    src
}

#[derive(Clone)]
pub struct Favicon {
    pub width: u32,
    pub height: u32,
    /// BGRA, premultiplied alpha, already masked to a circle for tab rendering.
    pub bgra: Vec<u8>,
}

pub struct BrowserWindow {
    pub hwnd: HWND,
    pub is_private: bool,
    pub gfx: Option<Gfx>,
    pub palette: Palette,
    pub dpi: f32,
    pub w: i32,
    pub h: i32,
    pub normal_rect: (i32, i32, i32, i32),
    pub tabs: Vec<Tab>,
    pub active: usize,
    pub hover: Hover,
    pub tab_scroll: f32,
    pub addr_edit: HWND,
    pub start_edit: HWND,
    pub search_edit: HWND,
    pub home_edit: HWND,
    pub overlay: Overlay,
    pub settings_engine: usize,
    pub settings_newtab: usize,
    pub settings_pw: bool,
    pub settings_hist: bool,
    pub settings_lang: usize,
    pub overlay_error: Option<String>,
    pub gdi_brushes: HashMap<u32, HBRUSH>,
    pub tick: u64,
    pub fullscreen: bool,
    pub closing: bool,
    pub env_error: Option<String>,
    pub loading_phase: f32,
    pub downloads: Vec<ActiveDownload>,
    pub pending_downloads: Vec<PendingDownload>,
    pub confirm_pending: Option<PendingDownload>,
    pub confirm_path_edit: HWND,
    pub confirm_error: Option<String>,
    pub confirm_overwrite: bool,
    pub settings_dialog_active: bool,
    pub downloads_panel: HWND,
    pub dl_persist_dirty: bool,
    pub last_dl_persist: Instant,
    pub hidden_to_tray: bool,
    pub tray_added: bool,
    pub force_exit: bool,
    pub cookie_blob: Option<String>,
    pub last_cookie_backup: Instant,
    pub cookie_backup_in_flight: bool,
    pub cookies_restored: bool,
    pub pending_external: Option<String>,
    pub startup_url: Option<String>,
    pub env_error_reported: bool,
    pub download_seq: u64,
    pub clone_jobs: Vec<CloneJob>,
    pub pending_pw: HashMap<u64, PendingPassword>,
    pub pw_prompted: HashMap<u64, String>,
    pub notice: Option<(String, Instant)>,
    pub vpn_servers: Vec<crate::vpn::VpnServer>,
    pub vpn_channels: Vec<String>,
    pub vpn_selected: Option<usize>,
    pub vpn_connected: bool,
    pub vpn_connecting: bool,
    pub vpn_tunnel: bool,
    pub vpn_tunnel_helper: bool,
    pub vpn_lan: bool,
    pub vpn_status: String,
    pub vpn_error: Option<String>,
    pub vpn_fetching: bool,
    pub vpn_scroll: f32,
    pub vpn_scroll_target: f32,
    pub vpn_child: Option<std::process::Child>,
    pub vpn_cfg: Option<PathBuf>,
    pub vpn_fetch_rx: Option<std::sync::mpsc::Receiver<crate::vpn::VpnEvent>>,
    pub history: crate::history::History,
    pub suggestions: Vec<crate::history::HistoryEntry>,
    pub suggest_selected: i32,
}

#[derive(Clone, Copy)]
struct TabMetrics {
    area_x: f32,
    area_w: f32,
    tab_w: f32,
    gap: f32,
    content_w: f32,
    max_scroll: f32,
    tab_y: f32,
    tab_h: f32,
    newtab_x: f32,
    newtab_y: f32,
    newtab_size: f32,
}

fn rect(x: f32, y: f32, w: f32, h: f32) -> RECT {
    RECT {
        left: x.round() as i32,
        top: y.round() as i32,
        right: (x + w).round() as i32,
        bottom: (y + h).round() as i32,
    }
}

fn pt_in(r: RECT, x: f32, y: f32) -> bool {
    x >= r.left as f32 && x < r.right as f32 && y >= r.top as f32 && y < r.bottom as f32
}

fn rect_w(r: RECT) -> f32 {
    (r.right - r.left) as f32
}
fn rect_h(r: RECT) -> f32 {
    (r.bottom - r.top) as f32
}

impl BrowserWindow {
    pub(crate) fn s(&self, v: f32) -> f32 {
        v * self.dpi
    }

    pub(crate) fn chrome_h(&self) -> i32 {
        if self.fullscreen {
            0
        } else {
            self.s(TAB_ROW + TOOLBAR_H).round() as i32
        }
    }

    pub(crate) fn content_rect(&self) -> RECT {
        RECT {
            left: 0,
            top: self.chrome_h(),
            right: self.w,
            bottom: self.h,
        }
    }

    pub(crate) fn active_tab(&self) -> Option<&Tab> {
        self.tabs.get(self.active)
    }

    pub(crate) fn active_tab_mut(&mut self) -> Option<&mut Tab> {
        let i = self.active;
        self.tabs.get_mut(i)
    }

    pub(crate) fn tab_index_by_id(&self, id: u64) -> Option<usize> {
        self.tabs.iter().position(|t| t.id == id)
    }

    pub(crate) fn address_anchor_screen(&self) -> RECT {
        let r = self.addr_pill_rect();
        let mut a = POINT { x: r.left, y: r.bottom };
        let mut b = POINT { x: r.right, y: r.bottom };
        unsafe {
            let _ = ClientToScreen(self.hwnd, &mut a);
            let _ = ClientToScreen(self.hwnd, &mut b);
        }
        RECT { left: a.x, top: a.y, right: b.x, bottom: b.y }
    }

    pub(crate) fn set_tab_favicon(&mut self, tab_id: u64, gen: u64, bytes: &[u8]) {
        let Some(i) = self.tab_index_by_id(tab_id) else { return };
        if self.tabs[i].gen != gen {
            return;
        }
        if let Some(f) = decode_favicon(bytes) {
            self.tabs[i].favicon = Some(f);
            self.invalidate();
        }
    }

    pub(crate) fn hide_suggestions(&mut self) {
        self.suggestions.clear();
        self.suggest_selected = -1;
        crate::suggest_popup::hide();
        self.invalidate();
    }

    pub(crate) fn on_address_edited(&mut self) {
        if self.addr_edit.0.is_null() || unsafe { GetFocus() } != self.addr_edit {
            crate::suggest_popup::hide();
            return;
        }
        if !current_settings().history_enabled {
            self.suggestions.clear();
            self.suggest_selected = -1;
            crate::suggest_popup::hide();
            return;
        }
        let text = get_window_text(self.addr_edit);
        self.suggestions = self.history.suggest(&text, 3);
        self.suggest_selected = -1;
        if self.suggestions.is_empty() || self.overlay != Overlay::None {
            crate::suggest_popup::hide();
        } else {
            let anchor = self.address_anchor_screen();
            crate::suggest_popup::show(self.hwnd, &self.suggestions, anchor, -1, self.palette.dark, self.dpi);
        }
        self.invalidate();
    }

    pub(crate) fn move_suggestion(&mut self, delta: i32) -> bool {
        if self.suggestions.is_empty() || !crate::suggest_popup::is_visible() {
            return false;
        }
        let n = self.suggestions.len() as i32;
        self.suggest_selected = if self.suggest_selected < 0 {
            if delta > 0 { 0 } else { n - 1 }
        } else {
            (self.suggest_selected + delta).clamp(0, n - 1)
        };
        crate::suggest_popup::set_selected(self.suggest_selected);
        true
    }

    pub(crate) fn accept_suggestion(&mut self, index: i32) {
        let Some(e) = self.suggestions.get(index.max(0) as usize).cloned() else { return };
        self.hide_suggestions();
        self.navigate_active(e.url);
    }

    pub(crate) fn record_history_for_tab(&mut self, idx: usize) {
        if self.is_private || !current_settings().history_enabled {
            return;
        }
        let Some(tab) = self.tabs.get(idx) else { return };
        if !tab.url.starts_with("http") {
            return;
        }
        let title = display_title(tab);
        let url = tab.url.clone();
        self.history.record(&url, &title);
    }

    pub(crate) fn invalidate(&self) {
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    pub(crate) fn tick_now(&mut self) -> u64 {
        self.tick += 1;
        self.tick
    }

    // -----------------------------------------------------------------------
    // Layout helpers
    // -----------------------------------------------------------------------

    pub(crate) fn win_btn_rect(&self, idx: usize) -> RECT {
        let bw = self.s(46.0);
        let bh = self.s(TAB_ROW);
        let x = self.w as f32 - bw * (3 - idx) as f32;
        rect(x, 0.0, bw, bh)
    }

    fn tab_layout(&self) -> (Vec<f32>, f32, f32) {
        let s = self.dpi;
        let gap = self.s(4.0);
        let icon_w = self.s(44.0);
        let desired = self.s(216.0);
        let n = self.tabs.len();
        if n == 0 {
            return (Vec::new(), 0.0, gap);
        }
        // Prefer keeping pinned tabs compact; shrink regular tabs to fit the available strip.
        let pinned = self.tabs.iter().filter(|t| t.pinned).count();
        let regular = n - pinned;
        let gaps = gap * (n.saturating_sub(1)) as f32;
        let avail = (self.tab_metrics_raw_area() - gaps).max(icon_w);
        let mut widths = vec![0.0f32; n];
        let pinned_total = pinned as f32 * icon_w;
        let mut regular_w = if regular > 0 {
            ((avail - pinned_total) / regular as f32).clamp(icon_w, desired)
        } else {
            desired
        };
        let mut total = pinned_total + regular_w * regular as f32;
        if total > avail && total > 0.0 {
            let scale = avail / total;
            regular_w = (regular_w * scale).max(self.s(30.0));
        }
        for (i, t) in self.tabs.iter().enumerate() {
            widths[i] = if t.pinned { icon_w } else { regular_w };
        }
        let content_w: f32 = widths.iter().sum::<f32>() + gaps;
        (widths, content_w, gap)
    }

    fn tab_metrics_raw_area(&self) -> f32 {
        let s = self.dpi;
        let left = self.s(8.0);
        let win_w = self.s(46.0) * 3.0;
        let newtab_size = self.s(34.0);
        let right_pad = self.s(8.0);
        (self.w as f32 - left - win_w - newtab_size - right_pad - self.s(6.0)).max(self.s(80.0))
    }

    pub(crate) fn tab_metrics(&self) -> TabMetrics {
        let s = self.dpi;
        let left = self.s(8.0);
        let win_w = self.s(46.0) * 3.0;
        let newtab_size = self.s(34.0);
        let area_w = self.tab_metrics_raw_area();
        let (widths, content_w, gap) = self.tab_layout();
        let tab_w = widths.first().copied().unwrap_or(self.s(44.0));
        let max_scroll = (content_w - area_w).max(0.0);
        let tab_h = self.s(34.0);
        let tab_y = self.s(8.0);
        let newtab_x = left + content_w.min(area_w) + self.s(4.0);
        let newtab_y = tab_y + (tab_h - newtab_size) / 2.0;
        TabMetrics {
            area_x: left,
            area_w,
            tab_w,
            gap,
            content_w,
            max_scroll,
            tab_y,
            tab_h,
            newtab_x: newtab_x.min(self.w as f32 - win_w - newtab_size - self.s(4.0)),
            newtab_y,
            newtab_size,
        }
    }

    pub(crate) fn new_tab_rect(&self) -> RECT {
        let m = self.tab_metrics();
        rect(m.newtab_x, m.newtab_y, m.newtab_size, m.newtab_size)
    }

    fn tab_x(&self, idx: usize) -> (f32, f32) {
        let m = self.tab_metrics();
        let (widths, _, gap) = self.tab_layout();
        let mut x = m.area_x - self.tab_scroll;
        for (i, w) in widths.iter().enumerate() {
            if i == idx {
                return (x, *w);
            }
            x += w + gap;
        }
        (x, m.tab_w)
    }

    pub(crate) fn tab_rect(&self, idx: usize) -> RECT {
        let m = self.tab_metrics();
        let (x, w) = self.tab_x(idx);
        rect(x, m.tab_y, w, m.tab_h)
    }

    pub(crate) fn tab_close_rect(&self, idx: usize) -> RECT {
        let r = self.tab_rect(idx);
        let s = self.dpi;
        let size = self.s(24.0);
        let x = if rect_w(r) < self.s(100.0) { r.right as f32 - size - self.s(2.0) } else { r.right as f32 - size - self.s(4.0) };
        rect(x, r.top as f32 + (rect_h(r) - size) / 2.0, size, size)
    }

    pub(crate) fn toolbar_y(&self) -> f32 {
        self.s(TAB_ROW)
    }

    pub(crate) fn nav_btn_rect(&self, idx: usize) -> RECT {
        let s = self.dpi;
        let size = self.s(34.0);
        let x = self.s(8.0) + idx as f32 * self.s(36.0);
        let y = self.toolbar_y() + (self.s(TOOLBAR_H) - size) / 2.0;
        rect(x, y, size, size)
    }

    pub(crate) fn right_btn_rect(&self, idx: usize) -> RECT {
        let s = self.dpi;
        let size = self.s(34.0);
        let step = self.s(36.0);
        let total = step * 5.0;
        let x = self.w as f32 - self.s(8.0) - total + idx as f32 * step + (step - size) / 2.0;
        let y = self.toolbar_y() + (self.s(TOOLBAR_H) - size) / 2.0;
        rect(x, y, size, size)
    }

    pub(crate) fn private_chip_rect(&self) -> Option<RECT> {
        if !self.is_private {
            return None;
        }
        let b = self.right_btn_rect(0);
        let w = self.s(74.0);
        let h = self.s(24.0);
        Some(rect(b.left as f32 - w - self.s(4.0), self.toolbar_y() + (self.s(TOOLBAR_H) - h) / 2.0, w, h))
    }

    pub(crate) fn addr_pill_rect(&self) -> RECT {
        let s = self.dpi;
        let nav_end = self.nav_btn_rect(2).right as f32;
        let left = nav_end + self.s(6.0);
        let right_limit = self.right_btn_rect(0).left as f32 - self.s(4.0)
            - self.private_chip_rect().map(|r| rect_w(r) + self.s(6.0)).unwrap_or(0.0);
        let h = self.s(34.0);
        let y = self.toolbar_y() + (self.s(TOOLBAR_H) - h) / 2.0;
        rect(left, y, (right_limit - left).max(self.s(120.0)), h)
    }

    pub(crate) fn addr_edit_rect(&self) -> RECT {
        let p = self.addr_pill_rect();
        let s = self.dpi;
        let h = self.s(24.0);
        let left = p.left as f32 + self.s(32.0);
        let right = p.right as f32 - self.s(12.0);
        rect(left, p.top as f32 + (rect_h(p) - h) / 2.0 - self.s(0.5), (right - left).max(20.0), h)
    }

    pub(crate) fn start_search_rect(&self) -> RECT {
        let c = self.content_rect();
        let cw = rect_w(c);
        let ch = rect_h(c);
        let s = self.dpi;
        let pill_w = self.s(640.0).min(cw - self.s(72.0)).max(self.s(260.0));
        let pill_h = self.s(56.0);
        let block_y = c.top as f32 + ch * 0.5 - self.s(142.0);
        let pill_y = block_y + self.s(154.0);
        rect(c.left as f32 + (cw - pill_w) / 2.0, pill_y, pill_w, pill_h)
    }

    pub(crate) fn start_edit_rect(&self) -> RECT {
        let p = self.start_search_rect();
        let s = self.dpi;
        let h = self.s(30.0);
        let left = p.left as f32 + self.s(46.0);
        let right = p.right as f32 - self.s(18.0);
        rect(left, p.top as f32 + (rect_h(p) - h) / 2.0 - self.s(0.5), (right - left).max(20.0), h)
    }

    pub(crate) fn error_btn_rect(&self) -> RECT {
        let c = self.content_rect();
        let w = self.s(128.0);
        let h = self.s(38.0);
        let y = c.top as f32 + (rect_h(c) * 0.5 + self.s(56.0));
        rect(c.left as f32 + (rect_w(c) - w) / 2.0, y, w, h)
    }

    pub(crate) fn active_start(&self) -> bool {
        self.tabs
            .get(self.active)
            .map(|t| t.kind == TabKind::Start)
            .unwrap_or(false)
    }

    pub(crate) fn has_active_download(&self) -> bool {
        self.downloads.iter().any(|d| d.is_active())
    }

    pub(crate) fn start_pill_color(&self) -> u32 {
        if self.palette.dark {
            0xFF25221F
        } else {
            0xFFFFFFFF
        }
    }

    // -----------------------------------------------------------------------
    // Window creation / setup
    // -----------------------------------------------------------------------

    pub fn create_normal(initial: PersistedState, startup_url: Option<String>) -> std::result::Result<HWND, String> {
        set_current_settings(initial.settings.clone());
        let mut tabs: Vec<Tab> = Vec::new();
        for st in &initial.tabs {
            match st.kind.as_str() {
                "web" if !st.url.is_empty() => {
                    let form: Option<FormState> = st.form_blob.as_deref().and_then(decrypt_json);
                    let mut t = Tab::new_web(&st.url, form.is_some(), form);
                    t.id = st.id;
                    t.title = if st.title.is_empty() { url_title(&st.url) } else { st.title.clone() };
                    t.form_blob = st.form_blob.clone();
                    t.pinned = st.pinned;
                    tabs.push(t);
                }
                _ => {
                    let mut t = Tab::new_start();
                    t.id = st.id;
                    t.title = "New Tab".into();
                    t.pinned = st.pinned;
                    tabs.push(t);
                }
            }
        }
        if tabs.is_empty() {
            tabs.push(Tab::new_start());
        }
        let active = tabs
            .iter()
            .position(|t| t.id == initial.window.active_tab)
            .unwrap_or(0);
        let durable_downloads = crate::download_journal::load_or_migrate(&initial.downloads);
        let mut win = Box::new(BrowserWindow {
            hwnd: HWND::default(),
            is_private: false,
            gfx: None,
            palette: Palette::light(),
            dpi: 1.0,
            w: initial.window.w,
            h: initial.window.h,
            normal_rect: (initial.window.x, initial.window.y, initial.window.w, initial.window.h),
            tabs,
            active,
            hover: Hover::None,
            tab_scroll: 0.0,
            addr_edit: HWND::default(),
            start_edit: HWND::default(),
            search_edit: HWND::default(),
            home_edit: HWND::default(),
            overlay: Overlay::None,
            settings_engine: 0,
            settings_newtab: 0,
            settings_pw: true,
            settings_hist: true,
            settings_lang: 0,
            overlay_error: None,
            gdi_brushes: HashMap::new(),
            tick: 0,
            fullscreen: false,
            closing: false,
            env_error: None,
            loading_phase: 0.0,
            downloads: download::restore_downloads(&durable_downloads),
            pending_downloads: Vec::new(),
            confirm_pending: None,
            confirm_path_edit: HWND::default(),
            confirm_error: None,
            confirm_overwrite: false,
            settings_dialog_active: false,
            downloads_panel: HWND::default(),
            dl_persist_dirty: false,
            last_dl_persist: Instant::now(),
            hidden_to_tray: false,
            tray_added: false,
            force_exit: false,
            cookie_blob: initial.cookie_blob.clone(),
            last_cookie_backup: Instant::now(),
            cookie_backup_in_flight: false,
            cookies_restored: false,
            pending_external: None,
            startup_url,
            env_error_reported: false,
            download_seq: 0,
            clone_jobs: Vec::new(),
            pending_pw: HashMap::new(),
            pw_prompted: HashMap::new(),
            notice: None,
            vpn_servers: crate::vpn::load_servers(),
            vpn_channels: crate::vpn::load_channels(),
            vpn_selected: None,
            vpn_connected: false,
            vpn_connecting: false,
            vpn_tunnel: false,
            vpn_tunnel_helper: false,
            vpn_lan: false,
            vpn_status: "Disconnected".into(),
            vpn_error: None,
            vpn_fetching: false,
            vpn_scroll: 0.0,
            vpn_scroll_target: 0.0,
            vpn_child: None,
            vpn_cfg: None,
            vpn_fetch_rx: None,
            history: crate::history::History::load(),
            suggestions: Vec::new(),
            suggest_selected: -1,
        });
        let (x, y, w, h) = win.normal_rect;
        let result = Self::spawn_window(&mut win, x, y, w, h, initial.window.maximized);
        if result.is_ok() {
            // Ownership of the window state now lives in GWLP_USERDATA.
            std::mem::forget(win);
        }
        result
    }

    pub fn create_private(owner: HWND) -> std::result::Result<HWND, String> {
        let mut or = RECT::default();
        unsafe {
            let _ = GetWindowRect(owner, &mut or);
        }
        let w = (or.right - or.left).max(900);
        let h = (or.bottom - or.top).max(620);
        let x = or.left + 42;
        let y = or.top + 36;
        let mut win = Box::new(BrowserWindow {
            hwnd: HWND::default(),
            is_private: true,
            gfx: None,
            palette: Palette::dark(),
            dpi: 1.0,
            w,
            h,
            normal_rect: (x, y, w, h),
            tabs: vec![Tab::new_start()],
            active: 0,
            hover: Hover::None,
            tab_scroll: 0.0,
            addr_edit: HWND::default(),
            start_edit: HWND::default(),
            search_edit: HWND::default(),
            home_edit: HWND::default(),
            overlay: Overlay::None,
            settings_engine: 0,
            settings_newtab: 0,
            settings_pw: true,
            settings_hist: true,
            settings_lang: 0,
            overlay_error: None,
            gdi_brushes: HashMap::new(),
            tick: 0,
            fullscreen: false,
            closing: false,
            env_error: None,
            loading_phase: 0.0,
            downloads: Vec::new(),
            pending_downloads: Vec::new(),
            confirm_pending: None,
            confirm_path_edit: HWND::default(),
            confirm_error: None,
            confirm_overwrite: false,
            settings_dialog_active: false,
            downloads_panel: HWND::default(),
            dl_persist_dirty: false,
            last_dl_persist: Instant::now(),
            hidden_to_tray: false,
            tray_added: false,
            force_exit: false,
            cookie_blob: None,
            last_cookie_backup: Instant::now(),
            cookie_backup_in_flight: false,
            cookies_restored: true,
            pending_external: None,
            startup_url: None,
            env_error_reported: false,
            download_seq: 0,
            clone_jobs: Vec::new(),
            pending_pw: HashMap::new(),
            pw_prompted: HashMap::new(),
            notice: None,
            vpn_servers: Vec::new(),
            vpn_channels: Vec::new(),
            vpn_selected: None,
            vpn_connected: false,
            vpn_connecting: false,
            vpn_tunnel: false,
            vpn_tunnel_helper: false,
            vpn_lan: false,
            vpn_status: "Private".into(),
            vpn_error: None,
            vpn_fetching: false,
            vpn_scroll: 0.0,
            vpn_scroll_target: 0.0,
            vpn_child: None,
            vpn_cfg: None,
            vpn_fetch_rx: None,
            history: crate::history::History::empty(),
            suggestions: Vec::new(),
            suggest_selected: -1,
        });
        let result = Self::spawn_window(&mut win, x, y, w, h, false);
        if result.is_ok() {
            std::mem::forget(win);
        }
        result
    }

    pub(crate) fn spawn_window(win: &mut Box<BrowserWindow>, x: i32, y: i32, w: i32, h: i32, maximized: bool) -> std::result::Result<HWND, String> {
        let (x, y) = clamp_window_pos(x, y, w, h);
        let title = wide(if win.is_private { "Rusta — Private" } else { "Rusta" });
        let ptr = win.as_mut() as *mut BrowserWindow as *const c_void;
        G_OPEN_WINDOWS.with(|c| c.set(c.get() + 1));
        let hwnd = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("RustaBrowserMain"),
                PCWSTR(title.as_ptr()),
                WS_POPUP | WS_THICKFRAME | WS_MINIMIZEBOX | WS_MAXIMIZEBOX | WS_SYSMENU | WS_CLIPCHILDREN | WS_CLIPSIBLINGS,
                x,
                y,
                w,
                h,
                None,
                None,
                hinst(),
                Some(ptr),
            )
        };
        let hwnd = match hwnd {
            Ok(h) => h,
            Err(e) => {
                G_OPEN_WINDOWS.with(|c| c.set(c.get().saturating_sub(1)));
                return Err(format!("Could not create window: {e}"));
            }
        };
        unsafe {
            let (cx, cy) = (GetSystemMetrics(SM_CXICON), GetSystemMetrics(SM_CYICON));
            let big = load_app_icon(cx, cy);
            if !big.0.is_null() {
                SendMessageW(hwnd, WM_SETICON, Some(WPARAM(ICON_BIG as usize)), Some(LPARAM(big.0 as isize)));
            }
            let (sx, sy) = (GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON));
            let small = load_app_icon(sx, sy);
            if !small.0.is_null() {
                SendMessageW(hwnd, WM_SETICON, Some(WPARAM(ICON_SMALL as usize)), Some(LPARAM(small.0 as isize)));
            }
            crate::debug::log("spawn_window showing");
            let _ = ShowWindow(hwnd, if maximized { SW_SHOWMAXIMIZED } else { SW_SHOW });
            let _ = UpdateWindow(hwnd);
            let _ = SetForegroundWindow(hwnd);
        }
        Ok(hwnd)
    }

    pub(crate) fn on_create(&mut self) {
        crate::debug::log("on_create start");
        if self.is_private {
            self.palette = if system_prefers_dark() { Palette::dark() } else { Palette::light() };
        } else {
            self.palette = if system_prefers_dark() { Palette::dark() } else { Palette::light() };
        }
        self.dpi = unsafe { GetDpiForWindow(self.hwnd) } as f32 / 96.0;
        let mut rc = RECT::default();
        unsafe {
            let _ = GetClientRect(self.hwnd, &mut rc);
        }
        self.w = rc.right.max(1);
        self.h = rc.bottom.max(1);
        self.gfx = Gfx::new(self.hwnd, self.w as u32, self.h as u32);
        crate::debug::log("on_create gfx ready");
        crate::adblock::init();
        crate::debug::log("on_create adblock init");
        self.create_edit_controls();
        crate::debug::log("on_create edits created");
        self.refresh_theme_attributes();
        // Give restored downloads unique ids and continue numbering after the largest one.
        let mut max_id = 0u64;
        let mut seen = std::collections::HashSet::new();
        for d in &mut self.downloads {
            if !seen.insert(d.meta.id) {
                max_id += 1;
                d.meta.id = max_id;
                seen.insert(d.meta.id);
            }
            if d.meta.id > max_id {
                max_id = d.meta.id;
            }
        }
        self.download_seq = max_id;
        self.resume_downloads();

        unsafe {
            let _ = SetTimer(Some(self.hwnd), TIMER_COOKIES, 10000, None);
            let _ = SetTimer(Some(self.hwnd), TIMER_ANIM, 33, None);
        }

        // Focus/select initial tab state.
        self.tabs[self.active].last_used = self.tick_now();
        self.scroll_active_into_view();
        self.layout_edits();
        self.update_omnibox_text();
        self.update_window_title();

        if let Some(url) = self.startup_url.take() {
            let target = resolve_input(&url, &current_settings()).unwrap_or(url);
            self.open_new_web_tab(&target, true);
        } else if self.tabs[self.active].is_web() {
            self.activate_active(true);
        } else {
            unsafe {
                let _ = SetFocus(Some(self.addr_edit));
            }
        }
        self.invalidate();
    }

    pub(crate) fn refresh_theme_attributes(&self) {
        unsafe {
            let dark: i32 = if self.palette.dark { 1 } else { 0 };
            let _ = DwmSetWindowAttribute(
                self.hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                &dark as *const i32 as *const c_void,
                std::mem::size_of::<i32>() as u32,
            );
            let corner: i32 = 2; // DWMWCP_ROUND
            let _ = DwmSetWindowAttribute(
                self.hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                &corner as *const i32 as *const c_void,
                std::mem::size_of::<i32>() as u32,
            );
            let border: u32 = 0xFFFF_FFFE; // DWMWA_COLOR_NONE: no light hairline around the frame
            let _ = DwmSetWindowAttribute(
                self.hwnd,
                DWMWA_BORDER_COLOR,
                &border as *const u32 as *const c_void,
                std::mem::size_of::<u32>() as u32,
            );
        }
    }

    pub(crate) fn create_edit_controls(&mut self) {
        let font = self.make_edit_font(15.0, false);
        let font_big = self.make_edit_font(21.0, false);
        let style = WS_CHILD | WS_VISIBLE | windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE(ES_AUTOHSCROLL as u32) | windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE(ES_NOHIDESEL as u32) | WS_TABSTOP;
        let make = |id: usize, font: HFONT, text: &str| -> HWND {
            let w = wide(text);
            let h = unsafe {
                CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    w!("EDIT"),
                    PCWSTR(w.as_ptr()),
                    style,
                    0,
                    0,
                    10,
                    10,
                    Some(self.hwnd),
                    Some(HMENU(id as *mut c_void)),
                    hinst(),
                    None,
                )
            };
            match h {
                Ok(h) => {
                    unsafe {
                        SendMessageW(h, WM_SETFONT, Some(WPARAM(font.0 as usize)), Some(LPARAM(1)));
                        let _ = SetWindowSubclass(h, Some(edit_subclass_proc), id, 0);
                    }
                    h
                }
                Err(_) => HWND::default(),
            }
        };
        self.addr_edit = make(1, font, "");
        self.start_edit = make(2, font_big, "");
        self.search_edit = make(OVERLAY_SEARCH_EDIT, font, "");
        self.home_edit = make(OVERLAY_HOME_EDIT, font, "");
        self.confirm_path_edit = make(CONFIRM_PATH_EDIT, font, "");
        let settings = current_settings();
        set_cue(self.addr_edit, &format!("Search {} or type a URL", settings.engine_name()));
        set_cue(self.start_edit, &format!("Search {} or type a URL", settings.engine_name()));
        set_cue(self.search_edit, "https://search.example/?q=%s");
        set_cue(self.home_edit, "https://example.com");
        let _ = font;
        let _ = font_big;
    }

    pub(crate) fn make_edit_font(&self, px: f32, bold: bool) -> HFONT {
        let mut lf = LOGFONTW::default();
        lf.lfHeight = -(px * self.dpi).round().max(9.0) as i32;
        lf.lfWeight = if bold { 600 } else { 400 };
        lf.lfCharSet = DEFAULT_CHARSET;
        lf.lfQuality = CLEARTYPE_QUALITY;
        for (i, ch) in "Segoe UI".encode_utf16().enumerate() {
            lf.lfFaceName[i] = ch;
        }
        unsafe { CreateFontIndirectW(&lf) }
    }

    pub(crate) fn recreate_edit_fonts(&mut self) {
        let font = self.make_edit_font(15.0, false);
        let font_big = self.make_edit_font(21.0, false);
        unsafe {
            SendMessageW(self.addr_edit, WM_SETFONT, Some(WPARAM(font.0 as usize)), Some(LPARAM(1)));
            SendMessageW(self.start_edit, WM_SETFONT, Some(WPARAM(font_big.0 as usize)), Some(LPARAM(1)));
        }
        self.layout_edits();
        self.invalidate();
    }

    /// Force the Direct2D parent to paint the current state right now. Native child EDIT
    /// controls must only be shown after this, otherwise they briefly float over a stale frame
    /// of the previous tab (e.g. the Start search box over an "Opening..." screen).
    pub(crate) fn paint_parent_now(&mut self) {
        if self.gfx.is_none() || self.closing {
            return;
        }
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
            let _ = UpdateWindow(self.hwnd);
        }
    }

    pub(crate) fn layout_edits(&mut self) {
        if self.addr_edit.0.is_null() {
            return;
        }
        let overlay_open = self.overlay != Overlay::None;
        let show_addr = !self.fullscreen && !overlay_open;
        let r = self.addr_edit_rect();
        unsafe {
            if show_addr {
                let _ = SetWindowPos(
                    self.addr_edit,
                    None,
                    r.left,
                    r.top,
                    (r.right - r.left).max(10),
                    (r.bottom - r.top).max(10),
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
                let _ = ShowWindow(self.addr_edit, SW_SHOWNA);
            } else {
                let _ = ShowWindow(self.addr_edit, SW_HIDE);
            }
        }
        let show_start = !self.fullscreen && !overlay_open && self.active_start();
        if !self.start_edit.0.is_null() {
            let r = self.start_edit_rect();
            let was_visible = unsafe { IsWindowVisible(self.start_edit).as_bool() };
            if show_start && !was_visible {
                // Paint the Start page first, then reveal the native search field on top of it.
                self.paint_parent_now();
            }
            unsafe {
                if show_start {
                    let _ = SetWindowPos(
                        self.start_edit,
                        None,
                        r.left,
                        r.top,
                        (r.right - r.left).max(10),
                        (r.bottom - r.top).max(10),
                        SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                    let _ = ShowWindow(self.start_edit, SW_SHOWNA);
                } else {
                    let _ = ShowWindow(self.start_edit, SW_HIDE);
                }
            }
        }
        self.layout_settings_edits();
    }

    pub(crate) fn hide_start_edit(&mut self) {
        if !self.start_edit.0.is_null() {
            unsafe {
                let _ = ShowWindow(self.start_edit, SW_HIDE);
            }
        }
    }

    pub(crate) fn update_omnibox_text(&mut self) {
        if self.addr_edit.0.is_null() {
            return;
        }
        let focused = unsafe { GetFocus() == self.addr_edit };
        let text = match self.active_tab() {
            Some(t) if t.is_web() => {
                if t.url.starts_with("about:blank") && t.title.is_empty() {
                    String::new()
                } else {
                    t.url.clone()
                }
            }
            _ => String::new(),
        };
        if !(focused && !text.is_empty()) {
            set_window_text(self.addr_edit, &text);
        }
        let settings = current_settings();
        let cue = format!("Search {} or type a URL", settings.engine_name());
        set_cue(self.addr_edit, &cue);
        set_cue(self.start_edit, &cue);
    }

    pub(crate) fn update_window_title(&mut self) {
        let t = match self.active_tab() {
            Some(t) => display_title(t),
            None => "Rusta".into(),
        };
        let title = if self.is_private {
            format!("{t} — Rusta Private")
        } else if t == "New Tab" {
            "Rusta".into()
        } else {
            format!("{t} — Rusta")
        };
        let w = wide(&title);
        unsafe {
            let _ = SetWindowTextW(self.hwnd, PCWSTR(w.as_ptr()));
        }
    }

    // -----------------------------------------------------------------------
    // Painting
    // -----------------------------------------------------------------------

    pub(crate) fn paint(&mut self) {
        let Some(mut gfx) = self.gfx.take() else { return };
        // Invariant: the Start search EDIT may only exist while the Start page owns the content
        // area. Re-assert it here so a missed transition can never leave it over a WebView or a
        // loading frame.
        if !self.start_edit.0.is_null() {
            let should_show = !self.fullscreen && self.overlay == Overlay::None && self.active_start();
            if !should_show && unsafe { IsWindowVisible(self.start_edit).as_bool() } {
                unsafe {
                    let _ = ShowWindow(self.start_edit, SW_HIDE);
                }
            }
        }
        if !self.addr_edit.0.is_null() && (self.fullscreen || self.overlay != Overlay::None) {
            if unsafe { IsWindowVisible(self.addr_edit).as_bool() } {
                unsafe {
                    let _ = ShowWindow(self.addr_edit, SW_HIDE);
                }
            }
        }
        gfx.begin_draw();
        gfx.clear(self.palette.window_bg);
        if !self.fullscreen {
            self.paint_chrome(&mut gfx);
            if self.overlay == Overlay::Settings {
                self.paint_settings_overlay(&mut gfx);
            } else if self.overlay == Overlay::ConfirmDownload {
                self.paint_confirm_overlay(&mut gfx);
            } else if self.overlay == Overlay::Vpn {
                self.paint_vpn_overlay(&mut gfx);
            } else if self.active_start() {
                self.paint_start(&mut gfx);
            } else {
                self.paint_content_state(&mut gfx);
            }
        }
        self.paint_notice(&mut gfx);
        if !gfx.end_draw() {
            let (hwnd, w, h) = (self.hwnd, self.w.max(1) as u32, self.h.max(1) as u32);
            gfx.recreate(hwnd, w, h);
            gfx.begin_draw();
            gfx.clear(self.palette.window_bg);
            if !self.fullscreen {
                self.paint_chrome(&mut gfx);
                if self.overlay == Overlay::Settings {
                    self.paint_settings_overlay(&mut gfx);
                } else if self.overlay == Overlay::ConfirmDownload {
                    self.paint_confirm_overlay(&mut gfx);
                } else if self.overlay == Overlay::Vpn {
                    self.paint_vpn_overlay(&mut gfx);
                } else if self.active_start() {
                    self.paint_start(&mut gfx);
                } else {
                    self.paint_content_state(&mut gfx);
                }
            }
            self.paint_notice(&mut gfx);
            let _ = gfx.end_draw();
        }
        self.gfx = Some(gfx);
    }

    fn paint_notice(&self, gfx: &mut Gfx) {
        let Some((text, at)) = &self.notice else { return };
        if at.elapsed() > Duration::from_millis(2300) {
            return;
        }
        let s = |v: f32| v * self.dpi;
        let w = self.w as f32;
        let h = self.h as f32;
        let tw = (text.chars().count() as f32 * s(7.2) + s(44.0)).clamp(s(160.0), w - s(40.0));
        let th = s(36.0);
        let x = (w - tw) / 2.0;
        let bottom = if self.fullscreen { h - s(26.0) } else { h - s(26.0) };
        let y = bottom - th;
        let bg = if self.palette.dark { gfx::c(0x3A322C) } else { gfx::c(0x2B2320) };
        gfx.fill_round(bg, x, y, tw, th, th / 2.0);
        gfx.text(text, x + s(18.0), y, tw - s(36.0), th, s(12.0), gfx::c(0xFFF7EF), 600, Align::Center, FontKind::Ui);
    }

    pub(crate) fn paint_chrome(&mut self, gfx: &mut Gfx) {
        let pal = self.palette;
        let dpi = self.dpi;
        let s = |v: f32| v * dpi;
        let w = self.w as f32;
        let tab_row = self.s(TAB_ROW);
        let toolbar_h = self.s(TOOLBAR_H);
        let tb_y = tab_row;

        // Rows
        let tabbar_color = if self.is_private { pal.private_bg } else { pal.tabbar };
        gfx.fill_rect(tabbar_color, 0.0, 0.0, w, tab_row);
        gfx.fill_rect(pal.toolbar, 0.0, tb_y, w, toolbar_h);

        // Tabs (clipped to strip area)
        let m = self.tab_metrics();
        gfx.push_clip(m.area_x, 0.0, m.area_w, tab_row);
        let active_rect = self.tab_rect(self.active);
        for i in 0..self.tabs.len() {
            let r = self.tab_rect(i);
            if r.right as f32 <= m.area_x || r.left as f32 >= m.area_x + m.area_w {
                continue;
            }
            let is_active = i == self.active;
            let is_hover = matches!(self.hover, Hover::Tab(j) | Hover::TabClose(j) if j == i);
            let x = r.left as f32;
            let y = r.top as f32;
            let tw = rect_w(r);
            let th = rect_h(r);
            if is_active {
                gfx.fill_tab(pal.tab_active, x, y, tw, tab_row - y + 1.0, s(9.0));
            } else if is_hover {
                gfx.fill_round(pal.tab_hover, x + s(1.0), y + s(1.0), tw - s(2.0), th - s(2.0), s(8.0), );
            }
            let narrow = self.tabs[i].pinned || tw < s(104.0);
            let circle_r = s(9.0);
            let cx = if narrow { x + tw / 2.0 } else { x + s(18.0) };
            let cy = y + th / 2.0;
            gfx.fill_circle(pal.accent_soft, cx, cy, circle_r);
            if let Some(fav) = &self.tabs[i].favicon {
                gfx.draw_favicon(fav, cx - circle_r, cy - circle_r, circle_r * 2.0);
            } else {
                let mono = monogram(&self.tabs[i]);
                gfx.text(
                    &mono,
                    cx - circle_r,
                    cy - circle_r - s(0.5),
                    circle_r * 2.0,
                    circle_r * 2.0,
                    s(9.5),
                    pal.accent,
                    700,
                    Align::Center,
                    FontKind::Ui,
                );
            }
            let show_close = (is_active || is_hover) && self.tabs.len() > 0 && !self.tabs[i].pinned;
            if self.tabs[i].pinned && is_active {
                // Small pin marker in the corner of compact pinned tabs.
                gfx.fill_circle(pal.accent, x + tw - s(8.0), y + s(8.0), s(2.5));
            }
            if !narrow {
                let title = display_title(&self.tabs[i]);
                let tx = x + s(33.0);
                let tr = x + tw - s(30.0);
                gfx.text(
                    &title,
                    tx,
                    y,
                    (tr - tx).max(10.0),
                    th,
                    s(12.0),
                    if is_active { pal.text } else { pal.tab_text },
                    if is_active { 600 } else { 500 },
                    Align::Left,
                    FontKind::Ui,
                );
            }
            if show_close {
                let cr = self.tab_close_rect(i);
                let close_hover = matches!(self.hover, Hover::TabClose(j) if j == i);
                if narrow {
                    // In narrow tabs the close button takes the right half.
                    if is_active || close_hover {
                        gfx.icon(
                            "\u{E8BB}",
                            cr.left as f32,
                            cr.top as f32,
                            rect_w(cr),
                            rect_h(cr),
                            s(8.0),
                            if close_hover { pal.text } else { pal.muted },
                        );
                    }
                } else {
                    if close_hover {
                        gfx.fill_round(pal.control_hover, cr.left as f32, cr.top as f32, rect_w(cr), rect_h(cr), s(6.0));
                    }
                    gfx.icon(
                        "\u{E8BB}",
                        cr.left as f32,
                        cr.top as f32,
                        rect_w(cr),
                        rect_h(cr),
                        s(8.0),
                        if close_hover { pal.text } else { pal.muted },
                    );
                }
            }
        }
        gfx.pop_clip();

        // New tab button
        let nr = self.new_tab_rect();
        if matches!(self.hover, Hover::NewTab) {
            gfx.fill_round(pal.control_hover, nr.left as f32, nr.top as f32, rect_w(nr), rect_h(nr), s(8.0));
        }
        gfx.icon(
            "\u{E710}",
            nr.left as f32,
            nr.top as f32,
            rect_w(nr),
            rect_h(nr),
            s(11.5),
            pal.muted,
        );

        // Window controls
        for idx in 0..3 {
            let r = self.win_btn_rect(idx);
            let hov = matches!(
                (idx, self.hover),
                (0, Hover::Min) | (1, Hover::Max) | (2, Hover::Close)
            );
            if hov {
                if idx == 2 {
                    gfx.fill_rect(0xFFC42B1C, r.left as f32, r.top as f32, rect_w(r), rect_h(r));
                } else {
                    gfx.fill_rect(pal.control_hover, r.left as f32, r.top as f32, rect_w(r), rect_h(r));
                }
            }
            let glyph = match idx {
                0 => "\u{E921}",
                1 => {
                    if unsafe { IsZoomed(self.hwnd).0 != 0 } {
                        "\u{E923}"
                    } else {
                        "\u{E922}"
                    }
                }
                _ => "\u{E8BB}",
            };
            let col = if hov && idx == 2 { 0xFFFFFFFF } else { pal.text };
            let gy = r.top as f32 + s(2.0);
            let gh = rect_h(r) - s(4.0);
            gfx.icon(glyph, r.left as f32, gy, rect_w(r), gh, s(if idx == 2 { 9.5 } else { 9.5 }), col);
        }

        // Left toolbar nav buttons
        let active_is_web = self.active_tab().map(|t| t.is_web()).unwrap_or(false);
        let (can_back, can_forward, loading) = self
            .active_tab()
            .map(|t| (t.can_back, t.can_forward, t.loading))
            .unwrap_or((false, false, false));
        for (idx, glyph, enabled, hov) in [
            (0usize, "\u{E72B}", can_back, matches!(self.hover, Hover::Back)),
            (1, "\u{E72A}", can_forward, matches!(self.hover, Hover::Forward)),
            (
                2,
                if loading { "\u{E711}" } else { "\u{E72C}" },
                active_is_web,
                matches!(self.hover, Hover::Reload),
            ),
        ] {
            let r = self.nav_btn_rect(idx);
            if hov && enabled {
                gfx.fill_round(pal.control_hover, r.left as f32, r.top as f32, rect_w(r), rect_h(r), s(8.0));
            }
            let col = if enabled { if hov { pal.text } else { pal.muted } } else { gfx::ca(0x55, pal.faint) };
            gfx.icon(glyph, r.left as f32, r.top as f32, rect_w(r), rect_h(r), s(13.5), col);
        }

        // Address pill
        let pill = self.addr_pill_rect();
        let edit_focused = unsafe { GetFocus() == self.addr_edit };
        let pill_bg = if edit_focused { pal.pill_focus } else { pal.pill };
        gfx.fill_round(pill_bg, pill.left as f32, pill.top as f32, rect_w(pill), rect_h(pill), rect_h(pill) / 2.0);
        if edit_focused {
            gfx.stroke_round(pal.accent, pill.left as f32, pill.top as f32, rect_w(pill), rect_h(pill), rect_h(pill) / 2.0, s(1.4));
        }
        let (icon_glyph, icon_col) = match self.active_tab() {
            Some(t) if t.is_web() => {
                if t.url.starts_with("https://") {
                    ("\u{E72E}", if edit_focused { pal.accent } else { pal.muted })
                } else {
                    ("\u{E774}", if edit_focused { pal.accent } else { pal.muted })
                }
            }
            _ => ("\u{E721}", if edit_focused { pal.accent } else { pal.muted }),
        };
        gfx.icon(
            icon_glyph,
            pill.left as f32 + s(9.0),
            pill.top as f32,
            s(22.0),
            rect_h(pill),
            s(11.5),
            icon_col,
        );

        // Private chip
        if let Some(chip) = self.private_chip_rect() {
            gfx.fill_round(pal.accent_soft, chip.left as f32, chip.top as f32, rect_w(chip), rect_h(chip), rect_h(chip) / 2.0);
            gfx.icon("\u{E727}", chip.left as f32 + s(4.0), chip.top as f32, s(20.0), rect_h(chip), s(10.0), pal.accent);
            gfx.text(
                "Private",
                chip.left as f32 + s(22.0),
                chip.top as f32,
                rect_w(chip) - s(28.0),
                rect_h(chip),
                s(11.0),
                pal.accent,
                600,
                Align::Left,
                FontKind::Ui,
            );
        }

        // Right toolbar buttons
        let right = [
            (0usize, "\u{E896}", matches!(self.hover, Hover::Downloads), true),
            (1, "\u{E83D}", matches!(self.hover, Hover::Adblock), true),
            (2, "\u{E774}", matches!(self.hover, Hover::Vpn), true),
            (3, "\u{E727}", matches!(self.hover, Hover::Private), true),
            (4, "\u{E713}", matches!(self.hover, Hover::Settings), true),
        ];
        let dl_active = self.has_active_download();
        let adblock_on = current_settings().adblock;
        for (idx, glyph, hov, enabled) in right {
            let r = self.right_btn_rect(idx);
            if hov && enabled {
                gfx.fill_round(pal.control_hover, r.left as f32, r.top as f32, rect_w(r), rect_h(r), s(8.0));
            }
            let col = if idx == 1 {
                if adblock_on { if hov { pal.accent_hover } else { pal.accent } } else if hov { pal.text } else { pal.muted }
            } else if idx == 2 && self.vpn_connected {
                if hov { pal.accent_hover } else { pal.accent }
            } else if hov {
                pal.text
            } else {
                pal.muted
            };
            gfx.icon(glyph, r.left as f32, r.top as f32, rect_w(r), rect_h(r), s(if idx == 1 { 14.0 } else if idx == 2 { 15.0 } else { 13.0 }), col);
            if idx == 0 && dl_active {
                gfx.fill_circle(pal.accent, r.right as f32 - s(11.0), r.top as f32 + s(10.0), s(3.0));
            }
            if idx == 2 && self.vpn_connected {
                gfx.fill_circle(pal.accent, r.right as f32 - s(10.0), r.top as f32 + s(9.0), s(3.0));
            }
            if idx == 1 && !adblock_on {
                // A subtle slash makes the disabled state readable at a glance.
                gfx.line(pal.muted, r.left as f32 + s(9.0), r.bottom as f32 - s(9.0), r.right as f32 - s(9.0), r.top as f32 + s(9.0), s(1.5));
            }
        }

        // Loading / download progress line at the bottom edge of the toolbar.
        let line_y = tb_y + toolbar_h - s(2.0);
        if self.has_active_download() {
            if let Some(d) = self.downloads.iter().find(|d| d.is_active()) {
                let total = d.total();
                let frac = if total > 0 { (d.received() as f32 / total as f32).clamp(0.0, 1.0) } else { 0.35 };
                gfx.fill_rect(pal.accent, 0.0, line_y, w * frac, s(2.0));
            }
        } else if loading {
            let p = (self.loading_phase.sin() * 0.5 + 0.5).clamp(0.0, 1.0);
            let frac = 0.22 + 0.32 * p;
            let x = (w - w * frac) * (0.5 - 0.5 * self.loading_phase.cos());
            gfx.fill_round(pal.accent, x, line_y, w * frac, s(2.0), s(1.0));
        }

        // Tab strip separator hairline
        gfx.line(gfx::ca(if pal.dark { 0x55 } else { 0x50 }, pal.border), 0.0, tb_y, w, tb_y, 1.0);
        let _ = active_rect;
    }

    pub(crate) fn paint_start(&mut self, gfx: &mut Gfx) {
        let pal = self.palette;
        let dpi = self.dpi;
        let s = |v: f32| v * dpi;
        let c = self.content_rect();
        let cw = rect_w(c);
        let ch = rect_h(c);
        let cx = c.left as f32 + cw / 2.0;
        gfx.gradient_rect(c.left as f32, c.top as f32, cw, ch, pal.start_top, pal.start_bottom);

        // Soft decorative accents.
        gfx.fill_circle(gfx::ca(0x0D, pal.accent), c.left as f32 + cw * 0.86, c.top as f32 + ch * 0.18, ch * 0.34);
        gfx.fill_circle(gfx::ca(0x09, pal.accent), c.left as f32 + cw * 0.10, c.top as f32 + ch * 0.84, ch * 0.28);

        let block_y = c.top as f32 + ch * 0.5 - s(142.0);
        let logo = s(50.0);
        gfx.fill_round(pal.accent, cx - logo / 2.0, block_y, logo, logo, s(15.0));
        gfx.text(
            "R",
            cx - logo / 2.0,
            block_y - s(2.0),
            logo,
            logo,
            s(28.0),
            gfx::c(0xFFFFFF),
            700,
            Align::Center,
            FontKind::Display,
        );
        gfx.text(
            "Rusta",
            cx - s(220.0),
            block_y + s(52.0),
            s(440.0),
            s(58.0),
            s(43.0),
            pal.text,
            650,
            Align::Center,
            FontKind::Display,
        );
        gfx.text(
            "A calmer way to browse.",
            cx - s(240.0),
            block_y + s(110.0),
            s(480.0),
            s(26.0),
            s(14.5),
            pal.muted,
            400,
            Align::Center,
            FontKind::Ui,
        );

        let pill = self.start_search_rect();
        let focused = unsafe { GetFocus() == self.start_edit };
        let bg = self.start_pill_color();
        gfx.fill_round(bg, pill.left as f32, pill.top as f32, rect_w(pill), rect_h(pill), rect_h(pill) / 2.0);
        gfx.stroke_round(
            if focused { pal.accent } else { pal.border },
            pill.left as f32,
            pill.top as f32,
            rect_w(pill),
            rect_h(pill),
            rect_h(pill) / 2.0,
            if focused { s(1.4) } else { 1.0 },
        );
        gfx.icon(
            "\u{E721}",
            pill.left as f32 + s(16.0),
            pill.top as f32,
            s(24.0),
            rect_h(pill),
            s(14.0),
            if focused { pal.accent } else { pal.muted },
        );

        let engine = current_settings().engine_name().to_string();
        gfx.text(
            &format!("Search with {engine}   \u{00B7}   Private window   \u{00B7}   Everything restores automatically"),
            cx - s(300.0),
            pill.bottom as f32 + s(14.0),
            s(600.0),
            s(22.0),
            s(11.5),
            pal.faint,
            400,
            Align::Center,
            FontKind::Ui,
        );
        self.paint_star_button(gfx);
    }

    pub(crate) fn paint_content_state(&mut self, gfx: &mut Gfx) {
        let pal = self.palette;
        let dpi = self.dpi;
        let s = |v: f32| v * dpi;
        let c = self.content_rect();
        let cw = rect_w(c);
        let ch = rect_h(c);
        let cx = c.left as f32 + cw / 2.0;
        gfx.fill_rect(pal.window_bg, c.left as f32, c.top as f32, cw, ch);

        if let Some(err) = self.env_error.clone() {
            self.paint_error_card(
                gfx,
                "WebView2 couldn't start",
                &format!("{err}\n\nInstall Microsoft Edge WebView2 Runtime, then choose Retry."),
                "Retry",
            );
            let _ = (err, cx);
            return;
        }
        let Some(tab) = self.tabs.get(self.active) else { return };
        if let Some(err) = tab.error.clone() {
            self.paint_error_card(gfx, "Rusta could not open this page", &err, "Try again");
            return;
        }
        // Loading / restoring placeholder with a calm three-dot orbit.
        let restoring = tab.needs_restore && tab.form_state.is_some();
        let (title, sub) = if restoring {
            ("Restoring your tab\u{2026}".to_string(), url_title(&tab.url))
        } else {
            ("Opening\u{2026}".to_string(), url_title(&tab.url))
        };
        let cy = c.top as f32 + ch * 0.5;
        let orbit_cy = cy - s(48.0);
        let orbit_r = s(22.0);
        gfx.stroke_circle(gfx::ca(0x48, pal.accent), cx, orbit_cy, orbit_r, s(2.0));
        let alphas = [0xFFu8, 0xAA, 0x66];
        for (i, alpha) in alphas.iter().enumerate() {
            let ang = self.loading_phase + i as f32 * std::f32::consts::TAU / 3.0;
            let px = cx + ang.cos() * orbit_r;
            let py = orbit_cy + ang.sin() * orbit_r;
            gfx.fill_circle(gfx::ca(*alpha, pal.accent), px, py, s(3.6) - i as f32 * s(0.4));
        }
        gfx.text(&title, cx - s(260.0), cy + s(4.0), s(520.0), s(34.0), s(19.0), pal.text, 600, Align::Center, FontKind::Display);
        gfx.text(&sub, cx - s(320.0), cy + s(40.0), s(640.0), s(24.0), s(12.5), pal.muted, 400, Align::Center, FontKind::Ui);
    }

    pub(crate) fn paint_error_card(&mut self, gfx: &mut Gfx, title: &str, body: &str, button: &str) {
        let pal = self.palette;
        let dpi = self.dpi;
        let s = |v: f32| v * dpi;
        let c = self.content_rect();
        let cw = rect_w(c);
        let ch = rect_h(c);
        let cx = c.left as f32 + cw / 2.0;
        let cy = c.top as f32 + ch * 0.5;
        gfx.fill_circle(pal.accent_soft, cx, cy - s(86.0), s(28.0));
        gfx.icon("\u{E783}", cx - s(20.0), cy - s(106.0), s(40.0), s(40.0), s(19.0), pal.accent);
        gfx.text(title, cx - s(300.0), cy - s(42.0), s(600.0), s(36.0), s(22.0), pal.text, 650, Align::Center, FontKind::Display);
        gfx.text(body, cx - s(330.0), cy - s(4.0), s(660.0), s(50.0), s(12.5), pal.muted, 400, Align::Center, FontKind::Ui);
        let b = self.error_btn_rect();
        let hov = matches!(self.hover, Hover::ErrorRetry);
        gfx.fill_round(
            if hov { pal.accent_hover } else { pal.accent },
            b.left as f32,
            b.top as f32,
            rect_w(b),
            rect_h(b),
            s(10.0),
        );
        gfx.text(button, b.left as f32, b.top as f32, rect_w(b), rect_h(b), s(13.0), gfx::c(0xFFFFFF), 600, Align::Center, FontKind::Ui);
    }

    // -----------------------------------------------------------------------
    // Hit testing and input
    // -----------------------------------------------------------------------

    pub(crate) fn hover_at(&self, x: f32, y: f32) -> Hover {
        if self.fullscreen {
            return Hover::None;
        }
        for (idx, h) in [(0, Hover::Min), (1, Hover::Max), (2, Hover::Close)] {
            if pt_in(self.win_btn_rect(idx), x, y) {
                return h;
            }
        }
        if self.overlay != Overlay::None {
            if y < self.chrome_h() as f32 {
                return Hover::None;
            }
            return match self.overlay {
                Overlay::Settings => self.settings_hover_at(x, y).unwrap_or(Hover::None),
                Overlay::ConfirmDownload => self.confirm_hover_at(x, y).unwrap_or(Hover::None),
                Overlay::Vpn => self.vpn_hover_at(x, y),
                Overlay::None => Hover::None,
            };
        }
        let tab_row = self.s(TAB_ROW);
        if y < tab_row {
            if pt_in(self.new_tab_rect(), x, y) {
                return Hover::NewTab;
            }
            let m = self.tab_metrics();
            if x >= m.area_x && x < m.area_x + m.area_w {
                for i in 0..self.tabs.len() {
                    let r = self.tab_rect(i);
                    if pt_in(r, x, y) {
                        if !self.tabs[i].pinned && pt_in(self.tab_close_rect(i), x, y) {
                            return Hover::TabClose(i);
                        }
                        return Hover::Tab(i);
                    }
                }
            }
            return Hover::None;
        }
        if rect_h(self.error_btn_rect()) > 0.0 && (self.env_error.is_some() || self.active_tab().and_then(|t| t.error.as_ref()).is_some()) {
            if pt_in(self.error_btn_rect(), x, y) {
                return Hover::ErrorRetry;
            }
        }
        for (idx, h) in [(0, Hover::Back), (1, Hover::Forward), (2, Hover::Reload)] {
            if pt_in(self.nav_btn_rect(idx), x, y) {
                return h;
            }
        }
        for (idx, h) in [(0, Hover::Downloads), (1, Hover::Adblock), (2, Hover::Vpn), (3, Hover::Private), (4, Hover::Settings)] {
            if pt_in(self.right_btn_rect(idx), x, y) {
                return h;
            }
        }
        if self.active_start() && pt_in(self.star_btn_rect(), x, y) {
            return Hover::StarLink;
        }
        Hover::None
    }

    pub(crate) fn is_caption_point(&self, x: f32, y: f32) -> bool {
        if self.fullscreen {
            return false;
        }
        y < self.s(TAB_ROW) && self.hover_at(x, y) == Hover::None
    }

    pub(crate) fn on_lbutton_down(&mut self, x: f32, y: f32) {
        let h = self.hover_at(x, y);
        if self.overlay != Overlay::None {
            match h {
                Hover::Min => unsafe {
                    let _ = ShowWindow(self.hwnd, SW_MINIMIZE);
                },
                Hover::Max => self.toggle_maximize(),
                Hover::Close => unsafe {
                    let _ = PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                },
                _ => match self.overlay {
                    Overlay::Settings => self.settings_click(h),
                    Overlay::ConfirmDownload => self.confirm_click(h),
                    Overlay::Vpn => self.vpn_click(h),
                    Overlay::None => {}
                },
            }
            return;
        }
        match h {
            Hover::StarLink => self.open_star_link(),
            Hover::Tab(i) | Hover::TabClose(i) => {
                if matches!(h, Hover::TabClose(_)) {
                    self.close_tab(i);
                } else {
                    self.select_tab(i);
                }
            }
            Hover::NewTab => self.new_tab_default(),
            Hover::Back => self.go_back(),
            Hover::Forward => self.go_forward(),
            Hover::Reload => self.reload_or_stop(),
            Hover::Downloads => self.toggle_downloads_panel(),
            Hover::Adblock => self.toggle_adblock(),
            Hover::Vpn => self.open_vpn_overlay(),
            Hover::Private => {
                let _ = Self::create_private(self.hwnd);
            }
            Hover::Settings => {
                if !self.settings_dialog_active {
                    self.open_settings();
                }
            }
            Hover::Min => unsafe {
                let _ = ShowWindow(self.hwnd, SW_MINIMIZE);
            },
            Hover::Max => self.toggle_maximize(),
            Hover::Close => unsafe {
                let _ = PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
            },
            Hover::ErrorRetry => self.retry_error(),
            Hover::EngineChip(_) | Hover::NewTabChip(_) | Hover::SettingsSave | Hover::SettingsCancel | Hover::PwToggle | Hover::HistToggle | Hover::HistDelete | Hover::LangChip | Hover::PwDeleteAll | Hover::VpnConnect | Hover::VpnFetch | Hover::VpnTunnel | Hover::VpnChannels | Hover::VpnClose | Hover::VpnLan | Hover::VpnServer(_) | Hover::ConfirmSave | Hover::ConfirmCancel | Hover::Adblock => {}
            Hover::None => {
                if self.active_start() && y >= self.s(TAB_ROW + TOOLBAR_H) {
                    unsafe {
                        let _ = SetFocus(Some(self.hwnd));
                    }
                }
            }
        }
    }

    pub(crate) fn on_middle_down(&mut self, x: f32, y: f32) {
        match self.hover_at(x, y) {
            Hover::Tab(i) | Hover::TabClose(i) => self.close_tab(i),
            _ => {}
        }
    }

    pub(crate) fn on_mouse_move(&mut self, x: f32, y: f32) {
        let h = self.hover_at(x, y);
        if h != self.hover {
            self.hover = h;
            self.invalidate();
        }
    }

    pub(crate) fn on_mouse_leave(&mut self) {
        if self.hover != Hover::None {
            self.hover = Hover::None;
            self.invalidate();
        }
    }

    pub(crate) fn on_wheel(&mut self, x: f32, y: f32, delta: i32) {
        if self.fullscreen {
            return;
        }
        if y < self.s(TAB_ROW) {
            let m = self.tab_metrics();
            if m.max_scroll > 0.0 {
                let step = self.s(72.0);
                self.tab_scroll = (self.tab_scroll - (delta as f32 / 120.0) * step).clamp(0.0, m.max_scroll);
                self.invalidate();
            }
        }
        let _ = x;
    }

    pub(crate) fn toggle_maximize(&self) {
        unsafe {
            if IsZoomed(self.hwnd).0 != 0 {
                let _ = ShowWindow(self.hwnd, SW_RESTORE);
            } else {
                let _ = ShowWindow(self.hwnd, SW_MAXIMIZE);
            }
        }
    }

    pub(crate) fn go_back(&mut self) {
        if let Some(tab) = self.active_tab() {
            if tab.can_back {
                if let Some(w) = &tab.webview {
                    unsafe {
                        let _ = w.GoBack();
                    }
                }
            }
        }
    }

    pub(crate) fn go_forward(&mut self) {
        if let Some(tab) = self.active_tab() {
            if tab.can_forward {
                if let Some(w) = &tab.webview {
                    unsafe {
                        let _ = w.GoForward();
                    }
                }
            }
        }
    }

    pub(crate) fn reload_or_stop(&mut self) {
        let Some(tab) = self.active_tab() else { return };
        if tab.loading {
            if let Some(w) = &tab.webview {
                unsafe {
                    let _ = w.Stop();
                }
            }
            return;
        }
        if !tab.is_web() {
            return;
        }
        match tab.state {
            TabState::Live | TabState::Hidden | TabState::Hibernating => {
                if let Some(w) = &tab.webview {
                    unsafe {
                        let _ = w.Reload();
                    }
                }
            }
            TabState::Error => self.retry_error(),
            _ => self.start_load_active(),
        }
    }

    pub(crate) fn retry_error(&mut self) {
        if self.env_error.is_some() {
            self.env_error = None;
            engine::request_environment(self.hwnd, true);
            self.invalidate();
            return;
        }
        let idx = self.active;
        if let Some(tab) = self.tabs.get_mut(idx) {
            if tab.kind == TabKind::Web && tab.state == TabState::Error {
                Self::destroy_tab_webview(tab);
                tab.state = TabState::Cold;
                tab.error = None;
                tab.gen += 1;
                tab.needs_restore = tab.form_state.is_some();
            }
        }
        self.start_load_active();
    }

    pub(crate) fn show_notice(&mut self, text: &str) {
        self.notice = Some((text.to_string(), Instant::now()));
        self.invalidate();
    }

    pub(crate) fn copy_to_clipboard(&mut self, text: &str) -> bool {
        unsafe {
            if OpenClipboard(Some(self.hwnd)).is_err() {
                return false;
            }
            let _ = EmptyClipboard();
            let w: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
            let bytes = w.len() * 2;
            let Ok(hmem) = GlobalAlloc(GMEM_MOVEABLE, bytes) else {
                let _ = CloseClipboard();
                return false;
            };
            let ptr = GlobalLock(hmem) as *mut u16;
            if ptr.is_null() {
                let _ = CloseClipboard();
                return false;
            }
            std::ptr::copy_nonoverlapping(w.as_ptr(), ptr, w.len());
            let _ = GlobalUnlock(hmem);
            let ok = SetClipboardData(windows::Win32::System::Ole::CF_UNICODETEXT.0 as u32, Some(HANDLE(hmem.0))).is_ok();
            let _ = CloseClipboard();
            ok
        }
    }

    fn active_webview_cookies(&mut self, idx: usize) -> String {
        let Some(w) = self.tabs.get(idx).and_then(|t| t.webview.clone()) else { return String::new() };
        let url = self.tabs[idx].url.clone();
        crate::events::backup_cookies_sync(&w, Duration::from_millis(650))
            .map(|c| crate::events::cookie_header_for(&url, &c))
            .unwrap_or_default()
    }

    pub(crate) fn add_completed_row(&mut self, path: &Path, file_name: &str, source_kind: &str) -> u64 {
        self.download_seq += 1;
        let id = self.download_seq;
        let len = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
        let now = crate::model::now_unix();
        let mut meta = StoredDownload {
            id,
            url: String::new(),
            path: path.to_string_lossy().into_owned(),
            temp_path: String::new(),
            file_name: file_name.to_string(),
            total: len,
            state: "done".into(),
            cookie_blob: None,
            created_at: now,
            managed: false,
            source_kind: source_kind.to_string(),
            page_url: String::new(),
            referer: String::new(),
            user_agent: String::new(),
            error: String::new(),
            completed_at: now,
            retry_count: 0,
        };
        meta.total = len;
        let shared = download::Shared::new(len, len, download::ST_DONE);
        self.downloads.push(ActiveDownload {
            meta,
            shared,
            ctrl: None,
            native_op: None,
            speed: 0.0,
            last_bytes: len,
            last_sample: Instant::now(),
            final_path: path.to_path_buf(),
            cookie_header: String::new(),
            started: true,
        });
        self.persist_download_journal();
        crate::debug::log(&format!("completed row id={id} path={}", path.display()));
        id
    }

    fn unique_download_path(&self, name: &str) -> PathBuf {
        let dir = downloads_dir();
        let _ = std::fs::create_dir_all(&dir);
        let base = dir.join(name);
        if !base.exists() {
            return base;
        }
        let path = Path::new(name);
        let stem = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "download".into());
        let ext = path.extension().map(|s| format!(".{}", s.to_string_lossy())).unwrap_or_default();
        for n in 1..1000 {
            let p = dir.join(format!("{stem} ({n}){ext}"));
            if !p.exists() {
                return p;
            }
        }
        dir.join(format!("{stem}-{}{ext}", crate::model::now_unix()))
    }

    fn media_file_name(url: &str, kind: &str) -> String {
        let u = url::Url::parse(url).ok();
        let raw = u
            .as_ref()
            .and_then(|u| u.path_segments().and_then(|mut s| s.next_back()))
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string())
            .unwrap_or_default();
        let safe: String = raw
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_' { c } else { '_' })
            .collect();
        let base = if safe.is_empty() { format!("rusta-{}-{}", kind, crate::model::now_unix()) } else { safe };
        if base.contains('.') {
            base
        } else {
            let ext = match kind {
                "image" => ".jpg",
                "video" => ".mp4",
                "audio" => ".mp3",
                _ => ".bin",
            };
            format!("{base}{ext}")
        }
    }

    /// Start an immediate (no confirm) managed download into Downloads. Used by media context
    /// actions and other browser-generated files.
    fn start_direct_download(&mut self, url: &str, file_name: &str, source_kind: &str, page_url: &str, cookie_header: String) -> Option<u64> {
        if !(url.starts_with("http://") || url.starts_with("https://")) {
            return None;
        }
        self.download_seq += 1;
        let id = self.download_seq;
        let path = self.unique_download_path(file_name);
        let temp = download::part_path_for_id(&path, id);
        let _ = std::fs::remove_file(&temp);
        let now = crate::model::now_unix();
        let mut headers = format!("Referer: {page_url}\r\n");
        headers.push_str("User-Agent: Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0 Safari/537.36\r\n");
        let cookie_blob = if cookie_header.trim().is_empty() { None } else { crate::model::dpapi_protect(cookie_header.as_bytes()) };
        let referer_blob = crate::model::dpapi_protect(headers.as_bytes());
        let meta = StoredDownload {
            id,
            url: url.to_string(),
            path: path.to_string_lossy().into_owned(),
            temp_path: temp.to_string_lossy().into_owned(),
            file_name: file_name.to_string(),
            total: 0,
            state: "active".into(),
            cookie_blob,
            created_at: now,
            managed: true,
            source_kind: source_kind.to_string(),
            page_url: page_url.to_string(),
            referer: referer_blob.unwrap_or_default(),
            user_agent: String::new(),
            error: String::new(),
            completed_at: 0,
            retry_count: 0,
        };
        let shared = download::Shared::new(0, 0, download::ST_ACTIVE);
        let ctrl = Arc::new(AtomicU8::new(download::CTRL_RUN));
        let cookie_for_worker = cookie_header.clone();
        let headers_for_worker = headers.clone();
        // Reuse the worker entrypoint; referer/UA are sent through the cookie header slot as
        // additional headers (WinHTTP builds one header block).
        let worker_cookie = if cookie_for_worker.is_empty() {
            headers_for_worker.trim_end().to_string()
        } else {
            format!("Cookie: {}\r\n{}", cookie_for_worker, headers_for_worker.trim_end())
        };
        let _ = download::spawn_worker(meta.clone(), shared.clone(), ctrl.clone(), worker_cookie);
        self.downloads.push(ActiveDownload {
            meta,
            shared,
            ctrl: Some(ctrl),
            native_op: None,
            speed: 0.0,
            last_bytes: 0,
            last_sample: Instant::now(),
            final_path: path,
            cookie_header: String::new(),
            started: true,
        });
        crate::download_journal::save(&self.downloads.last().unwrap().meta);
        self.invalidate();
        Some(id)
    }

    pub(crate) fn translate_url(url: &str, target: &str) -> Option<String> {
        let u = url::Url::parse(url).ok()?;
        if u.scheme() != "http" && u.scheme() != "https" {
            return None;
        }
        let host = u.host_str()?;
        if let Some(domain) = u.domain() {
            let slug = domain.replace('.', "-");
            let mut out = format!("https://{slug}.translate.goog{}", u.path());
            let mut pairs: Vec<(String, String)> = u.query_pairs().map(|(k, v)| (k.to_string(), v.to_string())).collect();
            pairs.push(("_x_tr_sl".into(), "auto".into()));
            pairs.push(("_x_tr_tl".into(), target.to_string()));
            pairs.push(("_x_tr_hl".into(), target.to_string()));
            let qs = pairs
                .iter()
                .map(|(k, v)| format!("{}={}", url::form_urlencoded::byte_serialize(k.as_bytes()).collect::<String>(), url::form_urlencoded::byte_serialize(v.as_bytes()).collect::<String>()))
                .collect::<Vec<_>>()
                .join("&");
            out.push('?');
            out.push_str(&qs);
            let _ = host;
            Some(out)
        } else {
            Some(format!(
                "https://translate.google.com/translate?sl=auto&tl={}&u={}",
                url::form_urlencoded::byte_serialize(target.as_bytes()).collect::<String>(),
                url::form_urlencoded::byte_serialize(url.as_bytes()).collect::<String>()
            ))
        }
    }

    pub(crate) fn translate_tab(&mut self, idx: usize) {
        let Some(t) = self.tabs.get(idx) else { return };
        if !t.is_web() {
            return;
        }
        let target = current_settings().translate_lang;
        if let Some(u) = Self::translate_url(&t.url, &target) {
            crate::debug::log(&format!("translate {} -> {u}", t.url));
            self.open_new_web_tab(&u, true);
        } else {
            self.show_notice("This page cannot be translated");
        }
    }

    pub(crate) fn share_tab(&mut self, idx: usize) {
        let url = self.tabs.get(idx).map(|t| t.url.clone()).unwrap_or_default();
        if url.starts_with("http") {
            self.copy_to_clipboard(&url);
            self.show_notice("Link copied to clipboard");
        }
    }

    pub(crate) fn capture_screenshot(&mut self, idx: usize, full_page: bool) {
        crate::debug::log(&format!("screenshot start tab={idx} full={full_page}"));
        let Some(w) = self.tabs.get(idx).and_then(|t| t.webview.clone()) else {
            crate::debug::log("screenshot: no webview");
            self.show_notice("Open a web page first");
            return;
        };
        let hwnd_raw = self.hwnd.0 as isize;
        let handler = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |result, json| {
            crate::debug::log(&format!("screenshot callback ok={} bytes={}", result.is_ok(), json.len()));
            if result.is_ok() {
                if let Ok(v) = serde_json::from_str::<serde_json::Value>(&json) {
                    if let Some(data) = v.get("data").and_then(|x| x.as_str()) {
                        use base64::Engine as _;
                        if let Ok(png) = base64::engine::general_purpose::STANDARD.decode(data) {
                            with_window(hwnd_raw, |app| app.finish_screenshot(png, full_page));
                            return Ok(());
                        }
                    }
                }
            }
            with_window(hwnd_raw, |app| app.show_notice("Screenshot failed"));
            Ok(())
        }));
        let params = if full_page {
            r#"{"format":"png","fromSurface":true,"captureBeyondViewport":true}"#
        } else {
            r#"{"format":"png","fromSurface":true}"#
        };
        let wparams = wide(params);
        if unsafe { w.CallDevToolsProtocolMethod(w!("Page.captureScreenshot"), PCWSTR(wparams.as_ptr()), &handler) }.is_err() {
            self.show_notice("Screenshot failed");
            return;
        }
        self.show_notice("Capturing screenshot...");
    }

    pub(crate) fn finish_screenshot(&mut self, png: Vec<u8>, full_page: bool) {
        let name = format!("Rusta Screenshot {}.png", crate::model::now_unix());
        let path = self.unique_download_path(&name);
        if std::fs::write(&path, &png).is_err() {
            crate::debug::log("screenshot: write failed");
            self.show_notice("Could not save screenshot");
            return;
        }
        crate::debug::log(&format!("screenshot saved {}", path.display()));
        self.add_completed_row(&path, &name, if full_page { "screenshot_full" } else { "screenshot" });
        self.show_notice("Screenshot saved to Downloads");
        self.persist_async();
        self.invalidate();
    }

    fn clone_job_started(&mut self, label: &str, source_kind: &str) -> (u64, Arc<download::Shared>, Arc<AtomicU8>, std::sync::mpsc::Sender<std::result::Result<crate::clone::CloneOutcome, String>>) {
        self.download_seq += 1;
        let id = self.download_seq;
        let (tx, rx): (std::sync::mpsc::Sender<std::result::Result<crate::clone::CloneOutcome, String>>, std::sync::mpsc::Receiver<std::result::Result<crate::clone::CloneOutcome, String>>) = channel();
        let shared = download::Shared::new(0, 0, download::ST_ACTIVE);
        let ctrl = Arc::new(AtomicU8::new(download::CTRL_RUN));
        let dir = downloads_dir();
        let _ = std::fs::create_dir_all(&dir);
        let now = crate::model::now_unix();
        let meta = StoredDownload {
            id,
            url: String::new(),
            path: dir.join(label).to_string_lossy().into_owned(),
            temp_path: String::new(),
            file_name: label.to_string(),
            total: 0,
            state: "active".into(),
            cookie_blob: None,
            created_at: now,
            managed: false,
            source_kind: source_kind.to_string(),
            page_url: String::new(),
            referer: String::new(),
            user_agent: String::new(),
            error: String::new(),
            completed_at: 0,
            retry_count: 0,
        };
        self.downloads.push(ActiveDownload {
            meta,
            shared: shared.clone(),
            ctrl: Some(ctrl.clone()),
            native_op: None,
            speed: 0.0,
            last_bytes: 0,
            last_sample: Instant::now(),
            final_path: dir.join(label),
            cookie_header: String::new(),
            started: true,
        });
        self.persist_download_journal();
        self.clone_jobs.push(CloneJob { id, rx, ctrl: ctrl.clone() });
        self.invalidate();
        (id, shared, ctrl, tx)
    }

    pub(crate) fn start_clone_page(&mut self, idx: usize) {
        let Some(tab) = self.tabs.get(idx) else { return };
        if !tab.is_web() || !tab.url.starts_with("http") {
            self.show_notice("Open a web page first");
            return;
        }
        let Some(w) = tab.webview.clone() else { return };
        let tab_id = tab.id;
        let hwnd_raw = self.hwnd.0 as isize;
        self.show_notice("Preparing page clone...");
        let handler = ExecuteScriptCompletedHandler::create(Box::new(move |result, json| {
            let html = if result.is_ok() && !json.is_empty() {
                serde_json::from_str::<String>(&json).ok().or(Some(json)).unwrap_or_default()
            } else {
                String::new()
            };
            crate::debug::log(&format!("clone page html bytes={}", html.len()));
            with_window(hwnd_raw, |app| app.begin_clone_page(tab_id, html));
            Ok(())
        }));
        let script = wide("document.documentElement.outerHTML");
        if unsafe { w.ExecuteScript(PCWSTR(script.as_ptr()), &handler) }.is_err() {
            self.show_notice("Could not read this page");
        }
    }

    pub(crate) fn begin_clone_page(&mut self, tab_id: u64, html: String) {
        if html.len() < 20 {
            self.show_notice("Could not read this page");
            return;
        }
        let Some(idx) = self.tab_index_by_id(tab_id) else { return };
        let Some(t) = self.tabs.get(idx) else { return };
        let url = t.url.clone();
        let host = url::Url::parse(&url).ok().and_then(|u| u.host_str().map(|h| h.to_string())).unwrap_or_else(|| "page".into());
        let label = format!("{}-page-clone.zip", host.replace('.', "-"));
        let (id, shared, ctrl, tx) = self.clone_job_started(&label, "clone_page");
        crate::debug::log(&format!("clone page worker id={id}"));
        crate::clone::spawn_page_clone(id, url, html, String::new(), shared, ctrl, tx);
    }

    pub(crate) fn start_clone_site(&mut self, idx: usize, max_pages: usize) {
        let Some(t) = self.tabs.get(idx) else { return };
        if !t.is_web() || !t.url.starts_with("http") {
            self.show_notice("Open a web page first");
            return;
        }
        let url = t.url.clone();
        let host = url::Url::parse(&url).ok().and_then(|u| u.host_str().map(|h| h.to_string())).unwrap_or_else(|| "site".into());
        let cookies = self.active_webview_cookies(idx);
        let label = format!("{}-website-clone.zip", host.replace('.', "-"));
        let (id, shared, ctrl, tx) = self.clone_job_started(&label, "clone_site");
        crate::clone::spawn_site_clone(id, url, cookies, max_pages, shared, ctrl, tx);
        self.show_notice("Cloning website in background — track progress in Downloads");
    }

    pub(crate) fn poll_clone_jobs(&mut self) {
        if self.clone_jobs.is_empty() {
            return;
        }
        let mut finished: Vec<(u64, std::result::Result<crate::clone::CloneOutcome, String>)> = Vec::new();
        for job in &self.clone_jobs {
            if let Ok(res) = job.rx.try_recv() {
                finished.push((job.id, res));
            }
        }
        for (job_id, res) in finished {
            self.clone_jobs.retain(|j| j.id != job_id);
            let Some(di) = self.downloads.iter().position(|d| d.meta.id == job_id) else { continue };
            match res {
                Ok(out) => {
                    crate::debug::log(&format!("clone done id={job_id} zip={} pages={} assets={}", out.zip_path.display(), out.pages, out.assets));
                    let name = out.zip_path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "clone.zip".into());
                    let d = &mut self.downloads[di];
                    d.meta.path = out.zip_path.to_string_lossy().into_owned();
                    d.meta.file_name = name.clone();
                    d.final_path = out.zip_path.clone();
                    d.meta.total = out.bytes;
                    d.shared.total.store(out.bytes, Ordering::Relaxed);
                    d.shared.received.store(out.bytes, Ordering::Relaxed);
                    d.shared.status.store(download::ST_DONE, Ordering::Relaxed);
                    d.meta.state = "done".into();
                    d.meta.completed_at = crate::model::now_unix();
                    d.meta.error = format!("{} pages · {} assets", out.pages, out.assets);
                    self.show_notice(&format!("Cloned {} page(s) → {}", out.pages, name));
                }
                Err(e) => {
                    crate::debug::log(&format!("clone error id={job_id}: {e}"));
                    if e == "Canceled" {
                        continue;
                    }
                    let d = &mut self.downloads[di];
                    d.shared.status.store(download::ST_INTERRUPTED, Ordering::Relaxed);
                    d.meta.state = "interrupted".into();
                    d.meta.error = e.chars().take(80).collect();
                    self.show_notice("Page clone failed");
                }
            }
        }
        self.persist_download_journal();
        self.persist_async();
        self.invalidate();
    }

    pub(crate) fn show_page_context_menu(&mut self, tab_id: u64, ctx: &serde_json::Value) {
        let Some(idx) = self.tab_index_by_id(tab_id) else { return };
        if self.active != idx {
            self.select_tab(idx);
        }
        let media_url = ctx.get("media").and_then(|m| m.get("url")).and_then(|u| u.as_str()).unwrap_or("").to_string();
        let media_kind = ctx.get("media").and_then(|m| m.get("kind")).and_then(|u| u.as_str()).unwrap_or("").to_string();
        let media_blob = ctx.get("media").and_then(|m| m.get("blob")).and_then(|u| u.as_bool()).unwrap_or(false);
        let hls_url = ctx.get("media").and_then(|m| m.get("hls")).and_then(|u| u.as_str()).unwrap_or("").to_string();
        let link = ctx.get("link").and_then(|u| u.as_str()).unwrap_or("").to_string();
        let page_url = ctx.get("pageUrl").and_then(|u| u.as_str()).unwrap_or("").to_string();
        unsafe {
            let mut menu = CreatePopupMenu().ok();
            let Some(menu) = menu.as_mut() else { return };
            let add = |menu: &HMENU, id: u32, label: &str, enabled: bool| {
                let wl = wide(label);
                let flags = MF_STRING | if enabled { MF_ENABLED } else { MF_GRAYED };
                let _ = AppendMenuW(*menu, flags, id as usize, PCWSTR(wl.as_ptr()));
            };
            if !link.is_empty() {
                add(menu, 100, "Open link in new tab", true);
                add(menu, 101, "Copy link address", true);
                let _ = AppendMenuW(*menu, MF_SEPARATOR, 0, PCWSTR::null());
            }
            if !media_url.is_empty() || !hls_url.is_empty() {
                let label = if media_kind == "image" { "Download image" } else if media_kind == "video" { "Download video" } else { "Download media" };
                add(menu, 110, label, !media_url.is_empty() || !hls_url.is_empty());
                add(menu, 111, "Copy media address", !media_url.is_empty());
                let _ = AppendMenuW(*menu, MF_SEPARATOR, 0, PCWSTR::null());
            }
            add(menu, 120, "Take screenshot", true);
            add(menu, 121, "Take full-page screenshot", true);
            let _ = AppendMenuW(*menu, MF_SEPARATOR, 0, PCWSTR::null());
            add(menu, 130, "Translate this page", true);
            add(menu, 131, "Share", true);
            add(menu, 132, "Copy page address", true);
            let _ = AppendMenuW(*menu, MF_SEPARATOR, 0, PCWSTR::null());
            add(menu, 140, "Clone This Page", true);
            add(menu, 141, "Clone This Website", true);
            let _ = AppendMenuW(*menu, MF_SEPARATOR, 0, PCWSTR::null());
            add(menu, 150, "Back", self.tabs[idx].can_back);
            add(menu, 151, "Forward", self.tabs[idx].can_forward);
            add(menu, 152, "Reload", true);
            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let _ = SetForegroundWindow(self.hwnd);
            let cmd = TrackPopupMenu(*menu, TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON, pt.x, pt.y, Some(0), self.hwnd, None).0 as u32;
            let _ = DestroyMenu(*menu);
            crate::debug::log(&format!("context command={cmd} media={media_url} hls={hls_url} link={link}"));
            match cmd {
                100 if !link.is_empty() => {
                    if let Some(u) = resolve_input(&link, &current_settings()) {
                        self.open_new_web_tab(&u, true);
                    }
                }
                101 => {
                    self.copy_to_clipboard(&link);
                    self.show_notice("Link copied");
                }
                110 => self.download_media(&media_url, &media_kind, media_blob, &hls_url, &page_url, idx),
                111 => {
                    self.copy_to_clipboard(&media_url);
                    self.show_notice("Media address copied");
                }
                120 => self.capture_screenshot(idx, false),
                121 => self.capture_screenshot(idx, true),
                130 => self.translate_tab(idx),
                131 => self.share_tab(idx),
                132 => {
                    let u = self.tabs[idx].url.clone();
                    self.copy_to_clipboard(&u);
                    self.show_notice("Page address copied");
                }
                140 => self.start_clone_page(idx),
                141 => self.start_clone_site(idx, 150),
                150 => self.go_back(),
                151 => self.go_forward(),
                152 => self.reload_or_stop(),
                _ => {}
            }
        }
    }

    fn download_media(&mut self, media_url: &str, kind: &str, blob: bool, hls_url: &str, page_url: &str, idx: usize) {
        if !hls_url.is_empty() && (media_url.is_empty() || blob) {
            // HLS/DASH manifests: download the manifest as a file fallback; the built-in manager
            // keeps the exact stream URL and the page can still be cloned for offline segments.
            let name = format!("rusta-stream-{}.m3u8", crate::model::now_unix());
            let cookies = self.active_webview_cookies(idx);
            let _ = self.start_direct_download(hls_url, &name, "hls", page_url, cookies);
            self.show_notice("Stream download started");
            return;
        }
        if media_url.is_empty() {
            self.show_notice("No downloadable media found");
            return;
        }
        if blob || media_url.starts_with("blob:") || media_url.starts_with("data:") {
            let name = Self::media_file_name(media_url, if kind.is_empty() { "media" } else { kind });
            let js = format!(
                "try{{var a=document.createElement('a');a.href={};a.download={};document.documentElement.appendChild(a);a.click();a.remove();}}catch(e){{}}",
                serde_json::to_string(media_url).unwrap_or_else(|_| "\"\"".into()),
                serde_json::to_string(&name).unwrap_or_else(|_| "\"media\"".into())
            );
            self.inject_js(idx, &js);
            self.show_notice("Download started");
            return;
        }
        let name = Self::media_file_name(media_url, if kind.is_empty() { "media" } else { kind });
        let cookies = self.active_webview_cookies(idx);
        let page = if page_url.is_empty() { self.tabs[idx].url.clone() } else { page_url.to_string() };
        if self.start_direct_download(media_url, &name, kind, &page, cookies).is_some() {
            self.show_notice("Media download started");
        } else {
            self.show_notice("Could not download this media");
        }
    }

    pub(crate) fn toggle_pin_tab(&mut self, idx: usize) {
        if idx >= self.tabs.len() {
            return;
        }
        let active_id = self.tabs.get(self.active).map(|t| t.id);
        self.tabs[idx].pinned = !self.tabs[idx].pinned;
        let old_scroll = self.tab_scroll;
        let (mut pinned, unpinned): (Vec<Tab>, Vec<Tab>) = self.tabs.drain(..).partition(|t| t.pinned);
        pinned.extend(unpinned);
        self.tabs = pinned;
        if let Some(id) = active_id {
            if let Some(p) = self.tabs.iter().position(|t| t.id == id) {
                self.active = p;
            }
        }
        self.tab_scroll = 0.0;
        let _ = old_scroll;
        self.hover = Hover::None;
        self.layout_edits();
        self.enforce_active_webview();
        self.persist_async();
        self.invalidate();
    }

    pub(crate) fn show_tab_context_menu(&mut self, idx: usize) {
        if idx >= self.tabs.len() {
            return;
        }
        unsafe {
            let Ok(menu) = CreatePopupMenu() else { return };
            let add = |id: u32, label: &str| {
                let wl = wide(label);
                let _ = AppendMenuW(menu, MF_STRING, id as usize, PCWSTR(wl.as_ptr()));
            };
            add(1001, if self.tabs[idx].pinned { "Unpin tab" } else { "Pin tab" });
            add(1002, "Duplicate");
            add(1003, "Close tab");
            add(1004, "Close other tabs");
            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let _ = SetForegroundWindow(self.hwnd);
            let cmd = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON, pt.x, pt.y, Some(0), self.hwnd, None).0 as u32;
            let _ = DestroyMenu(menu);
            match cmd {
                1001 => self.toggle_pin_tab(idx),
                1002 => {
                    let t = &self.tabs[idx];
                    if t.is_web() {
                        let url = t.url.clone();
                        self.open_new_web_tab(&url, true);
                    } else {
                        self.open_new_start_tab();
                    }
                }
                1003 => self.close_tab(idx),
                1004 => {
                    let keep = self.tabs[idx].id;
                    let mut i = self.tabs.len();
                    while i > 0 {
                        i -= 1;
                        if self.tabs[i].id != keep && !self.tabs[i].pinned {
                            self.close_tab(i);
                        }
                    }
                }
                _ => {}
            }
        }
    }

    pub(crate) fn on_rbutton_down(&mut self, x: f32, y: f32) {
        if y <= self.s(TAB_ROW) {
            if let Hover::Tab(i) | Hover::TabClose(i) = self.hover_at(x, y) {
                self.show_tab_context_menu(i);
            }
        }
    }

    pub(crate) fn toggle_adblock(&mut self) {
        let mut s = current_settings();
        s.adblock = !s.adblock;
        let enabled = s.adblock;
        set_current_settings(s);
        for i in 0..self.tabs.len() {
            if enabled {
                self.inject_adblock(i);
            } else {
                self.cleanup_adblock(i);
            }
        }
        self.persist_async();
        self.invalidate();
    }

    pub(crate) fn toggle_downloads_panel(&mut self) {
        if !self.downloads_panel.0.is_null() {
            let existing = self.downloads_panel;
            self.downloads_panel = HWND::default();
            unsafe {
                let _ = PostMessageW(Some(existing), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
            return;
        }
        crate::downloads_panel::open(self.hwnd, self.palette, self.dpi);
    }

    pub(crate) fn open_downloads_folder(&self) {
        let dir = downloads_dir();
        let _ = std::fs::create_dir_all(&dir);
        let w = wide(&dir.to_string_lossy());
        unsafe {
            ShellExecuteW(
                Some(self.hwnd),
                w!("open"),
                PCWSTR(w.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            );
        }
    }

    pub(crate) fn open_settings(&mut self) {
        self.open_settings_overlay();
    }

    // -----------------------------------------------------------------------
    // Omnibox and tab operations
    // -----------------------------------------------------------------------

    pub(crate) fn focus_address(&mut self) {
        if self.addr_edit.0.is_null() {
            return;
        }
        unsafe {
            let _ = SetFocus(Some(self.addr_edit));
            SendMessageW(self.addr_edit, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
        }
        self.invalidate();
    }

    pub(crate) fn focus_start_search(&mut self) {
        if self.active_start() && !self.start_edit.0.is_null() {
            unsafe {
                let _ = SetFocus(Some(self.start_edit));
            }
            self.invalidate();
        }
    }

    pub(crate) fn focus_page(&mut self) {
        let ctrl = self.active_tab().and_then(|t| t.controller.clone());
        match ctrl {
            Some(c) => unsafe {
                let _ = c.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC);
            },
            None => unsafe {
                let _ = SetFocus(Some(self.hwnd));
            },
        }
    }

    pub(crate) fn submit_omnibox(&mut self) {
        let text = get_window_text(self.addr_edit);
        let settings = current_settings();
        let Some(target) = resolve_input(&text, &settings) else {
            return;
        };
        self.navigate_active(target);
    }

    pub(crate) fn submit_start_search(&mut self) {
        let text = get_window_text(self.start_edit);
        let settings = current_settings();
        let Some(target) = resolve_input(&text, &settings) else {
            return;
        };
        set_window_text(self.start_edit, "");
        self.navigate_active(target);
    }

    pub(crate) fn navigate_active(&mut self, target: String) {
        let idx = self.active;
        if idx >= self.tabs.len() {
            return;
        }
        // Never leave a native Start field above a loading WebView frame.
        self.hide_start_edit();
        // Convert a Start tab into a web tab in place.
        if self.tabs[idx].kind == TabKind::Start {
            let t = &mut self.tabs[idx];
            t.kind = TabKind::Web;
            t.url = target.clone();
            t.title = url_title(&target);
            t.state = TabState::Cold;
            t.error = None;
            t.form_state = None;
            t.form_blob = None;
            t.needs_restore = false;
            t.pending_url = Some(target.clone());
            t.sx = 0.0;
            t.sy = 0.0;
            t.protected = false;
            self.hide_start_edit();
            self.paint_parent_now();
            self.layout_edits();
            self.update_window_title();
            self.start_load_active();
            self.persist_async();
            return;
        }
        let state = self.tabs[idx].state;
        match state {
            TabState::Live | TabState::Hidden => {
                let has_ctrl = self.tabs[idx].controller.is_some();
                if has_ctrl {
                    let t = &mut self.tabs[idx];
                    t.url = target.clone();
                    t.form_state = None;
                    t.form_blob = None;
                    t.needs_restore = false;
                    t.protected = false;
                    t.error = None;
                    t.pending_new_window = None;
                    t.loading = true;
                    if let Some(w) = &t.webview {
                        let w_target = wide(&target);
                        unsafe {
                            let _ = w.Navigate(PCWSTR(w_target.as_ptr()));
                        }
                    }
                    self.update_omnibox_text();
                    self.update_window_title();
                    self.focus_page();
                    self.invalidate();
                    self.persist_async();
                    return;
                }
                self.start_load_active();
            }
            TabState::Creating => {
                let t = &mut self.tabs[idx];
                t.pending_url = Some(target.clone());
                t.url = target;
                t.needs_restore = false;
                t.form_state = None;
                t.form_blob = None;
                self.update_window_title();
                self.persist_async();
            }
            TabState::Hibernating => {
                let t = &mut self.tabs[idx];
                t.pending_url = Some(target.clone());
                t.url = target;
                t.needs_restore = false;
                t.form_state = None;
                t.form_blob = None;
                self.update_window_title();
                self.persist_async();
            }
            TabState::Cold => {
                let t = &mut self.tabs[idx];
                t.url = target.clone();
                t.pending_url = Some(target);
                t.needs_restore = false;
                t.form_state = None;
                t.form_blob = None;
                t.error = None;
                t.title = url_title(&t.url);
                self.update_window_title();
                self.start_load_active();
                self.persist_async();
            }
            TabState::Error => {
                let t = &mut self.tabs[idx];
                t.url = target.clone();
                t.pending_url = Some(target);
                t.error = None;
                t.form_state = None;
                t.form_blob = None;
                t.needs_restore = false;
                Self::destroy_tab_webview(t);
                t.state = TabState::Cold;
                t.gen += 1;
                self.update_window_title();
                self.start_load_active();
            }
        }
        self.hide_start_edit();
        self.layout_edits();
    }

    pub(crate) fn new_tab_default(&mut self) {
        let settings = current_settings();
        if let Some(home) = settings.custom_homepage() {
            self.open_new_web_tab(&home, true);
        } else {
            self.open_new_start_tab();
        }
    }

    pub(crate) fn open_new_start_tab(&mut self) {
        let tick = self.tick_now();
        let mut t = Tab::new_start();
        t.last_used = tick;
        self.tabs.push(t);
        let idx = self.tabs.len() - 1;
        self.select_tab(idx);
        self.focus_address();
    }

    pub(crate) fn open_new_web_tab(&mut self, url: &str, foreground: bool) {
        let tick = self.tick_now();
        let mut t = Tab::new_web(url, false, None);
        t.last_used = tick;
        self.tabs.push(t);
        let idx = self.tabs.len() - 1;
        if foreground {
            self.select_tab(idx);
        } else {
            self.persist_async();
        }
    }

    pub(crate) fn select_tab(&mut self, idx: usize) {
        if idx >= self.tabs.len() {
            return;
        }
        if idx == self.active {
            if self.active_start() {
                self.focus_address();
            } else {
                // Clicking the active tab again also re-asserts the correct WebView visibility,
                // recovering from any transient mismatch.
                self.enforce_active_webview();
                self.invalidate();
            }
            return;
        }
        let old = self.active;
        // Hide + suspend the old tab, never destroying it here.
        if let Some(tab) = self.tabs.get_mut(old) {
            if tab.is_web() && tab.state == TabState::Live && tab.controller.is_some() {
                if let Some(c) = &tab.controller {
                    unsafe {
                        let _ = c.SetIsVisible(false);
                    }
                }
                if let Some(w) = &tab.webview {
                    if let Ok(w3) = w.cast::<ICoreWebView2_3>() {
                        let _ = unsafe {
                            w3.TrySuspend(&TrySuspendCompletedHandler::create(Box::new(|_, _| Ok(()))))
                        };
                    }
                }
                tab.state = TabState::Hidden;
                self.capture_async(old);
            }
        }
        self.active = idx;
        self.tabs[idx].last_used = self.tick_now();
        self.hover = Hover::None;
        self.scroll_active_into_view();
        // Paint the destination state before showing its native EDIT controls. This removes the
        // one-frame ghost of the Start search field over the previous tab's "Opening..." frame.
        self.hide_start_edit();
        self.enforce_active_webview();
        self.paint_parent_now();
        self.layout_edits();
        self.activate_active(true);
        self.update_omnibox_text();
        self.update_window_title();
        self.enforce_active_webview();
        self.persist_async();
        self.enforce_warm_cap();
        self.invalidate();
    }

    pub(crate) fn scroll_active_into_view(&mut self) {
        let m = self.tab_metrics();
        if m.max_scroll <= 0.0 {
            self.tab_scroll = 0.0;
            return;
        }
        let active = self.active;
        let (x, w) = self.tab_x(active);
        let x = x - (m.area_x - self.tab_scroll);
        let right = x + w;
        if x < self.tab_scroll {
            self.tab_scroll = x;
        } else if right > self.tab_scroll + m.area_w {
            self.tab_scroll = right - m.area_w;
        }
        self.tab_scroll = self.tab_scroll.clamp(0.0, m.max_scroll);
    }

    pub(crate) fn activate_active(&mut self, focus_page: bool) {
        let idx = self.active;
        let Some(tab) = self.tabs.get(idx) else { return };
        if tab.kind == TabKind::Start {
            unsafe {
                let _ = SetFocus(Some(self.addr_edit));
            }
            return;
        }
        let state = tab.state;
        let has_ctrl = tab.controller.is_some();
        match state {
            TabState::Live | TabState::Hidden => {
                if has_ctrl {
                    self.show_tab_webview(idx, true);
                    let used = self.tick_now();
                    if let Some(tab) = self.tabs.get_mut(idx) {
                        tab.state = TabState::Live;
                        tab.last_used = used;
                    }
                    if focus_page {
                        self.focus_page();
                    }
                } else {
                    self.start_load_active();
                }
            }
            TabState::Hibernating => {
                if has_ctrl {
                    // Make it visible while the pending capture completes; the hibernate callback
                    // notices that the tab became active and keeps it alive.
                    self.show_tab_webview(idx, true);
                }
            }
            TabState::Cold => self.start_load_active(),
            TabState::Creating => self.layout_webview_active(),
            TabState::Error => {}
        }
    }

    /// Single source of truth for which WebView is on screen. Hiding every other controller
    /// here (instead of only the previously active one) prevents stale-content races when tabs
    /// are switched quickly or while a controller is still being created.
    pub(crate) fn enforce_active_webview(&mut self) {
        let active = self.active;
        let bounds = self.content_rect();
        let blocked = self.overlay != Overlay::None || self.hidden_to_tray;
        let count = self.tabs.len();
        for i in 0..count {
            let Some(ctrl) = self.tabs[i].controller.clone() else { continue };
            let should_show = i == active
                && !blocked
                && matches!(self.tabs[i].state, TabState::Live | TabState::Hibernating);
            if should_show {
                if let Some(w) = &self.tabs[i].webview {
                    if let Ok(w3) = w.cast::<ICoreWebView2_3>() {
                        let _ = unsafe { w3.Resume() };
                    }
                }
                unsafe {
                    let _ = ctrl.SetBounds(bounds);
                    let _ = ctrl.SetIsVisible(true);
                }
            } else {
                unsafe {
                    let _ = ctrl.SetIsVisible(false);
                }
            }
        }
    }

    pub(crate) fn show_tab_webview(&mut self, idx: usize, visible: bool) {
        let bounds = self.content_rect();
        if let Some(tab) = self.tabs.get_mut(idx) {
            if let Some(w) = &tab.webview {
                if visible {
                    if let Ok(w3) = w.cast::<ICoreWebView2_3>() {
                        let _ = unsafe { w3.Resume() };
                    }
                }
            }
            if let Some(c) = &tab.controller {
                unsafe {
                    let _ = c.SetBounds(bounds);
                    let _ = c.SetIsVisible(visible);
                }
            }
        }
    }

    pub(crate) fn layout_webview_active(&mut self) {
        let bounds = self.content_rect();
        if let Some(tab) = self.active_tab() {
            if let Some(c) = &tab.controller {
                if tab.state == TabState::Live {
                    unsafe {
                        let _ = c.SetBounds(bounds);
                    }
                }
            }
        }
    }

    pub(crate) fn start_load_active(&mut self) {
        let idx = self.active;
        let Some(tab) = self.tabs.get(idx) else { return };
        if !tab.is_web() || tab.controller.is_some() || tab.state == TabState::Creating {
            return;
        }
        if tab.state == TabState::Error {
            return;
        }
        if self.env_error.is_some() {
            self.invalidate();
            return;
        }
        let env = match engine::environment() {
            Ok(Some(env)) => env,
            Ok(None) => {
                engine::request_environment(self.hwnd, false);
                self.invalidate();
                return;
            }
            Err(e) => {
                self.env_error = Some(e);
                self.invalidate();
                return;
            }
        };
        let bounds = self.content_rect();
        let generation = {
            let t = &mut self.tabs[idx];
            t.gen += 1;
            t.state = TabState::Creating;
            t.error = None;
            t.loading = true;
            t.gen
        };
        let nonce = self.tabs[idx].ensure_nonce();
        let script = engine::state_script(&nonce);
        let id = self.tabs[idx].id;
        let bg_argb = if self.palette.dark { 0x001B1917 } else { 0x00FFFFFF };
        engine::create_controller(
            &env,
            self.hwnd,
            self.is_private,
            id,
            generation,
            bounds,
            Some(script),
            bg_argb,
        );
        self.invalidate();
    }

    pub fn on_env_ready(&mut self, ok: bool) {
        if !ok {
            if let Some(err) = engine::env_error() {
                self.env_error = Some(err);
            } else {
                self.env_error = Some("WebView2 runtime is unavailable.".into());
            }
            self.env_error_reported = true;
            self.invalidate();
            return;
        }
        self.env_error = None;
        // Start the active tab if it was waiting for the environment.
        let idx = self.active;
        if let Some(tab) = self.tabs.get(idx) {
            if tab.is_web() && tab.controller.is_none() && tab.state == TabState::Cold {
                self.start_load_active();
            }
        }
        // Continue any pending new-window tabs that are still waiting.
        self.invalidate();
    }

    pub(crate) fn close_tab(&mut self, idx: usize) {
        if idx >= self.tabs.len() {
            return;
        }
        self.pending_external = None;
        let removed_active = idx == self.active;
        let tab = self.tabs.remove(idx);
        Self::destroy_tab(tab);
        if self.tabs.is_empty() {
            self.tabs.push(Tab::new_start());
            self.active = 0;
            self.tab_scroll = 0.0;
        } else if removed_active {
            self.active = idx.min(self.tabs.len() - 1);
            self.tab_scroll = self.tab_scroll.min(self.tab_metrics().max_scroll);
        } else if idx < self.active {
            self.active -= 1;
        }
        self.hide_start_edit();
        self.enforce_active_webview();
        self.paint_parent_now();
        self.layout_edits();
        self.activate_active(true);
        self.update_omnibox_text();
        self.update_window_title();
        self.enforce_active_webview();
        self.persist_async();
        self.enforce_warm_cap();
        self.invalidate();
    }

    pub(crate) fn destroy_tab_webview(tab: &mut Tab) {
        if let Some(c) = tab.controller.take() {
            unsafe {
                let _ = c.Close();
            }
        }
        tab.webview = None;
        tab.loading = false;
        tab.can_back = false;
        tab.can_forward = false;
        tab.pending_new_window = None;
    }

    pub(crate) fn destroy_tab(mut tab: Tab) {
        if let Some(pn) = tab.pending_new_window.take() {
            unsafe {
                let _ = pn.args.SetHandled(true);
                pn.deferral.Complete();
            }
        }
        Self::destroy_tab_webview(&mut tab);
    }

    pub(crate) fn cycle_tab(&mut self, dir: i32) {
        if self.tabs.len() <= 1 {
            return;
        }
        let n = self.tabs.len() as i32;
        let next = (self.active as i32 + dir).rem_euclid(n) as usize;
        self.select_tab(next);
    }

    pub(crate) fn select_tab_number(&mut self, num: usize) {
        if num >= 1 && num <= self.tabs.len() {
            self.select_tab(num - 1);
        }
    }

    pub fn on_shortcut(&mut self, vk: u32, ctrl: bool, shift: bool, alt: bool) -> bool {
        let vk = vk & 0xFF;
        let key = vk as u16;
        if self.overlay != Overlay::None {
            if vk == VK_ESCAPE.0 as u32 {
                match self.overlay {
                    Overlay::Settings => self.cancel_settings_overlay(),
                    Overlay::ConfirmDownload => self.confirm_download_cancel(),
                    Overlay::Vpn => self.close_vpn_overlay(),
                    Overlay::None => {}
                }
                return true;
            }
            return false;
        }
        if ctrl && shift && !alt && key == b'S' as u16 {
            self.capture_screenshot(self.active, false);
            return true;
        }
        if ctrl && shift && !alt && key == b'X' as u16 {
            self.start_clone_page(self.active);
            return true;
        }
        if ctrl && shift && !alt && key == b'Y' as u16 {
            self.translate_tab(self.active);
            return true;
        }
        if ctrl && !alt && key == b'T' as u16 && !shift {
            self.new_tab_default();
            self.focus_address();
            return true;
        }
        if ctrl && !alt && key == b'W' as u16 && !shift {
            self.close_tab(self.active);
            return true;
        }
        if ctrl && !alt && key == b'L' as u16 {
            self.focus_address();
            return true;
        }
        if ctrl && !alt && key == b'R' as u16 {
            self.reload_or_stop();
            return true;
        }
        if ctrl && !alt && key == b'J' as u16 {
            self.toggle_downloads_panel();
            return true;
        }
        if ctrl && !alt && key == b'N' as u16 && shift {
            let _ = Self::create_private(self.hwnd);
            return true;
        }
        if ctrl && key == VK_TAB.0 {
            self.cycle_tab(if shift { -1 } else { 1 });
            return true;
        }
        if ctrl && !alt && (b'1' as u16..=b'9' as u16).contains(&key) {
            self.select_tab_number((key - b'0' as u16) as usize);
            return true;
        }
        if !ctrl && key == VK_F5.0 {
            self.reload_or_stop();
            return true;
        }
        if alt && !ctrl && key == VK_LEFT.0 {
            self.go_back();
            return true;
        }
        if alt && !ctrl && key == VK_RIGHT.0 {
            self.go_forward();
            return true;
        }
        if key == VK_ESCAPE.0 {
            if self.fullscreen {
                self.set_fullscreen(false);
                return true;
            }
            if self.active_tab().map(|t| t.loading).unwrap_or(false) {
                self.reload_or_stop();
                return true;
            }
            return false;
        }
        false
    }

    pub(crate) fn set_fullscreen(&mut self, on: bool) {
        if self.fullscreen == on {
            return;
        }
        self.fullscreen = on;
        self.layout_edits();
        self.enforce_active_webview();
        self.invalidate();
    }

    pub(crate) fn retry_active_tab_if_needed(&mut self) {
        let idx = self.active;
        if let Some(tab) = self.tabs.get(idx) {
            if tab.is_web() && tab.controller.is_none() && matches!(tab.state, TabState::Cold | TabState::Creating) {
                if tab.state == TabState::Creating {
                    return;
                }
                self.start_load_active();
            }
        }
    }

    // -----------------------------------------------------------------------
    // Warm/cold lifecycle
    // -----------------------------------------------------------------------

    pub(crate) fn capture_async(&mut self, idx: usize) {
        let Some(tab) = self.tabs.get(idx) else { return };
        if tab.kind != TabKind::Web || tab.state == TabState::Hibernating || tab.state == TabState::Error {
            return;
        }
        let Some(w) = tab.webview.clone() else { return };
        let hwnd_raw = self.hwnd.0 as isize;
        let tab_id = tab.id;
        let gen = tab.gen;
        let script = wide(engine::CAPTURE_EXPR);
        let handler = ExecuteScriptCompletedHandler::create(Box::new(move |result, json| {
            if result.is_ok() {
                if let Some(state) = parse_capture_json(&json) {
                    with_window(hwnd_raw, |app| {
                        if let Some(i) = app.tab_index_by_id(tab_id) {
                            if app.tabs[i].gen == gen && app.tabs[i].state != TabState::Hibernating {
                                app.apply_captured_state(i, state, false);
                            }
                        }
                    });
                }
            }
            Ok(())
        }));
        let _ = unsafe { w.ExecuteScript(PCWSTR(script.as_ptr()), &handler) };
    }

    pub(crate) fn apply_captured_state(&mut self, idx: usize, state: FormState, persist: bool) {
        if idx >= self.tabs.len() {
            return;
        }
        let private = self.is_private;
        {
            let tab = &mut self.tabs[idx];
            tab.sx = state.sx;
            tab.sy = state.sy;
            tab.protected = state.protected;
            if !private {
                tab.form_blob = encrypt_json(&state);
            }
            tab.form_state = Some(state);
        }
        if persist && !private {
            self.persist_async();
        }
    }

    pub(crate) fn enforce_warm_cap(&mut self) {
        // One hibernation at a time keeps transitions simple and avoids races.
        if self.tabs.iter().any(|t| t.state == TabState::Hibernating) {
            return;
        }
        loop {
            let active = self.active;
            let hidden: Vec<(usize, u64)> = self
                .tabs
                .iter()
                .enumerate()
                .filter(|(i, t)| {
                    *i != active
                        && t.is_web()
                        && t.state == TabState::Hidden
                        && t.controller.is_some()
                        && !t.protected
                })
                .map(|(i, t)| (i, t.last_used))
                .collect();
            if hidden.len() <= WARM_CAP {
                break;
            }
            let (victim, _) = hidden.into_iter().min_by_key(|(_, used)| *used).unwrap();
            if !self.start_hibernate(victim) {
                break;
            }
            break;
        }
    }

    pub(crate) fn start_hibernate(&mut self, idx: usize) -> bool {
        let Some(tab) = self.tabs.get_mut(idx) else { return false };
        if !tab.is_web() || tab.protected || tab.controller.is_none() || tab.state != TabState::Hidden {
            return false;
        }
        let Some(w) = tab.webview.clone() else { return false };
        tab.state = TabState::Hibernating;
        let hwnd_raw = self.hwnd.0 as isize;
        let tab_id = tab.id;
        let gen = tab.gen;
        let script = wide(engine::CAPTURE_EXPR);
        let handler = ExecuteScriptCompletedHandler::create(Box::new(move |result, json| {
            let captured = if result.is_ok() { parse_capture_json(&json) } else { None };
            with_window(hwnd_raw, |app| {
                app.finish_hibernate(tab_id, gen, captured);
            });
            Ok(())
        }));
        if unsafe { w.ExecuteScript(PCWSTR(script.as_ptr()), &handler) }.is_err() {
            let tab = &mut self.tabs[idx];
            tab.state = TabState::Hidden;
            tab.protected = true;
            return false;
        }
        true
    }

    pub(crate) fn finish_hibernate(&mut self, tab_id: u64, gen: u64, captured: Option<FormState>) {
        let Some(idx) = self.tab_index_by_id(tab_id) else { return };
        if self.tabs[idx].gen != gen || self.tabs[idx].state != TabState::Hibernating {
            return;
        }
        let Some(state) = captured else {
            // Capture unavailable: keep the page alive rather than risk losing its state.
            let tab = &mut self.tabs[idx];
            tab.state = if tab.controller.is_some() { TabState::Hidden } else { TabState::Cold };
            tab.protected = true;
            if idx == self.active && tab.controller.is_some() {
                tab.state = TabState::Live;
                self.show_tab_webview(idx, true);
            }
            self.invalidate();
            return;
        };

        if idx != self.active {
            // Persist the captured form/scroll state durably before destroying the renderer.
            {
                let private = self.is_private;
                let tab = &mut self.tabs[idx];
                tab.sx = state.sx;
                tab.sy = state.sy;
                tab.protected = state.protected;
                if !private {
                    tab.form_blob = encrypt_json(&state);
                }
                tab.form_state = Some(state);
            }
            if !self.is_private {
                let saved = self.persist_sync();
                if !saved {
                    // Durability failed: keep the page warm and stop retrying this tab.
                    let tab = &mut self.tabs[idx];
                    tab.state = if tab.controller.is_some() { TabState::Hidden } else { TabState::Cold };
                    tab.protected = true;
                    self.invalidate();
                    return;
                }
            }
            let mut tab = self.tabs.remove(idx);
            Self::destroy_tab_webview(&mut tab);
            tab.state = TabState::Cold;
            self.tabs.insert(idx, tab);
            if idx < self.active {
                self.active -= 1;
            }
            self.scroll_active_into_view();
            self.invalidate();
            self.enforce_warm_cap();
        } else {
            // The user came back while capture was in flight: keep the live page.
            {
                let private = self.is_private;
                let tab = &mut self.tabs[idx];
                tab.sx = state.sx;
                tab.sy = state.sy;
                tab.protected = state.protected;
                if !private {
                    tab.form_blob = encrypt_json(&state);
                }
                tab.form_state = Some(state);
            }
            let pending = self.tabs[idx].pending_url.take();
            if let Some(url) = pending {
                let t = &mut self.tabs[idx];
                t.url = url.clone();
                t.needs_restore = false;
                t.form_state = None;
                t.form_blob = None;
                t.loading = true;
                if let Some(w) = &t.webview {
                    if let Ok(w3) = w.cast::<ICoreWebView2_3>() {
                        let _ = unsafe { w3.Resume() };
                    }
                    let wu = wide(&url);
                    let _ = unsafe { w.Navigate(PCWSTR(wu.as_ptr())) };
                }
                t.state = TabState::Live;
                self.show_tab_webview(idx, true);
                self.update_omnibox_text();
                self.update_window_title();
                self.focus_page();
            } else {
                self.tabs[idx].state = TabState::Live;
                self.show_tab_webview(idx, true);
            }
            self.persist_async();
            self.invalidate();
            self.enforce_warm_cap();
        }
    }

    // -----------------------------------------------------------------------
    // Persistence
    // -----------------------------------------------------------------------

    pub(crate) fn build_snapshot(&self) -> PersistedState {
        let mut active_id = self.tabs.get(self.active).map(|t| t.id).unwrap_or(0);
        let mut tabs = Vec::new();
        let mut sx = self.normal_rect.0;
        let mut sy = self.normal_rect.1;
        let mut sw = self.normal_rect.2;
        let mut sh = self.normal_rect.3;
        unsafe {
            let mut wr = RECT::default();
            if GetWindowRect(self.hwnd, &mut wr).is_ok() && wr.right > wr.left && wr.bottom > wr.top {
                if IsZoomed(self.hwnd).0 == 0 && IsIconic(self.hwnd).0 == 0 {
                    sx = wr.left;
                    sy = wr.top;
                    sw = wr.right - wr.left;
                    sh = wr.bottom - wr.top;
                }
            }
        }
        for t in &self.tabs {
            let mut title = t.title.clone();
            if t.kind == TabKind::Start {
                title = "New Tab".into();
            }
            tabs.push(StoredTab {
                id: t.id,
                kind: if t.kind == TabKind::Start { "start".into() } else { "web".into() },
                url: if t.kind == TabKind::Start { String::new() } else { t.url.clone() },
                title,
                sx: t.sx,
                sy: t.sy,
                form_blob: t.form_blob.clone(),
                pinned: t.pinned,
            });
        }
        if !tabs.iter().any(|t| t.id == active_id) {
            active_id = tabs.first().map(|t| t.id).unwrap_or(0);
        }
        PersistedState {
            version: VERSION,
            settings: current_settings(),
            window: WindowSnapshot {
                x: sx,
                y: sy,
                w: sw.max(640),
                h: sh.max(480),
                maximized: unsafe { IsZoomed(self.hwnd).0 != 0 },
                active_tab: active_id,
            },
            tabs,
            cookie_blob: self.cookie_blob.clone(),
            downloads: self
                .downloads
                .iter()
                .filter_map(|d| Self::stored_download_row(d))
                .collect(),
        }
    }

    fn stored_download_row(d: &ActiveDownload) -> Option<StoredDownload> {
        let st = d.status();
        if st == download::ST_CANCELED {
            return None;
        }
        let mut m = d.meta.clone();
        m.state = match st {
            download::ST_DONE => "done",
            download::ST_PAUSED => "paused",
            download::ST_INTERRUPTED => "interrupted",
            _ => "active",
        }
        .into();
        m.total = d.total();
        if st == download::ST_DONE {
            m.temp_path = String::new();
            if m.completed_at == 0 {
                m.completed_at = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|x| x.as_secs())
                    .unwrap_or(0);
            }
            m.error.clear();
        } else if d.native_op.is_some() || !m.managed {
            m.managed = false;
            m.temp_path = String::new();
        } else if m.temp_path.is_empty() {
            m.temp_path = download::part_path_for_id(&d.final_path, m.id)
                .to_string_lossy()
                .into_owned();
        }
        Some(m)
    }

    /// Every row is also mirrored to its own durable journal file. This is what keeps the
    /// download manager intact across crashes, tray exits and WebView2-native transfers.
    fn persist_download_journal(&self) {
        if self.is_private {
            return;
        }
        for d in &self.downloads {
            match Self::stored_download_row(d) {
                Some(row) => {
                    crate::download_journal::save(&row);
                }
                None => {
                    crate::download_journal::remove(d.meta.id);
                }
            }
        }
    }

    pub fn persist_async(&self) {
        if self.is_private || self.closing {
            return;
        }
        self.persist_download_journal();
        if let Some(store) = global_store() {
            store.save_async(&self.build_snapshot());
        }
    }

    pub fn persist_sync(&self) -> bool {
        if self.is_private {
            return true;
        }
        self.persist_download_journal();
        match global_store() {
            Some(store) => store.save_wait(&self.build_snapshot(), Duration::from_millis(1500)),
            None => true,
        }
    }

    pub(crate) fn on_exit_size_move(&mut self) {
        if self.is_private {
            return;
        }
        if !unsafe { IsZoomed(self.hwnd).0 != 0 } && !unsafe { IsIconic(self.hwnd).0 != 0 } {
            let mut r = RECT::default();
            if unsafe { GetWindowRect(self.hwnd, &mut r) }.is_ok() && r.right > r.left {
                self.normal_rect = (r.left, r.top, r.right - r.left, r.bottom - r.top);
            }
        }
        self.persist_async();
    }

    // -----------------------------------------------------------------------
    // Close
    // -----------------------------------------------------------------------

    pub(crate) fn on_close(&mut self) {
        if self.closing {
            return;
        }
        if !self.force_exit && !self.is_private && !self.hidden_to_tray && self.has_active_download() {
            // Closing the window while files are downloading keeps Rusta alive in the tray so
            // transfers continue. Launching Rusta again brings the window back.
            self.hide_to_tray();
            return;
        }
        self.closing = true;
        self.remove_tray_icon();
        self.disconnect_vpn("Disconnected");
        self.persist_download_journal();
        self.hidden_to_tray = false;
        if !self.downloads_panel.0.is_null() {
            let panel = self.downloads_panel;
            self.downloads_panel = HWND::default();
            unsafe {
                let _ = PostMessageW(Some(panel), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }
        if self.is_private {
            for tab in &mut self.tabs {
                Self::destroy_tab_webview(tab);
            }
            unsafe {
                let _ = DestroyWindow(self.hwnd);
            }
            return;
        }

        // Capture every live normal tab synchronously (with a strict time budget).
        let ids: Vec<u64> = self
            .tabs
            .iter()
            .filter(|t| t.is_web() && t.webview.is_some())
            .map(|t| t.id)
            .collect();
        for id in ids {
            let Some(idx) = self.tab_index_by_id(id) else { continue };
            let Some(w) = self.tabs[idx].webview.clone() else { continue };
            let state = crate::events::capture_sync(&w, Duration::from_millis(350));
            if let Some(state) = state {
                let tab = &mut self.tabs[idx];
                tab.sx = state.sx;
                tab.sy = state.sy;
                tab.protected = state.protected;
                tab.form_blob = encrypt_json(&state);
                tab.form_state = Some(state);
            }
        }

        // Back up cookies one last time.
        if let Some(w) = self.tabs.iter().find_map(|t| if t.webview.is_some() { t.webview.clone() } else { None }) {
            if let Some(cookies) = crate::events::backup_cookies_sync(&w, Duration::from_millis(600)) {
                if let Some(blob) = encrypt_json(&cookies) {
                    self.cookie_blob = Some(blob);
                }
            }
        }

        let _ = self.persist_sync();
        for tab in &mut self.tabs {
            Self::destroy_tab_webview(tab);
        }
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }

    pub(crate) fn on_destroy(&mut self) {
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_COOKIES);
            let _ = KillTimer(Some(self.hwnd), TIMER_ANIM);
        }
        for tab in &mut self.tabs {
            Self::destroy_tab_webview(tab);
        }
        for brush in self.gdi_brushes.values() {
            unsafe {
                let _ = DeleteObject(HGDIOBJ(brush.0));
            }
        }
        self.gdi_brushes.clear();
        G_OPEN_WINDOWS.with(|c| {
            let n = c.get().saturating_sub(1);
            c.set(n);
            if n == 0 {
                unsafe {
                    PostQuitMessage(0);
                }
            }
        });
    }

    pub(crate) fn on_timer(&mut self, id: usize) {
        match id {
            TIMER_COOKIES => {
                if !self.is_private {
                    self.periodic_cookie_backup();
                }
            }
            TIMER_ANIM => {
                crate::adblock::poll();
                self.poll_clone_jobs();
                self.poll_vpn();
                if let Some((_, at)) = &self.notice {
                    if at.elapsed() > Duration::from_millis(2300) {
                        self.notice = None;
                        self.invalidate();
                    } else {
                        self.invalidate();
                    }
                }
                let was_active = self.has_active_download();
                if self.overlay == Overlay::Vpn {
                    let d = self.vpn_scroll_target - self.vpn_scroll;
                    if d.abs() > 0.3 {
                        self.vpn_scroll += d * 0.32;
                        self.invalidate();
                    } else if d != 0.0 {
                        self.vpn_scroll = self.vpn_scroll_target;
                        self.invalidate();
                    }
                }
                self.update_downloads();
                let loading = self.active_tab().map(|t| t.loading).unwrap_or(false)
                    || self.has_active_download()
                    || was_active;
                if loading {
                    self.loading_phase += 0.20;
                    if self.loading_phase > std::f32::consts::TAU {
                        self.loading_phase -= std::f32::consts::TAU;
                    }
                    self.invalidate();
                }
            }
            _ => {}
        }
    }

    pub(crate) fn periodic_cookie_backup(&mut self) {
        if self.cookie_backup_in_flight || self.closing {
            return;
        }
        if self.last_cookie_backup.elapsed() < Duration::from_secs(9) {
            return;
        }
        self.last_cookie_backup = Instant::now();
        let Some(w) = self
            .tabs
            .iter()
            .find(|t| t.is_web() && t.webview.is_some() && t.state != TabState::Error)
            .and_then(|t| t.webview.clone())
        else {
            return;
        };
        self.cookie_backup_in_flight = true;
        crate::events::backup_cookies_async(self.hwnd.0 as isize, w);
    }

    pub(crate) fn on_cookies_backed_up(&mut self, cookies: Vec<engine::StoredCookie>) {
        self.cookie_backup_in_flight = false;
        if let Some(blob) = encrypt_json(&cookies) {
            if self.cookie_blob.as_deref() != Some(blob.as_str()) {
                self.cookie_blob = Some(blob);
                self.persist_async();
            }
        }
    }

    pub(crate) fn on_cookie_backup_failed(&mut self) {
        self.cookie_backup_in_flight = false;
    }

    // -----------------------------------------------------------------------
    // Download manager
    // -----------------------------------------------------------------------

    pub(crate) fn set_download_cookie(&mut self, id: u64, header: String) {
        if let Some(p) = self.pending_downloads.iter_mut().find(|p| p.id == id) {
            p.cookie_header = header.clone();
        }
        if let Some(p) = self.confirm_pending.as_mut() {
            if p.id == id {
                p.cookie_header = header.clone();
            }
        }
        if let Some(d) = self.downloads.iter_mut().find(|d| d.meta.id == id) {
            if d.cookie_header.is_empty() {
                d.cookie_header = header.clone();
                d.meta.cookie_blob = if header.is_empty() { None } else { dpapi_protect(header.as_bytes()) };
                self.persist_async();
            }
        }
    }

    fn reset_direct_download_tab(&mut self, url: &str) {
        let idx = self.active;
        let Some(tab) = self.tabs.get(idx) else { return };
        if !tab.is_web() || tab.url != url {
            return;
        }
        if tab.can_back {
            if let Some(w) = &tab.webview {
                let _ = unsafe { w.GoBack() };
            }
            return;
        }
        let t = &mut self.tabs[idx];
        Self::destroy_tab_webview(t);
        t.kind = TabKind::Start;
        t.url.clear();
        t.title = "New Tab".into();
        t.state = TabState::Cold;
        t.form_state = None;
        t.form_blob = None;
        t.needs_restore = false;
        t.error = None;
        t.pending_url = None;
        t.sx = 0.0;
        t.sy = 0.0;
        t.protected = false;
        t.gen += 1;
        self.update_omnibox_text();
        self.update_window_title();
        self.layout_edits();
        self.enforce_active_webview();
    }

    pub(crate) fn resume_downloads(&mut self) {
        let hwnd_raw = self.hwnd.0 as isize;
        let mut to_start: Vec<(u64, StoredDownload, Arc<download::Shared>, Arc<AtomicU8>, String)> = Vec::new();
        for d in &mut self.downloads {
            if d.started || d.native_op.is_some() {
                continue;
            }
            let Some(ctrl) = d.ctrl.clone() else { continue };
            if ctrl.load(Ordering::Relaxed) == download::CTRL_PAUSE || d.status() == download::ST_PAUSED {
                continue;
            }
            d.started = true;
            let mut meta = d.meta.clone();
            meta.total = d.total();
            meta.state = "active".into();
            to_start.push((d.meta.id, meta, d.shared.clone(), ctrl, d.cookie_header.clone()));
        }
        for (id, meta, shared, ctrl, cookie) in to_start {
            if download::spawn_worker(meta, shared, ctrl, cookie).is_none() {
                if let Some(d) = self.downloads.iter_mut().find(|d| d.meta.id == id) {
                    d.started = false;
                }
            }
        }
        let _ = hwnd_raw;
    }

    pub(crate) fn open_confirm_download(&mut self, p: PendingDownload) {
        if self.overlay != Overlay::None {
            // Put it back at the front; it will be shown after the current overlay closes.
            self.pending_downloads.insert(0, p);
            return;
        }
        let path_text = p.default_path.to_string_lossy().to_string();
        self.confirm_pending = Some(p);
        self.confirm_error = None;
        self.confirm_overwrite = false;
        self.overlay = Overlay::ConfirmDownload;
        set_window_text(self.confirm_path_edit, &path_text);
        if let Some(tab) = self.tabs.get(self.active) {
            if let Some(c) = &tab.controller {
                let _ = unsafe { c.SetIsVisible(false) };
            }
        }
        self.layout_edits();
        self.invalidate();
        unsafe {
            let _ = SetFocus(Some(self.confirm_path_edit));
            SendMessageW(self.confirm_path_edit, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
        }
    }

    fn close_confirm_overlay_ui(&mut self) {
        self.overlay = Overlay::None;
        self.confirm_pending = None;
        self.confirm_error = None;
        self.confirm_overwrite = false;
        self.layout_edits();
        let idx = self.active;
        if let Some(tab) = self.tabs.get(idx) {
            if tab.is_web() && matches!(tab.state, TabState::Live | TabState::Hibernating) && tab.controller.is_some() {
                self.show_tab_webview(idx, true);
            }
        }
        self.invalidate();
        if !self.pending_downloads.is_empty() && !self.closing {
            unsafe {
                let _ = PostMessageW(Some(self.hwnd), WM_APP_DOWNLOADS, WPARAM(0), LPARAM(0));
            }
        }
    }

    pub(crate) fn confirm_download_cancel(&mut self) {
        let Some(p) = self.confirm_pending.take() else {
            self.overlay = Overlay::None;
            return;
        };
        let _ = unsafe {
            p.args.SetCancel(true);
            p.args.SetHandled(true);
            p.deferral.Complete()
        };
        self.close_confirm_overlay_ui();
        unsafe {
            let _ = SetFocus(Some(self.hwnd));
        }
    }

    pub(crate) fn confirm_download_save(&mut self) {
        let Some(p) = self.confirm_pending.as_ref() else {
            return;
        };
        let default_name = p
            .default_path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "download".into());
        let raw = get_window_text(self.confirm_path_edit);
        let trimmed = raw.trim().trim_matches('"').to_string();
        if trimmed.is_empty() {
            self.confirm_error = Some("Enter a file name or a full path.".into());
            self.invalidate();
            return;
        }
        let mut path = PathBuf::from(&trimmed);
        if path.is_dir() || trimmed.ends_with('\\') || trimmed.ends_with('/') {
            path = path.join(&default_name);
        }
        if path.file_name().is_none() {
            self.confirm_error = Some("Enter a valid file name.".into());
            self.invalidate();
            return;
        }
        if !path.is_absolute() {
            path = crate::window::downloads_dir().join(path);
        }
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() && !parent.exists() {
                if let Err(e) = std::fs::create_dir_all(parent) {
                    self.confirm_error = Some(format!("The destination folder could not be created: {e}"));
                    self.invalidate();
                    return;
                }
            }
        }
        if path.exists() && !self.confirm_overwrite {
            let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            self.confirm_overwrite = true;
            self.confirm_error = Some(format!("{name} already exists. Choose Download again to replace it."));
            self.invalidate();
            return;
        }
        let p = self.confirm_pending.take().unwrap();
        let download_url = p.url.clone();
        self.overlay = Overlay::None;
        self.confirm_error = None;
        self.confirm_overwrite = false;
        self.layout_edits();
        self.finalize_download(p, path);
        // If this tab was opened only to reach the download URL, return it to Rusta Start so
        // restarting the browser does not trigger the same download again (no blank download tab).
        self.reset_direct_download_tab(&download_url);
        let idx = self.active;
        if let Some(tab) = self.tabs.get(idx) {
            if tab.is_web() && matches!(tab.state, TabState::Live | TabState::Hibernating) && tab.controller.is_some() {
                self.show_tab_webview(idx, true);
            }
        }
        self.enforce_active_webview();
        self.invalidate();
        if !self.pending_downloads.is_empty() && !self.closing {
            unsafe {
                let _ = PostMessageW(Some(self.hwnd), WM_APP_DOWNLOADS, WPARAM(0), LPARAM(0));
            }
        }
    }

    fn finalize_download(&mut self, p: PendingDownload, path: PathBuf) {
        let file_name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "download".into());
        let hwnd_raw = self.hwnd.0 as isize;
        if p.managed {
            // Suppress WebView2's own transfer; our resumable downloader takes over.
            let _ = unsafe {
                p.args.SetCancel(true);
                p.args.SetHandled(true);
                p.deferral.Complete()
            };
            let temp = download::part_path_for_id(&path, p.id);
            let _ = std::fs::remove_file(&temp);
            let cookie_blob = if p.cookie_header.trim().is_empty() {
                None
            } else {
                dpapi_protect(p.cookie_header.as_bytes())
            };
            let meta = StoredDownload {
                id: p.id,
                url: p.url.clone(),
                path: path.to_string_lossy().into_owned(),
                temp_path: temp.to_string_lossy().into_owned(),
                file_name,
                total: 0,
                state: "active".into(),
                cookie_blob,
                created_at: p.created_at,
                managed: true,
                source_kind: String::new(),
                page_url: String::new(),
                referer: String::new(),
                user_agent: String::new(),
                error: String::new(),
                completed_at: 0,
                retry_count: 0,
            };
        let shared = download::Shared::new(0, 0, download::ST_ACTIVE);
            let ctrl = Arc::new(AtomicU8::new(download::CTRL_RUN));
            let handle = download::spawn_worker(meta.clone(), shared.clone(), ctrl.clone(), p.cookie_header.clone());
            self.downloads.push(ActiveDownload {
                meta,
                shared,
                ctrl: Some(ctrl),
                native_op: None,
                speed: 0.0,
                last_bytes: 0,
                last_sample: Instant::now(),
                final_path: path,
                cookie_header: p.cookie_header,
                started: handle.is_some(),
            });
            self.dl_persist_dirty = true;
            self.last_dl_persist = Instant::now();
            self.persist_async();
        } else {
            // blob:/data: downloads stay native in WebView2 (not resumable, but durably
            // journaled so they never disappear from the manager after a restart).
            let wpath = wide(&path.to_string_lossy());
            let _ = unsafe {
                p.args.SetResultFilePath(PCWSTR(wpath.as_ptr()));
                p.args.SetCancel(false);
                p.args.SetHandled(true);
                p.deferral.Complete()
            };
            crate::events::register_native_download_events(&p.op, p.id, hwnd_raw);
            let mut total: i64 = 0;
            let _ = unsafe { p.op.TotalBytesToReceive(&mut total) };
            let total = total.max(0) as u64;
            let meta = StoredDownload {
                id: p.id,
                url: p.url.clone(),
                path: path.to_string_lossy().into_owned(),
                temp_path: String::new(),
                file_name,
                total,
                state: "active".into(),
                cookie_blob: None,
                created_at: p.created_at,
                managed: false,
                source_kind: String::new(),
                page_url: String::new(),
                referer: String::new(),
                user_agent: String::new(),
                error: String::new(),
                completed_at: 0,
                retry_count: 0,
            };
            self.downloads.push(ActiveDownload {
                meta,
                shared: download::Shared::new(0, total, download::ST_ACTIVE),
                ctrl: None,
                native_op: Some(p.op),
                speed: 0.0,
                last_bytes: 0,
                last_sample: Instant::now(),
                final_path: path,
                cookie_header: String::new(),
                started: true,
            });
            self.persist_async();
        }
    }

    pub(crate) fn apply_native_progress(&mut self, id: u64, received: u64, total: u64, finished: bool, interrupted: bool) {
        let mut changed = false;
        if let Some(d) = self.downloads.iter_mut().find(|d| d.meta.id == id) {
            d.shared.received.store(received, Ordering::Relaxed);
            if total > 0 {
                d.shared.total.store(total, Ordering::Relaxed);
                d.meta.total = total;
            }
            if finished {
                d.shared.status.store(download::ST_DONE, Ordering::Relaxed);
                d.meta.state = "done".into();
                d.meta.completed_at = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|x| x.as_secs())
                    .unwrap_or(0);
                d.meta.error.clear();
                changed = true;
            } else if interrupted {
                d.shared.status.store(download::ST_INTERRUPTED, Ordering::Relaxed);
                d.meta.state = "interrupted".into();
                d.meta.error = "Interrupted".into();
                changed = true;
            }
        }
        if changed {
            self.persist_sync();
        }
        self.invalidate();
    }

    pub(crate) fn update_downloads(&mut self) {
        let now = Instant::now();
        let mut active = false;
        let mut changed = false;
        for d in &mut self.downloads {
            let st = d.status();
            let rec = d.received();
            let tot = d.total();
            match st {
                download::ST_ACTIVE => {
                    active = true;
                    let dt = now.duration_since(d.last_sample).as_secs_f64();
                    if dt >= 0.20 {
                        let inst = rec.saturating_sub(d.last_bytes) as f64 / dt;
                        d.speed = if d.speed <= 0.0 { inst } else { d.speed * 0.60 + inst * 0.40 };
                        d.last_bytes = rec;
                        d.last_sample = now;
                    }
                    if d.meta.state != "active" {
                        d.meta.state = "active".into();
                        changed = true;
                    }
                }
                download::ST_RETRY => {
                    active = true;
                    d.speed = 0.0;
                    d.last_bytes = rec;
                    d.last_sample = now;
                }
                download::ST_DONE => {
                    d.speed = 0.0;
                    if d.meta.state != "done" {
                        d.meta.state = "done".into();
                        d.meta.total = tot;
                        d.meta.temp_path = String::new();
                        changed = true;
                    }
                }
                download::ST_PAUSED => {
                    d.speed = 0.0;
                    if d.meta.state != "paused" {
                        d.meta.state = "paused".into();
                        changed = true;
                    }
                }
                download::ST_INTERRUPTED => {
                    d.speed = 0.0;
                    if d.meta.state != "interrupted" {
                        d.meta.state = "interrupted".into();
                        changed = true;
                    }
                }
                _ => {}
            }
        }
        if changed {
            self.persist_download_journal();
        }
        self.dl_persist_dirty |= changed || active;
        if self.dl_persist_dirty && now.duration_since(self.last_dl_persist) >= Duration::from_millis(800) {
            self.last_dl_persist = now;
            self.dl_persist_dirty = false;
            self.persist_async();
        }
        if self.hidden_to_tray && !self.closing && !self.has_active_download() {
            // All background transfers finished: persist and leave the tray so no idle
            // WebView2/browser process stays in memory.
            self.force_exit = true;
            self.hidden_to_tray = false;
            self.remove_tray_icon();
            let _ = self.persist_sync();
            unsafe {
                let _ = PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }
    }

    pub(crate) fn download_action(&mut self, id: u64, action: &str) {
        let Some(idx) = self.downloads.iter().position(|d| d.meta.id == id) else { return };
        match action {
            "pause" => {
                if let Some(op) = self.downloads[idx].native_op.clone() {
                    let _ = unsafe { op.Pause() };
                }
                if let Some(ctrl) = &self.downloads[idx].ctrl {
                    ctrl.store(download::CTRL_PAUSE, Ordering::Relaxed);
                }
                self.downloads[idx].shared.status.store(download::ST_PAUSED, Ordering::Relaxed);
                self.downloads[idx].meta.state = "paused".into();
                self.downloads[idx].speed = 0.0;
                self.persist_async();
            }
            "resume" => {
                let st = self.downloads[idx].status();
                if st == download::ST_DONE {
                    return;
                }
                if st == download::ST_INTERRUPTED
                    && self.downloads[idx].native_op.is_none()
                    && self.downloads[idx].ctrl.is_none()
                {
                    return;
                }
                if let Some(op) = self.downloads[idx].native_op.clone() {
                    if unsafe { op.Resume() }.is_err() {
                        return;
                    }
                }
                if let Some(ctrl) = &self.downloads[idx].ctrl {
                    ctrl.store(download::CTRL_RUN, Ordering::Relaxed);
                }
                self.downloads[idx].shared.status.store(download::ST_ACTIVE, Ordering::Relaxed);
                self.downloads[idx].shared.retry_in_ms.store(0, Ordering::Relaxed);
                self.downloads[idx].meta.state = "active".into();
                self.downloads[idx].meta.error.clear();
                self.downloads[idx].last_sample = Instant::now();
                self.downloads[idx].last_bytes = self.downloads[idx].received();
                self.persist_async();
                // A worker that was restored as paused may not have a thread yet.
                if self.downloads[idx].native_op.is_none() && !self.downloads[idx].started {
                    let d = &mut self.downloads[idx];
                    if let Some(ctrl) = d.ctrl.clone() {
                        let mut meta = d.meta.clone();
                        meta.total = d.total();
                        meta.state = "active".into();
                        let handle = download::spawn_worker(meta, d.shared.clone(), ctrl, d.cookie_header.clone());
                        d.started = handle.is_some();
                    }
                }
            }
            "cancel" => {
                if let Some(op) = &self.downloads[idx].native_op {
                    let _ = unsafe { op.Cancel() };
                }
                if let Some(ctrl) = &self.downloads[idx].ctrl {
                    ctrl.store(download::CTRL_CANCEL, Ordering::Relaxed);
                }
                if self.downloads[idx].status() != download::ST_DONE {
                    let temp = self.downloads[idx].meta.temp_path.clone();
                    if !temp.is_empty() {
                        let _ = std::fs::remove_file(temp);
                    }
                }
                self.downloads.remove(idx);
                crate::download_journal::remove(id);
                self.persist_async();
            }
            "open" => {
                let p = self.downloads[idx].final_path.clone();
                if p.exists() {
                    let w = wide(&p.to_string_lossy());
                    let _ = unsafe { ShellExecuteW(Some(self.hwnd), w!("open"), PCWSTR(w.as_ptr()), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL) };
                }
            }
            "folder" => {
                let p = self.downloads[idx].final_path.clone();
                if let Some(parent) = p.parent() {
                    let w = wide(&parent.to_string_lossy());
                    let _ = unsafe { ShellExecuteW(Some(self.hwnd), w!("open"), PCWSTR(w.as_ptr()), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL) };
                }
            }
            "open_downloads" => self.open_downloads_folder(),
            _ => {}
        }
        self.invalidate();
    }

    // -----------------------------------------------------------------------
    // Tray / background downloads
    // -----------------------------------------------------------------------

    fn tray_nid(&self) -> NOTIFYICONDATAW {
        let mut nid: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
        nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = self.hwnd;
        nid.uID = TRAY_UID;
        nid
    }

    pub(crate) fn add_tray_icon(&mut self) {
        if self.tray_added {
            return;
        }
        let mut nid = self.tray_nid();
        nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        nid.uCallbackMessage = WM_APP_TRAY;
        nid.hIcon = unsafe {
            let (sx, sy) = (GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON));
            let icon = load_app_icon(sx, sy);
            if icon.0.is_null() {
                LoadIconW(None, IDI_APPLICATION).unwrap_or_default()
            } else {
                icon
            }
        };
        let tip: Vec<u16> = "Rusta \u{2014} downloads running".encode_utf16().take(127).collect();
        for (i, ch) in tip.into_iter().enumerate() {
            nid.szTip[i] = ch;
        }
        let ok = unsafe { Shell_NotifyIconW(NIM_ADD, &nid) };
        self.tray_added = ok.0 != 0;
    }

    pub(crate) fn remove_tray_icon(&mut self) {
        if !self.tray_added {
            return;
        }
        let nid = self.tray_nid();
        let _ = unsafe { Shell_NotifyIconW(NIM_DELETE, &nid) };
        self.tray_added = false;
    }

    fn checkpoint_and_destroy_live_tabs(&mut self) {
        let ids: Vec<u64> = self
            .tabs
            .iter()
            .filter(|t| t.is_web() && t.webview.is_some())
            .map(|t| t.id)
            .collect();
        for id in ids {
            let Some(idx) = self.tab_index_by_id(id) else { continue };
            let Some(w) = self.tabs[idx].webview.clone() else { continue };
            let state = crate::events::capture_sync(&w, Duration::from_millis(350));
            if let Some(state) = state {
                let tab = &mut self.tabs[idx];
                tab.sx = state.sx;
                tab.sy = state.sy;
                tab.protected = state.protected;
                tab.form_blob = encrypt_json(&state);
                tab.form_state = Some(state);
            }
        }
        if let Some(w) = self.tabs.iter().find_map(|t| if t.webview.is_some() { t.webview.clone() } else { None }) {
            if let Some(cookies) = crate::events::backup_cookies_sync(&w, Duration::from_millis(600)) {
                if let Some(blob) = encrypt_json(&cookies) {
                    self.cookie_blob = Some(blob);
                }
            }
        }
        let active = self.active;
        for (i, tab) in self.tabs.iter_mut().enumerate() {
            if tab.is_web() {
                Self::destroy_tab_webview(tab);
                if i != active {
                    tab.state = TabState::Cold;
                } else {
                    tab.state = TabState::Cold;
                    tab.gen += 1;
                }
            }
        }
        self.hover = Hover::None;
    }

    pub(crate) fn hide_to_tray(&mut self) {
        if self.hidden_to_tray {
            return;
        }
        if !self.downloads_panel.0.is_null() {
            let existing = self.downloads_panel;
            self.downloads_panel = HWND::default();
            let _ = unsafe { PostMessageW(Some(existing), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        }
        self.hidden_to_tray = true;
        self.checkpoint_and_destroy_live_tabs();
        // Keep panels consistent if any overlay was open.
        self.overlay = Overlay::None;
        self.confirm_pending = None;
        self.confirm_error = None;
        self.confirm_overwrite = false;
        self.settings_dialog_active = false;
        self.layout_edits();
        let _ = self.persist_sync();
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
        self.add_tray_icon();
    }

    pub(crate) fn restore_from_tray(&mut self) {
        if !self.hidden_to_tray {
            return;
        }
        self.hidden_to_tray = false;
        self.remove_tray_icon();
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_SHOW);
            if IsIconic(self.hwnd).0 != 0 {
                let _ = ShowWindow(self.hwnd, SW_RESTORE);
            }
            let _ = SetForegroundWindow(self.hwnd);
        }
        self.active = self.active.min(self.tabs.len().saturating_sub(1));
        self.layout_edits();
        self.activate_active(true);
        self.update_omnibox_text();
        self.update_window_title();
        self.invalidate();
    }

    pub(crate) fn exit_from_tray(&mut self) {
        self.force_exit = true;
        self.remove_tray_icon();
        self.hidden_to_tray = false;
        self.closing = false;
        self.on_close();
    }

    pub(crate) fn show_tray_menu(&mut self) {
        unsafe {
            let Ok(menu) = CreatePopupMenu() else { return };
            let _ = AppendMenuW(menu, MF_STRING, 1, w!("Open Rusta"));
            let _ = AppendMenuW(menu, MF_STRING, 2, w!("Exit Rusta"));
            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let _ = SetForegroundWindow(self.hwnd);
            let cmd = TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN | TPM_LEFTALIGN,
                pt.x,
                pt.y,
                Some(0),
                self.hwnd,
                None,
            )
            .0;
            let _ = DestroyMenu(menu);
            let _ = PostMessageW(Some(self.hwnd), WM_NULL, WPARAM(0), LPARAM(0));
            if cmd == 1 {
                self.restore_from_tray();
            } else if cmd == 2 {
                self.exit_from_tray();
            }
        }
    }

    pub(crate) fn on_settings_changed_external(&mut self) {
        self.update_omnibox_text();
        self.layout_edits();
        self.invalidate();
    }
}

// ---------------------------------------------------------------------------
// Window procedure
// ---------------------------------------------------------------------------

pub unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        if msg == WM_CREATE { crate::debug::log(&format!("top WM_CREATE hwnd={hwnd:?}")); }
        if msg == WM_NCCREATE {
            let cs = &*(lparam.0 as *const CREATESTRUCTW);
            let ptr = cs.lpCreateParams as *mut BrowserWindow;
            crate::debug::log(&format!("WM_NCCREATE lp={:?}", cs.lpCreateParams));
            if !ptr.is_null() {
                (*ptr).hwnd = hwnd;
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, ptr as isize);
            }
            return DefWindowProcW(hwnd, msg, wparam, lparam);
        }
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut BrowserWindow;
        if ptr.is_null() {
            if msg == WM_CREATE { crate::debug::log("WM_CREATE with null userdata"); }
            return DefWindowProcW(hwnd, msg, wparam, lparam);
        }
        let app = &mut *ptr;
        match msg {
            WM_COMMAND => {
                let code = ((wparam.0 >> 16) & 0xFFFF) as u32;
                let ctrl = HWND(lparam.0 as *mut core::ffi::c_void);
                if code == 0x0300 && ctrl == app.addr_edit {
                    app.on_address_edited();
                }
                LRESULT(0)
            }
            crate::suggest_popup::WM_APP_SUGGEST_PICK => {
                app.accept_suggestion(wparam.0 as i32);
                LRESULT(0)
            }
            WM_NCCALCSIZE => {
                if wparam.0 != 0 {
                    // Full custom frame: the whole window becomes client area. When maximized,
                    // clamp the client rect to the monitor work area so the tab strip and window
                    // buttons are not pushed off-screen and the taskbar stays visible.
                    if IsZoomed(hwnd).0 != 0 {
                        let mon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
                        let mut mi = MONITORINFO {
                            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                            ..Default::default()
                        };
                        if GetMonitorInfoW(mon, &mut mi).0 != 0 {
                            let params = &mut *(lparam.0 as *mut NCCALCSIZE_PARAMS);
                            params.rgrc[0] = mi.rcWork;
                        }
                    }
                    return LRESULT(0);
                }
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
            WM_NCHITTEST => {
                let def = DefWindowProcW(hwnd, msg, wparam, lparam);
                if def.0 == HTCLIENT as isize {
                    let mut pt = POINT {
                        x: ((lparam.0 & 0xFFFF) as i16) as i32,
                        y: (((lparam.0 >> 16) & 0xFFFF) as i16) as i32,
                    };
                    let _ = ScreenToClient(hwnd, &mut pt);
                    if app.is_caption_point(pt.x as f32 / app.dpi.max(0.1), pt.y as f32 / app.dpi.max(0.1)) {
                        return LRESULT(2);
                    }
                }
                def
            }
            WM_CREATE => {
                crate::debug::log("arm WM_CREATE");
                app.on_create();
                LRESULT(0)
            }
            WM_SIZE => {
                let w = (lparam.0 & 0xFFFF) as i32;
                let h = ((lparam.0 >> 16) & 0xFFFF) as i32;
                let sizing_min = wparam.0 == SIZE_MINIMIZED as usize;
                if w > 0 && h > 0 {
                    let mut cw = w;
                    let mut chh = h;
                    // On a maximized custom frame Windows can report the outer window size while
                    // the client is clipped to the monitor work area. Keep our layout on the same
                    // work-area dimensions so no black band is left at the bottom.
                    if IsZoomed(hwnd).0 != 0 {
                        let mon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
                        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
                        if GetMonitorInfoW(mon, &mut mi).0 != 0 {
                            cw = mi.rcWork.right - mi.rcWork.left;
                            chh = mi.rcWork.bottom - mi.rcWork.top;
                        }
                    }
                    app.w = cw;
                    app.h = chh;
                    if let Some(gfx) = app.gfx.as_mut() {
                        gfx.resize(cw as u32, chh as u32);
                    }
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
                app.scroll_active_into_view();
                app.layout_edits();
                app.enforce_active_webview();
                if sizing_min {
                    for i in 0..app.tabs.len() {
                        if app.tabs[i].state == TabState::Live && app.tabs[i].controller.is_some() {
                            if let Some(c) = &app.tabs[i].controller {
                                let _ = c.SetIsVisible(false);
                            }
                            if let Some(wv) = &app.tabs[i].webview {
                                if let Ok(w3) = wv.cast::<ICoreWebView2_3>() {
                                    let _ = w3.TrySuspend(&TrySuspendCompletedHandler::create(Box::new(|_, _| Ok(()))));
                                }
                            }
                        }
                    }
                } else if wparam.0 == SIZE_RESTORED as usize || wparam.0 == SIZE_MAXIMIZED as usize {
                    app.enforce_active_webview();
                }
                app.invalidate();
                LRESULT(0)
            }
            WM_GETMINMAXINFO => {
                let mmi = &mut *(lparam.0 as *mut MINMAXINFO);
                mmi.ptMinTrackSize.x = (app.s(700.0)).round() as i32;
                mmi.ptMinTrackSize.y = (app.s(460.0)).round() as i32;
                LRESULT(0)
            }
            WM_DPICHANGED => {
                let new_dpi = ((wparam.0 >> 16) & 0xFFFF) as f32;
                if new_dpi > 0.0 {
                    app.dpi = new_dpi / 96.0;
                    let r = &*(lparam.0 as *const RECT);
                    let _ = SetWindowPos(
                        hwnd,
                        None,
                        r.left,
                        r.top,
                        r.right - r.left,
                        r.bottom - r.top,
                        SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                    app.recreate_edit_fonts();
                    app.invalidate();
                }
                LRESULT(0)
            }
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let _ = BeginPaint(hwnd, &mut ps);
                app.paint();
                let _ = EndPaint(hwnd, &ps);
                LRESULT(0)
            }
            WM_ERASEBKGND => LRESULT(1),
            WM_CTLCOLOREDIT => {
                let hdc = HDC(wparam.0 as *mut c_void);
                let edit = HWND(lparam.0 as *mut c_void);
                let focused = GetFocus() == edit;
                let argb = if edit == app.search_edit || edit == app.home_edit || edit == app.confirm_path_edit {
                    app.settings_field_bg()
                } else if edit == app.start_edit {
                    app.start_pill_color()
                } else if focused {
                    app.palette.pill_focus
                } else {
                    app.palette.pill
                };
                let fg = app.palette.text;
                let brush = get_gdi_brush(app, argb);
                SetBkColor(hdc, COLORREF(gdi_color(argb)));
                SetTextColor(hdc, COLORREF(gdi_color(fg)));
                SetBkMode(hdc, OPAQUE);
                LRESULT(brush.0 as isize)
            }
            WM_LBUTTONDOWN => {
                let x = ((lparam.0 & 0xFFFF) as i16) as f32 / app.dpi.max(0.1);
                let y = (((lparam.0 >> 16) & 0xFFFF) as i16) as f32 / app.dpi.max(0.1);
                let _ = SetFocus(Some(hwnd));
                app.on_lbutton_down(x, y);
                LRESULT(0)
            }
            WM_RBUTTONUP => {
                let x = ((lparam.0 & 0xFFFF) as i16) as f32 / app.dpi.max(0.1);
                let y = (((lparam.0 >> 16) & 0xFFFF) as i16) as f32 / app.dpi.max(0.1);
                app.on_rbutton_down(x, y);
                LRESULT(0)
            }
            WM_MBUTTONDOWN => {
                let x = ((lparam.0 & 0xFFFF) as i16) as f32 / app.dpi.max(0.1);
                let y = (((lparam.0 >> 16) & 0xFFFF) as i16) as f32 / app.dpi.max(0.1);
                app.on_middle_down(x, y);
                LRESULT(0)
            }
            WM_MOUSEMOVE => {
                let x = ((lparam.0 & 0xFFFF) as i16) as f32 / app.dpi.max(0.1);
                let y = (((lparam.0 >> 16) & 0xFFFF) as i16) as f32 / app.dpi.max(0.1);
                app.on_mouse_move(x, y);
                let mut tme = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                let _ = TrackMouseEvent(&mut tme);
                LRESULT(0)
            }
            WM_MOUSELEAVE => {
                app.on_mouse_leave();
                LRESULT(0)
            }
            WM_MOUSEWHEEL => {
                let mut pt = POINT {
                    x: ((lparam.0 & 0xFFFF) as i16) as i32,
                    y: (((lparam.0 >> 16) & 0xFFFF) as i16) as i32,
                };
                let _ = ScreenToClient(hwnd, &mut pt);
                let delta = (((wparam.0 >> 16) & 0xFFFF) as i16) as i32;
                if app.overlay == Overlay::Vpn {
                    app.vpn_scroll_by(-(delta as f32) / 120.0 * app.s(58.0));
                    return LRESULT(0);
                }
                app.on_wheel(pt.x as f32 / app.dpi.max(0.1), pt.y as f32 / app.dpi.max(0.1), delta);
                LRESULT(0)
            }
            WM_SETCURSOR => {
                let x = 0;
                let _ = x;
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
            WM_KEYDOWN => {
                let vk = wparam.0 as u32;
                let ctrl = (GetKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0;
                if app.overlay != Overlay::None {
                    let shift_key = (GetKeyState(VK_SHIFT.0 as i32) as u16 & 0x8000) != 0;
                    if vk == VK_ESCAPE.0 as u32 {
                        match app.overlay {
                            Overlay::Settings => app.cancel_settings_overlay(),
                            Overlay::ConfirmDownload => app.confirm_download_cancel(),
                            Overlay::Vpn => app.close_vpn_overlay(),
                            Overlay::None => {}
                        }
                        return LRESULT(0);
                    }
                    if vk == VK_RETURN.0 as u32 {
                        match app.overlay {
                            Overlay::Settings => app.save_settings_overlay(),
                            Overlay::ConfirmDownload => app.confirm_download_save(),
                            Overlay::Vpn => {}
                            Overlay::None => {}
                        }
                        return LRESULT(0);
                    }
                    if vk == VK_TAB.0 as u32 && app.overlay == Overlay::Settings {
                        app.overlay_tab(shift_key);
                        return LRESULT(0);
                    }
                }
                let shift = (GetKeyState(VK_SHIFT.0 as i32) as u16 & 0x8000) != 0;
                let alt = (GetKeyState(VK_MENU.0 as i32) as u16 & 0x8000) != 0;
                if app.on_shortcut(vk, ctrl, shift, alt) {
                    return LRESULT(0);
                }
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
            WM_CHAR => {
                // Typing while the start page / empty chrome has focus goes to the address bar.
                if app.overlay == Overlay::None && GetFocus() != app.addr_edit && GetFocus() != app.start_edit {
                    let ch = wparam.0 as u32;
                    if (0x20..0x110000).contains(&ch) && ch != 0x7F {
                        if app.active_start() {
                            SetFocus(Some(app.addr_edit));
                            SendMessageW(app.addr_edit, WM_CHAR, Some(wparam), Some(lparam));
                            return LRESULT(0);
                        }
                    }
                }
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
            WM_APP_EDIT_SUBMIT => {
                if wparam.0 == 1 {
                    app.submit_omnibox();
                } else if wparam.0 == 2 {
                    app.submit_start_search();
                } else if app.overlay == Overlay::Settings {
                    app.save_settings_overlay();
                } else if app.overlay == Overlay::ConfirmDownload {
                    app.confirm_download_save();
                }
                LRESULT(0)
            }
            WM_APP_OVERLAY_TAB => {
                app.overlay_tab(wparam.0 != 0);
                LRESULT(0)
            }
            WM_APP_EDIT_CANCEL => {
                if app.overlay == Overlay::Settings {
                    app.cancel_settings_overlay();
                } else if app.overlay == Overlay::ConfirmDownload {
                    app.confirm_download_cancel();
                } else if wparam.0 == 1 {
                    app.update_omnibox_text();
                    app.focus_page();
                } else {
                    let _ = SetFocus(Some(if app.active_start() { app.addr_edit } else { hwnd }));
                }
                app.invalidate();
                LRESULT(0)
            }
            WM_APP_SHORTCUT => {
                let vk = wparam.0 as u32;
                let mods = lparam.0 as u32;
                app.on_shortcut(vk, mods & 1 != 0, mods & 2 != 0, mods & 4 != 0);
                LRESULT(0)
            }
            WM_APP_ENV_READY => {
                app.on_env_ready(wparam.0 != 0);
                LRESULT(0)
            }
            WM_APP_OPEN_EXTERNAL => {
                if let Some(url) = app.pending_external.take() {
                    open_external_url(hwnd, &url);
                }
                LRESULT(0)
            }
            WM_APP_DOWNLOADS => {
                app.process_download_queue();
                LRESULT(0)
            }
            WM_TIMER => {
                app.on_timer(wparam.0);
                LRESULT(0)
            }
            WM_SETTINGCHANGE | WM_THEMECHANGED => {
                app.palette = if system_prefers_dark() { Palette::dark() } else { Palette::light() };
                app.refresh_theme_attributes();
                app.invalidate();
                LRESULT(0)
            }
            WM_APP_TRAY => {
                let ev = (lparam.0 & 0xFFFF) as u32;
                if ev == WM_LBUTTONUP || ev == WM_LBUTTONDBLCLK {
                    app.restore_from_tray();
                } else if ev == WM_RBUTTONUP {
                    app.show_tray_menu();
                }
                LRESULT(0)
            }
            WM_QUERYENDSESSION => {
                app.update_downloads();
                let _ = app.persist_sync();
                LRESULT(1)
            }
            WM_COPYDATA => {
                let was_hidden = app.hidden_to_tray;
                if was_hidden {
                    app.restore_from_tray();
                }
                let cds = &*(lparam.0 as *const COPYDATASTRUCT);
                if cds.dwData == 1 && !cds.lpData.is_null() && cds.cbData >= 2 {
                    let s = std::slice::from_raw_parts(cds.lpData as *const u16, cds.cbData as usize / 2);
                    let text = String::from_utf16_lossy(s).trim_end_matches('\0').to_string();
                    if !text.is_empty() {
                        if let Some(url) = resolve_input(&text, &current_settings()) {
                            app.open_new_web_tab(&url, true);
                        }
                    } else if !was_hidden {
                        app.open_new_start_tab();
                    }
                    let _ = SetForegroundWindow(hwnd);
                    if IsIconic(hwnd).0 != 0 {
                        let _ = ShowWindow(hwnd, SW_RESTORE);
                    }
                }
                LRESULT(1)
            }
            WM_EXITSIZEMOVE => {
                app.on_exit_size_move();
                LRESULT(0)
            }
            WM_CLOSE => {
                app.on_close();
                LRESULT(0)
            }
            WM_DESTROY => {
                app.on_destroy();
                LRESULT(0)
            }
            WM_NCDESTROY => {
                let ptr = SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0) as *mut BrowserWindow;
                if !ptr.is_null() {
                    drop(Box::from_raw(ptr));
                }
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

unsafe extern "system" fn edit_subclass_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    id: usize,
    _refdata: usize,
) -> LRESULT {
    unsafe {
        let parent = GetParent(hwnd).unwrap_or_default();
        match msg {
            WM_KEYDOWN => {
                let vk = wparam.0 as u32;
                let ctrl = (GetKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0;
                let shift = (GetKeyState(VK_SHIFT.0 as i32) as u16 & 0x8000) != 0;
                let alt = (GetKeyState(VK_MENU.0 as i32) as u16 & 0x8000) != 0;
                let ptr = GetWindowLongPtrW(parent, GWLP_USERDATA) as *mut BrowserWindow;
                if !ptr.is_null() && (*ptr).addr_edit == hwnd {
                    if vk == VK_DOWN.0 as u32 || vk == VK_UP.0 as u32 {
                        let delta = if vk == VK_DOWN.0 as u32 { 1 } else { -1 };
                        if (*ptr).move_suggestion(delta) {
                            return LRESULT(0);
                        }
                    }
                    if vk == VK_RETURN.0 as u32 && crate::suggest_popup::is_visible() {
                        if (*ptr).suggest_selected >= 0 {
                            let sel = (*ptr).suggest_selected;
                            (*ptr).accept_suggestion(sel);
                            return LRESULT(0);
                        }
                    }
                    if vk == VK_ESCAPE.0 as u32 && crate::suggest_popup::is_visible() {
                        (*ptr).hide_suggestions();
                        return LRESULT(0);
                    }
                }
                if vk == VK_TAB.0 as u32 {
                    let ptr = GetWindowLongPtrW(parent, GWLP_USERDATA) as *const BrowserWindow;
                    if !ptr.is_null() && (*ptr).overlay_is_settings() {
                        let back = if shift { 1usize } else { 0usize };
                        SendMessageW(parent, WM_APP_OVERLAY_TAB, Some(WPARAM(back)), Some(LPARAM(0)));
                        return LRESULT(0);
                    }
                }
                if vk == VK_RETURN.0 as u32 {
                    SendMessageW(parent, WM_APP_EDIT_SUBMIT, Some(WPARAM(id)), Some(LPARAM(0)));
                    return LRESULT(0);
                }
                if vk == VK_ESCAPE.0 as u32 {
                    SendMessageW(parent, WM_APP_EDIT_CANCEL, Some(WPARAM(id)), Some(LPARAM(0)));
                    return LRESULT(0);
                }
                let shortcut_vk = vk & 0xFF;
                let is_shortcut = ctrl
                    && (matches!(vk, 0x54 | 0x57 | 0x4C | 0x52 | 0x4A | 0x4E | 0x09)
                        || (0x31..=0x39).contains(&vk));
                if is_shortcut {
                    let mods = (ctrl as usize) | ((shift as usize) << 1) | ((alt as usize) << 2);
                    SendMessageW(parent, WM_APP_SHORTCUT, Some(WPARAM(shortcut_vk as usize)), Some(LPARAM(mods as isize)));
                    return LRESULT(0);
                }
            }
            WM_CHAR => {
                if wparam.0 == 13 || wparam.0 == 27 {
                    return LRESULT(0);
                }
            }
            WM_SETFOCUS => {
                let _ = InvalidateRect(Some(parent), None, false);
                let ptr = GetWindowLongPtrW(parent, GWLP_USERDATA) as *mut BrowserWindow;
                if !ptr.is_null() && (*ptr).addr_edit == hwnd {
                    (*ptr).on_address_edited();
                }
            }
            WM_KILLFOCUS => {
                let _ = InvalidateRect(Some(parent), None, false);
                let ptr = GetWindowLongPtrW(parent, GWLP_USERDATA) as *mut BrowserWindow;
                if !ptr.is_null() && (*ptr).addr_edit == hwnd {
                    (*ptr).hide_suggestions();
                }
            }
            _ => {}
        }
        DefSubclassProc(hwnd, msg, wparam, lparam)
    }
}

fn gdi_color(argb: u32) -> u32 {
    // COLORREF is 0x00BBGGRR.
    ((argb & 0xFF) << 16) | (argb & 0xFF00) | ((argb >> 16) & 0xFF)
}

fn get_gdi_brush(app: &mut BrowserWindow, argb: u32) -> HBRUSH {
    if let Some(b) = app.gdi_brushes.get(&argb) {
        return *b;
    }
    let brush = unsafe { CreateSolidBrush(COLORREF(gdi_color(argb))) };
    app.gdi_brushes.insert(argb, brush);
    brush
}

pub(crate) fn set_window_text(hwnd: HWND, s: &str) {
    if hwnd.0.is_null() {
        return;
    }
    let w = wide(s);
    unsafe {
        let _ = SetWindowTextW(hwnd, PCWSTR(w.as_ptr()));
    }
}

pub(crate) fn get_window_text(hwnd: HWND) -> String {
    if hwnd.0.is_null() {
        return String::new();
    }
    unsafe {
        let len = GetWindowTextLengthW(hwnd).max(0) as usize;
        let mut buf = vec![0u16; len + 2];
        let got = GetWindowTextW(hwnd, &mut buf).max(0) as usize;
        String::from_utf16_lossy(&buf[..got.min(buf.len())])
    }
}

pub(crate) fn set_cue(edit: HWND, text: &str) {
    if edit.0.is_null() {
        return;
    }
    let w = wide(text);
    unsafe {
        SendMessageW(edit, 0x1501, Some(WPARAM(1)), Some(LPARAM(w.as_ptr() as isize)));
    }
}

pub fn parse_capture_json(json: &str) -> Option<FormState> {
    if json.trim().is_empty() || json.trim() == "null" {
        return None;
    }
    serde_json::from_str::<FormState>(json).ok()
}

pub(crate) fn downloads_dir() -> PathBuf {
    let fallback = std::env::var_os("USERPROFILE")
        .map(|p| PathBuf::from(p).join("Downloads"))
        .unwrap_or_else(|| std::env::temp_dir());
    unsafe {
        match SHGetKnownFolderPath(&FOLDERID_Downloads, KNOWN_FOLDER_FLAG(0), None) {
            Ok(p) => {
                let s = CoTaskMemPWSTR::from(p).to_string();
                if s.is_empty() {
                    fallback
                } else {
                    PathBuf::from(s)
                }
            }
            Err(_) => fallback,
        }
    }
}

pub fn default_download_path(suggested: &str) -> PathBuf {
    let dir = downloads_dir();
    let mut name = String::new();
    if !suggested.trim().is_empty() {
        let p = Path::new(suggested);
        if let Some(n) = p.file_name() {
            name = dialogs::sanitize_filename(&n.to_string_lossy());
        }
    }
    if name.is_empty() {
        name = "download".into();
    }
    dir.join(name)
}

fn open_external_url(owner: HWND, url: &str) {
    let prompt = format!("Open this link with the default app on your PC?\n\n{url}");
    if dialogs::question(owner, &prompt, "Open external link") {
        let wurl = wide(url);
        unsafe {
            let _ = ShellExecuteW(
                Some(owner),
                w!("open"),
                PCWSTR(wurl.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            );
        }
    }
}

fn clamp_window_pos(x: i32, y: i32, w: i32, h: i32) -> (i32, i32) {
    unsafe {
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let mon = MonitorFromPoint(POINT { x: x + w / 2, y: y + h / 2 }, MONITOR_DEFAULTTONEAREST);
        if GetMonitorInfoW(mon, &mut mi).0 != 0 {
            let max_x = (mi.rcWork.right - w).max(mi.rcWork.left);
            let max_y = (mi.rcWork.bottom - h).max(mi.rcWork.top);
            let nx = x.clamp(mi.rcWork.left, max_x);
            let ny = y.clamp(mi.rcWork.top, max_y);
            // If the title bar would be unreachable, put the window near the top-left of the work area.
            if ny < mi.rcWork.top - 10 || nx > mi.rcWork.right - 120 {
                return (mi.rcWork.left + 80, mi.rcWork.top + 60);
            }
            return (nx, ny);
        }
        let (sw, sh) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
        (x.clamp(0, (sw - w).max(0)), y.clamp(0, (sh - h).max(0)))
    }
}

pub fn send_to_running_instance(hwnd: HWND, text: &str) -> bool {
    let w: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let cds = COPYDATASTRUCT {
        dwData: 1,
        cbData: (w.len() * 2) as u32,
        lpData: w.as_ptr() as *mut c_void,
    };
    unsafe {
        SendMessageW(
            hwnd,
            WM_COPYDATA,
            Some(WPARAM(0)),
            Some(LPARAM(&cds as *const COPYDATASTRUCT as isize)),
        )
        .0 != 0
    }
}

// Referenced by other modules to keep numeric constants in one place.
pub const _TAB_ROW: f32 = TAB_ROW;

#[allow(dead_code)]
fn _suppress_unused() {
    let _ = (GetCurrentProcessId, RRF_RT_REG_DWORD, co_initialize_marker);
}

fn co_initialize_marker() {}

