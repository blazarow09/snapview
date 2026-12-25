//! The text found in an image and the maths of selecting it. Positions are pixels of the image as
//! it was scanned, in which the text is upright.

use ocr::{Line, Rect};
use std::ops::Range;

/// Room above and below a line within its highlight, as a share of its height.
const AIR: f32 = 0.05;

/// Lines in reading order, never empty ones.
pub struct Found {
    lines: Vec<Line>,
    /// Line and place in it of every word.
    words: Vec<(usize, usize)>,
    /// Top and height of every line, or None where a line is so slanted that its words differ too much.
    bands: Vec<Option<(f32, f32)>>,
    /// What goes before each line when it is copied after the one above.
    breaks: Vec<String>,
}

impl Found {
    pub fn new(mut lines: Vec<Line>) -> Self {
        lines.retain(|line| !line.words.is_empty());
        let words = lines
            .iter()
            .enumerate()
            .flat_map(|(l, line)| (0..line.words.len()).map(move |w| (l, w)))
            .collect();
        let bands = lines.iter().map(band).collect();
        let breaks = breaks(&lines);
        Self {
            lines,
            words,
            bands,
            breaks,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.words.is_empty()
    }

    pub fn line_count(&self) -> usize {
        self.lines.len()
    }

    pub fn everything(&self) -> Range<usize> {
        0..self.words.len()
    }

    fn rect(&self, word: usize) -> Rect {
        let (line, place) = self.words[word];
        self.lines[line].words[place].rect
    }

    /// All words of the line that `word` is in.
    pub fn line_around(&self, word: usize) -> Range<usize> {
        let (line, place) = self.words[word];
        let first = word - place;
        first..first + self.lines[line].words.len()
    }

    /// The word at a point. The space between two words of a line counts as the first of them.
    pub fn word_at(&self, x: f32, y: f32) -> Option<usize> {
        (0..self.words.len()).find(|&i| {
            let r = self.marked(
                i,
                i + 1 < self.words.len() && self.words[i + 1].0 == self.words[i].0,
            );
            let margin = 0.15 * r.h;
            x >= r.x - margin
                && x < r.x + r.w + margin
                && y >= r.y - margin
                && y < r.y + r.h + margin
        })
    }

    /// The word a drag selects up to: in the line level with the point if there is one, else in the nearest.
    pub fn nearest(&self, x: f32, y: f32) -> Option<usize> {
        let distance = |i: usize| {
            let r = self.rect(i);
            let away =
                |at: f32, from: f32, length: f32| (from - at).max(at - from - length).max(0.0);
            let down = away(y, r.y - 0.2 * r.h, 1.4 * r.h);
            (
                down + if down > 0.0 {
                    0.3 * away(x, r.x, r.w)
                } else {
                    0.0
                },
                away(x, r.x, r.w),
            )
        };
        (0..self.words.len()).min_by(|&a, &b| {
            let (a, b) = (distance(a), distance(b));
            a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1))
        })
    }

    /// Areas to highlight, one per word. Within a line they touch without overlapping and are of the
    /// same height.
    pub fn marks(&self, range: Range<usize>) -> impl Iterator<Item = Rect> {
        let end = range.end;
        range.map(move |i| {
            let r = self.marked(i, i + 1 < end && self.words[i + 1].0 == self.words[i].0);
            Rect {
                y: r.y - AIR * r.h,
                h: r.h * (1.0 + 2.0 * AIR),
                ..r
            }
        })
    }

    fn marked(&self, word: usize, up_to_next: bool) -> Rect {
        let r = self.rect(word);
        let next = if up_to_next {
            self.rect(word + 1).x - r.x
        } else {
            0.0
        };
        let (y, h) = self.bands[self.words[word].0].unwrap_or((r.y, r.h));
        Rect {
            x: r.x,
            y,
            w: if next > 0.0 { next } else { r.w },
            h,
        }
    }

    pub fn text(&self, range: Range<usize>) -> String {
        let mut text = String::new();
        let mut last = None;
        for &(line, place) in &self.words[range] {
            let word = &self.lines[line].words[place].text;
            match last {
                None => {}
                Some(l) if l == line => {
                    if !(text.ends_with(is_unspaced) && word.starts_with(is_unspaced)) {
                        text.push(' ');
                    }
                }
                Some(_) => text.push_str(&self.breaks[line]),
            }
            last = Some(line);
            text.push_str(word);
        }
        text
    }
}

/// Letters of Chinese and Japanese, which are written without spaces but found one by one.
fn is_unspaced(c: char) -> bool {
    matches!(c,
        '\u{3001}'..='\u{30ff}' // punctuation and kana
        | '\u{31f0}'..='\u{31ff}'
        | '\u{3400}'..='\u{4dbf}'
        | '\u{4e00}'..='\u{9fff}'
        | '\u{f900}'..='\u{faff}'
        | '\u{ff01}'..='\u{ff9f}' // the same and Latin letters in full width
        | '\u{20000}'..='\u{3ffff}')
}

/// Taken from the text as a whole: whether a gap parts two paragraphs shows only next to the others.
fn breaks(lines: &[Line]) -> Vec<String> {
    let whole = ocr::plain_text(lines);
    let mut rest = whole.as_str();
    let mut take = |line: &Line| {
        let gap = rest.len() - rest.trim_start_matches(['\n', '\t']).len();
        let words: usize = line.words.iter().map(|w| w.text.len()).sum();
        let found = rest[..gap].to_owned();
        rest = rest
            .get(gap + words + line.words.len() - 1..)
            .unwrap_or_default();
        found
    };
    lines.iter().map(&mut take).collect()
}

fn band(line: &Line) -> Option<(f32, f32)> {
    let rects = || line.words.iter().map(|w| w.rect);
    let top = rects().map(|r| r.y).fold(f32::INFINITY, f32::min);
    let bottom = rects().map(|r| r.y + r.h).fold(f32::NEG_INFINITY, f32::max);
    let tallest = rects().map(|r| r.h).fold(0.0, f32::max);
    (bottom - top <= 1.5 * tallest).then_some((top, bottom - top))
}

/// What a click selects and a following drag grows by.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Unit {
    Word,
    Line,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Selection {
    /// Where the selection was started; it always stays selected.
    anchor: Range<usize>,
    unit: Unit,
    pub words: Range<usize>,
}

impl Selection {
    pub fn at(found: &Found, word: usize, unit: Unit) -> Self {
        let anchor = Self::unit_around(found, word, unit);
        Self {
            words: anchor.clone(),
            anchor,
            unit,
        }
    }

    pub fn everything(found: &Found) -> Self {
        Self {
            anchor: 0..0,
            unit: Unit::Word,
            words: found.everything(),
        }
    }

    pub fn extend_to(&mut self, found: &Found, word: usize) {
        let to = Self::unit_around(found, word, self.unit);
        self.words = self.anchor.start.min(to.start)..self.anchor.end.max(to.end);
    }

    fn unit_around(found: &Found, word: usize, unit: Unit) -> Range<usize> {
        match unit {
            Unit::Word => word..word + 1,
            Unit::Line => found.line_around(word),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ocr::Word;

    /// "one two three" / "four" / "five six", 20 px high lines 30 px apart, 10 px per letter.
    fn found() -> Found {
        let line = |y: f32, text: &str| {
            let mut x = 100.0;
            let words = text.split(' ').map(|word| {
                let w = word.len() as f32 * 10.0;
                x += w + 10.0;
                Word {
                    text: word.into(),
                    rect: Rect {
                        x: x - w - 10.0,
                        y,
                        w,
                        h: 20.0,
                    },
                }
            });
            Line {
                words: words.collect(),
            }
        };
        Found::new(vec![
            line(0.0, "one two three"),
            Line { words: vec![] },
            line(30.0, "four"),
            line(60.0, "five six"),
        ])
    }

    #[test]
    fn words_are_found_by_position() {
        let f = found();
        assert_eq!(f.line_count(), 3);
        assert_eq!(f.word_at(105.0, 10.0), Some(0));
        assert_eq!(f.word_at(134.0, 10.0), Some(0), "the space after a word");
        assert_eq!(f.word_at(145.0, 10.0), Some(1));
        assert_eq!(f.word_at(300.0, 10.0), None);
        assert_eq!(f.word_at(105.0, 26.0), None, "between lines");
    }

    #[test]
    fn marks_of_a_line_are_level_unless_it_is_slanted() {
        let word = |y, h| Word {
            text: "a".into(),
            rect: Rect {
                x: 0.0,
                y,
                w: 10.0,
                h,
            },
        };
        let f = Found::new(vec![Line {
            words: vec![word(5.0, 10.0), word(0.0, 20.0)],
        }]);
        assert!(f.marks(0..2).all(|r| (r.y, r.h) == (-1.0, 22.0)));
        let f = Found::new(vec![Line {
            words: vec![word(0.0, 20.0), word(60.0, 20.0)],
        }]);
        assert_eq!(f.marks(1..2).next().map(|r| r.y), Some(59.0));
    }

    #[test]
    fn a_drag_follows_the_line_level_with_the_pointer() {
        let f = found();
        assert_eq!(
            f.nearest(500.0, 40.0),
            Some(3),
            "right of a short line, below a longer one"
        );
        assert_eq!(f.nearest(0.0, 70.0), Some(4));
        assert_eq!(f.nearest(500.0, 1000.0), Some(5));
        assert_eq!(f.nearest(105.0, -50.0), Some(0));
        assert_eq!(Found::new(vec![]).nearest(0.0, 0.0), None);
    }

    #[test]
    fn dragging_selects_across_lines_in_both_directions() {
        let f = found();
        let mut s = Selection::at(&f, 2, Unit::Word);
        assert_eq!(f.text(s.words.clone()), "three");
        s.extend_to(&f, 4);
        assert_eq!(f.text(s.words.clone()), "three\nfour\nfive");
        s.extend_to(&f, 1);
        assert_eq!(
            f.text(s.words.clone()),
            "two three",
            "the anchor stays when the drag turns back"
        );
    }

    #[test]
    fn a_part_is_copied_with_the_line_breaks_of_the_whole() {
        let line = |y: f32| Line {
            words: vec![Word {
                text: "a".into(),
                rect: Rect {
                    x: 0.0,
                    y,
                    w: 10.0,
                    h: 20.0,
                },
            }],
        };
        let f = Found::new(vec![line(0.0), line(30.0), line(60.0), line(140.0)]);
        assert_eq!(f.text(f.everything()), "a\na\na\n\na");
        assert_eq!(f.text(1..3), "a\na");
        assert_eq!(f.text(2..4), "a\n\na");
    }

    #[test]
    fn chinese_and_japanese_are_copied_without_spaces() {
        let line = |words: &[&str]| Line {
            words: words
                .iter()
                .enumerate()
                .map(|(i, text)| Word {
                    text: (*text).into(),
                    rect: Rect {
                        x: i as f32 * 20.0,
                        y: 0.0,
                        w: 20.0,
                        h: 20.0,
                    },
                })
                .collect(),
        };
        let text = |words: &[&str]| {
            let f = Found::new(vec![line(words)]);
            f.text(f.everything())
        };
        assert_eq!(
            text(&["\u{4f60}", "\u{597d}", "\u{3002}"]),
            "\u{4f60}\u{597d}\u{3002}"
        );
        assert_eq!(text(&["\u{3072}", "\u{30ab}"]), "\u{3072}\u{30ab}");
        assert_eq!(
            text(&["Windows", "\u{4f60}", "\u{597d}", "11"]),
            "Windows \u{4f60}\u{597d} 11"
        );
        assert_eq!(
            text(&["\u{c548}\u{b155}", "\u{c138}\u{acc4}"]),
            "\u{c548}\u{b155} \u{c138}\u{acc4}",
            "Korean has spaces"
        );
    }

    #[test]
    fn a_triple_click_takes_whole_lines() {
        let f = found();
        let mut s = Selection::at(&f, 1, Unit::Line);
        assert_eq!(s.words, 0..3);
        s.extend_to(&f, 5);
        assert_eq!(s.words, 0..6);
        s.extend_to(&f, 3);
        assert_eq!(s.words, 0..4);
        assert_eq!(Selection::everything(&f).words, 0..6);
    }

    #[test]
    fn marks_join_words_of_a_line_only() {
        let marks: Vec<Rect> = found().marks(1..4).collect();
        assert_eq!(
            marks[0],
            Rect {
                x: 140.0,
                y: -1.0,
                w: 40.0,
                h: 22.0
            }
        );
        assert_eq!(
            marks[1].w, 50.0,
            "the last word of a line ends with its letters"
        );
        assert_eq!(
            marks[2],
            Rect {
                x: 100.0,
                y: 29.0,
                w: 40.0,
                h: 22.0
            }
        );
    }
}
