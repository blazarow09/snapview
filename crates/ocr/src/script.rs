//! Telling Latin from Cyrillic, and the letters that look the same in both.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Script {
    #[default]
    Latin,
    Cyrillic,
}

impl Script {
    pub fn of(c: char) -> Option<Script> {
        match c {
            '\u{400}'..='\u{52F}' => Some(Script::Cyrillic),
            c if c.is_alphabetic() && c < '\u{250}' => Some(Script::Latin),
            _ => None,
        }
    }

    /// The script of all letters in `text`; `None` when it has no letters or mixes scripts.
    pub fn of_text(text: &str) -> Option<Script> {
        let mut scripts = text.chars().filter_map(Script::of);
        let first = scripts.next()?;
        scripts.all(|s| s == first).then_some(first)
    }

    /// The script a language's recogniser is meant for, from its BCP-47 tag.
    pub fn of_language(tag: &str) -> Option<Script> {
        let primary = tag.split('-').next().unwrap_or(tag).to_ascii_lowercase();
        if tag.contains("-Cyrl") || ["bg", "ru", "uk", "be", "mk", "kk", "ky", "mn"].contains(&primary.as_str()) {
            Some(Script::Cyrillic)
        } else if ["zh", "ja", "ko", "ar", "el", "he", "th", "hi"].contains(&primary.as_str())
            || (primary == "sr" && !tag.contains("-Latn"))
        {
            None
        } else {
            Some(Script::Latin)
        }
    }
}

const TWINS: [(char, char); 19] = [
    ('A', 'А'),
    ('B', 'В'),
    ('E', 'Е'),
    ('K', 'К'),
    ('M', 'М'),
    ('H', 'Н'),
    ('O', 'О'),
    ('P', 'Р'),
    ('C', 'С'),
    ('T', 'Т'),
    ('Y', 'У'),
    ('X', 'Х'),
    ('a', 'а'),
    ('e', 'е'),
    ('o', 'о'),
    ('p', 'р'),
    ('c', 'с'),
    ('y', 'у'),
    ('x', 'х'),
];

fn twin(c: char, script: Script) -> Option<char> {
    TWINS.iter().find_map(|&(latin, cyrillic)| match script {
        Script::Latin if c == cyrillic => Some(latin),
        Script::Cyrillic if c == latin => Some(cyrillic),
        _ => None,
    })
}

/// `text` written wholly in `script`, if its other letters all have a twin there.
pub fn to_script(text: &str, script: Script) -> Option<String> {
    text.chars().map(|c| if Script::of(c).is_none_or(|s| s == script) { Some(c) } else { twin(c, script) }).collect()
}

/// Rewrites look-alike letters so that every run of letters is in one script where that is possible.
pub fn unify(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut run: Vec<char> = Vec::new();
    for c in text.chars().chain(['\0']) {
        if Script::of(c).is_some() {
            run.push(c);
            continue;
        }
        out.push_str(&unify_run(&run));
        run.clear();
        if c != '\0' {
            out.push(c);
        }
    }
    out
}

fn unify_run(run: &[char]) -> String {
    let text: String = run.iter().collect();
    let cyrillic = run.iter().filter(|&&c| Script::of(c) == Some(Script::Cyrillic)).count();
    let order = if cyrillic * 2 >= run.len() { [Script::Cyrillic, Script::Latin] } else { [Script::Latin, Script::Cyrillic] };
    order.into_iter().find_map(|script| to_script(&text, script)).unwrap_or(text)
}

/// Whether every letter is one the Cyrillic recogniser also reports for Latin text, as in "оп" for "on".
pub fn could_be_latin(text: &str) -> bool {
    text.chars().all(|c| Script::of(c) != Some(Script::Cyrillic) || "авгдеиклмнопрстухъьАВЕКМНОРСТУХЪЬ".contains(c))
}

/// Whether both are drawn with the same shapes, whatever the case: the recognisers often get that wrong for
/// words without tall letters.
pub fn are_twins(latin: &str, cyrillic: &str) -> bool {
    let shape = |text: &str| text.to_uppercase().replace('0', "O").replace(['1', '[', '|'], "I");
    let cyrillic = cyrillic.replace('г', "r").replace('п', "n").replace(['и', 'И'], "U");
    to_script(&shape(&cyrillic), Script::Latin).is_some_and(|t| t == shape(latin))
}

/// Whether `text` has Cyrillic letters no Latin word is taken for.
pub fn has_unmistakable(text: &str) -> bool {
    text.chars().any(|c| "жйфцчшщюябЖЙЛДБГПФЦЧШЩЮЯ".contains(c))
}
