//! Pen and highlighter strokes with smooth edges and round ends.

use crate::Stroke;
use crate::parallel;
use pixels::Pixels;

pub fn draw(image: &mut Pixels, strokes: &[Stroke]) {
    for stroke in strokes {
        draw_one(image, stroke);
    }
}

/// A stretch of a stroke between two points.
struct Segment {
    from: [f32; 2],
    along: [f32; 2],
    length_squared: f32,
}

fn draw_one(image: &mut Pixels, stroke: &Stroke) {
    let points: Vec<[f32; 2]> = stroke.points.iter().copied().filter(|p| p.iter().all(|v| v.is_finite())).collect();
    let Some(&first) = points.first() else { return };
    // Thinner lines than a pixel fade out instead of breaking up.
    let radius = stroke.width.max(1.0) / 2.0;
    let strength = f32::from(stroke.color[3]) / 255.0 * stroke.width.clamp(0.0, 1.0);
    let segment = |a: [f32; 2], b: [f32; 2]| {
        let along = [b[0] - a[0], b[1] - a[1]];
        Segment { from: a, along, length_squared: along[0] * along[0] + along[1] * along[1] }
    };
    let mut segments: Vec<Segment> = points.windows(2).map(|p| segment(p[0], p[1])).collect();
    if segments.is_empty() {
        segments.push(segment(first, first));
    }

    let reach = radius + 1.0;
    let bounds = |axis: usize, size: u32| {
        let low = points.iter().map(|p| p[axis]).fold(f32::MAX, f32::min) - reach;
        let high = points.iter().map(|p| p[axis]).fold(f32::MIN, f32::max) + reach;
        (low.clamp(0.0, size as f32) as usize, high.ceil().clamp(0.0, size as f32) as usize)
    };
    let (left, right) = bounds(0, image.width);
    let (top, bottom) = bounds(1, image.height);
    if left >= right || top >= bottom {
        return;
    }
    let row = image.width as usize * 4;
    let [r, g, b] = [stroke.color[0], stroke.color[1], stroke.color[2]].map(f32::from);
    parallel::bands(&mut image.data[top * row..bottom * row], row, |first, band| {
        // The most any segment covers each pixel, so a see-through stroke does not darken where it crosses itself.
        let mut covered = vec![0f32; right - left];
        for (y, out) in band.chunks_exact_mut(row).enumerate() {
            covered.fill(0.0);
            cover(&segments, (top + first + y) as f32 + 0.5, left, radius, &mut covered);
            for (pixel, &cover) in out.as_chunks_mut::<4>().0[left..right].iter_mut().zip(&covered) {
                if cover > 0.0 {
                    let a = cover * strength;
                    let blend = |under: u8, over: f32| (over * a + f32::from(under) * (1.0 - a) + 0.5) as u8;
                    *pixel = [blend(pixel[0], b), blend(pixel[1], g), blend(pixel[2], r), blend(pixel[3], 255.0)];
                }
            }
        }
    });
}

/// How much of each pixel of the row with its middle at `y` lies within `radius` of the segments.
fn cover(segments: &[Segment], y: f32, left: usize, radius: f32, covered: &mut [f32]) {
    let reach = radius + 1.0;
    for s in segments {
        let (y0, y1) = (s.from[1], s.from[1] + s.along[1]);
        if y < y0.min(y1) - reach || y > y0.max(y1) + reach {
            continue;
        }
        // The stretch of the segment near this row bounds the pixels it can touch.
        let (mut t0, mut t1) = (0.0, 1.0);
        if s.along[1].abs() > 1e-3 {
            let (a, b) = ((y - reach - y0) / s.along[1], (y + reach - y0) / s.along[1]);
            (t0, t1) = (a.min(b).clamp(0.0, 1.0), a.max(b).clamp(0.0, 1.0));
        }
        let (a, b) = (s.from[0] + t0 * s.along[0], s.from[0] + t1 * s.along[0]);
        let clip = |v: f32| (v - left as f32).clamp(0.0, covered.len() as f32) as usize;
        let (from, to) = (clip(a.min(b) - reach), clip((a.max(b) + reach).ceil()));
        for (x, covered) in covered.iter_mut().enumerate().take(to).skip(from) {
            let (dx, dy) = ((left + x) as f32 + 0.5 - s.from[0], y - s.from[1]);
            let t = if s.length_squared > 0.0 {
                ((dx * s.along[0] + dy * s.along[1]) / s.length_squared).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let (dx, dy) = (dx - t * s.along[0], dy - t * s.along[1]);
            *covered = covered.max((radius + 0.5 - (dx * dx + dy * dy).sqrt()).clamp(0.0, 1.0));
        }
    }
}
