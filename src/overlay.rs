use crate::gfx::{self, Align, FontKind, Gfx};
use crate::model::{validate_homepage, validate_search_template, Settings};
use crate::window::{set_window_text, BrowserWindow, Hover, TabState};
use windows::Win32::Foundation::{RECT, WPARAM, LPARAM};
use windows::Win32::UI::Controls::EM_SETSEL;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetFocus, SetFocus};
use windows::Win32::UI::WindowsAndMessaging::SendMessageW;

pub const GITHUB_URL: &str = "https://github.com/mr-r0ot/Rusta-Browser";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Overlay {
    None,
    Settings,
    ConfirmDownload,
    Vpn,
}

const ENGINES: [&str; 4] = ["google", "bing", "ddg", "custom"];
const ENGINE_LABELS: [&str; 4] = ["Google", "Bing", "DuckDuckGo", "Custom"];
const NEWTAB_LABELS: [&str; 2] = ["Rusta Start", "Custom homepage"];
pub(crate) const LANGS: [(&str, &str); 8] = [
    ("fa", "Persian"),
    ("en", "English"),
    ("ar", "Arabic"),
    ("tr", "Turkish"),
    ("ru", "Russian"),
    ("zh-CN", "Chinese"),
    ("fr", "French"),
    ("de", "German"),
];

#[derive(Clone, Copy)]
struct Layout {
    card: RECT,
    compact: bool,
    title_y: f32,
    sub_y: f32,
    sec1_label_y: f32,
    engine_chips: [RECT; 4],
    search_rect: RECT,
    search_hint_y: f32,
    sec2_label_y: f32,
    newtab_chips: [RECT; 2],
    home_rect: RECT,
    home_hint_y: f32,
    sec3_label_y: f32,
    pw_chip: RECT,
    hist_chip: RECT,
    lang_chip: RECT,
    pw_delete: RECT,
    hist_delete: RECT,
    error_y: f32,
    save_rect: RECT,
    cancel_rect: RECT,
}

impl BrowserWindow {
    fn settings_layout(&self) -> Layout {
        let s = |v: f32| v * self.dpi;
        let c = self.content_rect();
        let cw = (c.right - c.left) as f32;
        let ch = (c.bottom - c.top) as f32;
        let compact = ch < s(664.0);
        let card_w = s(640.0).min(cw - s(32.0)).max(s(300.0));
        let card_h = s(if compact { 520.0 } else { 640.0 }).min(ch - s(24.0)).max(s(320.0));
        let cx = c.left as f32 + (cw - card_w) / 2.0;
        let cy = c.top as f32 + (ch - card_h) / 2.0;
        let card = RECT {
            left: cx.round() as i32,
            top: cy.round() as i32,
            right: (cx + card_w).round() as i32,
            bottom: (cy + card_h).round() as i32,
        };
        let pad = s(if compact { 22.0 } else { 30.0 });
        let ix = cx + pad;
        let iw = card_w - pad * 2.0;

        let (title_y, sub_y, sec1_label_y, chips1_y, chip_h, search_y, search_hint_y,
             sec2_label_y, chips2_y, home_y, home_hint_y, error_y, btn_h, btn_bottom_pad) = if compact {
            (
                cy + s(12.0), -1.0,
                cy + s(40.0), cy + s(62.0), s(34.0), cy + s(102.0), -1.0,
                cy + s(150.0), cy + s(172.0), cy + s(212.0), -1.0, cy + s(380.0),
                s(34.0), s(14.0),
            )
        } else {
            (
                cy + s(26.0), cy + s(62.0),
                cy + s(106.0), cy + s(132.0), s(38.0), cy + s(180.0), cy + s(224.0),
                cy + s(260.0), cy + s(286.0), cy + s(334.0), cy + s(378.0), cy + s(474.0),
                s(40.0), s(24.0),
            )
        };

        let gap = s(8.0);
        let cw4 = (iw - gap * 3.0) / 4.0;
        let mut engine_chips = [RECT::default(); 4];
        for (i, r) in engine_chips.iter_mut().enumerate() {
            let x = ix + i as f32 * (cw4 + gap);
            *r = rect(x, chips1_y, cw4, chip_h);
        }
        let cw2 = (iw - gap) / 2.0;
        let mut newtab_chips = [RECT::default(); 2];
        for (i, r) in newtab_chips.iter_mut().enumerate() {
            let x = ix + i as f32 * (cw2 + gap);
            *r = rect(x, chips2_y, cw2, chip_h);
        }
        let save_w = s(148.0);
        let cancel_w = s(96.0);
        let btn_y = cy + card_h - btn_bottom_pad - btn_h;
        let save_rect = rect(ix + iw - save_w, btn_y, save_w, btn_h);
        let cancel_rect = rect(ix + iw - save_w - s(10.0) - cancel_w, btn_y, cancel_w, btn_h);
        // Keep privacy controls anchored above the buttons in every window size so a resize can
        // never make labels and fields overlap.
        let privacy_h = s(if compact { 32.0 } else { 38.0 });
        let row_gap = s(8.0);
        let privacy_y2 = btn_y - privacy_h - s(if compact { 12.0 } else { 16.0 });
        let privacy_y1 = privacy_y2 - privacy_h - row_gap;
        let sec3_label_y = privacy_y1 - s(22.0);
        let half = (iw - row_gap) / 2.0;
        let quarter = (half - s(6.0)) / 2.0;
        let pw_chip = rect(ix, privacy_y1, half, privacy_h);
        let hist_chip = rect(ix + half + row_gap, privacy_y1, half, privacy_h);
        let lang_chip = rect(ix, privacy_y2, half, privacy_h);
        let pw_delete = rect(ix + half + row_gap, privacy_y2, quarter, privacy_h);
        let hist_delete = rect(ix + half + row_gap + quarter + s(6.0), privacy_y2, quarter, privacy_h);
        let error_y = sec3_label_y - s(18.0);
        let _ = error_y;
        Layout {
            card,
            compact,
            title_y,
            sub_y,
            sec1_label_y,
            engine_chips,
            search_rect: rect(ix, search_y, iw, chip_h),
            search_hint_y,
            sec2_label_y,
            newtab_chips,
            home_rect: rect(ix, home_y, iw, chip_h),
            home_hint_y,
            sec3_label_y,
            pw_chip,
            hist_chip,
            lang_chip,
            pw_delete,
            hist_delete,
            error_y,
            save_rect,
            cancel_rect,
        }
    }

    fn settings_edit_rects(&self) -> (RECT, RECT) {
        let l = self.settings_layout();
        let dpi = self.dpi;
        let s = |v: f32| v * dpi;
        let make = |r: RECT| -> RECT {
            let h = ((r.bottom - r.top) as f32 - s(8.0)).max(s(20.0));
            RECT {
                left: r.left + s(12.0) as i32,
                top: r.top + ((r.bottom - r.top) as f32 - h) as i32 / 2,
                right: r.right - s(12.0) as i32,
                bottom: r.top + ((r.bottom - r.top) as f32 - h) as i32 / 2 + h as i32,
            }
        };
        (make(l.search_rect), make(l.home_rect))
    }

    pub(crate) fn overlay_is_settings(&self) -> bool {
        self.overlay == Overlay::Settings
    }

    pub(crate) fn open_settings_overlay(&mut self) {
        let cur = crate::window::current_settings();
        self.settings_engine = ENGINES.iter().position(|e| *e == cur.search_engine).unwrap_or(0);
        self.settings_newtab = if cur.new_tab_mode == "custom" { 1 } else { 0 };
        self.settings_pw = cur.save_passwords;
        self.settings_hist = cur.history_enabled;
        self.settings_lang = LANGS.iter().position(|l| l.0 == cur.translate_lang).unwrap_or(0);
        self.overlay_error = None;
        self.overlay = Overlay::Settings;
        set_window_text(self.search_edit, &cur.custom_search);
        set_window_text(self.home_edit, &cur.homepage);
        // Hide the active page while the modal settings card is shown.
        if let Some(tab) = self.tabs.get(self.active) {
            if let Some(c) = &tab.controller {
                let _ = unsafe { c.SetIsVisible(false) };
            }
        }
        self.layout_edits();
        self.invalidate();
        // Focus the most relevant field (custom URL when custom search is selected).
        let target = if self.settings_engine == 3 { self.search_edit } else { self.home_edit };
        unsafe {
            let _ = SetFocus(Some(target));
            SendMessageW(target, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
        }
    }

    pub(crate) fn close_settings_overlay(&mut self) {
        if self.overlay != Overlay::Settings {
            return;
        }
        self.overlay = Overlay::None;
        self.overlay_error = None;
        self.layout_edits();
        self.enforce_active_webview();
        self.update_omnibox_text();
        self.invalidate();
        if !self.pending_downloads.is_empty() && !self.closing {
            unsafe {
                let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                    Some(self.hwnd),
                    crate::window::WM_APP_DOWNLOADS,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        }
    }

    pub(crate) fn cancel_settings_overlay(&mut self) {
        self.close_settings_overlay();
        unsafe {
            let _ = SetFocus(Some(self.hwnd));
        }
    }

    pub(crate) fn save_settings_overlay(&mut self) {
        if self.overlay != Overlay::Settings {
            return;
        }
        let engine = ENGINES[self.settings_engine.min(3)];
        let mut custom_search = crate::window::get_window_text(self.search_edit).trim().to_string();
        if engine == "custom" {
            match validate_search_template(&custom_search) {
                Ok(v) => custom_search = v,
                Err(e) => {
                    self.overlay_error = Some(e);
                    self.invalidate();
                    return;
                }
            }
        }
        let custom_home = self.settings_newtab == 1;
        let mut homepage = crate::window::get_window_text(self.home_edit).trim().to_string();
        if custom_home {
            match validate_homepage(&homepage) {
                Ok(v) => homepage = v,
                Err(e) => {
                    self.overlay_error = Some(e);
                    self.invalidate();
                    return;
                }
            }
        }
        let previous = crate::window::current_settings();
        crate::window::set_current_settings(Settings {
            search_engine: engine.into(),
            custom_search,
            new_tab_mode: if custom_home { "custom".into() } else { "start".into() },
            homepage,
            adblock: previous.adblock,
            save_passwords: self.settings_pw,
            history_enabled: self.settings_hist,
            translate_lang: LANGS[self.settings_lang.min(LANGS.len() - 1)].0.to_string(),
        });
        self.overlay_error = None;
        self.close_settings_overlay();
        self.layout_edits();
        for i in 0..self.tabs.len() {
            if self.tabs[i].is_web() {
                self.inject_page_helpers(i);
            }
        }
        if !self.settings_hist {
            self.hide_suggestions();
        }
        self.persist_async();
        self.invalidate();
    }

    /// Returns Some(hover) when the pointer is over an interactive settings control.
    pub(crate) fn settings_hover_at(&self, x: f32, y: f32) -> Option<Hover> {
        let l = self.settings_layout();
        for (i, r) in l.engine_chips.iter().enumerate() {
            if pt_in_r(*r, x, y) {
                return Some(Hover::EngineChip(i));
            }
        }
        for (i, r) in l.newtab_chips.iter().enumerate() {
            if pt_in_r(*r, x, y) {
                return Some(Hover::NewTabChip(i));
            }
        }
        if l.pw_chip.right > l.pw_chip.left && pt_in_r(l.pw_chip, x, y) {
            return Some(Hover::PwToggle);
        }
        if l.hist_chip.right > l.hist_chip.left && pt_in_r(l.hist_chip, x, y) {
            return Some(Hover::HistToggle);
        }
        if l.lang_chip.right > l.lang_chip.left && pt_in_r(l.lang_chip, x, y) {
            return Some(Hover::LangChip);
        }
        if pt_in_r(l.pw_delete, x, y) {
            return Some(Hover::PwDeleteAll);
        }
        if pt_in_r(l.hist_delete, x, y) {
            return Some(Hover::HistDelete);
        }
        if pt_in_r(l.save_rect, x, y) {
            return Some(Hover::SettingsSave);
        }
        if pt_in_r(l.cancel_rect, x, y) {
            return Some(Hover::SettingsCancel);
        }
        None
    }

    pub(crate) fn settings_click(&mut self, h: Hover) {
        match h {
            Hover::EngineChip(i) => {
                self.settings_engine = i;
                self.overlay_error = None;
                if i == 3 {
                    unsafe {
                        let _ = SetFocus(Some(self.search_edit));
                    }
                }
                self.invalidate();
            }
            Hover::NewTabChip(i) => {
                self.settings_newtab = i;
                self.overlay_error = None;
                if i == 1 {
                    unsafe {
                        let _ = SetFocus(Some(self.home_edit));
                    }
                }
                self.invalidate();
            }
            Hover::PwToggle => {
                self.settings_pw = !self.settings_pw;
                self.invalidate();
            }
            Hover::HistToggle => {
                self.settings_hist = !self.settings_hist;
                self.invalidate();
            }
            Hover::HistDelete => {
                if crate::dialogs::question(
                    self.hwnd,
                    "This removes every learned address-bar suggestion from this Windows user.",
                    "Delete all browsing history?",
                ) {
                    self.history.clear();
                    self.hide_suggestions();
                    self.show_notice("History deleted");
                }
                self.invalidate();
            }
            Hover::LangChip => {
                self.settings_lang = (self.settings_lang + 1) % LANGS.len();
                self.invalidate();
            }
            Hover::PwDeleteAll => {
                if crate::dialogs::question(
                    self.hwnd,
                    "This permanently removes every password Rusta saved for this Windows user.",
                    "Delete all saved passwords?",
                ) {
                    crate::passwords::delete_all();
                    self.show_notice("All saved passwords deleted");
                }
                self.invalidate();
            }
            Hover::SettingsSave => self.save_settings_overlay(),
            Hover::SettingsCancel => self.cancel_settings_overlay(),
            _ => {}
        }
    }

    pub(crate) fn overlay_tab(&mut self, backwards: bool) {
        if self.overlay != Overlay::Settings {
            return;
        }
        let f = unsafe { GetFocus() };
        let order = [self.search_edit, self.home_edit, self.search_edit];
        let cur = if f == self.search_edit {
            0
        } else if f == self.home_edit {
            1
        } else {
            0
        };
        let next = if backwards {
            if cur == 0 { 1 } else { 0 }
        } else if cur == 0 {
            1
        } else {
            0
        };
        let target = order[next];
        unsafe {
            let _ = SetFocus(Some(target));
            SendMessageW(target, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
        }
        let _ = backwards;
    }

    pub(crate) fn layout_settings_edits(&mut self) {
        if self.search_edit.0.is_null() && self.home_edit.0.is_null() {
            return;
        }
        let settings = self.overlay == Overlay::Settings && !self.fullscreen;
        let confirm = self.overlay == Overlay::ConfirmDownload && !self.fullscreen;
        unsafe {
            if settings {
                let (a, b) = self.settings_edit_rects();
                for (hwnd, r) in [(self.search_edit, a), (self.home_edit, b)] {
                    let _ = windows::Win32::UI::WindowsAndMessaging::SetWindowPos(
                        hwnd,
                        None,
                        r.left,
                        r.top,
                        (r.right - r.left).max(10),
                        (r.bottom - r.top).max(10),
                        windows::Win32::UI::WindowsAndMessaging::SWP_NOZORDER | windows::Win32::UI::WindowsAndMessaging::SWP_NOACTIVATE,
                    );
                    let _ = windows::Win32::UI::WindowsAndMessaging::ShowWindow(hwnd, windows::Win32::UI::WindowsAndMessaging::SW_SHOWNA);
                }
            } else {
                let _ = windows::Win32::UI::WindowsAndMessaging::ShowWindow(self.search_edit, windows::Win32::UI::WindowsAndMessaging::SW_HIDE);
                let _ = windows::Win32::UI::WindowsAndMessaging::ShowWindow(self.home_edit, windows::Win32::UI::WindowsAndMessaging::SW_HIDE);
            }
            if !self.confirm_path_edit.0.is_null() {
                if confirm {
                    let r = self.confirm_edit_rect();
                    let _ = windows::Win32::UI::WindowsAndMessaging::SetWindowPos(
                        self.confirm_path_edit,
                        None,
                        r.left,
                        r.top,
                        (r.right - r.left).max(10),
                        (r.bottom - r.top).max(10),
                        windows::Win32::UI::WindowsAndMessaging::SWP_NOZORDER | windows::Win32::UI::WindowsAndMessaging::SWP_NOACTIVATE,
                    );
                    let _ = windows::Win32::UI::WindowsAndMessaging::ShowWindow(self.confirm_path_edit, windows::Win32::UI::WindowsAndMessaging::SW_SHOWNA);
                } else {
                    let _ = windows::Win32::UI::WindowsAndMessaging::ShowWindow(self.confirm_path_edit, windows::Win32::UI::WindowsAndMessaging::SW_HIDE);
                }
            }
        }
    }

    pub(crate) fn paint_settings_overlay(&mut self, gfx: &mut Gfx) {
        let pal = self.palette;
        let dpi = self.dpi;
        let s = |v: f32| v * dpi;
        let c = self.content_rect();
        let cw = (c.right - c.left) as f32;
        let ch = (c.bottom - c.top) as f32;
        gfx.gradient_rect(c.left as f32, c.top as f32, cw, ch, pal.start_top, pal.start_bottom);
        gfx.fill_circle(gfx::ca(0x0D, pal.accent), c.left as f32 + cw * 0.86, c.top as f32 + ch * 0.2, ch * 0.32);
        gfx.fill_circle(gfx::ca(0x09, pal.accent), c.left as f32 + cw * 0.1, c.top as f32 + ch * 0.82, ch * 0.26);

        let l = self.settings_layout();
        let x = l.card.left as f32;
        let y = l.card.top as f32;
        let w = (l.card.right - l.card.left) as f32;
        let h = (l.card.bottom - l.card.top) as f32;
        let radius = s(18.0);
        // Soft elevation made of a few translucent rounded layers (no blur dependency).
        for (i, a) in [(4.0, 0x14u8), (9.0, 0x10u8), (15.0, 0x0A)] {
            gfx.fill_round(gfx::ca(a, 0x000000), x, y + s(i), w, h, radius + s(i * 0.5));
        }
        let surface = if pal.dark { gfx::c(0x211E1B) } else { gfx::c(0xFFFFFF) };
        gfx.fill_round(surface, x, y, w, h, radius);
        gfx.stroke_round(gfx::ca(if pal.dark { 0xB0 } else { 0xFF }, pal.border), x, y, w, h, radius, 1.0);

        let px = |v: f32| v.round() as i32;
        let content_x = l.engine_chips[0].left as f32;
        let content_w = (l.engine_chips[3].right - l.engine_chips[0].left) as f32;

        gfx.text(
            "Settings",
            content_x,
            l.title_y,
            s(320.0),
            s(if l.compact { 30.0 } else { 36.0 }),
            s(if l.compact { 21.0 } else { 25.0 }),
            pal.text,
            650,
            Align::Left,
            FontKind::Display,
        );
        if l.sub_y >= 0.0 {
            gfx.text(
                "Search, new tabs and the little things.",
                content_x,
                l.sub_y,
                content_w,
                s(20.0),
                s(13.0),
                pal.muted,
                400,
                Align::Left,
                FontKind::Ui,
            );
        }

        gfx.text(
            "SEARCH ENGINE",
            content_x,
            l.sec1_label_y,
            content_w,
            s(18.0),
            s(10.5),
            pal.muted,
            650,
            Align::Left,
            FontKind::Ui,
        );
        for i in 0..4 {
            let r = l.engine_chips[i];
            self.paint_chip(gfx, r, ENGINE_LABELS[i], self.settings_engine == i, matches!(self.hover, Hover::EngineChip(j) if j == i));
        }

        let sr = l.search_rect;
        let field_bg = self.settings_field_bg();
        gfx.fill_round(field_bg, sr.left as f32, sr.top as f32, (sr.right - sr.left) as f32, (sr.bottom - sr.top) as f32, s(10.0));
        let search_focus = unsafe { GetFocus() == self.search_edit };
        gfx.stroke_round(
            if search_focus { pal.accent } else { pal.border },
            sr.left as f32,
            sr.top as f32,
            (sr.right - sr.left) as f32,
            (sr.bottom - sr.top) as f32,
            s(10.0),
            if search_focus { s(1.4) } else { 1.0 },
        );
        if l.search_hint_y >= 0.0 {
            gfx.text(
                "Used when the engine is set to Custom. Put %s where the query goes.",
                content_x,
                l.search_hint_y,
                content_w,
                s(18.0),
                s(11.5),
                pal.faint,
                400,
                Align::Left,
                FontKind::Ui,
            );
        }

        gfx.text(
            "NEW TAB",
            content_x,
            l.sec2_label_y,
            content_w,
            s(18.0),
            s(10.5),
            pal.muted,
            650,
            Align::Left,
            FontKind::Ui,
        );
        for i in 0..2 {
            let r = l.newtab_chips[i];
            self.paint_chip(gfx, r, NEWTAB_LABELS[i], self.settings_newtab == i, matches!(self.hover, Hover::NewTabChip(j) if j == i));
        }
        let hr = l.home_rect;
        gfx.fill_round(field_bg, hr.left as f32, hr.top as f32, (hr.right - hr.left) as f32, (hr.bottom - hr.top) as f32, s(10.0));
        let home_focus = unsafe { GetFocus() == self.home_edit };
        gfx.stroke_round(
            if home_focus { pal.accent } else { pal.border },
            hr.left as f32,
            hr.top as f32,
            (hr.right - hr.left) as f32,
            (hr.bottom - hr.top) as f32,
            s(10.0),
            if home_focus { s(1.4) } else { 1.0 },
        );
        if l.home_hint_y >= 0.0 {
            gfx.text(
                "A full http:// or https:// address. Session restore is always on.",
                content_x,
                l.home_hint_y,
                content_w,
                s(18.0),
                s(11.5),
                pal.faint,
                400,
                Align::Left,
                FontKind::Ui,
            );
        }

        if l.sec3_label_y >= 0.0 {
            gfx.text(
                "PRIVACY & TRANSLATION",
                content_x,
                l.sec3_label_y,
                content_w,
                s(18.0),
                s(10.5),
                pal.muted,
                650,
                Align::Left,
                FontKind::Ui,
            );
            let pw_label = format!("Save passwords: {}", if self.settings_pw { "On" } else { "Off" });
            self.paint_chip(gfx, l.pw_chip, &pw_label, self.settings_pw, matches!(self.hover, Hover::PwToggle));
            let hist_label = format!("History suggestions: {}", if self.settings_hist { "On" } else { "Off" });
            self.paint_chip(gfx, l.hist_chip, &hist_label, self.settings_hist, matches!(self.hover, Hover::HistToggle));
            let lang_label = format!("Translate: {}", LANGS[self.settings_lang.min(LANGS.len() - 1)].1);
            self.paint_chip(gfx, l.lang_chip, &lang_label, false, matches!(self.hover, Hover::LangChip));
            self.paint_chip(gfx, l.pw_delete, "Clear passwords", false, matches!(self.hover, Hover::PwDeleteAll));
            self.paint_chip(gfx, l.hist_delete, "Clear history", false, matches!(self.hover, Hover::HistDelete));
        }

        if let Some(err) = self.overlay_error.clone() {
            gfx.text(
                &err,
                content_x,
                l.error_y,
                content_w,
                s(18.0),
                s(12.0),
                pal.danger,
                600,
                Align::Left,
                FontKind::Ui,
            );
        }

        // Buttons
        let save = l.save_rect;
        let save_hover = matches!(self.hover, Hover::SettingsSave);
        gfx.fill_round(
            if save_hover { pal.accent_hover } else { pal.accent },
            save.left as f32,
            save.top as f32,
            (save.right - save.left) as f32,
            (save.bottom - save.top) as f32,
            s(11.0),
        );
        gfx.text(
            "Save changes",
            save.left as f32,
            save.top as f32,
            (save.right - save.left) as f32,
            (save.bottom - save.top) as f32,
            s(12.5),
            gfx::c(0xFFFFFF),
            650,
            Align::Center,
            FontKind::Ui,
        );
        let cancel = l.cancel_rect;
        let cancel_hover = matches!(self.hover, Hover::SettingsCancel);
        if cancel_hover {
            gfx.fill_round(pal.control_hover, cancel.left as f32, cancel.top as f32, (cancel.right - cancel.left) as f32, (cancel.bottom - cancel.top) as f32, s(11.0));
        }
        gfx.stroke_round(gfx::ca(if pal.dark { 0xB0 } else { 0xFF }, pal.border), cancel.left as f32, cancel.top as f32, (cancel.right - cancel.left) as f32, (cancel.bottom - cancel.top) as f32, s(11.0), 1.0);
        gfx.text(
            "Cancel",
            cancel.left as f32,
            cancel.top as f32,
            (cancel.right - cancel.left) as f32,
            (cancel.bottom - cancel.top) as f32,
            s(12.5),
            if cancel_hover { pal.text } else { pal.muted },
            600,
            Align::Center,
            FontKind::Ui,
        );
        let _ = px;
    }

    fn paint_chip(&self, gfx: &mut Gfx, r: RECT, label: &str, selected: bool, hovered: bool) {
        let pal = self.palette;
        let dpi = self.dpi;
        let s = |v: f32| v * dpi;
        let x = r.left as f32;
        let y = r.top as f32;
        let w = (r.right - r.left) as f32;
        let h = (r.bottom - r.top) as f32;
        if selected {
            gfx.fill_round(pal.accent, x, y, w, h, s(10.0));
        } else {
            let bg = if hovered {
                pal.control_hover
            } else if pal.dark {
                gfx::c(0x2A2724)
            } else {
                gfx::c(0xF4F0EB)
            };
            gfx.fill_round(bg, x, y, w, h, s(10.0));
            gfx.stroke_round(pal.border, x, y, w, h, s(10.0), 1.0);
        }
        gfx.text(
            label,
            x,
            y,
            w,
            h,
            s(12.5),
            if selected { gfx::c(0xFFFFFF) } else { pal.text },
            if selected { 650 } else { 500 },
            Align::Center,
            FontKind::Ui,
        );
    }

    pub(crate) fn settings_field_bg(&self) -> u32 {
        if self.palette.dark {
            gfx::c(0x171513)
        } else {
            gfx::c(0xF7F4F0)
        }
    }

    // -----------------------------------------------------------------------
    // Rusta Start: GitHub star call-to-action
    // -----------------------------------------------------------------------

    pub(crate) fn star_btn_rect(&self) -> RECT {
        let dpi = self.dpi;
        let s = |v: f32| v * dpi;
        let pill = self.start_search_rect();
        let c = self.content_rect();
        let cw = (c.right - c.left) as f32;
        let w = s(452.0).min(cw - s(40.0)).max(s(260.0));
        let h = s(40.0);
        let y = pill.bottom as f32 + s(54.0);
        let x = c.left as f32 + (cw - w) / 2.0;
        rect(x, y, w, h)
    }

    pub(crate) fn paint_star_button(&mut self, gfx: &mut Gfx) {
        let pal = self.palette;
        let dpi = self.dpi;
        let s = |v: f32| v * dpi;
        let r = self.star_btn_rect();
        let hovered = matches!(self.hover, Hover::StarLink);
        let x = r.left as f32;
        let y = r.top as f32;
        let w = (r.right - r.left) as f32;
        let h = (r.bottom - r.top) as f32;
        let bg = if hovered { pal.accent_soft } else if pal.dark { gfx::ca(0x90, 0x211E1B) } else { gfx::ca(0xCC, 0xFFFFFF) };
        gfx.fill_round(bg, x, y, w, h, h / 2.0);
        gfx.stroke_round(if hovered { pal.accent } else { pal.border }, x, y, w, h, h / 2.0, if hovered { s(1.4) } else { 1.0 });
        // Star glyph
        gfx.icon("\u{E734}", x + s(14.0), y, s(24.0), h, s(13.0), pal.accent);
        let label = "Please give a star to the project on GitHub";
        let label_w = w - s(82.0);
        gfx.text(label, x + s(40.0), y, label_w, h, s(12.5), if hovered { pal.text } else { pal.text }, 600, Align::Left, FontKind::Ui);
        // Repo chip on the right
        gfx.text("mr-r0ot/Rusta-Browser", x + w - s(172.0), y, s(146.0), h, s(11.0), pal.muted, 500, Align::Right, FontKind::Ui);
        gfx.icon("\u{E8A7}", x + w - s(24.0), y, s(18.0), h, s(9.5), pal.muted);
    }

    // -----------------------------------------------------------------------
    // Confirm-download overlay
    // -----------------------------------------------------------------------

    fn confirm_layout(&self) -> ConfirmLayout {
        let dpi = self.dpi;
        let s = |v: f32| v * dpi;
        let c = self.content_rect();
        let cw = (c.right - c.left) as f32;
        let ch = (c.bottom - c.top) as f32;
        let card_w = s(620.0).min(cw - s(32.0)).max(s(300.0));
        let card_h = s(292.0).min(ch - s(24.0)).max(s(250.0));
        let cx = c.left as f32 + (cw - card_w) / 2.0;
        let cy = c.top as f32 + (ch - card_h) / 2.0;
        let pad = s(28.0);
        let ix = cx + pad;
        let iw = card_w - pad * 2.0;
        let title_y = cy + s(22.0);
        let file_y = cy + s(66.0);
        let host_y = cy + s(94.0);
        let label_y = cy + s(124.0);
        let path_rect = rect(ix, cy + s(146.0), iw, s(38.0));
        let err_y = cy + s(192.0);
        let btn_h = s(38.0);
        let btn_y = cy + card_h - s(22.0) - btn_h;
        let save_w = s(176.0);
        let cancel_w = s(96.0);
        ConfirmLayout {
            card: rect(cx, cy, card_w, card_h),
            icon_cx: ix + s(20.0),
            icon_cy: title_y + s(16.0),
            title_x: ix + s(50.0),
            title_y,
            file_y,
            host_y,
            label_y,
            path_rect,
            err_y,
            save_rect: rect(ix + iw - save_w, btn_y, save_w, btn_h),
            cancel_rect: rect(ix + iw - save_w - s(10.0) - cancel_w, btn_y, cancel_w, btn_h),
        }
    }

    fn confirm_edit_rect(&self) -> RECT {
        let l = self.confirm_layout();
        let dpi = self.dpi;
        let s = |v: f32| v * dpi;
        let h = ((l.path_rect.bottom - l.path_rect.top) as f32 - s(8.0)).max(s(20.0));
        RECT {
            left: l.path_rect.left + s(12.0) as i32,
            top: l.path_rect.top + ((l.path_rect.bottom - l.path_rect.top) as f32 - h) as i32 / 2,
            right: l.path_rect.right - s(12.0) as i32,
            bottom: l.path_rect.top + ((l.path_rect.bottom - l.path_rect.top) as f32 - h) as i32 / 2 + h as i32,
        }
    }

    pub(crate) fn confirm_hover_at(&self, x: f32, y: f32) -> Option<Hover> {
        let l = self.confirm_layout();
        if pt_in_r(l.save_rect, x, y) {
            return Some(Hover::ConfirmSave);
        }
        if pt_in_r(l.cancel_rect, x, y) {
            return Some(Hover::ConfirmCancel);
        }
        None
    }

    pub(crate) fn confirm_click(&mut self, h: Hover) {
        match h {
            Hover::ConfirmSave => self.confirm_download_save(),
            Hover::ConfirmCancel => self.confirm_download_cancel(),
            _ => {}
        }
    }

    pub(crate) fn paint_confirm_overlay(&mut self, gfx: &mut Gfx) {
        let pal = self.palette;
        let dpi = self.dpi;
        let s = |v: f32| v * dpi;
        let c = self.content_rect();
        let cw = (c.right - c.left) as f32;
        let ch = (c.bottom - c.top) as f32;
        gfx.gradient_rect(c.left as f32, c.top as f32, cw, ch, pal.start_top, pal.start_bottom);
        gfx.fill_circle(gfx::ca(0x0D, pal.accent), c.left as f32 + cw * 0.86, c.top as f32 + ch * 0.2, ch * 0.32);
        gfx.fill_circle(gfx::ca(0x09, pal.accent), c.left as f32 + cw * 0.1, c.top as f32 + ch * 0.82, ch * 0.26);

        let l = self.confirm_layout();
        let x = l.card.left as f32;
        let y = l.card.top as f32;
        let w = (l.card.right - l.card.left) as f32;
        let h = (l.card.bottom - l.card.top) as f32;
        let radius = s(18.0);
        for (i, a) in [(4.0, 0x14u8), (9.0, 0x10u8), (15.0, 0x0A)] {
            gfx.fill_round(gfx::ca(a, 0x000000), x, y + s(i), w, h, radius + s(i * 0.5));
        }
        let surface = if pal.dark { gfx::c(0x211E1B) } else { gfx::c(0xFFFFFF) };
        gfx.fill_round(surface, x, y, w, h, radius);
        gfx.stroke_round(gfx::ca(if pal.dark { 0xB0 } else { 0xFF }, pal.border), x, y, w, h, radius, 1.0);

        let (file_name, host, size_hint) = self
            .confirm_pending
            .as_ref()
            .map(|p| {
                let name = p
                    .default_path
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| "download".into());
                let host = p
                    .url
                    .split("://")
                    .nth(1)
                    .unwrap_or(&p.url)
                    .split('/')
                    .next()
                    .unwrap_or("")
                    .to_string();
                (name, host, String::new())
            })
            .unwrap_or_else(|| ("download".into(), String::new(), String::new()));
        let _ = size_hint;

        gfx.fill_circle(pal.accent_soft, l.icon_cx, l.icon_cy, s(18.0));
        gfx.icon("\u{E896}", l.icon_cx - s(12.0), l.icon_cy - s(12.0), s(24.0), s(24.0), s(12.5), pal.accent);
        gfx.text(
            "Confirm download",
            l.title_x,
            l.title_y,
            x + w - l.title_x + x - s(20.0),
            s(32.0),
            s(21.0),
            pal.text,
            650,
            Align::Left,
            FontKind::Display,
        );
        gfx.text(&file_name, l.title_x, l.file_y, w - (l.title_x - x) - s(28.0), s(26.0), s(15.0), pal.text, 650, Align::Left, FontKind::Ui);
        gfx.text(
            &format!("from {host}"),
            l.title_x,
            l.host_y,
            w - (l.title_x - x) - s(28.0),
            s(18.0),
            s(11.5),
            pal.muted,
            400,
            Align::Left,
            FontKind::Ui,
        );
        gfx.text("SAVE TO", l.path_rect.left as f32, l.label_y, s(200.0), s(18.0), s(10.5), pal.muted, 650, Align::Left, FontKind::Ui);

        let pr = l.path_rect;
        let field_bg = self.settings_field_bg();
        gfx.fill_round(field_bg, pr.left as f32, pr.top as f32, (pr.right - pr.left) as f32, (pr.bottom - pr.top) as f32, s(10.0));
        let focused = unsafe { GetFocus() == self.confirm_path_edit };
        gfx.stroke_round(
            if focused { pal.accent } else { pal.border },
            pr.left as f32,
            pr.top as f32,
            (pr.right - pr.left) as f32,
            (pr.bottom - pr.top) as f32,
            s(10.0),
            if focused { s(1.4) } else { 1.0 },
        );
        if let Some(err) = self.confirm_error.clone() {
            gfx.text(&err, l.path_rect.left as f32, l.err_y, (pr.right - pr.left) as f32, s(18.0), s(12.0), pal.danger, 600, Align::Left, FontKind::Ui);
        } else {
            gfx.text(
                "The file is downloaded directly and resumes automatically if the connection drops.",
                l.path_rect.left as f32,
                l.err_y,
                (pr.right - pr.left) as f32,
                s(18.0),
                s(11.5),
                pal.faint,
                400,
                Align::Left,
                FontKind::Ui,
            );
        }

        let save = l.save_rect;
        let save_hover = matches!(self.hover, Hover::ConfirmSave);
        gfx.fill_round(
            if save_hover { pal.accent_hover } else { pal.accent },
            save.left as f32,
            save.top as f32,
            (save.right - save.left) as f32,
            (save.bottom - save.top) as f32,
            s(11.0),
        );
        let save_label = if self.confirm_overwrite { "Replace & download" } else { "Download" };
        gfx.text(
            save_label,
            save.left as f32,
            save.top as f32,
            (save.right - save.left) as f32,
            (save.bottom - save.top) as f32,
            s(12.5),
            gfx::c(0xFFFFFF),
            650,
            Align::Center,
            FontKind::Ui,
        );
        let cancel = l.cancel_rect;
        let cancel_hover = matches!(self.hover, Hover::ConfirmCancel);
        if cancel_hover {
            gfx.fill_round(pal.control_hover, cancel.left as f32, cancel.top as f32, (cancel.right - cancel.left) as f32, (cancel.bottom - cancel.top) as f32, s(11.0));
        }
        gfx.stroke_round(
            gfx::ca(if pal.dark { 0xB0 } else { 0xFF }, pal.border),
            cancel.left as f32,
            cancel.top as f32,
            (cancel.right - cancel.left) as f32,
            (cancel.bottom - cancel.top) as f32,
            s(11.0),
            1.0,
        );
        gfx.text(
            "Cancel",
            cancel.left as f32,
            cancel.top as f32,
            (cancel.right - cancel.left) as f32,
            (cancel.bottom - cancel.top) as f32,
            s(12.5),
            if cancel_hover { pal.text } else { pal.muted },
            600,
            Align::Center,
            FontKind::Ui,
        );
    }

    pub(crate) fn open_star_link(&mut self) {
        self.open_new_web_tab(GITHUB_URL, true);
    }
}

struct ConfirmLayout {
    card: RECT,
    icon_cx: f32,
    icon_cy: f32,
    title_x: f32,
    title_y: f32,
    file_y: f32,
    host_y: f32,
    label_y: f32,
    path_rect: RECT,
    err_y: f32,
    save_rect: RECT,
    cancel_rect: RECT,
}

fn rect(x: f32, y: f32, w: f32, h: f32) -> RECT {
    RECT {
        left: x.round() as i32,
        top: y.round() as i32,
        right: (x + w).round() as i32,
        bottom: (y + h).round() as i32,
    }
}

fn pt_in_r(r: RECT, x: f32, y: f32) -> bool {
    x >= r.left as f32 && x < r.right as f32 && y >= r.top as f32 && y < r.bottom as f32
}

#[cfg(test)]
pub(crate) const _OVERLAY_IDS: (usize, usize) = (3, 4);

// ===========================================================================
// Built-in VPN panel
// ===========================================================================

#[derive(Clone)]
struct VpnLayout {
    card: RECT,
    close: RECT,
    connect: RECT,
    fetch: RECT,
    channels: RECT,
    rows: Vec<(usize, RECT)>,
    scroll_area: RECT,
    lan_rect: RECT,
}

impl BrowserWindow {
    fn vpn_layout(&self) -> VpnLayout {
        let s = |v: f32| v * self.dpi;
        let c = self.content_rect();
        let cw = (c.right - c.left) as f32;
        let ch = (c.bottom - c.top) as f32;
        let card_w = s(560.0).min(cw - s(28.0)).max(s(320.0));
        let card_h = s(640.0).min(ch - s(20.0)).max(s(300.0));
        let cx = c.left as f32 + (cw - card_w) / 2.0;
        let cy = c.top as f32 + (ch - card_h) / 2.0;
        let card = rect(cx, cy, card_w, card_h);
        let pad = s(24.0);
        let ix = cx + pad;
        let iw = card_w - pad * 2.0;
        let close = rect(ix + iw - s(30.0), cy + s(18.0), s(30.0), s(30.0));
        let connect = rect(ix, cy + s(78.0), iw, s(46.0));
        let gap = s(8.0);
        let half = (iw - gap) / 2.0;
        let fetch = rect(ix, cy + s(142.0), half, s(36.0));
        let channels = rect(ix + half + gap, cy + s(142.0), half, s(36.0));
        let rows_top = cy + s(236.0);
        let row_h = s(38.0);
        let scroll_area = rect(ix, rows_top, iw, (cy + card_h - s(42.0)) - rows_top);
        let lan_rect = rect(ix, cy + s(196.0), iw, s(28.0));
        let mut rows = Vec::new();
        let start = (self.vpn_scroll / row_h).floor().max(0.0) as usize;
        for i in start..self.vpn_servers.len() {
            let y = rows_top + i as f32 * row_h - self.vpn_scroll;
            if y + row_h < rows_top {
                continue;
            }
            if y > scroll_area.bottom as f32 {
                break;
            }
            rows.push((i, rect(ix, y, iw, row_h - s(4.0))));
        }
        VpnLayout { card, close, connect, fetch, channels, rows, scroll_area, lan_rect }
    }

    pub(crate) fn vpn_scroll_max(&self) -> f32 {
        let s = |v: f32| v * self.dpi;
        let c = self.content_rect();
        let ch = (c.bottom - c.top) as f32;
        let card_h = s(640.0).min(ch - s(20.0)).max(s(300.0));
        let rows_top = s(236.0);
        let visible = (card_h - s(42.0)) - rows_top;
        let content = self.vpn_servers.len() as f32 * s(38.0);
        (content - visible.max(0.0)).max(0.0)
    }

    pub(crate) fn vpn_scroll_by(&mut self, delta: f32) {
        let max = self.vpn_scroll_max();
        self.vpn_scroll_target = (self.vpn_scroll_target + delta).clamp(0.0, max);
        self.invalidate();
    }

    pub(crate) fn open_vpn_overlay(&mut self) {
        if self.is_private {
            // Private windows keep their own in-memory VPN/score state; reading the server cache
            // is fine, but nothing from private browsing (history/passwords) is persisted.
            if !self.vpn_fetching && !self.vpn_connected {
                self.vpn_servers = crate::vpn::load_servers();
                if self.vpn_selected.is_none() && !self.vpn_servers.is_empty() {
                    self.vpn_selected = Some(0);
                }
            }
        }
        self.vpn_channels = crate::vpn::load_channels();
        if self.vpn_selected.is_none() && !self.vpn_servers.is_empty() {
            self.vpn_selected = Some(0);
        }
        self.overlay = Overlay::Vpn;
        if let Some(tab) = self.tabs.get(self.active) {
            if let Some(c) = &tab.controller {
                let _ = unsafe { c.SetIsVisible(false) };
            }
        }
        self.layout_edits();
        self.invalidate();
    }

    pub(crate) fn close_vpn_overlay(&mut self) {
        if self.overlay != Overlay::Vpn {
            return;
        }
        self.overlay = Overlay::None;
        self.layout_edits();
        self.enforce_active_webview();
        self.update_omnibox_text();
        self.invalidate();
        if !self.pending_downloads.is_empty() && !self.closing {
            unsafe {
                let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                    Some(self.hwnd),
                    crate::window::WM_APP_DOWNLOADS,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        }
    }

    pub(crate) fn vpn_hover_at(&self, x: f32, y: f32) -> Hover {
        let l = self.vpn_layout();
        if pt_in_r(l.close, x, y) {
            return Hover::VpnClose;
        }
        if pt_in_r(l.connect, x, y) {
            return Hover::VpnConnect;
        }
        if pt_in_r(l.fetch, x, y) {
            return Hover::VpnFetch;
        }
        if pt_in_r(l.channels, x, y) {
            return Hover::VpnChannels;
        }
        if pt_in_r(l.lan_rect, x, y) {
            return Hover::VpnLan;
        }
        for (i, r) in &l.rows {
            if pt_in_r(*r, x, y) {
                return Hover::VpnServer(*i);
            }
        }
        Hover::None
    }

    pub(crate) fn vpn_click(&mut self, h: Hover) {
        match h {
            Hover::VpnClose => self.close_vpn_overlay(),
            Hover::VpnConnect => {
                if self.vpn_connected || self.vpn_connecting {
                    self.disconnect_vpn("Disconnected");
                } else {
                    self.connect_selected_vpn();
                }
            }
            Hover::VpnFetch => self.start_vpn_fetch(),
            Hover::VpnChannels => self.open_vpn_channels_editor(),
            Hover::VpnLan => {
                let on = !self.vpn_lan;
                if crate::socks::set_lan_enabled(on) {
                    self.vpn_lan = on;
                    self.show_notice(if on { "SOCKS shared on 0.0.0.0:10809 (trusted LAN only)" } else { "SOCKS is local only again" });
                } else {
                    self.vpn_lan = false;
                    self.show_notice("Could not bind 0.0.0.0:10809");
                }
                self.invalidate();
            }
            Hover::VpnServer(i) => {
                if i < self.vpn_servers.len() {
                    self.vpn_selected = Some(i);
                    self.vpn_error = None;
                    if self.vpn_connected && !self.vpn_connecting {
                        self.disconnect_vpn("Switching server...");
                        self.connect_selected_vpn();
                    }
                    self.invalidate();
                }
            }
            _ => {}
        }
    }

    pub(crate) fn open_vpn_channels_editor(&mut self) {
        let path = crate::vpn::ensure_channels_file();
        let w = crate::window::wide(&path.to_string_lossy());
        let _ = self.copy_to_clipboard(&path.to_string_lossy());
        unsafe {
            windows::Win32::UI::Shell::ShellExecuteW(
                Some(self.hwnd),
                windows::core::w!("open"),
                windows::core::w!("notepad.exe"),
                windows::core::PCWSTR(w.as_ptr()),
                windows::core::PCWSTR::null(),
                windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL,
            );
        }
        self.vpn_channels = crate::vpn::load_channels();
        self.show_notice("Channels file opened - one @channel per line");
    }

    pub(crate) fn start_vpn_fetch(&mut self) {
        if self.vpn_fetching {
            return;
        }
        self.vpn_channels = crate::vpn::load_channels();
        if self.vpn_channels.is_empty() {
            self.vpn_error = Some("No public channels configured. Open Telegram channels and add @channel names.".into());
            self.invalidate();
            return;
        }
        // If Telegram is blocked directly, reuse a previously tested server as the bootstrap
        // tunnel before asking Telegram for new configs. This is the documented bypass path.
        if !self.vpn_connected && !self.vpn_servers.is_empty() {
            self.vpn_status = "Connecting through saved server before fetching...".into();
            // Try the selected server first, then up to two other saved configs. This is the
            // bootstrap bypass when t.me is blocked on the direct connection.
            let original = self.vpn_selected;
            let mut order: Vec<usize> = (0..self.vpn_servers.len()).collect();
            order.sort_by_key(|i| std::cmp::Reverse(self.vpn_servers[*i].score));
            if let Some(sel) = original {
                if let Some(pos) = order.iter().position(|i| *i == sel) {
                    order.rotate_left(pos);
                }
            }
            for idx in order.into_iter().take(3) {
                self.vpn_selected = Some(idx);
                self.connect_selected_vpn();
                if self.vpn_connected { break; }
            }
            if !self.vpn_connected {
                self.vpn_selected = original;
            }
        }
        let (tx, rx) = std::sync::mpsc::channel();
        self.vpn_fetch_rx = Some(rx);
        self.vpn_fetching = true;
        self.vpn_connecting = false;
        self.vpn_error = None;
        self.vpn_status = "Fetching servers...".into();
        crate::vpn::spawn_fetch(self.vpn_channels.clone(), self.vpn_servers.clone(), tx);
        self.invalidate();
    }

    pub(crate) fn disconnect_vpn(&mut self, status: &str) {
        crate::vpn::stop_leaf(&mut self.vpn_child);
        crate::vpn::signal_tunnel_stop();
        crate::socks::set_vpn_mode(false);
        crate::download::set_fetch_proxy(None);
        self.vpn_connected = false;
        self.vpn_connecting = false;
        self.vpn_tunnel_helper = false;
        self.vpn_status = status.to_string();
        self.vpn_error = None;
        self.invalidate();
    }

    pub(crate) fn connect_selected_vpn(&mut self) {
        if self.vpn_servers.is_empty() {
            self.vpn_error = Some("No servers yet. Click Get New Servers first.".into());
            self.invalidate();
            return;
        }
        let Some(sel) = self.vpn_selected.or(Some(0)) else { return };
        let idx = sel.min(self.vpn_servers.len() - 1);
        self.vpn_selected = Some(idx);
        let server = self.vpn_servers[idx].clone();
        crate::vpn::stop_leaf(&mut self.vpn_child);
        crate::vpn::signal_tunnel_stop();
        crate::socks::set_vpn_mode(false);
        crate::download::set_fetch_proxy(None);
        self.vpn_connected = false;
        self.vpn_connecting = true;
        self.vpn_error = None;
        self.vpn_status = format!("Connecting to Server {} {}...", idx + 1, server.flag);
        self.invalidate();
        match crate::vpn::start_core(&server) {
            Ok((child, cfg, _wintun)) => {
                self.vpn_child = Some(child);
                self.vpn_cfg = Some(cfg.clone());
                crate::socks::set_vpn_mode(true);
                crate::download::set_fetch_proxy(Some("127.0.0.1:11081"));
                self.vpn_connected = true;
                self.vpn_connecting = false;
                self.vpn_status = format!("Connected - {} ms", server.ping());
                self.vpn_servers[idx].success = self.vpn_servers[idx].success.saturating_add(1);
                self.vpn_servers[idx].fail_streak = 0;
                self.vpn_servers[idx].score = crate::vpn::score_of(self.vpn_servers[idx].ping(), self.vpn_servers[idx].success, self.vpn_servers[idx].fail);
                if !self.is_private {
                    crate::vpn::save_servers(&self.vpn_servers);
                }
            }
            Err(e) => {
                self.vpn_connected = false;
                self.vpn_connecting = false;
                self.vpn_status = "Disconnected".into();
                self.vpn_error = Some(e);
            }
        }
        self.invalidate();
    }

    pub(crate) fn poll_vpn(&mut self) {
        let mut events = Vec::new();
        if let Some(rx) = &self.vpn_fetch_rx {
            while let Ok(ev) = rx.try_recv() {
                events.push(ev);
            }
        }
        let mut finished = false;
        for ev in events {
            match ev {
                crate::vpn::VpnEvent::Progress(p) => {
                    self.vpn_status = p;
                    self.invalidate();
                }
                crate::vpn::VpnEvent::Done { servers, stats } => {
                    finished = true;
                    self.vpn_fetching = false;
                    self.vpn_servers = servers;
                    self.vpn_selected = Some(0);
                    self.vpn_error = None;
                    self.vpn_status = format!("Found {} live servers ({stats})", self.vpn_servers.len());
                    if !self.is_private {
                        crate::vpn::save_servers(&self.vpn_servers);
                    }
                    self.show_notice(&format!("{} VPN servers ready", self.vpn_servers.len()));
                    // Connect to the fastest server automatically.
                    self.connect_selected_vpn();
                }
                crate::vpn::VpnEvent::Error(e) => {
                    finished = true;
                    self.vpn_fetching = false;
                    self.vpn_status = "Disconnected".into();
                    self.vpn_error = Some(e);
                    self.invalidate();
                }
            }
        }
        if finished {
            self.vpn_fetch_rx = None;
        }
        // If the Leaf process exits unexpectedly while connected, mark the server failed and
        // move to the best remaining one automatically.
        if self.vpn_connected && !self.vpn_connecting {
            let exited = self.vpn_child.as_mut().and_then(|c| c.try_wait().ok()).flatten().is_some();
            if exited && self.vpn_fetch_rx.is_none() {
                let failed = self.vpn_selected.unwrap_or(0);
                self.vpn_connected = false;
                crate::socks::set_vpn_mode(false);
                if failed < self.vpn_servers.len() {
                    self.vpn_servers[failed].fail = self.vpn_servers[failed].fail.saturating_add(1);
                    self.vpn_servers[failed].fail_streak = self.vpn_servers[failed].fail_streak.saturating_add(1);
                    self.vpn_servers[failed].score = crate::vpn::score_of(self.vpn_servers[failed].ping(), self.vpn_servers[failed].success, self.vpn_servers[failed].fail);
                }
                let next = self.vpn_servers.iter().enumerate().filter(|(i, _)| *i != failed).max_by_key(|(_, s)| s.score).map(|(i, _)| i);
                if let Some(ni) = next {
                    self.vpn_selected = Some(ni);
                    self.show_notice("Server dropped - switching to next best");
                    self.connect_selected_vpn();
                } else {
                    self.vpn_status = "Disconnected".into();
                    self.vpn_error = Some("The VPN server stopped unexpectedly.".into());
                }
            }
        }
    }

    pub(crate) fn paint_vpn_overlay(&mut self, gfx: &mut Gfx) {
        let pal = self.palette;
        let dpi = self.dpi;
        let s = |v: f32| v * dpi;
        let c = self.content_rect();
        let cw = (c.right - c.left) as f32;
        let ch = (c.bottom - c.top) as f32;
        gfx.gradient_rect(c.left as f32, c.top as f32, cw, ch, pal.start_top, pal.start_bottom);
        gfx.fill_circle(gfx::ca(0x0D, pal.accent), c.left as f32 + cw * 0.86, c.top as f32 + ch * 0.2, ch * 0.32);
        gfx.fill_circle(gfx::ca(0x09, pal.accent), c.left as f32 + cw * 0.1, c.top as f32 + ch * 0.82, ch * 0.26);
        let l = self.vpn_layout();
        let x = l.card.left as f32;
        let y = l.card.top as f32;
        let w = (l.card.right - l.card.left) as f32;
        let h = (l.card.bottom - l.card.top) as f32;
        let radius = s(18.0);
        for (i, a) in [(4.0, 0x14u8), (9.0, 0x10u8), (15.0, 0x0A)] {
            gfx.fill_round(gfx::ca(a, 0x000000), x, y + s(i), w, h, radius + s(i * 0.5));
        }
        let surface = if pal.dark { gfx::c(0x211E1B) } else { gfx::c(0xFFFFFF) };
        gfx.fill_round(surface, x, y, w, h, radius);
        gfx.stroke_round(gfx::ca(if pal.dark { 0xB0 } else { 0xFF }, pal.border), x, y, w, h, radius, 1.0);
        let pad = s(24.0);
        let ix = x + pad;
        let iw = w - pad * 2.0;
        gfx.text("Rusta VPN", ix, y + s(18.0), s(260.0), s(34.0), s(23.0), pal.text, 650, Align::Left, FontKind::Display);
        let status = if self.vpn_connected { self.vpn_status.as_str() } else if self.vpn_connecting { "Connecting-" } else { "Disconnected" };
        let (st_col, st_bg) = if self.vpn_connected {
            (pal.accent, pal.accent_soft)
        } else if self.vpn_fetching || self.vpn_connecting {
            (pal.accent, pal.accent_soft)
        } else {
            (pal.muted, pal.control_hover)
        };
        let badge_w = s(146.0);
        gfx.fill_round(st_bg, x + w - pad - s(38.0) - badge_w, y + s(22.0), badge_w, s(24.0), s(12.0));
        gfx.fill_circle(st_col, x + w - pad - s(38.0) - badge_w + s(14.0), y + s(34.0), s(3.5));
        gfx.text(&format!("{}", status), x + w - pad - s(38.0) - badge_w + s(24.0), y + s(22.0), badge_w - s(30.0), s(24.0), s(11.0), st_col, 600, Align::Left, FontKind::Ui);
        let close_hover = matches!(self.hover, Hover::VpnClose);
        if close_hover {
            gfx.fill_round(pal.control_hover, l.close.left as f32, l.close.top as f32, s(30.0), s(30.0), s(8.0));
        }
        gfx.icon("\u{E711}", l.close.left as f32, l.close.top as f32, s(30.0), s(30.0), s(11.0), if close_hover { pal.text } else { pal.muted });

        // Big connect / disconnect button
        let cr = l.connect;
        let c_hover = matches!(self.hover, Hover::VpnConnect);
        let btn_bg = if self.vpn_connected {
            if pal.dark { gfx::c(0x3A2A22) } else { gfx::c(0xFBF0E9) }
        } else if c_hover {
            pal.accent_hover
        } else {
            pal.accent
        };
        gfx.fill_round(btn_bg, cr.left as f32, cr.top as f32, iw, s(46.0), s(13.0));
        let label = if self.vpn_connected { "Disconnect" } else if self.vpn_connecting || self.vpn_fetching { "Connecting-" } else { "Connect" };
        let fg = if self.vpn_connected { pal.accent } else { gfx::c(0xFFFFFF) };
        gfx.text(label, cr.left as f32, cr.top as f32, iw, s(46.0), s(15.0), fg, 650, Align::Center, FontKind::Ui);

        // Status / selected details
        let detail = if let Some(i) = self.vpn_selected.filter(|i| *i < self.vpn_servers.len()) {
            let sv = &self.vpn_servers[i];
            if self.vpn_connected {
                format!("Server {} {}  ·  {} ms  ·  score {}", i + 1, sv.flag, sv.ping(), sv.score)
            } else if self.vpn_fetching || self.vpn_connecting {
                self.vpn_status.clone()
            } else {
                format!("Fastest: Server {} {}  ·  {} ms  ·  score {}", i + 1, sv.flag, sv.ping(), sv.score)
            }
        } else if self.vpn_fetching {
            self.vpn_status.clone()
        } else {
            "No servers yet - fetch from public Telegram channels.".to_string()
        };
        gfx.text(&detail, ix, y + s(52.0), iw - s(190.0), s(18.0), s(11.5), pal.muted, 500, Align::Left, FontKind::Ui);
        if let Some(err) = &self.vpn_error {
            let e = err.clone();
            gfx.text(&e, ix, y + s(202.0), iw, s(30.0), s(10.5), pal.danger, 500, Align::Left, FontKind::Ui);
        } else {
            let endpoint = if self.vpn_lan {
                "SOCKS 0.0.0.0:10809  (LAN share ON - no auth, trusted networks only)".to_string()
            } else {
                "SOCKS 127.0.0.1:10808  (click to share on LAN: OFF)".to_string()
            };
            let lan_hover = matches!(self.hover, Hover::VpnLan);
            gfx.text(
                &endpoint,
                ix,
                y + s(202.0),
                iw,
                s(24.0),
                s(10.5),
                if self.vpn_lan { pal.accent } else if lan_hover { pal.text } else { pal.faint },
                500,
                Align::Left,
                FontKind::Ui,
            );
        }

        // Secondary chips
        self.paint_chip(gfx, l.fetch, if self.vpn_fetching { "Fetching..." } else { "Get New Servers" }, false, matches!(self.hover, Hover::VpnFetch));
        self.paint_chip(gfx, l.channels, &format!("Telegram channels ({})", self.vpn_channels.len()), false, matches!(self.hover, Hover::VpnChannels));

        // Server list
        if self.vpn_servers.is_empty() {
            gfx.text("No servers yet", ix, y + s(300.0), iw, s(26.0), s(13.0), pal.muted, 600, Align::Center, FontKind::Ui);
            gfx.text("Add public channels, then press Get New Servers.", ix, y + s(326.0), iw, s(22.0), s(11.0), pal.faint, 400, Align::Center, FontKind::Ui);
        }
        let area = l.scroll_area;
        gfx.push_clip(area.left as f32, area.top as f32, (area.right - area.left) as f32, (area.bottom - area.top) as f32);
        for (i, r) in &l.rows {
            let sv = &self.vpn_servers[*i];
            let selected = self.vpn_selected == Some(*i);
            let hovered = matches!(self.hover, Hover::VpnServer(j) if j == *i);
            let bg = if selected {
                pal.accent_soft
            } else if hovered {
                pal.control_hover
            } else {
                gfx::ca(0, 0)
            };
            if bg != 0 {
                gfx.fill_round(bg, r.left as f32, r.top as f32, iw, (r.bottom - r.top) as f32, s(10.0));
            }
            let active = self.vpn_connected && selected;
            let label = format!("Server {}  {}  -  {} ms", i + 1, sv.flag, sv.ping());
            gfx.text(&label, r.left as f32 + s(12.0), r.top as f32, iw - s(130.0), (r.bottom - r.top) as f32, s(12.5), if selected { pal.accent } else { pal.text }, 600, Align::Left, FontKind::Ui);
            gfx.text(&format!("score {}{}", sv.score, if active { " · connected" } else { "" }), r.left as f32 + iw - s(126.0), r.top as f32, s(114.0), (r.bottom - r.top) as f32, s(10.5), if active { pal.accent } else { pal.muted }, 500, Align::Right, FontKind::Ui);
        }
        gfx.pop_clip();
    }
}

