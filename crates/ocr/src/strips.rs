//! Cuts an image into parts, to read them in parallel and stay under the size limit.

use crate::gray::Gray;
use std::ops::Range;

const MIN_HEIGHT: usize = 300;
const MAX_STRIPS: usize = 6;
/// Edges a row may cross and still count as blank: window borders and column rules, not letters.
const BLANK_EDGES: u32 = 8;
const EDGE: u8 = 12;
const BLANK_ROWS: usize = 4;

/// Shared by neighbouring columns, so that a word on the border is whole in one of them.
const OVERLAP: usize = 400;

/// Part of the width: what the recogniser gets to see, and where the words it may report have their middle.
#[derive(Clone)]
pub struct Column {
    pub seen: Range<usize>,
    pub own: Range<usize>,
}

pub fn columns(width: usize, max_width: usize) -> Vec<Column> {
    if width <= max_width {
        return vec![Column { seen: 0..width, own: 0..width + 1 }];
    }
    let count = width.div_ceil(max_width.saturating_sub(OVERLAP).max(1));
    let edge = |i: usize| i * width / count;
    let part = |i| Column {
        seen: edge(i).saturating_sub(OVERLAP / 2)..(edge(i + 1) + OVERLAP / 2).min(width),
        own: edge(i)..edge(i + 1) + usize::from(i + 1 == count),
    };
    (0..count).map(part).collect()
}

/// Strips of the height, cut between text lines.
pub fn split(image: &Gray, max_height: usize) -> Vec<Range<usize>> {
    let height = image.height as usize;
    let needed = height.div_ceil(max_height.max(1) * 3 / 4);
    let count = (height / MIN_HEIGHT).clamp(1, MAX_STRIPS).max(needed);
    if count == 1 {
        return std::iter::once(0..height).collect();
    }
    let edges: Vec<u32> = image
        .data
        .chunks_exact(image.width as usize)
        .map(|row| row.windows(2).filter(|p| p[0].abs_diff(p[1]) > EDGE).count() as u32)
        .collect();
    let mut strips = Vec::new();
    let mut start = 0;
    while height - start > height.div_ceil(count) * 5 / 4 {
        let ideal = start + height.div_ceil(count);
        let latest = (start + max_height).min(height - 1);
        let reach = (ideal - start) / 2;
        let window = ideal - reach..(ideal + reach).min(latest);
        let cut = blank_near(&edges, window, ideal).or_else(|| {
            // Without a clean gap only the size limit justifies cutting.
            (height - start > max_height).then(|| (latest - max_height / 4..=latest).min_by_key(|&y| edges[y]).unwrap_or(latest))
        });
        let Some(cut) = cut else { break };
        strips.push(start..cut);
        start = cut;
    }
    strips.push(start..height);
    strips
}

/// The emptiest gap, as a row through large text may cross no more edges than a border has.
fn blank_near(edges: &[u32], window: Range<usize>, ideal: usize) -> Option<usize> {
    let most_edges = |y: usize| {
        let gap = y.saturating_sub(BLANK_ROWS / 2)..(y + BLANK_ROWS / 2).min(edges.len());
        edges[gap].iter().copied().max().unwrap_or(0)
    };
    let gaps = window.map(|y| (most_edges(y), y.abs_diff(ideal), y));
    gaps.min().filter(|gap| gap.0 <= BLANK_EDGES).map(|gap| gap.2)
}
