//! Sharpening and softening: how much each pixel differs from its blurred surroundings.

use crate::parallel;
use pixels::Pixels;
use std::ops::Range;

/// The brightness of an image before any change, to compare pixels with their surroundings.
pub struct Detail {
    width: usize,
    height: usize,
    /// Premultiplied, scaled to 16 bits.
    light: Vec<u16>,
    /// Alpha on the same scale, for images that have any.
    cover: Option<Vec<u16>>,
    weights: Vec<f32>,
    strength: f32,
    limit: f32,
}

impl Detail {
    /// `amount` runs from -1 (soft) to 1 (crisp).
    pub fn new(image: &Pixels, amount: f32) -> Detail {
        let (width, height) = (image.width as usize, image.height as usize);
        // Tied to the image size, so a preview shows what the full image will look like.
        let sigma = 0.6 + width.min(height) as f32 / 2400.0;
        let opaque = image.data.as_chunks::<4>().0.iter().all(|p| p[3] == 255);
        let plane = |value: fn(&[u8; 4]) -> u16| {
            let mut plane = vec![0u16; width * height];
            parallel::rows(&mut plane, width, |y, row| {
                let source = &image.data.as_chunks::<4>().0[y * width..][..width];
                row.iter_mut().zip(source).for_each(|(out, pixel)| *out = value(pixel));
            });
            plane
        };
        let (strength, limit) = if amount > 0.0 { (1.6 * amount, 0.2 * amount) } else { (amount, 1.0) };
        Detail {
            width,
            height,
            light: plane(|p| ((54 * u32::from(p[2]) + 183 * u32::from(p[1]) + 19 * u32::from(p[0])) * 257 / 256) as u16),
            cover: (!opaque).then(|| plane(|p| u16::from(p[3]) * 257)),
            weights: gaussian(sigma),
            strength,
            limit,
        }
    }

    /// What to add to the brightness of each pixel in `rows`.
    pub fn rows(&self, rows: Range<usize>) -> Vec<f32> {
        let light = &self.light[rows.start * self.width..rows.end * self.width];
        let mut out = self.blur(&self.light, rows.clone());
        let change = |sharp: f32, soft: f32| ((sharp - soft) * self.strength).clamp(-self.limit, self.limit);
        match &self.cover {
            None => out.iter_mut().zip(light).for_each(|(out, &v)| *out = change(f32::from(v) / 65535.0, *out / 65535.0)),
            // Transparent surroundings have no brightness to compare with.
            Some(cover) => {
                let blurred = self.blur(cover, rows.clone());
                let cover = &cover[rows.start * self.width..];
                for (i, out) in out.iter_mut().enumerate() {
                    let sharp = f32::from(light[i]) / f32::from(cover[i]);
                    *out = if cover[i] == 0 { 0.0 } else { change(sharp, *out / blurred[i]) };
                }
            }
        }
        out
    }

    fn blur(&self, plane: &[u16], rows: Range<usize>) -> Vec<f32> {
        let (width, radius) = (self.width, self.weights.len() - 1);
        let from = rows.start.saturating_sub(radius);
        let to = (rows.end + radius).min(self.height);
        let mut across = vec![0f32; width * (to - from)];
        let mut padded = vec![0f32; width + 2 * radius];
        for (y, out) in across.chunks_exact_mut(width).enumerate() {
            let source = &plane[(from + y) * width..][..width];
            padded[..radius].fill(f32::from(source[0]));
            padded[radius..].iter_mut().zip(source).for_each(|(out, &v)| *out = f32::from(v));
            padded[radius + width..].fill(f32::from(source[width - 1]));
            self.combine(out, |distance| (&padded[radius - distance..], &padded[radius + distance..]));
        }
        let mut down = vec![0f32; width * rows.len()];
        for (y, out) in rows.zip(down.chunks_exact_mut(width)) {
            let row = |y: usize| &across[(y.min(self.height - 1) - from) * width..];
            self.combine(out, |distance| (row(y.saturating_sub(distance)), row(y + distance)));
        }
        down
    }

    /// Weighted sum of the values at each distance on both sides.
    fn combine<'a>(&self, out: &mut [f32], sides: impl Fn(usize) -> (&'a [f32], &'a [f32])) {
        out.iter_mut().zip(sides(0).0).for_each(|(out, v)| *out = v * self.weights[0]);
        for (distance, &weight) in self.weights.iter().enumerate().skip(1) {
            let (before, after) = sides(distance);
            out.iter_mut().zip(before.iter().zip(after)).for_each(|(out, (a, b))| *out += (a + b) * weight);
        }
    }
}

/// Weights of the middle and of the neighbours at each distance.
fn gaussian(sigma: f32) -> Vec<f32> {
    let radius = (sigma * 2.5).ceil() as usize;
    let mut weights: Vec<f32> = (0..=radius).map(|i| (-((i * i) as f32) / (2.0 * sigma * sigma)).exp()).collect();
    let sum = 2.0 * weights.iter().sum::<f32>() - weights[0];
    weights.iter_mut().for_each(|w| *w /= sum);
    weights
}
