//! Reading order: columns one after the other, tables row by row.

use crate::page::{Row, Token};

struct Extent {
    left: f32,
    right: f32,
    top: f32,
    bottom: f32,
}

impl Extent {
    fn of(row: &[Token]) -> Extent {
        let fold = |f: fn(f32, f32) -> f32, v: fn(&Token) -> f32| row.iter().map(v).reduce(f).unwrap_or(0.0);
        Extent {
            left: fold(f32::min, |t| t.left()),
            right: fold(f32::max, |t| t.right()),
            top: fold(f32::min, |t| t.cy - t.h / 2.0),
            bottom: fold(f32::max, |t| t.cy + t.h / 2.0),
        }
    }

    fn height(&self) -> f32 {
        self.bottom - self.top
    }

    fn middle(&self) -> f32 {
        (self.top + self.bottom) / 2.0
    }

    fn middle_x(&self) -> f32 {
        (self.left + self.right) / 2.0
    }

    fn beside(&self, other: &Extent) -> bool {
        let shared = self.bottom.min(other.bottom) - self.top.max(other.top);
        shared > 0.0 && (self.right <= other.left || other.right <= self.left)
    }

    fn aligned(&self, other: &Extent) -> bool {
        (self.middle() - other.middle()).abs() < 0.35 * self.height().min(other.height())
    }
}

struct Entry {
    row: Row,
    extent: Extent,
}

/// Blank space, in line heights, that separates columns or table cells rather than words.
const GUTTER: f32 = 1.2;

pub fn reading_order(rows: Vec<Row>) -> Vec<Row> {
    let entries = rows.into_iter().filter(|r| !r.is_empty()).map(|row| Entry { extent: Extent::of(&row), row }).collect();
    order(join_fragments(entries)).into_iter().map(|e| e.row).collect()
}

/// The recogniser sometimes breaks a line at a wide space or a symbol.
fn join_fragments(mut entries: Vec<Entry>) -> Vec<Entry> {
    entries.sort_by(|a, b| a.extent.left.total_cmp(&b.extent.left));
    let mut out: Vec<Entry> = Vec::with_capacity(entries.len());
    for entry in entries {
        let next = &entry.extent;
        let continued = out.iter_mut().find(|e| {
            let gap = next.left - e.extent.right;
            e.extent.aligned(next) && gap > -0.3 * next.height() && gap < GUTTER * e.extent.height().min(next.height())
        });
        match continued {
            Some(line) => {
                line.row.extend(entry.row);
                line.extent = Extent::of(&line.row);
            }
            None => out.push(entry),
        }
    }
    out
}

fn order(mut entries: Vec<Entry>) -> Vec<Entry> {
    entries.sort_by(|a, b| a.extent.top.total_cmp(&b.extent.top));
    let gutter = GUTTER * median(entries.iter().map(|e| e.extent.height()));
    let mut out = Vec::new();
    let mut band: Vec<Entry> = Vec::new();
    for entry in entries {
        if widest_gap(band.iter().chain([&entry]), gutter).is_none() {
            // The line spans the columns above it, or everything so far is a single column.
            if widest_gap(&band, gutter).is_some() {
                out.extend(order_band(std::mem::take(&mut band), gutter));
            } else if let Some(start) = columns_start(&band, &entry) {
                let columns = band.split_off(start);
                out.extend(order_band(std::mem::replace(&mut band, columns), gutter));
            }
        }
        band.push(entry);
    }
    out.extend(order_band(band, gutter));
    out
}

/// Where in a single-column band the lines begin that share a gutter with `entry` beside them.
fn columns_start(band: &[Entry], entry: &Entry) -> Option<usize> {
    let neighbour = band.iter().rev().find(|e| e.extent.beside(&entry.extent))?;
    let (a, b) = (&neighbour.extent, &entry.extent);
    let middle = (a.right.min(b.right) + a.left.max(b.left)) / 2.0;
    Some(band.iter().rposition(|e| e.extent.left < middle && middle < e.extent.right).map_or(0, |i| i + 1))
}

/// The middle of the widest blank vertical strip between the entries.
fn widest_gap<'a>(entries: impl IntoIterator<Item = &'a Entry>, at_least: f32) -> Option<f32> {
    let mut spans: Vec<(f32, f32)> = entries.into_iter().map(|e| (e.extent.left, e.extent.right)).collect();
    spans.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut right = spans.first()?.1;
    let mut best: Option<(f32, f32)> = None;
    for (l, r) in spans {
        if l - right >= at_least.max(best.map_or(0.0, |b| b.0)) {
            best = Some((l - right, (l + right) / 2.0));
        }
        right = right.max(r);
    }
    best.map(|b| b.1)
}

fn order_band(band: Vec<Entry>, gutter: f32) -> Vec<Entry> {
    let Some(middle) = widest_gap(&band, gutter) else { return band };
    let (left, right): (Vec<_>, Vec<_>) = band.into_iter().partition(|e| e.extent.middle_x() < middle);
    if reads_across(&left, &right) {
        by_rows(left.into_iter().chain(right).collect())
    } else {
        order(left).into_iter().chain(order(right)).collect()
    }
}

/// Table cells and form fields line up and are short; alternating chat bubbles are never side by side.
fn reads_across(left: &[Entry], right: &[Entry]) -> bool {
    let (few, many) = if left.len() < right.len() { (left, right) } else { (right, left) };
    let share = |test: fn(&Extent, &Extent) -> bool| {
        few.iter().filter(|a| many.iter().any(|b| test(&a.extent, &b.extent))).count() as f32 / few.len() as f32
    };
    let words = |side: &[Entry]| median(side.iter().map(|e| e.row.len() as f32));
    share(Extent::beside) == 0.0 || (share(Extent::aligned) >= 0.7 && words(left).min(words(right)) <= 3.0)
}

fn by_rows(mut entries: Vec<Entry>) -> Vec<Entry> {
    entries.sort_by(|a, b| a.extent.middle().total_cmp(&b.extent.middle()));
    let mut start = 0;
    for i in 1..=entries.len() {
        if i == entries.len() || !entries[i].extent.aligned(&entries[start].extent) {
            entries[start..i].sort_by(|a, b| a.extent.left.total_cmp(&b.extent.left));
            start = i;
        }
    }
    entries
}

fn median(values: impl Iterator<Item = f32>) -> f32 {
    let mut values: Vec<f32> = values.collect();
    values.sort_by(f32::total_cmp);
    values.get(values.len() / 2).copied().unwrap_or(0.0)
}
