//! Matches up the words that several recogniser passes read at the same place.

use crate::dictionary::Dictionaries;
use crate::merge::Pass;
use crate::page::{Row, Token};
use crate::script::{Script, could_be_latin};
use crate::shape::is_number;

/// One pass's reading of a spot: usually a word, sometimes a few where passes split words differently.
pub struct Reading {
    pub pass: Script,
    pub tokens: Vec<Token>,
}

impl Reading {
    pub fn text(&self) -> String {
        self.tokens.iter().map(|t| t.text.as_str()).collect::<Vec<_>>().join(" ")
    }
}

pub type Spot = Vec<Reading>;

/// Lines of the pass that suits the page best, each word with what the other passes read there.
pub fn align(mut passes: Vec<Pass>, dictionaries: &Dictionaries) -> Vec<Vec<Spot>> {
    let known = |pass: &Pass| pass.rows.iter().flatten().filter(|t| dictionaries.knows(pass.script, &t.text)).count();
    let latin = passes.iter().filter(|p| p.script == Script::Latin).map(known).max().unwrap_or(0);
    let cyrillic = |t: &&Token| Script::of_text(&t.text) == Some(Script::Cyrillic) && !could_be_latin(&t.text);
    let has_cyrillic =
        passes.iter().any(|p| p.script == Script::Cyrillic && p.rows.iter().flatten().filter(cyrillic).count() * 20 > latin);
    let wanted = if has_cyrillic { Script::Cyrillic } else { Script::Latin };
    let base = passes
        .iter()
        .position(|p| p.script == wanted && !p.rows.is_empty())
        .or_else(|| passes.iter().position(|p| !p.rows.is_empty()));
    let Some(base) = base else { return Vec::new() };
    let base = passes.remove(base);

    let mut lines: Vec<Vec<Spot>> = base
        .rows
        .into_iter()
        .map(|row| row.into_iter().map(|t| vec![Reading { pass: base.script, tokens: vec![t] }]).collect())
        .collect();
    for pass in passes {
        for row in pass.rows {
            add_row(&mut lines, row, pass.script, dictionaries);
        }
    }
    lines.iter_mut().flatten().for_each(drop_partial);
    lines
}

/// Removes readings that caught only part of what another one read, such as "C:" of a whole path.
fn drop_partial(spot: &mut Spot) {
    let width = |r: &Reading| r.tokens.last().zip(r.tokens.first()).map_or(0.0, |(last, first)| last.right() - first.left());
    let widest = spot.iter().map(width).fold(0.0, f32::max);
    spot.retain(|r| width(r) > 0.7 * widest);
}

fn add_row(lines: &mut Vec<Vec<Spot>>, row: Row, script: Script, dictionaries: &Dictionaries) {
    let mut unseen: Row = Vec::new();
    for token in row {
        let place = lines.iter().enumerate().find_map(|(l, line)| Some((l, overlapping(line, &token)?)));
        let Some((l, spots)) = place else {
            unseen.push(token);
            continue;
        };
        let line = &mut lines[l];
        for other in line.drain(spots.start + 1..spots.end).collect::<Vec<_>>() {
            join_spots(&mut line[spots.start], other);
        }
        let spot = &mut line[spots.start];
        // The last reading is this pass's own if an earlier word of this row landed on the same spot.
        match spot
            .last_mut()
            .filter(|r| r.pass == script && r.tokens.last().is_some_and(|t| t.right() <= token.cx) && spot_is_open(r, &token))
        {
            Some(reading) => reading.tokens.push(token),
            None => spot.push(Reading { pass: script, tokens: vec![token] }),
        }
    }
    let sound = |t: &Token| match t.text.chars().filter(|c| c.is_alphanumeric()).count() {
        0 | 1 => false,
        2 | 3 => is_number(&t.text) || dictionaries.knows(script, &t.text),
        _ => true,
    };
    if unseen.iter().filter(|t| sound(t)).count() * 2 < unseen.len() {
        unseen.retain(sound);
    }
    if !unseen.is_empty() {
        insert_unseen(lines, unseen, script);
    }
}

fn spot_is_open(reading: &Reading, token: &Token) -> bool {
    reading.tokens.last().is_some_and(|last| last.level_with(token))
}

fn join_spots(into: &mut Spot, from: Spot) {
    for reading in from {
        match into.iter_mut().find(|r| {
            r.pass == reading.pass && r.tokens.last().zip(reading.tokens.first()).is_some_and(|(a, b)| a.right() <= b.cx)
        }) {
            Some(existing) => existing.tokens.extend(reading.tokens),
            None => into.push(reading),
        }
    }
}

fn overlapping(line: &[Spot], token: &Token) -> Option<std::ops::Range<usize>> {
    let hits = |spot: &Spot| {
        let base = &spot[0].tokens;
        base.iter().any(|b| {
            let shared = b.right().min(token.right()) - b.left().max(token.left());
            b.level_with(token) && shared > 0.4 * b.w.min(token.w)
        })
    };
    let first = line.iter().position(hits)?;
    let last = line.iter().rposition(hits)?;
    Some(first..last + 1)
}

/// Adds words only this pass noticed: into the line they continue, or as a line of their own.
fn insert_unseen(lines: &mut Vec<Vec<Spot>>, row: Row, script: Script) {
    let spots = |row: Row| row.into_iter().map(|t| vec![Reading { pass: script, tokens: vec![t] }]);
    let near = |line: &Vec<Spot>| {
        line.iter().flat_map(|s| &s[0].tokens).any(|b| {
            let gap = (row[0].left() - b.right()).max(b.left() - row[row.len() - 1].right());
            b.level_with(&row[0]) && gap < b.h.max(row[0].h)
        })
    };
    match lines.iter().position(near) {
        Some(l) => {
            lines[l].extend(spots(row));
            lines[l].sort_by(|a, b| a[0].tokens[0].cx.total_cmp(&b[0].tokens[0].cx));
        }
        None => lines.push(spots(row).collect()),
    }
}
