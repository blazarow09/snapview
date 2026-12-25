//! Picks and mends the best reading of a word once its script is known.

use crate::align::{Reading, Spot};
use crate::dictionary::{Dictionaries, Dictionary};
use crate::page::Token;
use crate::script::{Script, to_script, unify};
use crate::shape::{capitalise, is_number, is_upper_case, letters, without_number};
use std::cmp::Reverse;

/// What the line settles about a spot.
#[derive(Clone, Copy, Default)]
pub struct Around {
    pub script: Script,
    pub number: bool,
    pub sentence_start: bool,
    pub cyrillic_line: bool,
}

pub fn best_reading(
    spot: Spot,
    Around { script, number, sentence_start, cyrillic_line }: Around,
    dictionaries: &Dictionaries,
) -> Vec<Token> {
    let native = |text: &str| to_script(text, script).unwrap_or_else(|| unify(text));
    let texts: Vec<String> = spot.iter().map(|r| native(&r.text())).collect();
    let score = |i: usize| {
        let (reading, text) = (&spot[i], &texts[i]);
        let foreign = text.chars().any(|c| Script::of(c).is_some_and(|s| s != script));
        let known = if number {
            is_number(text)
        } else {
            dictionaries.knows(script, text) || dictionaries.knows(script, without_number(text))
        };
        // The other recogniser agrees less often, having misread the case.
        let votes: i32 =
            texts.iter().zip(&spot).filter(|(t, _)| *t == text).map(|(_, r)| if r.pass == script { 7 } else { 3 }).sum();
        let points = [(!foreign, 100), (known, 20), (reading.pass == script, 5)].iter().filter(|p| p.0).map(|p| p.1).sum::<i32>();
        (points + votes - 5 * reading.tokens.len() as i32, Reverse(i))
    };
    let Some(best) = (0..spot.len()).max_by_key(|&i| score(i)) else { return Vec::new() };
    let tail = usual_tail(&texts, best);
    let own = texts.iter().zip(&spot).filter(|(_, r)| r.pass == script).map(|(t, _)| t);
    let capital =
        sentence_start.then(|| capitalised(own, &texts[best]).or_else(|| with_capital_i(&texts, best, dictionaries))).flatten();
    let b = |t: &Reading| t.pass == Script::Latin && t.text() == "B";
    let is_v = script == Script::Cyrillic
        && !sentence_start
        && letters(&texts[best]) == 1
        && texts[best].len() == 2
        && spot.iter().any(b)
        && !spot.iter().any(|r| r.pass == Script::Latin && !b(r));
    let mut tokens = spot.into_iter().nth(best).map(|r| r.tokens).unwrap_or_default();
    tokens.iter_mut().for_each(|t| t.text = native(&t.text));
    if is_v {
        // The Cyrillic recogniser wavers between в, Б and Е in small print; the Latin one always says B.
        tokens[0].text = "в".to_owned();
    }
    if cyrillic_line
        && let [token] = tokens.as_mut_slice()
        && let Some(number) = texts.iter().find_map(|t| numero(t))
    {
        token.text = number;
    }
    if let (Some(first), Some(capital)) = (tokens.first_mut(), capital) {
        first.text = capital + first.text.trim_start_matches(char::is_alphabetic);
    }
    if let (Some(last), Some(tail)) = (tokens.last_mut(), tail) {
        last.text.truncate(last.text.len() - tail_of(&last.text).len());
        last.text.push_str(&tail);
    }
    if script == Script::Latin && !number {
        tokens.iter_mut().for_each(|t| t.text = respell(&t.text, &dictionaries.latin));
    }
    tokens
}

/// Settles l, I and 1, which many fonts draw alike, and o and 0, where only one spelling gives a word.
fn respell(text: &str, dictionary: &Dictionary) -> String {
    let fix = |run: &str| {
        // "0K" is OK.
        if let Some(rest) = run.strip_prefix('0').filter(|rest| !rest.is_empty() && rest.chars().all(char::is_uppercase)) {
            return format!("O{rest}");
        }
        // Digits in front are a number with its unit, as in "10ft".
        if letters(run) < 2
            || run.starts_with(|c: char| c.is_ascii_digit())
            || !run.contains(['0', '1', 'I'])
            || is_upper_case(run)
            || dictionary.knows(run) && !run.contains(['0', '1'])
        {
            return run.to_owned();
        }
        let spelled = run.replace(['1', 'I'], "l").replace('0', "o");
        if spelled.chars().all(char::is_alphabetic) && dictionary.knows(&spelled) { spelled } else { run.to_owned() }
    };
    let mut out = String::with_capacity(text.len());
    for run in text.split_inclusive(|c: char| !c.is_alphanumeric()) {
        let word = run.trim_end_matches(|c: char| !c.is_alphanumeric());
        out.push_str(&fix(word));
        out.push_str(&run[word.len()..]);
    }
    out
}

/// "№" is unknown to both recognisers, which report "NQ" or "Ne".
fn numero(text: &str) -> Option<String> {
    let digits = text.strip_prefix("NQ").or_else(|| text.strip_prefix("Ne"))?;
    digits.starts_with(|c: char| c.is_ascii_digit()).then(|| format!("№{digits}"))
}

/// The first word as another reading has it, when that differs only in a leading capital: at the start of a
/// sentence a small letter is more likely a misread capital of the same shape.
fn capitalised<'a>(mut others: impl Iterator<Item = &'a String>, own: &str) -> Option<String> {
    let word = |t: &str| t.chars().take_while(|c| c.is_alphabetic()).collect::<String>();
    let own = word(own);
    let capital = capitalise(&own);
    (capital != own && letters(&own) > 1 && others.any(|t| word(t) == capital)).then_some(capital)
}

/// "Iain" for "lain": a sentence starts with I rather than l where both give a word.
fn with_capital_i(texts: &[String], best: usize, dictionaries: &Dictionaries) -> Option<String> {
    let word = format!("I{}", texts[best].strip_prefix('l')?);
    (texts.contains(&word) && dictionaries.knows(Script::Latin, &word))
        .then(|| word.chars().take_while(|c| c.is_alphabetic()).collect())
}

/// Closing punctuation most readings agree on; a full stop is often taken for a dash, a comma for a colon.
fn usual_tail(texts: &[String], best: usize) -> Option<String> {
    let votes = |tail: &str| texts.iter().filter(|t| tail_of(t) == tail).count();
    let own = tail_of(&texts[best]);
    let winner = texts.iter().map(|t| tail_of(t)).max_by_key(|t| votes(t))?;
    (votes(winner) > votes(own) && own.len() < texts[best].len()).then(|| winner.to_owned())
}

fn tail_of(text: &str) -> &str {
    &text[text.trim_end_matches(|c: char| !c.is_alphanumeric()).len()..]
}
