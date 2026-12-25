//! Quarter turns, flips, straightening and cropping, done in one step so pixels are resampled at most once.

use crate::Edits;
use crate::kernel::catmull_rom;
use crate::parallel;
use pixels::Pixels;

/// Pixel size of an image of `size` after `edits`, the space stroke points are in.
pub fn output_size(size: (u32, u32), edits: &Edits) -> (u32, u32) {
    let crop = Frame::new(size, edits).crop;
    (crop.width, crop.height)
}

/// The part of the output of one stage that the next one keeps.
#[derive(Clone, Copy, Debug)]
struct Area {
    x: u32,
    y: u32,
    width: u32,
    height: u32,
}

struct Frame {
    /// Size after turns and flips.
    turned: (u32, u32),
    /// Size after straightening.
    straight: (u32, u32),
    crop: Area,
}

impl Frame {
    fn new((width, height): (u32, u32), edits: &Edits) -> Frame {
        let turned = if edits.quarter_turns % 2 == 1 { (height, width) } else { (width, height) };
        let straight = straightened(turned, tilt(edits));
        Frame { turned, straight, crop: crop_area(straight, edits.crop) }
    }
}

fn tilt(edits: &Edits) -> f32 {
    if edits.straighten.is_nan() { 0.0 } else { edits.straighten.clamp(-45.0, 45.0) }
}

/// The largest upright rectangle of the same shape inside the tilted image.
fn straightened((width, height): (u32, u32), degrees: f32) -> (u32, u32) {
    if degrees == 0.0 {
        return (width, height);
    }
    let (w, h) = (f64::from(width), f64::from(height));
    let (sin, cos) = f64::from(degrees).to_radians().abs().sin_cos();
    let scale = (w / (w * cos + h * sin)).min(h / (w * sin + h * cos));
    (((w * scale) as u32).max(1), ((h * scale) as u32).max(1))
}

fn crop_area((width, height): (u32, u32), crop: Option<[f32; 4]>) -> Area {
    let Some([x, y, w, h]) = crop else { return Area { x: 0, y: 0, width, height } };
    let span = |start: f32, length: f32, size: u32| {
        let at = |v: f32| (f64::from(v.clamp(0.0, 1.0)) * f64::from(size)).round() as u32;
        let from = at(start).min(size.saturating_sub(1));
        (from, at(start + length).max(from + 1).min(size) - from)
    };
    let ((x, width), (y, height)) = (span(x, w, width), span(y, h, height));
    Area { x, y, width, height }
}

pub fn transform(src: &Pixels, edits: &Edits) -> Pixels {
    if src.width == 0 || src.height == 0 {
        return src.clone();
    }
    let frame = Frame::new((src.width, src.height), edits);
    let turn = Turn::new((src.width, src.height), edits);
    let Area { width, height, .. } = frame.crop;
    let mut data = vec![0u8; width as usize * height as usize * 4];
    if tilt(edits) == 0.0 {
        copy(src, &turn, frame.crop, &mut data);
    } else {
        rotate(src, &turn, &frame, tilt(edits), &mut data);
    }
    Pixels { width, height, data }
}

/// Where pixels of the turned and flipped image are in the source: `origin + x * right + y * down`.
struct Turn {
    origin: (i64, i64),
    right: (i64, i64),
    down: (i64, i64),
}

impl Turn {
    fn new((width, height): (u32, u32), edits: &Edits) -> Turn {
        let (last_x, last_y) = (i64::from(width) - 1, i64::from(height) - 1);
        let (mut origin, mut right, mut down) = match edits.quarter_turns % 4 {
            0 => ((0, 0), (1, 0), (0, 1)),
            1 => ((0, last_y), (0, -1), (1, 0)),
            2 => ((last_x, last_y), (-1, 0), (0, -1)),
            _ => ((last_x, 0), (0, 1), (-1, 0)),
        };
        let (last_x, last_y) = if edits.quarter_turns % 2 == 1 { (last_y, last_x) } else { (last_x, last_y) };
        if edits.flip_h {
            origin = (origin.0 + right.0 * last_x, origin.1 + right.1 * last_x);
            right = (-right.0, -right.1);
        }
        if edits.flip_v {
            origin = (origin.0 + down.0 * last_y, origin.1 + down.1 * last_y);
            down = (-down.0, -down.1);
        }
        Turn { origin, right, down }
    }
}

fn copy(src: &Pixels, turn: &Turn, crop: Area, out: &mut [u8]) {
    let index = |x: i64, y: i64| y * i64::from(src.width) + x;
    let step = index(turn.right.0, turn.right.1);
    let down = index(turn.down.0, turn.down.1);
    let start = index(turn.origin.0, turn.origin.1) + i64::from(crop.x) * step + i64::from(crop.y) * down;
    let source = src.data.as_chunks::<4>().0;
    parallel::bands(out, crop.width as usize * 4, |first, band| {
        let width = crop.width as usize;
        let band = band.as_chunks_mut::<4>().0;
        if step == 1 {
            for (y, row) in band.chunks_exact_mut(width).enumerate() {
                let from = (start + (first + y) as i64 * down) as usize;
                row.copy_from_slice(&source[from..from + width]);
            }
            return;
        }
        // Small tiles keep the source pixels of a quarter turn in the cache.
        const TILE: usize = 32;
        for (tile_y, rows) in band.chunks_mut(width * TILE).enumerate() {
            for tile_x in (0..width).step_by(TILE) {
                for (y, row) in rows.chunks_exact_mut(width).enumerate() {
                    let row_start = start + (first + tile_y * TILE + y) as i64 * down;
                    for (x, pixel) in row.iter_mut().enumerate().skip(tile_x).take(TILE) {
                        *pixel = source[(row_start + x as i64 * step) as usize];
                    }
                }
            }
        }
    });
}

/// Bicubic sampling of the image turned clockwise by `degrees` around its middle.
fn rotate(src: &Pixels, turn: &Turn, frame: &Frame, degrees: f32, out: &mut [u8]) {
    let (sin, cos) = f64::from(degrees).to_radians().sin_cos();
    let middle = |size: (u32, u32)| (f64::from(size.0) / 2.0, f64::from(size.1) / 2.0);
    let (turned, straight) = (middle(frame.turned), middle(frame.straight));
    let crop = frame.crop;
    // Position in the source of the middle of an output pixel, as a pixel index with fraction.
    let source = |x: f64, y: f64| {
        let (x, y) = (x + f64::from(crop.x) + 0.5 - straight.0, y + f64::from(crop.y) + 0.5 - straight.1);
        let (x, y) = (x * cos + y * sin + turned.0 - 0.5, y * cos - x * sin + turned.1 - 0.5);
        let at = |origin: i64, right: i64, down: i64| origin as f64 + x * right as f64 + y * down as f64;
        (at(turn.origin.0, turn.right.0, turn.down.0), at(turn.origin.1, turn.right.1, turn.down.1))
    };
    let (dx, dy) = (source(1.0, 0.0).0 - source(0.0, 0.0).0, source(1.0, 0.0).1 - source(0.0, 0.0).1);
    parallel::rows(out, crop.width as usize * 4, |y, row| {
        let (x0, y0) = source(0.0, y as f64);
        for (x, pixel) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            *pixel = bicubic(src, (x0 + x as f64 * dx) as f32, (y0 + x as f64 * dy) as f32);
        }
    });
}

fn bicubic(src: &Pixels, x: f32, y: f32) -> [u8; 4] {
    let (left, top) = (x.floor(), y.floor());
    let weights = |t: f32| [catmull_rom(1.0 + t), catmull_rom(t), catmull_rom(1.0 - t), catmull_rom(2.0 - t)];
    let (across, along) = (weights(x - left), weights(y - top));
    let clamp = |v: i32, size: u32| v.clamp(0, size as i32 - 1) as usize;
    let columns = [-1, 0, 1, 2].map(|i| clamp(left as i32 + i, src.width) * 4);
    let mut sum = [0f32; 4];
    for (i, weight) in along.into_iter().enumerate() {
        let row = &src.data[clamp(top as i32 + i as i32 - 1, src.height) * src.width as usize * 4..][..src.width as usize * 4];
        let mut line = [0f32; 4];
        for (&column, weight) in columns.iter().zip(across) {
            let pixel = &row[column..column + 4];
            line.iter_mut().zip(pixel).for_each(|(sum, &v)| *sum += f32::from(v) * weight);
        }
        sum.iter_mut().zip(line).for_each(|(sum, v)| *sum += v * weight);
    }
    let alpha = (sum[3] + 0.5) as u8;
    // Overshoot at sharp edges must not lift a colour above its alpha.
    [0, 1, 2, 3].map(|c| ((sum[c] + 0.5) as u8).min(alpha))
}
