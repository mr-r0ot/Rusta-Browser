use crate::history::HistoryEntry;
use std::cell::RefCell;
use std::sync::OnceLock;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const WM_APP_SUGGEST_PICK: u32 = WM_APP + 71;

struct Data {
    owner: HWND,
    entries: Vec<HistoryEntry>,
    selected: i32,
    dark: bool,
    dpi: f32,
    font_title: HFONT,
    font_url: HFONT,
    font_badge: HFONT,
}

thread_local! {
    static POPUP: RefCell<Option<HWND>> = const { RefCell::new(None) };
}

static CLASS_ATOM: OnceLock<()> = OnceLock::new();

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

unsafe fn data(hwnd: HWND) -> Option<&'static mut Data> {
    let p = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut Data;
    p.as_mut()
}

fn make_font(px: f32, weight: u32) -> HFONT {
    unsafe {
        CreateFontW(
            -(px.round() as i32), 0, 0, 0, weight as i32, 0, 0, 0,
            DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY, DEFAULT_PITCH.0 as u32,
            PCWSTR(wide("Segoe UI Variable Text").as_ptr()),
        )
    }
}

fn ensure_class() {
    CLASS_ATOM.get_or_init(|| unsafe {
        let hinst = GetModuleHandleW(None)
            .map(|h| windows::Win32::Foundation::HINSTANCE(h.0))
            .unwrap_or_default();
        let name = wide("RustaSuggestions");
        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW | CS_DBLCLKS,
            lpfnWndProc: Some(wndproc),
            hInstance: hinst,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: PCWSTR(name.as_ptr()),
            ..Default::default()
        };
        RegisterClassW(&wc);
    });
}

fn ensure_popup(owner: HWND) -> Option<HWND> {
    ensure_class();
    if let Some(h) = POPUP.with(|p| *p.borrow()) {
        return Some(h);
    }
    unsafe {
        let hm = GetModuleHandleW(None).ok()?;
        let hinst = windows::Win32::Foundation::HINSTANCE(hm.0);
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST,
            PCWSTR(wide("RustaSuggestions").as_ptr()),
            PCWSTR::null(),
            WS_POPUP,
            0, 0, 420, 180,
            Some(owner), None, Some(hinst), None,
        ).ok()?;
        let font_title = make_font(14.5, 600);
        let font_url = make_font(11.5, 400);
        let font_badge = make_font(13.0, 700);
        let data = Box::new(Data {
            owner, entries: Vec::new(), selected: -1, dark: true, dpi: 1.0,
            font_title, font_url, font_badge,
        });
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, Box::into_raw(data) as isize);
        POPUP.with(|p| *p.borrow_mut() = Some(hwnd));
        Some(hwnd)
    }
}

fn row_h(dpi: f32) -> i32 { (52.0 * dpi).round() as i32 }
fn pad(dpi: f32) -> i32 { (8.0 * dpi).round() as i32 }

pub fn is_visible() -> bool {
    POPUP.with(|p| p.borrow().map(|h| unsafe { IsWindowVisible(h).as_bool() }).unwrap_or(false))
}

pub fn hide() {
    POPUP.with(|p| {
        if let Some(h) = *p.borrow() {
            unsafe { let _ = ShowWindow(h, SW_HIDE); }
        }
    });
}

/// Show learned destinations below the address bar in a rounded, modern card.
pub fn show(owner: HWND, entries: &[HistoryEntry], anchor: RECT, selected: i32, dark: bool, dpi: f32) {
    if entries.is_empty() { hide(); return; }
    let Some(hwnd) = ensure_popup(owner) else { return };
    unsafe {
        if let Some(d) = data(hwnd) {
            d.entries = entries.to_vec();
            d.selected = selected;
            d.dark = dark;
            d.dpi = dpi;
            let _ = DeleteObject(HGDIOBJ(d.font_title.0));
            let _ = DeleteObject(HGDIOBJ(d.font_url.0));
            let _ = DeleteObject(HGDIOBJ(d.font_badge.0));
            d.font_title = make_font(14.5 * dpi, 600);
            d.font_url = make_font(11.5 * dpi, 400);
            d.font_badge = make_font(13.0 * dpi, 700);
        }
        let width = ((anchor.right - anchor.left).max((440.0 * dpi) as i32)).min((760.0 * dpi) as i32);
        let height = row_h(dpi) * entries.len() as i32 + pad(dpi) * 2;
        let region = CreateRoundRectRgn(0, 0, width + 1, height + 1, (16.0 * dpi) as i32, (16.0 * dpi) as i32);
        let _ = SetWindowRgn(hwnd, Some(region), true);
        let _ = SetWindowPos(
            hwnd, Some(HWND_TOPMOST), anchor.left, anchor.bottom + (5.0 * dpi) as i32,
            width, height, SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
        let _ = InvalidateRect(Some(hwnd), None, true);
        let _ = UpdateWindow(hwnd);
    }
}

pub fn set_selected(sel: i32) {
    POPUP.with(|p| {
        if let Some(h) = *p.borrow() {
            unsafe {
                if let Some(d) = data(h) {
                    d.selected = sel;
                    let _ = InvalidateRect(Some(h), None, false);
                }
            }
        }
    });
}

pub fn destroy() {
    POPUP.with(|p| {
        if let Some(h) = p.borrow_mut().take() {
            unsafe { let _ = DestroyWindow(h); }
        }
    });
}

fn draw_text(dc: HDC, text: &str, mut rect: RECT, flags: DRAW_TEXT_FORMAT) {
    let mut w = wide(text);
    unsafe {
        DrawTextW(dc, &mut w, &mut rect, flags);
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_MOUSEACTIVATE => LRESULT(3),
            WM_ERASEBKGND => LRESULT(1),
            WM_MOUSEMOVE => {
                if let Some(d) = data(hwnd) {
                    let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
                    let p = pad(d.dpi);
                    let rh = row_h(d.dpi);
                    let idx = ((y - p) / rh).clamp(0, d.entries.len().saturating_sub(1) as i32);
                    if idx != d.selected {
                        d.selected = idx;
                        let _ = InvalidateRect(Some(hwnd), None, false);
                    }
                }
                LRESULT(0)
            }
            WM_LBUTTONUP => {
                if let Some(d) = data(hwnd) {
                    let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
                    let p = pad(d.dpi);
                    let rh = row_h(d.dpi);
                    let idx = ((y - p) / rh).clamp(0, d.entries.len().saturating_sub(1) as i32);
                    if idx >= 0 && (idx as usize) < d.entries.len() {
                        let _ = PostMessageW(Some(d.owner), WM_APP_SUGGEST_PICK, WPARAM(idx as usize), LPARAM(0));
                    }
                }
                hide();
                LRESULT(0)
            }
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let dc = BeginPaint(hwnd, &mut ps);
                if let Some(d) = data(hwnd) {
                    let mut rc = RECT::default();
                    let _ = GetClientRect(hwnd, &mut rc);
                    let (bg, border, hover, text, muted, accent_rgb, soft_rgb): (COLORREF, COLORREF, COLORREF, COLORREF, COLORREF, u32, u32) = if d.dark {
                        (COLORREF(0x001B1E21), COLORREF(0x002F343A), COLORREF(0x00252A30), COLORREF(0x00F4EEE7), COLORREF(0x00A79C92), 0x00436BDB, 0x00222A3A)
                    } else {
                        (COLORREF(0x00FFFFFF), COLORREF(0x00E6DDD5), COLORREF(0x00F6F0EA), COLORREF(0x00261F1B), COLORREF(0x0072675D), 0x00375BC1, 0x00DFE9FB)
                    };
                    let bg_brush = CreateSolidBrush(bg);
                    FillRect(dc, &rc, bg_brush);
                    DeleteObject(HGDIOBJ(bg_brush.0));
                    let p = pad(d.dpi);
                    let rh = row_h(d.dpi);
                    let row_gap = (4.0 * d.dpi) as i32;
                    for (i, e) in d.entries.iter().enumerate() {
                        let top = p + i as i32 * rh;
                        let row = RECT { left: 6, top: top + row_gap / 2, right: rc.right - 6, bottom: top + rh - row_gap / 2 };
                        if d.selected == i as i32 {
                            let hb = CreateSolidBrush(hover);
                            let pen = CreatePen(PS_SOLID, 1, border);
                            let oldp = SelectObject(dc, HGDIOBJ(pen.0));
                            let oldb = SelectObject(dc, HGDIOBJ(hb.0));
                            let _ = RoundRect(dc, row.left, row.top, row.right, row.bottom, (10.0 * d.dpi) as i32, (10.0 * d.dpi) as i32);
                            SelectObject(dc, oldp);
                            SelectObject(dc, oldb);
                            DeleteObject(HGDIOBJ(pen.0));
                            DeleteObject(HGDIOBJ(hb.0));
                        }
                        // Site badge
                        let bx = row.left + (12.0 * d.dpi) as i32;
                        let bs = (30.0 * d.dpi) as i32;
                        let by = top + (rh - bs) / 2;
                        let bbrush = CreateSolidBrush(COLORREF(soft_rgb));
                        let oldb2 = SelectObject(dc, HGDIOBJ(bbrush.0));
                        let _ = Ellipse(dc, bx, by, bx + bs, by + bs);
                        SelectObject(dc, oldb2);
                        DeleteObject(HGDIOBJ(bbrush.0));
                        let host = url::Url::parse(&e.url).ok().and_then(|u| u.host_str().map(|h| h.trim_start_matches("www.").to_string())).unwrap_or_default();
                        let letter = host.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().to_string()).unwrap_or_else(|| "•".into());
                        SetBkMode(dc, TRANSPARENT);
                        SelectObject(dc, HGDIOBJ(d.font_badge.0));
                        SetTextColor(dc, COLORREF(accent_rgb));
                        draw_text(dc, &letter, RECT { left: bx, top: by, right: bx + bs, bottom: by + bs }, DT_SINGLELINE | DT_VCENTER | DT_CENTER | DT_NOPREFIX);

                        let tx = bx + bs + (12.0 * d.dpi) as i32;
                        SelectObject(dc, HGDIOBJ(d.font_title.0));
                        SetTextColor(dc, text);
                        let title = if e.title.trim().is_empty() { host.clone() } else { e.title.clone() };
                        draw_text(dc, &title, RECT { left: tx, top: top + (8.0 * d.dpi) as i32, right: row.right - 12, bottom: top + rh / 2 + 2 }, DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX);
                        SelectObject(dc, HGDIOBJ(d.font_url.0));
                        SetTextColor(dc, muted);
                        let pretty_url = e.url.trim_start_matches("https://").trim_start_matches("http://").trim_end_matches('/').to_string();
                        draw_text(dc, &pretty_url, RECT { left: tx, top: top + rh / 2 + 2, right: row.right - 12, bottom: top + rh - (5.0 * d.dpi) as i32 }, DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX);
                    }
                    let frame = CreateSolidBrush(border);
                    FrameRect(dc, &rc, frame);
                    DeleteObject(HGDIOBJ(frame.0));
                }
                let _ = EndPaint(hwnd, &ps);
                LRESULT(0)
            }
            WM_DESTROY => {
                let p = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut Data;
                if !p.is_null() {
                    let d = Box::from_raw(p);
                    let _ = DeleteObject(HGDIOBJ(d.font_title.0));
                    let _ = DeleteObject(HGDIOBJ(d.font_url.0));
                    let _ = DeleteObject(HGDIOBJ(d.font_badge.0));
                    SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                }
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}
