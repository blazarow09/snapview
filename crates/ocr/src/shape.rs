//! What a word looks like, whatever its language.

use crate::script::Script;

pub fn letters(text: &str) -> usize {
    text.chars().filter(|&c| Script::of(c).is_some()).count()
}

pub fn is_number(text: &str) -> bool {
    letters(text) == 0 && text.chars().any(|c| c.is_ascii_digit())
}

/// "am" of "10am".
pub fn without_number(text: &str) -> &str {
    text.trim_start_matches(|c: char| c.is_ascii_digit())
}

pub fn is_upper_case(text: &str) -> bool {
    !text.chars().any(char::is_lowercase)
}

/// Capitals after small letters, as in the Latin reading of Cyrillic words.
pub fn oddly_cased(text: &str) -> bool {
    text.chars().zip(text.chars().skip(1)).any(|(a, b)| a.is_lowercase() && b.is_uppercase())
}

pub fn capitalise(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map(|first| first.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

/// Capitals or symbols inside a word: signs of a recogniser reading the other script.
pub fn is_garbled(text: &str) -> bool {
    let core = text.trim_matches(|c: char| !c.is_alphanumeric());
    oddly_cased(core) || letters(core) > 0 && core.contains(|c: char| !c.is_alphanumeric() && !" .,-/'’@_".contains(c))
}
