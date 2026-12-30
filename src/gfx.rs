use std::collections::HashMap;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_GRADIENT_STOP, D2D1_PIXEL_FORMAT,
    D2D_SIZE_U, D2D_RECT_F as RECTF,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Bitmap, ID2D1Factory, ID2D1HwndRenderTarget, ID2D1LinearGradientBrush,
    ID2D1SolidColorBrush, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, D2D1_BITMAP_PROPERTIES,
    D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_ELLIPSE, D2D1_FACTORY_TYPE_SINGLE_THREADED,
    D2D1_HWND_RENDER_TARGET_PROPERTIES, D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES,
    D2D1_PRESENT_OPTIONS_NONE, D2D1_RENDER_TARGET_PROPERTIES, D2D1_ROUNDED_RECT,
};
use windows_numerics::Vector2 as D2D_POINT_2F;
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, DWRITE_FACTORY_TYPE_SHARED,
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT,
    DWRITE_MEASURING_MODE_NATURAL, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_TRIMMING_GRANULARITY_CHARACTER,
    DWRITE_WORD_WRAPPING_NO_WRAP,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;

pub fn c(hex: u32) -> u32 {
    0xFF00_0000 | (hex & 0x00FF_FFFF)
}

pub fn ca(alpha: u8, hex: u32) -> u32 {
    ((alpha as u32) << 24) | (hex & 0x00FF_FFFF)
}

pub fn colorf(argb: u32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: ((argb >> 16) & 0xFF) as f32 / 255.0,
        g: ((argb >> 8) & 0xFF) as f32 / 255.0,
        b: (argb & 0xFF) as f32 / 255.0,
        a: ((argb >> 24) & 0xFF) as f32 / 255.0,
    }
}

#[derive(Clone, Copy)]
pub struct Palette {
    pub dark: bool,
    pub window_bg: u32,
    pub toolbar: u32,
    pub tabbar: u32,
    pub tab_active: u32,
    pub tab_hover: u32,
    pub text: u32,
    pub muted: u32,
    pub faint: u32,
    pub border: u32,
    pub accent: u32,
    pub accent_hover: u32,
    pub accent_soft: u32,
    pub danger: u32,
    pub pill: u32,
    pub pill_focus: u32,
    pub control_hover: u32,
    pub tab_text: u32,
    pub private_bg: u32,
    pub start_top: u32,
    pub start_bottom: u32,
}

impl Palette {
    pub fn light() -> Self {
        Self {
            dark: false,
            window_bg: c(0xF5F2EE),
            toolbar: c(0xF5F2EE),
            tabbar: c(0xEAE5DF),
            tab_active: c(0xF5F2EE),
            tab_hover: c(0xE2DCD5),
            text: c(0x27221E),
            muted: c(0x776E65),
            faint: c(0xA39A90),
            border: c(0xDCD4CC),
            accent: c(0xC15B37),
            accent_hover: c(0xAA4D2D),
            accent_soft: c(0xF2E0D7),
            danger: c(0xC0392B),
            pill: c(0xE8E2DB),
            pill_focus: c(0xFFFFFF),
            control_hover: c(0xE5DED6),
            tab_text: c(0x3B342E),
            private_bg: c(0xE7E0EA),
            start_top: c(0xF5F2EE),
            start_bottom: c(0xEFE6DD),
        }
    }

    pub fn dark() -> Self {
        Self {
            dark: true,
            window_bg: c(0x1A1816),
            toolbar: c(0x1A1816),
            tabbar: c(0x121110),
            tab_active: c(0x1A1816),
            tab_hover: c(0x262320),
            text: c(0xF3EEE8),
            muted: c(0xA79D92),
            faint: c(0x7B7269),
            border: c(0x35302B),
            accent: c(0xE07A56),
            accent_hover: c(0xEE8C68),
            accent_soft: c(0x3A2A22),
            danger: c(0xE05A4F),
            pill: c(0x2A2724),
            pill_focus: c(0x211F1D),
            control_hover: c(0x2B2724),
            tab_text: c(0xDAD3CB),
            private_bg: c(0x241F2B),
            start_top: c(0x1B1917),
            start_bottom: c(0x231C16),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum FontKind {
    Ui,
    Icon,
    Display,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct FormatKey {
    size: u32,
    weight: u32,
    align: u8,
    font: u8,
    trim: bool,
}

pub struct Gfx {
    factory: ID2D1Factory,
    dwrite: IDWriteFactory,
    target: ID2D1HwndRenderTarget,
    brushes: HashMap<u32, ID2D1SolidColorBrush>,
    formats: HashMap<FormatKey, IDWriteTextFormat>,
    ui_family: String,
    display_family: String,
    pub width: f32,
    pub height: f32,
}

impl Gfx {
    pub fn new(hwnd: HWND, width: u32, height: u32) -> Option<Self> {
        unsafe {
            let factory: ID2D1Factory =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None).ok()?;
            let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).ok()?;
            let rt_props = D2D1_RENDER_TARGET_PROPERTIES {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.0,
                dpiY: 96.0,
                ..Default::default()
            };
            let hwnd_props = D2D1_HWND_RENDER_TARGET_PROPERTIES {
                hwnd,
                pixelSize: D2D_SIZE_U {
                    width: width.max(1),
                    height: height.max(1),
                },
                presentOptions: D2D1_PRESENT_OPTIONS_NONE,
            };
            let target: ID2D1HwndRenderTarget =
                factory.CreateHwndRenderTarget(&rt_props, &hwnd_props).ok()?;
            let _ = target.SetTextAntialiasMode(windows::Win32::Graphics::Direct2D::D2D1_TEXT_ANTIALIAS_MODE_CLEARTYPE);
            let ui_family = pick_family(&dwrite, &["Segoe UI Variable Text", "Segoe UI"]);
            let display_family = pick_family(&dwrite, &["Segoe UI Variable Display", "Segoe UI"]);
            Some(Self {
                factory,
                dwrite,
                target,
                brushes: HashMap::new(),
                formats: HashMap::new(),
                ui_family,
                display_family,
                width: width as f32,
                height: height as f32,
            })
        }
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        self.width = width as f32;
        self.height = height as f32;
        let sz = D2D_SIZE_U {
            width: width.max(1),
            height: height.max(1),
        };
        unsafe {
            let _ = self.target.Resize(&sz);
        }
    }

    pub fn recreate(&mut self, hwnd: HWND, width: u32, height: u32) {
        if let Some(g) = Self::new(hwnd, width, height) {
            *self = g;
        }
    }

    pub fn begin_draw(&mut self) {
        unsafe {
            self.target.BeginDraw();
        }
    }

    /// Returns true if the frame was presented; false if the target must be recreated.
    pub fn end_draw(&mut self) -> bool {
        unsafe {
            let hr = self.target.EndDraw(None, None);
            hr.is_ok()
        }
    }

    pub fn clear(&mut self, argb: u32) {
        unsafe {
            self.target.Clear(Some(&colorf(argb)));
        }
    }

    fn brush(&mut self, argb: u32) -> ID2D1SolidColorBrush {
        if let Some(b) = self.brushes.get(&argb) {
            return b.clone();
        }
        let b = unsafe {
            self.target
                .CreateSolidColorBrush(&colorf(argb), None)
                .ok()
        };
        match b {
            Some(b) => {
                self.brushes.insert(argb, b.clone());
                b
            }
            None => unsafe {
                self.target
                    .CreateSolidColorBrush(&colorf(0xFF000000), None)
                    .unwrap()
            },
        }
    }

    pub fn fill_rect(&mut self, argb: u32, x: f32, y: f32, w: f32, h: f32) {
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        let b = self.brush(argb);
        unsafe {
            self.target
                .FillRectangle(&RECTF { left: x, top: y, right: x + w, bottom: y + h }, &b);
        }
    }

    pub fn fill_round(&mut self, argb: u32, x: f32, y: f32, w: f32, h: f32, r: f32) {
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        let r = r.min(w / 2.0).min(h / 2.0);
        let b = self.brush(argb);
        let rr = D2D1_ROUNDED_RECT {
            rect: RECTF { left: x, top: y, right: x + w, bottom: y + h },
            radiusX: r,
            radiusY: r,
        };
        unsafe {
            self.target.FillRoundedRectangle(&rr, &b);
        }
    }

    pub fn fill_tab(&mut self, argb: u32, x: f32, y: f32, w: f32, h: f32, r: f32) {
        self.fill_round(argb, x, y, w, h, r);
        self.fill_rect(argb, x, y + r, w, h - r);
    }

    pub fn stroke_round(&mut self, argb: u32, x: f32, y: f32, w: f32, h: f32, r: f32, width: f32) {
        let r = r.min(w / 2.0).min(h / 2.0);
        let b = self.brush(argb);
        let rr = D2D1_ROUNDED_RECT {
            rect: RECTF { left: x, top: y, right: x + w, bottom: y + h },
            radiusX: r,
            radiusY: r,
        };
        unsafe {
            self.target.DrawRoundedRectangle(&rr, &b, width, None);
        }
    }

    pub fn stroke_rect(&mut self, argb: u32, x: f32, y: f32, w: f32, h: f32, width: f32) {
        let b = self.brush(argb);
        unsafe {
            self.target.DrawRectangle(
                &RECTF { left: x, top: y, right: x + w, bottom: y + h },
                &b,
                width,
                None,
            );
        }
    }

    pub fn fill_circle(&mut self, argb: u32, cx: f32, cy: f32, r: f32) {
        let b = self.brush(argb);
        let e = D2D1_ELLIPSE {
            point: D2D_POINT_2F { X: cx, Y: cy },
            radiusX: r,
            radiusY: r,
        };
        unsafe {
            self.target.FillEllipse(&e, &b);
        }
    }

    pub fn stroke_circle(&mut self, argb: u32, cx: f32, cy: f32, r: f32, width: f32) {
        let b = self.brush(argb);
        let e = D2D1_ELLIPSE {
            point: D2D_POINT_2F { X: cx, Y: cy },
            radiusX: r,
            radiusY: r,
        };
        unsafe {
            self.target.DrawEllipse(&e, &b, width, None);
        }
    }

    pub fn line(&mut self, argb: u32, x1: f32, y1: f32, x2: f32, y2: f32, width: f32) {
        let b = self.brush(argb);
        unsafe {
            self.target.DrawLine(D2D_POINT_2F { X: x1, Y: y1 }, D2D_POINT_2F { X: x2, Y: y2 }, &b, width, None);
        }
    }

    pub fn gradient_rect(&mut self, x: f32, y: f32, w: f32, h: f32, top: u32, bottom: u32) {
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        unsafe {
            let stops = [
                D2D1_GRADIENT_STOP { position: 0.0, color: colorf(top) },
                D2D1_GRADIENT_STOP { position: 1.0, color: colorf(bottom) },
            ];
            let Ok(collection) = self.target.CreateGradientStopCollection(&stops, windows::Win32::Graphics::Direct2D::D2D1_GAMMA_2_2, windows::Win32::Graphics::Direct2D::D2D1_EXTEND_MODE_CLAMP) else { return; };
            let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                startPoint: D2D_POINT_2F { X: x, Y: y },
                endPoint: D2D_POINT_2F { X: x, Y: y + h },
            };
            let brush: ID2D1LinearGradientBrush = match self.target.CreateLinearGradientBrush(&props, None, &collection) {
                Ok(b) => b,
                Err(_) => return,
            };
            self.target.FillRectangle(&RECTF { left: x, top: y, right: x + w, bottom: y + h }, &brush);
        }
    }

    pub fn push_clip(&mut self, x: f32, y: f32, w: f32, h: f32) {
        unsafe {
            self.target.PushAxisAlignedClip(
                &RECTF { left: x, top: y, right: x + w, bottom: y + h },
                windows::Win32::Graphics::Direct2D::D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
            );
        }
    }

    pub fn pop_clip(&mut self) {
        unsafe {
            self.target.PopAxisAlignedClip();
        }
    }

    #[allow(clippy::too_many_arguments)]
    /// Draw a pre-masked, premultiplied BGRA favicon centered in a square. The favicon pixels
    /// are already circularly masked, so it can never draw outside the tab's round badge.
    pub fn draw_favicon(&mut self, f: &crate::window::Favicon, x: f32, y: f32, size: f32) {
        if f.width == 0 || f.height == 0 || f.bgra.is_empty() {
            return;
        }
        unsafe {
            let props = D2D1_BITMAP_PROPERTIES {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.0,
                dpiY: 96.0,
            };
            let sz = D2D_SIZE_U { width: f.width, height: f.height };
            let Ok(bitmap) = self.target.CreateBitmap(
                sz,
                Some(f.bgra.as_ptr() as *const core::ffi::c_void),
                f.width * 4,
                &props,
            ) else { return };
            let dest = RECTF { left: x, top: y, right: x + size, bottom: y + size };
            let src = RECTF { left: 0.0, top: 0.0, right: f.width as f32, bottom: f.height as f32 };
            self.target.DrawBitmap(
                &bitmap,
                Some(&dest),
                1.0,
                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                Some(&src),
            );
        }
    }

    pub fn text(
        &mut self,
        s: &str,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        size: f32,
        argb: u32,
        weight: u32,
        align: Align,
        font: FontKind,
    ) {
        if s.is_empty() || w <= 0.0 || h <= 0.0 {
            return;
        }
        let key = FormatKey {
            size: (size * 10.0).round().max(1.0) as u32,
            weight,
            align: match align {
                Align::Left => 0,
                Align::Center => 1,
                Align::Right => 2,
            },
            font: match font {
                FontKind::Ui => 0,
                FontKind::Icon => 1,
                FontKind::Display => 2,
            },
            trim: true,
        };
        let fmt = if let Some(f) = self.formats.get(&key) {
            f.clone()
        } else {
            let family = match font {
                FontKind::Ui => self.ui_family.as_str(),
                FontKind::Display => self.display_family.as_str(),
                FontKind::Icon => "Segoe MDL2 Assets",
            };
            let fam = wide(family);
            let created = unsafe {
                self.dwrite
                    .CreateTextFormat(
                        PCWSTR(fam.as_ptr()),
                        None,
                        DWRITE_FONT_WEIGHT(if font == FontKind::Icon { 400 } else { weight as i32 }),
                        DWRITE_FONT_STYLE_NORMAL,
                        DWRITE_FONT_STRETCH_NORMAL,
                        size.max(1.0),
                        w!(""),
                    )
                    .ok()
            };
            let Some(fmt) = created else { return };
            unsafe {
                let _ = fmt.SetTextAlignment(match align {
                    Align::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
                    Align::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
                    Align::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
                });
                let _ = fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
                let _ = fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
                let trimming = windows::Win32::Graphics::DirectWrite::DWRITE_TRIMMING {
                    granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                    delimiter: 0,
                    delimiterCount: 0,
                };
                if let Ok(sign) = self.dwrite.CreateEllipsisTrimmingSign(&fmt) {
                    let _ = fmt.SetTrimming(&trimming, &sign);
                }
            }
            self.formats.insert(key, fmt.clone());
            fmt
        };
        let wide_s: Vec<u16> = s.encode_utf16().collect();
        let b = self.brush(argb);
        unsafe {
            self.target.DrawText(&wide_s, &fmt, &RECTF { left: x, top: y, right: x + w, bottom: y + h }, &b, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
        }
    }

    /// Draw a single-line icon glyph centered in a square.
    #[allow(clippy::too_many_arguments)]
    pub fn icon(&mut self, glyph: &str, x: f32, y: f32, w: f32, h: f32, size: f32, argb: u32) {
        self.text(glyph, x, y - 1.0, w, h, size, argb, 400, Align::Center, FontKind::Icon);
    }

    pub fn measure_text(&mut self, s: &str, size: f32, weight: u32, font: FontKind) -> f32 {
        let key = FormatKey {
            size: (size * 10.0).round().max(1.0) as u32,
            weight,
            align: 0,
            font: match font {
                FontKind::Ui => 0,
                FontKind::Icon => 1,
                FontKind::Display => 2,
            },
            trim: false,
        };
        let fmt = if let Some(f) = self.formats.get(&key) {
            f.clone()
        } else {
            let family = match font {
                FontKind::Ui => self.ui_family.as_str(),
                FontKind::Display => self.display_family.as_str(),
                FontKind::Icon => "Segoe MDL2 Assets",
            };
            let fam = wide(family);
            let Ok(fmt) = (unsafe {
                self.dwrite.CreateTextFormat(
                    PCWSTR(fam.as_ptr()),
                    None,
                    DWRITE_FONT_WEIGHT(weight as i32),
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size.max(1.0),
                    w!(""),
                )
            }) else {
                return 0.0;
            };
            unsafe {
                let _ = fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
            }
            self.formats.insert(key, fmt.clone());
            fmt
        };
        let mut width = 0.0f32;
        let mut height = 0.0f32;
        unsafe {
            if let Ok(layout) = self.dwrite.CreateTextLayout(&s.encode_utf16().collect::<Vec<_>>(), &fmt, 10000.0, 100.0) {
                let mut m = windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_METRICS::default();
                if layout.GetMetrics(&mut m).is_ok() {
                    width = m.widthIncludingTrailingWhitespace;
                    height = m.height;
                }
            }
        }
        let _ = height;
        width
    }
}

fn pick_family(dwrite: &IDWriteFactory, candidates: &[&str]) -> String {
    for name in candidates {
        let w = wide(name);
        let ok = unsafe {
            dwrite
                .CreateTextFormat(
                    PCWSTR(w.as_ptr()),
                    None,
                    DWRITE_FONT_WEIGHT(400),
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    14.0,
                    w!(""),
                )
                .is_ok()
        };
        if ok {
            return (*name).to_string();
        }
    }
    "Segoe UI".into()
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

// Types imported above from Direct2D/Common and windows-numerics.
