//! Images of every kind an app may pass: blank, tiny, transparent, tilted, in columns, huge.

mod common;

use common::{BLACK, Block, Style, WHITE, char_error_rate, render, render_blocks};
use ocr::{Line, Rect, plain_text, recognize};
use pixels::Pixels;

fn blank(width: u32, height: u32, pixel: [u8; 4]) -> Pixels {
    Pixels { width, height, data: pixel.repeat((width * height) as usize) }
}

fn read(image: &Pixels) -> String {
    plain_text(&recognize(image).unwrap())
}

fn rect_of(lines: &[Line], word: &str) -> Rect {
    let all: Vec<_> = lines.iter().flat_map(|l| &l.words).collect();
    all.iter()
        .find(|w| w.text.trim_matches('.') == word)
        .unwrap_or_else(|| panic!("{word} not in {:?}", all.iter().map(|w| &w.text).collect::<Vec<_>>()))
        .rect
}

/// The box around all pixels that differ from white.
fn ink(image: &Pixels) -> Rect {
    let mut bounds = [u32::MAX, u32::MAX, 0, 0];
    for (i, _) in image.data.as_chunks::<4>().0.iter().enumerate().filter(|(_, p)| p[1] < 128) {
        let (x, y) = (i as u32 % image.width, i as u32 / image.width);
        bounds = [bounds[0].min(x), bounds[1].min(y), bounds[2].max(x + 1), bounds[3].max(y + 1)];
    }
    let [l, t, r, b] = bounds.map(|v| v as f32);
    Rect { x: l, y: t, w: r - l, h: b - t }
}

#[track_caller]
fn assert_covers(found: Rect, real: Rect, tolerance: f32) {
    let edges = |r: Rect| [r.x, r.y, r.x + r.w, r.y + r.h];
    for (a, b) in edges(found).into_iter().zip(edges(real)) {
        assert!((a - b).abs() <= tolerance, "{found:?} is more than {tolerance} px off {real:?}");
    }
}

#[test]
fn images_without_text_give_nothing() {
    assert!(recognize(&blank(0, 0, [0; 4])).unwrap().is_empty());
    for (width, height) in [(1, 1), (1, 40), (40, 1), (3, 3), (16, 16), (800, 600)] {
        for pixel in [[0; 4], [255; 4], [90, 120, 30, 255]] {
            assert!(recognize(&blank(width, height, pixel)).unwrap().is_empty(), "{width}x{height} {pixel:?}");
        }
    }
    let gradient = (0..400 * 300u32).flat_map(|i| [(i % 400 / 2) as u8, (i / 400 / 2) as u8, 90, 255]).collect();
    assert!(recognize(&Pixels { width: 400, height: 300, data: gradient }).unwrap().is_empty());
}

#[test]
fn reads_text_on_transparency_whatever_its_colour() {
    let clear = [0.0; 4];
    for fg in [BLACK, WHITE, [0.9, 0.2, 0.1, 1.0]] {
        let text = "Transparent screenshot with readable words";
        assert_eq!(read(&render(text, Style { fg, bg: clear, ..Default::default() })), text);
    }
}

#[test]
fn reads_low_contrast_and_coloured_text() {
    let text = "Password must contain at least eight characters";
    for (fg, bg) in [
        ([0.6, 0.6, 0.6, 1.0], WHITE),
        ([0.45, 0.45, 0.45, 1.0], [0.13, 0.13, 0.13, 1.0]),
        (WHITE, [0.0, 0.47, 0.83, 1.0]),
        ([1.0, 0.3, 0.3, 1.0], [0.0, 0.1, 0.4, 1.0]),
    ] {
        assert_eq!(read(&render(text, Style { fg, bg, ..Default::default() })), text, "{fg:?} on {bg:?}");
    }
}

#[test]
fn reads_a_word_cropped_to_its_edges() {
    let style = Style { px: 15.0, ..Default::default() };
    let image = render("Settings", style);
    let r = ink(&image);
    let rows = r.y as usize..(r.y + r.h) as usize;
    let data =
        rows.flat_map(|y| image.data[(y * image.width as usize + r.x as usize) * 4..][..r.w as usize * 4].to_vec()).collect();
    assert_eq!(read(&Pixels { width: r.w as u32, height: r.h as u32, data }), "Settings");
}

#[test]
fn word_boxes_sit_on_the_words() {
    for px in [11.0, 16.0, 40.0] {
        let style = Style { px, ..Default::default() };
        let place = |text| render_blocks(900, 700, style, &[Block { text, area: [300.0, 420.0, 600.0, 200.0], px }]);
        let image = place("Hamburg");
        assert_covers(rect_of(&recognize(&image).unwrap(), "Hamburg"), ink(&image), 2.0 + px * 0.08);
    }
}

#[test]
fn large_short_text_is_read_wherever_it_stands_in_a_tall_image() {
    for (height, px) in [(700, 60.0), (700, 120.0), (900, 200.0), (1080, 96.0)] {
        for middle in [0.17, 1.0 / 3.0, 0.5] {
            let area = [300.0, height as f32 * middle - px * 0.72, 600.0, 400.0];
            let image = render_blocks(900, height, Style::default(), &[Block { text: "27", area, px }]);
            assert_eq!(read(&image), "27", "{px} px at {middle} of {height}");
        }
    }
}

#[test]
fn tilted_text_is_read_and_located() {
    let lines = [
        "Harbour lights were visible from the northern shore",
        "Several travellers waited beside the wooden bridge",
        "Nobody noticed the lantern beneath the staircase",
    ];
    let layout = |words: &[&str]| words.join("\n\n");
    for degrees in [-4.0, -1.5, 1.5, 4.0, 8.0] {
        let style = Style { px: 22.0, degrees, ..Default::default() };
        let draw = |text: &str| render_blocks(900, 500, style, &[Block { text, area: [150.0, 130.0, 700.0, 400.0], px: 22.0 }]);
        let found = recognize(&draw(&layout(&lines))).unwrap();
        assert!(char_error_rate(&lines.join(" "), &plain_text(&found)) < 0.02, "{degrees}: {}", plain_text(&found));
        // The first and last lines' first words, drawn alone at the same place, show where they really are.
        assert_covers(rect_of(&found, "Harbour"), ink(&draw("Harbour")), 5.0);
        assert_covers(rect_of(&found, "Nobody"), ink(&draw("\n\n\n\nNobody")), 5.0);
    }
}

#[test]
fn columns_are_read_one_after_the_other() {
    let left = "The council approved the plan on Tuesday evening after a long debate about traffic, parking and the cost of new trees along the river.";
    let right =
        "Farmers in the valley expect a poor harvest this year because rain came late and the summer was unusually hot and dry.";
    let title = "Local news from the whole region this week";
    let style = Style::default();
    let image = render_blocks(
        760,
        420,
        style,
        &[
            Block { text: title, area: [40.0, 20.0, 700.0, 60.0], px: 32.0 },
            Block { text: left, area: [40.0, 100.0, 310.0, 300.0], px: 16.0 },
            Block { text: right, area: [400.0, 100.0, 310.0, 300.0], px: 16.0 },
        ],
    );
    let text = read(&image).split_whitespace().collect::<Vec<_>>().join(" ");
    assert_eq!(text, [title, left, right].join(" "));
}

#[test]
fn table_rows_stay_together() {
    let cells = [["Product", "Amount", "Price"], ["Apples", "12", "3.40"], ["Bread", "2", "1.95"], ["Cheese", "1", "8.20"]];
    let mut blocks = Vec::new();
    for (y, row) in cells.iter().enumerate() {
        for (x, text) in row.iter().enumerate() {
            blocks.push(Block { text, area: [30.0 + 180.0 * x as f32, 20.0 + 32.0 * y as f32, 170.0, 30.0], px: 16.0 });
        }
    }
    let text = read(&render_blocks(560, 170, Style::default(), &blocks));
    assert_eq!(text, cells.map(|row| row.join("\t")).join("\n"));
}

#[test]
fn copied_text_keeps_paragraphs() {
    let text = "First paragraph line\nsecond line of it\n\nAnother paragraph here";
    assert_eq!(read(&render(text, Style::default())), text);
    assert_eq!(plain_text(&[]), "");
}

#[test]
fn images_beyond_the_size_limit_are_read_in_place() {
    let style = Style { px: 20.0, ..Default::default() };
    let marker = |text, y| Block { text, area: [60.0, y, 600.0, 60.0], px: 20.0 };
    let tall =
        render_blocks(700, 14000, style, &[marker("Beginning", 100.0), marker("Somewhere", 7000.0), marker("Finished", 13900.0)]);
    let found = recognize(&tall).unwrap();
    assert_eq!(plain_text(&found), "Beginning\n\nSomewhere\n\nFinished");
    assert!((rect_of(&found, "Finished").y - 13906.0).abs() < 8.0);

    let far = Block { text: "Finished", area: [13500.0, 60.0, 400.0, 80.0], px: 36.0 };
    let wide = render_blocks(14000, 200, style, &[Block { text: "Beginning", area: [60.0, 60.0, 400.0, 80.0], px: 36.0 }, far]);
    let found = recognize(&wide).unwrap();
    assert!((rect_of(&found, "Finished").x - 13503.0).abs() < 12.0);
    rect_of(&found, "Beginning");
}

#[test]
fn works_from_any_thread() {
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
    let image = render("Called from another thread", Style::default());
    std::thread::scope(|scope| {
        let jobs: Vec<_> = (0..6)
            .map(|i| {
                let image = &image;
                scope.spawn(move || {
                    if i % 2 == 0 {
                        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.unwrap();
                    }
                    read(image)
                })
            })
            .collect();
        jobs.into_iter().for_each(|job| assert_eq!(job.join().unwrap(), "Called from another thread"));
    });
}

#[test]
fn full_screens_of_small_print_lose_nothing_and_stay_quick() {
    let sentence = "This page repeats a plain English sentence with enough words to fill it, again and again. ";
    for (width, height, px) in [(1920, 1080, 14.0), (3840, 2160, 14.0), (4000, 3000, 40.0)] {
        let (w, h) = (width as f32, height as f32);
        let page = sentence.repeat((w * h / px / px / 80.0) as usize);
        let image =
            render_blocks(width, height, Style::default(), &[Block { text: &page, area: [20.0, 20.0, w - 40.0, 2.0 * h], px }]);
        let start = std::time::Instant::now();
        let text = read(&image);
        let seconds = start.elapsed().as_secs_f32();
        println!("{width}x{height}, {} words: {seconds:.2} s", text.split_whitespace().count());
        assert!(char_error_rate(&page, &text) < 0.002);
        // Many times the usual duration, as other programs may keep the processor busy.
        assert!(seconds < 60.0, "{width}x{height} took {seconds} s");
    }
}

#[test]
fn photo_textures_do_not_turn_into_text() {
    let mut seed = 7u32;
    let mut noise = || {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (seed >> 24) as f32
    };
    let (width, height, cell) = (1200usize, 800usize, 25usize);
    let grid: Vec<f32> = (0..(width / cell + 2) * (height / cell + 2)).map(|_| noise()).collect();
    let smooth = |x: usize, y: usize| {
        let (gx, gy, fx, fy) = (x / cell, y / cell, (x % cell) as f32 / cell as f32, (y % cell) as f32 / cell as f32);
        let at = |x: usize, y: usize| grid[y * (width / cell + 2) + x];
        let row = |y| at(gx, y) * (1.0 - fx) + at(gx + 1, y) * fx;
        row(gy) * (1.0 - fy) + row(gy + 1) * fy
    };
    let data = (0..width * height).flat_map(|i| {
        let v = (smooth(i % width, i / width) * 0.8 + noise() * 0.2) as u8;
        [v, v / 2 + 60, 255 - v, 255]
    });
    let text = read(&Pixels { width: width as u32, height: height as u32, data: data.collect() });
    assert!(text.len() < 10, "{text}");
}
