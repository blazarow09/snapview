//! Conversion between sRGB values and linear light.

use std::sync::OnceLock;

pub fn to_linear(v: f32) -> f32 {
    if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}

pub fn from_linear(v: f32) -> f32 {
    if v <= 0.0031308 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }
}

/// Linear light of every byte value.
pub fn linear_bytes() -> &'static [f32; 256] {
    static TABLE: OnceLock<[f32; 256]> = OnceLock::new();
    TABLE.get_or_init(|| std::array::from_fn(|i| to_linear(i as f32 / 255.0)))
}

/// `from_linear` by table, exact to a fraction of a byte step: the entries are spaced evenly in the square root.
pub fn from_linear_fast(v: f32) -> f32 {
    const SIZE: usize = 2048;
    static TABLE: OnceLock<Vec<f32>> = OnceLock::new();
    let table = TABLE.get_or_init(|| (0..=SIZE + 1).map(|i| from_linear((i as f32 / SIZE as f32).powi(2))).collect());
    let at = v.clamp(0.0, 1.0).sqrt() * SIZE as f32;
    let i = at as usize;
    table[i] + (table[i + 1] - table[i]) * (at - i as f32)
}
