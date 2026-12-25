//! Whether a word is Latin or Cyrillic, judged from its readings alone.

use crate::align::Spot;
use crate::dictionary::{Dictionaries, is_abbreviation};
use crate::script::{Script, are_twins, has_unmistakable, to_script, unify};
use crate::shape::{is_garbled, is_number, is_upper_case, letters};

/// What the readings of a word say about its script.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Evidence {
    Number,
    /// One known in Latin, which says nothing about the words around it.
    Abbreviation,
    /// Beyond doubt, so it speaks for the words around it too.
    Settled(Script),
    /// Drawn the same in both scripts, but a word in only one of the languages.
    Hint(Script),
    Open,
}

pub fn weigh(spot: &Spot, dictionaries: &Dictionaries) -> Evidence {
    use Evidence::{Abbreviation, Hint, Number, Open, Settled};
    use Script::{Cyrillic, Latin};
    let texts = |script| spot.iter().filter(move |r| r.pass == script).map(|r| unify(&r.text())).collect::<Vec<String>>();
    let (latin, cyrillic) = (texts(Latin), texts(Cyrillic));
    // The word most readings agree on; a single one may be a word by accident, and so may any abbreviation.
    let passes = latin.len().max(cyrillic.len());
    let word = |script, texts: &[String]| {
        let agreed = |t: &&String| texts.iter().filter(|u| u == t).count() * 2 > passes;
        let known = |t: &&String| {
            let long_enough = letters(t) > if is_upper_case(t) { 3 } else { 1 };
            long_enough && Script::of_text(t) == Some(script) && dictionaries.knows(script, t)
        };
        texts.iter().find(|t| agreed(t) && known(t)).cloned()
    };
    let (latin_word, cyrillic_word) = (word(Latin, &latin), word(Cyrillic, &cyrillic));

    let letter = most(&cyrillic, |t| letters(t) == 1 && !t.contains(['З', 'з', 'Б', 'О', 'о']));
    if cyrillic_word.is_none() && !letter && most(&latin, is_number) || latin_word.is_none() && most(&cyrillic, is_number) {
        return Number;
    }
    if cyrillic_word.is_none() && most(&latin, is_abbreviation) {
        return Abbreviation;
    }
    // The Cyrillic recogniser knows both alphabets, and names Latin letters that Cyrillic does not have.
    let foreign = |t: &str| Script::of_text(t) == Some(Latin) && to_script(t, Cyrillic).is_none();
    if most(&cyrillic, foreign) || cyrillic_word.is_none() && latin.iter().any(|t| is_address(t)) {
        return Settled(Latin);
    }
    if cyrillic.iter().all(|t| letters(t) == 0) {
        return if latin.iter().any(|t| letters(t) > 1) { Settled(Latin) } else { Open };
    }
    if latin.is_empty() {
        return Settled(Cyrillic);
    }
    let garbled =
        ((latin_word.is_none() || cyrillic_word.is_some()) && most(&latin, is_garbled), cyrillic.iter().all(|t| is_garbled(t)));
    let code = most(&cyrillic, |t| t.contains(|c: char| c.is_ascii_digit()));
    if garbled.0 != garbled.1 && !code {
        return Settled(if garbled.0 { Cyrillic } else { Latin });
    }
    if have_small_capitals(&latin, &cyrillic) {
        return Settled(Cyrillic);
    }

    let unmistakable = most(&cyrillic, |t| Script::of_text(t) == Some(Cyrillic) && has_unmistakable(t));
    let cyrillic_only = || cyrillic.iter().filter(|c| Script::of_text(c) != Some(Latin));
    let twins = latin.iter().any(|l| cyrillic_only().any(|c| are_twins(l, c)));
    // Bulgarian has no I, and the recogniser for Cyrillic knows when it reads Latin words.
    let latin_looks = twins && most(&latin, |t| t.contains('I')) || cyrillic_only().next().is_none();
    match (latin_word, cyrillic_word) {
        (_, None) if latin_looks => Hint(Latin),
        // Without tall letters the case is a guess, so this may be an abbreviation.
        (None, Some(c))
            if twins
                && letters(&c) < 4
                && most(&latin, |t| is_upper_case(t) && dictionaries.knows(Latin, t) || is_abbreviation(t)) =>
        {
            Open
        }
        (Some(_), None) if twins => Hint(Latin),
        // An abbreviation, which no dictionary knows.
        (_, None) if unmistakable && most(&cyrillic, |t| letters(t) < 4) => Hint(Cyrillic),
        (None, Some(_)) if twins => Hint(Cyrillic),
        (Some(_), None) => Settled(Latin),
        (None, Some(_)) => Settled(Cyrillic),
        _ if unmistakable => Settled(Cyrillic),
        // Few long Bulgarian words can be taken for English ones.
        (Some(l), Some(c)) if !twins && letters(&l) > 3 && letters(&l) <= letters(&c) + 1 && !l.contains('-') => Settled(Latin),
        (Some(l), Some(c)) if letters(&l) != letters(&c) => Hint(Cyrillic),
        // Of the words of one letter, only "a" and "I" are English.
        _ if cyrillic.iter().all(|t| t.chars().all(|c| "вгексоуилня".contains(c))) => Hint(Cyrillic),
        (None, None) if !twins && most(&cyrillic, |t| letters(t) > 1) => Hint(Cyrillic),
        _ => Open,
    }
}

fn most(texts: &[String], test: impl Fn(&str) -> bool) -> bool {
    !texts.is_empty() && texts.iter().filter(|t| test(t)).count() * 2 >= texts.len()
}

/// Whether the Latin readings have capitals where the Cyrillic ones have small letters: в, к, м, н and т look
/// like small capitals.
fn have_small_capitals(latin: &[String], cyrillic: &[String]) -> bool {
    let mixed = |t: &str| t.contains(char::is_uppercase) && t.contains(char::is_lowercase);
    most(cyrillic, mixed) && most(latin, |t| letters(t) > 1 && is_upper_case(t))
        || cyrillic.iter().all(|t| t.starts_with(['в', 'к', 'м', 'н', 'т']))
            && most(latin, |t| t.starts_with(char::is_uppercase) && mixed(t))
}

/// URLs, paths and mail addresses, which are Latin in any language.
fn is_address(text: &str) -> bool {
    let mail = text.split_once('@').is_some_and(|(_, host)| host.trim_end_matches('.').contains('.'));
    mail || ["://", "www.", ":\\"].iter().any(|mark| text.contains(mark))
}
