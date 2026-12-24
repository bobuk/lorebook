//! What git's history says about a memory (decision 17): the commits of a record, where the
//! files a link names went, and records whose code moved on. The commits of HEAD are read
//! once, in a fixed number of git calls, into a graph; every link is then followed in
//! memory. What a commit did against its parents never changes, so a store keeps it (see `refs`).

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;
use std::rc::Rc;

use serde::{Deserialize, Serialize};

use crate::Result;
use crate::git::{Changes, Checkout, Commit, Files, Git, RENAME_LIMIT, Raw};
use crate::head::{read_record, written_links};
use crate::model::{Area, LinkExpr, Record};

/// One commit that changed a record's file.
#[derive(Debug, Clone, Serialize)]
pub struct Step {
    pub commit: Commit,
    pub version: Option<String>,
    pub state: Option<String>,
    pub title: Option<String>,
}

/// The commits that changed one export file (`rel`: relative to the git folder), newest first.
pub fn history(git: &Git, rel: &str, limit: usize) -> Result<Vec<Step>> {
    let mut out = Vec::new();
    for commit in git.log(&[rel.to_string()], limit)? {
        let r = git.show(&commit.id, rel).ok().and_then(|t| read_record(rel, &t).ok());
        out.push(Step {
            version: r.as_ref().map(|r| r.version.clone()),
            state: r.as_ref().map(|r| r.state.as_str().to_string()),
            title: r.map(|r| r.title),
            commit,
        });
    }
    Ok(out)
}

/// How a link stands in the checkout.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LinkState {
    /// The path is in the checkout and the expression names it.
    Linked,
    /// Commits renamed the file away from the expression; `path` is where it is now.
    Renamed,
    /// It was linked and is gone.
    Lost,
    /// The expression matches nothing, and nothing says it ever did.
    Unmatched,
    /// The file is gone from its name and git cannot say where: more than one file could be
    /// it, or the history is not all there.
    Unresolved,
    /// The expression cannot be read.
    Invalid,
    /// The asked path is not in the checkout; the expression would match it.
    Absent,
}

/// One confirmed rename.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RenameStep {
    pub from: String,
    pub to: String,
    /// How alike the two files are, in percent.
    pub score: u8,
    pub commit: Commit,
}

/// A file a link had, away from the link's expression.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Member {
    pub path: Option<String>,
    pub was: String,
    pub state: LinkState,
    pub steps: Vec<RenameStep>,
    /// The commit that removed it or made it unclear.
    pub commit: Option<Commit>,
    pub candidates: Vec<String>,
    pub reason: Option<String>,
}

/// Where a link stands: the files that moved or went away, and one state for the whole.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Resolved {
    pub state: LinkState,
    pub reason: Option<String>,
    /// The file of this very name is followed elsewhere: a new file under the name is not it.
    pub moved: bool,
    pub members: Vec<Member>,
}

// ---- the graph ----

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Op {
    /// A new file; `to` names the file it was renamed from.
    Add,
    Change,
    Delete,
    /// A rename to `to`, the only file it can be.
    Move,
    /// Gone; every file of `to` could be it. None: git compared no contents.
    Unsure,
}

/// Why a link is [`LinkState::Unmatched`].
pub(crate) const NOTHING: &str = "nothing in the checkout matches it, and no commit shows that it did";

/// What a commit did to one path, against one parent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Event {
    pub op: Op,
    pub path: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub to: Vec<String>,
    #[serde(default)]
    pub score: u8,
    /// The blobs before and after, for files of the export.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blobs: Option<(String, String)>,
}

/// Reads the lines of one diff made with copies on. A deleted file is moved only when one
/// file can be it: git itself picks one of several without a word.
fn events_of(raws: &[Raw], plain: Option<&[Raw]>, in_export: impl Fn(&str) -> bool) -> Vec<Event> {
    let mut targets: BTreeMap<&str, Vec<(&str, u8)>> = BTreeMap::new();
    let mut gone: Vec<&Raw> = Vec::new();
    let mut twins: HashMap<&str, Vec<&str>> = HashMap::new();
    for r in raws {
        if let Some(to) = &r.to {
            targets.entry(&r.path).or_default().push((to, r.score));
        }
        if matches!(r.op, 'R' | 'D') {
            gone.push(r);
            twins.entry(&r.old).or_default().push(&r.path);
        }
    }
    let sources = raws.iter().filter(|r| matches!(r.op, 'D' | 'M' | 'T')).count();
    let adds = raws.iter().filter(|r| r.op == 'A').count();
    let not_compared = sources * adds > RENAME_LIMIT * RENAME_LIMIT;
    let mut out = Vec::new();
    let mut from: BTreeMap<&str, (&str, u8)> = BTreeMap::new();
    for g in &gone {
        // Files of one content that went together cannot be told apart.
        let same = &twins[g.old.as_str()];
        let mut to: Vec<(&str, u8)> = same
            .iter()
            .flat_map(|p| targets.get(p).into_iter().flatten().copied())
            .collect();
        if same.len() == 1 && to.len() > 1 {
            let whole: Vec<_> = to.iter().filter(|(_, s)| *s == 100).copied().collect();
            if whole.len() == 1 {
                to = whole;
            }
        }
        if to.is_empty()
            && let Some(r) = plain.and_then(|p| p.iter().find(|r| r.op == 'R' && r.path == g.path))
        {
            // Another changed file is closer to the new one than this one is.
            to.push((r.to.as_deref().unwrap_or(""), 0));
        }
        let (op, score) = match to.as_slice() {
            [] if not_compared => (Op::Unsure, 0),
            [] => (Op::Delete, 0),
            [(t, s)] if same.len() == 1 && *s > 0 => {
                from.insert(t, (&g.path, *s));
                (Op::Move, *s)
            }
            _ => (Op::Unsure, 0),
        };
        out.push(Event {
            op,
            path: g.path.clone(),
            to: to.iter().map(|(t, _)| t.to_string()).collect(),
            score,
            blobs: None,
        });
    }
    for r in raws {
        let (path, op) = match r.op {
            'D' => continue,
            'M' | 'T' => (&r.path, Op::Change),
            _ => (r.to.as_ref().unwrap_or(&r.path), Op::Add),
        };
        let source = from.get(path.as_str());
        out.push(Event {
            op,
            path: path.clone(),
            to: source.map(|(p, _)| p.to_string()).into_iter().collect(),
            score: source.map_or(0, |(_, s)| *s),
            blobs: in_export(path).then(|| (r.old.clone(), r.new.clone())),
        });
    }
    out
}

/// A set of commits by their place in the graph.
#[derive(Debug, Clone)]
struct Set(Vec<u64>);

impl Set {
    fn new(n: usize) -> Set {
        Set(vec![0; n / 64 + 1])
    }
    fn add(&mut self, i: usize) {
        self.0[i / 64] |= 1 << (i % 64);
    }
    fn has(&self, i: usize) -> bool {
        self.0[i / 64] & (1 << (i % 64)) != 0
    }
}

#[derive(Debug)]
struct Node {
    commit: Commit,
    parents: Vec<usize>,
    /// Per parent (one for a root commit).
    events: Vec<Vec<Event>>,
}

/// Where an expression came into the export.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Origin {
    /// Not in the export at HEAD: written after it.
    Uncommitted,
    At(usize),
    /// Committed, and no commit at hand shows where.
    Unknown,
}

/// The place of a file at a commit.
#[derive(Debug, Clone)]
enum Place {
    Here(String, Vec<RenameStep>),
    Gone(String, Vec<RenameStep>, usize),
    Unsure(String, Vec<RenameStep>, usize, Vec<String>),
}

/// The commits of HEAD, ancestors first, with what they did since the export began.
#[derive(Debug, Default)]
pub(crate) struct History {
    nodes: Vec<Node>,
    /// Commit id to its place.
    places: HashMap<String, usize>,
    /// Path to its events: commit, parent, place in the list.
    by_path: BTreeMap<String, Vec<(usize, usize, usize)>>,
    /// The link expressions of each export file at HEAD.
    at_head: HashMap<String, Vec<String>>,
    /// The link expressions of each blob of the export.
    links: HashMap<String, Vec<String>>,
    /// Why the history cannot be used, when it cannot.
    pub gap: Option<String>,
    /// Commits and blobs read now that a cache did not have.
    pub new_commits: Vec<(String, String)>,
    pub new_blobs: Vec<(String, String)>,
    after: RefCell<HashMap<usize, Rc<Set>>>,
    before: RefCell<HashMap<usize, Rc<Set>>>,
}

/// What a store kept of the history: what a commit did ([`Did`]) by commit, link expressions
/// by blob.
#[derive(Debug, Default)]
pub(crate) struct Kept {
    pub commits: HashMap<String, String>,
    pub blobs: HashMap<String, String>,
}

/// What a commit did against the parents it was read with. The end of a shallow clone has no
/// parents until more of the history comes: then its events are other ones.
#[derive(Debug, Serialize, Deserialize)]
struct Did {
    parents: Vec<String>,
    events: Vec<Vec<Event>>,
}

impl History {
    /// Reads the history of the checkout; what `kept` has is not read again. A git failure
    /// is a gap, not an error: links then say that the history is not there.
    pub fn read(co: &Checkout, kept: &Kept) -> History {
        let mut h = History::default();
        if !co.in_git() || co.export.is_none() {
            return h;
        }
        if let Err(e) = h.fill(co, kept) {
            h = History {
                gap: Some(format!("the git history cannot be read: {e}")),
                ..History::default()
            };
        }
        h
    }

    fn fill(&mut self, co: &Checkout, kept: &Kept) -> Result<()> {
        let commits = co.commits()?;
        if commits.is_empty() {
            return Ok(());
        }
        let starts = co.export_commits()?;
        let place: HashMap<String, usize> = commits
            .iter()
            .enumerate()
            .map(|(i, (c, _))| (c.id.clone(), i))
            .collect();
        // Only commits from the first one of the export on can move a link.
        let mut live = vec![false; commits.len()];
        for (i, (commit, parents)) in commits.into_iter().enumerate() {
            let parents: Vec<usize> = parents.iter().filter_map(|p| place.get(p).copied()).collect();
            live[i] = starts.contains(&commit.id) || parents.iter().any(|p| live[*p]);
            self.nodes.push(Node {
                commit,
                parents,
                events: Vec::new(),
            });
        }
        let mut pairs: Vec<(usize, Option<usize>)> = Vec::new();
        for (i, live) in live.iter().enumerate() {
            if !live {
                continue;
            }
            let did = kept.commits.get(&self.nodes[i].commit.id);
            if let Some(did) = did.and_then(|t| serde_json::from_str::<Did>(t).ok())
                && did.parents == self.parents_of(i)
            {
                self.nodes[i].events = did.events;
                continue;
            }
            if self.nodes[i].parents.is_empty() {
                pairs.push((i, None));
            }
            pairs.extend(self.nodes[i].parents.iter().map(|p| (i, Some(*p))));
        }
        let diffs = co.diffs(&self.named(&pairs), true)?;
        // A file copied from a changed one while another went away: ask again without copies.
        let unclear: Vec<usize> = (0..diffs.len())
            .filter(|i| {
                let d = &diffs[*i];
                d.iter().any(|r| r.op == 'D') && d.iter().any(|r| r.op == 'C')
            })
            .collect();
        let again: Vec<_> = unclear.iter().map(|i| pairs[*i]).collect();
        let plain: HashMap<usize, Vec<Raw>> = unclear.into_iter().zip(co.diffs(&self.named(&again), false)?).collect();
        for (n, ((i, _), raws)) in pairs.iter().zip(&diffs).enumerate() {
            let events = events_of(raws, plain.get(&n).map(Vec::as_slice), |p| co.in_export(p));
            self.nodes[*i].events.push(events);
        }
        let mut fresh: Vec<usize> = pairs.iter().map(|(i, _)| *i).collect();
        fresh.dedup();
        for i in fresh {
            let did = Did {
                parents: self.parents_of(i),
                events: std::mem::take(&mut self.nodes[i].events),
            };
            let text = serde_json::to_string(&did).unwrap_or_default();
            self.new_commits.push((self.nodes[i].commit.id.clone(), text));
            self.nodes[i].events = did.events;
        }
        for (i, node) in self.nodes.iter().enumerate() {
            for (k, events) in node.events.iter().enumerate() {
                for (n, e) in events.iter().enumerate() {
                    self.by_path.entry(e.path.clone()).or_default().push((i, k, n));
                }
            }
        }
        self.places = place;
        self.read_blobs(co, kept)
    }

    /// The ids of a commit's parents, as far as the history here has them.
    fn parents_of(&self, i: usize) -> Vec<String> {
        let node = &self.nodes[i];
        node.parents.iter().map(|p| self.nodes[*p].commit.id.clone()).collect()
    }

    fn named(&self, pairs: &[(usize, Option<usize>)]) -> Vec<(&str, Option<&str>)> {
        let id = |i: usize| self.nodes[i].commit.id.as_str();
        pairs.iter().map(|(c, p)| (id(*c), p.map(id))).collect()
    }

    /// The link expressions of every version of every export file.
    fn read_blobs(&mut self, co: &Checkout, kept: &Kept) -> Result<()> {
        let head = co.export_at_head()?;
        let mut ids: BTreeSet<String> = head.values().cloned().collect();
        for e in self.nodes.iter().flat_map(|n| n.events.iter().flatten()) {
            if let Some((old, new)) = &e.blobs {
                ids.extend([old, new].into_iter().filter(|b| !b.starts_with("0000000")).cloned());
            }
        }
        let mut missing = Vec::new();
        for id in ids {
            match kept.blobs.get(&id).and_then(|t| serde_json::from_str(t).ok()) {
                Some(l) => {
                    self.links.insert(id, l);
                }
                None => missing.push(id),
            }
        }
        for (id, text) in missing.iter().zip(co.blobs(&missing)?) {
            let l = written_links(&text);
            self.new_blobs
                .push((id.clone(), serde_json::to_string(&l).unwrap_or_default()));
            self.links.insert(id.clone(), l);
        }
        for (path, blob) in head {
            let l = self.links.get(&blob).cloned().unwrap_or_default();
            self.at_head.insert(path, l);
        }
        Ok(())
    }

    fn events(&self, path: &str) -> impl DoubleEndedIterator<Item = (usize, usize, &Event)> {
        self.by_path
            .get(path)
            .into_iter()
            .flatten()
            .map(|(i, k, n)| (*i, *k, &self.nodes[*i].events[*k][*n]))
    }

    /// The events of a path in commits that changed it against every parent: a merge that
    /// only took one side over is left out.
    fn own_events(&self, path: &str) -> Vec<(usize, Vec<&Event>)> {
        let mut out: Vec<(usize, Vec<&Event>)> = Vec::new();
        for (i, _, e) in self.events(path) {
            match out.last_mut() {
                Some((last, l)) if *last == i => l.push(e),
                _ => out.push((i, vec![e])),
            }
        }
        out.retain(|(i, l)| l.len() >= self.nodes[*i].parents.len().max(1));
        out
    }

    pub fn commit(&self, i: usize) -> &Commit {
        &self.nodes[i].commit
    }

    /// The commits after one, on every line that has it.
    fn after(&self, from: usize) -> Rc<Set> {
        self.after
            .borrow_mut()
            .entry(from)
            .or_insert_with(|| {
                let mut s = Set::new(self.nodes.len());
                for (i, node) in self.nodes.iter().enumerate().skip(from + 1) {
                    if node.parents.iter().any(|p| *p == from || s.has(*p)) {
                        s.add(i);
                    }
                }
                Rc::new(s)
            })
            .clone()
    }

    /// A commit and everything it came from.
    fn before(&self, from: usize) -> Rc<Set> {
        self.before
            .borrow_mut()
            .entry(from)
            .or_insert_with(|| {
                let mut s = Set::new(self.nodes.len());
                s.add(from);
                for i in (0..=from).rev() {
                    if s.has(i) {
                        self.nodes[i].parents.iter().for_each(|p| s.add(*p));
                    }
                }
                Rc::new(s)
            })
            .clone()
    }

    /// The commit where an export file first appeared, through its own renames (a record
    /// that got another number).
    pub fn first(&self, file: &str) -> Origin {
        if !self.at_head.contains_key(file) {
            return Origin::Uncommitted;
        }
        let mut file = file.to_string();
        let mut limit = usize::MAX;
        loop {
            let own = self.own_events(&file);
            let Some((i, l)) = own
                .iter()
                .find(|(i, l)| *i < limit && l.iter().any(|e| e.op == Op::Add))
            else {
                return Origin::Unknown;
            };
            match l.iter().find_map(|e| e.to.first()) {
                Some(from) => {
                    file = from.clone();
                    limit = *i;
                }
                None => return Origin::At(*i),
            }
        }
    }

    /// The commit that wrote an expression into an export file and that still stands.
    pub fn origin(&self, file: &str, expr: &str) -> Origin {
        let has = |blob: &str| self.links.get(blob).is_some_and(|l| l.iter().any(|x| x == expr));
        if !self.at_head.get(file).is_some_and(|l| l.iter().any(|x| x == expr)) {
            return Origin::Uncommitted;
        }
        let (mut file, mut limit) = (file.to_string(), usize::MAX);
        loop {
            let mut found = None;
            let mut earliest = None;
            let mut moved = None;
            for (i, l) in self.own_events(&file) {
                if i >= limit {
                    break;
                }
                let blobs: Vec<&(String, String)> = l.iter().filter_map(|e| e.blobs.as_ref()).collect();
                let new = blobs.iter().any(|b| has(&b.1));
                let old = blobs.iter().any(|b| has(&b.0));
                match (old, new) {
                    (false, true) => {
                        found = found.or(Some(i));
                        earliest = earliest.or(Some(i));
                    }
                    (_, false) => {
                        found = None;
                        moved = None;
                    }
                    (true, true) => {
                        if let Some(from) = l.iter().find(|e| e.op == Op::Add).and_then(|e| e.to.first()) {
                            moved = Some((from.clone(), i));
                        }
                    }
                }
            }
            match (found.or(earliest), moved) {
                (Some(i), _) => return Origin::At(i),
                (None, Some((from, i))) => {
                    file = from;
                    limit = i;
                }
                (None, None) => return Origin::Unknown,
            }
        }
    }

    fn step(&self, i: usize, e: &Event) -> RenameStep {
        RenameStep {
            from: e.path.clone(),
            to: e.to[0].clone(),
            score: e.score,
            commit: self.commit(i).clone(),
        }
    }

    /// The place of a file after a commit, given its place at one parent.
    fn apply(&self, at: &Place, i: usize, k: usize) -> Place {
        let event = |name: &str, add: bool| {
            let l = self.by_path.get(name)?;
            let from = l.partition_point(|(c, p, _)| (*c, *p) < (i, k));
            l[from..]
                .iter()
                .take_while(|(c, p, _)| (*c, *p) == (i, k))
                .map(|(_, _, n)| &self.nodes[i].events[k][*n])
                .find(|e| (e.op == Op::Add) == add && e.op != Op::Change)
        };
        match at {
            Place::Here(name, steps) => match event(name, false) {
                Some(e) if e.op == Op::Move => {
                    let mut steps = steps.clone();
                    steps.push(self.step(i, e));
                    Place::Here(e.to[0].clone(), steps)
                }
                Some(e) if e.op == Op::Unsure => Place::Unsure(name.clone(), steps.clone(), i, e.to.clone()),
                Some(_) => Place::Gone(name.clone(), steps.clone(), i),
                None => at.clone(),
            },
            Place::Gone(name, steps, _) if event(name, true).is_some() => Place::Here(name.clone(), steps.clone()),
            _ => at.clone(),
        }
    }

    /// Follows a file from its place at a commit to HEAD, along every line of history. The
    /// lines must agree: a file two branches renamed apart is unclear.
    fn follow(&self, start: Place, from: usize) -> Place {
        let name = match &start {
            Place::Here(n, _) | Place::Gone(n, _, _) => n,
            Place::Unsure(..) => return start,
        };
        if !self.events(name).any(|(i, _, e)| i > from && e.op != Op::Change) {
            return start;
        }
        let after = self.after(from);
        let mut places: Vec<Option<Rc<Place>>> = vec![None; self.nodes.len()];
        places[from] = Some(Rc::new(start));
        for i in from + 1..self.nodes.len() {
            if !after.has(i) {
                continue;
            }
            let mut best: Option<Rc<Place>> = None;
            for (k, p) in self.nodes[i].parents.iter().enumerate() {
                let Some(at) = &places[*p] else { continue };
                let next = self.apply(at, i, k);
                best = Some(match best {
                    None => Rc::new(next),
                    Some(b) => match (&*b, &next) {
                        // A line that left the file alone follows the one that moved it.
                        (Place::Here(_, s), Place::Here(_, t)) if t.starts_with(s) => Rc::new(next),
                        (Place::Here(_, s), Place::Here(_, t)) if s.starts_with(t) => b,
                        (Place::Here(x, s), Place::Here(y, _)) if x != y => {
                            let was = s.first().map_or(x, |s| &s.from).clone();
                            Rc::new(Place::Unsure(was, Vec::new(), i, vec![x.clone(), y.clone()]))
                        }
                        (Place::Here(..), _) => b,
                        (_, Place::Here(..)) => Rc::new(next),
                        (Place::Unsure(..), _) => b,
                        (_, Place::Unsure(..)) => Rc::new(next),
                        _ => b,
                    },
                });
            }
            places[i] = best;
        }
        match places.pop().flatten() {
            Some(p) => (*p).clone(),
            None => unreachable!("HEAD comes after every commit"),
        }
    }

    /// The newest commit outside `known` that changed the content of a path, between two
    /// places of the graph.
    fn touched(&self, path: &str, known: &Set, from: usize, to: usize) -> Option<usize> {
        self.own_events(path)
            .into_iter()
            .rev()
            .filter(|(i, _)| (from..=to).contains(i) && !known.has(*i))
            .find(|(_, l)| {
                l.iter().any(|e| match e.op {
                    Op::Change => true,
                    Op::Add => e.score < 100,
                    _ => false,
                })
            })
            .map(|(i, _)| i)
    }

    fn place_of(&self, c: &Commit) -> usize {
        self.places.get(&c.id).copied().unwrap_or(0)
    }

    /// The paths a commit added or changed, as it left them; `None` for a merge.
    pub fn paths_of(&self, i: usize) -> Option<Vec<&str>> {
        let [events] = self.nodes[i].events.as_slice() else {
            return None;
        };
        Some(
            events
                .iter()
                .filter(|e| matches!(e.op, Op::Add | Op::Change))
                .map(|e| e.path.as_str())
                .collect(),
        )
    }
}

// ---- the checkout and its history ----

/// The files of a checkout with the history that explains them: the one resolver of links.
pub(crate) struct World<'a> {
    pub co: &'a Checkout,
    pub files: Files,
    pub history: History,
}

impl<'a> World<'a> {
    pub fn read(co: &'a Checkout, changes: &Changes, kept: &Kept) -> Result<World<'a>> {
        Ok(World {
            co,
            files: co.files(changes)?,
            history: History::read(co, kept),
        })
    }

    pub fn here(&self, path: &str) -> bool {
        self.files.present.contains(path) || (!self.files.removed.contains(path) && self.co.exists(path))
    }

    /// The files of the checkout an expression matches.
    pub fn matched<'b>(&'b self, e: &'b LinkExpr) -> impl Iterator<Item = &'b str> {
        within(&self.files.present, e.folder()).filter(|p| e.matches(p))
    }

    /// Whether a commit is the end of a shallow clone.
    pub fn at_the_end(&self, i: usize) -> bool {
        self.co.shallow.contains(&self.history.commit(i).id)
    }

    /// Reads the place of a file followed from `was` as a link sees it; `None` when it is still there.
    fn seen(&self, was: &str, place: Place) -> Option<Member> {
        let member = |state, path: Option<String>, steps, commit: Option<usize>, candidates, reason| {
            Some(Member {
                path,
                was: was.to_string(),
                state,
                steps,
                commit: commit.map(|c| self.history.commit(c).clone()),
                candidates,
                reason,
            })
        };
        let not_committed = |n: &str| format!("{n} is not in the checkout: it was removed or moved and not committed");
        match place {
            Place::Here(n, steps) | Place::Gone(n, steps, _) if self.here(&n) => {
                if n == was {
                    None
                } else {
                    member(LinkState::Renamed, Some(n), steps, None, Vec::new(), None)
                }
            }
            Place::Here(n, steps) => {
                if n == was && !self.files.removed.contains(&n) {
                    return None;
                }
                let reason = not_committed(&n);
                member(LinkState::Lost, None, steps, None, Vec::new(), Some(reason))
            }
            Place::Gone(n, steps, c) => {
                let reason = format!("{n} was deleted in {}", short(self.history.commit(c)));
                member(LinkState::Lost, None, steps, Some(c), Vec::new(), Some(reason))
            }
            Place::Unsure(n, steps, c, to) => {
                let at = short(self.history.commit(c));
                let reason = if to.is_empty() {
                    format!("{n} went away in {at}, which changes too many files for git to compare")
                } else {
                    format!(
                        "{n} went away in {at} and more than one reading fits: {}",
                        to.join(", ")
                    )
                };
                member(LinkState::Unresolved, None, steps, Some(c), to, Some(reason))
            }
        }
    }

    /// Where a file that had a name at a commit is now. `with_it`: the commit's own renames
    /// count too (a link written in the commit that moved the file).
    pub fn now(&self, name: &str, from: usize, with_it: bool) -> Option<Member> {
        let mut place = Place::Here(name.to_string(), Vec::new());
        if with_it && self.history.nodes[from].events.len() == 1 {
            place = self.history.apply(&place, from, 0);
        }
        self.seen(name, self.history.follow(place, from))
    }

    /// Resolves an expression as the export file `file` of its target has it (`None`: not
    /// in git).
    pub fn resolve(&self, e: &LinkExpr, file: Option<&str>) -> Resolved {
        self.resolve_from(
            e,
            file.map_or(Origin::Uncommitted, |f| self.history.origin(f, &e.source)),
        )
    }

    pub fn resolve_from(&self, e: &LinkExpr, origin: Origin) -> Resolved {
        let mut r = Resolved {
            state: LinkState::Linked,
            reason: None,
            moved: false,
            members: Vec::new(),
        };
        for name in e.as_names() {
            let now = match origin {
                Origin::At(o) => self.now(name, o, true),
                _ => self.seen(name, Place::Here(name.to_string(), Vec::new())),
            };
            if let Some(m) = now {
                r.moved |= !m.steps.is_empty() || m.state == LinkState::Unresolved;
                r.members.push(m);
            }
        }
        if let Origin::At(o) = origin {
            self.away(e, o, &mut r.members);
        }
        let any = self.matched(e).any(|p| !(r.moved && e.names(p)))
            || (!r.moved && e.as_names().any(|n| !n.is_empty() && self.here(n)));
        let has = |s| r.members.iter().any(|m| m.state == s);
        let why = |s| r.members.iter().find(|m| m.state == s).and_then(|m| m.reason.clone());
        r.state = match () {
            () if any => LinkState::Linked,
            () if has(LinkState::Renamed) => LinkState::Renamed,
            () if has(LinkState::Unresolved) => LinkState::Unresolved,
            () if has(LinkState::Lost) => LinkState::Lost,
            () => match origin {
                Origin::At(o) if !self.at_the_end(o) => LinkState::Unmatched,
                Origin::Uncommitted if self.history.gap.is_none() => LinkState::Unmatched,
                _ => LinkState::Unresolved,
            },
        };
        r.reason = match r.state {
            LinkState::Linked | LinkState::Renamed => None,
            LinkState::Unmatched => Some(NOTHING.into()),
            s => why(s).or_else(|| {
                Some(self.history.gap.clone().unwrap_or_else(|| {
                    "nothing in the checkout matches it, and the git history here does not go back to the link".into()
                }))
            }),
        };
        r
    }

    /// The files a folder or a mask matched after its commit and that are elsewhere now.
    fn away(&self, e: &LinkExpr, from: usize, out: &mut Vec<Member>) {
        let h = &self.history;
        let after = h.after(from);
        let on_line =
            |i: usize, k: usize| after.has(i) && h.nodes[i].parents.get(k).is_some_and(|p| *p == from || after.has(*p));
        let mut found: Vec<Member> = Vec::new();
        for (p, places) in range(&h.by_path, e.folder()) {
            if !e.matches(p) || e.names(p) || self.co.in_export(p) {
                continue;
            }
            let events: Vec<(usize, usize, &Event)> = places
                .iter()
                .filter(|(i, k, _)| on_line(*i, *k))
                .map(|(i, k, n)| (*i, *k, &h.nodes[*i].events[*k][*n]))
                .filter(|(_, _, e)| e.op != Op::Change)
                .collect();
            let mut last_move = None;
            for (i, _, ev) in events.iter().filter(|(_, _, ev)| ev.op == Op::Move) {
                last_move = Some(*i);
                if e.matches(&ev.to[0]) {
                    continue;
                }
                let place = h.follow(Place::Here(ev.to[0].clone(), vec![h.step(*i, ev)]), *i);
                if let Some(m) = self.seen(p, place)
                    && !m.path.as_deref().is_some_and(|q| e.matches(q))
                {
                    found.push(m);
                }
            }
            if self.here(p) {
                continue;
            }
            // Not moved, or a new file of the name came after the move and went too.
            let since = match last_move {
                None => Some(from),
                Some(m) => events
                    .iter()
                    .find(|(i, _, ev)| *i > m && ev.op == Op::Add && h.nodes[*i].parents.len() < 2)
                    .map(|(i, _, _)| *i),
            };
            let Some(since) = since else { continue };
            let last = events
                .iter()
                .rev()
                .find(|(i, _, ev)| *i > since && matches!(ev.op, Op::Delete | Op::Unsure));
            let place = match last {
                Some((i, _, ev)) if ev.op == Op::Unsure => Place::Unsure(p.clone(), Vec::new(), *i, ev.to.clone()),
                Some((i, _, _)) => Place::Gone(p.clone(), Vec::new(), *i),
                None => continue,
            };
            if let Some(m) = self.seen(p, place) {
                found.push(m);
            }
        }
        for p in within(&self.files.removed, e.folder()).filter(|p| e.matches(p) && !e.names(p)) {
            if !self.co.in_export(p)
                && let Some(m) = self.seen(p, Place::Here(p.to_string(), Vec::new()))
            {
                found.push(m);
            }
        }
        let mut seen = BTreeSet::new();
        found.retain(|m| seen.insert(m.path.clone().unwrap_or_else(|| format!("\0{}", m.was))));
        out.extend(found);
    }
}

pub(crate) fn short(c: &Commit) -> &str {
    c.id.get(..10).unwrap_or(&c.id)
}

/// The part of a map under a folder, the folder itself included.
fn range<'a, T>(map: &'a BTreeMap<String, T>, folder: &str) -> impl Iterator<Item = (&'a String, &'a T)> {
    let folder = folder.to_string();
    map.range(folder.clone()..)
        .take_while(move |(p, _)| p.starts_with(&folder))
}

pub(crate) fn within<'a>(set: &'a BTreeSet<String>, folder: &str) -> impl Iterator<Item = &'a str> {
    let folder = folder.to_string();
    set.range(folder.clone()..)
        .take_while(move |p| p.starts_with(&folder))
        .map(String::as_str)
}

// ---- stale ----

/// What happened to a linked file after the record's last commit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Drift {
    Changed,
    Renamed,
    Lost,
    /// Gone, and git cannot say where to.
    Unresolved,
    /// The record's own expression matches nothing.
    Unmatched,
}

/// One linked file that moved on after the record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StaleLink {
    pub drift: Drift,
    /// The ref or the area path as written.
    pub expression: String,
    /// The area the link comes from; `None` for the record's own ref.
    pub from: Option<String>,
    /// Where the file is now.
    pub path: Option<String>,
    pub was: Option<String>,
    pub commit: Option<Commit>,
    pub reason: Option<String>,
}

/// A record whose linked files changed, moved or went away after it.
#[derive(Debug, Clone, Serialize)]
pub struct Stale {
    pub key: String,
    pub title: String,
    /// The last commit of the record.
    pub since: Commit,
    /// Linked files with commits after the record, and the newest of them.
    pub changed: Vec<(String, Commit)>,
    /// Linked files and expressions that are not in the checkout.
    pub missing: Vec<String>,
    /// Everything that happened, link by link; a file is listed under its closest link.
    pub links: Vec<StaleLink>,
}

/// Active records whose refs changed in commits after the record's own last commit.
/// `files` maps each record key to its export path relative to the git folder; `repo` is
/// the folder refs are relative to. Records not committed yet are skipped. Areas are not
/// known here: [`crate::Store::stale`] follows their links too.
pub fn stale(git: &Git, repo: &Path, records: &[(Record, String)]) -> Result<Vec<Stale>> {
    let _ = git;
    // <export>/<folder of the kind>/<file>
    let export = records.iter().find_map(|(_, rel)| {
        let (dir, _) = rel.rsplit_once('/')?;
        Some(dir.rsplit_once('/')?.0.to_string())
    });
    let co = Checkout::at(repo, export.as_deref());
    let world = World::read(&co, &co.changes()?, &Kept::default())?;
    Ok(stale_in(&world, &[], records))
}

/// The stale records of a memory; `records` come with their export paths, relative to the
/// checkout.
pub(crate) fn stale_in(w: &World, areas: &[Area], records: &[(Record, String)]) -> Vec<Stale> {
    let export = w.co.export.as_deref().unwrap_or("");
    let mut resolved: HashMap<(String, String), Rc<(LinkExpr, Resolved)>> = HashMap::new();
    let mut drifts: HashMap<(String, String, usize), Rc<Vec<StaleLink>>> = HashMap::new();
    let mut out = Vec::new();
    for (r, rel) in records {
        let Some(since) = w.history.own_events(rel).last().map(|(i, _)| *i) else {
            continue;
        };
        let mut links: Vec<StaleLink> = Vec::new();
        let mut seen = BTreeSet::new();
        let area = areas.iter().find(|a| Some(&a.key) == r.area.as_ref());
        let area_file = area.map(|a| format!("{export}/{}", crate::export::area_path(&a.key)));
        let own = r.refs.iter().map(|x| (x, rel.as_str(), None));
        let theirs = area.iter().flat_map(|a| {
            a.paths
                .iter()
                .map(|x| (x, area_file.as_deref().unwrap_or(""), Some(&a.key)))
        });
        for (source, file, from) in own.chain(theirs) {
            let key = (file.to_string(), source.clone(), since);
            let found = drifts
                .entry(key)
                .or_insert_with(|| {
                    let Ok(e) = LinkExpr::parse(source) else {
                        return Rc::new(Vec::new());
                    };
                    let res = resolved
                        .entry((file.to_string(), source.clone()))
                        .or_insert_with(|| {
                            let r = w.resolve(&e, Some(file));
                            Rc::new((e, r))
                        })
                        .clone();
                    Rc::new(drift(w, &res.0, &res.1, since, from))
                })
                .clone();
            for l in found.iter() {
                if seen.insert((l.drift, l.path.clone().or(l.was.clone()))) {
                    links.push(l.clone());
                }
            }
        }
        if links.is_empty() {
            continue;
        }
        let gone = |l: &&StaleLink| !matches!(l.drift, Drift::Changed | Drift::Renamed);
        out.push(Stale {
            key: r.key.clone(),
            title: r.title.clone(),
            since: w.history.commit(since).clone(),
            changed: links
                .iter()
                .filter(|l| l.drift == Drift::Changed)
                .filter_map(|l| Some((l.path.clone()?, l.commit.clone()?)))
                .collect(),
            missing: links.iter().filter(gone).filter_map(|l| l.was.clone()).collect(),
            links,
        });
    }
    out
}

/// What happened to the files of one link after the record's commit `since`.
fn drift(w: &World, e: &LinkExpr, r: &Resolved, since: usize, from: Option<&String>) -> Vec<StaleLink> {
    let h = &w.history;
    let known = h.before(since);
    let link =
        |drift, path: Option<&str>, was: Option<&str>, commit: Option<Commit>, reason: Option<String>| StaleLink {
            drift,
            expression: e.source.clone(),
            from: from.map(|a| format!("area:{a}")),
            path: path.map(String::from),
            was: was.map(String::from),
            commit,
            reason,
        };
    let end = h.nodes.len();
    let mut out = Vec::new();
    for p in w.matched(e).filter(|p| !(r.moved && e.names(p))) {
        if let Some(i) = h.touched(p, &known, 0, end) {
            out.push(link(Drift::Changed, Some(p), None, Some(h.commit(i).clone()), None));
        }
    }
    for m in &r.members {
        let new = |c: &Commit| !known.has(h.place_of(c));
        match (m.state, &m.path) {
            (LinkState::Renamed, Some(path)) => {
                if let Some(s) = m.steps.iter().rev().find(|s| new(&s.commit)) {
                    out.push(link(
                        Drift::Renamed,
                        Some(path),
                        Some(&m.was),
                        Some(s.commit.clone()),
                        None,
                    ));
                }
                // Each name counts only while the file had it.
                let at: Vec<usize> = m.steps.iter().map(|s| h.place_of(&s.commit)).collect();
                let names = m.steps.iter().map(|s| s.from.as_str()).chain([path.as_str()]);
                let spans = std::iter::once(0)
                    .chain(at.iter().copied())
                    .zip(at.iter().copied().chain([end]));
                let touched = names
                    .zip(spans)
                    .filter_map(|(n, (a, b))| h.touched(n, &known, a, b))
                    .max();
                if let Some(i) = touched {
                    out.push(link(
                        Drift::Changed,
                        Some(path),
                        Some(&m.was),
                        Some(h.commit(i).clone()),
                        None,
                    ));
                }
            }
            (state, _) => {
                // A name of its own that is gone is always worth saying; a file of a folder
                // only when it went after the record.
                if e.names(&m.was) || m.commit.as_ref().is_none_or(new) {
                    let d = if state == LinkState::Unresolved {
                        Drift::Unresolved
                    } else {
                        Drift::Lost
                    };
                    out.push(link(d, None, Some(&m.was), m.commit.clone(), m.reason.clone()));
                }
            }
        }
    }
    // An area may name code to come; a record's own ref may not.
    if from.is_none() && r.members.is_empty() && matches!(r.state, LinkState::Unmatched | LinkState::Unresolved) {
        out.push(link(Drift::Unmatched, None, Some(&e.path), None, r.reason.clone()));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(op: char, score: u8, old: &str, path: &str, to: Option<&str>) -> Raw {
        Raw {
            op,
            score,
            old: old.into(),
            new: "n".into(),
            path: path.into(),
            to: to.map(String::from),
        }
    }

    fn of(raws: &[Raw], plain: Option<&[Raw]>, path: &str) -> (Op, Vec<String>) {
        let e = events_of(raws, plain, |_| false)
            .into_iter()
            .find(|e| e.path == path)
            .unwrap();
        (e.op, e.to)
    }

    #[test]
    fn only_one_possible_target_is_a_move() {
        let one = [raw('R', 80, "x", "a", Some("b"))];
        assert_eq!(of(&one, None, "a"), (Op::Move, vec!["b".into()]));
        let split = [raw('C', 70, "x", "a", Some("b")), raw('R', 80, "x", "a", Some("c"))];
        assert_eq!(of(&split, None, "a"), (Op::Unsure, vec!["b".into(), "c".into()]));
        let whole = [raw('C', 60, "x", "a", Some("b")), raw('R', 100, "x", "a", Some("c"))];
        assert_eq!(
            of(&whole, None, "a"),
            (Op::Move, vec!["c".into()]),
            "the same content wins"
        );
        let twins = [raw('R', 100, "x", "a", Some("c")), raw('D', 0, "x", "b", None)];
        assert_eq!(of(&twins, None, "a").0, Op::Unsure);
        assert_eq!(of(&twins, None, "b").0, Op::Unsure);
    }

    #[test]
    fn a_copy_of_a_changed_file_does_not_hide_a_rename() {
        let with = [raw('D', 0, "x", "a", None), raw('C', 90, "y", "m", Some("b"))];
        let without = [raw('R', 60, "x", "a", Some("b"))];
        assert_eq!(of(&with, Some(&without), "a"), (Op::Unsure, vec!["b".into()]));
        assert_eq!(of(&with, Some(&[]), "a").0, Op::Delete);
    }
}
