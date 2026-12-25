//! Prints how long things take; the limits only catch disasters, as test machines are busy.
//! `cargo test --release -p edit --test timing -- --nocapture`

mod common;

use common::{Folder, picture};
use edit::{Adjust, Edits, Filter, apply, resize, save};
use pixels::Pixels;
use std::time::Instant;

fn photo(width: u32, height: u32) -> Pixels {
    picture(width, height, |x, y| {
        let noise = (x.wrapping_mul(2_654_435_761) ^ y.wrapping_mul(1_597_334_677)) >> 28;
        [(x * 200 / width + noise) as u8, (y * 200 / height + noise) as u8, ((x + y) / 24 % 230 + noise) as u8, 255]
    })
}

fn best(runs: u32, mut work: impl FnMut()) -> f64 {
    let time = |_| {
        let start = Instant::now();
        work();
        start.elapsed().as_secs_f64() * 1000.0
    };
    (0..runs).map(time).fold(f64::MAX, f64::min)
}

#[test]
fn timing() {
    let sliders = Adjust {
        brightness: 0.2,
        exposure: 0.2,
        contrast: 0.3,
        highlights: -0.4,
        shadows: 0.4,
        vignette: 0.3,
        saturation: 0.2,
        warmth: 0.2,
        tint: 0.1,
        sharpness: 0.0,
    };
    let plain = Edits::default();
    let cases = [
        ("exposure", Edits { adjust: Adjust { exposure: 0.4, ..Adjust::default() }, ..plain.clone() }),
        ("nine sliders", Edits { adjust: sliders, ..plain.clone() }),
        ("+ sharpness", Edits { adjust: Adjust { sharpness: 0.5, ..sliders }, ..plain.clone() }),
        ("+ filter", Edits { adjust: Adjust { sharpness: 0.5, ..sliders }, filter: Filter::Golden, ..plain.clone() }),
        ("straighten", Edits { straighten: 3.0, ..plain }),
    ];
    let limit = if cfg!(debug_assertions) { 60_000.0 } else { 3000.0 };
    for (width, height) in [(2560, 1440), (6000, 4000)] {
        let image = photo(width, height);
        // Unoptimised code needs seconds for each of these.
        let runs = if cfg!(debug_assertions) { 1 } else { 6 };
        for (name, edits) in &cases {
            let ms = best(runs, || drop(apply(&image, edits)));
            println!("{width}x{height} {name}: {ms:.1} ms");
            assert!(ms < limit);
        }
        println!("{width}x{height} resize to half: {:.1} ms", best(runs, || drop(resize(&image, width / 2, height / 2))));
    }
    let folder = Folder::new("timing");
    let image = photo(6000, 4000);
    for extension in ["jpg", "png", "tif", "bmp", "gif", "webp"] {
        let path = folder.file(&format!("photo.{extension}"));
        let ms = best(1, || save(&image, &path, 0.92, None).unwrap());
        println!("6000x4000 save {extension}: {ms:.0} ms");
        assert!(ms < 60_000.0);
    }
}
