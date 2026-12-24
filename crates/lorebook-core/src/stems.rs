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

fn cyrillic(c: char) -> bool {
    ('\u{0400}'..='\u{04FF}').contains(&c)
}

/// Whether a word has Cyrillic letters.
pub(crate) fn is_cyrillic(word: &str) -> bool {
    word.chars().any(cyrillic)
}

/// A word as search compares it: lower-case, ё as е.
pub(crate) fn plain(word: &str) -> String {
    let lower = word.to_lowercase();
    if lower.contains('ё') {
        lower.replace('ё', "е")
    } else {
        lower
    }
}

/// English forms a stemmer cannot lead back to their word: the word, then its forms.
const IRREGULAR: &str = "\
    become became|begin began begun|bind bound|bite bit bitten|blow blew blown|break broke broken|bring brought|\
    build built|buy bought|catch caught|choose chose chosen|come came|deal dealt|dig dug|do did done does|\
    draw drew drawn|drive drove driven|eat ate eaten|fall fell fallen|feed fed|feel felt|fight fought|find found|\
    fly flew flown|forbid forbade forbidden|forget forgot forgotten|freeze froze frozen|get got gotten|\
    give gave given|go went gone goes|grow grew grown|hang hung|have had has|hear heard|hide hid hidden|hold held|\
    keep kept|know knew known|lead led|leave left|lend lent|lose lost|make made|mean meant|meet met|pay paid|\
    ride rode ridden|ring rang rung|rise rose risen|run ran|say said|see saw seen|sell sold|send sent|\
    shake shook shaken|shoot shot|show shown|sing sang sung|sink sank sunk|sit sat|sleep slept|speak spoke spoken|\
    spend spent|stand stood|steal stole stolen|stick stuck|swim swam swum|take took taken|teach taught|\
    tear tore torn|tell told|think thought|throw threw thrown|understand understood|wake woke woken|\
    wear wore worn|win won|write wrote written|\
    child children|foot feet|half halves|index indices indexes|life lives|man men|mouse mice|person people persons|\
    self selves|shelf shelves|thief thieves|tooth teeth|vertex vertices|wife wives|woman women";

/// The word of an irregular English form, or the form itself.
fn regular(plain: &str) -> &str {
    static FORMS: std::sync::OnceLock<std::collections::HashMap<&'static str, &'static str>> =
        std::sync::OnceLock::new();
    FORMS
        .get_or_init(|| {
            IRREGULAR
                .split('|')
                .filter_map(|line| line.trim().split_once(' '))
                .flat_map(|(word, forms)| forms.split_whitespace().map(move |f| (f, word)))
                .collect()
        })
        .get(plain)
        .copied()
        .unwrap_or(plain)
}

/// A plain word without the marks of its Latin letters, as the index compares written words.
pub(crate) fn unmarked(plain: String) -> String {
    if plain.is_ascii() || is_cyrillic(&plain) {
        return plain;
    }
    plain
        .chars()
        .map(|c| match c {
            'à'..='å' | 'ā' | 'ă' | 'ą' => 'a',
            'ç' | 'ć' | 'č' => 'c',
            'ď' => 'd',
            'è'..='ë' | 'ē' | 'ė' | 'ę' | 'ě' => 'e',
            'ğ' => 'g',
            'ì'..='ï' | 'ī' => 'i',
            'ñ' | 'ń' | 'ň' => 'n',
            'ò'..='ö' | 'ō' | 'ő' => 'o',
            'ř' => 'r',
            'ś' | 'š' | 'ş' => 's',
            'ť' | 'ţ' => 't',
            'ù'..='ü' | 'ū' | 'ů' | 'ű' => 'u',
            'ý' | 'ÿ' => 'y',
            'ź' | 'ž' | 'ż' => 'z',
            c => c,
        })
        .collect()
}

/// The stemmers of a store's index: English for ASCII words, Russian for Cyrillic ones, and
/// the language of [search] for the others (lower-case words when there is none).
pub(crate) struct Stems {
    en: Stemmer,
    ru: Stemmer,
    other: Option<Stemmer>,
}

impl Stems {
    pub(crate) fn new(lang: Option<&str>) -> Stems {
        Stems {
            en: Stemmer::create(Algorithm::English),
            ru: Stemmer::create(Algorithm::Russian),
            other: lang.and_then(algorithm).map(Stemmer::create),
        }
    }

    /// The stem of one word already made [`plain`].
    pub(crate) fn of(&self, plain: &str) -> String {
        if plain.is_ascii() {
            return self.en.stem(regular(plain)).into_owned();
        }
        if is_cyrillic(plain) {
            // «-ться» for «-тся» is the commonest slip in Russian, and both are one verb.
            return match plain.strip_suffix("ться") {
                Some(head) => self.ru.stem(&format!("{head}тся")).into_owned(),
                None => self.ru.stem(plain).into_owned(),
            };
        }
        match &self.other {
            Some(s) => s.stem(plain).into_owned(),
            None => plain.to_string(),
        }
    }

    /// The stems of a text, one for each of its [`words`].
    pub(crate) fn text(&self, text: &str) -> String {
        words(text).map(|w| self.of(&plain(w))).collect::<Vec<_>>().join(" ")
    }
}

/// The edits (a letter put in, left out or changed, two neighbours swapped) between two
/// words, when there are at most `most`.
pub(crate) fn edits(a: &[char], b: &[char], most: usize) -> Option<usize> {
    if a.len().abs_diff(b.len()) > most {
        return None;
    }
    let mut before: Vec<usize> = Vec::new();
    let mut last: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut row = vec![i; b.len() + 1];
        for j in 1..=b.len() {
            let same = usize::from(a[i - 1] != b[j - 1]);
            row[j] = (last[j - 1] + same).min(last[j] + 1).min(row[j - 1] + 1);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                row[j] = row[j].min(before[j - 2] + 1);
            }
        }
        if row.iter().all(|x| *x > most) {
            return None;
        }
        before = std::mem::replace(&mut last, row);
    }
    last.last().copied().filter(|d| *d <= most)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_index_stems_both_languages_without_a_setting() {
        let s = Stems::new(None);
        assert_eq!(s.text("Deploys выкладки, Выкладка"), "deploy выкладк выкладк");
        assert_eq!(s.of(&plain("Отчёты")), s.of("отчет"));
        assert_eq!(s.of("собираеться"), s.of("собирается"));
        assert_eq!(s.of("größe"), "größe");
        assert_eq!(s.text("kept written children"), s.text("keeping writes child"));
    }

    #[test]
    fn edits_are_counted_up_to_a_limit() {
        let d = |a: &str, b: &str, most| {
            let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
            edits(&a, &b, most)
        };
        assert_eq!(d("search", "search", 1), Some(0));
        assert_eq!(d("serch", "search", 1), Some(1));
        assert_eq!(d("saerch", "search", 1), Some(1), "swapped neighbours are one slip");
        assert_eq!(d("sarhc", "search", 1), None);
        assert_eq!(d("пасажиры", "пассажир", 2), Some(2));
    }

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
