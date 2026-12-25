//! Resampling filters.

/// Sharp but free of visible ringing; exact at whole pixels.
pub fn catmull_rom(x: f32) -> f32 {
    let x = x.abs();
    if x < 1.0 {
        (1.5 * x - 2.5) * x * x + 1.0
    } else if x < 2.0 {
        ((-0.5 * x + 2.5) * x - 4.0) * x + 2.0
    } else {
        0.0
    }
}

pub fn lanczos3(x: f32) -> f32 {
    let x = x.abs();
    if x < 1e-4 {
        1.0
    } else if x < 3.0 {
        let a = std::f32::consts::PI * x;
        3.0 * a.sin() * (a / 3.0).sin() / (a * a)
    } else {
        0.0
    }
}
