mod common;

use common::{difference, picture, pixel};
use edit::resize;

#[test]
fn flat_colours_stay_exact_at_any_size() {
    let flat = |width, height| picture(width, height, |_, _| [30, 77, 140, 200]);
    for (width, height) in [(1, 1), (7, 90), (50, 40), (51, 39), (333, 5), (400, 320)] {
        let result = resize(&flat(50, 40), width, height);
        assert!(difference(&result, &flat(width, height)) <= 1, "{width}x{height}");
    }
}

#[test]
fn the_same_size_is_the_same_image() {
    let image = picture(31, 17, |x, y| [(x * 8) as u8, (y * 15) as u8, 99, 255]);
    assert_eq!(resize(&image, 31, 17), image);
}

#[test]
fn shrinking_averages_light() {
    // Half white and half black has the brightness of grey 188, not 128.
    let image = picture(256, 256, |x, y| if (x + y) % 2 == 0 { [255; 4] } else { [0, 0, 0, 255] });
    let value = pixel(&resize(&image, 32, 32), 16, 16)[0];
    assert!((185..=191).contains(&value), "{value}");
}

#[test]
fn shrinking_does_not_alias() {
    // Lines finer than the result can show must turn into even grey rather than a pattern.
    let image = picture(1000, 40, |x, _| if x % 3 == 0 { [0, 0, 0, 255] } else { [255; 4] });
    let result = resize(&image, 270, 11);
    let row: Vec<u8> = (10..260).map(|x| pixel(&result, x, 5)[0]).collect();
    assert!(row.iter().max().unwrap() - row.iter().min().unwrap() < 12);
}

#[test]
fn shapes_stay_where_they_are() {
    let image = picture(200, 100, |x, y| if x < 100 && y < 50 { [0, 0, 0, 255] } else { [255; 4] });
    for (width, height) in [(50, 25), (500, 250), (37, 61)] {
        let result = resize(&image, width, height);
        assert!(pixel(&result, width / 4, height / 4)[0] < 10);
        assert!(pixel(&result, width * 3 / 4, height / 4)[0] > 245);
        assert!(pixel(&result, width / 4, height * 3 / 4)[0] > 245);
    }
}

#[test]
fn hidden_colours_do_not_bleed_at_transparent_edges() {
    let image = picture(64, 64, |x, _| if x < 32 { [0, 0, 255, 255] } else { [0; 4] });
    for size in [24, 150] {
        let result = resize(&image, size, size);
        for p in result.data.as_chunks::<4>().0 {
            assert!(p[0] == 0 && p[1] == 0 && p[2] <= p[3], "{p:?}");
            // Pure red whatever the opacity.
            assert!(p[3] - p[2] <= 1, "{p:?}");
        }
    }
}

#[test]
fn enlarging_is_sharp_without_visible_halos() {
    let image = picture(20, 20, |x, _| if x < 10 { [60, 60, 60, 255] } else { [200, 200, 200, 255] });
    let result = resize(&image, 200, 200);
    let row: Vec<u8> = (0..200).map(|x| pixel(&result, x, 100)[0]).collect();
    assert!(row.iter().all(|v| (45..=215).contains(v)), "{row:?}");
    assert!(row.iter().filter(|v| (75..185).contains(*v)).count() <= 12);
}
