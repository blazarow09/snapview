//! Light and colour adjustments, compiled into curves and applied in floating point with a single rounding.

use crate::srgb;

/// Every setting of one pass over the colours. Fields are -1..=1 with 0 neutral unless noted.
#[derive(Clone, Copy, Default)]
pub struct Look {
    pub exposure: f32,
    pub warmth: f32,
    pub tint: f32,
    pub brightness: f32,
    pub contrast: f32,
    pub highlights: f32,
    pub shadows: f32,
    pub saturation: f32,
    pub vignette: f32,
    /// Colour added to the darker and to the lighter middle tones.
    pub dark_tone: [f32; 3],
    pub light_tone: [f32; 3],
    /// How far black is lifted, for a faded print.
    pub fade: f32,
    /// How much of each channel white loses.
    pub paper: [f32; 3],
}

/// Curve entries per byte value, so that bytes fall exactly on an entry.
const STEPS: usize = 4;
const CURVE: usize = 255 * STEPS;

/// Colours are worked on in groups of this many pixels.
pub const LANES: usize = 32;
type Lane = [f32; LANES];

/// sRGB values 0..=1, one array per channel.
pub struct Batch {
    pub rgb: [Lane; 3],
}

pub struct Grade {
    look: Look,
    curves: Option<[Vec<f32>; 3]>,
    lift: f32,
    fall: f32,
    toned: bool,
}

impl Grade {
    pub fn new(look: Look) -> Grade {
        let curved = [look.exposure, look.warmth, look.tint, look.brightness, look.contrast].iter().any(|&v| v != 0.0);
        let strength = |v: f32, up: f32, down: f32| if v > 0.0 { v * up } else { v * down };
        Grade {
            curves: curved.then(|| channel_gains(&look).map(|gain| curve(gain, &look))),
            lift: strength(look.shadows, 1.8, 0.9),
            fall: strength(look.highlights, 0.9, 1.6),
            toned: look.dark_tone != [0.0; 3] || look.light_tone != [0.0; 3] || look.paper != [0.0; 3] || look.fade != 0.0,
            look,
        }
    }

    /// `detail` is added to the brightness; `corners` runs from 0 in the middle of the image to 1 in its corners.
    pub fn apply(&self, batch: &mut Batch, detail: Option<&Lane>, corners: &Lane) {
        if let Some(curves) = &self.curves {
            batch.rgb.iter_mut().zip(curves).for_each(|(lane, curve)| lane.iter_mut().for_each(|v| *v = look_up(curve, *v)));
        }
        let [r, g, b] = &mut batch.rgb;
        let look = &self.look;
        for i in 0..LANES {
            let mut rgb = [r[i], g[i], b[i]];
            let mut y = luma(rgb);
            if self.lift != 0.0 || self.fall != 0.0 {
                let toned = y + self.lift * y * (1.0 - y).powi(3) + self.fall * (1.0 - y) * y * y * y;
                let ratio = toned / y.max(1e-5);
                rgb = rgb.map(|v| v * ratio);
                y = toned;
            }
            if look.saturation != 0.0 {
                let vivid = rgb[0].max(rgb[1]).max(rgb[2]) - rgb[0].min(rgb[1]).min(rgb[2]);
                // Pale colours gain more than ones that are strong already.
                let boost = if look.saturation > 0.0 { look.saturation * (1.2 - 0.7 * vivid) } else { look.saturation };
                rgb = rgb.map(|v| v + (v - y) * boost);
            }
            if let Some(detail) = detail {
                let sharp = (y + detail[i]).clamp(0.0, 1.0);
                rgb = rgb.map(|v| v + sharp - y);
                y = sharp;
            }
            rgb = into_gamut(rgb, y);
            if self.toned {
                let middle = 4.0 * y * (1.0 - y);
                for (c, v) in rgb.iter_mut().enumerate() {
                    *v += middle * ((1.0 - y) * look.dark_tone[c] + y * look.light_tone[c]);
                    *v = look.fade + *v * (1.0 - look.fade - look.paper[c]);
                }
            }
            if look.vignette > 0.0 {
                let light = 1.0 - 0.8 * look.vignette * corners[i];
                rgb = rgb.map(|v| v * light);
            } else if look.vignette < 0.0 {
                let light = -0.7 * look.vignette * corners[i];
                rgb = rgb.map(|v| v + (1.0 - v) * light);
            }
            [r[i], g[i], b[i]] = rgb;
        }
    }
}

fn luma([r, g, b]: [f32; 3]) -> f32 {
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// Pulls a colour towards grey of the same brightness until it can be shown, instead of clipping one channel,
/// which would shift its hue.
fn into_gamut(rgb: [f32; 3], y: f32) -> [f32; 3] {
    let (high, low) = (rgb[0].max(rgb[1]).max(rgb[2]), rgb[0].min(rgb[1]).min(rgb[2]));
    let over = if high > 1.0 { (1.0 - y) / (high - y).max(1e-6) } else { 1.0 };
    let under = if low < 0.0 { y / (y - low).max(1e-6) } else { 1.0 };
    let keep = over.min(under);
    rgb.map(|v| y + (v - y) * keep)
}

/// Exposure and white balance as factors on linear light, leaving the brightness of grey to the exposure alone.
fn channel_gains(look: &Look) -> [f32; 3] {
    let warmth = look.warmth * 0.35;
    let tint = look.tint * 0.35;
    let gains = [(warmth + 0.5 * tint).exp2(), (0.1 * warmth - tint).exp2(), (0.5 * tint - 1.4 * warmth).exp2()];
    let level = luma(gains);
    gains.map(|gain| gain / level * (2.0 * look.exposure).exp2())
}

fn curve(gain: f32, look: &Look) -> Vec<f32> {
    let point = |i: usize| {
        let v = srgb::from_linear(expose(srgb::to_linear(i as f32 / CURVE as f32), gain));
        contrast(brighten(v, look.brightness), look.contrast)
    };
    // One spare entry lets the look-up read past the end.
    (0..=CURVE + 1).map(|i| point(i.min(CURVE))).collect()
}

fn look_up(curve: &[f32], v: f32) -> f32 {
    let at = v.clamp(0.0, 1.0) * CURVE as f32;
    let i = at as usize;
    curve[i] + (curve[i + 1] - curve[i]) * (at - i as f32)
}

/// Brightens linear light by `gain`, bending gently towards white where film would, so nothing burns out.
fn expose(light: f32, gain: f32) -> f32 {
    if gain <= 1.0 { light * gain } else { light * gain / (1.0 + (gain * gain - 1.0) * light * light).sqrt() }
}

/// Moves the middle tones and keeps black and white.
fn brighten(v: f32, amount: f32) -> f32 {
    v / (v + (-1.3 * amount).exp2() * (1.0 - v)).max(1e-6)
}

fn contrast(v: f32, amount: f32) -> f32 {
    if amount <= 0.0 {
        return 0.5 + (v - 0.5) * (1.0 + 0.7 * amount);
    }
    let half = |v: f32| 0.5 * (2.0 * v).powf(1.0 + 1.2 * amount);
    if v < 0.5 { half(v) } else { 1.0 - half(1.0 - v) }
}
