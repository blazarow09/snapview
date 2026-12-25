//! Runs the colour passes over an image.

use crate::grade::{Batch, Grade, LANES, Look};
use crate::sharpen::Detail;
use crate::{Adjust, Filter};
use crate::{filters, parallel};
use pixels::Pixels;

pub fn adjust(image: &mut Pixels, adjust: &Adjust, filter: Filter) {
    let a = adjust.clamped();
    let look = Look {
        exposure: a.exposure,
        warmth: a.warmth,
        tint: a.tint,
        brightness: a.brightness,
        contrast: a.contrast,
        highlights: a.highlights,
        shadows: a.shadows,
        saturation: a.saturation,
        vignette: a.vignette,
        ..Look::default()
    };
    // The filter works on the adjusted image, as if applied to a photo taken that way.
    let adjusted = a != Adjust::default();
    let grades: Vec<Grade> = adjusted.then_some(look).into_iter().chain(filters::look(filter)).map(Grade::new).collect();
    if grades.is_empty() || image.data.is_empty() {
        return;
    }
    let detail = (a.sharpness != 0.0).then(|| Detail::new(image, a.sharpness));
    let (width, height) = (image.width as usize, image.height as usize);
    let middle = (width as f32 / 2.0, height as f32 / 2.0);

    parallel::bands(&mut image.data, width * 4, |first, band| {
        let detail = detail.as_ref().map(|detail| detail.rows(first..first + band.len() / (width * 4)));
        for (y, row) in band.chunks_exact_mut(width * 4).enumerate() {
            let dy = (((first + y) as f32 + 0.5 - middle.1) / middle.1).powi(2);
            for (i, pixels) in row.as_chunks_mut::<4>().0.chunks_mut(LANES).enumerate() {
                let left = i * LANES;
                let mut corners = [0f32; LANES];
                for (x, corner) in corners.iter_mut().enumerate() {
                    let dx = (((left + x) as f32 + 0.5 - middle.0) / middle.0).powi(2);
                    *corner = smooth_step((((dx + dy) * 0.5).sqrt() - 0.3) / 0.7);
                }
                let mut lane = [0f32; LANES];
                let detail = detail.as_ref().map(|detail| {
                    lane[..pixels.len()].copy_from_slice(&detail[y * width + left..][..pixels.len()]);
                    &lane
                });
                let mut batch = unpack(pixels);
                for (n, grade) in grades.iter().enumerate() {
                    grade.apply(&mut batch, detail.filter(|_| n == 0), &corners);
                }
                pack(&batch, pixels);
            }
        }
    });
}

impl Adjust {
    fn clamped(&self) -> Adjust {
        let c = |v: f32| if v.is_nan() { 0.0 } else { v.clamp(-1.0, 1.0) };
        Adjust {
            brightness: c(self.brightness),
            exposure: c(self.exposure),
            contrast: c(self.contrast),
            highlights: c(self.highlights),
            shadows: c(self.shadows),
            vignette: c(self.vignette),
            saturation: c(self.saturation),
            warmth: c(self.warmth),
            tint: c(self.tint),
            sharpness: c(self.sharpness),
        }
    }
}

fn smooth_step(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Straight colours of up to `LANES` premultiplied pixels.
fn unpack(pixels: &[[u8; 4]]) -> Batch {
    let mut rgb = [[0f32; LANES]; 3];
    for (i, pixel) in pixels.iter().enumerate() {
        let alpha = f32::from(pixel[3].max(1));
        for (c, lane) in rgb.iter_mut().enumerate() {
            lane[i] = (f32::from(pixel[2 - c]) / alpha).min(1.0);
        }
    }
    Batch { rgb }
}

fn pack(batch: &Batch, pixels: &mut [[u8; 4]]) {
    for (i, pixel) in pixels.iter_mut().enumerate() {
        let alpha = f32::from(pixel[3]);
        for c in 0..3 {
            pixel[2 - c] = (batch.rgb[c][i].clamp(0.0, 1.0) * alpha + 0.5) as u8;
        }
    }
}
