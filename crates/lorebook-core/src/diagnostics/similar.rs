//! Whether two records say the same. Words are met as search meets them: by stem, through
//! the bundled Russian word list and by near meaning ([`crate::search::meanings`]). A word
//! that stands in many records of the memory says little ([`Usual`]).
//!
//! Shared words alone are not enough: two decisions about one thing share many. So the
//! number is made of several signs, weighed together ([`Signs::sum`]). Most of them look at
//! the head of a record, its title and short part, because there it says what was decided.
//! The weights were fitted on invented pairs (tests/fixtures/similarity_tuning.json) and
//! judged on others (tests/fixtures/similarity.json): docs/similarity-evaluation.md.

use std::collections::{BTreeSet, HashMap};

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
const NEAR: f64 = 0.45;
/// From here a word is the same one and not only near.
const EXACT: f64 = 0.8;

/// What a word that fits every decision weighs.
const COMMON: f64 = 0.3;
/// How fast a word loses weight with the part of the memory that has it.
const USUAL: f64 = 10.0;
/// Records counted on top of those a memory has, so a small memory has no usual words.
const FEW: usize = 8;
/// So many shared words are enough: more of them say that the texts are long.
const ENOUGH: f64 = 6.0;
const ENOUGH_ELSEWHERE: f64 = 12.0;
/// Heads that share less than two full words are never alike.
const LEAST: f64 = 2.0;
/// Records with so much the same words, nothing denied and no word exchanged in the title,
/// are copies, however usual their words are: a thing written down ten times makes its own
/// words usual.
const COPY: f64 = 0.75;
/// Two records with one title are at least so much alike.
const ONE_TITLE: u8 = 90;
/// A body with fewer words than this has nothing of its own to compare.
const BODY: usize = 3;
/// Records with more words than this meet by chance more often.
const SHORT: usize = 30;

// What each sign adds, see `Signs`.
const NOTHING: f64 = -15.22;
const HEADS: f64 = 7.89;
const BODIES: f64 = 7.47;
const ELSEWHERE: f64 = 1.07;
const NUMBERS_MEET: f64 = 3.55;
const TWO_LESSONS: f64 = 3.61;
const CONTRAST: f64 = 1.95;
const DENSE: f64 = -2.48;
const DENIED: f64 = -1.9;
const FRONT: f64 = -0.64;
const ONE_PLACE: f64 = -5.63;
const LONG: f64 = -1.87;

/// Words that say little about what was decided.
const LITTLE: &str = "use make get need want work thing way time new every each all only always again other another \
    many much more most less very same own just also still now set put let take give go come first then one \
    использовать делать сделать нужный работать новый каждый все всё весь только всегда снова другой другие \
    много больше меньше очень тот самый свой также ещё теперь сначала потом один раз";

/// Words that turn their clause around.
const AGAINST: &str = "not no never without nobody none nothing neither nor cannot don doesn didn won isn aren \
    shouldn mustn instead off forbid forbidden ban banned prohibit prohibited disallow deny denied refuse refused \
    disable disabled stop avoid \
    не нет ни никогда нельзя без никто ничто ничего вместо запретить запрещать запрещено запрещён запрещена запрещены \
    запрет выключить выключать выключен выключена выключено выключены отключить отключать отключён отключена отключено \
    отключены отказаться";

/// After a negation these set a limit.
const LIMITS: &str =
    "more less later earlier longer fewer only just больше более меньше менее позже раньше дольше только";

/// Pairs of words that say the opposite of each other. Two bodies that name the two ends of
/// one contrast ("automatically", "not by hand") often explain one decision.
const OPPOSITE: &str = "allow forbid|allow ban|allow deny|allow block|allow refuse|accept reject|accept refuse|\
    permit forbid|enable disable|on off|before after|manual automatic|manually automatically|hand automatic|\
    hand automatically|keep delete|keep remove|keep drop|keep discard|store discard|store delete|add remove|\
    open close|open shut|public private|public internal|public secret|sync async|synchronous asynchronous|\
    optional required|optional mandatory|start stop|start end|first last|show hide|visible hidden|\
    internal external|local remote|local central|merge split|together separate|together separately|\
    shared separate|one several|single several|single multiple|single many|early late|earlier later|\
    sooner later|increase decrease|raise lower|grow shrink|fast slow|cheap expensive|strict loose|\
    strict lenient|strict relaxed|fail succeed|fail pass|lock unlock|encrypt decrypt|encrypted plain|\
    push pull|read write|import export|upload download|include exclude|in out|ascending descending|\
    newest oldest|new old|always never|everyone nobody|all none|temporary permanent|static dynamic|\
    server client|day night|weekday weekend|morning evening|full partial|full empty|short long|wait immediately|\
    lazy eager|warn fail|warning error|ignore fail|skip run|minimum maximum|min max|least most|more less|\
    more fewer|high low|higher lower|begin end|top bottom|left right|online offline|free paid|human machine|\
    разрешить запретить|разрешать запрещать|можно нельзя|включить выключить|включать выключать|\
    включить отключить|включать отключать|принимать отклонять|принять отклонить|до после|перед после|\
    вручную автоматически|ручной автоматический|рука автоматически|хранить удалять|сохранять удалять|\
    оставлять удалять|оставить удалить|добавлять удалять|добавить удалить|открыть закрыть|открывать закрывать|\
    публичный приватный|публичный закрытый|открытый закрытый|общий отдельный|общий свой|вместе отдельно|\
    синхронно асинхронно|синхронный асинхронный|обязательный необязательный|обязательно необязательно|\
    начало конец|первый последний|показывать скрывать|показать скрыть|внутренний внешний|локальный удалённый|\
    локально централизованно|рано поздно|раньше позже|увеличить уменьшить|повысить понизить|быстрый медленный|\
    строгий мягкий|новый старый|всегда никогда|все никто|временный постоянный|день ночь|днём ночью|\
    утро вечер|утром вечером|полный частичный|короткий длинный|сразу потом|больше меньше|верхний нижний|\
    вверху внизу|сверху снизу|слева справа|левый правый|бесплатный платный|один несколько|включён выключен|\
    включён отключён|включено выключено|минимум максимум|предупреждение ошибка|онлайн офлайн";

/// Numbers written as words, to digits.
const NUMBERS: &str = "two 2|three 3|four 4|five 5|six 6|seven 7|eight 8|nine 9|ten 10|eleven 11|twelve 12|fifteen 15|\
    twenty 20|thirty 30|forty 40|fifty 50|sixty 60|ninety 90|hundred 100|thousand 1000|\
    два 2|две 2|двух 2|двумя 2|три 3|трёх 3|четыре 4|четырёх 4|пять 5|пяти 5|шесть 6|шести 6|семь 7|семи 7|восемь 8|\
    восьми 8|девять 9|девяти 9|десять 10|десяти 10|двенадцать 12|пятнадцать 15|пятнадцати 15|двадцать 20|двадцати 20|\
    тридцать 30|тридцати 30|сорок 40|сорока 40|пятьдесят 50|пятидесяти 50|шестьдесят 60|сто 100|тысяча 1000";

/// How many active records have each stem.
#[derive(Default)]
pub(crate) struct Usual {
    records: usize,
    having: HashMap<String, usize>,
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
        let others = self.having.get(stem).copied().unwrap_or(0).saturating_sub(2);
        1.0 / (1.0 + USUAL * others as f64 / (self.records + FEW) as f64)
    }
}

struct Lists {
    little: BTreeSet<String>,
    against: BTreeSet<String>,
    limits: BTreeSet<&'static str>,
    numbers: HashMap<String, &'static str>,
    opposite: HashMap<String, Vec<String>>,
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
    /// Stems that say the opposite.
    opposite: Vec<String>,
    weight: f64,
    in_title: bool,
    in_head: bool,
    /// A name (Redis, XML): it has no near meanings.
    is_name: bool,
    /// Whether it stands in a plain clause, and in a negated one: of the title, else of the
    /// short part.
    said: bool,
    denied: bool,
}

/// A record made ready to be compared.
pub(crate) struct Side {
    pub key: String,
    pub title: String,
    is_lesson: bool,
    terms: Vec<Term>,
    /// How many of them are in the head.
    head: usize,
    /// Where each stem is in `terms`.
    at: HashMap<String, usize>,
    /// The words of the title that mean something, in order, as places in `terms`.
    line: Vec<usize>,
    /// Numbers of the title and the short part.
    numbers: BTreeSet<String>,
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
        let mut opposite: HashMap<String, Vec<String>> = HashMap::new();
        for (x, y) in OPPOSITE.split('|').filter_map(|l| l.trim().split_once(' ')) {
            let (x, y) = (stems.of(&plain(x)), stems.of(&plain(y)));
            for (x, y) in [(&x, &y), (&y, &x)] {
                let all = opposite.entry(x.clone()).or_default();
                if x != y && !all.contains(y) {
                    all.push(y.clone());
                }
            }
        }
        let lists = Lists {
            little: set(LITTLE),
            against: set(AGAINST),
            limits: LIMITS.split(' ').collect(),
            numbers: NUMBERS
                .split('|')
                .filter_map(|l| l.trim().split_once(' '))
                .map(|(w, n)| (plain(w), n))
                .collect(),
            opposite,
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
            head: 0,
            at: HashMap::new(),
            line: Vec::new(),
            numbers: BTreeSet::new(),
        };
        match told {
            Some(text) => self.read(&mut s, &text, Part::Title, usual),
            None => {
                let short = r.short_text();
                self.read(&mut s, &r.title, Part::Title, usual);
                self.read(&mut s, &short, Part::Short, usual);
                self.read(&mut s, &r.body, Part::Body, usual);
            }
        }
        s.head = s.terms.iter().filter(|t| t.in_head).count();
        s
    }

    fn read(&self, s: &mut Side, text: &str, part: Part, usual: &Usual) {
        let in_russian = is_cyrillic(text);
        for sentence in text.split(['.', '!', '?', '\n']) {
            let mut first = true;
            for clause in sentence.split([',', ';', ':', '(', ')', '—', '–']) {
                let all: Vec<(&str, String)> = words(clause).map(|w| (w, plain(w))).collect();
                let mut denied = self.denies(&all);
                for (written, p) in &all {
                    let starts = std::mem::replace(&mut first, false);
                    denied |= turns_the_rest(p);
                    if !self.is_against(p) {
                        let is_name = is_name(written, starts, in_russian);
                        self.word(s, written, p, (part, denied, is_name), usual);
                    }
                }
            }
        }
    }

    fn is_against(&self, plain: &str) -> bool {
        self.lists.against.contains(&self.stems.of(plain))
    }

    /// Whether a clause is negated as a whole. "Not more than five" sets a limit and denies
    /// nothing.
    fn denies(&self, clause: &[(&str, String)]) -> bool {
        clause.iter().enumerate().any(|(at, (_, p))| {
            let limit = clause
                .get(at + 1)
                .is_some_and(|(_, n)| self.lists.limits.contains(n.as_str()));
            self.is_against(p) && !turns_the_rest(p) && !limit
        })
    }

    fn word(&self, s: &mut Side, written: &str, p: &str, (part, denied, is_name): (Part, bool, bool), usual: &Usual) {
        let p = self.lists.numbers.get(p).copied().unwrap_or(p);
        let is_number = p.chars().all(|c| c.is_ascii_digit());
        if is_stop(p) || (p.chars().count() == 1 && !is_number) {
            return;
        }
        let stem = self.stems.of(p);
        if part != Part::Body && is_number {
            s.numbers.insert(p.to_string());
        }
        let i = match s.at.get(&stem) {
            Some(&i) => i,
            None => {
                let means = self.means(p, &stem);
                let little = means.iter().take(3).any(|(m, _)| self.lists.little.contains(m));
                s.terms.push(Term {
                    written: written.to_string(),
                    means,
                    opposite: self.lists.opposite.get(&stem).cloned().unwrap_or_default(),
                    weight: usual.weight(&stem) * if little { COMMON } else { 1.0 },
                    in_title: part == Part::Title,
                    in_head: part != Part::Body,
                    is_name,
                    said: false,
                    denied: false,
                    stem: stem.clone(),
                });
                s.at.insert(stem, s.terms.len() - 1);
                s.terms.len() - 1
            }
        };
        let t = &mut s.terms[i];
        t.is_name |= is_name;
        if part == Part::Title || (part == Part::Short && !t.in_title) {
            t.said |= !denied;
            t.denied |= denied;
        }
        if part == Part::Title {
            s.line.push(i);
        }
    }

    /// The own stem of a word first, then what else it means; a phrase counts by its words.
    fn means(&self, p: &str, stem: &str) -> Vec<(String, f64)> {
        let mut out = vec![(stem.to_string(), 1.0)];
        for (way, how) in meanings(&self.stems, p, stem, false).0 {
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

/// "Without" and "instead" turn around what comes after them, not the whole clause.
fn turns_the_rest(plain: &str) -> bool {
    matches!(plain, "without" | "instead" | "без" | "вместо")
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
    /// The words of the head, to search for whoever shares one.
    pub fn searched(&self) -> String {
        let mut all: Vec<&Term> = self.terms.iter().filter(|t| t.in_head).collect();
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

/// The part of the words of both that is met, by weight, of the terms that `of` takes.
fn shared_part(a: &Side, b: &Side, (of_a, of_b): (&Met, &Met), of: impl Fn(&Term) -> bool, least: f64) -> f64 {
    let part = |s: &Side, met: &Met| {
        let (mut sum, mut all) = (0.0, 0.0);
        for (t, m) in s.terms.iter().zip(met).filter(|(t, _)| of(t)) {
            all += t.weight;
            sum += m.filter(|(_, how)| *how > least).map_or(0.0, |(_, how)| t.weight * how);
        }
        if all == 0.0 { 0.0 } else { sum / all }
    };
    both(part(a, of_a), part(b, of_b))
}

/// The part of the shared words, of the title and the short part, that one record says and
/// the other denies.
fn against(a: &Side, b: &Side, met: &Met) -> f64 {
    let (mut sum, mut all) = (0.0, 0.0);
    for (t, m) in a.terms.iter().zip(met) {
        let Some((k, how)) = m else { continue };
        let o = &b.terms[*k];
        if *how <= 0.5 || !t.in_head || !o.in_head {
            continue;
        }
        all += how * t.weight;
        if t.said != t.denied && o.said != o.denied && t.said != o.said {
            sum += how * t.weight;
        }
    }
    if all == 0.0 { 0.0 } else { sum / all }
}

/// The part of the longer title that both have in the same order around one place with
/// different words: "The API returns XML", "The API returns JSON". One title that only has
/// more words than the other is no such pair.
fn one_place(a: &Side, b: &Side) -> f64 {
    let x: Vec<&str> = a.line.iter().map(|i| a.terms[*i].stem.as_str()).collect();
    let y: Vec<&str> = b.line.iter().map(|i| b.terms[*i].stem.as_str()).collect();
    let least = x.len().min(y.len());
    let start = x.iter().zip(&y).take_while(|(p, q)| p == q).count();
    let ends = x.iter().rev().zip(y.iter().rev()).take(least - start);
    let same = start + ends.take_while(|(p, q)| p == q).count();
    if same >= least {
        return 0.0;
    }
    same as f64 / x.len().max(y.len()) as f64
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
        let (mut sum, mut all) = (0.0, 0.0);
        for &i in if second { end } else { start } {
            all += s.terms[i].weight;
            sum += met[i].map_or(0.0, |(_, how)| s.terms[i].weight * how);
        }
        if all == 0.0 { 0.0 } else { sum / all }
    };
    both(half(a, of_a, false), half(b, of_b, false)) - both(half(a, of_a, true), half(b, of_b, true))
}

/// What speaks for two records saying the same, and against it. Parts are from 0 to 1.
#[derive(Default)]
struct Signs {
    /// Words the heads share, by weight, and words shared only elsewhere.
    heads: f64,
    elsewhere: f64,
    /// The part of the heads that is shared. Much of two short heads is less than the same
    /// part of two long ones.
    dense: f64,
    /// The part of the words of both bodies that meet; of the heads when a body says no more.
    bodies: f64,
    /// The part of all words that is the same, without near meanings.
    same: f64,
    /// The part of the numbers of both heads that is the same.
    numbers: f64,
    /// Two lessons: they are one or two sentences and share fewer words.
    lessons: bool,
    /// Pairs of opposite words, one in each record, not both in the heads.
    contrast: f64,
    /// The part of the shared words of the heads that one says and the other denies.
    denied: f64,
    /// Only one head denies something.
    denied_once: bool,
    front: f64,
    one_place: f64,
    /// The words of the shorter record beyond [`SHORT`].
    long: f64,
}

impl Signs {
    fn sum(&self) -> f64 {
        let heads = self.heads.min(ENOUGH).ln_1p();
        let yes = |x: bool| f64::from(u8::from(x));
        NOTHING
            + HEADS * heads
            + DENSE * self.dense * heads
            + ELSEWHERE * self.elsewhere.min(ENOUGH_ELSEWHERE).ln_1p()
            + BODIES * self.bodies
            + NUMBERS_MEET * self.numbers * self.dense.min(1.0)
            + TWO_LESSONS * yes(self.lessons)
            + CONTRAST * self.contrast
            + DENIED * self.denied * yes(self.denied_once)
            + FRONT * self.front
            + ONE_PLACE * self.one_place
            + LONG * self.long.ln_1p()
    }

    fn percent(&self) -> u8 {
        let copy = match self.same >= COPY && self.denied == 0.0 && self.one_place == 0.0 {
            true => (100.0 * self.same) as u8,
            false => 0,
        };
        if self.heads < LEAST {
            return copy;
        }
        copy.max((100.0 / (1.0 + (-self.sum()).exp())).round() as u8)
    }
}

/// The pairs that can be alike, by their places: their heads share [`LEAST`], a
/// whole title or half of all their words.
pub(crate) fn near_pairs(sides: &[Side]) -> Vec<(usize, usize)> {
    // Each way to say a word gets a number, and each head the numbers of its words.
    let mut ways: HashMap<String, Vec<usize>> = HashMap::new();
    for (i, s) in sides.iter().enumerate() {
        for t in s.terms.iter().filter(|t| t.in_head) {
            let own = t.means.iter().map(|(m, _)| m.clone());
            for way in own.chain(beginning(&t.stem)) {
                let having = ways.entry(way).or_default();
                if having.last() != Some(&i) {
                    having.push(i);
                }
            }
        }
    }
    let mut out = Vec::new();
    // What the words of one head can share with each later record, and the last word that did.
    let mut shared = vec![(0.0, usize::MAX); sides.len()];
    for (i, s) in sides.iter().enumerate() {
        let mut touched = Vec::new();
        let (mut title, mut head) = (0.0, 0.0);
        for (n, t) in s.terms.iter().enumerate().filter(|(_, t)| t.in_head) {
            head += t.weight;
            if t.in_title {
                title += t.weight;
            }
            let own = t.means.iter().map(|(m, _)| m.clone());
            for way in own.chain(beginning(&t.stem)) {
                let having = &ways[&way];
                for &k in &having[having.partition_point(|k| *k <= i)..] {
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
        let least = LEAST.min(title * 0.9).min(head * 0.5);
        for k in touched {
            if shared[k].0 >= least {
                out.push((i, k));
            }
            shared[k] = (0.0, usize::MAX);
        }
    }
    out.sort_unstable();
    out
}

fn signs(a: &Side, b: &Side, of_a: &Met, of_b: &Met) -> Signs {
    let (mut shared, mut heads) = (0.0, 0.0);
    for (t, m) in a.terms.iter().zip(of_a) {
        let Some((k, how)) = m else { continue };
        shared += t.weight * how;
        if t.in_head && b.terms[*k].in_head {
            heads += t.weight * how;
        }
    }
    let denies = |s: &Side| s.terms.iter().any(|t| t.in_head && t.denied);
    let rest = (a.terms.len() - a.head).min(b.terms.len() - b.head);
    let met = (of_a, of_b);
    Signs {
        same: shared_part(a, b, met, |_| true, EXACT),
        bodies: shared_part(a, b, met, |t| t.in_head == (rest < BODY), 0.0),
        heads,
        elsewhere: (shared - heads).max(0.0),
        dense: 2.0 * heads / ((a.head + b.head).max(1)) as f64,
        denied: against(a, b, of_a),
        denied_once: denies(a) != denies(b),
        numbers: part_shared(&a.numbers, &b.numbers),
        lessons: a.is_lesson && b.is_lesson,
        contrast: contrast(a, b),
        front: front(a, b, of_a, of_b),
        one_place: one_place(a, b),
        long: a.terms.len().min(b.terms.len()).saturating_sub(SHORT) as f64,
    }
}

/// Pairs of opposite words, one in each record and the other one missing there: at most two,
/// without those in both heads.
fn contrast(a: &Side, b: &Side) -> f64 {
    let (mut all, mut heads) = (0, 0);
    for t in &a.terms {
        for o in t.opposite.iter().filter(|o| !a.at.contains_key(*o)) {
            if let Some(&k) = b.at.get(o).filter(|_| !b.at.contains_key(&t.stem)) {
                all += 1;
                heads += usize::from(t.in_head && b.terms[k].in_head);
            }
        }
    }
    all.min(2) as f64 - heads.min(2) as f64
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
        percent: match one_title(a, b) && signs.denied == 0.0 {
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
    }

    #[test]
    fn one_side_denies_what_the_other_says() {
        for (a, b, denied) in [
            ("Send receipts by email", "Never send receipts by email", true),
            ("Чеки отправляем по почте", "Чеки не отправляем по почте", true),
            ("Keep five backups", "Keep not more than five backups", false),
            ("Send receipts by email", "Email the receipts", false),
        ] {
            let (s, _) = signs_of((a, ""), (b, ""));
            assert_eq!(
                (s.denied > 0.5, s.denied_once),
                (denied, denied),
                "{a} / {b}: {}",
                s.denied
            );
        }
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
        assert_eq!(signs_of(("Use Redis", ""), ("Do not use Redis", "")).1, 0);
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
}
