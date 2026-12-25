//! What a writer should look at after a write, and an auditor in a whole memory: records
//! that say the same or the opposite, and lessons whose cue never comes. Neither refuses a write, changes a
//! record or merges anything.
//!
//! Which conditions exist is the host's business: it describes them ([`CueSpace`]) and the
//! library compares. Without a description a cue is reported as unchecked.

mod similar;

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::config::Config;
use crate::conflict::{is_link, sides_of};
use crate::export::{Finding, check_loaded, parse, read_files};
use crate::git::Checkout;
use crate::lessons::{Cue, LESSON, NewLesson, Work, score};
use crate::model::{Record, State};
use crate::store::{Change, Edit, Filter, New, Store, search_title};
use crate::{Error, Result};
use similar::{Likeness, Reader, Side, Usual, compare};

pub use similar::THRESHOLD as SIMILAR_FROM;

// ---- the conditions of a host ----

/// The conditions a host creates: a cue is reachable when one combination allows all of it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CueSpace {
    pub combinations: Vec<CueCombination>,
}

/// Values that occur together in one piece of work. A dimension that is left out (`None`) is
/// open: any value may occur. An empty list says that the host never gives a value here.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CueCombination {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub areas: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stacks: Option<Vec<String>>,
}

/// One field of a cue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CueField {
    Role,
    Failure,
    Areas,
    Stacks,
}

const FIELDS: [CueField; 4] = [CueField::Role, CueField::Failure, CueField::Areas, CueField::Stacks];

impl CueField {
    pub fn as_str(self) -> &'static str {
        match self {
            CueField::Role => "role",
            CueField::Failure => "failure",
            CueField::Areas => "areas",
            CueField::Stacks => "stacks",
        }
    }

    /// The values a cue asks for here; empty when it does not set the field.
    fn of(self, cue: &Cue) -> Vec<String> {
        match self {
            CueField::Role => cue.role.iter().cloned().collect(),
            CueField::Failure => Some(cue.failure.clone())
                .filter(|f| !f.is_empty())
                .into_iter()
                .collect(),
            CueField::Areas => cue.areas.clone(),
            CueField::Stacks => cue.stacks.clone(),
        }
    }

    /// The cue with this field alone.
    fn alone(self, cue: &Cue) -> Cue {
        let mut c = Cue::default();
        match self {
            CueField::Role => c.role = cue.role.clone(),
            CueField::Failure => c.failure = cue.failure.clone(),
            CueField::Areas => c.areas = cue.areas.clone(),
            CueField::Stacks => c.stacks = cue.stacks.clone(),
        }
        c
    }
}

impl CueCombination {
    fn allowed(&self, f: CueField) -> Option<&Vec<String>> {
        match f {
            CueField::Role => self.role.as_ref(),
            CueField::Failure => self.failure.as_ref(),
            CueField::Areas => self.areas.as_ref(),
            CueField::Stacks => self.stacks.as_ref(),
        }
    }

    /// The work of this combination that is nearest to a cue. An open dimension has what the
    /// cue asks for.
    fn work(&self, cue: &Cue) -> Work {
        let one = |f: CueField| match self.allowed(f) {
            None => f.of(cue).pop(),
            Some(all) => {
                let fits = |v: &&String| {
                    let work = Work {
                        role: Some(v.to_string()),
                        failure: Some(v.to_string()),
                        ..Work::default()
                    };
                    score(&f.alone(cue), &work).is_some()
                };
                all.iter().find(fits).or(all.first()).cloned()
            }
        };
        let list = |f: CueField| self.allowed(f).cloned().unwrap_or_else(|| f.of(cue));
        Work {
            role: one(CueField::Role),
            failure: one(CueField::Failure),
            areas: list(CueField::Areas),
            stacks: list(CueField::Stacks),
        }
    }
}

/// Why a cue never comes: a field no nearest combination allows as it is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FailedCondition {
    pub field: CueField,
    /// What the cue asks for.
    pub values: Vec<String>,
    /// What may stand there instead; empty when the host never gives this field.
    pub allowed: Vec<String>,
    /// The other fields of the cue that `allowed` goes with. Conditions with the same
    /// `change` are changed together.
    pub with: Vec<CueField>,
    /// The number of the way to repair the cue that this condition belongs to, from 1.
    pub change: usize,
    /// Whether the value occurs at all, in another combination.
    pub occurs: bool,
}

/// What is known about the cue of a lesson.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CueStatus {
    Reachable,
    /// No combination of the host allows it: the only status that is a warning.
    Unreachable,
    /// The cue has fields, and no host described the conditions.
    Unchecked,
    /// The cue is free text from before the fields: nothing can compare it.
    LegacyText,
}

impl CueStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            CueStatus::Reachable => "reachable",
            CueStatus::Unreachable => "unreachable",
            CueStatus::Unchecked => "unchecked",
            CueStatus::LegacyText => "legacy_text",
        }
    }
}

/// The cue of one lesson, checked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CueReport {
    pub key: String,
    pub status: CueStatus,
    /// Every way to repair the cue; empty unless it is unreachable.
    pub failed: Vec<FailedCondition>,
    pub reason: String,
}

fn quoted(values: &[String]) -> String {
    let all: Vec<String> = values.iter().map(|v| format!("«{v}»")).collect();
    all.join(", ")
}

impl CueSpace {
    /// Reads `{"combinations": [{"role": […], "failure": […], "areas": […], "stacks": […]}]}`.
    pub fn parse(text: &str) -> Result<CueSpace> {
        let s: CueSpace = serde_json::from_str(text)
            .map_err(|e| Error::Rule(format!("the description of conditions cannot be read: {e}")))?;
        s.validate()?;
        Ok(s)
    }

    /// Refuses a description that cannot be meant: with no combination or a blank value.
    pub fn validate(&self) -> Result<()> {
        let refused = |why: String| Err(Error::Rule(format!("the description of conditions {why}")));
        if self.combinations.is_empty() {
            return refused("has no combination: every lesson would be out of reach".into());
        }
        for (i, c) in self.combinations.iter().enumerate() {
            for f in FIELDS {
                for v in c.allowed(f).into_iter().flatten() {
                    let at = format!("combination {}, {}", i + 1, f.as_str());
                    if v.trim().is_empty() {
                        return refused(format!("has a blank value ({at})"));
                    }
                    if v.trim() == "*" {
                        return refused(format!(
                            "has the value «*» ({at}): leave the field out to allow every value"
                        ));
                    }
                }
            }
        }
        Ok(())
    }

    /// Whether some combination allows the whole cue, by the rule lessons are chosen by
    /// ([`score`]).
    pub fn reaches(&self, cue: &Cue) -> bool {
        self.combinations.iter().any(|c| score(cue, &c.work(cue)).is_some())
    }

    /// The ways to repair a cue: of the combinations that allow the most of its fields, what
    /// they allow instead of the others.
    fn failed(&self, cue: &Cue) -> Vec<FailedCondition> {
        let set: Vec<CueField> = FIELDS.into_iter().filter(|f| !f.of(cue).is_empty()).collect();
        let fits = |c: &CueCombination, f: CueField| score(&f.alone(cue), &c.work(cue)).is_some();
        let bad: Vec<Vec<CueField>> = self
            .combinations
            .iter()
            .map(|c| set.iter().copied().filter(|f| !fits(c, *f)).collect())
            .collect();
        let least = bad.iter().map(Vec::len).min().unwrap_or(0);
        // One field to change: the values of all combinations count. Several: they belong
        // together, so each combination is a way of its own.
        let mut ways: Vec<Vec<(CueField, Vec<String>)>> = Vec::new();
        for (c, bad) in self.combinations.iter().zip(&bad).filter(|(_, b)| b.len() == least) {
            let way: Vec<(CueField, Vec<String>)> = bad
                .iter()
                .map(|f| (*f, c.allowed(*f).cloned().unwrap_or_default()))
                .collect();
            let known = ways.iter().position(|w| *w == way || least == 1 && w[0].0 == way[0].0);
            match known {
                Some(at) if least == 1 => ways[at][0].1.extend(way.into_iter().flat_map(|(_, v)| v)),
                Some(_) => {}
                None => ways.push(way),
            }
        }
        let mut out = Vec::new();
        for (n, way) in ways.into_iter().enumerate() {
            let changed: Vec<CueField> = way.iter().map(|(f, _)| *f).collect();
            for (field, mut allowed) in way {
                let mut seen = BTreeSet::new();
                allowed.retain(|v| seen.insert(v.trim().to_lowercase()));
                out.push(FailedCondition {
                    field,
                    values: field.of(cue),
                    allowed,
                    with: set.iter().copied().filter(|f| !changed.contains(f)).collect(),
                    change: n + 1,
                    occurs: self.combinations.iter().any(|c| fits(c, field)),
                });
            }
        }
        out
    }
}

/// The reason in one sentence; of many ways to repair a cue it names the first three.
fn explain(cue: &Cue, failed: &[FailedCondition]) -> String {
    let say = |f: &FailedCondition| {
        let name = f.field.as_str();
        let with: Vec<String> = f
            .with
            .iter()
            .map(|w| format!("{} {}", w.as_str(), quoted(&w.of(cue))))
            .collect();
        let what = format!("{name} {}", quoted(&f.values));
        let instead = match f.allowed.is_empty() {
            true => format!("leave {name} out"),
            false => format!("allowed: {}", f.allowed.join(", ")),
        };
        match (f.occurs, with.is_empty()) {
            (false, _) => format!("{what} never occurs ({instead})"),
            (true, true) => format!("{what} does not occur in this combination ({instead})"),
            (true, false) => format!("{what} does not occur with {} ({instead})", with.join(" and ")),
        }
    };
    let ways = failed.iter().map(|f| f.change).max().unwrap_or(0);
    let mut parts: Vec<String> = Vec::new();
    for n in 1..=ways.min(3) {
        let way: Vec<String> = failed.iter().filter(|f| f.change == n).map(say).collect();
        parts.push(way.join(" and "));
    }
    if ways > 3 {
        parts.push(format!("{} more ways", ways - 3));
    }
    format!("the lesson never applies: {}", parts.join("; or "))
}

/// What is known about the cue of a record; `None` when it is not a lesson.
fn cue_report(r: &Record, cues: Option<&CueSpace>) -> Option<CueReport> {
    if r.kind != LESSON {
        return None;
    }
    let cue = Cue::of(r);
    let (status, failed, reason) = match cues {
        _ if cue.is_empty() => (
            CueStatus::LegacyText,
            Vec::new(),
            "the cue is free text and cannot be checked".to_string(),
        ),
        None => (
            CueStatus::Unchecked,
            Vec::new(),
            "the cue was not checked: no description of the host's conditions was given".into(),
        ),
        Some(s) if s.reaches(&cue) => (
            CueStatus::Reachable,
            Vec::new(),
            "the host creates this condition".into(),
        ),
        Some(s) => {
            let failed = s.failed(&cue);
            let reason = explain(&cue, &failed);
            (CueStatus::Unreachable, failed, reason)
        }
    };
    Some(CueReport {
        key: r.key.clone(),
        status,
        failed,
        reason,
    })
}

// ---- similar records ----

/// An active record that seems to say what the written one says, or the opposite.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SimilarRecord {
    pub key: String,
    pub title: String,
    /// From [`SIMILAR_FROM`] to 100.
    pub similarity: u8,
    /// Words that meet, the weightiest first; `a = b` for two words of one meaning.
    pub matches: Vec<String>,
    pub advice: String,
}

/// Two active records that seem to say the same, or to contradict each other.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SimilarPair {
    /// In the order of the keys.
    pub keys: [String; 2],
    pub titles: [String; 2],
    pub similarity: u8,
    pub matches: Vec<String>,
    pub advice: String,
}

/// What to do with two similar records. Words do not tell a repetition from a contradiction, so
/// the advice names both; `keep_one` says how to end a repetition.
fn advice(keep_one: &str) -> String {
    format!(
        "either the same is said again, or the two contradict each other. The same: keep one, {keep_one}. A \
         contradiction: settle which one holds and let it replace the other, or link them as a conflict. Neither: \
         leave both"
    )
}

/// Two records alike enough to say so. The order of the two does not matter.
fn alike(a: &Side, b: &Side) -> Option<Likeness> {
    let l = if a.key <= b.key { compare(a, b) } else { compare(b, a) };
    (l.percent >= SIMILAR_FROM).then_some(l)
}

/// Whether a record takes part: active, and not a link between two records.
fn counts(r: &Record) -> bool {
    r.state == State::Active && !is_link(r)
}

/// Whether a record is compared at all. The spec of an area tells again, in short, what its
/// decisions say: that is its work, and no repetition to clean.
fn is_compared(r: &Record) -> bool {
    counts(r) && r.kind != "spec"
}

/// The stems of everything a record says: the words its search rows have.
fn said(reader: &Reader, r: &Record) -> String {
    reader
        .stems
        .text(&format!("{}\n{}\n{}", search_title(r), r.short, r.body))
}

/// The pairs somebody has looked at: one replaces the other, or a conflict links them. An open
/// conflict is a warning of its own, and both sides of an explained one hold (decision 57).
fn settled(records: &[Record]) -> BTreeSet<[String; 2]> {
    let replaced = records
        .iter()
        .flat_map(|r| r.replaces.iter().map(|o| [r.key.clone(), o.clone()]));
    let mut all: Vec<[String; 2]> = replaced.chain(records.iter().filter_map(sides_of)).collect();
    all.iter_mut().for_each(|p| p.sort());
    all.into_iter().collect()
}

/// Every pair of similar records, each once: the most similar first, then by key. `records`
/// may break any rule of a memory.
fn pairs(records: &[Record], lang: Option<&str>) -> Vec<SimilarPair> {
    let reader = Reader::new(lang);
    let mut active: Vec<&Record> = records.iter().filter(|r| counts(r)).collect();
    active.sort_by(|a, b| a.key.cmp(&b.key));
    active.dedup_by(|a, b| a.key == b.key);
    let mut usual = Usual::default();
    for r in &active {
        usual.count(said(&reader, r).split(' ').filter(|s| !s.is_empty()));
    }
    let compared = active.iter().filter(|r| is_compared(r));
    let sides: Vec<Side> = compared.map(|r| reader.side(r, &usual)).collect();
    let settled = settled(records);
    let mut out = Vec::new();
    for (i, k) in similar::near_pairs(&sides) {
        let (a, b) = (&sides[i], &sides[k]);
        let Some(l) = alike(a, b) else { continue };
        let keys = [a.key.clone(), b.key.clone()];
        if settled.contains(&keys) {
            continue;
        }
        out.push(SimilarPair {
            advice: advice(&format!("amend {} or let {} replace it", a.key, b.key)),
            keys,
            titles: [a.title.clone(), b.title.clone()],
            similarity: l.percent,
            matches: l.matches,
        });
    }
    out.sort_by(|a, b| b.similarity.cmp(&a.similarity).then_with(|| a.keys.cmp(&b.keys)));
    out
}

// ---- what callers get ----

/// What to look at after a write.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Diagnostics {
    /// The most similar first, then by key.
    pub similar: Vec<SimilarRecord>,
    /// The cue of the written record, when it is a lesson.
    pub cue: Option<CueReport>,
}

impl Diagnostics {
    /// The number of warnings: similar records and an unreachable cue.
    pub fn warnings(&self) -> usize {
        self.similar.len() + usize::from(self.cue.as_ref().is_some_and(|c| c.status == CueStatus::Unreachable))
    }
}

/// A write that is done, with its diagnostics.
#[derive(Debug, Clone, Serialize)]
pub struct Written {
    pub key: String,
    /// The version of the record now: the base of the next edit.
    pub version: String,
    /// Whether a new version was saved; `false` when an edit changed nothing.
    pub saved: bool,
    pub change: Change,
    pub diagnostics: Diagnostics,
}

/// What to look at in a whole memory.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Audit {
    /// Each pair once, the most similar first, then by the keys.
    pub similar: Vec<SimilarPair>,
    /// Every active lesson, by key.
    pub cues: Vec<CueReport>,
}

impl Audit {
    /// Audits records as they are, also of a memory that breaks its rules.
    pub(crate) fn of(records: &[Record], lang: Option<&str>, cues: Option<&CueSpace>) -> Audit {
        let reports: BTreeMap<&str, CueReport> = records
            .iter()
            .filter(|r| counts(r))
            .filter_map(|r| Some((r.key.as_str(), cue_report(r, cues)?)))
            .collect();
        Audit {
            similar: pairs(records, lang),
            cues: reports.into_values().collect(),
        }
    }

    pub fn unreachable(&self) -> impl Iterator<Item = &CueReport> {
        self.cues.iter().filter(|c| c.status == CueStatus::Unreachable)
    }

    /// The number of warnings: similar pairs and unreachable cues.
    pub fn warnings(&self) -> usize {
        self.similar.len() + self.unreachable().count()
    }
}

/// The findings of [`crate::check_in`] and the audit of the same export.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Checked {
    pub findings: Vec<Finding>,
    pub audit: Audit,
}

/// [`crate::check_in`] with an audit of the active records the export has, whatever the
/// findings are. A file that cannot be read has no record to audit.
pub fn check_diagnosed(
    cfg: &Config,
    root: &Path,
    co: &Checkout,
    store: Option<&Store>,
    cues: Option<&CueSpace>,
) -> Result<Checked> {
    cues.map_or(Ok(()), CueSpace::validate)?;
    let files = read_files(root)?;
    let l = parse(cfg, &files);
    Ok(Checked {
        findings: check_loaded(cfg, &files, &l, co, store)?,
        audit: Audit::of(&l.records, cfg.search.language.as_deref(), cues),
    })
}

impl Store {
    /// [`Store::add`] with diagnostics of the saved record. `cues` says which conditions the
    /// host creates. The diagnostics are made before the write is committed: when they fail,
    /// nothing is saved.
    pub fn add_diagnosed(&mut self, cfg: &Config, n: New, cues: Option<&CueSpace>) -> Result<Written> {
        self.diagnosed(cues, |s, tx| s.add_in(tx, cfg, n))
    }

    /// [`Store::edit`] with diagnostics of the record as it is after the edit, also when the
    /// edit changed nothing.
    pub fn edit_diagnosed(
        &mut self,
        cfg: &Config,
        key: &str,
        base: &str,
        e: Edit,
        cues: Option<&CueSpace>,
    ) -> Result<Written> {
        self.diagnosed(cues, |s, tx| s.edit_in(tx, cfg, key, base, e))
    }

    /// [`Store::write_lesson`] with diagnostics of the saved lesson.
    pub fn write_lesson_diagnosed(&mut self, cfg: &Config, l: &NewLesson, cues: Option<&CueSpace>) -> Result<Written> {
        cfg.kind(LESSON)?;
        let n = self.lesson_record(l)?;
        self.add_diagnosed(cfg, n, cues)
    }

    /// [`Store::rewrite_lesson`] with diagnostics of the saved lesson.
    pub fn rewrite_lesson_diagnosed(
        &mut self,
        cfg: &Config,
        key: &str,
        base: &str,
        l: &NewLesson,
        cues: Option<&CueSpace>,
    ) -> Result<Written> {
        let e = self.lesson_edit(key, l)?;
        self.edit_diagnosed(cfg, key, base, e, cues)
    }

    /// The audit of every active record of this store, also of kinds that are never
    /// exported. As after a write, a pair that a conflict links, open or explained, is not
    /// reported again. Reads only.
    pub fn audit(&self, cues: Option<&CueSpace>) -> Result<Audit> {
        cues.map_or(Ok(()), CueSpace::validate)?;
        let records = self.records(&Filter::default())?;
        Ok(Audit::of(&records, self.ix.lang.as_deref(), cues))
    }

    fn diagnosed(
        &mut self,
        cues: Option<&CueSpace>,
        write: impl FnOnce(&Store, &rusqlite::Transaction) -> Result<Change>,
    ) -> Result<Written> {
        cues.map_or(Ok(()), CueSpace::validate)?;
        let tx = self.write()?;
        let change = write(self, &tx)?;
        let diagnostics = self.diagnose(&change.record, cues)?;
        tx.commit()?;
        Ok(Written {
            key: change.record.key.clone(),
            version: change.record.version.clone(),
            saved: !change.touched.is_empty(),
            change,
            diagnostics,
        })
    }

    /// The words of every active record, from the search rows; and the records that have no
    /// such row, because they are only a title.
    fn usual(&self, reader: &Reader) -> Result<(Usual, Vec<Record>)> {
        let mut st = self.conn.prepare_cached(
            "SELECT f.key, f.stems FROM chunks_fts f JOIN records r ON r.key = f.key WHERE r.state = 'active'",
        )?;
        let mut of: BTreeMap<String, String> = BTreeMap::new();
        let mut rows = st.query([])?;
        while let Some(r) = rows.next()? {
            let text = of.entry(r.get(0)?).or_default();
            text.push(' ');
            text.push_str(r.get_ref(1)?.as_str().unwrap_or_default());
        }
        let mut usual = Usual::default();
        for text in of.values() {
            usual.count(text.split(' ').filter(|s| !s.is_empty()));
        }
        let mut st = self
            .conn
            .prepare_cached("SELECT key FROM records WHERE state = 'active' ORDER BY key")?;
        let keys: Vec<String> = st.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        let mut bare = Vec::new();
        for key in keys.iter().filter(|k| !of.contains_key(*k)) {
            let r = self.record(key)?;
            if counts(&r) {
                usual.count(said(reader, &r).split(' ').filter(|s| !s.is_empty()));
                bare.push(r);
            }
        }
        Ok((usual, bare))
    }

    fn diagnose(&self, r: &Record, cues: Option<&CueSpace>) -> Result<Diagnostics> {
        if !counts(r) {
            return Ok(Diagnostics::default());
        }
        let cue = cue_report(r, cues);
        let alone = "SELECT NOT EXISTS (SELECT 1 FROM records WHERE state = 'active' AND key != ?1)";
        if !is_compared(r) || self.conn.query_row(alone, [&r.key], |x| x.get(0))? {
            return Ok(Diagnostics {
                similar: Vec::new(),
                cue,
            });
        }
        let reader = Reader::new(self.ix.lang.as_deref());
        let (usual, bare) = self.usual(&reader)?;
        let side = reader.side(r, &usual);
        let mut similar = Vec::new();
        // What the audit leaves out too: see `settled`.
        let links = self.conflicts_of(&r.key)?;
        let linked: BTreeSet<String> = links.iter().filter_map(|c| Some(c.seen_from(&r.key)?.other)).collect();
        // The search finds whoever shares a word; the comparison decides.
        let mut others = bare;
        for key in self.records_sharing(&side.searched(), usual.in_russian())? {
            others.push(self.record(&key)?);
        }
        for other in others {
            let key = other.key.clone();
            if key == r.key || r.replaces.contains(&key) {
                continue;
            }
            if !is_compared(&other) || other.replaces.contains(&r.key) || linked.contains(&key) {
                continue;
            }
            if let Some(l) = alike(&side, &reader.side(&other, &usual)) {
                similar.push(SimilarRecord {
                    advice: advice(&format!("amend {key} and retire {0}, or let {0} replace {key}", r.key)),
                    key,
                    title: other.title,
                    similarity: l.percent,
                    matches: l.matches,
                });
            }
        }
        similar.sort_by(|a, b| b.similarity.cmp(&a.similarity).then_with(|| a.key.cmp(&b.key)));
        Ok(Diagnostics { similar, cue })
    }
}
