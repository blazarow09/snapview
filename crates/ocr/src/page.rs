//! Recognised words in one shared frame, whatever scale, strip or tilt they were read at.

use crate::engine::RawPage;
use crate::{Line, Rect, Word};

/// A word box in the page frame: image pixels turned so that text lines are horizontal.
#[derive(Clone, Debug)]
pub struct Token {
    pub text: String,
    pub cx: f32,
    pub cy: f32,
    pub w: f32,
    pub h: f32,
}

impl Token {
    pub fn left(&self) -> f32 {
        self.cx - self.w / 2.0
    }

    pub fn right(&self) -> f32 {
        self.cx + self.w / 2.0
    }

    /// Whether both boxes sit on the same text line.
    pub fn level_with(&self, other: &Token) -> bool {
        (self.cy - other.cy).abs() < 0.5 * self.h.max(other.h)
    }
}

pub type Row = Vec<Token>;

/// Where a strip handed to the recogniser lies in the original image.
#[derive(Clone, Copy)]
pub struct Placement {
    pub scale: f32,
    pub left: f32,
    pub top: f32,
    /// Size of the bitmap that was recognised.
    pub width: f32,
    pub height: f32,
}

fn turn(x: f32, y: f32, degrees: f32) -> (f32, f32) {
    let (sin, cos) = degrees.to_radians().sin_cos();
    (x * cos - y * sin, x * sin + y * cos)
}

/// The recogniser's lines with word centres in original image pixels, undoing scale and text angle.
pub fn place(page: RawPage, at: Placement) -> Vec<Row> {
    let token = |word: crate::engine::RawWord| {
        let (x, y) = (word.rect.x + word.rect.w / 2.0 - at.width / 2.0, word.rect.y + word.rect.h / 2.0 - at.height / 2.0);
        let (x, y) = turn(x, y, page.angle);
        Token {
            text: word.text,
            cx: (x + at.width / 2.0) / at.scale + at.left,
            cy: (y + at.height / 2.0) / at.scale + at.top,
            w: word.rect.w / at.scale,
            h: word.rect.h / at.scale,
        }
    };
    page.lines.into_iter().map(|line| line.into_iter().map(token).collect()).collect()
}

pub fn level(rows: &mut [Row], angle: f32) {
    if angle != 0.0 {
        rows.iter_mut().flatten().for_each(|t| (t.cx, t.cy) = turn(t.cx, t.cy, -angle));
    }
}

/// Back to upright boxes in the image, each enclosing its possibly tilted word.
pub fn into_line(row: Row, angle: f32, width: f32, height: f32) -> Line {
    let (sin, cos) = angle.to_radians().sin_cos();
    let word = |t: Token| {
        let (cx, cy) = turn(t.cx, t.cy, angle);
        let (w, h) = (t.w * cos.abs() + t.h * sin.abs(), t.w * sin.abs() + t.h * cos.abs());
        let (x, y) = ((cx - w / 2.0).clamp(0.0, width), (cy - h / 2.0).clamp(0.0, height));
        Word { text: t.text, rect: Rect { x, y, w: (cx + w / 2.0).min(width) - x, h: (cy + h / 2.0).min(height) - y } }
    };
    Line { words: row.into_iter().map(word).collect() }
}
