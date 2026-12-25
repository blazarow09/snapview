//! A decoded image together with the reduced copies used to show it small.

use crate::gpu::Textures;
use crate::orient::Orient;
use crate::parallel;
use pixels::Pixels;
use std::sync::{Arc, Mutex};

/// Below this size another halved copy is not worth having.
const SMALLEST_LEVEL: u32 = 512;

pub struct Picture {
    /// Stored size, before `orient`. `levels[0]` is smaller than this only for enormous images.
    pub width: u32,
    pub height: u32,
    /// Each level is half the previous one.
    pub levels: Vec<Pixels>,
    pub has_alpha: bool,
    pub orient: Orient,
    pub animated: bool,
    pub file_size: u64,
    pub textures: Mutex<Option<Arc<Textures>>>,
}

impl Picture {
    pub fn new(width: u32, height: u32, base: Pixels, has_alpha: bool, orient: Orient) -> Self {
        let mut levels = vec![base];
        while let Some(last) = levels.last()
            && last.width.min(last.height) >= SMALLEST_LEVEL * 2
        {
            let next = halve(last);
            levels.push(next);
        }
        Self {
            width,
            height,
            levels,
            has_alpha,
            orient,
            animated: false,
            file_size: 0,
            textures: Mutex::new(None),
        }
    }

    /// Whether every pixel of the file is in memory.
    pub fn is_full(&self) -> bool {
        self.levels[0].width == self.width
    }

    pub fn bytes(&self) -> usize {
        self.levels.iter().map(|l| l.data.len()).sum()
    }

    /// The smallest level that still has at least one pixel per device pixel at `zoom`.
    pub fn level_for(&self, zoom: f64) -> usize {
        let base = self.levels[0].width as f64 / self.width as f64;
        (0..self.levels.len())
            .rev()
            .find(|&i| base / (1u64 << i) as f64 >= zoom)
            .unwrap_or(0)
    }
}

/// Averages 2x2 blocks. An odd last row or column is averaged with itself.
fn halve(src: &Pixels) -> Pixels {
    let (width, height) = (src.width.div_ceil(2), src.height.div_ceil(2));
    let stride = src.width as usize * 4;
    let mut data = vec![0u8; width as usize * height as usize * 4];
    parallel::rows(&mut data, width as usize * 4, |first, band| {
        for (i, out) in band.chunks_exact_mut(width as usize * 4).enumerate() {
            let y = (first + i) * 2;
            let y1 = (y + 1).min(src.height as usize - 1);
            let a = &src.data[y * stride..][..stride];
            let b = &src.data[y1 * stride..][..stride];
            let whole = src.width as usize / 2;
            for ((o, p), q) in out
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(a.as_chunks::<8>().0.iter())
                .zip(b.as_chunks::<8>().0.iter())
            {
                for c in 0..4 {
                    let sum = p[c] as u16 + p[c + 4] as u16 + q[c] as u16 + q[c + 4] as u16;
                    o[c] = ((sum + 2) >> 2) as u8;
                }
            }
            if whole < width as usize {
                let at = whole * 8;
                for c in 0..4 {
                    out[whole * 4 + c] = ((a[at + c] as u16 + b[at + c] as u16 + 1) >> 1) as u8;
                }
            }
        }
    });
    Pixels {
        width,
        height,
        data,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn halving_averages_blocks_and_keeps_odd_edges() {
        let gray = |v: [u8; 6]| v.iter().flat_map(|&g| [g, g, g, 255]).collect();
        let half = halve(&Pixels {
            width: 3,
            height: 2,
            data: gray([0, 10, 50, 20, 30, 70]),
        });
        assert_eq!((half.width, half.height), (2, 1));
        assert_eq!(half.data, [15, 15, 15, 255, 60, 60, 60, 255]);
    }

    #[test]
    fn levels_match_the_zoom() {
        let base = Pixels {
            width: 4096,
            height: 2048,
            data: vec![9; 4096 * 2048 * 4],
        };
        let p = Picture::new(4096, 2048, base, false, Orient::default());
        assert_eq!(p.levels.len(), 3);
        for (zoom, level) in [
            (4.0, 0),
            (1.0, 0),
            (0.51, 0),
            (0.5, 1),
            (0.3, 1),
            (0.25, 2),
            (0.01, 2),
        ] {
            assert_eq!(p.level_for(zoom), level, "zoom {zoom}");
        }
    }
}
