//! High-quality resizing.

use crate::MAX_PIXELS;
use crate::kernel::{catmull_rom, lanczos3};
use crate::parallel;
use crate::srgb;
use pixels::Pixels;

pub fn resize(src: &Pixels, width: u32, height: u32) -> Pixels {
    let (width, height) = within_limit(width.max(1), height.max(1));
    if (width, height) == (src.width, src.height) {
        return src.clone();
    }
    if src.width == 0 || src.height == 0 {
        return Pixels { width, height, data: vec![0; width as usize * height as usize * 4] };
    }
    // Averaging is only right in linear light, or fine light patterns turn dark. Enlarging there would put
    // conspicuous halos around dark details instead.
    let linear = u64::from(width) * u64::from(height) < u64::from(src.width) * u64::from(src.height);
    let columns = Weights::new(src.width, width);
    let rows = Weights::new(src.height, height);

    // Columns first, one source row at a time.
    let source_row = src.width as usize * 4;
    let mut narrow = vec![[0f32; 4]; width as usize * src.height as usize];
    parallel::bands(&mut narrow, width as usize, |first, band| {
        let mut row = vec![[0f32; 4]; src.width as usize];
        for (y, out) in band.chunks_exact_mut(width as usize).enumerate() {
            decode(&src.data[(first + y) * source_row..][..source_row], linear, &mut row);
            for (x, out) in out.iter_mut().enumerate() {
                let (start, weights) = columns.at(x);
                for (pixel, &weight) in row[start..].iter().zip(weights) {
                    out.iter_mut().zip(pixel).for_each(|(sum, v)| *sum += v * weight);
                }
            }
        }
    });

    let mut data = vec![0u8; width as usize * height as usize * 4];
    parallel::bands(&mut data, width as usize * 4, |first, band| {
        let mut sum = vec![[0f32; 4]; width as usize];
        for (y, out) in band.chunks_exact_mut(width as usize * 4).enumerate() {
            sum.fill([0.0; 4]);
            let (start, weights) = rows.at(first + y);
            for (i, &weight) in weights.iter().enumerate() {
                let row = &narrow[(start + i) * width as usize..][..width as usize];
                for (sum, pixel) in sum.iter_mut().zip(row) {
                    sum.iter_mut().zip(pixel).for_each(|(sum, v)| *sum += v * weight);
                }
            }
            encode(&sum, linear, out);
        }
    });
    Pixels { width, height, data }
}

fn within_limit(width: u32, height: u32) -> (u32, u32) {
    let pixels = u64::from(width) * u64::from(height);
    if pixels <= MAX_PIXELS {
        return (width, height);
    }
    let scale = (MAX_PIXELS as f64 / pixels as f64).sqrt();
    let short = ((f64::from(width.min(height)) * scale) as u32).max(1);
    let long = ((f64::from(width.max(height)) * scale) as u64).max(1).min(MAX_PIXELS / u64::from(short)) as u32;
    if width < height { (short, long) } else { (long, short) }
}

/// To premultiplied floats, in linear light if asked.
fn decode(row: &[u8], linear: bool, out: &mut [[f32; 4]]) {
    let table = srgb::linear_bytes();
    for (pixel, out) in row.as_chunks::<4>().0.iter().zip(out) {
        *out = match pixel[3] {
            _ if !linear => pixel.map(|v| f32::from(v) / 255.0),
            255 => [table[pixel[0] as usize], table[pixel[1] as usize], table[pixel[2] as usize], 1.0],
            0 => [0.0; 4],
            alpha => {
                let a = f32::from(alpha) / 255.0;
                let light = |v: u8| srgb::to_linear((f32::from(v) / f32::from(alpha)).min(1.0)) * a;
                [light(pixel[0]), light(pixel[1]), light(pixel[2]), a]
            }
        };
    }
}

fn encode(row: &[[f32; 4]], linear: bool, out: &mut [u8]) {
    for (pixel, out) in row.iter().zip(out.as_chunks_mut::<4>().0) {
        let a = pixel[3].clamp(0.0, 1.0);
        // Filters overshoot at sharp edges; a colour must stay within its alpha.
        let value = |v: f32| match a {
            0.0 => 0.0,
            _ if linear => srgb::from_linear_fast(v.clamp(0.0, a) / a) * a,
            _ => v.clamp(0.0, a),
        };
        *out = [value(pixel[0]), value(pixel[1]), value(pixel[2]), a].map(|v| (v * 255.0 + 0.5) as u8);
    }
}

/// For every output position the source positions that contribute, and how much.
struct Weights {
    taps: usize,
    starts: Vec<usize>,
    weights: Vec<f32>,
}

impl Weights {
    fn new(from: u32, to: u32) -> Weights {
        let step = f64::from(from) / f64::from(to);
        let stretch = step.max(1.0) as f32;
        let (kernel, radius): (fn(f32) -> f32, f32) = if to < from { (lanczos3, 3.0) } else { (catmull_rom, 2.0) };
        let reach = radius * stretch;
        let taps = ((2.0 * reach).ceil() as usize + 1).min(from as usize);
        let mut starts = Vec::with_capacity(to as usize);
        let mut weights = Vec::with_capacity(to as usize * taps);
        for i in 0..to {
            let middle = ((f64::from(i) + 0.5) * step - 0.5) as f32;
            let start = ((middle - reach).ceil().max(0.0) as usize).min(from as usize - taps);
            let at = weights.len();
            weights.extend((start..start + taps).map(|s| kernel((s as f32 - middle) / stretch)));
            let sum: f32 = weights[at..].iter().sum();
            weights[at..].iter_mut().for_each(|w| *w /= sum);
            starts.push(start);
        }
        Weights { taps, starts, weights }
    }

    fn at(&self, i: usize) -> (usize, &[f32]) {
        (self.starts[i], &self.weights[i * self.taps..][..self.taps])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn impossible_sizes_shrink_to_the_limit_in_shape() {
        assert_eq!(within_limit(20_000, 50_000), (20_000, 50_000));
        for (width, height) in [(u32::MAX, u32::MAX), (100_000, 50_000), (50_000, 100_000), (u32::MAX, 1), (3, u32::MAX)] {
            let (w, h) = within_limit(width, height);
            let pixels = u64::from(w) * u64::from(h);
            assert!((MAX_PIXELS * 99 / 100..=MAX_PIXELS).contains(&pixels), "{width} x {height}: {w} x {h}");
            if width.min(height) > 100 {
                assert!((f64::from(w) / f64::from(h) / (f64::from(width) / f64::from(height)) - 1.0).abs() < 0.001);
            }
        }
    }
}
