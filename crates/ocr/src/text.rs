use crate::{Line, Rect};

/// Joins lines for the clipboard: one line of text per line, a tab between cells of a table row, and an
/// empty line where the image leaves a paragraph gap.
pub fn plain_text(lines: &[Line]) -> String {
    let lines: Vec<&Line> = lines.iter().filter(|l| !l.words.is_empty()).collect();
    let steps: Vec<Step> = lines.windows(2).map(|pair| step(pair[0], pair[1])).collect();
    let mut gaps: Vec<f32> =
        steps.iter().filter_map(|s| if let Step::Down(gap) = s { Some(*gap) } else { None }).filter(|&g| g > 0.0).collect();
    gaps.sort_by(f32::total_cmp);
    let usual = gaps.get(gaps.len().saturating_sub(1) / 2).copied().unwrap_or(0.0);

    let mut out = String::new();
    for (i, line) in lines.iter().enumerate() {
        out.push_str(match i.checked_sub(1).map(|above| &steps[above]) {
            None => "",
            Some(Step::Across) => "\t",
            Some(&Step::Down(gap)) if gap > 3.0 || gap > 1.1 && gap > 1.4 * usual => "\n\n",
            Some(Step::Down(_)) => "\n",
        });
        let words: Vec<&str> = line.words.iter().map(|w| w.text.as_str()).collect();
        out.push_str(&words.join(" "));
    }
    out
}

enum Step {
    /// The next cell of the same table row.
    Across,
    /// A new line, after a blank space of so many line heights.
    Down(f32),
}

fn step(above: &Line, below: &Line) -> Step {
    let (end, start) = (above.words[above.words.len() - 1].rect, below.words[0].rect);
    let middle = |r: Rect| r.y + r.h / 2.0;
    if start.x >= end.x + end.w && (middle(end) - middle(start)).abs() < 0.5 * end.h.min(start.h) {
        return Step::Across;
    }
    // Lines start under each other, so their first words compare without the effect of a tilt.
    let first = above.words[0].rect;
    Step::Down((start.y - (first.y + first.h)) / first.h.max(start.h))
}
