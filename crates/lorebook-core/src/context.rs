//! The part of memory an agent needs before work (decisions 10, 15), inside a token budget.
//!
//! The sections «Mandatory rules» of the area specs are always there. Every other chunk of
//! these specs, of the closest decisions and of what the query finds competes in one ranking
//! ([`Rank`]): what both the paths and the query lead to, then direct links, then strong text
//! matches, then the rest. A chunk that does not fit is passed over and the next one is tried.
//! What stays out is listed with the commands that show it, never dropped in silence.
//!
//! The budget is that of the whole rendered text. When the mandatory part does not fit, the
//! answer is [`Error::Budget`] with the budget that is enough, and no context.
//!
//! When the store observes the use of records (`usage`), equally close chunks are ordered by how
//! often their record helped, and one place is kept for a record that few runs got: the one with
//! the fewest deliveries that fits after everything closer. It goes before its equals only, so it
//! takes no place of a mandatory or a closer chunk, and one that cannot be taken leaves the place
//! to the next. The decisions of a closer area come first, whatever helped more. A store that
//! observes nothing ranks as before.
//!
//! Lessons whose cue fits the work ([`Ask::lessons`]) compete in the same ranking and budget.
//!
//! A record is never shown without its open conflicts: the first piece of a record is
//! charged together with a notice for each of them, and stays out when they do not fit
//! together. The short parts of the other sides come last, in what is left of the budget;
//! they bring no notices of their own, so links are followed one step only.

mod same;
mod session;

use std::cell::{OnceCell, RefCell};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, HashMap};

use rusqlite::params;
use serde::Serialize;

use crate::chunk::{Chunk, lead_heading};
use crate::conflict::Conflict;
use crate::git::Checkout;
use crate::model::{Area, LinkExpr, Record, State};
use crate::search::{Hit, Query, search_many};
use crate::store::Filter;
use crate::tokens::count;
use crate::usage::{Counts, FEW_DELIVERIES};
use crate::{Error, Result, Store};
use same::essence;
use session::{Item, Seen};

pub use session::{DeliveredItem, Deliveries, Delivery, Occasion, Scope};

/// The tokens of a context when the caller names no budget.
pub const DEFAULT_BUDGET: usize = 4000;
/// The decisions of a context when the caller names no limit.
pub const DEFAULT_DECISIONS: usize = 5;
/// The lessons of a context when the caller names no limit.
pub const DEFAULT_LESSONS: usize = 5;

/// A lesson whose cue fits the work, as the caller matched it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Fitting {
    pub key: String,
    /// How many fields of the cue matched: more is closer.
    pub matched: usize,
}

/// What an agent asks for.
#[derive(Debug, Clone, Default)]
pub struct Ask {
    /// Paths relative to the folder of lorebook.toml.
    pub paths: Vec<String>,
    pub areas: Vec<String>,
    pub query: Option<String>,
    /// Tokens of the whole rendered text; 0 means [`DEFAULT_BUDGET`].
    pub budget: usize,
    /// At most this many decisions of this memory; 0 means [`DEFAULT_DECISIONS`].
    pub decisions: usize,
    /// The lessons that fit the work. They come before everything else that is optional: their
    /// cue says that they are for this work. An unknown or retired one is passed over.
    pub lessons: Vec<Fitting>,
    /// At most this many lessons; 0 means [`DEFAULT_LESSONS`].
    pub lesson_places: usize,
    /// The kinds of records that the query may bring in besides the specs and decisions of the
    /// areas and the decisions that link to the paths; empty: every kind.
    pub kinds: Vec<String>,
}

/// Why a piece is in the context.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    Spec,
    /// A lesson of [`Ask::lessons`].
    Lesson,
    Decision,
    Found,
    /// The short part of the other side of an open conflict.
    Conflict,
}

/// One piece of the context: a chunk of a record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Piece {
    pub reason: Reason,
    /// The key of the record; `name:KEY` in an included memory.
    pub key: String,
    pub kind: String,
    pub n: usize,
    pub title: String,
    pub heading: Option<String>,
    pub text: String,
    /// Tokens of the piece as rendered, without the headings above it.
    pub tokens: usize,
    /// From a section of mandatory rules: it is there whatever the budget.
    pub mandatory: bool,
    /// Addresses (KEY#n) of chunks that say the same and are not repeated.
    pub same_as: Vec<String>,
}

impl Piece {
    /// The keys of the records that a chunk of a spec stands for. A decision needs none: it is
    /// the one that says it, and the spec repeats it.
    fn stands_for(&self) -> impl Iterator<Item = &str> {
        let of_spec = self.same_as.iter().filter(|_| self.kind == "spec");
        of_spec.filter_map(|a| Some(a.rsplit_once('#')?.0))
    }
}

/// Why a chunk that matched is not in the context.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LeftOut {
    /// It did not fit the tokens that were left.
    Budget,
    /// Closer decisions took every place of [`Ask::decisions`].
    Decisions,
    /// Closer lessons took every place of [`Ask::lesson_places`].
    Lessons,
}

/// A chunk that matched and is not in the context.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Omission {
    /// KEY#n; `name:KEY#n` in an included memory.
    pub address: String,
    pub title: String,
    pub heading: Option<String>,
    /// Tokens of the chunk.
    pub tokens: usize,
    pub cause: LeftOut,
    /// The command that shows the chunk.
    pub show: String,
}

/// An open conflict of a record in the context; one per link, for both of its sides.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ConflictNotice {
    pub id: String,
    /// The keys of the two sides; those of an included memory are `name:KEY`.
    pub sides: [String; 2],
    /// The reason, cut to one line of at most 40 tokens.
    pub reason: String,
    /// The commands that show the sides, in the same order.
    pub read: [String; 2],
    /// Tokens of the notice as rendered.
    pub tokens: usize,
}

/// A record of this memory whose text is in the context.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct InContext {
    pub key: String,
    pub version: String,
    /// Every chunk of it is there, not only some.
    pub full: bool,
}

/// The context: its areas, its pieces and what is not in it.
#[derive(Debug, Clone, Serialize)]
pub struct Context {
    pub areas: Vec<String>,
    /// Every open conflict of the selected records; they count toward the budget.
    pub conflicts: Vec<ConflictNotice>,
    pub pieces: Vec<Piece>,
    pub budget: usize,
    /// Tokens of [`Context::render`].
    pub tokens: usize,
    /// Every chunk that matched and is not here, the closest first.
    pub omissions: Vec<Omission>,
    /// The records whose text is here, by key, with their versions; those of included memories
    /// are not listed.
    pub records: Vec<InContext>,
    /// How many of the omissions the text names, from the first; it gives the number of the others.
    pub listed: usize,
    /// The command that answers the same ask with every omission.
    pub request: String,
}

/// The areas of some paths: the most specific matching areas first, then their parents.
/// Only what is written counts; [`Store::context_in`] follows renamed files too.
pub fn areas_of(areas: &[Area], paths: &[String]) -> Vec<String> {
    let read: Vec<Vec<LinkExpr>> = areas
        .iter()
        .map(|a| a.paths.iter().filter_map(|p| LinkExpr::parse(p).ok()).collect())
        .collect();
    let found: Vec<Vec<&str>> = paths
        .iter()
        .map(|p| {
            let p = p.trim_end_matches('/');
            areas
                .iter()
                .zip(&read)
                .filter(|(_, links)| links.iter().any(|l| l.touches(p)))
                .map(|(a, _)| a.key.as_str())
                .collect()
        })
        .collect();
    in_order(areas, &found)
}

/// The areas found for each path, deeper ones first, then the parents of them all.
fn in_order(areas: &[Area], found: &[Vec<&str>]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    // Deeper areas have more ancestors.
    let depth = |a: &Area| {
        let mut d = 0;
        let mut cur = a.parent.clone();
        while let Some(k) = cur {
            d += 1;
            cur = areas.iter().find(|x| x.key == k).and_then(|x| x.parent.clone());
            if d > areas.len() {
                break;
            }
        }
        d
    };
    for keys in found {
        let mut of: Vec<&Area> = areas.iter().filter(|a| keys.contains(&a.key.as_str())).collect();
        of.sort_by_key(|a| std::cmp::Reverse(depth(a)));
        for a in of {
            if !out.contains(&a.key) {
                out.push(a.key.clone());
            }
        }
    }
    let mut i = 0;
    while i < out.len() {
        if let Some(parent) = areas.iter().find(|a| a.key == out[i]).and_then(|a| a.parent.clone())
            && !out.contains(&parent)
        {
            out.push(parent);
        }
        i += 1;
    }
    out
}

/// The text of one piece as rendered.
pub fn render_piece(p: &Piece) -> String {
    let text = match p.stands_for().next() {
        None => p.text.clone(),
        // The rule keeps its place in the spec, and the decision its address.
        Some(_) => format!("{} [= {}]", p.text, p.same_as.join(", ")),
    };
    match p.reason {
        Reason::Spec => text,
        _ => {
            let at = match &p.heading {
                Some(h) => format!("{}#{} {} ({h})", p.key, p.n, p.title),
                None => format!("{}#{} {}", p.key, p.n, p.title),
            };
            format!("{at}: {text}")
        }
    }
}

/// The headings a piece needs after the piece before it: that of its group and, in a spec,
/// that of its section.
fn headings(before: Option<&Piece>, p: &Piece) -> String {
    let group = |p: &Piece| match p.reason {
        Reason::Spec => format!("\n## {} · {}\n", p.key, p.title),
        Reason::Lesson => "\n## Lessons\n".into(),
        Reason::Decision => "\n## Decisions\n".into(),
        Reason::Found => "\n## Found\n".into(),
        Reason::Conflict => "\n## Other sides of conflicts\n".into(),
    };
    let same = before.is_some_and(|b| b.reason == p.reason && (p.reason != Reason::Spec || b.key == p.key));
    let mut s = if same { String::new() } else { group(p) };
    if let (Reason::Spec, Some(h)) = (p.reason, &p.heading)
        && !(same && before.is_some_and(|b| b.heading.as_ref() == Some(h)))
    {
        s.push_str(&format!("### {h}\n"));
    }
    s
}

/// The line about one omission.
fn render_omission(o: &Omission) -> String {
    let under = o.heading.as_ref().map(|h| format!(" ({h})")).unwrap_or_default();
    let line = format!("- `{}` {}{under}", o.show, o.title);
    let over = match o.cause {
        LeftOut::Budget => "",
        LeftOut::Decisions => " · over the limit of decisions",
        LeftOut::Lessons => " · over the limit of lessons",
    };
    format!("{}{over}\n", line.split_whitespace().collect::<Vec<_>>().join(" "))
}

const OMISSIONS_HEADING: &str = "\n## Did not fit\n";

/// The line about the omissions that are not named.
fn render_rest(rest: usize, request: &str) -> String {
    format!("+{rest} more: `{request}`\n")
}

fn header(areas: &[String]) -> String {
    let list = if areas.is_empty() {
        "—".into()
    } else {
        areas.join(", ")
    };
    format!("# Memory · areas {list}\n")
}

/// One word of a command line, in quotes when a shell would read it in another way.
fn shell_word(w: &str) -> String {
    let safe = |c: char| c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | '/' | ':' | ',' | '+' | '@' | '%');
    if !w.is_empty() && w.chars().all(safe) {
        return w.into();
    }
    format!("'{}'", w.replace('\'', "'\\''"))
}

/// A path of the project as it is written in one of its folders.
fn seen_from(folder: &str, path: &str) -> String {
    let split = |s: &str| -> Vec<String> {
        let parts = s.split('/').filter(|p| !p.is_empty() && *p != ".");
        parts.map(Into::into).collect()
    };
    let (from, to) = (split(folder), split(path));
    let common = from.iter().zip(&to).take_while(|(a, b)| a == b).count();
    let mut out = vec!["..".to_string(); from.len() - common];
    out.extend_from_slice(&to[common..]);
    match out.first() {
        None => ".".into(),
        Some(p) if p.starts_with('-') => format!("./{}", out.join("/")),
        Some(_) => out.join("/"),
    }
}

/// The `lb context` command of an ask with these areas, for somebody in a folder of the project.
fn request(ask: &Ask, areas: &[String], budget: usize, decisions: usize, folder: &str) -> String {
    let mut s = String::from("lb context");
    for p in &ask.paths {
        s += &format!(" {}", shell_word(&seen_from(folder, p)));
    }
    let mut option = |name: &str, value: &str| {
        // A value that begins with a dash would be read as an option.
        let join = if value.starts_with('-') { '=' } else { ' ' };
        s += &format!(" --{name}{join}{}", shell_word(value));
    };
    for a in areas {
        option("area", a);
    }
    if let Some(q) = &ask.query {
        option("query", q);
    }
    if budget != DEFAULT_BUDGET {
        option("budget", &budget.to_string());
    }
    if decisions != DEFAULT_DECISIONS {
        option("decisions", &decisions.to_string());
    }
    s + " --json"
}

/// The most tokens of a conflict's reason in a notice.
const REASON_TOKENS: usize = 40;
const CONFLICTS_HEADING: &str = "\n## Open conflicts\n";

/// A reason on one line, cut to [`REASON_TOKENS`].
fn short_reason(reason: &str) -> String {
    let line = reason.split_whitespace().collect::<Vec<_>>().join(" ");
    // A token is seldom longer than a word: a long reason is not counted whole.
    let chars: Vec<char> = line.chars().take(REASON_TOKENS * 20).collect();
    let whole = chars.len() == line.chars().count();
    if whole && count(&line) <= REASON_TOKENS {
        return line;
    }
    let cut = |n: usize| {
        let s: String = chars[..n].iter().collect();
        let end = if s.contains(' ') {
            s.rfind(' ').unwrap_or(s.len())
        } else {
            s.len()
        };
        format!("{}…", &s[..end])
    };
    let (mut low, mut high) = (0, chars.len());
    while low < high {
        let mid = (low + high).div_ceil(2);
        if count(&cut(mid)) <= REASON_TOKENS {
            low = mid;
        } else {
            high = mid - 1;
        }
    }
    cut(low)
}

fn notice(c: Conflict) -> ConflictNotice {
    let sides = c.sides.map(|s| s.key);
    let mut n = ConflictNotice {
        id: c.id,
        read: sides.clone().map(|k| format!("lb show {k}")),
        sides,
        reason: short_reason(&c.reason),
        tokens: 0,
    };
    n.tokens = count(&render_notice(&n)) + 1;
    n
}

/// The text of one conflict notice as rendered.
pub fn render_notice(n: &ConflictNotice) -> String {
    format!(
        "- {} contradicts {}: {} (read `{}`, `{}`)",
        n.sides[0], n.sides[1], n.reason, n.read[0], n.read[1]
    )
}

impl Context {
    /// The text an agent reads. Its tokens are [`Context::tokens`].
    pub fn render(&self) -> String {
        let mut s = header(&self.areas);
        if !self.conflicts.is_empty() {
            s.push_str(CONFLICTS_HEADING);
            for n in &self.conflicts {
                s.push_str(&render_notice(n));
                s.push('\n');
            }
        }
        let mut before = None;
        for p in &self.pieces {
            s.push_str(&headings(before, p));
            s.push_str(&render_piece(p));
            s.push('\n');
            before = Some(p);
        }
        if !self.omissions.is_empty() {
            s.push_str(OMISSIONS_HEADING);
            let listed = self.listed.min(self.omissions.len());
            s.extend(self.omissions[..listed].iter().map(render_omission));
            if listed < self.omissions.len() {
                s.push_str(&render_rest(self.omissions.len() - listed, &self.request));
            }
        }
        s
    }

    /// Names as many omissions as fit, the closest first. False when not even their number does.
    fn fit(&mut self) -> bool {
        let all = self.omissions.len();
        // A line about an omission has more tokens than this.
        if all * LEAST_LINE <= self.budget {
            self.listed = all;
            self.tokens = count(&self.render());
            if self.tokens <= self.budget {
                return true;
            }
        }
        self.listed = 0;
        self.tokens = count(&self.render());
        let mut used = self.tokens;
        if used > self.budget {
            return false;
        }
        for o in &self.omissions {
            used += count(&render_omission(o));
            if used > self.budget || self.listed + 1 == all {
                break;
            }
            self.listed += 1;
        }
        while self.listed > 0 {
            self.tokens = count(&self.render());
            if self.tokens <= self.budget {
                return true;
            }
            self.listed -= 1;
        }
        self.tokens = count(&self.render());
        true
    }

    /// The fewest tokens this selection can be shown with.
    fn least(&mut self) -> usize {
        self.listed = 0;
        let short = count(&self.render());
        if self.omissions.len() * LEAST_LINE > short {
            return short;
        }
        self.listed = self.omissions.len();
        short.min(count(&self.render()))
    }
}

/// Fewer tokens than any line about an omission has.
const LEAST_LINE: usize = 6;

/// How close a chunk is, the closest first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Tier {
    /// A lesson whose cue fits the work.
    Lesson,
    /// The paths (or areas) and the query lead to it, and the query strongly.
    Joint,
    /// The short part of a decision that links to a path.
    Direct,
    /// A strong match of the query elsewhere.
    Text,
    /// The paths and, weakly, the query lead to it.
    WeakJoint,
    /// The short part of one of the newest decisions of the areas.
    Newest,
    /// A weak match of the query elsewhere.
    WeakText,
    /// The other parts of a decision that links to a path.
    Reasons,
    /// The rest of the area specs.
    Spec,
    /// What the query met by chance.
    Chance,
}

/// The place of a chunk in the ranking: the fields weigh in their order, so equal chunks
/// always come in one order.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Rank {
    tier: Tier,
    /// How well the query is met, in millionths.
    text: Reverse<i64>,
    /// The first path with a direct link, in the order of the ask.
    path: usize,
    /// The place of the area: deeper ones first.
    area: usize,
    /// How often the record helped the runs that got it ([`crate::Counts::rank`]). Everything
    /// above says how close a chunk is; this and what follows only order equals.
    helped: Reverse<i64>,
    /// Newer decisions first.
    number: Reverse<i64>,
    key: String,
    n: usize,
}

/// The fields of a [`Rank`] that say how close a chunk is.
type Closeness = (Tier, Reverse<i64>, usize, usize);

fn millionths(score: f64) -> Reverse<i64> {
    Reverse((score * 1e6).round() as i64)
}

impl Rank {
    fn closeness(&self) -> Closeness {
        (self.tier, self.text, self.path, self.area)
    }

    fn as_close_as(&self, other: &Rank) -> bool {
        self.closeness() == other.closeness()
    }
}

/// A match with a score under this is a weak one, and so is one this much weaker than the best,
/// unless it has every word.
const STRONG: f64 = 0.2;
const NEAR_BEST: f64 = 0.6;
/// Under this, and not near the best, a chunk only shares a common word or a near meaning with
/// the query: that says nothing about a chunk that is here for another reason.
const CHANCE: f64 = 0.1;
/// Chunks found for the query that compete besides those of the areas and their decisions,
/// and the most of one record.
const FOUND: usize = 12;
const FOUND_OF_RECORD: usize = 2;
/// Every match gets its score, not only the ones that are shown.
const EVERY_MATCH: usize = 1000;

/// What the query says about chunks, by address.
#[derive(Default)]
struct Matches {
    /// The score of [`crate::search`], turned to be higher for better: over 1 with every word.
    by_address: HashMap<(String, usize), f64>,
    best: f64,
}

impl Matches {
    fn note(&mut self, h: &Hit) {
        let x = -h.score;
        self.best = self.best.max(if x > 1.0 { x - 1.0 } else { x });
        self.by_address.insert((h.key.clone(), h.n), x);
    }

    fn score(&self, key: &str, n: usize) -> f64 {
        self.by_address.get(&(key.to_string(), n)).copied().unwrap_or(0.0)
    }

    /// The score, and whether the match is a strong one; nothing for a match by chance.
    fn of(&self, key: &str, n: usize) -> Option<(f64, bool)> {
        let x = *self.by_address.get(&(key.to_string(), n))?;
        let near_best = x >= NEAR_BEST * self.best;
        (x >= CHANCE || near_best).then_some((x, x > 1.0 || (x >= STRONG && near_best)))
    }
}

/// The places a record takes one of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Places {
    Decisions,
    Lessons,
}

/// One way to show a chunk.
#[derive(Clone)]
struct Form {
    piece: Piece,
    places: Option<Places>,
}

/// A chunk that competes. A decision that says the same as a spec stands for both; where it
/// cannot be shown, the text of the spec is the second form.
#[derive(Clone)]
struct Candidate {
    rank: Rank,
    forms: Vec<Form>,
    /// The deliveries of its record, when they are few: it may get the kept place.
    few: Option<usize>,
}

/// Where a piece stands in the text: its group, its record there and its number.
type Place = (Reason, usize, usize);

/// The choice of the pieces for one ask.
struct Selection {
    areas: Vec<String>,
    /// The keys of the specs in the order of their areas.
    specs: Vec<String>,
    mandatory: Vec<Piece>,
    /// The closest first.
    candidates: Vec<Candidate>,
    /// The first candidate of each record.
    first: HashMap<String, usize>,
    /// The open conflicts by the key of each side.
    open: BTreeMap<String, Vec<ConflictNotice>>,
    decisions: usize,
    lessons: usize,
    budget: usize,
    request: String,
    /// Tokens of texts that are counted again and again.
    counted: RefCell<HashMap<String, usize>>,
    /// Tokens of each form as rendered; most are never needed.
    lines: Vec<Vec<OnceCell<usize>>>,
}

/// A chosen candidate and its form.
type Pick = (usize, usize);

impl Selection {
    fn count(&self, text: &str) -> usize {
        if let Some(n) = self.counted.borrow().get(text) {
            return *n;
        }
        let n = count(text);
        self.counted.borrow_mut().insert(text.into(), n);
        n
    }

    fn place(&self, p: &Piece) -> Place {
        let record = match p.reason {
            Reason::Spec => self.specs.iter().position(|k| *k == p.key),
            _ => self.first.get(&p.key).copied(),
        };
        (p.reason, record.unwrap_or(usize::MAX), p.n)
    }

    /// The notices a piece must have: of its record, and of a decision it stands for.
    fn notices<'a>(&'a self, p: &'a Piece) -> impl Iterator<Item = &'a ConflictNotice> {
        std::iter::once(p.key.as_str())
            .chain(p.stands_for())
            .flat_map(|k| self.open.get(k).into_iter().flatten())
    }

    fn cost(&self, (i, form): Pick) -> usize {
        *self.lines[i][form].get_or_init(|| line_tokens(&self.candidates[i].forms[form].piece))
    }

    fn limit(&self, places: Places) -> usize {
        match places {
            Places::Decisions => self.decisions,
            Places::Lessons => self.lessons,
        }
    }

    /// The choice for a budget, with the kept place for a record that few runs got.
    fn select(&self, budget: usize) -> Vec<Pick> {
        let mut few: Option<(usize, &str, usize)> = None;
        let picks = self.walk(budget, None, &mut few);
        match few {
            Some((_, _, i)) if !picks.iter().any(|p| p.0 == i) => self.walk(budget, Some(i), &mut None),
            _ => picks,
        }
    }

    /// Goes through the ranking and takes what fits, whatever did not before it. `kept` goes
    /// before its equals. `few` gets the candidate of the record with the fewest deliveries, then
    /// the first key, that fits before its equals.
    fn walk<'a>(&'a self, budget: usize, kept: Option<usize>, few: &mut Option<(usize, &'a str, usize)>) -> Vec<Pick> {
        let mut w = Walk::new(self, budget);
        let mut from = 0;
        while from < self.candidates.len() {
            let rank = &self.candidates[from].rank;
            let equals = self.candidates[from..]
                .iter()
                .take_while(|c| c.rank.as_close_as(rank))
                .count();
            let class = from..from + equals;
            if kept.is_none() {
                for i in class.clone() {
                    let c = &self.candidates[i];
                    let Some(got) = c.few else { continue };
                    let key = c.forms[0].piece.key.as_str();
                    if few.is_none_or(|(g, k, _)| (got, key) < (g, k)) && w.fits(c, Some(i)).is_some() {
                        *few = Some((got, key, i));
                    }
                }
            }
            for i in kept.into_iter().filter(|k| class.contains(k)) {
                w.take(i);
            }
            for i in class.filter(|i| Some(*i) != kept) {
                w.take(i);
            }
            from += equals;
        }
        w.picks
    }

    /// The deliveries and the key of the record that the kept place is for.
    fn newcomer(&self) -> Option<(usize, &str)> {
        let mut few = None;
        self.walk(self.budget, None, &mut few);
        few.map(|(got, key, _)| (got, key))
    }

    /// How close the decision is that takes the last place; no decision after its equals is
    /// ever taken.
    fn last_place(&self) -> Option<Closeness> {
        let mut w = Walk::new(self, self.budget);
        (0..self.candidates.len()).find_map(|i| {
            w.take(i);
            (w.decisions.len() >= self.decisions).then(|| self.candidates[i].rank.closeness())
        })
    }

    /// The state after everything closer.
    fn after_closer(&self, than: Closeness) -> Walk<'_> {
        let mut w = Walk::new(self, self.budget);
        let closer = self.candidates.iter().take_while(|c| c.rank.closeness() < than);
        (0..closer.count()).for_each(|i| w.take(i));
        w
    }

    /// The fewest tokens that say what is left out: the number and the command, or every line
    /// when there are few. `next` is taken too.
    fn least_note(&self, left: usize, taken: &[bool], next: Option<usize>) -> usize {
        if left == 0 {
            return 0;
        }
        let heading = self.count(OMISSIONS_HEADING);
        let short = heading + self.count(&render_rest(left, &self.request));
        if heading + left * LEAST_LINE >= short {
            return short;
        }
        let others = (0..taken.len()).filter(|i| !taken[*i] && Some(*i) != next);
        let lines = others.map(|i| self.count(&render_omission(&omission(&self.candidates[i], LeftOut::Budget))));
        short.min(heading + lines.sum::<usize>())
    }

    /// The context of a choice, with every omission and none of them named yet.
    fn build(&self, picks: &[Pick], sides: &[Piece]) -> Context {
        let chosen = picks.iter().map(|(i, k)| {
            let mut p = self.candidates[*i].forms[*k].piece.clone();
            p.tokens = self.cost((*i, *k));
            p
        });
        let mut pieces: Vec<Piece> = self.mandatory.iter().cloned().chain(chosen).collect();
        let mut conflicts: Vec<ConflictNotice> = Vec::new();
        for n in pieces.iter().flat_map(|p| self.notices(p)) {
            if !conflicts.iter().any(|c| c.id == n.id) {
                conflicts.push(n.clone());
            }
        }
        pieces.sort_by_key(|p| self.place(p));
        pieces.extend_from_slice(sides);

        let in_places = |x: Places| -> BTreeSet<&str> {
            let forms = picks.iter().map(|(i, k)| &self.candidates[*i].forms[*k]);
            forms
                .filter(|f| f.places == Some(x))
                .map(|f| f.piece.key.as_str())
                .collect()
        };
        let (decisions, lessons) = (in_places(Places::Decisions), in_places(Places::Lessons));
        let taken: BTreeSet<usize> = picks.iter().map(|p| p.0).collect();
        let mut omissions = Vec::new();
        for (i, c) in self.candidates.iter().enumerate() {
            let p = &c.forms[0].piece;
            if taken.contains(&i) || sides.iter().any(|s| (&s.key, s.n) == (&p.key, p.n)) {
                continue;
            }
            let no_place = |x: Places, there: &BTreeSet<&str>| {
                there.len() >= self.limit(x)
                    && c.forms
                        .iter()
                        .all(|f| f.places == Some(x) && !there.contains(f.piece.key.as_str()))
            };
            let cause = match () {
                _ if no_place(Places::Decisions, &decisions) => LeftOut::Decisions,
                _ if no_place(Places::Lessons, &lessons) => LeftOut::Lessons,
                _ => LeftOut::Budget,
            };
            omissions.push(omission(c, cause));
        }
        Context {
            areas: self.areas.clone(),
            conflicts,
            pieces,
            budget: self.budget,
            tokens: 0,
            omissions,
            records: Vec::new(),
            listed: 0,
            request: self.request.clone(),
        }
    }

    /// The best context of the budget. `side` gives the short part of a record by its key, for
    /// the other sides of conflicts.
    fn run(&self, side: &dyn Fn(&str) -> Result<Option<Piece>>) -> Result<Context> {
        // Everything, when it fits; else the mandatory part and what the ranking adds to it.
        let whole = self.select(usize::MAX);
        let mut all = self.build(&whole, &[]);
        let mut picks = whole;
        // The sum of the lines is off by a token here and there; far above it needs no count.
        let sum: usize = all.pieces.iter().map(|p| p.tokens).sum();
        let short_of_all = sum > self.budget.saturating_add(8 + 2 * all.pieces.len());
        if short_of_all || !all.fit() {
            let minimum = self.build(&[], &[]).least();
            if self.budget < minimum {
                return Err(Error::Budget {
                    budget: self.budget,
                    minimum: minimum.min(all.least()),
                });
            }
            picks = self.select(self.budget);
        }

        // The other sides, while they fit: nothing above gives way to them.
        let base = self.build(&picks, &[]);
        let mut sides: Vec<Piece> = Vec::new();
        if !base.conflicts.is_empty() {
            let mut used = base.clone().least();
            let shown = |key: &str| {
                base.pieces
                    .iter()
                    .any(|p| p.key == key || p.stands_for().any(|k| k == key))
            };
            for n in &base.conflicts {
                for (key, other) in [(&n.sides[1], &n.sides[0]), (&n.sides[0], &n.sides[1])] {
                    let there = |p: &Piece| (&p.key == key && p.n == 1) || p.same_as.contains(&format!("{key}#1"));
                    if !shown(other) || base.pieces.iter().chain(&sides).any(there) {
                        continue;
                    }
                    let Some(p) = side(key)? else { continue };
                    let cost = p.tokens + self.count(&headings(sides.last(), &p));
                    if used + cost <= self.budget {
                        used += cost;
                        sides.push(p);
                    }
                }
            }
        }

        // Sums of lines may differ from the count of the whole text by a token or two. The
        // mandatory part alone fits, so the loop ends.
        loop {
            let mut ctx = self.build(&picks, &sides);
            if ctx.fit() {
                return Ok(ctx);
            }
            if sides.pop().is_none() && picks.pop().is_none() {
                return Err(Error::Budget {
                    budget: self.budget,
                    minimum: ctx.least(),
                });
            }
        }
    }
}

/// A context chosen for a session, with what is new in it.
struct Fresh {
    context: Context,
    /// Every chunk that is shown, also those a shown one stands for.
    shown: Vec<Item>,
    /// Chunks that matched and are only named, or not even that.
    offered: Vec<Item>,
    /// The areas a later event need not bring again.
    covered: Vec<String>,
}

/// What a session has, laid over the choice of a context: the ranking stays, and what the
/// session read or what matches only weakly does not compete.
struct Sieve<'a> {
    seen: &'a Seen,
    /// The chunks that competed, by address.
    items: HashMap<String, Item>,
    /// The areas of the ask, as [`Rank::area`] counts them.
    areas: &'a [String],
}

impl Sieve<'_> {
    fn is_shown(&self, address: &str) -> bool {
        self.items.get(address).is_some_and(|i| self.seen.has_shown(i))
    }

    fn keeps(&self, c: &Candidate) -> bool {
        let p = &c.forms[0].piece;
        let own = address(p);
        if matches!(c.rank.tier, Tier::WeakText | Tier::Chance)
            || self.is_shown(&own)
            || p.same_as.iter().any(|a| self.is_shown(a))
        {
            return false;
        }
        // A lesson is here for the work, not for its area.
        let linked = c.rank.tier == Tier::Lesson || c.rank.path != usize::MAX && p.n == 1;
        let known = self.areas.get(c.rank.area).is_some_and(|a| self.seen.covers(a));
        !known || linked || self.items.get(&own).is_some_and(|i| self.seen.is_changed(i))
    }
}

/// The state of one way through the ranking. It sums the tokens of the lines: the text is
/// counted as a whole at the end.
struct Walk<'a> {
    of: &'a Selection,
    budget: usize,
    picks: Vec<Pick>,
    shown: Vec<(Place, &'a Piece, usize)>,
    noticed: BTreeSet<&'a str>,
    /// Tokens of the header and the notices.
    fixed: usize,
    used: usize,
    taken: Vec<bool>,
    decisions: BTreeSet<&'a str>,
    lessons: BTreeSet<&'a str>,
}

/// A candidate that fits: its form, the tokens of its new notices and the sum with it.
struct Fit<'a> {
    form: usize,
    warn: usize,
    sum: usize,
    new: Vec<&'a str>,
}

impl<'a> Walk<'a> {
    fn new(of: &'a Selection, budget: usize) -> Walk<'a> {
        let mut shown: Vec<(Place, &Piece, usize)> = of.mandatory.iter().map(|p| (of.place(p), p, p.tokens)).collect();
        shown.sort_by_key(|s| s.0);
        let mut noticed: BTreeSet<&str> = BTreeSet::new();
        let mut fixed = of.count(&header(&of.areas));
        for n in of.mandatory.iter().flat_map(|p| of.notices(p)) {
            if noticed.is_empty() {
                fixed += of.count(CONFLICTS_HEADING);
            }
            if noticed.insert(&n.id) {
                fixed += n.tokens;
            }
        }
        Walk {
            of,
            budget,
            picks: Vec::new(),
            shown,
            noticed,
            fixed,
            used: 0,
            taken: vec![false; of.candidates.len()],
            decisions: BTreeSet::new(),
            lessons: BTreeSet::new(),
        }
    }

    fn places(&self, p: Places) -> &BTreeSet<&'a str> {
        match p {
            Places::Decisions => &self.decisions,
            Places::Lessons => &self.lessons,
        }
    }

    /// The first form of a candidate that fits what is there now. `at` is its number; one that
    /// does not compete yet has none.
    fn fits<'b>(&self, c: &'b Candidate, at: Option<usize>) -> Option<Fit<'b>>
    where
        'a: 'b,
    {
        let (of, budget): (&'b Selection, usize) = (self.of, self.budget);
        for (k, f) in c.forms.iter().enumerate() {
            let p = &f.piece;
            let no_place = f.places.is_some_and(|x| {
                let there = self.places(x);
                !there.contains(p.key.as_str()) && there.len() >= of.limit(x)
            });
            // A chunk that is longer than the rest of the budget needs no closer look.
            if no_place || self.used + p.tokens > budget.saturating_add(8) {
                continue;
            }
            let mut new: Vec<&ConflictNotice> = Vec::new();
            for n in of.notices(p) {
                if !self.noticed.contains(n.id.as_str()) && !new.iter().any(|x| x.id == n.id) {
                    new.push(n);
                }
            }
            let mut warn: usize = new.iter().map(|n| n.tokens).sum();
            if self.noticed.is_empty() && !new.is_empty() {
                warn += of.count(CONFLICTS_HEADING);
            }
            let fit = |sum| Fit {
                form: k,
                warn,
                sum,
                new: new.iter().map(|n| n.id.as_str()).collect(),
            };
            // Without a budget nothing is asked about the sum.
            if budget == usize::MAX {
                return Some(fit(self.fixed + warn));
            }
            let place = of.place(p);
            let (above, below) = self.shown.split_at(self.shown.partition_point(|s| s.0 < place));
            let own = (place, p, at.map_or_else(|| line_tokens(p), |i| of.cost((i, k))));
            let mut sum = self.fixed + warn;
            let mut before = None;
            for (_, p, tokens) in above.iter().chain([&own]).chain(below) {
                let h = headings(before, p);
                sum += tokens + if h.is_empty() { 0 } else { of.count(&h) };
                before = Some(*p);
            }
            let left = of.candidates.len() - self.picks.len() - usize::from(at.is_some());
            let whole = sum + of.least_note(left, &self.taken, at);
            if whole <= budget {
                return Some(fit(sum));
            }
        }
        None
    }

    fn take(&mut self, i: usize) {
        let of = self.of;
        let Some(fit) = self.fits(&of.candidates[i], Some(i)) else {
            return;
        };
        let f = &of.candidates[i].forms[fit.form];
        let place = of.place(&f.piece);
        let at = self.shown.partition_point(|s| s.0 < place);
        self.shown.insert(at, (place, &f.piece, of.cost((i, fit.form))));
        self.taken[i] = true;
        self.fixed += fit.warn;
        self.used = fit.sum;
        self.noticed.extend(fit.new);
        match f.places {
            Some(Places::Decisions) => self.decisions.insert(&f.piece.key),
            Some(Places::Lessons) => self.lessons.insert(&f.piece.key),
            None => false,
        };
        self.picks.push((i, fit.form));
    }
}

fn omission(c: &Candidate, cause: LeftOut) -> Omission {
    let p = &c.forms[0].piece;
    Omission {
        address: address(p),
        title: p.title.clone(),
        heading: p.heading.clone(),
        tokens: p.tokens,
        cause,
        show: format!("lb show {}", address(p)),
    }
}

fn address(p: &Piece) -> String {
    format!("{}#{}", p.key, p.n)
}

/// Tokens of a piece with the end of its line.
fn line_tokens(p: &Piece) -> usize {
    count(&(render_piece(p) + "\n"))
}

/// A chunk of a record as a piece; its tokens are those of the chunk until it is chosen.
fn piece(reason: Reason, kind: &str, key: &str, title: &str, c: Chunk) -> Piece {
    Piece {
        reason,
        key: key.into(),
        kind: kind.into(),
        n: c.n,
        title: title.into(),
        heading: c.heading,
        text: c.text,
        tokens: c.tokens,
        mandatory: false,
        same_as: Vec::new(),
    }
}

/// Whether a section of a spec is in every context of its area.
fn is_mandatory(heading: Option<&str>) -> bool {
    let name = heading.map(|h| {
        h.trim_matches(|c: char| c.is_whitespace() || "#*_:".contains(c))
            .to_lowercase()
    });
    matches!(name.as_deref(), Some("mandatory rules" | "обязательные правила"))
}

/// Makes one of chunks of one memory that say the same. The mandatory text wins, then the
/// decision with the text of the spec as its second form, then the closest chunk of a spec. Two
/// decisions stay two, and so do two mandatory chunks: a mandatory section is whole. `known`
/// says whether a memory, by its name, has a record.
fn join_same(
    mandatory: &mut [Piece],
    candidates: Vec<Candidate>,
    known: &dyn Fn(Option<&str>, &str) -> bool,
) -> Vec<Candidate> {
    let source = |p: &Piece| p.key.split_once(':').map(|(name, _)| name.to_string());
    let said_by = |p: &Piece| {
        let name = source(p);
        let text = essence(&p.text, &|key| known(name.as_deref(), key));
        (name, text)
    };
    let mut by_rule = HashMap::new();
    for (i, p) in mandatory.iter().enumerate() {
        by_rule.entry(said_by(p)).or_insert(i);
    }
    let mut out: Vec<Candidate> = Vec::new();
    let mut said: HashMap<_, Vec<usize>> = HashMap::new();
    for mut c in candidates {
        let p = &c.forms[0].piece;
        // The text of a decision, not its reasons or what it refused: those have a heading.
        let of_spec = p.kind == "spec";
        if !of_spec && (p.kind != "decision" || p.heading.is_some()) {
            out.push(c);
            continue;
        }
        let text = said_by(p);
        if let Some(i) = by_rule.get(&text) {
            mandatory[*i].same_as.push(address(p));
            continue;
        }
        let same = said.entry(text).or_default();
        // The candidates come the closest first, so the first of a text keeps its rank.
        let twin = same.iter().copied().find(|i: &usize| {
            let q = &out[*i].forms[0].piece;
            of_spec || q.kind == "spec" || p.key == q.key
        });
        let Some(i) = twin else {
            same.push(out.len());
            out.push(c);
            continue;
        };
        let forms = &mut out[i].forms;
        let mut new = c.forms.remove(0);
        let held = &mut forms[0].piece;
        if !of_spec && held.kind == "spec" {
            // The decision stands for the spec, at the place the spec has in the ranking.
            new.piece.same_as = std::iter::once(address(held)).chain(held.same_as.drain(..)).collect();
            held.same_as = vec![address(&new.piece)];
            forms.insert(0, new);
            out[i].few = c.few;
        } else {
            held.same_as.push(address(&new.piece));
            if of_spec && held.kind == "decision" && forms.len() == 1 {
                new.piece.same_as = vec![address(&forms[0].piece)];
                forms.push(new);
            }
        }
    }
    out
}

impl Store {
    /// The notices of this store's open conflicts by the key of each side; `name` is the
    /// prefix of an included memory.
    fn open_notices(&self, name: Option<&str>, by_key: &mut BTreeMap<String, Vec<ConflictNotice>>) -> Result<()> {
        for c in self.conflicts(false)? {
            let n = notice(match name {
                Some(name) => c.prefixed(name),
                None => c,
            });
            for key in &n.sides {
                by_key.entry(key.clone()).or_default().push(n.clone());
            }
        }
        Ok(())
    }

    /// The context for an ask.
    pub fn context(&self, ask: &Ask) -> Result<Context> {
        self.context_with(ask, &[])
    }

    /// The context with the memories of other repositories included read only (decision
    /// 27): their chunks found for the query compete with this memory's, keyed `name:KEY`.
    pub fn context_with(&self, ask: &Ask, others: &[(&str, &Store)]) -> Result<Context> {
        self.context_in(ask, others, None)
    }

    /// The context for files of a checkout: links to files that commits renamed count where
    /// the files are now. Without one only what refs and area paths say counts.
    pub fn context_in(&self, ask: &Ask, others: &[(&str, &Store)], co: Option<&Checkout>) -> Result<Context> {
        self.context_from(ask, others, co, "")
    }

    /// [`Store::context_in`] for somebody who runs commands in `folder`, relative to the folder
    /// of lorebook.toml: [`Context::request`] writes the paths as they are seen from there.
    pub fn context_from(
        &self,
        ask: &Ask,
        others: &[(&str, &Store)],
        co: Option<&Checkout>,
        folder: &str,
    ) -> Result<Context> {
        let chosen = self.choose(ask, others, co, folder, None)?;
        chosen.map(|f| f.context).ok_or_else(|| {
            Error::Rule(
                "no area matches these paths and no decision links to them: give --area or --query (lb area lists the areas)".into(),
            )
        })
    }

    /// The choice behind every context. With `seen` it is one for a session: only what is
    /// closely related and new there. `None` when there is nothing to choose from.
    fn choose(
        &self,
        ask: &Ask,
        others: &[(&str, &Store)],
        co: Option<&Checkout>,
        folder: &str,
        seen: Option<&Seen>,
    ) -> Result<Option<Fresh>> {
        let budget = if ask.budget == 0 { DEFAULT_BUDGET } else { ask.budget };
        let max_decisions = if ask.decisions == 0 {
            DEFAULT_DECISIONS
        } else {
            ask.decisions
        };
        let all_areas = self.areas()?;
        // A repeated area says nothing new: each counts once, where it is named first.
        let mut areas: Vec<String> = Vec::new();
        for a in &ask.areas {
            if !areas.contains(a) {
                areas.push(a.clone());
            }
        }
        // Somebody who got this without asking asks for more with the usual budget.
        let usual = seen.map_or(budget, |_| DEFAULT_BUDGET);
        let request = request(ask, &areas, usual, max_decisions, folder);
        for a in &areas {
            if !all_areas.iter().any(|x| &x.key == a) {
                return Err(Error::NotFound(a.clone()));
            }
        }
        if let Some(co) = co.filter(|_| !ask.paths.is_empty()) {
            self.refresh_links(co)?;
        }
        let mut owners: Vec<Vec<String>> = Vec::new();
        for p in &ask.paths {
            owners.push(self.owners_of(co, p)?);
        }
        let found: Vec<Vec<&str>> = owners
            .iter()
            .map(|l| l.iter().filter_map(|o| o.strip_prefix("area:")).collect())
            .collect();
        for a in in_order(&all_areas, &found) {
            if !areas.contains(&a) {
                areas.push(a);
            }
        }
        // The active decisions of this memory that compete: first those whose own refs lead to
        // the paths, each with the first path it links to.
        let mut decisions: Vec<(Record, Option<usize>)> = Vec::new();
        for (path, l) in owners.iter().enumerate() {
            for key in l.iter().filter(|o| !o.starts_with("area:")) {
                let r = self.record(key)?;
                if r.kind == "decision" && r.state == State::Active && !decisions.iter().any(|(c, _)| c.key == r.key) {
                    decisions.push((r, Some(path)));
                }
            }
        }
        let mut lessons: Vec<(Record, usize)> = Vec::new();
        for f in &ask.lessons {
            let there = lessons.iter().any(|(r, _)| r.key == f.key);
            if let Some((r, _)) = self
                .current(&f.key)?
                .filter(|(r, _)| !there && r.state == State::Active)
            {
                lessons.push((r, f.matched));
            }
        }
        let counts = self.current_counts()?;
        let helped = |key: &str| {
            let c = counts.as_ref().and_then(|c| c.get(key));
            c.map_or_else(|| Counts::default().rank(), Counts::rank)
        };
        let few = |key: &str| {
            let got = counts.as_ref()?.get(key).map_or(0, |c| c.delivered);
            (got < FEW_DELIVERIES).then_some(got)
        };
        if areas.is_empty() && decisions.is_empty() && lessons.is_empty() && ask.query.is_none() {
            return Ok(None);
        }

        let mut open = BTreeMap::new();
        self.open_notices(None, &mut open)?;
        let mut stores: Vec<(Option<&str>, &Store)> = vec![(None, self)];
        let mut hits: Vec<(Option<&str>, Hit)> = Vec::new();
        if let Some(q) = &ask.query {
            for (name, s) in others {
                s.open_notices(Some(name), &mut open)?;
            }
            stores.extend(others.iter().map(|(n, s)| (Some(*n), *s)));
            let q = Query {
                text: q.clone(),
                limit: EVERY_MATCH,
                per_record: EVERY_MATCH,
                ..Query::default()
            };
            hits = search_many(&stores, &q)?;
        }
        let mut matches = Matches::default();
        hits.iter().for_each(|(_, h)| matches.note(h));

        // Then those found for the query in the areas, then the newest of the areas, while
        // there are places.
        let wanted = |h: &Hit| match &h.area {
            _ if areas.is_empty() => ask.kinds.is_empty() || ask.kinds.contains(&h.kind),
            Some(a) => areas.contains(a) && matches.of(&h.key, h.n).is_some(),
            None => false,
        };
        let own = hits
            .iter()
            .filter(|(name, h)| name.is_none() && h.kind == "decision" && wanted(h));
        let mut by_query: Vec<&str> = Vec::new();
        for (_, h) in own {
            if by_query.len() < max_decisions && !by_query.contains(&h.key.as_str()) {
                by_query.push(&h.key);
            }
        }
        let enough = max_decisions + decisions.len() + by_query.len();
        let area_at = |a: Option<&str>| areas.iter().position(|x| Some(x.as_str()) == a);
        let mut newest = self.newest_decisions(&areas, counts.as_ref().map_or(enough, |_| usize::MAX))?;
        if counts.is_some() {
            // The closer area first, as in [`Rank`]; in one area what helped more, then the newest.
            newest.sort_by_cached_key(|(k, a)| (area_at(Some(a)), Reverse(helped(k))));
        }
        let found = by_query.len();
        for (i, key) in by_query
            .into_iter()
            .chain(newest.iter().map(|(k, _)| k.as_str()))
            .enumerate()
        {
            let there = decisions.iter().any(|(c, _)| c.key == key);
            if !there && (i < found || decisions.len() < max_decisions) {
                decisions.push((self.record(key)?, None));
            }
        }
        // Those that few runs got and that are not among these, for the kept place: the fewest
        // deliveries first, then the first key. In an area the session has, a new one is no news.
        let mut spare: Vec<(usize, &str, usize)> = newest
            .iter()
            .filter(|(k, a)| {
                !decisions.iter().any(|(c, _)| c.key == *k) && seen.is_none_or(|s| !s.covers(a) || s.has_met(k))
            })
            .filter_map(|(k, a)| Some((few(k)?, k.as_str(), area_at(Some(a))?)))
            .collect();
        spare.sort_unstable();

        let rank = |tier: Tier, text: f64, path: Option<usize>, area: Option<usize>, number: i64, key: &str, n| Rank {
            tier,
            text: millionths(text),
            path: path.unwrap_or(usize::MAX),
            area: area.unwrap_or(usize::MAX),
            helped: Reverse(helped(key)),
            number: Reverse(number),
            key: key.into(),
            n,
        };
        let mut candidates: Vec<Candidate> = Vec::new();

        // Of a lesson its short part, what to do: the title says when.
        for (r, matched) in &lessons {
            let Some(c) = self.chunks(&r.key)?.into_iter().next() else {
                continue;
            };
            candidates.push(Candidate {
                rank: rank(
                    Tier::Lesson,
                    *matched as f64,
                    None,
                    None,
                    r.number.unwrap_or(0),
                    &r.key,
                    c.n,
                ),
                forms: vec![Form {
                    piece: piece(Reason::Lesson, &r.kind, &r.key, &r.title, c),
                    places: Some(Places::Lessons),
                }],
                few: few(&r.key),
            });
        }

        // The specs of the areas; of the areas above an explicit one only the mandatory rules.
        let mut above: Vec<String> = Vec::new();
        let mut next: Vec<&String> = areas.iter().collect();
        while let Some(a) = next.pop() {
            let parent = all_areas.iter().find(|x| x.key == *a).and_then(|x| x.parent.as_ref());
            if let Some(p) = parent.filter(|p| !areas.contains(p) && !above.contains(p)) {
                above.push(p.clone());
                next.push(p);
            }
        }
        let mut specs: Vec<String> = Vec::new();
        // The area of each record that is here for its area.
        let mut area_of: HashMap<String, String> = HashMap::new();
        let mut mandatory: Vec<Piece> = Vec::new();
        for a in areas.iter().chain(&above) {
            for spec in self.records(&Filter {
                kind: Some("spec".into()),
                area: Some(a.clone()),
                all: false,
            })? {
                let lead = Some(&spec)
                    .filter(|s| s.short.is_empty())
                    .and_then(|s| lead_heading(&s.body));
                for c in self.chunks(&spec.key)? {
                    let mut p = piece(Reason::Spec, &spec.kind, &spec.key, &spec.title, c);
                    if p.heading.is_none() && p.n == 1 && is_mandatory(lead.as_deref()) {
                        p.heading.clone_from(&lead);
                    }
                    if is_mandatory(p.heading.as_deref()) {
                        p.mandatory = true;
                        mandatory.push(p);
                        continue;
                    }
                    let Some(at) = area_at(Some(a)) else { continue };
                    let (tier, text) = match matches.of(&p.key, p.n) {
                        Some((x, true)) => (Tier::Joint, x),
                        Some((x, false)) => (Tier::WeakJoint, x),
                        None => (Tier::Spec, 0.0),
                    };
                    candidates.push(Candidate {
                        rank: rank(tier, text, None, Some(at), 0, &p.key, p.n),
                        forms: vec![Form { piece: p, places: None }],
                        // The area's spec has its place always.
                        few: None,
                    });
                }
                area_of.insert(spec.key.clone(), a.clone());
                specs.push(spec.key);
            }
        }

        let of_decision = |r: &Record, path: Option<usize>| -> Result<Vec<Candidate>> {
            let area = area_at(r.area.as_deref());
            let linked = path.is_some() || area.is_some();
            let mut out = Vec::new();
            for c in self.chunks(&r.key)? {
                let first = c.n == 1;
                let (tier, text) = match matches.of(&r.key, c.n) {
                    Some((x, true)) if linked => (Tier::Joint, x),
                    Some((x, _)) if first && path.is_some() => (Tier::Direct, x),
                    Some((x, true)) => (Tier::Text, x),
                    Some((x, false)) if linked => (Tier::WeakJoint, x),
                    Some((x, false)) => (Tier::WeakText, x),
                    None if first && path.is_some() => (Tier::Direct, 0.0),
                    None if first && linked => (Tier::Newest, 0.0),
                    // The short part of a decision that is found by another part.
                    None if first => (Tier::Chance, matches.score(&r.key, c.n)),
                    None if path.is_some() => (Tier::Reasons, 0.0),
                    // Nothing leads to the other parts of the other decisions.
                    None => continue,
                };
                out.push(Candidate {
                    rank: rank(tier, text, path, area, r.number.unwrap_or(0), &r.key, c.n),
                    forms: vec![Form {
                        piece: piece(Reason::Decision, &r.kind, &r.key, &r.title, c),
                        places: Some(Places::Decisions),
                    }],
                    few: few(&r.key),
                });
            }
            Ok(out)
        };
        for (r, path) in &decisions {
            if let Some(a) = r.area.as_ref().filter(|a| areas.contains(a)) {
                area_of.insert(r.key.clone(), a.clone());
            }
            candidates.extend(of_decision(r, *path)?);
        }

        // Chunks found for the query, of any kind and memory, that are not there yet.
        let mut of_record: HashMap<&str, usize> = HashMap::new();
        let mut places = 0;
        for (name, h) in &hits {
            if !ask.kinds.is_empty() && !ask.kinds.contains(&h.kind) {
                continue;
            }
            let n = of_record.entry(h.key.as_str()).or_default();
            if places == FOUND || *n == FOUND_OF_RECORD {
                continue;
            }
            (*n, places) = (*n + 1, places + 1);
            let own = name.is_none();
            if own && (specs.contains(&h.key) && area_at(h.area.as_deref()).is_some())
                || own && decisions.iter().any(|(r, _)| r.key == h.key)
                || own && lessons.iter().any(|(r, _)| r.key == h.key)
                || mandatory.iter().any(|p| p.key == h.key && p.n == h.n)
            {
                continue;
            }
            let area = area_at(h.area.as_deref()).filter(|_| own);
            if let Some(a) = h.area.as_ref().filter(|_| area.is_some()) {
                area_of.insert(h.key.clone(), a.clone());
            }
            let (tier, text) = match (matches.of(&h.key, h.n), area) {
                (Some((x, true)), Some(_)) => (Tier::Joint, x),
                (Some((x, true)), None) => (Tier::Text, x),
                (Some((x, false)), Some(_)) => (Tier::WeakJoint, x),
                (Some((x, false)), None) => (Tier::WeakText, x),
                (None, _) => (Tier::Chance, matches.score(&h.key, h.n)),
            };
            let c = Chunk {
                n: h.n,
                kind: h.chunk,
                heading: h.heading.clone(),
                text: h.text.clone(),
                tokens: h.tokens,
            };
            candidates.push(Candidate {
                rank: rank(tier, text, None, area, 0, &h.key, h.n),
                forms: vec![Form {
                    piece: piece(Reason::Found, &h.kind, &h.key, &h.title, c),
                    places: (own && h.kind == "decision").then_some(Places::Decisions),
                }],
                few: few(&h.key).filter(|_| own && h.kind != "spec"),
            });
        }

        let known = |name: Option<&str>, key: &str| {
            let store = stores.iter().find(|(n, _)| *n == name).map(|(_, s)| *s);
            store.is_some_and(|s| s.has_record(key).unwrap_or(false))
        };
        let item = |p: &Piece| -> Result<Item> {
            let (source, record) = match p.key.split_once(':') {
                Some((name, bare)) => (name, bare),
                None => ("", p.key.as_str()),
            };
            let store = others.iter().find(|(n, _)| *n == source).map_or(self, |(_, s)| *s);
            let notices = open.get(&p.key).into_iter().flatten().map(render_notice).collect();
            Ok(Item::new(source, record, store.version_of(record)?, p, notices))
        };
        // The selection of these candidates, with what the session leaves of them.
        let arrange = |mut candidates: Vec<Candidate>| -> Result<(Selection, Option<Sieve>)> {
            let mut mandatory = mandatory.clone();
            candidates.sort_by(|a, b| a.rank.cmp(&b.rank));
            let mut items: HashMap<String, Item> = HashMap::new();
            if seen.is_some() {
                for p in mandatory.iter().chain(candidates.iter().map(|c| &c.forms[0].piece)) {
                    items.insert(address(p), item(p)?);
                }
            }
            let mut candidates = join_same(&mut mandatory, candidates, &known);
            let sieve = seen.map(|seen| Sieve {
                seen,
                items,
                areas: &areas,
            });
            if let Some(s) = &sieve {
                mandatory.retain(|p| !s.is_shown(&address(p)));
                candidates.retain(|c| s.keeps(c));
            }
            for p in &mut mandatory {
                p.tokens = line_tokens(p);
            }
            let mut first = HashMap::new();
            for (i, c) in candidates.iter().enumerate() {
                for f in &c.forms {
                    first.entry(f.piece.key.clone()).or_insert(i);
                }
            }
            let selection = Selection {
                lines: candidates
                    .iter()
                    .map(|c| c.forms.iter().map(|_| OnceCell::new()).collect())
                    .collect(),
                request: request.clone(),
                decisions: max_decisions,
                lessons: if ask.lesson_places == 0 {
                    DEFAULT_LESSONS
                } else {
                    ask.lesson_places
                },
                counted: RefCell::default(),
                areas: areas.clone(),
                specs: specs.clone(),
                mandatory,
                candidates,
                first,
                open: open.clone(),
                budget,
            };
            Ok((selection, sieve))
        };
        let side = |key: &str| {
            let (store, bare) = key
                .split_once(':')
                .and_then(|(name, bare)| Some((others.iter().find(|(n, _)| *n == name)?.1, bare)))
                .unwrap_or((self, key));
            let Some(c) = store.chunks(bare)?.into_iter().next() else {
                return Ok(None);
            };
            let r = store.record(bare)?;
            let mut p = piece(Reason::Conflict, &r.kind, key, &r.title, c);
            p.tokens = line_tokens(&p);
            match seen {
                Some(seen) if seen.has_shown(&item(&p)?) => Ok(None),
                _ => Ok(Some(p)),
            }
        };

        // The kept place may go to one of the spare ones: the first that is really there when it
        // competes with the others. The rest of them are not even named.
        let (selection, mut sieve) = arrange(candidates.clone())?;
        let empty = seen.is_some() && selection.mandatory.is_empty() && selection.candidates.is_empty();
        let mut context = if empty { None } else { Some(selection.run(&side)?) };
        if !spare.is_empty() {
            let newcomer = selection.newcomer();
            // How close the closest chunk of a record is, known before the record is read.
            let last_place = selection.last_place();
            let mut found: HashMap<&str, (Tier, Reverse<i64>)> = HashMap::new();
            for (_, h) in hits.iter().filter(|(name, _)| name.is_none()) {
                if let Some((x, strong)) = matches.of(&h.key, h.n) {
                    let tier = if strong { Tier::Joint } else { Tier::WeakJoint };
                    let here = (tier, millionths(x));
                    let best = found.entry(&h.key).or_insert(here);
                    *best = here.min(*best);
                }
            }
            let mut states: Vec<(Closeness, Walk)> = Vec::new();
            for (got, key, area) in spare {
                if newcomer.is_some_and(|n| n <= (got, key)) {
                    break;
                }
                let (tier, text) = found.get(key).copied().unwrap_or((Tier::Newest, millionths(0.0)));
                if last_place.is_some_and(|l| l < (tier, text, usize::MAX, area)) {
                    continue;
                }
                let r = self.record(key)?;
                let own = of_decision(&r, None)?;
                // A quick look, before the whole choice is made with it.
                let has_room = own.iter().any(|c| {
                    let close = c.rank.closeness();
                    let at = states.iter().position(|s| s.0 == close).unwrap_or_else(|| {
                        states.push((close, selection.after_closer(close)));
                        states.len() - 1
                    });
                    states[at].1.fits(c, None).is_some()
                });
                if !has_room {
                    continue;
                }
                // What the query found of it comes as the decision that it is.
                let others = candidates.iter().filter(|c| c.forms[0].piece.key != key);
                let (with, its_sieve) = arrange(others.cloned().chain(own).collect())?;
                let tried = match with.run(&side) {
                    Err(Error::Budget { .. }) => continue,
                    other => other?,
                };
                let is_it = |p: &Piece| p.key == key && p.reason == Reason::Decision;
                if tried.pieces.iter().any(is_it) {
                    area_of.extend(r.area.map(|a| (r.key, a)));
                    (context, sieve) = (Some(tried), its_sieve);
                    break;
                }
            }
        }
        let Some(mut context) = context else {
            return Ok(None);
        };
        context.records = self.shown(&context.pieces, others)?;
        let mut fresh = Fresh {
            context,
            shown: Vec::new(),
            offered: Vec::new(),
            covered: Vec::new(),
        };
        let Some(sieve) = sieve else {
            return Ok(Some(fresh));
        };
        for p in &fresh.context.pieces {
            fresh.shown.push(item(p)?);
            let twins = p.same_as.iter().filter_map(|a| sieve.items.get(a));
            fresh.shown.extend(twins.cloned());
        }
        let left = fresh.context.omissions.iter().map(|o| o.address.as_str());
        let left: Vec<&Item> = left.filter_map(|a| sieve.items.get(a)).collect();
        fresh.offered = left.iter().map(|i| (*i).clone()).collect();
        // An area that got nothing here, only names, is brought when its turn comes.
        let of = |i: &Item, area: &String| i.source.is_empty() && area_of.get(&i.record) == Some(area);
        fresh.covered = areas
            .iter()
            .filter(|a| fresh.shown.iter().any(|i| of(i, a)) || !left.iter().any(|i| of(i, a)))
            .cloned()
            .collect();
        Ok(Some(fresh))
    }

    /// The version of the current text of a record.
    fn version_of(&self, key: &str) -> Result<String> {
        let mut st = self.conn.prepare_cached(
            "SELECT v.vkey FROM records r JOIN versions v ON v.record_id = r.id \
             WHERE r.key = ?1 AND v.carrier IS NULL ORDER BY v.seq DESC LIMIT 1",
        )?;
        Ok(st.query_row([key], |r| r.get(0))?)
    }

    /// The records of this memory whose text some pieces have, also as a text that stands for
    /// the same one of another record under its address.
    fn shown(&self, pieces: &[Piece], others: &[(&str, &Store)]) -> Result<Vec<InContext>> {
        let own = |key: &str| {
            let name = key.split_once(':').map(|(name, _)| name);
            !name.is_some_and(|n| others.iter().any(|(o, _)| *o == n))
        };
        let there: BTreeSet<String> = pieces
            .iter()
            .flat_map(|p| std::iter::once(address(p)).chain(p.same_as.iter().cloned()))
            .collect();
        let keys: BTreeSet<&str> = pieces
            .iter()
            .flat_map(|p| std::iter::once(p.key.as_str()).chain(p.stands_for()))
            .filter(|k| own(k))
            .collect();
        let mut out = Vec::new();
        for key in keys {
            let chunks = self.chunks(key)?;
            out.push(InContext {
                key: key.into(),
                version: self.record(key)?.version,
                full: chunks.iter().all(|c| there.contains(&format!("{key}#{}", c.n))),
            });
        }
        Ok(out)
    }

    fn has_record(&self, key: &str) -> Result<bool> {
        let mut st = self.conn.prepare_cached("SELECT 1 FROM records WHERE key = ?1")?;
        Ok(st.exists([key])?)
    }

    /// The keys of the newest active decisions of some areas, each with its area.
    fn newest_decisions(&self, areas: &[String], limit: usize) -> Result<Vec<(String, String)>> {
        let mut st = self.conn.prepare_cached(
            "SELECT key, area FROM records r WHERE area IN (SELECT value FROM json_each(?1)) AND kind = 'decision' \
             AND state = 'active' AND EXISTS (SELECT 1 FROM versions WHERE record_id = r.id AND carrier IS NULL) \
             ORDER BY number DESC, key DESC LIMIT ?2",
        )?;
        let areas = serde_json::to_string(areas).unwrap_or_default();
        let limit = i64::try_from(limit).unwrap_or(-1);
        let rows = st.query_map(params![areas, limit], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(key: &str, parent: Option<&str>, paths: &[&str]) -> Area {
        Area {
            key: key.into(),
            title: key.into(),
            position: 0,
            parent: parent.map(Into::into),
            paths: paths.iter().map(|p| p.to_string()).collect(),
            about: String::new(),
        }
    }

    #[test]
    fn paths_find_their_areas_and_parents() {
        let areas = vec![
            area("core", None, &["crates/core/**"]),
            area("store", Some("core"), &["crates/core/src/store.rs"]),
            area("cli", None, &["crates/cli/**"]),
        ];
        assert_eq!(
            areas_of(&areas, &["crates/core/src/store.rs".into()]),
            vec!["store", "core"]
        );
        assert_eq!(areas_of(&areas, &["crates/cli".into()]), vec!["cli"]);
        assert_eq!(areas_of(&areas, &["README.md".into()]), Vec::<String>::new());
    }

    #[test]
    fn a_long_reason_is_cut_to_a_line() {
        assert_eq!(short_reason("One\n  line."), "One line.");
        for long in ["many words here ".repeat(200), "x9".repeat(5000), "дом".repeat(400)] {
            let s = short_reason(&long);
            assert!(s.ends_with('…') && s.chars().count() > 5, "{s}");
            assert!(count(&s) <= REASON_TOKENS, "{s}");
        }
    }
}
