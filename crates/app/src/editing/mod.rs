//! What edit mode does to an image, without window or drawing.

pub mod crop;
pub mod geometry;
pub mod history;
pub mod preview;

use edit::{Adjust, Filter};

/// Shape of the crop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Aspect {
    Free,
    Original,
    Square,
    FourThree,
    ThreeTwo,
    SixteenNine,
}

impl Aspect {
    pub const ALL: [Aspect; 6] = [
        Aspect::Free,
        Aspect::Original,
        Aspect::Square,
        Aspect::FourThree,
        Aspect::ThreeTwo,
        Aspect::SixteenNine,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Aspect::Free => "Free",
            Aspect::Original => "Original",
            Aspect::Square => "1:1",
            Aspect::FourThree => "4:3",
            Aspect::ThreeTwo => "3:2",
            Aspect::SixteenNine => "16:9",
        }
    }

    /// Width divided by height. `image` is the uncropped size.
    pub fn ratio(self, image: (f32, f32), upright: bool) -> Option<f32> {
        let wide = match self {
            Aspect::Free => return None,
            Aspect::Original => (image.0 / image.1).max(image.1 / image.0),
            Aspect::Square => 1.0,
            Aspect::FourThree => 4.0 / 3.0,
            Aspect::ThreeTwo => 3.0 / 2.0,
            Aspect::SixteenNine => 16.0 / 9.0,
        };
        Some(if upright { 1.0 / wide } else { wide })
    }
}

type Pick = fn(&mut Adjust) -> &mut f32;

pub const ADJUSTMENTS: [(&str, Pick); 10] = [
    ("Exposure", |a| &mut a.exposure),
    ("Brightness", |a| &mut a.brightness),
    ("Contrast", |a| &mut a.contrast),
    ("Highlights", |a| &mut a.highlights),
    ("Shadows", |a| &mut a.shadows),
    ("Vignette", |a| &mut a.vignette),
    ("Saturation", |a| &mut a.saturation),
    ("Warmth", |a| &mut a.warmth),
    ("Tint", |a| &mut a.tint),
    ("Sharpness", |a| &mut a.sharpness),
];

pub const FILTERS: [(&str, Filter); 11] = [
    ("Original", Filter::None),
    ("Punch", Filter::Punch),
    ("Golden", Filter::Golden),
    ("Radiate", Filter::Radiate),
    ("Warm contrast", Filter::WarmContrast),
    ("Calm", Filter::Calm),
    ("Cool light", Filter::CoolLight),
    ("Vivid cool", Filter::VividCool),
    ("Dramatic cool", Filter::DramaticCool),
    ("Black & white", Filter::BlackWhite),
    ("Sepia", Filter::Sepia),
];

/// Pen colours as RGB.
pub const INKS: [(&str, u32); 8] = [
    ("Red", 0xe81123),
    ("Orange", 0xff8c00),
    ("Yellow", 0xffde00),
    ("Green", 0x16c60c),
    ("Blue", 0x0078d7),
    ("Purple", 0x886ce4),
    ("Black", 0x000000),
    ("White", 0xffffff),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_adjustment_has_its_own_slider() {
        let mut adjust = Adjust::default();
        for (i, (_, pick)) in ADJUSTMENTS.iter().enumerate() {
            assert_eq!(*pick(&mut adjust), 0.0, "used twice");
            *pick(&mut adjust) = i as f32 + 1.0;
        }
        let Adjust {
            brightness,
            exposure,
            contrast,
            highlights,
            shadows,
            ..
        } = adjust;
        let Adjust {
            vignette,
            saturation,
            warmth,
            tint,
            sharpness,
            ..
        } = adjust;
        let all = [
            brightness, exposure, contrast, highlights, shadows, vignette, saturation, warmth,
            tint, sharpness,
        ];
        assert!(all.iter().all(|&v| v != 0.0));
    }

    #[test]
    fn shapes_can_stand_upright() {
        assert_eq!(Aspect::FourThree.ratio((300.0, 100.0), true), Some(0.75));
        assert_eq!(Aspect::Original.ratio((100.0, 200.0), true), Some(0.5));
        assert_eq!(Aspect::Original.ratio((100.0, 200.0), false), Some(2.0));
        assert_eq!(Aspect::Free.ratio((1.0, 1.0), true), None);
    }
}
