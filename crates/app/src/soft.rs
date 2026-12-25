//! Painting without the graphics card. A Direct3D device takes a few hundred milliseconds to
//! create, so the window starts out here and moves to `gpu` when that is ready.

use crate::gfx::{Color, Fonts, Painter, Rect, Sendable, Text};
use crate::orient::Orient;
use crate::picture::Picture;
use crate::resample::{self, Area, Canvas};
use crate::theme::Theme;
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::*;
use windows::core::{Interface, Result};

/// Software Direct2D for everything except the image. Takes about 30 ms to create, so that
/// happens on its own thread while the image is being decoded.
pub struct Kit {
    target: ID2D1DCRenderTarget,
    ctx: ID2D1DeviceContext,
    brush: ID2D1SolidColorBrush,
}

pub fn create_kit() -> Result<Sendable<(Kit, Fonts)>> {
    unsafe {
        let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_MULTI_THREADED, None)?;
        let target = factory.CreateDCRenderTarget(&D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_IGNORE,
            },
            ..Default::default()
        })?;
        let ctx: ID2D1DeviceContext = target.cast()?;
        let brush = ctx.CreateSolidColorBrush(&Color::rgb(0).d2d(), None)?;
        let kit = Kit { target, ctx, brush };
        let fonts = Fonts::new()?;
        kit.warm_up(&fonts)?;
        Ok(Sendable((kit, fonts)))
    }
}

impl Kit {
    /// Draws text once so that font loading does not hold up the first real frame.
    fn warm_up(&self, fonts: &Fonts) -> Result<()> {
        let mut surface = Surface::default();
        surface.resize(400, 40)?;
        self.draw(&surface, 96.0, fonts, &Theme::system(), |p| {
            let rect = Rect::new(0.0, 0.0, 400.0, 40.0);
            p.text(
                "SnapView 0123456789.jpg",
                rect,
                Text::Body,
                crate::gfx::Align::Left,
                p.theme.text,
            );
            p.text(
                "0123456789 x KB",
                rect,
                Text::Caption,
                crate::gfx::Align::Left,
                p.theme.text,
            );
            p.text(
                "0123456789%",
                rect,
                Text::Number,
                crate::gfx::Align::Left,
                p.theme.text,
            );
            p.icon('\u{e70f}', rect, Text::Icon, p.theme.text);
            p.icon('\u{e8bb}', rect, Text::SmallIcon, p.theme.text);
        })
    }

    pub fn draw(
        &self,
        surface: &Surface,
        dpi: f32,
        fonts: &Fonts,
        theme: &Theme,
        draw: impl FnOnce(&Painter),
    ) -> Result<()> {
        let whole = RECT {
            left: 0,
            top: 0,
            right: surface.width,
            bottom: surface.height,
        };
        unsafe {
            self.target.BindDC(surface.dc, &whole)?;
            self.ctx.SetDpi(dpi, dpi);
            self.ctx
                .SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            self.ctx.BeginDraw();
            draw(&Painter {
                ctx: &self.ctx,
                brush: &self.brush,
                fonts,
                theme,
            });
            self.ctx.EndDraw(None, None)
        }
    }
}

/// The window's pixels in main memory.
#[derive(Default)]
pub struct Surface {
    dc: HDC,
    bitmap: HBITMAP,
    bits: *mut u8,
    pub width: i32,
    pub height: i32,
}

impl Surface {
    pub fn resize(&mut self, width: i32, height: i32) -> Result<()> {
        if (width, height) == (self.width, self.height) {
            return Ok(());
        }
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        self.free();
        let mut bits = std::ptr::null_mut();
        unsafe {
            self.bitmap = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0)?;
            self.dc = CreateCompatibleDC(None);
            SelectObject(self.dc, self.bitmap.into());
        }
        (self.bits, self.width, self.height) = (bits.cast(), width, height);
        Ok(())
    }

    fn pixels(&mut self) -> Canvas<'_> {
        let width = self.width as usize;
        let data: &mut [u8] = if self.bits.is_null() {
            &mut []
        } else {
            // GDI is done with the section: everything queued so far was flushed below.
            unsafe { std::slice::from_raw_parts_mut(self.bits, width * self.height as usize * 4) }
        };
        Canvas { width, data }
    }

    pub fn clear(&mut self, color: Color) {
        unsafe {
            let _ = GdiFlush();
        }
        let [b, g, r] = color.bgr();
        let canvas = self.pixels();
        let stride = canvas.width * 4;
        crate::parallel::rows(canvas.data, stride, |_, band| {
            band.as_chunks_mut::<4>()
                .0
                .iter_mut()
                .for_each(|px| px.copy_from_slice(&[b, g, r, 255]));
        });
    }

    pub fn draw_picture(
        &mut self,
        picture: &Picture,
        orient: Orient,
        target: Area,
        clip: Area,
        theme: &Theme,
    ) {
        let checker = theme.checker.map(Color::bgr);
        resample::draw(&mut self.pixels(), picture, orient, target, clip, checker);
    }

    pub fn show(&self, window: HDC) {
        unsafe {
            let _ = BitBlt(
                window,
                0,
                0,
                self.width,
                self.height,
                Some(self.dc),
                0,
                0,
                SRCCOPY,
            );
        }
    }

    fn free(&mut self) {
        unsafe {
            if !self.dc.is_invalid() {
                let _ = DeleteDC(self.dc);
                let _ = DeleteObject(self.bitmap.into());
            }
        }
        *self = Self {
            dc: HDC::default(),
            bitmap: HBITMAP::default(),
            bits: std::ptr::null_mut(),
            width: 0,
            height: 0,
        };
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            if !self.dc.is_invalid() {
                let _ = DeleteDC(self.dc);
                let _ = DeleteObject(self.bitmap.into());
            }
        }
    }
}
