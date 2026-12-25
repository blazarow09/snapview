//! A second look at text the recognisers skipped.
//!
//! Windows drops long unbroken words such as paths and URLs when it is unsure of them. Cut into short pieces
//! with space between them, it reads them after all.

use crate::gray::Gray;
use crate::page::{Row, Token};

const EDGE: u8 = 24;
/// More leftovers than this means a photo or drawing, not skipped words.
const MAX_AREAS: usize = 60;
const TEXT_HEIGHT: f32 = 40.0;

#[derive(Clone, Copy)]
struct Area {
    left: usize,
    top: usize,
    right: usize,
    bottom: usize,
}

struct Piece {
    /// Horizontal extent on the sheet, and where it starts in the enlarged area.
    sheet: (usize, usize),
    source: usize,
    /// Cut inside a word, so the text continues without a space.
    joined: bool,
}

struct SheetRow {
    area: Area,
    scale: f32,
    top: usize,
    height: usize,
    pieces: Vec<Piece>,
}

/// The skipped areas, one per line and cut into pieces, as black on white.
pub struct Sheet {
    pub bitmap: Gray,
    rows: Vec<SheetRow>,
}

pub fn sheet(image: &Gray, words: &[Token], max_width: usize) -> Option<Sheet> {
    let areas = skipped_areas(image, words);
    if areas.is_empty() || areas.len() > MAX_AREAS {
        return None;
    }
    let gap = TEXT_HEIGHT as usize;
    let mut rows = Vec::new();
    let mut strips = Vec::new();
    let mut top = gap;
    for area in areas {
        let scale = (TEXT_HEIGHT / (area.bottom - area.top) as f32).clamp(1.0, 4.0);
        let strip = black_on_white(image, area).scaled(scale);
        let pieces = cut(&strip, gap);
        if pieces.last().is_some_and(|p| p.sheet.1 + gap < max_width) {
            let height = strip.height as usize;
            rows.push(SheetRow { area, scale, top, height, pieces });
            strips.push(strip);
            top += height + gap;
        }
    }
    let width = rows.iter().filter_map(|r| r.pieces.last()).map(|p| p.sheet.1).max()? + gap;
    let mut data = vec![255; width * top];
    for (row, strip) in rows.iter().zip(&strips) {
        for piece in &row.pieces {
            let (from, to) = piece.sheet;
            for y in 0..row.height {
                let source = y * strip.width as usize + piece.source;
                data[(row.top + y) * width + from..][..to - from].copy_from_slice(&strip.data[source..source + to - from]);
            }
        }
    }
    Some(Sheet { bitmap: Gray { width: width as u32, height: top as u32, data }, rows })
}

impl Sheet {
    /// Puts words read from the sheet back where they are in the image, pieces of one word joined again.
    pub fn restore(&self, read: Vec<Row>) -> Vec<Row> {
        let mut words: Vec<Token> = read.into_iter().flatten().collect();
        words.sort_by(|a, b| a.left().total_cmp(&b.left()));
        self.rows.iter().map(|row| row.restore(&words)).filter(|row| !row.is_empty()).collect()
    }
}

impl SheetRow {
    fn restore(&self, words: &[Token]) -> Row {
        let mut out: Vec<(usize, Token)> = Vec::new();
        for word in words.iter().filter(|w| w.cy > self.top as f32 && w.cy < (self.top + self.height) as f32) {
            let Some(at) = self.pieces.iter().position(|p| word.cx < (p.sheet.1 + TEXT_HEIGHT as usize / 2) as f32) else {
                continue;
            };
            let end = self.pieces.iter().position(|p| word.right() < (p.sheet.1 + TEXT_HEIGHT as usize / 2) as f32).unwrap_or(at);
            let place =
                |x: f32, piece: &Piece| self.area.left as f32 + (x - piece.sheet.0 as f32 + piece.source as f32) / self.scale;
            let (left, right) = (place(word.left(), &self.pieces[at]), place(word.right(), &self.pieces[end]));
            let cy = self.area.top as f32 + (word.cy - self.top as f32) / self.scale;
            let continues = self.pieces[at].joined && out.last().is_some_and(|(piece, _)| *piece + 1 == at);
            if continues && let Some((piece, last)) = out.last_mut() {
                *piece = end;
                last.text.push_str(&word.text);
                last.w = right - last.left();
                last.cx = right - last.w / 2.0;
                last.h = last.h.max(word.h / self.scale);
            } else {
                out.push((
                    end,
                    Token { text: word.text.clone(), cx: (left + right) / 2.0, cy, w: right - left, h: word.h / self.scale },
                ));
            }
        }
        out.into_iter().map(|(_, token)| token).collect()
    }
}

fn black_on_white(image: &Gray, area: Area) -> Gray {
    let rows = area.top..area.bottom;
    let data: Vec<u8> = rows
        .flat_map(|y| &image.data[y * image.width as usize + area.left..y * image.width as usize + area.right])
        .copied()
        .collect();
    let width = area.right - area.left;
    let blank = crate::gray::border_shade(&data, width);
    let reach = data.iter().map(|v| v.abs_diff(blank)).max().unwrap_or(0).max(1);
    let data = data.iter().map(|v| 255 - (u32::from(v.abs_diff(blank)) * 255 / u32::from(reach)) as u8).collect();
    Gray { width: width as u32, height: (area.bottom - area.top) as u32, data }
}

/// Splits a line of text at blank columns into pieces of a few letters.
fn cut(strip: &Gray, gap: usize) -> Vec<Piece> {
    let (width, height) = (strip.width as usize, strip.height as usize);
    let longest = height * 5;
    let space = height * 32 / 100;
    let blank: Vec<bool> = (0..width).map(|x| (0..height).all(|y| strip.data[y * width + x] > 215)).collect();
    // Blank runs as (start, length).
    let mut gaps: Vec<(usize, usize)> = Vec::new();
    for x in (0..width).filter(|&x| blank[x]) {
        match gaps.last_mut() {
            Some((start, length)) if *start + *length == x => *length += 1,
            _ => gaps.push((x, 1)),
        }
    }
    let mut pieces: Vec<Piece> = Vec::new();
    let (mut start, mut joined) = (0, false);
    let mut push = |start: usize, end: usize, joined: bool| {
        let from = pieces.last().map_or(gap, |p: &Piece| p.sheet.1 + gap);
        pieces.push(Piece { sheet: (from, from + end - start), source: start, joined });
    };
    while width - start > longest {
        let within = |g: &&(usize, usize)| g.0 > start + height && g.0 + g.1 / 2 < start + longest;
        let at_space = gaps.iter().filter(within).rfind(|g| g.1 >= space);
        let Some(&(at, length)) =
            at_space.or_else(|| gaps.iter().rfind(within)).or_else(|| gaps.iter().find(|g| g.0 > start + height))
        else {
            break;
        };
        let end = at + length / 2;
        push(start, end, joined);
        (start, joined) = (end, length < space);
    }
    push(start, width, joined);
    pieces
}

/// Boxes around word-shaped groups of edges outside all recognised words.
fn skipped_areas(image: &Gray, words: &[Token]) -> Vec<Area> {
    let (width, height) = (image.width as usize, image.height as usize);
    let mut edges = vec![false; width * height];
    for (row, edges) in image.data.chunks_exact(width).zip(edges.chunks_exact_mut(width)) {
        for x in 1..width {
            edges[x] = row[x].abs_diff(row[x - 1]) > EDGE;
        }
    }
    for word in words {
        let (dx, dy) = (word.w / 2.0 + 0.3 * word.h + 1.0, 0.75 * word.h + 1.0);
        let clip = |v: f32, max: usize| (v.max(0.0) as usize).min(max);
        for y in clip(word.cy - dy, height)..clip(word.cy + dy, height) {
            edges[y * width..][clip(word.cx - dx, width)..clip(word.cx + dx, width)].fill(false);
        }
    }
    let mut heights: Vec<f32> = words.iter().map(|w| w.h).collect();
    heights.sort_by(f32::total_cmp);
    let usual = heights.get(heights.len() / 2).copied().unwrap_or(12.0);
    group(&edges, width, usual.clamp(6.0, 60.0) as usize)
        .into_iter()
        .filter(|(area, count)| {
            let (w, h) = (area.right - area.left, area.bottom - area.top);
            let density = *count as f32 / (w * h) as f32;
            w >= 2 * h && (5..=80).contains(&h) && (0.08..0.65).contains(&density)
        })
        .map(|(area, _)| Area {
            left: area.left.saturating_sub(4),
            top: area.top.saturating_sub(3),
            right: (area.right + 4).min(width),
            bottom: (area.bottom + 3).min(height),
        })
        .collect()
}

/// Joins edges less than `reach` apart in a row, then runs that touch between rows.
fn group(edges: &[bool], width: usize, reach: usize) -> Vec<(Area, usize)> {
    let mut groups: Vec<(Area, usize)> = Vec::new();
    let mut open: Vec<usize> = Vec::new();
    for (y, row) in edges.chunks_exact(width).enumerate() {
        let mut runs: Vec<(usize, usize, usize)> = Vec::new();
        for x in (0..width).filter(|&x| row[x]) {
            match runs.last_mut() {
                Some((_, end, count)) if x - *end <= reach => (*end, *count) = (x + 1, *count + 1),
                _ => runs.push((x, x + 1, 1)),
            }
        }
        open.retain(|&g| groups[g].0.bottom + 2 >= y);
        for (left, right, count) in runs {
            let touching: Vec<usize> =
                open.iter().copied().filter(|&g| groups[g].0.left < right && left < groups[g].0.right).collect();
            let run = (Area { left, top: y, right, bottom: y + 1 }, count);
            let Some((&first, rest)) = touching.split_first() else {
                open.push(groups.len());
                groups.push(run);
                continue;
            };
            let others: Vec<(Area, usize)> = rest.iter().map(|&g| (groups[g].0, std::mem::take(&mut groups[g].1))).collect();
            open.retain(|g| !rest.contains(g));
            for (area, count) in others.into_iter().chain([run]) {
                let (into, total) = &mut groups[first];
                *into = Area {
                    left: into.left.min(area.left),
                    top: into.top.min(area.top),
                    right: into.right.max(area.right),
                    bottom: into.bottom.max(area.bottom),
                };
                *total += count;
            }
        }
    }
    groups.retain(|g| g.1 > 0);
    groups
}
