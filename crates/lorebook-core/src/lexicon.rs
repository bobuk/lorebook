//! The words of a language, for search, with no model and no network. Two small lists come with
//! the library: `ru_en.txt` leads from a Russian word to its English, by stem and with a slip or
//! two allowed; `en_kin.txt` joins English words of near meaning. Names and loanwords the first
//! list does not hold meet by their sound.
//!
//! The lists are general: they were written without sight of the evaluation questions, and
//! nothing in them names a record.

use std::collections::HashMap;
use std::sync::OnceLock;

use crate::stems::{Stems, edits, plain};

/// Lines `удалить, удаление: delete, remove`: words of one meaning, then their English, best first.
const LIST: &str = include_str!("ru_en.txt");

/// Lines `expire, lapse, end`: a question with one of these words may want a text with another.
const KIN: &str = include_str!("en_kin.txt");

/// Words that only hold a sentence together: they ask, they do not name.
const STOP: &str = "a an the and or but of to in on at for from by with without into about as than then \
    is are was were be been being am do does did done can could may might must shall should will would \
    have has had we us our ours you your they them their it its he him his she her i me my mine \
    this that these those there here how what which who whom whose when where why if so not no any some \
    и а но или да же ли бы то что чтобы как где куда откуда когда почему зачем кто кого кому кем чей чья чьи \
    какой какая какое какие каких каком какую каким сколько насколько если ни не нет без \
    в во на с со к ко о об обо от до по под при за из изо у для над через между про \
    я ты вы он она оно они мы нас нам нами вас вам их его ее ей им ему меня мне наш наша наше наши наших \
    это этот эта эти этого этой этих того тот та те быть был была было были есть \
    можно нужно надо нельзя может могут можем могу должен должна должно должны ведь уже еще так там тут";

/// Whether a plain word is one of those.
pub(crate) fn is_stop(word: &str) -> bool {
    static SET: OnceLock<std::collections::HashSet<&'static str>> = OnceLock::new();
    SET.get_or_init(|| STOP.split_whitespace().collect()).contains(word)
}

/// The slips a word of this many letters may have.
pub(crate) fn slips(letters: usize) -> usize {
    match letters {
        0..=3 => 0,
        4..=7 => 1,
        _ => 2,
    }
}

struct List {
    /// The English side of each line.
    english: Vec<Vec<&'static str>>,
    /// Russian words as written, and their stems, to the lines that hold them.
    word: HashMap<String, Vec<usize>>,
    stem: HashMap<String, Vec<usize>>,
}

fn list() -> &'static List {
    static L: OnceLock<List> = OnceLock::new();
    L.get_or_init(|| {
        let stems = Stems::new(None);
        let mut l = List {
            english: Vec::new(),
            word: HashMap::new(),
            stem: HashMap::new(),
        };
        for line in LIST.lines() {
            let Some((ru, en)) = line.split_once(':') else {
                continue;
            };
            let at = l.english.len();
            l.english.push(en.split(',').map(str::trim).collect());
            for w in ru.split(',') {
                let w = plain(w.trim());
                let lines = l.stem.entry(stems.of(&w)).or_default();
                if lines.last() != Some(&at) {
                    lines.push(at);
                }
                l.word.entry(w).or_default().push(at);
            }
        }
        l
    })
}

/// The English of some lines, each once, best first: the first words of every line come
/// before the second ones.
fn english(l: &List, lines: &[usize]) -> Vec<&'static str> {
    let mut out: Vec<&'static str> = Vec::new();
    let longest = lines.iter().map(|i| l.english[*i].len()).max().unwrap_or(0);
    for at in 0..longest {
        for i in lines {
            if let Some(w) = l.english[*i].get(at).filter(|w| !out.contains(w)) {
                out.push(w);
            }
        }
    }
    out
}

/// The English of a plain Russian word: by the word, else by its stem.
pub(crate) fn translate(word: &str, stem: &str) -> Vec<&'static str> {
    let l = list();
    l.word
        .get(word)
        .or_else(|| l.stem.get(stem))
        .map(|lines| english(l, lines))
        .unwrap_or_default()
}

/// The Russian words an English stem translates, as they are listed.
pub(crate) fn russian(stem: &str) -> &'static [&'static str] {
    static R: OnceLock<HashMap<String, Vec<&'static str>>> = OnceLock::new();
    let by_stem = R.get_or_init(|| {
        let stems = Stems::new(None);
        let mut out: HashMap<String, Vec<&'static str>> = HashMap::new();
        for (ru, en) in LIST.lines().filter_map(|l| l.split_once(':')) {
            for e in en.split(',') {
                let words = out.entry(stems.of(&plain(e.trim()))).or_default();
                words.extend(ru.split(',').map(str::trim));
            }
        }
        out
    });
    by_stem.get(stem).map(Vec::as_slice).unwrap_or_default()
}

/// The English of the listed words nearest to a misspelled one, and the number of slips.
pub(crate) fn translate_near(stem: &str) -> Option<(Vec<&'static str>, usize)> {
    let l = list();
    let mine: Vec<char> = stem.chars().collect();
    let mut most = slips(mine.len());
    if most == 0 {
        return None;
    }
    let mut near: Vec<&String> = Vec::new();
    for s in l.stem.keys().filter(|s| s.chars().next() == mine.first().copied()) {
        let theirs: Vec<char> = s.chars().collect();
        if let Some(d) = edits(&mine, &theirs, most) {
            if d < most {
                most = d;
                near.clear();
            }
            near.push(s);
        }
    }
    near.sort();
    let lines: Vec<usize> = near.iter().flat_map(|s| l.stem[*s].iter().copied()).collect();
    (!lines.is_empty()).then(|| (english(l, &lines), most))
}

/// The stems of English words of near meaning to one with this stem, in the order of the list.
pub(crate) fn kin(stem: &str) -> Vec<&'static str> {
    struct Kin {
        lines: Vec<Vec<String>>,
        by_stem: HashMap<String, Vec<usize>>,
    }
    static K: OnceLock<Kin> = OnceLock::new();
    let k = K.get_or_init(|| {
        let stems = Stems::new(None);
        let lines: Vec<Vec<String>> = KIN
            .lines()
            .map(|l| l.split(',').map(|w| stems.of(w.trim())).collect())
            .collect();
        let mut by_stem: HashMap<String, Vec<usize>> = HashMap::new();
        for (i, l) in lines.iter().enumerate() {
            for s in l {
                by_stem.entry(s.clone()).or_default().push(i);
            }
        }
        Kin { lines, by_stem }
    });
    let mut out: Vec<&str> = Vec::new();
    for i in k.by_stem.get(stem).into_iter().flatten() {
        for s in &k.lines[*i] {
            if s != stem && !out.contains(&s.as_str()) {
                out.push(s);
            }
        }
    }
    out
}

/// How a word sounds, roughly and in Latin letters, so «постгрес» meets "Postgres". Not a
/// transcription: only two spellings of one name have to meet.
pub(crate) fn sound(word: &str) -> String {
    let mut s = String::new();
    for c in word.chars() {
        let latin = match c {
            'а' => "a",
            'б' => "b",
            'в' | 'w' => "v",
            'г' => "g",
            'д' => "d",
            'е' | 'э' => "e",
            'ж' => "zh",
            'з' => "z",
            'и' | 'й' | 'ы' | 'і' | 'y' => "i",
            'к' | 'c' | 'q' => "k",
            'л' => "l",
            'м' => "m",
            'н' => "n",
            'о' => "o",
            'п' => "p",
            'р' => "r",
            'с' => "s",
            'т' => "t",
            'у' => "u",
            'ф' => "f",
            'х' => "h",
            'ц' => "ts",
            'ч' => "ch",
            'ш' | 'щ' => "sh",
            'ъ' | 'ь' => "",
            'ю' => "iu",
            'я' => "ia",
            'x' => "ks",
            c => {
                s.push(c);
                continue;
            }
        };
        s.push_str(latin);
    }
    let s = s.replace("kh", "ch").replace("ph", "f").replace("sch", "sk");
    let mut out = String::new();
    for c in s.chars() {
        if !out.ends_with(c) {
            out.push(c);
        }
    }
    if out.len() > 3 && out.ends_with('e') {
        out.pop();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_line_of_the_list_is_whole() {
        let mut seen = std::collections::HashSet::new();
        for line in LIST.lines() {
            let (ru, en) = line.split_once(": ").unwrap_or_else(|| panic!("no «: » in «{line}»"));
            for w in ru.split(", ") {
                assert!(!w.is_empty() && !w.contains(' ') && !w.is_ascii(), "«{w}» in «{line}»");
                assert!(!w.chars().any(|c| c.is_ascii_alphabetic()), "Latin letters in «{w}»");
            }
            for w in en.split(", ") {
                assert!(!w.is_empty() && w.is_ascii() && w.trim() == w, "«{w}» in «{line}»");
            }
            assert!(seen.insert(line), "twice: {line}");
        }
        assert!(seen.len() > 1000);
        let mut seen = std::collections::HashSet::new();
        for line in KIN.lines() {
            let n = line.split(", ").count();
            assert!((2..=8).contains(&n), "{line}");
            assert!(
                line.split(", ")
                    .all(|w| !w.is_empty() && w.chars().all(|c| c.is_ascii_lowercase())),
                "{line}"
            );
            assert!(seen.insert(line), "twice: {line}");
        }
        assert!(seen.len() > 500);
    }

    #[test]
    fn russian_words_have_english_ones() {
        let stems = Stems::new(None);
        let of = |w: &str| translate(w, &stems.of(w));
        assert!(of("удаляются").contains(&"delete"), "{:?}", of("удаляются"));
        assert!(of("серверов").contains(&"server"));
        assert!(of("абракадабрище").is_empty());
        let (near, slips) = translate_near(&stems.of("пасажиров")).unwrap();
        assert!(near.contains(&"passenger") && slips == 1, "{near:?} {slips}");
        assert!(translate_near("хъзщ").is_none());
        assert!(kin(&stems.of("remove")).contains(&stems.of("delete").as_str()));
    }

    #[test]
    fn names_meet_by_their_sound() {
        for (ru, en) in [
            ("постгрес", "postgres"),
            ("редис", "redis"),
            ("кубернетес", "kubernetes"),
            ("кафка", "kafka"),
        ] {
            assert_eq!(sound(ru), sound(en));
        }
    }
}
