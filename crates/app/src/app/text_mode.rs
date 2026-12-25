//! Finding the text in the picture and selecting it.

use super::{App, Content, Drag, Mode, Shown, Timer};
use crate::command::Command;
use crate::gfx::{Painter, Rect};
use crate::orient::Orient;
use crate::text::{Found, Selection, Unit};
use crate::ui::control::Look;
use crate::ui::layout::Card;
use crate::ui::motion::Motion;
use crate::ui::tokens;
use std::ops::Range;
use std::time::Instant;
use windows::Win32::UI::Input::KeyboardAndMouse::GetDoubleClickTime;

/// Beyond this a reduced copy is read, where text is still large enough.
const MAX_PIXELS: u64 = 60_000_000;

pub(super) enum TextMode {
    Scanning { id: u64 },
    Ready(Box<Ready>),
}

pub(super) struct Ready {
    found: Found,
    /// How the scanned pixels were turned from the stored ones, and their size after that.
    orient: Orient,
    size: (f32, f32),
    selection: Option<Selection>,
    /// The found words stepping out of the picture.
    reveal: Motion,
    /// When and where a word was double-clicked, for a third click.
    double_click: Option<(Instant, (f32, f32))>,
}

impl Ready {
    /// Window DIPs to the scanned image, where `image` is the picture's place in the window.
    fn to_scan(&self, image: Rect, orient: Orient, (x, y): (f32, f32)) -> (f32, f32) {
        let on_screen = ((x - image.x) / image.w, (y - image.y) / image.h);
        let (u, v) = self.orient.place(orient.unplace(on_screen));
        (u * self.size.0, v * self.size.1)
    }

    fn to_window(&self, image: Rect, orient: Orient, r: ocr::Rect) -> Rect {
        let corner = |x: f32, y: f32| {
            let (u, v) = orient.place(self.orient.unplace((x / self.size.0, y / self.size.1)));
            (image.x + u * image.w, image.y + v * image.h)
        };
        let (a, b) = (corner(r.x, r.y), corner(r.x + r.w, r.y + r.h));
        Rect::new(
            a.0.min(b.0),
            a.1.min(b.1),
            (a.0 - b.0).abs(),
            (a.1 - b.1).abs(),
        )
    }
}

impl App {
    /// The picture's place in the window in DIPs, also where it reaches out of it.
    fn image_dips(&self) -> Option<(&Shown, Rect)> {
        let shown = self.shown()?;
        let (left, top, ..) = self.stage_pixels();
        let (x, y, w, h) = self.stage()?.image_rect(self.view);
        let dip = |v: f64| (v / self.scale() as f64) as f32;
        Some((
            shown,
            Rect::new(dip(left as f64 + x), dip(top as f64 + y), dip(w), dip(h)),
        ))
    }

    pub(super) fn ready_text(&self) -> Option<&Ready> {
        match &self.mode {
            Mode::Text(TextMode::Ready(ready)) => Some(ready),
            _ => None,
        }
    }

    fn ready_text_mut(&mut self) -> Option<&mut Ready> {
        match &mut self.mode {
            Mode::Text(TextMode::Ready(ready)) => Some(ready),
            _ => None,
        }
    }

    pub(super) fn toggle_scan(&mut self) {
        if matches!(self.mode, Mode::Text(_)) {
            return self.leave_text();
        }
        let Some(shown) = self.shown() else { return };
        let (picture, orient) = (shown.picture.clone(), shown.orient);
        self.last_id += 1;
        let id = self.last_id;
        self.mode = Mode::Text(TextMode::Scanning { id });
        // The text belongs to the frame on screen.
        self.stop_timer(Timer::Frame);
        self.start_busy_sign();
        self.in_background(
            move || {
                let level = picture
                    .levels
                    .iter()
                    .find(|l| u64::from(l.width) * u64::from(l.height) <= MAX_PIXELS)
                    .unwrap_or(&picture.levels[0]);
                let turned;
                let pixels = if orient == Orient::default() {
                    level
                } else {
                    turned = edit::apply(level, &orient.as_edits());
                    &turned
                };
                let size = (pixels.width as f32, pixels.height as f32);
                ocr::recognize(pixels).map(|lines| (Found::new(lines), size))
            },
            move |app, result| app.scanned_text(id, orient, result),
        );
    }

    fn scanned_text(
        &mut self,
        id: u64,
        orient: Orient,
        result: Result<(Found, (f32, f32)), String>,
    ) {
        // The picture was changed or the scan cancelled in the meantime.
        if !matches!(self.mode, Mode::Text(TextMode::Scanning { id: wanted }) if wanted == id) {
            return;
        }
        match result {
            Ok((found, size)) if !found.is_empty() => {
                let mut reveal = Motion::at(0.0);
                reveal.go(1.0, tokens::REVEAL);
                let ready = Ready {
                    found,
                    orient,
                    size,
                    selection: None,
                    reveal,
                    double_click: None,
                };
                self.mode = Mode::Text(TextMode::Ready(Box::new(ready)));
            }
            Ok(_) => {
                self.leave_text();
                self.say("No text found in this picture.");
            }
            Err(why) => {
                self.leave_text();
                self.complain(format!("The text could not be read: {why}"));
            }
        }
        self.invalidate();
    }

    pub(super) fn leave_text(&mut self) {
        if matches!(self.mode, Mode::Text(_)) {
            self.mode = Mode::View;
            self.next_animation_frame();
            self.invalidate();
        }
    }

    pub(super) fn text_card(&self) -> Option<Card> {
        let Mode::Text(mode) = &self.mode else {
            return None;
        };
        Some(match mode {
            TextMode::Scanning { .. } => Card {
                text: "Looking for text\u{2026}".into(),
                busy: true,
                buttons: vec![(Command::Cancel, Look::Button)],
            },
            TextMode::Ready(ready) => Card {
                text: match ready.found.line_count() {
                    1 => "1 line of text".into(),
                    n => format!("{n} lines of text"),
                },
                busy: false,
                buttons: vec![
                    match ready.selection {
                        Some(_) => (Command::CopyText, Look::Primary),
                        None => (Command::CopyAllText, Look::Primary),
                    },
                    (Command::DoneText, Look::Button),
                ],
            },
        })
    }

    pub(super) fn has_text_selected(&self) -> bool {
        self.ready_text().is_some_and(|r| r.selection.is_some())
    }

    pub(super) fn select_all_text(&mut self) {
        if let Some(ready) = self.ready_text_mut() {
            ready.selection = Some(Selection::everything(&ready.found));
        }
    }

    pub(super) fn copy_text(&mut self, all: bool) {
        let Some(ready) = self.ready_text() else {
            return;
        };
        let words = match &ready.selection {
            _ if all => ready.found.everything(),
            Some(selection) => selection.words.clone(),
            None => return,
        };
        let count = words.len();
        let text = ready.found.text(words);
        self.ask(
            move |window| shell::copy_text(window, &text),
            move |app, result| {
                if app.complain_about(result).is_some() {
                    match count {
                        _ if all => app.say("All text copied"),
                        1 => app.say("1 word copied"),
                        n => app.say(format!("{n} words copied")),
                    }
                }
            },
        );
    }

    // --- Pointer ------------------------------------------------------------------------------

    pub(super) fn is_over_text(&self, at: (f32, f32)) -> bool {
        self.word_at(at).is_some()
    }

    fn word_at(&self, at: (f32, f32)) -> Option<usize> {
        let ready = self.ready_text()?;
        let (shown, image) = self.image_dips()?;
        let (x, y) = ready.to_scan(image, shown.orient, at);
        ready.found.word_at(x, y)
    }

    /// Returns false when the press was not on text.
    pub(super) fn press_text(&mut self, at: (f32, f32), double: bool) -> bool {
        let word = self.word_at(at);
        let triple_time = unsafe { GetDoubleClickTime() } as u128;
        let Some(ready) = self.ready_text_mut() else {
            return false;
        };
        let near = |p: (f32, f32)| (p.0 - at.0).abs() < 4.0 && (p.1 - at.1).abs() < 4.0;
        let third = ready
            .double_click
            .take()
            .is_some_and(|(t, p)| t.elapsed().as_millis() < triple_time && near(p));
        let Some(word) = word else {
            ready.selection = None;
            return false;
        };
        let unit = if third { Unit::Line } else { Unit::Word };
        ready.selection = (double || third).then(|| Selection::at(&ready.found, word, unit));
        if double {
            ready.double_click = Some((Instant::now(), at));
        }
        self.drag = Drag::Select { word, from: at };
        true
    }

    /// A drag from beside the text selects too, where it has nothing else to do.
    pub(super) fn press_beside_text(&mut self, at: (f32, f32)) {
        let nearest =
            self.ready_text()
                .zip(self.image_dips())
                .and_then(|(ready, (shown, image))| {
                    let (x, y) = ready.to_scan(image, shown.orient, at);
                    ready.found.nearest(x, y)
                });
        if let Some(word) = nearest {
            self.drag = Drag::Select { word, from: at };
        }
    }

    pub(super) fn drag_text(&mut self, word: usize, from: (f32, f32), at: (f32, f32)) {
        let Some((orient, image)) = self
            .image_dips()
            .map(|(shown, image)| (shown.orient, image))
        else {
            return;
        };
        let Some(ready) = self.ready_text_mut() else {
            return;
        };
        // A click with an unsteady hand is not a selection.
        if ready.selection.is_none() && (from.0 - at.0).abs().max((from.1 - at.1).abs()) < 4.0 {
            return;
        }
        let (x, y) = ready.to_scan(image, orient, at);
        let Some(to) = ready.found.nearest(x, y) else {
            return;
        };
        ready
            .selection
            .get_or_insert_with(|| Selection::at(&ready.found, word, Unit::Word))
            .extend_to(&ready.found, to);
        self.invalidate();
    }

    // --- Painting -----------------------------------------------------------------------------

    pub(super) fn is_text_moving(&self) -> bool {
        self.ready_text().is_some_and(|r| r.reveal.is_moving())
    }

    pub(super) fn draw_text_marks(&self, p: &Painter, stage: Rect) {
        let (Some(ready), Some((shown, image))) = (self.ready_text(), self.image_dips()) else {
            return;
        };
        if !matches!(self.content, Content::Shown(_)) {
            return;
        }
        let place = |words: Range<usize>| {
            let marks = ready.found.marks(words);
            let marks = marks.map(|r| ready.to_window(image, shown.orient, r));
            let mut marks = lines_of(marks);
            marks.retain(|r| {
                r.right() > stage.x
                    && r.x < stage.right()
                    && r.bottom() > stage.y
                    && r.y < stage.bottom()
            });
            loosen(&mut marks);
            marks
        };
        // The picture is drawn on whole pixels.
        let snap = |v: f32| (v * self.scale()).round() / self.scale();
        let whole = Rect::new(snap(image.x), snap(image.y), snap(image.w), snap(image.h));
        p.clipped(stage, || {
            let words = place(ready.found.everything());
            let dim = p.theme.dim.faded(ready.reveal.value());
            p.fill_around(whole, words, tokens::RADIUS, dim);
            if let Some(selection) = &ready.selection {
                for r in place(selection.words.clone()) {
                    let radius = tokens::RADIUS.min(0.2 * r.w.min(r.h));
                    p.fill_round(r, radius, p.theme.selection);
                }
            }
        });
    }
}

/// Joins the marks of words that touch each other within a line, along either axis.
fn lines_of(marks: impl Iterator<Item = Rect>) -> Vec<Rect> {
    let same = |a: f32, b: f32| (a - b).abs() < 0.5;
    let mut lines: Vec<Rect> = Vec::new();
    for r in marks {
        if let Some(last) = lines.last_mut() {
            let level = same(last.y, r.y) && same(last.h, r.h);
            let stacked = same(last.x, r.x) && same(last.w, r.w);
            if level && (same(last.right(), r.x) || same(r.right(), last.x)) {
                (last.x, last.w) = (last.x.min(r.x), last.w + r.w);
                continue;
            }
            if stacked && (same(last.bottom(), r.y) || same(r.bottom(), last.y)) {
                (last.y, last.h) = (last.y.min(r.y), last.h + r.h);
                continue;
            }
        }
        lines.push(r);
    }
    lines
}

/// Gives marks some air around their letters, but never so much that two of them overlap.
fn loosen(marks: &mut [Rect]) {
    /// Pages with more lines than this are too dense for air anyway.
    const MOST: usize = 400;
    if marks.len() > MOST {
        return;
    }
    for i in 0..marks.len() {
        let r = marks[i];
        let air = (0.18 * r.w.min(r.h)).clamp(1.0, 6.0);
        let grown = r.inset(-air, -air);
        let free = |r: Rect| {
            marks.iter().enumerate().all(|(j, o)| {
                j == i
                    || r.x >= o.right()
                    || o.x >= r.right()
                    || r.y >= o.bottom()
                    || o.y >= r.bottom()
            })
        };
        let tries = [
            grown,
            r.inset(-air, -air / 2.0),
            r.inset(-air, 0.0),
            r.inset(0.0, -air / 2.0),
        ];
        if let Some(best) = tries.into_iter().find(|&r| free(r)) {
            marks[i] = best;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_of_a_line_become_one_and_never_overlap() {
        let words = [
            Rect::new(0.0, 0.0, 30.0, 20.0),
            Rect::new(30.0, 0.0, 50.0, 20.0),
            Rect::new(0.0, 21.0, 40.0, 20.0),
            Rect::new(0.0, 80.0, 40.0, 20.0),
        ];
        let mut lines = lines_of(words.into_iter());
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0], Rect::new(0.0, 0.0, 80.0, 20.0));
        loosen(&mut lines);
        assert!(lines[0].bottom() <= lines[1].y, "{lines:?}");
        assert!(lines[2].h > 20.0 && lines[2].w > 40.0);
        assert!(lines[0].x < 0.0, "air at the ends of lines that are close");
    }
}
