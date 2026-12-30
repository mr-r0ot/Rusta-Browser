use crate::download;
use crate::gfx::{self, Align, FontKind, Gfx, Palette};
use crate::window::{with_window, BrowserWindow};
use std::ffi::c_void;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::WindowsAndMessaging::*;

const WM_APP_PANEL_CLOSE: u32 = WM_APP + 1;
const PANEL_TIMER: usize = 1;
const PANEL_W: f32 = 436.0;
const HEADER_H: f32 = 68.0;
const ROW_H: f32 = 94.0;
const PAD: f32 = 16.0;
const MAX_LIST_H: f32 = 470.0;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Hover {
    None,
    OpenFolder,
    RowPause(u64),
    RowCancel(u64),
    RowOpen(u64),
}

struct RowData {
    id: u64,
    name: String,
    status: u8,
    received: u64,
    total: u64,
    speed: f64,
    retry_ms: u64,
    attempt: u32,
    managed: bool,
    retryable: bool,
    error: String,
}

struct PanelState {
    hwnd: HWND,
    owner_raw: isize,
    gfx: Option<Gfx>,
    palette: Palette,
    dpi: f32,
    w: i32,
    h: i32,
    hover: Hover,
    scroll: f32,
    scroll_target: f32,
    activated_once: bool,
}

pub fn open(owner: HWND, palette: Palette, dpi: f32) {
    register_class();
    let (rows, _) = data(owner.0 as isize);
    let w = (PANEL_W * dpi).round() as i32;
    let h = desired_height(rows.len(), dpi);

    // Anchor below the downloads button, right-aligned to the browser's client area.
    let mut client_origin = POINT { x: 0, y: 0 };
    unsafe {
        let _ = ClientToScreen(owner, &mut client_origin);
        let mut wr = RECT::default();
        let _ = GetWindowRect(owner, &mut wr);
        let mut x = wr.right - w - (16.0 * dpi).round() as i32;
        let mut y = client_origin.y + (92.0 * dpi).round() as i32;
        // Keep the panel on the monitor work area.
        let mon = MonitorFromWindow(owner, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(mon, &mut mi).0 != 0 {
            x = x.clamp(mi.rcWork.left + 8, (mi.rcWork.right - w - 8).max(mi.rcWork.left + 8));
            if y + h > mi.rcWork.bottom - 8 {
                y = (mi.rcWork.bottom - h - 8).max(mi.rcWork.top + 8);
            }
        }

        let mut state = Box::new(PanelState {
            hwnd: HWND::default(),
            owner_raw: owner.0 as isize,
            gfx: None,
            palette,
            dpi,
            w,
            h,
            hover: Hover::None,
            scroll: 0.0,
            scroll_target: 0.0,
            activated_once: false,
        });
        let ptr = state.as_mut() as *mut PanelState as *const c_void;
        let hinst = GetModuleHandleW(None).ok().map(|m| HINSTANCE(m.0));
        let res = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            w!("RustaDownloadsPanel"),
            w!("Downloads"),
            WS_POPUP,
            x,
            y,
            w,
            h,
            Some(owner),
            None,
            hinst,
            Some(ptr),
        );
        if let Ok(hwnd) = res {
            std::mem::forget(state);
            with_window(owner.0 as isize, |app| app.downloads_panel = hwnd);
            let _ = ShowWindow(hwnd, SW_SHOWNA);
            let _ = UpdateWindow(hwnd);
            let _ = SetForegroundWindow(hwnd);
        }
    }
}

fn data(owner_raw: isize) -> (Vec<RowData>, bool) {
    let mut rows = Vec::new();
    let mut any_active = false;
    with_window(owner_raw, |app: &mut BrowserWindow| {
        for d in app.downloads.iter().rev() {
            let st = d.status();
            if st == download::ST_CANCELED {
                continue;
            }
            if st == download::ST_ACTIVE || st == download::ST_RETRY {
                any_active = true;
            }
            rows.push(RowData {
                id: d.meta.id,
                name: if d.meta.file_name.is_empty() {
                    d.final_path
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_else(|| "download".into())
                } else {
                    d.meta.file_name.clone()
                },
                status: st,
                received: d.received(),
                total: d.total(),
                speed: d.speed,
                retry_ms: d.shared.retry_in_ms.load(std::sync::atomic::Ordering::Relaxed),
                attempt: d.shared.attempt.load(std::sync::atomic::Ordering::Relaxed),
                managed: d.meta.managed,
                retryable: st == download::ST_INTERRUPTED && d.meta.managed && d.ctrl.is_some(),
                error: d.meta.error.clone(),
            });
        }
    });
    (rows, any_active)
}

fn desired_height(rows_len: usize, dpi: f32) -> i32 {
    let list_h = (rows_len as f32 * ROW_H).min(MAX_LIST_H);
    let logical = if rows_len == 0 { 188.0 } else { HEADER_H + list_h + PAD + 8.0 };
    (logical * dpi).round() as i32
}

fn sync_size(p: &PanelState, rows_len: usize) {
    let desired = desired_height(rows_len, p.dpi);
    if (p.h - desired).abs() > 1 {
        unsafe {
            let _ = SetWindowPos(p.hwnd, None, 0, 0, p.w, desired, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
        }
    }
}

fn register_class() {
    use std::sync::Once;
    static ONCE: Once = Once::new();
    ONCE.call_once(|| unsafe {
        let wc = WNDCLASSW {
            style: CS_DROPSHADOW | CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(panel_proc),
            hInstance: GetModuleHandleW(None).ok().map(|m| HINSTANCE(m.0)).unwrap_or_default(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hbrBackground: HBRUSH::default(),
            lpszClassName: w!("RustaDownloadsPanel"),
            ..Default::default()
        };
        RegisterClassW(&wc);
    });
}

fn hit(p: &PanelState, rows: &[RowData], x: f32, y: f32) -> Hover {
    let s = p.dpi;
    let pad = PAD * s;
    let w = p.w as f32;
    if y < HEADER_H * s {
        let r = RECT {
            left: (w - pad - 96.0 * s) as i32,
            top: (17.0 * s) as i32,
            right: (w - pad) as i32,
            bottom: (45.0 * s) as i32,
        };
        if x >= r.left as f32 && x < r.right as f32 && y >= r.top as f32 && y < r.bottom as f32 {
            return Hover::OpenFolder;
        }
        return Hover::None;
    }
    let list_top = HEADER_H * s;
    let mut ry = list_top - p.scroll;
    for row in rows {
        let row_top = ry;
        ry += ROW_H * s;
        if y < row_top || y >= row_top + ROW_H * s || y < list_top || y > p.h as f32 {
            continue;
        }
        let bx2 = w - pad - 8.0 * s;
        let bx1 = bx2 - 34.0 * s;
        let btn = 28.0 * s;
        let by = row_top + 14.0 * s;
        let has_primary = row.status != download::ST_INTERRUPTED || row.retryable;
        if has_primary && x >= bx1 - btn && x < bx1 && y >= by && y < by + btn {
            return if row.status == download::ST_DONE { Hover::RowOpen(row.id) } else { Hover::RowPause(row.id) };
        }
        if x >= bx2 - btn && x < bx2 && y >= by && y < by + btn {
            return Hover::RowCancel(row.id);
        }
    }
    Hover::None
}

unsafe extern "system" fn panel_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        if msg == WM_NCCREATE {
            let cs = &*(lparam.0 as *const CREATESTRUCTW);
            let ptr = cs.lpCreateParams as *mut PanelState;
            if !ptr.is_null() {
                (*ptr).hwnd = hwnd;
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, ptr as isize);
            }
            return DefWindowProcW(hwnd, msg, wparam, lparam);
        }
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut PanelState;
        if ptr.is_null() {
            return DefWindowProcW(hwnd, msg, wparam, lparam);
        }
        let p = &mut *ptr;
        match msg {
            WM_CREATE => {
                p.gfx = Gfx::new(hwnd, p.w.max(1) as u32, p.h.max(1) as u32);
                p.refresh_attrs();
                let _ = SetTimer(Some(hwnd), PANEL_TIMER, 30, None);
                LRESULT(0)
            }
            WM_SIZE => {
                p.w = (lparam.0 & 0xFFFF) as i32;
                p.h = ((lparam.0 >> 16) & 0xFFFF) as i32;
                if let Some(g) = p.gfx.as_mut() {
                    g.resize(p.w.max(1) as u32, p.h.max(1) as u32);
                }
                p.invalidate();
                LRESULT(0)
            }
            WM_ERASEBKGND => LRESULT(1),
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let _ = BeginPaint(hwnd, &mut ps);
                p.paint();
                let _ = EndPaint(hwnd, &ps);
                LRESULT(0)
            }
            WM_MOUSEMOVE => {
                let (x, y) = mouse_xy(lparam, p.dpi);
                let (rows, _) = data(p.owner_raw);
                let h = hit(p, &rows, x, y);
                if h != p.hover {
                    p.hover = h;
                    p.invalidate();
                }
                LRESULT(0)
            }
            WM_LBUTTONDOWN => {
                let (x, y) = mouse_xy(lparam, p.dpi);
                let (rows, _) = data(p.owner_raw);
                match hit(p, &rows, x, y) {
                    Hover::OpenFolder => {
                        with_window(p.owner_raw, |app| app.download_action(0, "open_downloads"));
                    }
                    Hover::RowPause(id) => {
                        let row = rows.iter().find(|r| r.id == id);
                        let action = match row.map(|r| r.status) {
                            Some(download::ST_PAUSED) | Some(download::ST_INTERRUPTED) => "resume",
                            _ => "pause",
                        };
                        with_window(p.owner_raw, |app| {
                            app.download_action(id, action);
                        });
                    }
                    Hover::RowCancel(id) => {
                        with_window(p.owner_raw, |app| app.download_action(id, "cancel"));
                    }
                    Hover::RowOpen(id) => {
                        with_window(p.owner_raw, |app| app.download_action(id, "open"));
                    }
                    Hover::None => {}
                }
                p.invalidate();
                LRESULT(0)
            }
            WM_MOUSEWHEEL => {
                let (rows, _) = data(p.owner_raw);
                let s = p.dpi;
                let list_h = (rows.len() as f32 * ROW_H * s).max(0.0);
                let visible = (p.h as f32 - HEADER_H * s).max(0.0);
                let max_scroll = (list_h - visible + PAD * s).max(0.0);
                if max_scroll > 0.0 {
                    let delta = (((wparam.0 >> 16) & 0xFFFF) as i16) as f32;
                    p.scroll_target = (p.scroll_target - delta / 120.0 * 58.0 * s).clamp(0.0, max_scroll);
                    p.invalidate();
                }
                LRESULT(0)
            }
            WM_KEYDOWN => {
                if wparam.0 as u32 == VK_ESCAPE.0 as u32 {
                    let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                }
                LRESULT(0)
            }
            WM_ACTIVATE => {
                let state = (wparam.0 & 0xFFFF) as u32;                if state == 1 || state == 2 {
                    p.activated_once = true;
                } else if state == 0 && p.activated_once {
                    let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                }
                LRESULT(0)
            }
            WM_TIMER => {
                if wparam.0 == PANEL_TIMER {
                    let (rows, _) = data(p.owner_raw);
                    sync_size(p, rows.len());
                    let d = p.scroll_target - p.scroll;
                    if d.abs() > 0.4 {
                        p.scroll += d * 0.34;
                        p.invalidate();
                    } else if d != 0.0 {
                        p.scroll = p.scroll_target;
                        p.invalidate();
                    } else {
                        p.invalidate();
                    }
                }
                LRESULT(0)
            }
            WM_NCHITTEST => {
                let def = DefWindowProcW(hwnd, msg, wparam, lparam);
                if def.0 == HTCLIENT as isize {
                    let mut pt = POINT {
                        x: ((lparam.0 & 0xFFFF) as i16) as i32,
                        y: (((lparam.0 >> 16) & 0xFFFF) as i16) as i32,
                    };
                    let _ = ScreenToClient(hwnd, &mut pt);
                    if pt.y < (HEADER_H * p.dpi * 0.62) as i32 {
                        return LRESULT(HTCLIENT as isize); // keep header clicks local
                    }
                }
                def
            }
            WM_CLOSE => {
                let _ = DestroyWindow(hwnd);
                LRESULT(0)
            }
            WM_DESTROY => {                let _ = KillTimer(Some(hwnd), PANEL_TIMER);
                with_window(p.owner_raw, |app| {
                    if app.downloads_panel == hwnd {
                        app.downloads_panel = HWND::default();
                    }
                });
                LRESULT(0)
            }
            WM_NCDESTROY => {
                let ptr = SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0) as *mut PanelState;
                if !ptr.is_null() {
                    drop(Box::from_raw(ptr));
                }
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

fn mouse_xy(lparam: LPARAM, dpi: f32) -> (f32, f32) {
    let x = ((lparam.0 & 0xFFFF) as i16) as f32 / dpi.max(0.1);
    let y = (((lparam.0 >> 16) & 0xFFFF) as i16) as f32 / dpi.max(0.1);
    (x, y)
}

impl PanelState {
    fn invalidate(&self) {
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    fn refresh_attrs(&self) {
        unsafe {
            let dark: i32 = if self.palette.dark { 1 } else { 0 };
            let _ = DwmSetWindowAttribute(
                self.hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                &dark as *const i32 as *const c_void,
                4,
            );
            let corner: i32 = 2;
            let _ = DwmSetWindowAttribute(
                self.hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                &corner as *const i32 as *const c_void,
                4,
            );
            let border: u32 = if self.palette.dark { 0x00221F1C } else { 0x00FFFFFF };
            let _ = DwmSetWindowAttribute(
                self.hwnd,
                DWMWA_BORDER_COLOR,
                &border as *const u32 as *const c_void,
                4,
            );
        }
    }

    fn paint(&mut self) {
        let Some(mut gfx) = self.gfx.take() else { return };
        let pal = self.palette;
        let s = self.dpi;
        let (rows, _) = data(self.owner_raw);
        gfx.begin_draw();
        let surface = if pal.dark { gfx::c(0x221F1C) } else { gfx::c(0xFFFFFF) };
        gfx.clear(surface);

        let w = self.w as f32;
        let h = self.h as f32;
        let pad = PAD * s;
        let list_top = HEADER_H * s;

        // Header
        gfx.text("Downloads", pad, 14.0 * s, 200.0 * s, 32.0 * s, 19.0 * s, pal.text, 650, Align::Left, FontKind::Display);
        let active_count = rows.iter().filter(|r| r.status == download::ST_ACTIVE || r.status == download::ST_RETRY).count();
        let total_speed: f64 = rows
            .iter()
            .filter(|r| r.status == download::ST_ACTIVE)
            .map(|r| r.speed)
            .sum();
        let subtitle = if active_count > 0 {
            format!("{active_count} active  \u{00B7}  {} total", fmt_speed(total_speed))
        } else if rows.is_empty() {
            "Nothing downloaded yet".to_string()
        } else {
            format!("{} items  \u{00B7}  all caught up", rows.len())
        };
        gfx.text(&subtitle, pad, 41.0 * s, 280.0 * s, 18.0 * s, 11.5 * s, pal.muted, 400, Align::Left, FontKind::Ui);

        // Open-folder chip
        let chip = RECT {
            left: (w - pad - 102.0 * s) as i32,
            top: (20.0 * s) as i32,
            right: (w - pad) as i32,
            bottom: (48.0 * s) as i32,
        };
        let chip_hover = self.hover == Hover::OpenFolder;
        let chip_bg = if chip_hover { pal.control_hover } else if pal.dark { gfx::c(0x2A2724) } else { gfx::c(0xF4F0EB) };
        gfx.fill_round(chip_bg, chip.left as f32, chip.top as f32, (chip.right - chip.left) as f32, (chip.bottom - chip.top) as f32, 9.0 * s);
        gfx.icon("\u{E838}", chip.left as f32 + 8.0 * s, chip.top as f32, 18.0 * s, (chip.bottom - chip.top) as f32, 10.0 * s, pal.muted);
        gfx.text("Open folder", chip.left as f32 + 28.0 * s, chip.top as f32, (chip.right - chip.left) as f32 - 32.0 * s, (chip.bottom - chip.top) as f32, 11.0 * s, if chip_hover { pal.text } else { pal.muted }, 600, Align::Left, FontKind::Ui);

        gfx.line(gfx::ca(0x80, pal.border), pad, list_top - 2.0 * s, w - pad, list_top - 2.0 * s, 1.0);

        if rows.is_empty() {
            let cx = w / 2.0;
            gfx.fill_circle(pal.accent_soft, cx, list_top + 58.0 * s, 22.0 * s);
            gfx.icon("\u{E896}", cx - 14.0 * s, list_top + 44.0 * s, 28.0 * s, 28.0 * s, 14.0 * s, pal.accent);
            gfx.text("No downloads yet", cx - 150.0 * s, list_top + 88.0 * s, 300.0 * s, 22.0 * s, 13.0 * s, pal.text, 600, Align::Center, FontKind::Ui);
            gfx.text("Files you download will appear here.", cx - 160.0 * s, list_top + 110.0 * s, 320.0 * s, 20.0 * s, 11.0 * s, pal.muted, 400, Align::Center, FontKind::Ui);
        } else {
            gfx.push_clip(0.0, list_top, w, h - list_top);
            let mut ry = list_top - self.scroll;
            for (idx, row) in rows.iter().enumerate() {
                self.paint_row(&mut gfx, row, ry, w, s);
                ry += ROW_H * s;
                if ry > h + ROW_H * s {
                    break;
                }
                let _ = idx;
            }
            gfx.pop_clip();
            let list_h = rows.len() as f32 * ROW_H * s;
            let visible = self.h as f32 - list_top;
            let max_scroll = (list_h - visible + PAD * s).max(0.0);
            if max_scroll > 0.0 {
                let track_x = w - 7.0 * s;
                let track_y = list_top + 4.0 * s;
                let track_h = visible - 8.0 * s;
                let thumb_h = (track_h * (visible / list_h.max(visible)).min(1.0)).max(24.0 * s);
                let frac = (self.scroll / max_scroll).clamp(0.0, 1.0);
                gfx.fill_round(if pal.dark { gfx::c(0x2A2724) } else { gfx::c(0xEFEAE4) }, track_x, track_y, 3.0 * s, track_h, 2.0 * s);
                gfx.fill_round(pal.accent, track_x, track_y + (track_h - thumb_h) * frac, 3.0 * s, thumb_h, 2.0 * s);
            }
        }
        if !gfx.end_draw() {
            let (hwnd, ww, hh) = (self.hwnd, self.w.max(1) as u32, self.h.max(1) as u32);
            gfx.recreate(hwnd, ww, hh);
            gfx.begin_draw();
            gfx.clear(surface);
            let _ = gfx.end_draw();
        }
        self.gfx = Some(gfx);
    }

    fn paint_row(&mut self, gfx: &mut Gfx, row: &RowData, top: f32, w: f32, s: f32) {
        let pal = self.palette;
        let pad = PAD * s;
        let row_h = ROW_H * s;
        let left = pad;
        let right = w - pad;
        let row_hover = matches!(self.hover, Hover::RowPause(id) | Hover::RowCancel(id) | Hover::RowOpen(id) if id == row.id);
        if row_hover {
            gfx.fill_round(gfx::ca(if pal.dark { 0x66 } else { 0x80 }, pal.control_hover), left, top + 3.0 * s, right - left, row_h - 6.0 * s, 12.0 * s);
        }
        // Icon badge (colour reflects state at a glance)
        let icon_cx = left + 28.0 * s;
        let icon_cy = top + 29.0 * s;
        let badge_bg = match row.status {
            download::ST_DONE => if pal.dark { gfx::c(0x253128) } else { gfx::c(0xE8F3EB) },
            download::ST_PAUSED | download::ST_INTERRUPTED => if pal.dark { gfx::c(0x302B26) } else { gfx::c(0xF3EDE6) },
            _ => pal.accent_soft,
        };
        gfx.fill_circle(badge_bg, icon_cx, icon_cy, 18.0 * s);
        let glyph = match row.status {
            download::ST_DONE => "\u{E73E}",
            download::ST_PAUSED => "\u{E769}",
            download::ST_INTERRUPTED => "\u{E7BA}",
            _ => "\u{E896}",
        };
        let glyph_color = if row.status == download::ST_DONE { pal.accent } else { pal.accent };
        gfx.icon(glyph, icon_cx - 11.0 * s, icon_cy - 11.0 * s, 22.0 * s, 22.0 * s, 11.5 * s, glyph_color);

        let text_x = left + 56.0 * s;
        let primary_w = if row.status == download::ST_DONE || (row.status == download::ST_INTERRUPTED && row.retryable) { 68.0 } else { 36.0 };
        let actions_w = primary_w * s + 6.0;
        let text_w = (right - text_x - actions_w - 8.0 * s).max(80.0 * s);
        gfx.text(&row.name, text_x, top + 14.0 * s, text_w, 22.0 * s, 13.0 * s, pal.text, 600, Align::Left, FontKind::Ui);

        let total = row.total;
        let frac = if total > 0 { (row.received as f32 / total as f32).clamp(0.0, 1.0) } else if row.status == download::ST_DONE { 1.0 } else { 0.0 };
        let pct = (frac * 100.0).round() as u32;
        let sizes = if total > 0 {
            format!("{} / {}", fmt_bytes(row.received), fmt_bytes(total))
        } else {
            fmt_bytes(row.received)
        };
        let (status, color) = match row.status {
            download::ST_ACTIVE => {
                let eta = if total > row.received && row.speed > 1.0 {
                    format!("  \u{00B7}  {} left", fmt_eta((total - row.received) as f64 / row.speed))
                } else {
                    String::new()
                };
                let pct_s = if eta.is_empty() { format!("  \u{00B7}  {}%", pct) } else { String::new() };
                (format!("{}  \u{00B7}  {}/s{}{}", sizes, fmt_speed(row.speed), eta, pct_s), pal.accent)
            }
            download::ST_RETRY => {
                let secs = ((row.retry_ms + 999) / 1000).max(1);
                (format!("Connection lost  \u{00B7}  retrying in {}s  \u{00B7}  attempt {}", secs, row.attempt.max(1)), pal.accent)
            }
            download::ST_PAUSED => (format!("Paused  \u{00B7}  {}", sizes), pal.muted),
            download::ST_INTERRUPTED => {
                let why = if row.error.is_empty() { "Interrupted" } else { row.error.as_str() };
                let tail = if row.retryable { "  \u{00B7}  click retry" } else { "  \u{00B7}  start again from site" };
                (format!("{}  \u{00B7}  {}{}", why, fmt_bytes(row.received), tail), pal.muted)
            }
            download::ST_DONE => {
                let when = if row.received == 0 && total == 0 { fmt_bytes(total) } else { fmt_bytes(if total > 0 { total } else { row.received }) };
                (format!("Completed  \u{00B7}  {}", when), pal.muted)
            }
            _ => (String::new(), pal.muted),
        };
        gfx.text(&status, text_x, top + 38.0 * s, text_w, 18.0 * s, 11.0 * s, color, 500, Align::Left, FontKind::Ui);

        // Progress bar
        let bar_y = top + 68.0 * s;
        let bar_h = 6.0 * s;
        let bar_w = (right - left - 4.0 * s).max(20.0 * s);
        gfx.fill_round(if pal.dark { gfx::c(0x2A2724) } else { gfx::c(0xEFEAE4) }, left + 2.0 * s, bar_y, bar_w, bar_h, bar_h / 2.0);
        if frac > 0.0 {
            let fill_w = (bar_w * frac).max(bar_h);
            let fill_color = match row.status {
                download::ST_DONE => pal.accent,
                download::ST_ACTIVE => pal.accent,
                _ => gfx::ca(0x88, pal.accent & 0xFFFFFF),
            };
            gfx.fill_round(fill_color, left + 2.0 * s, bar_y, fill_w.min(bar_w), bar_h, bar_h / 2.0);
        }
        gfx.line(gfx::ca(0x70, pal.border), left + 2.0 * s, top + row_h - 1.0, right - 2.0 * s, top + row_h - 1.0, 1.0);

        // Action buttons
        let bx2 = right - 8.0 * s;
        let bx1 = bx2 - 34.0 * s;
        let by = top + 14.0 * s;
        let btn = 28.0 * s;
        let cancel_hover = matches!(self.hover, Hover::RowCancel(id) if id == row.id);
        let primary_hover = matches!(self.hover, Hover::RowPause(id) | Hover::RowOpen(id) if id == row.id);
        // Secondary (right): remove / cancel.
        if cancel_hover {
            gfx.fill_round(pal.control_hover, bx2 - btn, by, btn, btn, 8.0 * s);
        }
        let remove_glyph = if row.status == download::ST_DONE || row.status == download::ST_INTERRUPTED { "\u{E74D}" } else { "\u{E711}" };
        gfx.icon(remove_glyph, bx2 - btn, by, btn, btn, 10.0 * s, if cancel_hover { pal.text } else { pal.muted });
        // Primary (left): open, retry, pause or resume.
        let show_primary = row.status != download::ST_INTERRUPTED || row.retryable;
        if show_primary {
            if primary_hover {
                gfx.fill_round(pal.control_hover, bx1 - btn, by, btn, btn, 8.0 * s);
            }
            let glyph = match row.status {
                download::ST_DONE => "\u{E838}",
                download::ST_INTERRUPTED => "\u{E72C}",
                download::ST_PAUSED => "\u{E768}",
                _ => "\u{E769}",
            };
            gfx.icon(glyph, bx1 - btn, by, btn, btn, if row.status == download::ST_DONE { 11.5 * s } else { 10.5 * s }, if primary_hover { pal.text } else { pal.muted });
        }
    }
}

pub fn fmt_bytes(n: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let v = n as f64;
    if v >= GB {
        format!("{:.2} GB", v / GB)
    } else if v >= MB {
        format!("{:.1} MB", v / MB)
    } else if v >= KB {
        format!("{:.1} KB", v / KB)
    } else {
        format!("{n} B")
    }
}

pub fn fmt_speed(bps: f64) -> String {
    if !bps.is_finite() || bps <= 0.0 {
        return "0 KB/s".into();
    }
    if bps >= 1024.0 * 1024.0 {
        format!("{:.2} MB/s", bps / (1024.0 * 1024.0))
    } else if bps >= 1024.0 {
        format!("{:.0} KB/s", bps / 1024.0)
    } else {
        format!("{:.0} B/s", bps)
    }
}

pub fn fmt_eta(secs: f64) -> String {
    let s = secs.max(0.0).round() as u64;
    if s >= 3600 {
        format!("{}h {:02}m", s / 3600, (s % 3600) / 60)
    } else if s >= 60 {
        format!("{}m {:02}s", s / 60, s % 60)
    } else {
        format!("{s}s")
    }
}

#[allow(dead_code)]
fn _keep_imports() {
    let _ = (WM_APP_PANEL_CLOSE, GetDpiForWindow, PCWSTR::null());
}
