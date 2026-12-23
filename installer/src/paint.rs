//! Drawing helpers. Positions are in 96 DPI pixels and scaled here, so the window stays
//! sharp at any display scale. Shapes use GDI+ for smooth edges, text uses GDI.

use std::ptr::null_mut;

use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Gdi::{
    CLEARTYPE_QUALITY, CreateFontW, DEFAULT_CHARSET, DT_CALCRECT, DT_CENTER, DT_NOPREFIX,
    DT_PATH_ELLIPSIS, DT_SINGLELINE, DT_VCENTER, DT_WORDBREAK, DeleteObject, DrawTextW, HDC,
    SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
};
use windows_sys::Win32::Graphics::GdiPlus::*;

use crate::setup::to_wide;

/// Colors are 0xRRGGBB and match the browser's dark theme.
pub const PANEL: u32 = 0x0f1722;
pub const SURFACE: u32 = 0x1a2431;
pub const RAISED: u32 = 0x243142;
pub const RAISED_HOVER: u32 = 0x2f3f53;
pub const OUTLINE: u32 = 0x4a6078;
pub const TEXT: u32 = 0xe9f0f7;
pub const MUTED: u32 = 0x9aacbf;
pub const ACCENT: u32 = 0x33b5e5;
pub const ACCENT_HOVER: u32 = 0x5cc7ef;
pub const ON_ACCENT: u32 = 0x0b1620;

#[derive(Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

pub const fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect { x, y, w, h }
}

impl Rect {
    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }

    fn grow(&self, by: f32) -> Rect {
        rect(self.x - by, self.y - by, self.w + 2.0 * by, self.h + 2.0 * by)
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Align {
    /// One line in the vertical middle.
    Line,
    /// One line that shortens a long path in the middle.
    Path,
    Center,
    /// Wraps, from the top.
    Wrap,
}

pub struct Painter {
    hdc: HDC,
    graphics: *mut GpGraphics,
    scale: f32,
}

pub fn start_gdiplus() {
    let input = GdiplusStartupInput { GdiplusVersion: 1, ..Default::default() };
    let mut token = 0;
    unsafe { GdiplusStartup(&mut token, &input, null_mut()) };
}

const fn argb(color: u32) -> u32 {
    0xff00_0000 | color
}

impl Painter {
    pub fn new(hdc: HDC, scale: f32) -> Self {
        let mut graphics = null_mut();
        unsafe {
            GdipCreateFromHDC(hdc, &mut graphics);
            GdipSetSmoothingMode(graphics, SmoothingModeAntiAlias);
            GdipSetPixelOffsetMode(graphics, PixelOffsetModeHalf);
            GdipScaleWorldTransform(graphics, scale, scale, MatrixOrderPrepend);
            SetBkMode(hdc, TRANSPARENT as i32);
        }
        Self { hdc, graphics, scale }
    }

    pub fn fill(&self, r: Rect, radius: f32, color: u32) {
        self.with_path(r, radius, |path| unsafe {
            let mut brush = null_mut();
            GdipCreateSolidFill(argb(color), &mut brush);
            GdipFillPath(self.graphics, brush.cast(), path);
            GdipDeleteBrush(brush.cast());
        });
    }

    pub fn stroke(&self, r: Rect, radius: f32, width: f32, color: u32) {
        self.with_path(r.grow(-width / 2.0), radius - width / 2.0, |path| unsafe {
            let pen = self.pen(width, color);
            GdipDrawPath(self.graphics, pen, path);
            GdipDeletePen(pen);
        });
    }

    /// The ring that shows which control the keyboard is on.
    pub fn focus_ring(&self, r: Rect, radius: f32) {
        self.stroke(r.grow(4.0), radius + 4.0, 2.0, TEXT);
    }

    pub fn lines(&self, points: &[(f32, f32)], width: f32, color: u32) {
        let points = to_points(points);
        unsafe {
            let pen = self.pen(width, color);
            GdipDrawLines(self.graphics, pen, points.as_ptr(), points.len() as i32);
            GdipDeletePen(pen);
        }
    }

    /// The Zivar mark, the same shapes as `assets/logo.svg`. `lit` from 0 to 1 draws the Z
    /// from start to end while the globe behind it gains its color.
    pub fn mark(&self, area: Rect, lit: f32) {
        let size = area.w / 32.0;
        let at = |x: f32, y: f32| (area.x + x * size, area.y + y * size);
        let globe = rect(area.x + size, area.y + size, 30.0 * size, 30.0 * size);
        self.fill(globe, 15.0 * size, RAISED);
        self.with_path(globe, 15.0 * size, |path| unsafe {
            let alpha = ((lit * 255.0) as u32) << 24;
            let ends = to_points(&[at(1.0, 1.0), at(31.0, 31.0)]);
            let mut light = null_mut();
            GdipCreateLineBrush(
                &ends[0], &ends[1], alpha | 0x45c4f2, alpha | 0x0878ab, WrapModeTileFlipXY, &mut light,
            );
            GdipFillPath(self.graphics, light.cast(), path);
            GdipDeleteBrush(light.cast());

            let (x, y) = at(9.4, 1.8);
            let mut meridian = null_mut();
            GdipCreatePen1(0x61ff_ffff, 1.5 * size, UnitWorld, &mut meridian);
            GdipDrawEllipse(self.graphics, meridian, x, y, 13.2 * size, 28.4 * size);
            GdipDeletePen(meridian);
        });

        let mut letter = curve((5.2, 10.6), (16.0, 7.4), (26.3, 10.6));
        letter.extend(curve((5.7, 21.4), (16.0, 24.6), (26.8, 21.4)));
        let letter: Vec<_> = letter.into_iter().map(|(x, y)| at(x, y)).collect();
        self.lines(&letter, 3.6 * size, OUTLINE);
        let drawn = start_of(&letter, lit);
        if drawn.len() > 1 {
            self.lines(&drawn, 3.6 * size, 0xffffff);
        }
    }

    /// Draws text and returns its height.
    pub fn text(&self, text: &str, r: Rect, size: f32, weight: i32, color: u32, align: Align) -> f32 {
        let flags = DT_NOPREFIX
            | match align {
                Align::Line => DT_SINGLELINE | DT_VCENTER,
                Align::Path => DT_SINGLELINE | DT_VCENTER | DT_PATH_ELLIPSIS,
                Align::Center => DT_SINGLELINE | DT_VCENTER | DT_CENTER,
                Align::Wrap => DT_WORDBREAK,
            };
        let mut area = RECT {
            left: self.px(r.x),
            top: self.px(r.y),
            right: self.px(r.x + r.w),
            bottom: self.px(r.y + r.h),
        };
        self.with_font(size, weight, |hdc| unsafe {
            SetTextColor(hdc, (color >> 16) | (color & 0xff00) | ((color & 0xff) << 16));
            DrawTextW(hdc, to_wide(text).as_ptr(), -1, &mut area, flags) as f32 / self.scale
        })
    }

    pub fn text_width(&self, text: &str, size: f32, weight: i32) -> f32 {
        let mut area = RECT::default();
        self.with_font(size, weight, |hdc| unsafe {
            DrawTextW(hdc, to_wide(text).as_ptr(), -1, &mut area, DT_CALCRECT | DT_SINGLELINE | DT_NOPREFIX);
        });
        area.right as f32 / self.scale
    }

    fn px(&self, value: f32) -> i32 {
        (value * self.scale).round() as i32
    }

    fn pen(&self, width: f32, color: u32) -> *mut GpPen {
        let mut pen = null_mut();
        unsafe {
            GdipCreatePen1(argb(color), width, UnitWorld, &mut pen);
            GdipSetPenLineCap197819(pen, LineCapRound, LineCapRound, DashCapRound);
            GdipSetPenLineJoin(pen, LineJoinRound);
        }
        pen
    }

    fn with_font<T>(&self, size: f32, weight: i32, draw: impl FnOnce(HDC) -> T) -> T {
        unsafe {
            GdipFlush(self.graphics, FlushIntentionSync);
            let font = CreateFontW(
                -self.px(size), 0, 0, 0, weight, 0, 0, 0,
                DEFAULT_CHARSET as u32, 0, 0, CLEARTYPE_QUALITY as u32, 0,
                to_wide("Segoe UI").as_ptr(),
            );
            let old = SelectObject(self.hdc, font);
            let result = draw(self.hdc);
            SelectObject(self.hdc, old);
            DeleteObject(font);
            result
        }
    }

    fn with_path(&self, r: Rect, radius: f32, draw: impl FnOnce(*mut GpPath)) {
        let mut path = null_mut();
        let d = (radius * 2.0).max(0.01);
        unsafe {
            GdipCreatePath(FillModeAlternate, &mut path);
            GdipAddPathArc(path, r.x, r.y, d, d, 180.0, 90.0);
            GdipAddPathArc(path, r.x + r.w - d, r.y, d, d, 270.0, 90.0);
            GdipAddPathArc(path, r.x + r.w - d, r.y + r.h - d, d, d, 0.0, 90.0);
            GdipAddPathArc(path, r.x, r.y + r.h - d, d, d, 90.0, 90.0);
            GdipClosePathFigure(path);
            draw(path);
            GdipDeletePath(path);
        }
    }
}

impl Drop for Painter {
    fn drop(&mut self) {
        unsafe { GdipDeleteGraphics(self.graphics) };
    }
}

fn to_points(points: &[(f32, f32)]) -> Vec<PointF> {
    points.iter().map(|&(x, y)| PointF { X: x, Y: y }).collect()
}

/// Points along a quadratic curve, the `Q` of an SVG path.
fn curve(from: (f32, f32), control: (f32, f32), to: (f32, f32)) -> Vec<(f32, f32)> {
    let mix = |a: f32, b: f32, c: f32, t: f32| (1.0 - t).powi(2) * a + 2.0 * (1.0 - t) * t * b + t * t * c;
    (0..=24)
        .map(|i| i as f32 / 24.0)
        .map(|t| (mix(from.0, control.0, to.0, t), mix(from.1, control.1, to.1, t)))
        .collect()
}

/// The first `share` of a line, measured by length.
fn start_of(points: &[(f32, f32)], share: f32) -> Vec<(f32, f32)> {
    let length = |a: (f32, f32), b: (f32, f32)| (b.0 - a.0).hypot(b.1 - a.1);
    let total: f32 = points.windows(2).map(|p| length(p[0], p[1])).sum();
    let mut left = total * share;
    let mut start = Vec::new();
    for pair in points.windows(2) {
        if left <= 0.0 {
            break;
        }
        let (a, b) = (pair[0], pair[1]);
        let part = (left / length(a, b)).min(1.0);
        if start.is_empty() {
            start.push(a);
        }
        start.push((a.0 + (b.0 - a.0) * part, a.1 + (b.1 - a.1) * part));
        left -= length(a, b);
    }
    start
}
