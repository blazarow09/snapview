//! Embedded colour profiles to sRGB.

use crate::parallel;
use moxcms::{ColorProfile, Layout, Transform8BitExecutor, TransformOptions};
use pixels::Pixels;
use std::sync::Arc;

pub enum Profile {
    Icc(Vec<u8>),
    AdobeRgb,
}

pub struct Converter(Arc<Transform8BitExecutor>);

impl Converter {
    /// `None` when the profile is unusable or already is sRGB for all practical purposes.
    pub fn to_srgb(from: Profile) -> Option<Self> {
        let source = match from {
            Profile::Icc(bytes) => ColorProfile::new_from_slice(&bytes).ok()?,
            Profile::AdobeRgb => ColorProfile::new_adobe_rgb(),
        };
        let transform = source
            .create_transform_8bit(
                Layout::Rgba,
                &ColorProfile::new_srgb(),
                Layout::Rgba,
                TransformOptions::default(),
            )
            .ok()?;
        let converter = Self(transform);
        converter.changes_colours().then_some(converter)
    }

    fn changes_colours(&self) -> bool {
        const LEVELS: [u8; 6] = [0, 51, 102, 153, 204, 255];
        let samples: Vec<u8> = LEVELS
            .iter()
            .flat_map(|&r| {
                LEVELS
                    .iter()
                    .flat_map(move |&g| LEVELS.map(|b| [r, g, b, 255]))
            })
            .flatten()
            .collect();
        let mut converted = vec![0; samples.len()];
        self.0.transform(&samples, &mut converted).is_ok()
            && samples
                .iter()
                .zip(&converted)
                .any(|(a, b)| a.abs_diff(*b) > 2)
    }

    /// Straight-alpha BGRA in place.
    pub fn apply(&self, pixels: &mut Pixels) {
        let row_bytes = pixels.width as usize * 4;
        parallel::rows(&mut pixels.data, row_bytes, |_, band| {
            let mut rgba = vec![0; row_bytes];
            for row in band.chunks_exact_mut(row_bytes) {
                swap_red_blue(row);
                if self.0.transform(row, &mut rgba).is_ok() {
                    row.copy_from_slice(&rgba);
                }
                swap_red_blue(row);
            }
        });
    }
}

fn swap_red_blue(row: &mut [u8]) {
    row.as_chunks_mut::<4>()
        .0
        .iter_mut()
        .for_each(|px| px.swap(0, 2));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn srgb_is_left_alone_and_wide_gamuts_are_converted() {
        let icc = |p: ColorProfile| Profile::Icc(p.encode().unwrap());
        assert!(Converter::to_srgb(icc(ColorProfile::new_srgb())).is_none());
        assert!(Converter::to_srgb(Profile::Icc(b"junk".to_vec())).is_none());

        let p3 = Converter::to_srgb(icc(ColorProfile::new_display_p3())).unwrap();
        let mut px = Pixels {
            width: 1,
            height: 1,
            data: vec![60, 60, 200, 128],
        };
        p3.apply(&mut px);
        assert!(
            px.data[2] > 205 && px.data[0] < 60,
            "P3 red is stronger in sRGB: {:?}",
            px.data
        );
        assert_eq!(px.data[3], 128);
    }
}
