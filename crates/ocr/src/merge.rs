//! Combines what several recogniser passes read into one text.
//!
//! The Cyrillic recogniser also reads Latin, but reports short Latin words in look-alike letters ("оп" for
//! "on"); the Latin one turns all Cyrillic into nonsense. So the script of each word is settled first, from
//! dictionaries and the words around it, and only then the best reading in that script.

use crate::align::{Spot, align};
use crate::dictionary::Dictionaries;
use crate::evidence::{Evidence, weigh};
use crate::page::Row;
use crate::reading::{Around, best_reading};
use crate::script::Script;
use crate::spacing::{close_gaps, close_quotes};

pub struct Pass {
    pub script: Script,
    pub rows: Vec<Row>,
}

/// `usual` is the script to assume where nothing speaks for either.
pub fn merge(passes: Vec<Pass>, usual: Script, dictionaries: &Dictionaries) -> Vec<Row> {
    // Without a recogniser for the other script there is nothing to compare, so its word is taken.
    let alone = passes.windows(2).all(|p| p[0].script == p[1].script);
    let lines = align(passes, dictionaries);
    let evidence: Vec<Vec<Evidence>> =
        lines.iter().map(|line| line.iter().map(|spot| weigh(spot, dictionaries)).collect()).collect();
    let page = prevailing(evidence.iter().flatten());
    lines
        .into_iter()
        .zip(&evidence)
        .map(|(line, evidence)| {
            let of = |i: usize| if alone { as_read(&line[i]) } else { script(evidence, i, page, usual) };
            let scripts = (0..line.len()).map(of).collect();
            read_line(line, scripts, evidence, dictionaries)
        })
        .filter(|row| !row.is_empty())
        .collect()
}

/// The recogniser for Cyrillic reads Latin words too.
fn as_read(spot: &Spot) -> Script {
    let is_latin = spot.iter().all(|r| Script::of_text(&r.text()) == Some(Script::Latin));
    spot.first().filter(|_| !is_latin).map_or(Script::Latin, |r| r.pass)
}

/// The script of nearly all settled words.
fn prevailing<'a>(evidence: impl Iterator<Item = &'a Evidence>) -> Option<Script> {
    let mut counts = [0, 0];
    for e in evidence {
        match e {
            Evidence::Settled(Script::Latin) => counts[0] += 1,
            Evidence::Settled(Script::Cyrillic) => counts[1] += 1,
            _ => {}
        }
    }
    match counts {
        [latin, cyrillic] if latin > 9 * cyrillic => Some(Script::Latin),
        [latin, cyrillic] if cyrillic > 9 * latin => Some(Script::Cyrillic),
        _ => None,
    }
}

/// A word in doubt goes with the settled words nearest to it, else with the page, and only then its own way.
fn script(line: &[Evidence], i: usize, page: Option<Script>, usual: Script) -> Script {
    let near = |kind: fn(Script) -> Evidence| {
        let pull = |script| -> f32 {
            let others = line.iter().enumerate().filter(|&(j, e)| j != i && *e == kind(script));
            others.map(|(j, _)| 1.0 / i.abs_diff(j) as f32).sum()
        };
        // A hint counts as much as one word right beside it.
        let own = |script| if line[i] == Evidence::Hint(script) { 1.0 } else { 0.0 };
        let (latin, cyrillic) = (pull(Script::Latin), pull(Script::Cyrillic));
        if latin + cyrillic == 0.0 {
            return None;
        }
        let (latin, cyrillic) = (latin + own(Script::Latin), cyrillic + own(Script::Cyrillic));
        (latin != cyrillic).then_some(if latin > cyrillic { Script::Latin } else { Script::Cyrillic })
    };
    match line[i] {
        // The Latin recogniser misreads digits less often.
        Evidence::Number | Evidence::Abbreviation => Script::Latin,
        Evidence::Settled(script) => script,
        Evidence::Hint(script) => near(Evidence::Settled).or(page).unwrap_or(script),
        Evidence::Open => near(Evidence::Settled).or(page).or_else(|| near(Evidence::Hint)).unwrap_or(usual),
    }
}

fn read_line(line: Vec<Spot>, scripts: Vec<Script>, evidence: &[Evidence], dictionaries: &Dictionaries) -> Row {
    let words = || scripts.iter().zip(evidence).filter(|(_, e)| **e != Evidence::Number);
    let cyrillic_line = words().filter(|(s, _)| **s == Script::Cyrillic).count() * 2 > words().count();
    let mut row = Row::new();
    for ((spot, script), evidence) in line.into_iter().zip(scripts.iter().copied()).zip(evidence) {
        let sentence_start = row.last().is_none_or(|t| t.text.ends_with(['.', '!', '?']));
        let around = Around { script, number: *evidence == Evidence::Number, sentence_start, cyrillic_line };
        row.extend(best_reading(spot, around, dictionaries));
    }
    let mut row = close_gaps(row);
    if cyrillic_line {
        close_quotes(&mut row);
    }
    row
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dictionary::Dictionary;
    use crate::page::Token;
    use Script::{Cyrillic, Latin};

    /// Merges what recognisers would have read; words at the same place are written one below the other.
    fn merged(readings: &[(Script, &str)], usual: Script) -> String {
        crate::engine::init();
        let row = |text: &str| -> Row {
            let token =
                |(i, text): (usize, &str)| Token { text: text.to_owned(), cx: i as f32 * 100.0, cy: 10.0, w: 80.0, h: 20.0 };
            text.split(' ').enumerate().map(token).collect()
        };
        let passes = readings.iter().map(|&(script, text)| Pass { script, rows: vec![row(text)] }).collect();
        let dictionaries = Dictionaries { latin: Dictionary::open("en-US"), cyrillic: Dictionary::open("bg") };
        let words = merge(passes, usual, &dictionaries).into_iter().flatten().map(|t| t.text);
        words.collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn ties_go_to_the_usual_script() {
        for (latin, cyrillic) in [("CAT", "САТ"), ("Hello", "Нено"), ("Mope", "Море"), ("ABC", "АВС")] {
            let readings = [(Latin, latin), (Cyrillic, cyrillic)];
            assert_eq!(merged(&readings, Latin), latin);
        }
        assert_eq!(merged(&[(Latin, "CAT"), (Cyrillic, "САТ")], Cyrillic), "САТ");
        assert_eq!(merged(&[(Latin, "Mope"), (Cyrillic, "Море")], Cyrillic), "Море");
    }

    #[test]
    fn other_words_settle_what_looks_the_same() {
        assert_eq!(merged(&[(Latin, "3anMB Mope"), (Cyrillic, "Залив Море")], Latin), "Залив Море");
        assert_eq!(merged(&[(Latin, "They Mope"), (Cyrillic, "They Море")], Cyrillic), "They Mope");
        assert_eq!(merged(&[(Latin, "Connect COM port"), (Cyrillic, "Connect СОМ рогт")], Cyrillic), "Connect COM port");
        assert_eq!(merged(&[(Latin, "KJIVIKHM OK"), (Cyrillic, "Кликни ОК")], Cyrillic), "Кликни OK");
    }

    #[test]
    fn a_single_recogniser_has_the_last_word() {
        for text in ["Hello CAT", "Page 10", "TOP", "HOBO"] {
            assert_eq!(merged(&[(Latin, text), (Latin, text)], Cyrillic), text);
            assert_eq!(merged(&[(Cyrillic, text)], Latin), text);
        }
        assert_eq!(merged(&[(Cyrillic, "Море и CAT")], Latin), "Море и CAT");
    }
}
