//! Turns a decoded image into the grey bitmaps the recogniser reads best.

use pixels::Pixels;
use std::ops::Range;

#[derive(Clone)]
pub struct Gray {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

impl Gray {
    /// Luma of the image on a backdrop that contrasts with its visible content, so that dark or light
    /// text on transparency stays readable.
    pub fn from_pixels(image: &Pixels) -> Gray {
        let luma = |p: &[u8]| (u32::from(p[0]) * 29 + u32::from(p[1]) * 150 + u32::from(p[2]) * 77) >> 8;
        let (light, alpha) =
            image.data.as_chunks::<4>().0.iter().fold((0u64, 0u64), |(l, a), p| (l + u64::from(luma(p)), a + u64::from(p[3])));
        let backdrop = if light * 2 > alpha { 0 } else { 255 };
        let data = image
            .data
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| (luma(p) + backdrop * (255 - u32::from(p[3])) / 255).min(255) as u8)
            .collect();
        Gray { width: image.width, height: image.height, data }
    }

    /// Part of the image with a blank margin around it; letters touching the border are often misread.
    pub fn part(&self, columns: Range<usize>, rows: Range<usize>, margin: usize) -> Gray {
        let width = columns.len();
        let source: Vec<u8> =
            rows.clone().flat_map(|y| &self.data[y * self.width as usize..][columns.clone()]).copied().collect();
        let blank = border_shade(&source, width);
        let full = width + 2 * margin;
        let mut data = vec![blank; margin * full];
        for row in source.chunks_exact(width) {
            data.resize(data.len() + margin, blank);
            data.extend_from_slice(row);
            data.resize(data.len() + margin, blank);
        }
        data.resize(data.len() + margin * full, blank);
        Gray { width: full as u32, height: (rows.len() + 2 * margin) as u32, data }
    }

    /// Resamples by `scale` with a Catmull-Rom kernel, widened when shrinking so detail is averaged.
    pub fn scaled(&self, scale: f32) -> Gray {
        let width = ((self.width as f32 * scale).round() as u32).max(1);
        let height = ((self.height as f32 * scale).round() as u32).max(1);
        let columns = Kernel::new(self.width, width);
        let rows = Kernel::new(self.height, height);
        let mut narrow = vec![0f32; width as usize * self.height as usize];
        for_each_row(&mut narrow, width as usize, |y, out| {
            let source = &self.data[y * self.width as usize..][..self.width as usize];
            for (x, value) in out.iter_mut().enumerate() {
                let (first, weights) = columns.at(x);
                *value = source[first..].iter().zip(weights).map(|(&s, &w)| f32::from(s) * w).sum();
            }
        });
        let mut data = vec![0u8; width as usize * height as usize];
        for_each_row(&mut data, width as usize, |y, out| {
            let (first, weights) = rows.at(y);
            let mut sum = vec![0f32; width as usize];
            for (row, &w) in weights.iter().enumerate() {
                let source = &narrow[(first + row) * width as usize..][..width as usize];
                sum.iter_mut().zip(source).for_each(|(sum, &s)| *sum += s * w);
            }
            out.iter_mut().zip(&sum).for_each(|(out, &sum)| *out = (sum + 0.5) as u8);
        });
        Gray { width, height, data }
    }
}

/// The most common shade along the edge.
pub fn border_shade(data: &[u8], width: usize) -> u8 {
    let mut counts = [0u32; 256];
    let sides = data.chunks_exact(width).flat_map(|row| [row[0], row[width - 1]]);
    let ends = data[..width].iter().chain(&data[data.len() - width..]).copied();
    sides.chain(ends).for_each(|v| counts[v as usize] += 1);
    (0..=255).max_by_key(|&v| counts[v as usize]).unwrap_or(255)
}

struct Kernel {
    taps: usize,
    first: Vec<usize>,
    weights: Vec<f32>,
}

impl Kernel {
    fn new(from: u32, to: u32) -> Kernel {
        let step = from as f32 / to as f32;
        let stretch = step.max(1.0);
        let taps = ((4.0 * stretch).ceil() as usize + 1).min(from as usize);
        let mut first = Vec::with_capacity(to as usize);
        let mut weights = Vec::with_capacity(to as usize * taps);
        for i in 0..to {
            let centre = (i as f32 + 0.5) * step - 0.5;
            let start = ((centre - 2.0 * stretch).ceil().max(0.0) as usize).min(from as usize - taps);
            let at = weights.len();
            weights.extend((start..start + taps).map(|s| catmull_rom((s as f32 - centre) / stretch)));
            let sum: f32 = weights[at..].iter().sum();
            weights[at..].iter_mut().for_each(|w| *w /= sum);
            first.push(start);
        }
        Kernel { taps, first, weights }
    }

    fn at(&self, i: usize) -> (usize, &[f32]) {
        (self.first[i], &self.weights[i * self.taps..][..self.taps])
    }
}

fn catmull_rom(x: f32) -> f32 {
    let x = x.abs();
    if x < 1.0 {
        (1.5 * x - 2.5) * x * x + 1.0
    } else if x < 2.0 {
        ((-0.5 * x + 2.5) * x - 4.0) * x + 2.0
    } else {
        0.0
    }
}

fn for_each_row<T: Send>(data: &mut [T], width: usize, work: impl Fn(usize, &mut [T]) + Sync) {
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).min(16);
    let height = data.len() / width;
    let rows = height.div_ceil(threads).max(64);
    let work = &work;
    std::thread::scope(|scope| {
        for (band, chunk) in data.chunks_mut(rows * width).enumerate() {
            scope.spawn(move || chunk.chunks_mut(width).enumerate().for_each(|(y, row)| work(band * rows + y, row)));
        }
    });
}
