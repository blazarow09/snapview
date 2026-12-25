//! Drawing a picture into a plain pixel buffer, used until the graphics card is ready.

use crate::orient::Orient;
use crate::parallel;
use crate::picture::Picture;
use fast_image_resize::images::ImageRef;
use fast_image_resize::{FilterType, PixelType, ResizeAlg, ResizeOptions, Resizer};
use pixels::Pixels;

/// From this zoom on, pixels are shown as squares.
pub const CRISP_ZOOM: f64 = 2.0;
pub const CHECKER_SIZE: usize = 8;

/// A BGRA buffer with tightly packed rows.
pub struct Canvas<'a> {
    pub width: usize,
    pub data: &'a mut [u8],
}

/// Whole device pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Area {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl Area {
    pub fn intersect(self, other: Self) -> Option<Self> {
        let (x, y) = (self.x.max(other.x), self.y.max(other.y));
        let right = (self.x + self.width).min(other.x + other.width);
        let bottom = (self.y + self.height).min(other.y + other.height);
        (right > x && bottom > y).then_some(Self {
            x,
            y,
            width: right - x,
            height: bottom - y,
        })
    }
}

/// Draws `picture` scaled to `target`, touching only the part inside `clip` (which must be on the canvas).
pub fn draw(
    canvas: &mut Canvas,
    picture: &Picture,
    orient: Orient,
    target: Area,
    clip: Area,
    checker: [[u8; 3]; 2],
) {
    let Some(visible) = target.intersect(clip) else {
        return;
    };
    let zoom = target.width as f64 / orient.size(picture.width, picture.height).0 as f64;
    let level = &picture.levels[picture.level_for(zoom)];

    // The visible part of the stored image, as fractions of it.
    let (from, to) = (
        stored_fraction(orient, visible.x - target.x, visible.y - target.y, target),
        stored_fraction(
            orient,
            visible.x - target.x + visible.width,
            visible.y - target.y + visible.height,
            target,
        ),
    );
    let left = from.0.min(to.0) * level.width as f64;
    let top = from.1.min(to.1) * level.height as f64;
    let width = (from.0 - to.0).abs() * level.width as f64;
    let height = (from.1 - to.1).abs() * level.height as f64;
    let (out_w, out_h) = orient.size(visible.width as u32, visible.height as u32);
    let crisp = zoom >= CRISP_ZOOM;
    let scaled = scale(level, [left, top, width, height], out_w, out_h, crisp);

    let step = orient.matrix();
    let stride = canvas.width * 4;
    let rows = visible.y as usize * stride..(visible.y + visible.height) as usize * stride;
    // Walking a screen row moves through the stored image along the inverse (transposed) matrix.
    let origin = |forward: i32, size: u32| if forward < 0 { size as i32 - 1 } else { 0 };
    let start_x = origin(step[0][0] + step[1][0], out_w);
    let start_y = origin(step[0][1] + step[1][1], out_h);
    parallel::rows(&mut canvas.data[rows], stride, |first, band| {
        for (i, row) in band.chunks_exact_mut(stride).enumerate() {
            let y = (first + i) as i32;
            let out = &mut row[visible.x as usize * 4..][..visible.width as usize * 4];
            if orient == Orient::default() && !picture.has_alpha {
                let at = y as usize * out_w as usize * 4;
                out.copy_from_slice(&scaled.data[at..at + out.len()]);
                continue;
            }
            for (x, px) in out.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let x = x as i32;
                let sx = start_x + step[0][0] * x + step[1][0] * y;
                let sy = start_y + step[0][1] * x + step[1][1] * y;
                let at = (sy as usize * out_w as usize + sx as usize) * 4;
                let from = &scaled.data[at..at + 4];
                let across = (visible.x - target.x + x) as usize / CHECKER_SIZE;
                let down = (visible.y - target.y + y) as usize / CHECKER_SIZE;
                let under = checker[(across + down) % 2];
                let hidden = 255 - from[3] as u32;
                for c in 0..3 {
                    px[c] =
                        (from[c] as u32 + (under[c] as u32 * hidden + 127) / 255).min(255) as u8;
                }
                px[3] = 255;
            }
        }
    });
}

fn stored_fraction(orient: Orient, x: i32, y: i32, target: Area) -> (f64, f64) {
    let u = x as f64 / target.width as f64 - 0.5;
    let v = y as f64 / target.height as f64 - 0.5;
    let m = orient.matrix().map(|row| row.map(f64::from));
    (
        m[0][0] * u + m[1][0] * v + 0.5,
        m[0][1] * u + m[1][1] * v + 0.5,
    )
}

/// `crop` is left, top, width, height in source pixels.
fn scale(src: &Pixels, crop: [f64; 4], width: u32, height: u32, crisp: bool) -> Pixels {
    let stride = width as usize * 4;
    let mut data = vec![0; stride * height as usize];
    let algorithm = if crisp {
        ResizeAlg::Nearest
    } else {
        ResizeAlg::Convolution(FilterType::CatmullRom)
    };
    let view = ImageRef::new(src.width, src.height, &src.data, PixelType::U8x4)
        .expect("Pixels are tightly packed");
    let row_height = crop[3] / height as f64;
    parallel::rows(&mut data, stride, |first, band| {
        let rows = band.len() / stride;
        let options = ResizeOptions::new()
            .resize_alg(algorithm)
            .use_alpha(false)
            .crop(
                crop[0],
                crop[1] + first as f64 * row_height,
                crop[2],
                rows as f64 * row_height,
            );
        let mut out = fast_image_resize::images::Image::from_slice_u8(
            width,
            rows as u32,
            band,
            PixelType::U8x4,
        )
        .expect("bands are whole rows");
        // Only fails for a crop outside the image, which rounding can cause by a hair; the band stays blank.
        let _ = Resizer::new().resize(&view, &mut out, &options);
    });
    Pixels {
        width,
        height,
        data,
    }
}
