//! Which of the installed recognisers to use.

use crate::script::Script;

/// One recogniser per script, chosen in the order of the user's languages and then the installed ones. When
/// none is for Latin or Cyrillic, the first installed one still reads its own script, and Latin with it.
pub fn pick(installed: &[String], preferred: &[String]) -> Vec<(Script, String)> {
    let primary = |tag: &str| tag.split('-').next().unwrap_or(tag).to_ascii_lowercase();
    let picked: Vec<(Script, String)> = [Script::Latin, Script::Cyrillic]
        .into_iter()
        .filter_map(|script| {
            let fitting = || installed.iter().filter(move |tag| Script::of_language(tag) == Some(script));
            let same = |wanted: &String| fitting().find(|tag| tag.eq_ignore_ascii_case(wanted));
            let related = |wanted: &String| fitting().find(|tag| primary(tag) == primary(wanted));
            let tag = preferred.iter().find_map(|wanted| same(wanted).or_else(|| related(wanted)));
            let favourite = || fitting().find(|tag| *tag == "en-US" || primary(tag) == "bg");
            Some((script, tag.or_else(favourite).or_else(|| fitting().next())?.clone()))
        })
        .collect();
    if picked.is_empty() { installed.first().map(|tag| (Script::Latin, tag.clone())).into_iter().collect() } else { picked }
}

/// The script the user reads most, for words nothing else is known about.
pub fn usual_script(preferred: &[String]) -> Script {
    preferred.iter().find_map(|tag| Script::of_language(tag)).unwrap_or(Script::Latin)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tags(tags: &[&str]) -> Vec<String> {
        tags.iter().map(|t| t.to_string()).collect()
    }

    fn picked(installed: &[&str], preferred: &[&str]) -> Vec<String> {
        pick(&tags(installed), &tags(preferred)).into_iter().map(|p| p.1).collect()
    }

    #[test]
    fn the_users_own_languages_come_first() {
        let installed = ["bg", "de-DE", "en-GB", "en-US", "ru"];
        assert_eq!(picked(&installed, &["de-DE", "ru"]), ["de-DE", "ru"]);
        assert_eq!(picked(&installed, &["de-AT"]), ["de-DE", "bg"]);
        assert_eq!(picked(&installed, &["bg-BG", "en-GB"]), ["en-GB", "bg"]);
        assert_eq!(picked(&installed, &["bg"]), ["en-US", "bg"]);
        assert_eq!(picked(&installed, &[]), ["en-US", "bg"]);
        assert_eq!(picked(&["fr-FR"], &["bg"]), ["fr-FR"]);
    }

    #[test]
    fn any_recogniser_is_better_than_none() {
        assert_eq!(picked(&["ja"], &["ja"]), ["ja"]);
        assert_eq!(picked(&["el", "ja"], &["bg"]), ["el"]);
        assert!(picked(&[], &["en-US"]).is_empty());
    }

    #[test]
    fn doubtful_words_follow_the_users_first_language() {
        assert_eq!(usual_script(&tags(&["bg", "en-US"])), Script::Cyrillic);
        assert_eq!(usual_script(&tags(&["ja", "en-US", "bg"])), Script::Latin);
        assert_eq!(usual_script(&[]), Script::Latin);
    }
}
