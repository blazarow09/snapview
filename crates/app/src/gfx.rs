//! Small drawing vocabulary over Direct2D, in DIPs. The same calls run on the software target
//! that paints the first frames and on the graphics card.

use crate::theme::Theme;
use crate::ui::tokens;
use pixels::Pixels;
use std::borrow::Cow;
use std::cell::RefCell;
use std::sync::atomic::{AtomicU64, Ordering};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::core::{Result, w};
use windows_numerics::{Matrix3x2, Vector2};

/// Moves COM objects that are documented as free-threaded between threads.
pub struct Sendable<T>(pub T);
unsafe impl<T> Send for Sendable<T> {}
unsafe impl<T> Sync for Sendable<T> {}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn right(&self) -> f32 {
        self.x + self.w
    }

    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }

    pub fn inset(&self, dx: f32, dy: f32) -> Self {
        Self::new(
            self.x + dx,
            self.y + dy,
            self.w - 2.0 * dx,
            self.h - 2.0 * dy,
        )
    }

    /// On whole DIPs, where lines and text are sharpest.
    pub fn rounded(&self) -> Self {
        Self::new(
            self.x.round(),
            self.y.round(),
            self.w.round(),
            self.h.round(),
        )
    }

    pub fn d2d(&self) -> D2D_RECT_F {
        D2D_RECT_F {
            left: self.x,
            top: self.y,
            right: self.right(),
            bottom: self.bottom(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Color(pub u32, pub f32);

impl Color {
    pub const fn rgb(rgb: u32) -> Self {
        Self(rgb, 1.0)
    }

    pub fn faded(self, by: f32) -> Self {
        Self(self.0, self.1 * by)
    }

    /// `by` is what is left of the light, 0 to 1.
    pub fn darker(self, by: f32) -> Self {
        let [b, g, r] = self.bgr().map(|c| (c as f32 * by).round() as u8);
        Self(u32::from_be_bytes([0, r, g, b]), self.1)
    }

    pub fn bgr(self) -> [u8; 3] {
        let [b, g, r, _] = self.0.to_le_bytes();
        [b, g, r]
    }

    pub fn d2d(self) -> D2D1_COLOR_F {
        let [b, g, r] = self.bgr().map(|c| c as f32 / 255.0);
        D2D1_COLOR_F { r, g, b, a: self.1 }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Text {
    Body,
    Caption,
    /// A caption whose digits are all as wide as each other, for values that change in place.
    Number,
    /// Headings inside panels and what a button is for.
    Strong,
    Title,
    Wrapped,
    Icon,
    SmallIcon,
    LargeIcon,
}

#[derive(Clone, Copy)]
pub enum Align {
    Left,
    Center,
    Right,
}

pub struct Fonts {
    factory: IDWriteFactory,
    formats: Vec<IDWriteTextFormat>,
    even_digits: IDWriteTypography,
}

impl Fonts {
    pub fn new() -> Result<Self> {
        unsafe {
            let factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let text = w!("Segoe UI Variable Text");
            let icons = w!("Segoe Fluent Icons");
            let regular = DWRITE_FONT_WEIGHT_NORMAL;
            let bold = DWRITE_FONT_WEIGHT_SEMI_BOLD;
            // In the order of `Text`.
            let formats = [
                (text, tokens::BODY, regular),
                (text, tokens::CAPTION, regular),
                (text, tokens::CAPTION, regular),
                (text, tokens::BODY, bold),
                (w!("Segoe UI Variable Display"), tokens::TITLE, bold),
                (text, tokens::BODY, regular),
                (icons, tokens::ICON, regular),
                (icons, tokens::SMALL_ICON, regular),
                (icons, tokens::LARGE_ICON, regular),
            ]
            .map(|(family, size, weight)| {
                factory.CreateTextFormat(
                    family,
                    None,
                    weight,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size,
                    w!(""),
                )
            })
            .into_iter()
            .collect::<Result<Vec<_>>>()?;
            for (i, format) in formats.iter().enumerate() {
                if i == Text::Wrapped as usize {
                    format.SetWordWrapping(DWRITE_WORD_WRAPPING_EMERGENCY_BREAK)?;
                    continue;
                }
                format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                let ellipsis = factory.CreateEllipsisTrimmingSign(format)?;
                let trimming = DWRITE_TRIMMING {
                    granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                    ..Default::default()
                };
                format.SetTrimming(&trimming, &ellipsis)?;
            }
            let even_digits = factory.CreateTypography()?;
            even_digits.AddFontFeature(DWRITE_FONT_FEATURE {
                nameTag: DWRITE_FONT_FEATURE_TAG_TABULAR_FIGURES,
                parameter: 1,
            })?;
            Ok(Self {
                factory,
                formats,
                even_digits,
            })
        }
    }

    fn format(&self, text: Text) -> &IDWriteTextFormat {
        &self.formats[text as usize]
    }

    /// Width and height of `string` when wrapped (or not, depending on the style) at `max_width`.
    pub fn measure(&self, string: &str, text: Text, max_width: f32) -> (f32, f32) {
        let wide: Vec<u16> = string.encode_utf16().collect();
        let mut metrics = DWRITE_TEXT_METRICS::default();
        unsafe {
            let measured = self
                .factory
                .CreateTextLayout(&wide, self.format(text), max_width, 10_000.0)
                .and_then(|layout| layout.GetMetrics(&mut metrics));
            if measured.is_err() {
                return (0.0, 0.0);
            }
        }
        (metrics.width.ceil(), metrics.height.ceil())
    }

    /// Leaves out the middle of a name that is too long. Its end tells screenshots and numbered
    /// pictures apart, and has the file type.
    pub fn shorten<'a>(&self, name: &'a str, text: Text, width: f32) -> Cow<'a, str> {
        shorten(name, |s| self.measure(s, text, 10_000.0).0 <= width)
    }
}

fn shorten(name: &str, fits: impl Fn(&str) -> bool) -> Cow<'_, str> {
    if fits(name) {
        return name.into();
    }
    let letters: Vec<char> = name.chars().collect();
    let keep = |count: usize| -> String {
        let (start, end) = (count.div_ceil(2), count / 2);
        let (start, end) = (&letters[..start], &letters[letters.len() - end..]);
        let start: String = start.iter().collect();
        let end: String = end.iter().collect();
        format!("{}\u{2026}{}", start.trim_end(), end.trim_start())
    };
    let counts: Vec<usize> = (0..letters.len()).collect();
    let most = counts.partition_point(|&count| fits(&keep(count)));
    keep(most.saturating_sub(1)).into()
}

/// Pixels that are copied to whatever is painted on when they are first drawn.
pub struct Image {
    pixels: Pixels,
    /// The copy and the paint target it is for.
    bitmap: RefCell<Option<(u64, ID2D1Bitmap1)>>,
}

/// Counts paint targets; bitmaps only work on the one they were made for.
static TARGET: AtomicU64 = AtomicU64::new(0);

/// To be called when painting moves to another device.
pub fn target_changed() {
    TARGET.fetch_add(1, Ordering::Relaxed);
}

impl Image {
    pub fn new(pixels: Pixels) -> Self {
        Self {
            pixels,
            bitmap: RefCell::new(None),
        }
    }

    fn with_bitmap(&self, p: &Painter, draw: impl FnOnce(&ID2D1Bitmap1)) {
        let target = TARGET.load(Ordering::Relaxed);
        let mut slot = self.bitmap.borrow_mut();
        if slot
            .as_ref()
            .is_none_or(|(made_for, _)| *made_for != target)
        {
            *slot = p
                .create_bitmap(&self.pixels)
                .ok()
                .map(|bitmap| (target, bitmap));
        }
        if let Some((_, bitmap)) = &*slot {
            draw(bitmap);
        }
    }
}

pub struct Painter<'a> {
    pub ctx: &'a ID2D1DeviceContext,
    pub brush: &'a ID2D1SolidColorBrush,
    pub fonts: &'a Fonts,
    pub theme: &'a Theme,
}

impl Painter<'_> {
    pub fn fill(&self, rect: Rect, color: Color) {
        unsafe {
            self.brush.SetColor(&color.d2d());
            self.ctx.FillRectangle(&rect.d2d(), self.brush);
        }
    }

    pub fn fill_round(&self, rect: Rect, radius: f32, color: Color) {
        let shape = D2D1_ROUNDED_RECT {
            rect: rect.d2d(),
            radiusX: radius,
            radiusY: radius,
        };
        unsafe {
            self.brush.SetColor(&color.d2d());
            self.ctx.FillRoundedRectangle(&shape, self.brush);
        }
    }

    pub fn outline(&self, rect: Rect, radius: f32, width: f32, color: Color) {
        let rect = rect.inset(width / 2.0, width / 2.0);
        let shape = D2D1_ROUNDED_RECT {
            rect: rect.d2d(),
            radiusX: radius,
            radiusY: radius,
        };
        unsafe {
            self.brush.SetColor(&color.d2d());
            self.ctx
                .DrawRoundedRectangle(&shape, self.brush, width, None);
        }
    }

    pub fn circle(&self, (x, y): (f32, f32), radius: f32, color: Color) {
        self.fill_round(
            Rect::new(x - radius, y - radius, 2.0 * radius, 2.0 * radius),
            radius,
            color,
        );
    }

    /// A line through `points` with round ends and corners.
    pub fn line(&self, points: impl IntoIterator<Item = (f32, f32)>, width: f32, color: Color) {
        let draw = || -> Result<()> {
            unsafe {
                let factory = self.ctx.GetFactory()?;
                let path = factory.CreatePathGeometry()?;
                let sink = path.Open()?;
                let mut points = points.into_iter().map(|(x, y)| Vector2 { x, y });
                let Some(first) = points.next() else {
                    return Ok(());
                };
                sink.BeginFigure(first, D2D1_FIGURE_BEGIN_HOLLOW);
                // A single point still needs a line for its round ends to show.
                sink.AddLine(first);
                points.for_each(|p| sink.AddLine(p));
                sink.EndFigure(D2D1_FIGURE_END_OPEN);
                sink.Close()?;
                let round = D2D1_STROKE_STYLE_PROPERTIES {
                    startCap: D2D1_CAP_STYLE_ROUND,
                    endCap: D2D1_CAP_STYLE_ROUND,
                    dashCap: D2D1_CAP_STYLE_ROUND,
                    lineJoin: D2D1_LINE_JOIN_ROUND,
                    ..Default::default()
                };
                let style = factory.CreateStrokeStyle(&round, None)?;
                self.brush.SetColor(&color.d2d());
                self.ctx.DrawGeometry(&path, self.brush, width, &style);
                Ok(())
            }
        };
        // Only runs out of memory, and then the frame fails as a whole.
        let _ = draw();
    }

    /// Fills `area` except for `holes`, which must not overlap and get round corners.
    pub fn fill_around(
        &self,
        area: Rect,
        holes: impl IntoIterator<Item = Rect>,
        radius: f32,
        color: Color,
    ) {
        let draw = || -> Result<()> {
            unsafe {
                let path = self.ctx.GetFactory()?.CreatePathGeometry()?;
                let sink = path.Open()?;
                sink.SetFillMode(D2D1_FILL_MODE_ALTERNATE);
                let point = |x: f32, y: f32| Vector2 { x, y };
                sink.BeginFigure(point(area.x, area.y), D2D1_FIGURE_BEGIN_FILLED);
                sink.AddLine(point(area.right(), area.y));
                sink.AddLine(point(area.right(), area.bottom()));
                sink.AddLine(point(area.x, area.bottom()));
                sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                for hole in holes {
                    let c = radius.min(0.2 * hole.w.min(hole.h));
                    let turn = |x: f32, y: f32| D2D1_ARC_SEGMENT {
                        point: point(x, y),
                        size: D2D_SIZE_F {
                            width: c,
                            height: c,
                        },
                        rotationAngle: 0.0,
                        sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                        arcSize: D2D1_ARC_SIZE_SMALL,
                    };
                    let (left, top, right, bottom) = (hole.x, hole.y, hole.right(), hole.bottom());
                    sink.BeginFigure(point(left + c, top), D2D1_FIGURE_BEGIN_FILLED);
                    sink.AddLine(point(right - c, top));
                    sink.AddArc(&turn(right, top + c));
                    sink.AddLine(point(right, bottom - c));
                    sink.AddArc(&turn(right - c, bottom));
                    sink.AddLine(point(left + c, bottom));
                    sink.AddArc(&turn(left, bottom - c));
                    sink.AddLine(point(left, top + c));
                    sink.AddArc(&turn(left + c, top));
                    sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                }
                sink.Close()?;
                self.brush.SetColor(&color.d2d());
                self.ctx.FillGeometry(&path, self.brush, None);
                Ok(())
            }
        };
        let _ = draw();
    }

    /// Draws see-through and scaled around `origin`.
    pub fn faded(&self, opacity: f32, scale: f32, origin: (f32, f32), draw: impl FnOnce()) {
        if opacity >= 1.0 && scale == 1.0 {
            return draw();
        }
        let everything = D2D_RECT_F {
            left: -1e6,
            top: -1e6,
            right: 1e6,
            bottom: 1e6,
        };
        unsafe {
            let (x, y) = origin;
            self.ctx.SetTransform(&Matrix3x2 {
                m11: scale,
                m12: 0.0,
                m21: 0.0,
                m22: scale,
                m31: x - scale * x,
                m32: y - scale * y,
            });
            let layer = D2D1_LAYER_PARAMETERS1 {
                contentBounds: everything,
                maskTransform: Matrix3x2::identity(),
                opacity,
                ..Default::default()
            };
            self.ctx.PushLayer(&layer, None);
            draw();
            self.ctx.PopLayer();
            self.ctx.SetTransform(&Matrix3x2::identity());
        }
    }

    /// Draws with left and right swapped within `rect`.
    pub fn mirrored(&self, rect: Rect, draw: impl FnOnce()) {
        let swap = Matrix3x2 {
            m11: -1.0,
            m12: 0.0,
            m21: 0.0,
            m22: 1.0,
            m31: 2.0 * rect.x + rect.w,
            m32: 0.0,
        };
        unsafe { self.ctx.SetTransform(&swap) };
        draw();
        unsafe { self.ctx.SetTransform(&Matrix3x2::identity()) };
    }

    /// A floating surface: fill plus a one pixel outline.
    pub fn card(&self, rect: Rect, radius: f32) {
        self.fill_round(rect.inset(-1.0, -1.0), radius + 1.0, self.theme.outline);
        self.fill_round(rect, radius, self.theme.flyout);
    }

    /// Over the hovered picture of a filmstrip or tile.
    pub fn highlight_picture(&self, rect: Rect, highlight: Color) {
        if self.theme.contrast {
            self.outline(rect, 0.0, 2.0, self.theme.accent);
        } else {
            self.fill(rect, highlight);
        }
    }

    pub fn text(&self, string: &str, rect: Rect, text: Text, align: Align, color: Color) {
        /// Centred lines sit below the middle by this much, going by their capitals.
        const SINK: f32 = 1.0;
        if rect.w <= 0.0 {
            return;
        }
        let rect = match text {
            Text::Body | Text::Caption | Text::Number | Text::Strong | Text::Title => Rect {
                y: rect.y - SINK,
                ..rect
            },
            _ => rect,
        };
        let wide: Vec<u16> = string.encode_utf16().collect();
        let format = self.fonts.format(text);
        unsafe {
            self.brush.SetColor(&color.d2d());
            let _ = format.SetTextAlignment(match align {
                Align::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
                Align::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
                Align::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
            });
            let options = D2D1_DRAW_TEXT_OPTIONS_CLIP | D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT;
            if text != Text::Number {
                let mode = DWRITE_MEASURING_MODE_NATURAL;
                self.ctx
                    .DrawText(&wide, format, &rect.d2d(), self.brush, options, mode);
                return;
            }
            let range = DWRITE_TEXT_RANGE {
                startPosition: 0,
                length: wide.len() as u32,
            };
            let layout = self
                .fonts
                .factory
                .CreateTextLayout(&wide, format, rect.w, rect.h)
                .and_then(|l| l.SetTypography(&self.fonts.even_digits, range).map(|()| l));
            if let Ok(layout) = layout {
                let origin = Vector2 {
                    x: rect.x,
                    y: rect.y,
                };
                self.ctx
                    .DrawTextLayout(origin, &layout, self.brush, options);
            }
        }
    }

    pub fn icon(&self, glyph: char, rect: Rect, size: Text, color: Color) {
        let mut buffer = [0; 4];
        self.text(
            glyph.encode_utf8(&mut buffer),
            rect,
            size,
            Align::Center,
            color,
        );
    }

    pub fn clipped(&self, rect: Rect, draw: impl FnOnce()) {
        unsafe {
            self.ctx
                .PushAxisAlignedClip(&rect.d2d(), D2D1_ANTIALIAS_MODE_ALIASED);
            draw();
            self.ctx.PopAxisAlignedClip();
        }
    }

    fn bitmap_cover(&self, bitmap: &ID2D1Bitmap1, rect: Rect, opacity: f32) {
        unsafe {
            let size = bitmap.GetSize();
            let scale = (rect.w / size.width).max(rect.h / size.height);
            let (w, h) = (rect.w / scale, rect.h / scale);
            let source = Rect::new((size.width - w) / 2.0, (size.height - h) / 2.0, w, h).d2d();
            self.ctx.DrawBitmap(
                bitmap,
                Some(&rect.d2d()),
                opacity,
                D2D1_INTERPOLATION_MODE_LINEAR,
                Some(&source),
                None,
            );
        }
    }

    /// Stretches the whole image over `rect`.
    pub fn image(&self, image: &Image, rect: Rect) {
        image.with_bitmap(self, |bitmap| unsafe {
            let smooth = D2D1_INTERPOLATION_MODE_LINEAR;
            self.ctx
                .DrawBitmap(bitmap, Some(&rect.d2d()), 1.0, smooth, None, None);
        });
    }

    /// Fills `rect` with the middle of the image, cropping what does not fit its shape.
    pub fn image_cover(&self, image: &Image, rect: Rect) {
        image.with_bitmap(self, |bitmap| self.bitmap_cover(bitmap, rect, 1.0));
    }

    fn create_bitmap(&self, pixels: &Pixels) -> Result<ID2D1Bitmap1> {
        let size = D2D_SIZE_U {
            width: pixels.width,
            height: pixels.height,
        };
        let properties = bitmap_properties(D2D1_BITMAP_OPTIONS_NONE);
        let data = pixels.data.as_ptr().cast();
        unsafe {
            self.ctx
                .CreateBitmap(size, Some(data), pixels.width * 4, &properties)
        }
    }
}

pub fn bitmap_properties(options: D2D1_BITMAP_OPTIONS) -> D2D1_BITMAP_PROPERTIES1 {
    D2D1_BITMAP_PROPERTIES1 {
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        },
        dpiX: 96.0,
        dpiY: 96.0,
        bitmapOptions: options,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::shorten;

    #[test]
    fn long_names_lose_their_middle() {
        let within = |count: usize| move |s: &str| s.chars().count() <= count;
        let name = "Screenshot 2026-12-24 063012.png";
        assert_eq!(shorten(name, within(40)), name);
        assert_eq!(shorten(name, within(21)), "Screenshot\u{2026}063012.png");
        assert_eq!(shorten(name, within(1)), "\u{2026}");
        assert_eq!(
            shorten("Снимка на езеро.jpg", within(9)),
            "Сним\u{2026}.jpg"
        );
    }
}
