//! Geometry, colour and strokes, checked on small images where the right answer is known.

mod common;

use common::{difference, picture, pixel};
use edit::{Adjust, Edits, Filter, Stroke, apply, output_size};
use pixels::Pixels;

const FILTERS: [Filter; 10] = [
    Filter::Punch,
    Filter::Golden,
    Filter::Radiate,
    Filter::WarmContrast,
    Filter::Calm,
    Filter::CoolLight,
    Filter::VividCool,
    Filter::DramaticCool,
    Filter::BlackWhite,
    Filter::Sepia,
];

/// One letter per pixel, so that expected results can be written down.
fn letters(rows: &[&str]) -> Pixels {
    let at = |x: u32, y: u32| rows[y as usize].as_bytes()[x as usize];
    picture(rows[0].len() as u32, rows.len() as u32, |x, y| [at(x, y), 0, 0, 255])
}

fn spell(image: &Pixels) -> Vec<String> {
    let line = |y| (0..image.width).map(|x| char::from(pixel(image, x, y)[0])).collect();
    (0..image.height).map(line).collect()
}

fn grey(value: u8) -> Pixels {
    picture(33, 21, |_, _| [value, value, value, 255])
}

/// Middle of the image, away from any vignette.
fn centre(image: &Pixels) -> [u8; 4] {
    pixel(image, image.width / 2, image.height / 2)
}

fn adjusted(image: &Pixels, change: impl Fn(&mut Adjust)) -> Pixels {
    let mut edits = Edits::default();
    change(&mut edits.adjust);
    apply(image, &edits)
}

type Slider = (&'static str, fn(&mut Adjust, f32));
const SLIDERS: [Slider; 10] = [
    ("brightness", |a, v| a.brightness = v),
    ("exposure", |a, v| a.exposure = v),
    ("contrast", |a, v| a.contrast = v),
    ("highlights", |a, v| a.highlights = v),
    ("shadows", |a, v| a.shadows = v),
    ("vignette", |a, v| a.vignette = v),
    ("saturation", |a, v| a.saturation = v),
    ("warmth", |a, v| a.warmth = v),
    ("tint", |a, v| a.tint = v),
    ("sharpness", |a, v| a.sharpness = v),
];

/// Every colour of a coarse cube at several opacities, premultiplied.
fn colours() -> Pixels {
    let level = |i: u32| (i * 51) as f32 / 255.0;
    picture(36, 24, |x, y| {
        let alpha = [255.0, 170.0, 40.0, 0.0][(y / 6) as usize];
        let channel = |v: f32| (v * alpha + 0.5) as u8;
        [channel(level(x % 6)), channel(level(y % 6)), channel(level(x / 6)), alpha as u8]
    })
}

#[test]
fn default_edits_change_nothing() {
    assert_eq!(apply(&colours(), &Edits::default()), colours());
}

#[test]
fn quarter_turns_are_clockwise_and_flips_come_after() {
    let image = letters(&["abc", "def"]);
    let turned =
        |quarter_turns, flip_h, flip_v| spell(&apply(&image, &Edits { quarter_turns, flip_h, flip_v, ..Edits::default() }));
    assert_eq!(turned(1, false, false), ["da", "eb", "fc"]);
    assert_eq!(turned(2, false, false), ["fed", "cba"]);
    assert_eq!(turned(3, false, false), ["cf", "be", "ad"]);
    assert_eq!(turned(0, true, false), ["cba", "fed"]);
    assert_eq!(turned(0, false, true), ["def", "abc"]);
    assert_eq!(turned(1, true, false), ["ad", "be", "cf"]);
    assert_eq!(turned(1, false, true), ["fc", "eb", "da"]);
    assert_eq!(turned(3, true, true), ["da", "eb", "fc"]);
}

#[test]
fn turning_large_images_moves_every_pixel() {
    let image = picture(301, 170, |x, y| [x as u8, y as u8, (x / 256) as u8, 255]);
    let turned = apply(&image, &Edits { quarter_turns: 1, ..Edits::default() });
    assert_eq!((turned.width, turned.height), (170, 301));
    for y in 0..301 {
        for x in 0..170 {
            assert_eq!(pixel(&turned, x, y), pixel(&image, y, 169 - x));
        }
    }
}

#[test]
fn crop_is_measured_on_the_turned_image() {
    let image = letters(&["abcd", "efgh"]);
    let crop = Some([0.5, 0.25, 0.5, 0.5]);
    assert_eq!(spell(&apply(&image, &Edits { crop, quarter_turns: 1, ..Edits::default() })), ["b", "c"]);
    let everything = Edits { crop: Some([0.0, 0.0, 1.0, 1.0]), ..Edits::default() };
    assert_eq!(apply(&image, &everything), image);
}

#[test]
fn careless_crops_still_give_an_image() {
    for crop in [[0.0; 4], [1.0, 1.0, 1.0, 1.0], [-1.0, 0.5, 9.0, 9.0], [0.999, 0.0, 0.0001, 1.0], [f32::NAN; 4]] {
        let result = apply(&grey(90), &Edits { crop: Some(crop), ..Edits::default() });
        assert!(result.width > 0 && result.height > 0, "{crop:?}");
        assert_eq!(result.data.len() as u32, result.width * result.height * 4);
    }
}

#[test]
fn output_size_predicts_the_result() {
    let image = picture(97, 41, |_, _| [9, 9, 9, 255]);
    for straighten in [0.0, -0.3, 7.5, 45.0] {
        for quarter_turns in 0..4 {
            for crop in [None, Some([0.1, 0.33, 0.47, 0.5])] {
                let edits = Edits { straighten, quarter_turns, crop, ..Edits::default() };
                let result = apply(&image, &edits);
                assert_eq!((result.width, result.height), output_size((97, 41), &edits), "{edits:?}");
            }
        }
    }
}

#[test]
fn straightening_leaves_no_empty_corners_and_keeps_the_shape() {
    let image = picture(300, 200, |_, _| [40, 90, 200, 255]);
    for straighten in [-45.0, -12.0, -0.5, 3.0, 30.0, 45.0] {
        let result = apply(&image, &Edits { straighten, ..Edits::default() });
        assert!(result.data.as_chunks::<4>().0.iter().all(|p| *p == [40, 90, 200, 255]), "{straighten}");
        let shape = result.width as f32 / result.height as f32;
        assert!((shape - 1.5).abs() < 0.03, "{straighten}: {}x{}", result.width, result.height);
    }
}

#[test]
fn straightening_turns_clockwise() {
    // A dark horizon on white: turned clockwise its right end goes down.
    let image = picture(400, 300, |_, y| if (145..155).contains(&y) { [0, 0, 0, 255] } else { [255; 4] });
    let result = apply(&image, &Edits { straighten: 10.0, ..Edits::default() });
    let height_at = |x: u32| {
        let dark = |y: &u32| pixel(&result, x, *y)[0] < 128;
        let rows: Vec<u32> = (0..result.height).filter(dark).collect();
        rows.iter().sum::<u32>() as f32 / rows.len() as f32
    };
    let slope = (height_at(result.width - 20) - height_at(20)) / (result.width - 40) as f32;
    assert!((slope - 10f32.to_radians().tan()).abs() < 0.01, "{slope}");
}

#[test]
fn straightening_a_transparent_image_keeps_colours_valid() {
    let image = picture(60, 60, |x, y| if (x / 7 + y / 7) % 2 == 0 { [0; 4] } else { [0, 128, 255, 255] });
    let result = apply(&image, &Edits { straighten: 17.0, ..Edits::default() });
    assert!(result.data.as_chunks::<4>().0.iter().all(|p| p[..3].iter().all(|c| *c <= p[3])));
}

#[test]
fn sliders_never_touch_alpha_or_break_premultiplication() {
    let image = colours();
    for (name, set) in SLIDERS {
        for value in [-1.0, -0.4, 0.4, 1.0, 99.0, f32::NAN] {
            let result = adjusted(&image, |a| set(a, value));
            for (before, after) in image.data.as_chunks::<4>().0.iter().zip(result.data.as_chunks::<4>().0) {
                assert_eq!(before[3], after[3], "{name} {value}");
                assert!(after[..3].iter().all(|c| *c <= after[3]), "{name} {value}: {after:?}");
            }
        }
    }
}

#[test]
fn see_through_pixels_get_the_same_colour_as_solid_ones() {
    let solid = picture(8, 8, |_, _| [60, 120, 200, 255]);
    let faint = picture(8, 8, |_, _| [30, 60, 100, 128]);
    let settings = Adjust { exposure: 0.3, contrast: 0.4, saturation: 0.5, warmth: -0.3, ..Adjust::default() };
    for filter in FILTERS.into_iter().chain([Filter::None]) {
        let edits = Edits { adjust: settings, filter, ..Edits::default() };
        let (solid, faint) = (centre(&apply(&solid, &edits)), centre(&apply(&faint, &edits)));
        for c in 0..3 {
            let half = f32::from(solid[c]) * 128.0 / 255.0;
            assert!((half - f32::from(faint[c])).abs() < 2.0, "{filter:?}: {solid:?} {faint:?}");
        }
    }
}

#[test]
fn a_little_of_any_slider_is_a_small_change() {
    for (name, set) in SLIDERS {
        for value in [-0.01, 0.01] {
            let change = difference(&colours(), &adjusted(&colours(), |a| set(a, value)));
            assert!(change <= 6, "{name} {value} changes a channel by {change}");
        }
    }
}

#[test]
fn tone_sliders_keep_the_order_of_greys() {
    let ramp = picture(256, 3, |x, _| [x as u8, x as u8, x as u8, 255]);
    for (name, set) in &SLIDERS[..5] {
        for value in [-1.0, -0.5, 0.5, 1.0] {
            let result = adjusted(&ramp, |a| set(a, value));
            let row: Vec<[u8; 4]> = (0..256).map(|x| pixel(&result, x, 1)).collect();
            assert!(row.iter().all(|p| p[0] == p[1] && p[1] == p[2]), "{name} {value} colours greys");
            assert!(row.is_sorted_by_key(|p| p[0]), "{name} {value} is not monotonic");
        }
    }
}

#[test]
fn brightening_does_not_burn_out_highlights() {
    let ramp = picture(256, 3, |x, _| [x as u8, x as u8, x as u8, 255]);
    for (name, set) in &SLIDERS[..2] {
        let result = adjusted(&ramp, |a| set(a, 0.5));
        let white = (0..256).filter(|&x| pixel(&result, x, 1)[0] == 255).count();
        assert!(white < 12, "{name}: {white} greys became white");
        assert!(pixel(&result, 100, 1)[0] > 120, "{name} barely brightens");
    }
}

#[test]
fn sliders_do_what_they_say() {
    let value = |image: &Pixels| i32::from(centre(image)[0]);
    let change =
        |from: u8, set: fn(&mut Adjust, f32), amount| value(&adjusted(&grey(from), |a| set(a, amount))) - i32::from(from);
    let slider = |name| SLIDERS.iter().find(|s| s.0 == name).unwrap().1;

    for name in ["brightness", "exposure"] {
        assert!(change(110, slider(name), 0.5) > 15 && change(110, slider(name), -0.5) < -15, "{name}");
    }
    let contrast = slider("contrast");
    assert!(change(50, contrast, 0.5) < -5 && change(200, contrast, 0.5) > 5);
    assert!(change(50, contrast, -0.5) > 5 && change(200, contrast, -0.5) < -5);
    // Each works on its own end of the scale.
    let (shadows, highlights) = (slider("shadows"), slider("highlights"));
    assert!(change(50, shadows, 0.7) > 15 && change(230, shadows, 0.7).abs() < 6);
    assert!(change(210, highlights, -0.7) < -15 && change(40, highlights, -0.7).abs() < 6);

    let [b, _, r, _] = centre(&adjusted(&grey(128), |a| a.warmth = 0.6));
    assert!(r > b + 15);
    let [b, _, r, _] = centre(&adjusted(&grey(128), |a| a.warmth = -0.6));
    assert!(b > r + 15);
    let [b, g, r, _] = centre(&adjusted(&grey(128), |a| a.tint = 0.6));
    assert!(r.midpoint(b) > g + 8, "{b} {g} {r}");

    let muted = picture(9, 9, |_, _| [90, 110, 160, 255]);
    let spread = |p: [u8; 4]| p[..3].iter().max().unwrap() - p[..3].iter().min().unwrap();
    assert!(spread(centre(&adjusted(&muted, |a| a.saturation = 0.6))) > 85);
    assert!(spread(centre(&adjusted(&muted, |a| a.saturation = -1.0))) <= 1);
}

#[test]
fn vignette_only_affects_the_edges() {
    let image = picture(200, 120, |_, _| [128, 128, 128, 255]);
    let (dark, light) = (adjusted(&image, |a| a.vignette = 0.8), adjusted(&image, |a| a.vignette = -0.8));
    assert!(pixel(&dark, 0, 0)[0] < 90 && pixel(&light, 0, 0)[0] > 150);
    assert_eq!((centre(&dark)[0], centre(&light)[0]), (128, 128));
    assert!(pixel(&dark, 199, 119)[0].abs_diff(pixel(&dark, 0, 0)[0]) <= 1);
}

#[test]
fn sharpness_changes_edges_and_leaves_flat_areas() {
    let image = picture(64, 32, |x, _| if x < 32 { [90, 90, 90, 255] } else { [160, 160, 160, 255] });
    let step = |image: &Pixels| i32::from(pixel(image, 32, 16)[0]) - i32::from(pixel(image, 31, 16)[0]);
    let (sharp, soft) = (adjusted(&image, |a| a.sharpness = 0.8), adjusted(&image, |a| a.sharpness = -0.8));
    assert!(step(&sharp) > 80 && step(&soft) < 55, "{} {}", step(&sharp), step(&soft));
    for result in [sharp, soft] {
        assert!(pixel(&result, 2, 16)[0].abs_diff(90) <= 1 && pixel(&result, 61, 16)[0].abs_diff(160) <= 1);
    }
}

#[test]
fn filters_look_like_their_names() {
    let filtered = |image: &Pixels, filter| apply(image, &Edits { filter, ..Edits::default() });
    let warmth = |filter| {
        let [b, _, r, _] = centre(&filtered(&grey(128), filter));
        i32::from(r) - i32::from(b)
    };
    for filter in [Filter::Golden, Filter::WarmContrast, Filter::Sepia] {
        assert!(warmth(filter) > 12, "{filter:?} is not warm");
    }
    for filter in [Filter::CoolLight, Filter::VividCool, Filter::DramaticCool] {
        assert!(warmth(filter) < -12, "{filter:?} is not cool");
    }
    assert!(filtered(&colours(), Filter::BlackWhite).data.as_chunks::<4>().0.iter().all(|p| p[0].abs_diff(p[2]) <= 1));
    for filter in FILTERS {
        assert!(difference(&colours(), &filtered(&colours(), filter)) > 10, "{filter:?} does nothing");
        assert!(filtered(&colours(), filter).data.as_chunks::<4>().0.iter().all(|p| p[..3].iter().all(|c| *c <= p[3])));
    }
}

#[test]
fn smooth_gradients_stay_smooth() {
    let sky = picture(1024, 2, |x, _| [(120 + x / 16) as u8, (90 + x / 20) as u8, (60 + x / 24) as u8, 255]);
    let edits = Edits { adjust: Adjust { exposure: 0.3, shadows: 0.4, ..Adjust::default() }, ..Edits::default() };
    for filter in FILTERS {
        let result = apply(&sky, &Edits { filter, ..edits.clone() });
        let biggest = (1..1024)
            .flat_map(|x| (0..3).map(move |c| (x, c)))
            .map(|(x, c)| pixel(&result, x, 0)[c].abs_diff(pixel(&result, x - 1, 0)[c]));
        let biggest = biggest.max().unwrap();
        assert!(biggest <= 4, "{filter:?} jumps by {biggest}");
    }
}

fn drawn(image: &Pixels, strokes: Vec<Stroke>) -> Pixels {
    apply(image, &Edits { strokes, ..Edits::default() })
}

const RED: [u8; 4] = [255, 0, 0, 255];
const MARKER: [u8; 4] = [255, 255, 0, 100];

#[test]
fn a_stroke_covers_its_width_with_smooth_edges() {
    let result = drawn(&grey(255), vec![Stroke { points: vec![[5.0, 10.0], [25.0, 10.0]], width: 4.5, color: RED }]);
    let column: Vec<u8> = (0..21).map(|y| pixel(&result, 15, y)[0]).collect();
    let covered: f32 = column.iter().map(|v| 1.0 - f32::from(*v) / 255.0).sum();
    assert!((covered - 4.5).abs() < 0.1, "{covered}");
    assert!(column.iter().any(|v| (30..225).contains(v)), "the edge is hard");
    assert_eq!(pixel(&result, 15, 10), [0, 0, 255, 255]);
    assert_eq!(pixel(&result, 30, 10), [255; 4]);
}

#[test]
fn a_tap_draws_a_dot_and_strokes_may_leave_the_image() {
    let dot = drawn(&grey(255), vec![Stroke { points: vec![[16.5, 10.5]], width: 6.0, color: RED }]);
    assert_eq!(pixel(&dot, 16, 10), [0, 0, 255, 255]);
    assert_eq!(pixel(&dot, 22, 10), [255; 4]);
    let points = vec![[-500.0, 10.0], [900.0, 10.0], [f32::NAN, 3.0], [900.0, -4000.0]];
    assert_eq!(centre(&drawn(&grey(255), vec![Stroke { points, width: 3.0, color: RED }])), [0, 0, 255, 255]);
    for points in [vec![], vec![[-90.0, -90.0]]] {
        assert_eq!(drawn(&grey(255), vec![Stroke { points, width: 3.0, color: RED }]), grey(255));
    }
}

#[test]
fn a_highlighter_keeps_text_readable_and_is_even() {
    let back_and_forth = vec![[4.0, 10.0], [28.0, 10.0], [4.0, 10.5], [28.0, 10.0]];
    let result = drawn(&grey(255), vec![Stroke { points: back_and_forth, width: 8.0, color: MARKER }]);
    assert_eq!(pixel(&result, 16, 10), pixel(&result, 28, 10));
    let [b, g, r, a] = pixel(&result, 16, 10);
    assert!((150..160).contains(&b) && g == 255 && r == 255 && a == 255);
}

#[test]
fn strokes_on_transparency_are_premultiplied() {
    let empty = picture(20, 20, |_, _| [0; 4]);
    let result = drawn(&empty, vec![Stroke { points: vec![[10.0, 10.0]], width: 9.0, color: MARKER }]);
    assert_eq!(pixel(&result, 10, 10), [0, 100, 100, 100]);
    assert_eq!(pixel(&result, 0, 0), [0; 4]);
}

#[test]
fn stroke_points_are_pixels_of_the_cropped_image() {
    let strokes = vec![Stroke { points: vec![[2.5, 3.5]], width: 1.0, color: RED }];
    let edits = Edits { crop: Some([0.5, 0.5, 0.5, 0.5]), strokes, ..Edits::default() };
    let result = apply(&picture(20, 20, |_, _| [255; 4]), &edits);
    assert!(pixel(&result, 2, 3)[0] < 60 && pixel(&result, 7, 7) == [255; 4]);
}

#[test]
fn empty_and_tiny_images_are_fine() {
    let edits = Edits {
        quarter_turns: 1,
        straighten: 12.0,
        adjust: Adjust { sharpness: 1.0, vignette: 1.0, ..Adjust::default() },
        filter: Filter::DramaticCool,
        strokes: vec![Stroke { points: vec![[0.0, 0.0]], width: 3.0, color: RED }],
        ..Edits::default()
    };
    assert_eq!(apply(&picture(0, 0, |_, _| [0; 4]), &edits).data.len(), 0);
    for (width, height) in [(1, 1), (1, 40), (40, 1), (2, 3)] {
        let result = apply(&picture(width, height, |_, _| [100, 100, 100, 255]), &edits);
        assert_eq!(result.data.len() as u32, result.width * result.height * 4);
        assert!(!result.data.is_empty());
    }
}
