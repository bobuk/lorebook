//! Whether two records speak of one decision: they say the same, or the opposite of each other.
//! Words are met as search meets them: by stem, through the bundled Russian word list and by
//! near meaning ([`crate::search::meanings`]). A word that stands in many records, of this
//! memory or of any, says little ([`Usual`]).
//!
//! Shared words alone are not enough: two decisions about one thing share many, and two long
//! texts share more than two short ones. So the number is made of several signs, weighed
//! together ([`Signs::sum`]). The weights were fitted on invented records
//! (tests/fixtures/similarity_tuning.json, fixtures/search_eval.json) and judged on others (tests/fixtures/similarity.json):
//! docs/similarity-evaluation.md.

use std::collections::{BTreeSet, HashMap};
use std::sync::OnceLock;

use crate::lessons::instruction;
use crate::lexicon::is_stop;
use crate::model::Record;
use crate::search::meanings;
use crate::stems::{Stems, is_cyrillic, plain, words};

/// From this similarity two records are reported.
pub const THRESHOLD: u8 = 50;

// How well two different words meet; one word in two forms is 1.
/// Two words with one beginning ("fraction", "fractional").
const ONE_ROOT: f64 = 0.75;
/// Two Russian words with one translation.
const ONE_ENGLISH: f64 = 0.85;
/// Words of near meaning.
const NEAR: f64 = 0.6;
/// From here a word is the same one and not only near.
const EXACT: f64 = 0.8;

/// What a word that fits every decision weighs.
const COMMON: f64 = 0.3;
/// How fast a word loses weight with the part of the memory that has it.
const USUAL: f64 = 20.0;
/// Records of [`BACKGROUND`] counted on top of those a memory has: a small memory does not know
/// yet which words are usual.
const FEW: f64 = 100.0;
/// Usual stems of records in general, a line each with how many records of a thousand have it:
/// counted in the invented records the weights were fitted on.
const BACKGROUND: &str = include_str!("usual.txt");
/// So much shared by the heads is enough: more says that the heads are long.
const ENOUGH: f64 = 6.0;
/// Heads that share less, by weight, are never alike.
const LEAST: f64 = 1.0;
/// Records with so much the same words, and no word exchanged in the title, are reported
/// however usual their words are.
const COPY: f64 = 0.75;
/// Two records with one title are at least so much alike.
const ONE_TITLE: u8 = 90;
/// So many words open a lesson: see [`opening`].
const OPENING: usize = 15;

// What each sign adds, see `Signs`.
const NOTHING: f64 = -0.91;
const HEADS: f64 = 0.75;
const SHARED: f64 = 12.32;
const FACT: f64 = 1.23;
const NUMBERS_MEET: f64 = 1.91;
const NUMBERS_DIFFER: f64 = -2.23;
const NO_NUMBER_MEETS: f64 = -0.97;
const ONE_PLACE: f64 = -18.12;
const FRONT: f64 = -1.41;
const LENGTH: f64 = -1.62;
const LONGER: f64 = -3.61;

/// Words that say little about what was decided.
const LITTLE: &str = "use make get need want work thing way time new every each all only always again other another \
    many much more most less very same own just also still now set put let take give go come first then one \
    only after before until till while during since such per once yet even both either already back next last \
    because therefore however whatever whenever wherever everything something anything someone anyone everybody \
    everyone somebody whole keep happen \
    использовать делать сделать нужный работать новый каждый все всё весь только всегда снова другой другие \
    много больше меньше очень тот самый свой также ещё теперь сначала потом один раз после пока тоже лишь сразу \
    уже даже оба иначе поэтому потому затем любой любое каждое такой такая сама себя стать остаться оставаться \
    получить получать весь целый хватать приходить прийти идти пойти";

/// Words that deny. They are no sign: a decision and its opposite are both worth a look, and
/// one decision is often told as what is done and as what is not.
const AGAINST: &str = "not no never without nobody none nothing neither nor cannot don doesn didn won isn aren \
    shouldn mustn instead off forbid forbidden ban banned prohibit prohibited disallow deny denied refuse refused \
    disable disabled stop avoid \
    не нет ни никогда нельзя без никто ничто ничего вместо запретить запрещать запрещено запрещён запрещена запрещены \
    запрет выключить выключать выключен выключена выключено выключены отключить отключать отключён отключена отключено \
    отключены отказаться";

/// Numbers written as words, to digits.
const NUMBERS: &str = "two 2|three 3|four 4|five 5|six 6|seven 7|eight 8|nine 9|ten 10|eleven 11|twelve 12|thirteen 13|\
    fourteen 14|fifteen 15|sixteen 16|seventeen 17|eighteen 18|nineteen 19|twenty 20|thirty 30|forty 40|\
    fifty 50|sixty 60|seventy 70|eighty 80|ninety 90|hundred 100|thousand 1000|\
    два 2|две 2|двух 2|двумя 2|три 3|трёх 3|четыре 4|четырёх 4|пять 5|пяти 5|шесть 6|шести 6|семь 7|семи 7|восемь 8|\
    восьми 8|девять 9|девяти 9|десять 10|десяти 10|одиннадцать 11|\
    двенадцать 12|двенадцати 12|тринадцать 13|четырнадцать 14|четырнадцати 14|шестнадцать 16|восемнадцать 18|\
    семьдесят 70|восемьдесят 80|девяносто 90|пятнадцать 15|пятнадцати 15|двадцать 20|двадцати 20|\
    тридцать 30|тридцати 30|сорок 40|сорока 40|пятьдесят 50|пятидесяти 50|шестьдесят 60|сто 100|тысяча 1000";

/// How many active records have each stem.
#[derive(Default)]
pub(crate) struct Usual {
    records: usize,
    having: HashMap<String, usize>,
}

/// The part of records in general that has a stem.
fn background(stem: &str) -> f64 {
    static OF: OnceLock<HashMap<&'static str, f64>> = OnceLock::new();
    let of = OF.get_or_init(|| {
        let lines = BACKGROUND.lines().filter_map(|l| l.split_once(' '));
        lines
            .map(|(s, n)| (s, n.parse::<f64>().unwrap_or(0.0) / 1000.0))
            .collect()
    });
    of.get(stem).copied().unwrap_or(0.0)
}

impl Usual {
    /// Counts one record by the stems of everything it says.
    pub fn count<'a>(&mut self, stems: impl Iterator<Item = &'a str>) {
        self.records += 1;
        for s in stems.collect::<BTreeSet<_>>() {
            match self.having.get_mut(s) {
                Some(n) => *n += 1,
                None => {
                    self.having.insert(s.to_string(), 1);
                }
            }
        }
    }

    /// Whether some record has a Russian word.
    pub fn in_russian(&self) -> bool {
        self.having.keys().any(|s| is_cyrillic(s))
    }

    /// What is left of the weight of a word. The two records compared do not count.
    fn weight(&self, stem: &str) -> f64 {
        let others = self.having.get(stem).copied().unwrap_or(0).saturating_sub(2) as f64;
        1.0 / (1.0 + USUAL * (others + FEW * background(stem)) / (self.records as f64 + FEW))
    }
}

struct Lists {
    little: BTreeSet<String>,
    against: BTreeSet<String>,
    numbers: HashMap<String, &'static str>,
}

/// The word lists above, by stem, and the stemmers to read a record with.
pub(crate) struct Reader {
    pub stems: Stems,
    lists: Lists,
}

/// One word of a record, once.
struct Term {
    /// As it is written the first time.
    written: String,
    stem: String,
    /// Stems of the same or a near meaning, with how well they meet.
    means: Vec<(String, f64)>,
    weight: f64,
    in_title: bool,
    in_head: bool,
    /// A name (Redis, XML): it has no near meanings.
    is_name: bool,
    /// The sentences it stands in, by their numbers in the record.
    places: Vec<usize>,
}

/// A record made ready to be compared.
pub(crate) struct Side {
    pub key: String,
    pub title: String,
    is_lesson: bool,
    terms: Vec<Term>,
    /// Where each stem is in `terms`.
    at: HashMap<String, usize>,
    /// The words of the title that mean something, in order, as places in `terms`.
    line: Vec<usize>,
    /// Numbers of the head, and of the whole record.
    numbers: BTreeSet<String>,
    all_numbers: BTreeSet<String>,
    /// How many sentences were read.
    sentences: usize,
}

/// How alike two records are.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Likeness {
    /// From 0 to 100.
    pub percent: u8,
    /// The words that meet, the weightiest first; `a = b` when they are written with
    /// different words.
    pub matches: Vec<String>,
}

/// At most this many matching words are reported.
const SHOWN: usize = 12;
/// At most this many words of a record are searched for, the weightiest ones.
const SEARCHED: usize = 64;

#[derive(Clone, Copy, PartialEq)]
enum Part {
    Title,
    Short,
    Body,
}

impl Reader {
    pub fn new(lang: Option<&str>) -> Reader {
        let stems = Stems::new(lang);
        let set = |list: &str| list.split_whitespace().map(|w| stems.of(&plain(w))).collect();
        let lists = Lists {
            little: set(LITTLE),
            against: set(AGAINST),
            numbers: NUMBERS
                .split('|')
                .filter_map(|l| l.trim().split_once(' '))
                .map(|(w, n)| (plain(w), n))
                .collect(),
        };
        Reader { stems, lists }
    }

    pub fn side(&self, r: &Record, usual: &Usual) -> Side {
        let told = instruction(r);
        let mut s = Side {
            key: r.key.clone(),
            title: r.title.clone(),
            is_lesson: told.is_some(),
            terms: Vec::new(),
            at: HashMap::new(),
            line: Vec::new(),
            numbers: BTreeSet::new(),
            all_numbers: BTreeSet::new(),
            sentences: 0,
        };
        match told {
            Some(text) => {
                let (head, rest) = opening(&text);
                self.read(&mut s, head, Part::Short, usual);
                self.read(&mut s, rest, Part::Body, usual);
            }
            None => {
                let short = r.short_text();
                self.read(&mut s, &r.title, Part::Title, usual);
                self.read(&mut s, &short, Part::Short, usual);
                // A whole line in brackets says where a record comes from ("(Request 12: …)"): the
                // records of one source share it word for word.
                let remark = |l: &str| l.trim().starts_with('(') && l.trim().ends_with(')');
                for line in r.body.lines().filter(|l| !remark(l)) {
                    self.read(&mut s, line, Part::Body, usual);
                }
            }
        }
        s
    }

    fn read(&self, s: &mut Side, text: &str, part: Part, usual: &Usual) {
        let in_russian = is_cyrillic(text);
        for sentence in text.split(['.', '!', '?', '\n']) {
            s.sentences += 1;
            for (at, written) in words(sentence).enumerate() {
                let p = plain(written);
                if !self.lists.against.contains(&self.stems.of(&p)) {
                    let is_name = is_name(written, at == 0, in_russian);
                    self.word(s, written, &p, (part, is_name), usual);
                }
            }
        }
    }

    fn word(&self, s: &mut Side, written: &str, p: &str, (part, is_name): (Part, bool), usual: &Usual) {
        let p = self.lists.numbers.get(p).copied().unwrap_or(p);
        let is_number = p.chars().all(|c| c.is_ascii_digit());
        if is_stop(p) || (p.chars().count() == 1 && !is_number) {
            return;
        }
        let stem = self.stems.of(p);
        if is_number {
            s.all_numbers.insert(p.to_string());
            if part != Part::Body {
                s.numbers.insert(p.to_string());
            }
        }
        let i = match s.at.get(&stem) {
            Some(&i) => i,
            None => {
                let means = self.means(p, &stem);
                let little = means.iter().take(3).any(|(m, _)| self.lists.little.contains(m));
                s.terms.push(Term {
                    written: written.to_string(),
                    means,
                    weight: usual.weight(&stem) * if little { COMMON } else { 1.0 },
                    in_title: part == Part::Title,
                    in_head: part != Part::Body,
                    is_name,
                    places: Vec::new(),
                    stem: stem.clone(),
                });
                s.at.insert(stem, s.terms.len() - 1);
                s.terms.len() - 1
            }
        };
        let t = &mut s.terms[i];
        t.is_name |= is_name;
        if t.places.last() != Some(&s.sentences) {
            t.places.push(s.sentences);
        }
        if part == Part::Title {
            s.line.push(i);
        }
    }

    /// The own stem of a word first, then what else it means; a phrase counts by its words.
    fn means(&self, p: &str, stem: &str) -> Vec<(String, f64)> {
        let mut out = vec![(stem.to_string(), 1.0)];
        for (way, how) in meanings(&self.stems, p, stem, false).0 {
            if how < 0.5 && is_cyrillic(p) {
                continue; // Near meanings of a translation are too far.
            }
            let how = if how < 0.5 { NEAR } else { how };
            for w in way.split(' ') {
                match out.iter_mut().find(|(m, _)| m == w) {
                    Some((_, x)) => *x = how.max(*x),
                    None => out.push((w.to_string(), how)),
                }
            }
        }
        out
    }
}

/// A lesson has no title: what it opens with is its head, whole sentences of at least
/// [`OPENING`] words, and the rest is its body.
fn opening(text: &str) -> (&str, &str) {
    let mut from = 0;
    for part in text.split_inclusive(['.', '!', '?', '\n']) {
        from += part.len();
        let ends = text[from..].starts_with(char::is_whitespace) || part.ends_with('\n');
        if ends && words(&text[..from]).count() >= OPENING {
            break;
        }
    }
    text.split_at(from)
}

/// A Latin word in a Russian text, or one with a capital letter that no sentence asks for.
fn is_name(written: &str, starts: bool, in_russian: bool) -> bool {
    let capital = |c: char| c.is_uppercase();
    written.is_ascii()
        && written.chars().any(|c| c.is_ascii_alphabetic())
        && (in_russian || written.chars().skip(1).any(capital) || (!starts && written.starts_with(capital)))
}

/// The first letters of a stem, when it is long enough to be met by its beginning.
fn beginning(stem: &str) -> Option<String> {
    (stem.chars().count() >= 5).then(|| format!("{}…", stem.chars().take(4).collect::<String>()))
}

/// Whether two stems are of one root: they begin alike for most of their length.
fn one_root(a: &str, b: &str) -> bool {
    let same = a.chars().zip(b.chars()).take_while(|(x, y)| x == y).count();
    let longest = a.chars().count().max(b.chars().count());
    same >= 5 && same * 10 >= longest * 7
}

impl Side {
    /// Whether the head of another record is looked up in this word: see `signs`.
    fn can_meet_a_head(&self, t: &Term) -> bool {
        t.in_head || self.is_lesson
    }

    /// The words to search for, to find whoever shares one.
    pub fn searched(&self) -> String {
        let mut all: Vec<&Term> = self.terms.iter().filter(|t| self.can_meet_a_head(t)).collect();
        all.sort_by(|a, b| b.weight.total_cmp(&a.weight));
        all.truncate(SEARCHED);
        let words: Vec<&str> = all.iter().map(|t| t.written.as_str()).collect();
        words.join(" ")
    }
}

/// For each word of a side, the word of the other side that meets it best, and how well.
type Met = Vec<Option<(usize, f64)>>;

fn meet(a: &Side, b: &Side) -> (Met, Met) {
    let (mut of_a, mut of_b): (Met, Met) = (vec![None; a.terms.len()], vec![None; b.terms.len()]);
    let mut having: HashMap<&str, Vec<(usize, f64)>> = HashMap::new();
    let mut begins: HashMap<String, Vec<usize>> = HashMap::new();
    for (k, t) in b.terms.iter().enumerate() {
        for (m, how) in &t.means {
            having.entry(m).or_default().push((k, *how));
        }
        if let Some(x) = beginning(&t.stem) {
            begins.entry(x).or_default().push(k);
        }
    }
    let mut note = |i: usize, k: usize, how: f64| {
        if how <= NEAR && (a.terms[i].is_name || b.terms[k].is_name) {
            return;
        }
        if of_a[i].is_none_or(|(_, x)| x < how) {
            of_a[i] = Some((k, how));
        }
        if of_b[k].is_none_or(|(_, x)| x < how) {
            of_b[k] = Some((i, how));
        }
    };
    for (i, t) in a.terms.iter().enumerate() {
        for (m, x) in &t.means {
            for &(k, y) in having.get(m.as_str()).into_iter().flatten() {
                match (*x > NEAR, y > NEAR) {
                    _ if *x == 1.0 || y == 1.0 => note(i, k, x * y),
                    (true, true) => note(i, k, ONE_ENGLISH),
                    // Near meanings of a near meaning are too far.
                    (false, false) => {}
                    // For two Russian words that is a near meaning of a translation: too far.
                    _ if is_cyrillic(&t.stem) && is_cyrillic(&b.terms[k].stem) => {}
                    _ => note(i, k, NEAR * ONE_ENGLISH),
                }
            }
        }
        let alike = beginning(&t.stem).and_then(|x| begins.get(&x));
        for &k in alike.into_iter().flatten() {
            if one_root(&t.stem, &b.terms[k].stem) {
                note(i, k, ONE_ROOT);
            }
        }
    }
    (of_a, of_b)
}

fn both(a: f64, b: f64) -> f64 {
    if a + b == 0.0 { 0.0 } else { 2.0 * a * b / (a + b) }
}

/// The part of the words of a record that meets better than `least`, by weight.
fn met_part(s: &Side, met: &Met, least: f64) -> f64 {
    let (mut sum, mut all) = (0.0, 0.0);
    for (t, m) in s.terms.iter().zip(met) {
        all += t.weight;
        sum += m.filter(|(_, how)| *how > least).map_or(0.0, |(_, how)| t.weight * how);
    }
    if all == 0.0 { 0.0 } else { sum / all }
}

/// The part of these words of a title that meets, by weight.
fn part_met(s: &Side, met: &Met, line: &[usize]) -> f64 {
    let (mut sum, mut all) = (0.0, 0.0);
    for &i in line {
        all += s.terms[i].weight;
        sum += met[i].map_or(0.0, |(_, how)| s.terms[i].weight * how);
    }
    if all == 0.0 { 0.0 } else { sum / all }
}

/// The part of the longer title that both have in the same order around one place with other
/// words: "The API returns XML", "The API returns JSON". Less when the words of that place meet
/// ("hourly", "each hour"). One title that only has more words than the other is no such pair.
fn one_place(a: &Side, b: &Side, of_a: &Met, of_b: &Met) -> f64 {
    let x: Vec<&str> = a.line.iter().map(|i| a.terms[*i].stem.as_str()).collect();
    let y: Vec<&str> = b.line.iter().map(|i| b.terms[*i].stem.as_str()).collect();
    let least = x.len().min(y.len());
    let start = x.iter().zip(&y).take_while(|(p, q)| p == q).count();
    let ends = x.iter().rev().zip(y.iter().rev()).take(least - start);
    let same = start + ends.take_while(|(p, q)| p == q).count();
    if same >= least {
        return 0.0;
    }
    let end = same - start;
    let meet = |s: &Side, met: &Met| part_met(s, met, &s.line[start..s.line.len() - end]);
    same as f64 / x.len().max(y.len()) as f64 * (1.0 - both(meet(a, of_a), meet(b, of_b)))
}

fn part_shared(a: &BTreeSet<String>, b: &BTreeSet<String>) -> f64 {
    let all = a.union(b).count();
    if all == 0 {
        0.0
    } else {
        a.intersection(b).count() as f64 / all as f64
    }
}

/// How much better the first halves of the titles meet than the second ones: titles often
/// begin with the thing and end with what was decided about it.
fn front(a: &Side, b: &Side, of_a: &Met, of_b: &Met) -> f64 {
    let half = |s: &Side, met: &Met, second: bool| {
        let (start, end) = s.line.split_at(s.line.len() / 2);
        part_met(s, met, if second { end } else { start })
    };
    both(half(a, of_a, false), half(b, of_b, false)) - both(half(a, of_a, true), half(b, of_b, true))
}

/// What speaks for two records being about one decision, and against it. Parts are from 0 to 1.
#[derive(Debug, Default)]
struct Signs {
    /// How many words of either record meet one of the other.
    words: usize,
    /// Words the heads share, by weight.
    heads: f64,
    /// The part of all words that meet; of the record that has less.
    shared: f64,
    /// The most, by weight, that one sentence of each record share beyond what both heads
    /// speak of: one fact told twice.
    fact: f64,
    /// The part of the words that is the same, without near meanings.
    same: f64,
    /// The part of the numbers of both heads that is the same.
    numbers: f64,
    /// Both heads have numbers, all different; the same of the whole records.
    numbers_differ: bool,
    no_number_meets: bool,
    one_place: f64,
    front: f64,
    /// How many different words the shorter record has, and how many times more the longer.
    length: f64,
    longer: f64,
}

impl Signs {
    fn sum(&self) -> f64 {
        let yes = |x: bool| f64::from(u8::from(x));
        NOTHING
            + HEADS * self.heads.min(ENOUGH)
            + SHARED * self.shared
            + FACT * self.fact
            + NUMBERS_MEET * self.numbers
            + NUMBERS_DIFFER * yes(self.numbers_differ)
            + NO_NUMBER_MEETS * yes(self.no_number_meets)
            + ONE_PLACE * self.one_place
            + FRONT * self.front
            + LENGTH * self.length.max(1.0).ln()
            + LONGER * self.longer.max(1.0).ln()
    }

    fn percent(&self) -> u8 {
        let copy = match self.same >= COPY && self.one_place == 0.0 {
            true => (100.0 * self.same) as u8,
            false => 0,
        };
        // One word that meets is too little to go by.
        if self.heads < LEAST || self.words < 2 {
            return copy;
        }
        copy.max((100.0 / (1.0 + (-self.sum()).exp())).round() as u8)
    }
}

/// The pairs that can be alike, by their places: no pair that [`compare`] reports is left out.
///
/// What `compare` goes by is a mean of what it finds from either side, and a mean is never more
/// than the larger of the two. So one side that reaches its own limit is enough. Looking from
/// one side only would lose a pair whose words are usual there and rare in the other record.
pub(crate) fn near_pairs(sides: &[Side]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    // The heads (all the words, for lessons) share LEAST, a whole title or half of a head.
    let in_heads = |s: &Side, t: &Term| -> Vec<String> {
        if !s.can_meet_a_head(t) {
            return Vec::new();
        }
        let own = t.means.iter().map(|(m, _)| m.clone());
        own.chain(beginning(&t.stem)).collect()
    };
    let weight = |s: &Side, of: fn(&Term) -> bool| -> f64 { s.terms.iter().filter(|t| of(t)).map(|t| t.weight).sum() };
    let least = |s: &Side| {
        let (title, head) = (weight(s, |t| t.in_title), weight(s, |t| t.in_head));
        let least = LEAST.min(head * 0.5);
        // A lesson has no title, and a title may have no word that counts.
        if title > 0.0 { least.min(title * 0.9) } else { least }
    };
    sharing(sides, in_heads, least, &mut out);
    // Copies are alike by all their words, whatever their heads say: see `Signs::percent`.
    let exact = |_: &Side, t: &Term| -> Vec<String> {
        let own = t.means.iter().filter(|(_, how)| *how > NEAR);
        own.map(|(m, _)| m.clone()).collect()
    };
    sharing(sides, exact, |s| COPY * weight(s, |_| true), &mut out);
    out.sort_unstable();
    out.dedup();
    out
}

/// Adds to `out` the pairs, the smaller place first, of which one record has words of the
/// weight `least` that the other one says too. `ways` tells each way to say a word; none when
/// the word does not count.
fn sharing(
    sides: &[Side],
    ways: impl Fn(&Side, &Term) -> Vec<String>,
    least: impl Fn(&Side) -> f64,
    out: &mut Vec<(usize, usize)>,
) {
    // Which records say a word, in each way to say it.
    let mut saying: HashMap<String, Vec<usize>> = HashMap::new();
    for (i, s) in sides.iter().enumerate() {
        for way in s.terms.iter().flat_map(|t| ways(s, t)) {
            let having = saying.entry(way).or_default();
            if having.last() != Some(&i) {
                having.push(i);
            }
        }
    }
    // The weight of the words of one record that each other one can say, and the last such word.
    let mut shared = vec![(0.0, usize::MAX); sides.len()];
    for (i, s) in sides.iter().enumerate() {
        let mut touched = Vec::new();
        for (n, t) in s.terms.iter().enumerate() {
            for way in ways(s, t) {
                for &k in saying[&way].iter().filter(|k| **k != i) {
                    let (sum, last) = &mut shared[k];
                    if *last != n {
                        if *last == usize::MAX {
                            touched.push(k);
                        }
                        *sum += t.weight;
                        *last = n;
                    }
                }
            }
        }
        let least = least(s);
        for k in touched {
            if shared[k].0 >= least {
                out.push((i.min(k), i.max(k)));
            }
            shared[k] = (0.0, usize::MAX);
        }
    }
}

/// See [`Signs::fact`].
fn fact(a: &Side, b: &Side, of_a: &Met, of_b: &Met) -> f64 {
    // Which words meet, whoever found whom.
    let mut links: Vec<Vec<(usize, f64)>> = vec![Vec::new(); a.terms.len()];
    let found = of_a
        .iter()
        .enumerate()
        .filter_map(|(i, m)| m.map(|(k, how)| (i, k, how)));
    let back = of_b
        .iter()
        .enumerate()
        .filter_map(|(k, m)| m.map(|(i, how)| (i, k, how)));
    for (i, k, how) in found.chain(back) {
        let (t, o) = (&a.terms[i], &b.terms[k]);
        if !(t.in_head && o.in_head) {
            links[i].push((k, how * t.weight.min(o.weight)));
        }
    }
    let mut sums = vec![0.0; (a.sentences + 1) * (b.sentences + 1)];
    let mut best = vec![0.0; b.sentences + 1];
    for (t, links) in a.terms.iter().zip(&links).filter(|(_, l)| !l.is_empty()) {
        // A word counts once for a sentence: by its best word there.
        best.fill(0.0);
        for (k, much) in links {
            for &y in &b.terms[*k].places {
                best[y] = much.max(best[y]);
            }
        }
        for &x in &t.places {
            for (y, much) in best.iter().enumerate() {
                sums[x * (b.sentences + 1) + y] += much;
            }
        }
    }
    sums.into_iter().fold(0.0, f64::max)
}

fn signs(a: &Side, b: &Side, of_a: &Met, of_b: &Met) -> Signs {
    // One head is looked up in the other head; the opening of a lesson anywhere in the other
    // lesson: one advice may begin with what to do, another with why.
    let anywhere = a.is_lesson && b.is_lesson;
    let head = |s: &Side, o: &Side, met: &Met| -> f64 {
        let all = s.terms.iter().zip(met).filter(|(t, _)| t.in_head);
        all.filter_map(|(t, m)| {
            m.filter(|(k, _)| anywhere || o.terms[*k].in_head)
                .map(|(_, how)| t.weight * how)
        })
        .sum()
    };
    let heads = (head(a, b, of_a) + head(b, a, of_b)) / 2.0;
    let differ = |x: &BTreeSet<String>, y: &BTreeSet<String>| !x.is_empty() && !y.is_empty() && x.is_disjoint(y);
    let (shorter, longer) = (a.terms.len().min(b.terms.len()), a.terms.len().max(b.terms.len()));
    let met = |m: &Met| m.iter().flatten().count();
    Signs {
        words: met(of_a).min(met(of_b)),
        heads,
        shared: met_part(a, of_a, 0.0).min(met_part(b, of_b, 0.0)),
        fact: fact(a, b, of_a, of_b),
        same: both(met_part(a, of_a, EXACT), met_part(b, of_b, EXACT)),
        numbers: part_shared(&a.numbers, &b.numbers),
        numbers_differ: differ(&a.numbers, &b.numbers),
        no_number_meets: differ(&a.all_numbers, &b.all_numbers),
        one_place: one_place(a, b, of_a, of_b),
        front: front(a, b, of_a, of_b),
        length: shorter as f64,
        longer: longer as f64 / shorter.max(1) as f64,
    }
}

/// Whether two titles have the same words in the same order, at least two.
fn one_title(a: &Side, b: &Side) -> bool {
    let words = |s: &Side| -> Vec<String> { s.line.iter().map(|i| s.terms[*i].stem.clone()).collect() };
    a.line.len() > 1 && words(a) == words(b)
}

pub(crate) fn compare(a: &Side, b: &Side) -> Likeness {
    let (of_a, of_b) = meet(a, b);
    let signs = signs(a, b, &of_a, &of_b);
    let mut met: Vec<(f64, usize, String)> = Vec::new();
    for (i, (t, m)) in a.terms.iter().zip(&of_a).enumerate() {
        let Some((k, how)) = m else { continue };
        let o = &b.terms[*k];
        let text = match t.stem == o.stem {
            true => t.written.clone(),
            false => format!("{} = {}", t.written, o.written),
        };
        met.push((how * t.weight.min(o.weight), i, text));
    }
    met.sort_by(|x, y| y.0.total_cmp(&x.0).then(x.1.cmp(&y.1)));
    Likeness {
        percent: match one_title(a, b) {
            true => signs.percent().max(ONE_TITLE),
            false => signs.percent(),
        },
        matches: met.into_iter().take(SHOWN).map(|(_, _, t)| t).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::State;

    fn record(key: &str, title: &str, body: &str) -> Record {
        Record {
            key: key.into(),
            kind: "decision".into(),
            number: None,
            area: None,
            state: State::Active,
            version: String::new(),
            seq: 1,
            base: None,
            author: String::new(),
            human: false,
            adr: false,
            title: title.into(),
            short: String::new(),
            replaces: Vec::new(),
            replaced_by: None,
            why: Vec::new(),
            refs: Vec::new(),
            at: String::new(),
            body: body.into(),
            extra: Default::default(),
        }
    }

    fn signs_of(a: (&str, &str), b: (&str, &str)) -> (Signs, u8) {
        let (r, usual) = (Reader::new(None), Usual::default());
        let (a, b) = (
            r.side(&record("d-0001", a.0, a.1), &usual),
            r.side(&record("d-0002", b.0, b.1), &usual),
        );
        let (of_a, of_b) = meet(&a, &b);
        (signs(&a, &b, &of_a, &of_b), compare(&a, &b).percent)
    }

    #[test]
    fn titles_with_another_word_in_one_place() {
        let of = |a, b| signs_of((a, ""), (b, "")).0.one_place;
        assert!(of("The API returns XML", "The API returns JSON") >= 0.5);
        assert_eq!(of("The API returns XML", "The API returns XML to old clients"), 0.0);
        assert_eq!(of("Redis keeps the sessions", "The sessions live in Redis"), 0.0);
        let near = of("Copy the order database hourly", "Copy the order database each hour");
        assert!(near < of("Copy the order database hourly", "Copy the order database by hand"));
    }

    #[test]
    fn one_rule_for_two_things_is_no_repetition() {
        let rule = "has one owner in the team";
        let of = |x: &str| {
            (
                format!("{x} {rule}"),
                format!("{x} {rule}. Questions go to that owner first."),
            )
        };
        let (a, b) = (of("The refund form"), of("The passenger list"));
        assert!(signs_of((&a.0, &a.1), (&b.0, &b.1)).1 < THRESHOLD);
    }

    #[test]
    fn the_opening_of_a_lesson_is_looked_up_in_the_whole_other_lesson() {
        let lesson = |key: &str, text: &str| Record {
            kind: "lesson".into(),
            ..record(key, "role: fix", text)
        };
        let advice = "Remove the stale lock file of the package cache before you start the build again.";
        let why = "A killed worker leaves its files behind, and the next one waits for them until its time is over.";
        let texts = [format!("{advice} {why}"), format!("{why} {advice}")];
        let (r, usual) = (Reader::new(None), Usual::default());
        let sides = [
            r.side(&lesson("lesson-1", &texts[0]), &usual),
            r.side(&lesson("lesson-2", &texts[1]), &usual),
        ];
        assert!(compare(&sides[0], &sides[1]).percent >= THRESHOLD);
        assert_eq!(near_pairs(&sides), [(0, 1)]);
        assert!(sides[0].searched().contains("worker"));
    }

    #[test]
    fn a_decision_and_its_denial_are_both_worth_a_look() {
        for (a, b) in [
            ("Send receipts by email", "Never send receipts by email"),
            ("Чеки отправляем по почте", "Чеки не отправляем по почте"),
        ] {
            assert_eq!(signs_of((a, ""), (b, "")).1, 100, "{a} / {b}");
        }
    }

    #[test]
    fn a_lesson_opens_with_whole_sentences() {
        let long = "Run the slow test alone first. Its log names the port 8.5 that was taken, and the \
                    machine that took it. Then free the port.";
        let (head, rest) = opening(long);
        assert!(
            head.ends_with("took it.") && rest == " Then free the port.",
            "{head:?} {rest:?}"
        );
        assert_eq!(opening("Free the port"), ("Free the port", ""));
        assert_eq!(opening(""), ("", ""));
    }

    #[test]
    fn numbers_meet_as_digits_and_as_words() {
        let of = |a, b| signs_of((a, ""), (b, "")).0.numbers;
        assert_eq!(of("Keep five backups", "Keep 5 backups"), 1.0);
        assert_eq!(of("Храним пять копий", "Keep 5 copies"), 1.0);
        assert_eq!(of("Keep five backups", "Keep 6 backups"), 0.0);
    }

    #[test]
    fn copies_are_alike_however_short_and_usual_their_words_are() {
        assert_eq!(signs_of(("Use Redis", ""), ("Use Redis.", "")).1, 100);
        let of = |a, b| signs_of((a, "Main only."), (b, "Again.")).1;
        assert!(of("Deploy only from main", "Deploy only from main") >= ONE_TITLE);
        assert!(of("Deploy", "Deploy") < THRESHOLD, "one word is no title to go by");
        let mut usual = Usual::default();
        for _ in 0..20 {
            usual.count(["redi", "use"].into_iter());
        }
        let r = Reader::new(None);
        let sides = ["d-0001", "d-0002"].map(|k| r.side(&record(k, "Use Redis", ""), &usual));
        assert_eq!(near_pairs(&sides), [(0, 1)]);
        assert_eq!(compare(&sides[0], &sides[1]).percent, 100);
    }

    #[test]
    fn a_word_of_many_records_weighs_less() {
        let mut usual = Usual::default();
        for i in 0..50 {
            usual.count(
                [if i % 2 == 0 { "server" } else { "client" }, "redi"]
                    .into_iter()
                    .take(1 + i % 2),
            );
        }
        assert!(usual.weight("server") < usual.weight("redi") + 1e-9);
        assert_eq!(usual.weight("nowhere"), 1.0);
        assert!(!usual.in_russian());
    }

    #[test]
    fn near_pairs_leave_out_nothing_that_is_reported() {
        let texts = [
            (
                "The order database is backed up every hour",
                "A day of lost orders is too much.",
            ),
            ("Copy the order database hourly", "A crash then loses few orders."),
            (
                "База заказов копируется каждый час",
                "Копия базы заказов делается каждый час.",
            ),
            ("The kiosk has a green button", "Green is seen best in the dark hall."),
            ("Use Redis", ""),
            ("Use Redis", ""),
        ];
        let (r, usual) = (Reader::new(None), Usual::default());
        let sides: Vec<Side> = (0..)
            .zip(texts)
            .map(|(i, t)| r.side(&record(&format!("d-{i}"), t.0, t.1), &usual))
            .collect();
        let near = near_pairs(&sides);
        for i in 0..sides.len() {
            for k in i + 1..sides.len() {
                let l = compare(&sides[i], &sides[k]);
                assert!(l.percent < THRESHOLD || near.contains(&(i, k)), "{i} {k}");
            }
        }
        assert!(near.contains(&(4, 5)) && !near.contains(&(3, 4)));
    }

    /// Both orders of two records with these words known as usual: the similarity, and whether
    /// the pair is near.
    fn in_both_orders(a: &Record, b: &Record, usual: &Usual) -> [(u8, bool); 2] {
        let r = Reader::new(None);
        [[a, b], [b, a]].map(|two| {
            let sides = two.map(|x| r.side(x, usual));
            let near = near_pairs(&sides);
            assert!(near.is_empty() || near == [(0, 1)], "{near:?}");
            (compare(&sides[0], &sides[1]).percent, !near.is_empty())
        })
    }

    /// A memory in which nearly every record has these words.
    fn full_of(text: &str) -> Usual {
        let r = Reader::new(None);
        let stems: Vec<String> = words(text).map(|w| r.stems.of(&plain(w))).collect();
        let mut usual = Usual::default();
        for _ in 0..1000 {
            usual.count(stems.iter().map(String::as_str));
        }
        usual
    }

    #[test]
    fn a_pair_is_near_when_its_words_are_usual_on_one_side_only() {
        let english = record(
            "d-0001",
            "The whole order database is copied every night to the archive server",
            "",
        );
        let russian = record("d-0002", "База заказов копируется каждую ночь на сервер архива", "");
        let usual = full_of("order database copy copied night archive server");
        for (percent, near) in in_both_orders(&english, &russian, &usual) {
            assert!(percent >= THRESHOLD, "{percent}");
            assert!(near);
        }
    }

    #[test]
    fn a_copy_under_another_head_is_near() {
        let body = "The ferry leaves at noon with forty cars, and lorries wait for the evening one. \
                    Tickets are sold on the pier, never on board, because the crew has no till. \
                    A bicycle travels free, a horse needs a paper from the vet, and dogs stay on the upper deck.";
        let of = |key: &str, title: &str, short: &str| Record {
            short: short.into(),
            ..record(key, title, body)
        };
        let (a, b) = (
            of("d-0001", "Harbour rules", "Written down for newcomers."),
            of("d-0002", "Summer season", "Agreed with captain Olsen."),
        );
        for (percent, near) in in_both_orders(&a, &b, &Usual::default()) {
            assert!(percent >= THRESHOLD, "{percent}");
            assert!(near);
        }
    }

    #[test]
    fn lessons_with_one_very_usual_word_in_common_are_not_near() {
        let lesson = |key: &str, text: &str| Record {
            kind: "lesson".into(),
            ..record(key, "role: fix", text)
        };
        let (a, b) = (
            lesson("lesson-1", "Rinse the green filter of the server before winter."),
            lesson("lesson-2", "Label each spare cable that leaves your server."),
        );
        let usual = full_of("server");
        let sides = [&a, &b].map(|x| Reader::new(None).side(x, &usual));
        let (of_a, _) = meet(&sides[0], &sides[1]);
        assert_eq!(of_a.iter().flatten().count(), 1);
        for (percent, near) in in_both_orders(&a, &b, &usual) {
            assert!(percent < THRESHOLD && !near, "{percent}");
        }
    }
}
