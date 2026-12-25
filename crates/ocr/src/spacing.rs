//! Final touches to a line: words split at punctuation, and quotation marks.

use crate::page::{Row, Token};

/// Rejoins words split around punctuation without a space, like "report .pdf" in monospaced text.
pub fn close_gaps(row: Row) -> Row {
    let ends = |t: &Token, marks: &str| t.text.ends_with(|c| marks.contains(c));
    let begins = |t: &Token, marks: &str| t.text.starts_with(|c| marks.contains(c));
    let mut spaces: Vec<f32> =
        row.windows(2).filter(|p| !begins(&p[1], MARKS) && !ends(&p[0], MARKS)).map(|p| p[1].left() - p[0].right()).collect();
    spaces.sort_by(f32::total_cmp);
    let space = spaces.get(spaces.len() / 2).copied();
    let mut out: Row = Vec::with_capacity(row.len());
    for token in row {
        if let Some(last) = out.last_mut() {
            let narrow = space.map_or(0.25 * last.h.max(token.h), |s| 0.55 * s);
            let decimal = last.text.ends_with(|c: char| c.is_ascii_digit())
                && begins(&token, ".,")
                && token.text[1..].starts_with(|c: char| c.is_ascii_digit());
            let narrow = if decimal { 2.0 * narrow } else { narrow };
            if (begins(&token, MARKS) || ends(last, "./\\_@")) && token.left() - last.right() < narrow {
                extend(last, &token);
                continue;
            }
        }
        out.push(token);
    }
    out
}

const MARKS: &str = ".,;:!?/\\_@";

fn extend(token: &mut Token, by: &Token) {
    let (left, right) = (token.left().min(by.left()), token.right().max(by.right()));
    let (top, bottom) = ((token.cy - token.h / 2.0).min(by.cy - by.h / 2.0), (token.cy + token.h / 2.0).max(by.cy + by.h / 2.0));
    (token.cx, token.cy, token.w, token.h) = ((left + right) / 2.0, (top + bottom) / 2.0, right - left, bottom - top);
    token.text.push_str(&by.text);
}

/// Bulgarian quotes „so“, but the recognisers report the closing mark as ” or ".
pub fn close_quotes(row: &mut Row) {
    let mut open = false;
    for token in row {
        token.text = token
            .text
            .chars()
            .map(|c| {
                let closing = open && matches!(c, '”' | '"' | '“');
                open = c == '„' || open && !closing;
                if closing { '“' } else { c }
            })
            .collect();
    }
}
