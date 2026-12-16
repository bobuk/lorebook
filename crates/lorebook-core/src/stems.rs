//! Words and English stems for search (decision 17): only agents read and write memory,
//! in English, so one stemmer.

use rust_stemmers::{Algorithm, Stemmer};

/// The words of a text: runs of letters and digits.
pub fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty())
}

thread_local! {
    static EN: Stemmer = Stemmer::create(Algorithm::English);
}

/// The stem of one word, lower-case.
pub fn stem(word: &str) -> String {
    let lower = word.to_lowercase();
    EN.with(|s| s.stem(&lower).into_owned())
}

/// The stems of a text, joined by spaces.
pub fn stems(text: &str) -> String {
    words(text).map(stem).collect::<Vec<_>>().join(" ")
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
