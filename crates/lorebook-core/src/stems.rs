//! Words and stems for search (decision 17). Agents write memory in English, so ASCII words
//! take English stems. A host whose people write in another language (cm translates for
//! them) names it in [search] language: words that are not ASCII take its stems.

use rust_stemmers::{Algorithm, Stemmer};

/// The words of a text: runs of letters and digits.
pub fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty())
}

thread_local! {
    static EN: Stemmer = Stemmer::create(Algorithm::English);
}

/// The languages lb stems, by name and ISO 639-1 code.
const LANGUAGES: [(&str, &str, Algorithm); 18] = [
    ("arabic", "ar", Algorithm::Arabic),
    ("danish", "da", Algorithm::Danish),
    ("dutch", "nl", Algorithm::Dutch),
    ("english", "en", Algorithm::English),
    ("finnish", "fi", Algorithm::Finnish),
    ("french", "fr", Algorithm::French),
    ("german", "de", Algorithm::German),
    ("greek", "el", Algorithm::Greek),
    ("hungarian", "hu", Algorithm::Hungarian),
    ("italian", "it", Algorithm::Italian),
    ("norwegian", "no", Algorithm::Norwegian),
    ("portuguese", "pt", Algorithm::Portuguese),
    ("romanian", "ro", Algorithm::Romanian),
    ("russian", "ru", Algorithm::Russian),
    ("spanish", "es", Algorithm::Spanish),
    ("swedish", "sv", Algorithm::Swedish),
    ("tamil", "ta", Algorithm::Tamil),
    ("turkish", "tr", Algorithm::Turkish),
];

/// The canonical name of a language given by name or code, if lb stems it.
pub fn language(name: &str) -> Option<&'static str> {
    let n = name.trim().to_ascii_lowercase();
    LANGUAGES
        .iter()
        .find(|(l, c, _)| *l == n || *c == n)
        .map(|(l, _, _)| *l)
}

fn algorithm(name: &str) -> Option<Algorithm> {
    LANGUAGES.iter().find(|(l, _, _)| *l == name).map(|(_, _, a)| *a)
}

/// The English stem of one word, lower-case.
pub fn stem(word: &str) -> String {
    let lower = word.to_lowercase();
    EN.with(|s| s.stem(&lower).into_owned())
}

/// The English stems of a text, joined by spaces.
pub fn stems(text: &str) -> String {
    stems_in(text, None)
}

/// The stems of a text: English for ASCII words, the language's for the others (lower-case
/// words when there is none).
pub fn stems_in(text: &str, lang: Option<&str>) -> String {
    let other = lang.and_then(algorithm).map(Stemmer::create);
    words(text)
        .map(|w| {
            if w.is_ascii() {
                stem(w)
            } else {
                let lower = w.to_lowercase();
                match &other {
                    Some(s) => s.stem(&lower).into_owned(),
                    None => lower,
                }
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn word_forms_share_a_stem() {
        assert_eq!(stem("Deploys"), stem("deploying"));
        assert_eq!(stems("merge-train conflicts"), "merg train conflict");
    }
}

#[cfg(test)]
mod language_tests {
    use super::*;

    #[test]
    fn other_languages_stem_their_own_words() {
        assert_eq!(language("RU"), Some("russian"));
        assert_eq!(language("klingon"), None);
        assert_eq!(
            stems_in("Deploys выкладки выкладка", Some("russian")),
            "deploy выкладк выкладк"
        );
        assert_eq!(stems_in("Deploys выкладки", None), "deploy выкладки");
    }
}
