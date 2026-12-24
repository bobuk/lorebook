//! Conflicts: two published records of one store that contradict each other.
//!
//! A conflict is one undirected link, kept as one versioned record of the service kind
//! [`CONFLICT`]: its two sides and, when somebody wrote one, the explanation of why they are
//! compatible are head fields; the original reason is the body. Nothing is written into the
//! two records, so their views of the link cannot diverge.
//!
//! Whether a link is open is never stored. It is open exactly when both sides are active and
//! there is no explanation: replacing or retiring a side closes it, bringing the side back
//! opens it again, and an edit of a side's text changes nothing.
//!
//! A link has no chunks: search does not return it, the context of an agent shows it as a
//! notice next to the records it is about.

use std::collections::BTreeMap;

use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::config::Config;
use crate::export::{Finding, Severity, exported};
use crate::model::{Record, State};
use crate::renumber::{Move, Moved};
use crate::store::{Filter, Store};
use crate::{Error, Result};

/// The service kind of conflict links.
pub const CONFLICT: &str = "conflict";

/// The head field with the keys of the two sides, sorted.
const SIDES: &str = "conflict_sides";
/// The head field with the explanation of why the sides are compatible.
const EXPLANATION: &str = "conflict_explanation";

/// A new conflict; the order of `a` and `b` does not matter.
#[derive(Debug, Clone, Default)]
pub struct NewConflict {
    pub a: String,
    pub b: String,
    /// Why the two records contradict each other.
    pub reason: String,
    pub author: String,
    pub human: bool,
    /// YYYY-MM-DD, or a UTC time YYYY-MM-DDTHH:MM:SSZ.
    pub at: String,
}

/// Why the two sides of a conflict are compatible after all.
#[derive(Debug, Clone, Default)]
pub struct Resolution {
    pub explanation: String,
    pub author: String,
    pub human: bool,
    pub at: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ConflictState {
    Open,
    Closed,
}

impl ConflictState {
    pub fn as_str(self) -> &'static str {
        match self {
            ConflictState::Open => "open",
            ConflictState::Closed => "closed",
        }
    }
}

/// One side of a conflict as it is now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ConflictSide {
    pub key: String,
    pub title: String,
    /// `None` when the record is not in this checkout (only for a link that is never exported).
    pub state: Option<State>,
    pub replaced_by: Option<String>,
}

/// One cause that keeps a conflict closed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "why", rename_all = "snake_case")]
pub enum Closure {
    /// Somebody explained why the sides are compatible.
    Compatible { explanation: String },
    /// A side was replaced by another record. The link does not move to that record.
    Replaced { key: String, by: String },
    /// A side was retired: nothing replaces it.
    Retired { key: String },
    /// A side is not in this checkout.
    Missing { key: String },
}

/// A conflict link with its state worked out from its sides.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Conflict {
    /// The key of the link's record; it never changes.
    pub id: String,
    /// The version to give as the base of [`Store::resolve_conflict`].
    pub version: String,
    /// In key order.
    pub sides: [ConflictSide; 2],
    /// The reason given when the link was made.
    pub reason: String,
    pub state: ConflictState,
    /// Every cause that keeps it closed; empty when it is open.
    pub closed_by: Vec<Closure>,
    pub author: String,
    pub at: String,
}

/// A conflict as one of its sides sees it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ConflictView {
    pub id: String,
    pub version: String,
    /// The key of the other side.
    pub other: String,
    pub other_title: String,
    pub reason: String,
    pub state: ConflictState,
    pub closed_by: Vec<Closure>,
}

/// What a write of a conflict did.
#[derive(Debug, Clone, Serialize)]
pub struct ConflictChange {
    pub conflict: Conflict,
    /// The keys whose export files changed; empty when the link was already as asked.
    pub touched: Vec<String>,
}

impl Conflict {
    pub fn is_open(&self) -> bool {
        self.state == ConflictState::Open
    }

    /// The conflict as the record `key` sees it; `None` when it is not a side.
    pub fn seen_from(&self, key: &str) -> Option<ConflictView> {
        let i = self.sides.iter().position(|s| s.key == key)?;
        let other = &self.sides[1 - i];
        Some(ConflictView {
            id: self.id.clone(),
            version: self.version.clone(),
            other: other.key.clone(),
            other_title: other.title.clone(),
            reason: self.reason.clone(),
            state: self.state,
            closed_by: self.closed_by.clone(),
        })
    }

    /// The conflict with every key written as `name:KEY`, as keys of an included memory are.
    pub fn prefixed(mut self, name: &str) -> Conflict {
        let fix = |k: &mut String| *k = format!("{name}:{k}");
        fix(&mut self.id);
        for s in &mut self.sides {
            fix(&mut s.key);
            s.replaced_by.as_mut().map(fix);
        }
        for c in &mut self.closed_by {
            match c {
                Closure::Compatible { .. } => {}
                Closure::Replaced { key, by } => {
                    fix(key);
                    fix(by);
                }
                Closure::Retired { key } | Closure::Missing { key } => fix(key),
            }
        }
        self
    }

    /// The warning of `lb check` about an open conflict.
    pub(crate) fn warning(&self, path: Option<String>) -> Finding {
        Finding {
            path,
            key: Some(self.id.clone()),
            rule: "open_conflict".into(),
            message: format!(
                "{} contradicts {}: {}",
                self.sides[0].key, self.sides[1].key, self.reason
            ),
            severity: Severity::Warning,
        }
    }
}

/// Whether a record is a conflict link. A project may have a kind of its own with this name:
/// its records have no sides and stay ordinary records.
pub(crate) fn is_link(r: &Record) -> bool {
    r.kind == CONFLICT && r.extra.contains_key(SIDES)
}

/// Refuses the ordinary writes of a record for a conflict link.
pub(crate) fn refuse_link(r: &Record) -> Result<()> {
    if is_link(r) {
        return Err(Error::Rule(format!(
            "{} is a conflict: explain it with lb conflict resolve {} --base {} --reason …",
            r.key, r.key, r.version
        )));
    }
    Ok(())
}

/// The keys of the two sides, when the record is a link with two sides.
pub(crate) fn sides_of(r: &Record) -> Option<[String; 2]> {
    if r.kind != CONFLICT {
        return None;
    }
    let sides = r.extra.get(SIDES)?.as_array()?;
    let keys: Vec<String> = sides.iter().filter_map(|s| s.as_str().map(String::from)).collect();
    (keys.len() == sides.len())
        .then(|| <[String; 2]>::try_from(keys).ok())
        .flatten()
}

fn explanation_of(r: &Record) -> Option<&str> {
    r.extra.get(EXPLANATION).and_then(|v| v.as_str())
}

fn title_of(sides: &[String; 2]) -> String {
    format!("{} contradicts {}", sides[0], sides[1])
}

fn set_sides(r: &mut Record, mut sides: [String; 2]) {
    sides.sort();
    r.title = title_of(&sides);
    r.extra.insert(SIDES.into(), sides.to_vec().into());
}

/// What is wrong with the form of a link's record.
pub(crate) fn malformed(r: &Record) -> Option<&'static str> {
    match sides_of(r) {
        None => return Some("a conflict needs two sides"),
        Some([a, b]) if a == b => return Some("a record cannot contradict itself"),
        Some([a, b]) if a > b => return Some("the sides of a conflict are in key order"),
        _ => {}
    }
    if r.body.trim().is_empty() {
        return Some("a conflict needs a reason");
    }
    if r.extra.contains_key(EXPLANATION) && explanation_of(r).is_none_or(|e| e.trim().is_empty()) {
        return Some("the explanation of a conflict is empty");
    }
    if r.state != State::Active || r.replaced_by.is_some() {
        return Some("a conflict is closed by its sides or by an explanation, never by its own state");
    }
    None
}

/// Follows the records a renumbering moved. The id stays; the reason and the explanation
/// keep their words, and the numbers in them follow as in every record.
pub(crate) fn follow(r: &mut Record, moved: &Moved) {
    if let Some(sides) = sides_of(r) {
        set_sides(r, sides.map(|k| moved.key(&k)));
    }
    if let Some(e) = explanation_of(r).map(|e| moved.prose(e)) {
        r.extra.insert(EXPLANATION.into(), e.into());
    }
}

/// Works out a conflict; `now` finds a side's title, state and the record that replaced it.
fn view(r: &Record, now: impl Fn(&str) -> Option<(String, State, Option<String>)>) -> Option<Conflict> {
    let sides = sides_of(r)?.map(|key| match now(&key) {
        Some((title, state, replaced_by)) => ConflictSide {
            key,
            title,
            state: Some(state),
            replaced_by,
        },
        None => ConflictSide {
            key,
            title: String::new(),
            state: None,
            replaced_by: None,
        },
    });
    let mut closed_by = Vec::new();
    if let Some(e) = explanation_of(r) {
        closed_by.push(Closure::Compatible { explanation: e.into() });
    }
    for s in &sides {
        let key = s.key.clone();
        match (s.state, &s.replaced_by) {
            (Some(State::Active), _) => {}
            (None, _) => closed_by.push(Closure::Missing { key }),
            (Some(_), Some(by)) => closed_by.push(Closure::Replaced { key, by: by.clone() }),
            (Some(_), None) => closed_by.push(Closure::Retired { key }),
        }
    }
    Some(Conflict {
        id: r.key.clone(),
        version: r.version.clone(),
        sides,
        reason: r.body.clone(),
        state: if closed_by.is_empty() {
            ConflictState::Open
        } else {
            ConflictState::Closed
        },
        closed_by,
        author: r.author.clone(),
        at: r.at.clone(),
    })
}

fn sorted(mut all: Vec<Conflict>) -> Vec<Conflict> {
    all.sort_by(|a, b| {
        let k = |c: &Conflict| (c.sides[0].key.clone(), c.sides[1].key.clone(), c.id.clone());
        k(a).cmp(&k(b))
    });
    all
}

/// The conflicts among the records of a whole memory, open and closed, in the order of
/// their sides.
pub fn conflicts_in(records: &[Record]) -> Vec<Conflict> {
    let links: Vec<&Record> = records.iter().filter(|r| is_link(r)).collect();
    if links.is_empty() {
        return Vec::new();
    }
    let by_key: BTreeMap<&str, &Record> = records.iter().map(|r| (r.key.as_str(), r)).collect();
    let now = |k: &str| by_key.get(k).map(|r| (r.title.clone(), r.state, r.replaced_by.clone()));
    sorted(links.into_iter().filter_map(|r| view(r, now)).collect())
}

/// The key of a new link, from the records it links as they are when it is made. Two
/// branches that link the same pair get the same key, so git shows both reasons as a merge
/// conflict; two records that only share a number (before a renumbering) give other keys.
fn new_id(cfg: &Config, sides: &[&Record; 2], turn: u32) -> Result<String> {
    let mut h = Sha256::new();
    for r in sides {
        h.update(format!("{}\0{}\0", r.key, r.version));
    }
    if turn > 0 {
        h.update(turn.to_string());
    }
    let id = &hex::encode(h.finalize())[..12];
    Ok(cfg.kind(CONFLICT)?.key_template().render(id))
}

fn one_store(key: &str) -> Result<()> {
    if key.contains(':') {
        return Err(Error::Rule(format!(
            "{key} belongs to another repository: a conflict is written in the memory that holds both records"
        )));
    }
    Ok(())
}

impl Store {
    /// Links two published records that contradict each other. When the pair is linked
    /// already, that link comes back as it is, with its first reason and nothing touched.
    ///
    /// Refused, with nothing written: a blank reason, a record with itself, a record that is
    /// missing or only a draft on a carrier, a conflict link as a side, and a key of
    /// another repository (`name:KEY`).
    pub fn add_conflict(&mut self, cfg: &Config, n: NewConflict) -> Result<ConflictChange> {
        let tx = self.write()?;
        cfg.conflict_kind()?;
        let reason = n.reason.trim();
        if reason.is_empty() {
            return Err(Error::Rule("a conflict needs a reason".into()));
        }
        if n.a == n.b {
            return Err(Error::Rule(format!("{} cannot contradict itself", n.a)));
        }
        let mut sides = Vec::new();
        for key in [&n.a, &n.b] {
            one_store(key)?;
            let r = match self.record(key) {
                Err(Error::NotFound(_)) if !self.drafts_of(key)?.is_empty() => {
                    return Err(Error::Rule(format!(
                        "{key} is a draft on a carrier: only published records can be in conflict"
                    )));
                }
                r => r?,
            };
            if is_link(&r) {
                return Err(Error::Rule(format!("{key} is a conflict itself")));
            }
            sides.push(r);
        }
        sides.sort_by(|a, b| a.key.cmp(&b.key));
        // An open link first, when a merge brought two of one pair.
        let mut same: Vec<Conflict> = self.conflicts_of(&n.a)?;
        same.retain(|c| c.sides.iter().any(|s| s.key == n.b));
        same.sort_by_key(|c| !c.is_open());
        if let Some(conflict) = same.into_iter().next() {
            return Ok(ConflictChange {
                conflict,
                touched: Vec::new(),
            });
        }
        let pair = [&sides[0], &sides[1]];
        let mut turn = 0;
        let mut key = new_id(cfg, &pair, turn)?;
        while self.current(&key)?.is_some() {
            turn += 1;
            key = new_id(cfg, &pair, turn)?;
        }
        let mut r = Record {
            key,
            kind: CONFLICT.into(),
            number: None,
            area: None,
            state: State::Active,
            version: String::new(),
            seq: 1,
            base: None,
            author: n.author,
            human: n.human,
            adr: false,
            title: String::new(),
            short: String::new(),
            replaces: Vec::new(),
            replaced_by: None,
            why: Vec::new(),
            refs: Vec::new(),
            at: n.at,
            body: reason.into(),
            extra: toml::Table::new(),
        };
        set_sides(&mut r, [sides[0].key.clone(), sides[1].key.clone()]);
        r.version = r.content_version();
        self.put_link(cfg, &tx, &r)?;
        tx.commit()?;
        Ok(ConflictChange {
            conflict: self.conflict(&r.key)?,
            touched: vec![r.key],
        })
    }

    /// Closes a conflict with an explanation of why its sides are compatible, on the link's
    /// current version `base`; a stale base and a blank explanation are refused. A link that
    /// has an explanation gets the new one, as a new version.
    pub fn resolve_conflict(&mut self, cfg: &Config, id: &str, base: &str, n: Resolution) -> Result<ConflictChange> {
        let tx = self.write()?;
        one_store(id)?;
        let cur = self.record(id)?;
        if !is_link(&cur) {
            return Err(Error::Rule(format!("{id} is not a conflict: lb conflicts lists them")));
        }
        if cur.version != base {
            return Err(Error::Stale {
                key: id.into(),
                base: base.into(),
                current: cur.version,
            });
        }
        let explanation = n.explanation.trim();
        if explanation.is_empty() {
            return Err(Error::Rule(
                "say why the two records are compatible: the explanation is empty".into(),
            ));
        }
        let mut r = cur.clone();
        r.extra.insert(EXPLANATION.into(), explanation.into());
        r.version = r.content_version();
        if r.version == cur.version {
            return Ok(ConflictChange {
                conflict: self.conflict(id)?,
                touched: Vec::new(),
            });
        }
        r.seq = cur.seq + 1;
        r.base = Some(cur.version);
        r.author = n.author;
        r.human = n.human;
        r.at = n.at;
        self.put_link(cfg, &tx, &r)?;
        tx.commit()?;
        Ok(ConflictChange {
            conflict: self.conflict(id)?,
            touched: vec![id.into()],
        })
    }

    fn put_link(&self, cfg: &Config, tx: &rusqlite::Transaction, r: &Record) -> Result<()> {
        let mut all = self.records(&Filter {
            all: true,
            ..Filter::default()
        })?;
        all.retain(|x| x.key != r.key);
        all.push(r.clone());
        self.check_after(cfg, &self.areas()?, &all)?;
        Store::insert_version(tx, &self.ix, r, None)
    }

    /// The conflicts of this store in the order of their sides: the open ones, or closed
    /// ones too with `all`.
    pub fn conflicts(&self, all: bool) -> Result<Vec<Conflict>> {
        let links = self.records(&Filter {
            kind: Some(CONFLICT.into()),
            ..Filter::default()
        })?;
        let mut out = Vec::new();
        for r in &links {
            out.extend(self.view(r)?);
        }
        out.retain(|c| all || c.is_open());
        Ok(sorted(out))
    }

    /// One conflict by its id.
    pub fn conflict(&self, id: &str) -> Result<Conflict> {
        self.view(&self.record(id)?)?
            .ok_or_else(|| Error::Rule(format!("{id} is not a conflict: lb conflicts lists them")))
    }

    /// Every conflict a record is a side of, open and closed.
    pub fn conflicts_of(&self, key: &str) -> Result<Vec<Conflict>> {
        let mut all = self.conflicts(true)?;
        all.retain(|c| c.sides.iter().any(|s| s.key == key));
        Ok(all)
    }

    fn view(&self, r: &Record) -> Result<Option<Conflict>> {
        let mut now = BTreeMap::new();
        for key in sides_of(r).into_iter().flatten() {
            if let Some((s, _)) = self.current(&key)? {
                now.insert(key, (s.title, s.state, s.replaced_by));
            }
        }
        Ok(view(r, |k| now.get(k).cloned()))
    }

    /// The warnings of `lb check` about the open conflicts of this store. [`crate::check`]
    /// reads the export only: a conflict with a record that is never exported is only here.
    pub fn conflict_warnings(&self) -> Result<Vec<Finding>> {
        Ok(self.conflicts(false)?.iter().map(|c| c.warning(None)).collect())
    }

    /// Whether a record goes into the export: its kind does, and for a conflict so do the
    /// kinds of both sides, since the link names them and says what is wrong with them.
    pub(crate) fn is_exported(&self, cfg: &Config, r: &Record) -> Result<bool> {
        if !exported(cfg, &r.kind) {
            return Ok(false);
        }
        for key in sides_of(r).into_iter().flatten() {
            match self.current(&key)? {
                Some((s, _)) if exported(cfg, &s.kind) => {}
                _ => return Ok(false),
            }
        }
        Ok(true)
    }

    /// Points the conflicts that are only in this store (never exported) to the records
    /// [`crate::renumber()`] moved. Call it after the renumbering and before the next sync,
    /// while the store still has the moved records under their old keys.
    pub fn follow_moves(&mut self, cfg: &Config, moves: &[Move]) -> Result<()> {
        let tx = self.write()?;
        // A record the store knows under this key with another title is not the moved one.
        let mut mine = Vec::new();
        for m in moves {
            if self.current(&m.from)?.is_some_and(|(r, _)| r.title == m.title) {
                mine.push(m.clone());
            }
        }
        let moved = Moved::new(cfg, &mine);
        for cur in self.records(&Filter {
            kind: Some(CONFLICT.into()),
            ..Filter::default()
        })? {
            if !is_link(&cur) || self.is_exported(cfg, &cur)? {
                continue;
            }
            let mut r = cur.clone();
            moved.rewrite(&mut r);
            r.version = r.content_version();
            if r.version != cur.version {
                r.seq = cur.seq + 1;
                r.base = Some(cur.version);
                Store::insert_version(&tx, &self.ix, &r, None)?;
            }
        }
        tx.commit()?;
        Ok(())
    }
}
