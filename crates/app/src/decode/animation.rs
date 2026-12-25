//! Animated GIF and WebP, one frame at a time so that long animations do not fill memory.

use super::wic;
use crate::orient::Orient;
use crate::picture::Picture;
use pixels::Pixels;
use std::time::Duration;
use windows::Win32::Foundation::WINCODEC_ERR_BADIMAGE;
use windows::Win32::Graphics::Imaging::{
    GUID_ContainerFormatGif, GUID_WICPixelFormat32bppPBGRA, IWICBitmapDecoder, IWICImagingFactory,
};
use windows::core::{Interface, Result, w};

/// Pixels of the largest animation that is played. Several frames are in memory at a time.
pub const MAX_FRAME: u64 = 40_000_000;

pub struct Animation {
    // Declared before `_data`, which it reads from.
    decoder: IWICBitmapDecoder,
    factory: IWICImagingFactory,
    is_gif: bool,
    frames: u32,
    next: u32,
    canvas: Pixels,
    /// What the frame shown last asked to happen to the canvas before the next one.
    dispose: Dispose,
    _data: Vec<u8>,
}

pub struct Frame {
    pub picture: Picture,
    pub delay: Duration,
}

enum Dispose {
    Keep,
    Clear(Area),
    Restore(Vec<u8>),
}

#[derive(Clone, Copy)]
struct Area {
    x: usize,
    y: usize,
    width: usize,
    height: usize,
}

pub fn is_candidate(data: &[u8]) -> bool {
    data.starts_with(b"GIF8") || (data.starts_with(b"RIFF") && data.get(8..12) == Some(b"WEBP"))
}

impl Animation {
    pub fn open(data: Vec<u8>) -> Result<Self> {
        unsafe {
            let factory = wic::factory()?;
            let decoder = wic::open(&factory, &data)?;
            let is_gif = decoder.GetContainerFormat()? == GUID_ContainerFormatGif;
            let (mut width, mut height) = wic::size(&decoder.GetFrame(0)?.cast()?)?;
            if is_gif && let Ok(meta) = decoder.GetMetadataQueryReader() {
                width = width.max(wic::number(&meta, w!("/logscrdesc/Width")).unwrap_or(0));
                height = height.max(wic::number(&meta, w!("/logscrdesc/Height")).unwrap_or(0));
            }
            check_size(width, height)?;
            let frames = decoder.GetFrameCount()?;
            Ok(Self {
                decoder,
                factory,
                is_gif,
                frames,
                next: 0,
                canvas: Pixels {
                    width,
                    height,
                    data: vec![0; width as usize * height as usize * 4],
                },
                dispose: Dispose::Keep,
                _data: data,
            })
        }
    }

    pub fn frame_count(&self) -> u32 {
        self.frames
    }

    /// The next frame, starting over after the last one.
    pub fn next_frame(&mut self) -> Result<Frame> {
        if self.next == self.frames {
            self.next = 0;
            self.dispose = Dispose::Keep;
            self.canvas.data.fill(0);
        }
        let delay = unsafe { self.compose(self.next)? };
        self.next += 1;
        let has_alpha = self
            .canvas
            .data
            .as_chunks::<4>()
            .0
            .iter()
            .any(|px| px[3] != 255);
        Ok(Frame {
            picture: Picture::new(
                self.canvas.width,
                self.canvas.height,
                self.canvas.clone(),
                has_alpha,
                Orient::default(),
            ),
            delay,
        })
    }

    unsafe fn compose(&mut self, index: u32) -> Result<Duration> {
        unsafe {
            let frame = self.decoder.GetFrame(index)?;
            let meta = frame.GetMetadataQueryReader().ok();
            let (width, height) = wic::size(&frame.cast()?)?;
            check_size(width, height)?;
            let read = |name| meta.as_ref().and_then(|m| wic::number(m, name));
            let pixels = wic::copy(
                &self.factory,
                &frame.cast()?,
                &GUID_WICPixelFormat32bppPBGRA,
            )?;
            if !self.is_gif {
                self.canvas = pixels;
                return Ok(sane_delay(read(w!("/ANMF/FrameDuration")).unwrap_or(0)));
            }
            match std::mem::replace(&mut self.dispose, Dispose::Keep) {
                Dispose::Keep => {}
                Dispose::Clear(area) => clear(&mut self.canvas, area),
                Dispose::Restore(data) => self.canvas.data = data,
            }
            let area = Area {
                x: read(w!("/imgdesc/Left")).unwrap_or(0) as usize,
                y: read(w!("/imgdesc/Top")).unwrap_or(0) as usize,
                width: pixels.width as usize,
                height: pixels.height as usize,
            };
            self.dispose = match read(w!("/grctlext/Disposal")) {
                Some(2) => Dispose::Clear(area),
                Some(3) => Dispose::Restore(self.canvas.data.clone()),
                _ => Dispose::Keep,
            };
            draw_over(&mut self.canvas, &pixels, area);
            Ok(sane_delay(read(w!("/grctlext/Delay")).unwrap_or(0) * 10))
        }
    }
}

fn check_size(width: u32, height: u32) -> Result<()> {
    if u64::from(width) * u64::from(height) > MAX_FRAME {
        return Err(WINCODEC_ERR_BADIMAGE.into());
    }
    Ok(())
}

/// Browsers treat delays too short to have been meant as a tenth of a second.
fn sane_delay(ms: u32) -> Duration {
    Duration::from_millis(if ms <= 10 { 100 } else { ms as u64 })
}

/// The rows of `area` that lie on the canvas, as (canvas byte range, row within the area).
fn visible_rows(
    canvas: &Pixels,
    area: Area,
) -> impl Iterator<Item = (std::ops::Range<usize>, usize)> + use<> {
    let (cw, ch) = (canvas.width as usize, canvas.height as usize);
    let width = area.width.min(cw.saturating_sub(area.x));
    let height = if width == 0 {
        0
    } else {
        area.height.min(ch.saturating_sub(area.y))
    };
    (0..height).map(move |row| {
        let start = ((area.y + row) * cw + area.x) * 4;
        (start..start + width * 4, row)
    })
}

fn clear(canvas: &mut Pixels, area: Area) {
    for (range, _) in visible_rows(canvas, area) {
        canvas.data[range].fill(0);
    }
}

fn draw_over(canvas: &mut Pixels, frame: &Pixels, area: Area) {
    for (range, row) in visible_rows(canvas, area) {
        let source = &frame.data[row * area.width * 4..];
        let row = canvas.data[range].as_chunks_mut::<4>().0;
        for (to, from) in row.iter_mut().zip(source.as_chunks::<4>().0) {
            if from[3] != 0 {
                to.copy_from_slice(from);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_are_clipped_to_the_canvas_and_keep_what_is_under_transparency() {
        let mut canvas = Pixels {
            width: 3,
            height: 2,
            data: vec![1; 24],
        };
        let mut data = vec![9; 16];
        data[..4].fill(0);
        let frame = Pixels {
            width: 2,
            height: 2,
            data,
        };
        let area = Area {
            x: 1,
            y: 1,
            width: 2,
            height: 2,
        };
        draw_over(&mut canvas, &frame, area);
        assert_eq!(canvas.data[16..], [1, 1, 1, 1, 9, 9, 9, 9]);
        clear(&mut canvas, area);
        assert_eq!(canvas.data[12..], [1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0]);
    }

    #[test]
    fn a_frame_beside_the_canvas_changes_nothing() {
        let mut canvas = Pixels {
            width: 3,
            height: 2,
            data: vec![1; 24],
        };
        let frame = Pixels {
            width: 1,
            height: 2,
            data: vec![9; 8],
        };
        for (x, y) in [(7, 1), (3, 0), (0, 2)] {
            draw_over(
                &mut canvas,
                &frame,
                Area {
                    x,
                    y,
                    width: 1,
                    height: 2,
                },
            );
        }
        assert_eq!(canvas.data, [1; 24]);
    }

    #[test]
    fn very_short_delays_are_slowed_down() {
        assert_eq!(sane_delay(0), Duration::from_millis(100));
        assert_eq!(sane_delay(40), Duration::from_millis(40));
    }
}
