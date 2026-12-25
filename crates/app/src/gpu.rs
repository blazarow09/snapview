//! Painting with Direct2D on the graphics card.

use crate::gfx::{Color, Fonts, Painter, bitmap_properties};
use crate::orient::Orient;
use crate::picture::Picture;
use crate::resample::{Area, CHECKER_SIZE, CRISP_ZOOM};
use crate::theme::Theme;
use pixels::Pixels;
use windows::Win32::Foundation::{HMODULE, HWND};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::core::{Interface, Result};
use windows_numerics::Matrix3x2;

/// Largest texture every feature level 11 card accepts.
const MAX_TEXTURE: u32 = 16_384;
const TILE: u32 = 4096;
/// Extra pixels around a tile, so that filtering near its edge sees the real neighbours.
const TILE_BORDER: u32 = 8;

pub struct Device {
    d3d: ID3D11Device,
    d2d: ID2D1Device,
    /// Tells textures of a lost device from those of its replacement.
    pub id: u64,
}

// The device is created without D3D11_CREATE_DEVICE_SINGLETHREADED, which makes it and the
// Direct2D device on top of it free-threaded.
unsafe impl Send for Device {}
unsafe impl Sync for Device {}

/// A picture's levels in video memory.
pub struct Textures {
    pub device: u64,
    /// The picture's levels from this one on. The larger ones did not fit in video memory.
    first: usize,
    levels: Vec<Level>,
}

unsafe impl Send for Textures {}
unsafe impl Sync for Textures {}

struct Level {
    width: u32,
    height: u32,
    tiles: Vec<Tile>,
}

struct Tile {
    /// The part of the level this tile is responsible for.
    left: u32,
    top: u32,
    right: u32,
    bottom: u32,
    /// Where the bitmap's own top-left corner lies in the level.
    origin: (u32, u32),
    bitmap: ID2D1Bitmap1,
}

impl Device {
    /// Uses Windows' software rasteriser if asked to, or when there is no usable graphics card.
    pub fn create(id: u64, in_software: bool) -> Result<Self> {
        let hardware = if in_software {
            None
        } else {
            Self::create_d3d(D3D_DRIVER_TYPE_HARDWARE).ok()
        };
        let d3d = match hardware {
            Some(d3d) => d3d,
            None => Self::create_d3d(D3D_DRIVER_TYPE_WARP)?,
        };
        let d2d = unsafe { D2D1CreateDevice(&d3d.cast::<IDXGIDevice>()?, None)? };
        Ok(Self { d3d, d2d, id })
    }

    fn create_d3d(kind: D3D_DRIVER_TYPE) -> Result<ID3D11Device> {
        let mut device = None;
        unsafe {
            D3D11CreateDevice(
                None,
                kind,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                Some(&[D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0]),
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                None,
            )?;
        }
        device.ok_or_else(|| DXGI_ERROR_UNSUPPORTED.into())
    }

    /// Copies a picture to video memory. Meant for worker threads.
    pub fn upload(&self, picture: &Picture) -> Result<Textures> {
        let ctx = unsafe {
            self.d2d
                .CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?
        };
        let (first, levels) = what_fits(
            &picture.levels,
            |pixels| self.upload_level(&ctx, pixels),
            || self.is_lost(),
        )?;
        Ok(Textures {
            device: self.id,
            first,
            levels,
        })
    }

    /// Whether this is Windows' software rasteriser, which is a Microsoft "card" with this number.
    #[cfg(test)]
    pub fn is_in_software(&self) -> bool {
        let device: IDXGIDevice = self.d3d.cast().unwrap();
        let card = unsafe { device.GetAdapter().unwrap().GetDesc().unwrap() };
        (card.VendorId, card.DeviceId) == (0x1414, 0x8c)
    }

    fn is_lost(&self) -> bool {
        unsafe { self.d3d.GetDeviceRemovedReason() }.is_err()
    }

    fn upload_level(&self, ctx: &ID2D1DeviceContext, pixels: &Pixels) -> Result<Level> {
        let (width, height) = (pixels.width, pixels.height);
        let single = width <= MAX_TEXTURE && height <= MAX_TEXTURE;
        let step = if single { MAX_TEXTURE } else { TILE };
        let mut tiles = Vec::new();
        for top in (0..height).step_by(step as usize) {
            for left in (0..width).step_by(step as usize) {
                let (right, bottom) = ((left + step).min(width), (top + step).min(height));
                let origin = (
                    left.saturating_sub(TILE_BORDER),
                    top.saturating_sub(TILE_BORDER),
                );
                let size = (
                    (right + TILE_BORDER).min(width) - origin.0,
                    (bottom + TILE_BORDER).min(height) - origin.1,
                );
                let bitmap = self.upload_part(ctx, pixels, origin, size)?;
                tiles.push(Tile {
                    left,
                    top,
                    right,
                    bottom,
                    origin,
                    bitmap,
                });
            }
        }
        Ok(Level {
            width,
            height,
            tiles,
        })
    }

    fn upload_part(
        &self,
        ctx: &ID2D1DeviceContext,
        pixels: &Pixels,
        origin: (u32, u32),
        size: (u32, u32),
    ) -> Result<ID2D1Bitmap1> {
        let description = D3D11_TEXTURE2D_DESC {
            Width: size.0,
            Height: size.1,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_IMMUTABLE,
            BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
            ..Default::default()
        };
        let start = (origin.1 as usize * pixels.width as usize + origin.0 as usize) * 4;
        let data = D3D11_SUBRESOURCE_DATA {
            pSysMem: pixels.data[start..].as_ptr().cast(),
            SysMemPitch: pixels.width * 4,
            SysMemSlicePitch: 0,
        };
        unsafe {
            let mut texture = None;
            self.d3d
                .CreateTexture2D(&description, Some(&data), Some(&mut texture))?;
            let texture = texture.ok_or(DXGI_ERROR_UNSUPPORTED)?;
            ctx.CreateBitmapFromDxgiSurface(
                &texture.cast::<IDXGISurface>()?,
                Some(&bitmap_properties(D2D1_BITMAP_OPTIONS_NONE)),
            )
        }
    }
}

/// Leaves out the largest levels until the rest can be had. A picture that is a little soft is
/// better than none. Returns the first level that is there.
fn what_fits<L, T>(
    levels: &[L],
    upload: impl Fn(&L) -> Result<T>,
    is_lost: impl Fn() -> bool,
) -> Result<(usize, Vec<T>)> {
    let mut first = 0;
    loop {
        match levels[first..].iter().map(&upload).collect() {
            Ok(done) => return Ok((first, done)),
            Err(error) if is_lost() || first + 1 == levels.len() => return Err(error),
            Err(_) => first += 1,
        }
    }
}

/// The window's swap chain.
pub struct Screen {
    swap_chain: IDXGISwapChain1,
    ctx: ID2D1DeviceContext,
    brush: ID2D1SolidColorBrush,
    checker: Option<([Color; 2], ID2D1BitmapBrush1)>,
    size: (i32, i32),
    pub device: std::sync::Arc<Device>,
}

impl Screen {
    pub fn new(
        device: std::sync::Arc<Device>,
        window: HWND,
        width: i32,
        height: i32,
    ) -> Result<Self> {
        unsafe {
            let dxgi: IDXGIDevice1 = device.d3d.cast()?;
            dxgi.SetMaximumFrameLatency(1)?;
            let factory: IDXGIFactory2 = dxgi.GetAdapter()?.GetParent()?;
            let description = DXGI_SWAP_CHAIN_DESC1 {
                Width: width as u32,
                Height: height as u32,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                Scaling: DXGI_SCALING_NONE,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
                AlphaMode: DXGI_ALPHA_MODE_IGNORE,
                ..Default::default()
            };
            let swap_chain =
                factory.CreateSwapChainForHwnd(&device.d3d, window, &description, None, None)?;
            factory.MakeWindowAssociation(
                window,
                DXGI_MWA_NO_ALT_ENTER | DXGI_MWA_NO_WINDOW_CHANGES,
            )?;
            let ctx = device
                .d2d
                .CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            let brush = ctx.CreateSolidColorBrush(&Color::rgb(0).d2d(), None)?;
            let mut screen = Self {
                swap_chain,
                ctx,
                brush,
                checker: None,
                size: (width, height),
                device,
            };
            screen.bind_back_buffer()?;
            Ok(screen)
        }
    }

    fn bind_back_buffer(&mut self) -> Result<()> {
        let mut properties =
            bitmap_properties(D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW);
        properties.pixelFormat.alphaMode = D2D1_ALPHA_MODE_IGNORE;
        unsafe {
            let buffer: IDXGISurface = self.swap_chain.GetBuffer(0)?;
            let target = self
                .ctx
                .CreateBitmapFromDxgiSurface(&buffer, Some(&properties))?;
            self.ctx.SetTarget(&target);
        }
        Ok(())
    }

    pub fn resize(&mut self, width: i32, height: i32) -> Result<()> {
        if (width, height) == self.size {
            return Ok(());
        }
        unsafe {
            self.ctx.SetTarget(None);
            self.swap_chain.ResizeBuffers(
                0,
                width as u32,
                height as u32,
                DXGI_FORMAT_UNKNOWN,
                DXGI_SWAP_CHAIN_FLAG(0),
            )?;
        }
        self.size = (width, height);
        self.bind_back_buffer()
    }

    /// Draws one frame and waits for it to be handed to the compositor.
    pub fn frame(
        &mut self,
        dpi: f32,
        fonts: &Fonts,
        theme: &Theme,
        background: Color,
        picture: Option<Placed>,
        draw: impl FnOnce(&Painter),
    ) -> Result<()> {
        unsafe {
            self.ctx
                .SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            self.ctx.BeginDraw();
            self.ctx.Clear(Some(&background.d2d()));
            if let Some(placed) = picture {
                self.ctx.SetDpi(96.0, 96.0);
                self.draw_picture(&placed, theme)?;
            }
            self.ctx.SetDpi(dpi, dpi);
            draw(&Painter {
                ctx: &self.ctx,
                brush: &self.brush,
                fonts,
                theme,
            });
            self.ctx.EndDraw(None, None)?;
            self.swap_chain.Present(1, DXGI_PRESENT(0)).ok()
        }
    }

    unsafe fn draw_picture(&mut self, placed: &Placed, theme: &Theme) -> Result<()> {
        let Placed {
            picture,
            textures,
            orient,
            target,
            clip,
        } = *placed;
        unsafe {
            self.ctx.PushAxisAlignedClip(
                &rect(
                    clip.x as f32,
                    clip.y as f32,
                    clip.width as f32,
                    clip.height as f32,
                ),
                D2D1_ANTIALIAS_MODE_ALIASED,
            );
            if picture.has_alpha {
                let brush = self.checker_brush(theme)?;
                brush.SetTransform(&Matrix3x2::translation(target.x as f32, target.y as f32));
                let whole = rect(
                    target.x as f32,
                    target.y as f32,
                    target.width as f32,
                    target.height as f32,
                );
                self.ctx.FillRectangle(&whole, &brush);
            }

            let zoom = target.width as f64 / orient.size(picture.width, picture.height).0 as f64;
            let level = &textures.levels[picture.level_for(zoom).saturating_sub(textures.first)];
            let (screen_w, screen_h) = orient.size(target.width as u32, target.height as u32);
            let scale = (
                screen_w as f64 / level.width as f64,
                screen_h as f64 / level.height as f64,
            );
            let interpolation = if scale.0 == 1.0 || zoom >= CRISP_ZOOM {
                D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR
            } else {
                D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC
            };
            let m = orient.matrix().map(|row| row.map(f64::from));
            let middle = (
                target.x as f64 + target.width as f64 / 2.0,
                target.y as f64 + target.height as f64 / 2.0,
            );
            // Level pixel -> window pixel.
            let place = |x: f64, y: f64| {
                let (u, v) = (
                    (x - level.width as f64 / 2.0) * scale.0,
                    (y - level.height as f64 / 2.0) * scale.1,
                );
                (
                    m[0][0] * u + m[0][1] * v + middle.0,
                    m[1][0] * u + m[1][1] * v + middle.1,
                )
            };
            let whole = level.tiles.len() == 1;
            for tile in &level.tiles {
                let a = place(tile.left as f64, tile.top as f64);
                let b = place(tile.right as f64, tile.bottom as f64);
                let (left, right) = (a.0.min(b.0).round() as f32, a.0.max(b.0).round() as f32);
                let (top, bottom) = (a.1.min(b.1).round() as f32, a.1.max(b.1).round() as f32);
                let hidden = right <= clip.x as f32
                    || left >= (clip.x + clip.width) as f32
                    || bottom <= clip.y as f32
                    || top >= (clip.y + clip.height) as f32;
                if hidden {
                    continue;
                }
                let origin = place(tile.origin.0 as f64, tile.origin.1 as f64);
                let transform = Matrix3x2 {
                    m11: (m[0][0] * scale.0) as f32,
                    m12: (m[1][0] * scale.0) as f32,
                    m21: (m[0][1] * scale.1) as f32,
                    m22: (m[1][1] * scale.1) as f32,
                    m31: origin.0 as f32,
                    m32: origin.1 as f32,
                };
                if !whole {
                    let part = D2D_RECT_F {
                        left,
                        top,
                        right,
                        bottom,
                    };
                    self.ctx
                        .PushAxisAlignedClip(&part, D2D1_ANTIALIAS_MODE_ALIASED);
                }
                self.ctx.SetTransform(&transform);
                self.ctx
                    .DrawBitmap(&tile.bitmap, None, 1.0, interpolation, None, None);
                self.ctx.SetTransform(&Matrix3x2::identity());
                if !whole {
                    self.ctx.PopAxisAlignedClip();
                }
            }
            self.ctx.PopAxisAlignedClip();
        }
        Ok(())
    }

    unsafe fn checker_brush(&mut self, theme: &Theme) -> Result<ID2D1BitmapBrush1> {
        if let Some((colors, brush)) = &self.checker
            && *colors == theme.checker
        {
            return Ok(brush.clone());
        }
        let side = CHECKER_SIZE * 2;
        let data: Vec<u8> = (0..side * side)
            .flat_map(|i| {
                let odd = (i % side / CHECKER_SIZE + i / side / CHECKER_SIZE) % 2;
                let [b, g, r] = theme.checker[odd].bgr();
                [b, g, r, 255]
            })
            .collect();
        let extend = D2D1_BITMAP_BRUSH_PROPERTIES1 {
            extendModeX: D2D1_EXTEND_MODE_WRAP,
            extendModeY: D2D1_EXTEND_MODE_WRAP,
            interpolationMode: D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR,
        };
        let size = D2D_SIZE_U {
            width: side as u32,
            height: side as u32,
        };
        let brush = unsafe {
            let bitmap = self.ctx.CreateBitmap(
                size,
                Some(data.as_ptr().cast()),
                side as u32 * 4,
                &bitmap_properties(D2D1_BITMAP_OPTIONS_NONE),
            )?;
            self.ctx.CreateBitmapBrush(&bitmap, Some(&extend), None)?
        };
        self.checker = Some((theme.checker, brush.clone()));
        Ok(brush)
    }
}

/// A picture and where it goes, in window pixels.
#[derive(Clone, Copy)]
pub struct Placed<'a> {
    pub picture: &'a Picture,
    pub textures: &'a Textures,
    pub orient: Orient,
    pub target: Area,
    pub clip: Area,
}

fn rect(x: f32, y: f32, w: f32, h: f32) -> D2D_RECT_F {
    D2D_RECT_F {
        left: x,
        top: y,
        right: x + w,
        bottom: y + h,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Foundation::E_OUTOFMEMORY;

    #[test]
    fn a_picture_too_large_for_video_memory_is_shown_smaller() {
        let upload = |room: u32| {
            move |size: &u32| {
                if *size <= room {
                    Ok(*size)
                } else {
                    Err(E_OUTOFMEMORY.into())
                }
            }
        };
        let levels = [400, 200, 100];
        let fits = |room, lost| what_fits(&levels, upload(room), || lost).ok();
        assert_eq!(fits(500, false), Some((0, vec![400, 200, 100])));
        assert_eq!(fits(250, false), Some((1, vec![200, 100])));
        assert_eq!(fits(100, false), Some((2, vec![100])));
        assert_eq!(fits(50, false), None);
        assert_eq!(fits(250, true), None, "the card itself is gone");
    }
}
