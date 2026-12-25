//! Texts whose letters, digits or spaces are easily taken for others.

mod common;

use common::{Style, render};

/// Reads each text at two sizes and lists the wrong ones.
#[track_caller]
fn assert_read(texts: &[&str]) {
    let read = |text, px| ocr::plain_text(&ocr::recognize(&render(text, Style { px, ..Default::default() })).unwrap());
    let results = texts.iter().flat_map(|&text| [16.0, 20.0].map(|px| (px, text, read(text, px))));
    let wrong: Vec<_> = results.filter(|(_, text, found)| text != found).collect();
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn numbers_keep_their_units() {
    assert_read(&["Meet at 10am", "A 10ft ladder", "Finished in 10th place", "The 10th of May", "Opens at 9am"]);
}

#[test]
fn capital_i_and_digit_one_are_told_apart() {
    assert_read(&["Io is a moon of Jupiter", "Iain Banks", "Ian Smith", "Version 1.0.10", "Total 10"]);
}

#[test]
fn english_abbreviations_stay_latin_in_english() {
    assert_read(&[
        "Connect the COM port to the CPU",
        "Press OK to continue",
        "Room 3B is next to 4C",
        "MAX TEMP 40 C",
        "The CAT scan was clear",
        "HOME ABOUT CONTACT",
        "Written by J. K. Rowling in 1997",
    ]);
}

#[test]
fn abbreviations_stay_latin_in_bulgarian() {
    assert_read(&["Кликни OK", "Купих PC вчера", "Свържи PC с TV", "Формат MP3 или MP4", "Лист A4"]);
}

#[test]
fn bulgarian_words_that_look_latin_stay_cyrillic() {
    assert_read(&["Черно море", "Синьо море и небе", "Той е тук от сутринта", "Хотел Море", "Нося вода за теб"]);
}

#[test]
fn spaces_after_full_stops_and_around_slashes_stay() {
    assert_read(&["1. Introduction", "Dr. Smith", "No. 5", "St. John", "and / or", "5. Turn left", "гр. Варна", "чл. 5"]);
}
