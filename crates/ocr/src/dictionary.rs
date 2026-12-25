//! Word lookup through the Windows spell checker, used only to choose between readings.

use crate::script::Script;
use crate::shape::{capitalise, is_upper_case, letters, oddly_cased};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Mutex;
use windows::Win32::Globalization::{ISpellChecker, ISpellCheckerFactory, SpellCheckerFactory};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::core::{AgileReference, HSTRING, Result};

/// Latin abbreviations in letters that Cyrillic has too. The spell checker accepts anything in capitals, and in
/// Bulgarian text these would turn Cyrillic. Those that also stand for something in Bulgarian are left out.
const ABBREVIATIONS: [&str; 26] = [
    "A3", "A4", "A5", "AA", "AAA", "ABC", "AC", "BMX", "BTC", "CEO", "CO2", "COM", "CPU", "HP", "HTC", "KB", "MB", "MP3", "MP4",
    "OEM", "OK", "PC", "PCB", "PHP", "TCP", "XP",
];

pub fn is_abbreviation(text: &str) -> bool {
    let core = text.trim_matches(|c: char| !c.is_alphanumeric());
    ABBREVIATIONS.contains(&core) || core == "0K"
}

/// Without an installed spelling dictionary every word is unknown.
pub struct Dictionary {
    checker: Option<ISpellChecker>,
    seen: RefCell<HashMap<String, bool>>,
}

impl Dictionary {
    pub fn open(tag: &str) -> Dictionary {
        Dictionary { checker: checker(tag).ok(), seen: RefCell::default() }
    }

    /// Whether `text` holds letters and all its words are spelled correctly.
    pub fn knows(&self, text: &str) -> bool {
        let Some(checker) = &self.checker else { return false };
        if !text.chars().any(char::is_alphabetic) {
            return false;
        }
        if let Some(&known) = self.seen.borrow().get(text) {
            return known;
        }
        let known = has_no_errors(checker, text);
        self.seen.borrow_mut().insert(text.to_owned(), known);
        known
    }
}

/// Checkers stay open for the life of the process: releasing the last one takes Windows 200 ms.
fn checker(tag: &str) -> Result<ISpellChecker> {
    static OPEN: Mutex<Vec<(String, AgileReference<ISpellChecker>)>> = Mutex::new(Vec::new());
    let mut open = OPEN.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, checker)) = open.iter().find(|(t, _)| t == tag) {
        return checker.resolve();
    }
    let checker = unsafe {
        let factory: ISpellCheckerFactory = CoCreateInstance(&SpellCheckerFactory, None, CLSCTX_INPROC_SERVER)?;
        factory.CreateSpellChecker(&HSTRING::from(tag))?
    };
    open.push((tag.to_owned(), AgileReference::new(&checker)?));
    Ok(checker)
}

fn has_no_errors(checker: &ISpellChecker, text: &str) -> bool {
    let Ok(errors) = (unsafe { checker.Check(&HSTRING::from(text)) }) else { return false };
    let mut first = None;
    unsafe { errors.Next(&mut first) }.is_ok() && first.is_none()
}

pub struct Dictionaries {
    pub latin: Dictionary,
    pub cyrillic: Dictionary,
}

impl Dictionaries {
    pub fn knows(&self, script: Script, text: &str) -> bool {
        // The spell checker passes over capitals, digits and symbols instead of rejecting them.
        let plain = |word: &str| {
            word.trim_matches(|c: char| !c.is_alphanumeric()).chars().all(|c| c.is_alphabetic() || "-'’".contains(c))
        };
        if !text.split(' ').all(plain) {
            return false;
        }
        if oddly_cased(text) {
            // Names like "MacBook" are made of words.
            return script == Script::Latin && parts(text).iter().all(|part| letters(part) > 2 && self.latin.knows(part));
        }
        let dictionary = match script {
            Script::Latin => &self.latin,
            Script::Cyrillic => &self.cyrillic,
        };
        if letters(text) > 1 && is_upper_case(text) {
            let small = text.to_lowercase();
            return dictionary.knows(&small) || dictionary.knows(&capitalise(&small));
        }
        dictionary.knows(text)
    }
}

/// `text` cut before every capital that follows a small letter.
fn parts(text: &str) -> Vec<String> {
    let mut parts = vec![String::new()];
    let mut small = false;
    for c in text.chars() {
        if small && c.is_uppercase() {
            parts.push(String::new());
        }
        small = c.is_lowercase();
        parts.last_mut().unwrap_or(&mut String::new()).push(c);
    }
    parts
}
