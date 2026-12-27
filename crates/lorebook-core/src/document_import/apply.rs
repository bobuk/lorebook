//! A chosen list: validated as a whole, then written as a whole.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use rusqlite::Transaction;
use serde::Serialize;

use super::compare::{Match, Scan, Standing, is_same, short_for, standing};
use super::{
    AREA, FragmentRef, ImportCue, ImportList, ImportProposal, ImportStatus, Memory, Owner, Previous, Provenance,
    Resolve, Sources, Target, area_print, area_text, is_provenance, proposal_id, record_print,
};
use crate::config::{Config, Var, cm_kinds, slug, with_kind};
use crate::conflict::CONFLICT;
use crate::export::{File, hash, load_files, stat};
use crate::lessons::{LESSON, NewLesson};
use crate::model::{Area, LinkExpr, Record, State};
use crate::refs::By;
use crate::store::{Edit, FileState, New, Store};
use crate::validate::validate;
use crate::{Error, Result};

/// What happens to one proposal of a list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ImportVerb {
    Create,
    Update,
    /// The record stays as it is and counts as imported from this source.
    Keep,
    /// Nothing to write.
    Unchanged,
}

impl ImportVerb {
    pub fn as_str(self) -> &'static str {
        match self {
            ImportVerb::Create => "create",
            ImportVerb::Update => "update",
            ImportVerb::Keep => "keep",
            ImportVerb::Unchanged => "unchanged",
        }
    }
}

/// One change of the memory as it is, or would be, written.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ImportAction {
    pub id: String,
    pub action: ImportVerb,
    /// The key of the record, `area:KEY` for an area. Of a dry run: the key it would get now.
    pub key: String,
    /// The version it has after this.
    pub version: String,
    #[serde(flatten)]
    pub says: Previous,
    pub source: FragmentRef,
    /// What an updated record said before.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub previous: Option<Previous>,
}

/// Why a list is refused.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ImportProblem {
    /// The proposal; `None` when it is about the whole list.
    pub id: Option<String>,
    /// `empty`, `identity`, `duplicate`, `bad_source`, `source_changed`, `target_changed`,
    /// `disputed`, `bad_kind`, `bad_text`, `missing_area`, `conflict` or `rule`.
    pub rule: String,
    pub message: String,
}

impl ImportProblem {
    /// Whether a new preview is the way out: the documents or the memory changed since.
    pub fn is_stale(&self) -> bool {
        matches!(self.rule.as_str(), "source_changed" | "target_changed")
    }
}

/// What a list did, or would do.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct ImportOutcome {
    /// Nothing is written while there is a problem.
    pub problems: Vec<ImportProblem>,
    pub actions: Vec<ImportAction>,
    /// Kinds that are, or would be, added to lorebook.toml.
    pub kinds_added: Vec<String>,
    /// The written export files; empty for a dry run.
    pub written: Vec<String>,
}

/// Where the memory of a project is.
#[derive(Debug, Clone)]
pub struct ImportPlace {
    /// The folder of lorebook.toml; paths of documents are relative to it.
    pub project: PathBuf,
    /// lorebook.toml itself.
    pub config: PathBuf,
    /// The export folder.
    pub export: PathBuf,
    /// The store file; made when it is missing and something is written.
    pub store: PathBuf,
}

/// Reads a list: the JSON of a preview, or an object with `proposals` alone.
pub fn parse_list(text: &str) -> Result<ImportList> {
    let list: ImportList =
        serde_json::from_str(text).map_err(|e| Error::Rule(format!("not a list of proposals: {e}")))?;
    if list.format != 1 {
        return Err(Error::Rule(format!(
            "a list of format {}: this lorebook reads format 1",
            list.format
        )));
    }
    Ok(list)
}

// ---- validation ----

struct Step {
    verb: ImportVerb,
    says: Previous,
    adr: bool,
    source: FragmentRef,
    id: String,
    target: Option<Target>,
}

struct Problems(Vec<ImportProblem>);

impl Problems {
    fn add(&mut self, id: Option<&str>, rule: &str, message: impl Into<String>) {
        self.0.push(ImportProblem {
            id: id.map(String::from),
            rule: rule.into(),
            message: message.into(),
        });
    }
}

/// The text of a proposal in the form it is written in.
fn normal(cfg: &Config, p: &ImportProposal) -> Previous {
    let line = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    let body = |s: &str| super::text::normal(s).trim_matches('\n').trim_end().to_string();
    let area = p
        .area
        .as_deref()
        .map(str::trim)
        .filter(|a| !a.is_empty())
        .map(String::from);
    let lesson = p.kind == LESSON;
    let cue = lesson.then(|| {
        let c = p.cue.clone().unwrap_or_default().cue(area.as_deref());
        ImportCue::of(&c)
    });
    let content = body(&p.content);
    let title = match &cue {
        Some(c) => c.cue(area.as_deref()).line(),
        None => line(&p.title),
    };
    let short = match body(&p.short) {
        s if s.is_empty() && !lesson => short_for(cfg, &p.kind, &title, &content),
        s => s,
    };
    Previous {
        kind: p.kind.clone(),
        title,
        area,
        short,
        content,
        cue,
        paths: p.paths.clone(),
    }
}

impl<'a> Scan<'a> {
    /// How a proposal of a list stands to the memory now, whatever the list says about it.
    fn standing_of(&self, p: &ImportProposal, hash: &str) -> Standing<'a> {
        let Some(doc) = self.docs.iter().find(|d| d.doc.path == p.source.path) else {
            return self.fresh(p);
        };
        let of_unit = doc.units.iter().position(|u| u.label == p.source.fragment);
        let found = match of_unit.map(|n| &doc.found[n]) {
            Some(Match::None) | None => {
                let same = |o: &&Owner| o.source().is_some_and(|s| s.fragment == p.source.fragment);
                let mut all: Vec<Owner> = doc.cited.iter().filter(same).copied().collect();
                all.sort_by_key(|o| !o.active());
                match all.as_slice() {
                    [] => Match::None,
                    [a, b, ..] if a.active() && b.active() => Match::Many(all),
                    [a, ..] => Match::One(*a),
                }
            }
            Some(m) => m.clone(),
        };
        standing(&found, &p.source.path, hash).unwrap_or_else(|| self.fresh(p))
    }
}

/// Validates a list and says what each proposal does.
fn plan(cfg: &Config, memory: &Memory, sources: &Sources, list: &ImportList) -> (Vec<Step>, Vec<ImportProblem>) {
    let scan = Scan::new(memory, sources);
    let mut bad = Problems(Vec::new());
    let mut steps: Vec<Step> = Vec::new();
    if list.proposals.is_empty() {
        bad.add(None, "empty", "the list has no proposals: nothing is chosen");
    }
    let mut ids: BTreeSet<String> = BTreeSet::new();
    let mut parts: HashMap<&str, Vec<super::Fragment>> = HashMap::new();
    for p in &list.proposals {
        let own = proposal_id(&p.source.path, &p.source.fragment);
        let id = if p.id.is_empty() { own.as_str() } else { p.id.as_str() };
        if id != own {
            let place = format!("{}#{}", p.source.path, p.source.fragment);
            let why =
                format!("the id does not belong to {place}: that is {own}; leave the id out of a proposal you add");
            bad.add(Some(id), "identity", why);
            continue;
        }
        if !ids.insert(own.clone()) {
            let why = "it is in the list twice; give each its own name after the fragment, as in item+name";
            bad.add(Some(id), "duplicate", why);
            continue;
        }
        let Some(doc) = sources.documents.iter().find(|d| d.path == p.source.path) else {
            bad.add(
                Some(id),
                "bad_source",
                format!("{} is not a document of this project", p.source.path),
            );
            continue;
        };
        let (base, part) = p.source.fragment.split_once('+').unwrap_or((&p.source.fragment, ""));
        if p.source.fragment.contains(['#', '\n', ' ']) || (base.len() != p.source.fragment.len() && part.is_empty()) {
            let why = format!("«{}» is not the name of a fragment", p.source.fragment);
            bad.add(Some(id), "bad_source", why);
            continue;
        }
        let known = parts.entry(&doc.path).or_insert_with(|| super::fragments(doc));
        let Some(f) = known.iter().find(|f| f.name == base) else {
            let why = format!("{} has no text «{base}» any more: take a new preview", doc.path);
            bad.add(Some(id), "source_changed", why);
            continue;
        };
        let full = known.iter().find(|f| f.name == super::DOCUMENT);
        if p.source.hash != f.hash && full.is_none_or(|d| d.hash != p.source.hash) {
            let why = format!(
                "{}#{base} changed since the list was made: take a new preview",
                doc.path
            );
            bad.add(Some(id), "source_changed", why);
            continue;
        }
        let source = FragmentRef {
            hash: f.hash.clone(),
            lines: Some(f.lines),
            ..p.source.clone()
        };
        if let Some(step) = step(cfg, &scan, p, id, source, &mut bad) {
            steps.push(step);
        }
    }
    together(memory, &steps, list, &mut bad);
    (steps, bad.0)
}

/// What one proposal does, or `None` with the problem.
fn step(
    cfg: &Config,
    scan: &Scan,
    p: &ImportProposal,
    id: &str,
    source: FragmentRef,
    bad: &mut Problems,
) -> Option<Step> {
    let says = normal(cfg, p);
    let s = scan.standing_of(p, &source.hash);
    let (verb, target) = match verb(&s, p, &says) {
        Ok(v) => v,
        Err((rule, why)) => {
            bad.add(Some(id), rule, why);
            return None;
        }
    };
    if let Some(o) = target.filter(|o| o.kind() != says.kind) {
        let why = format!("{} is a {}, it cannot become a {}", o.key(), o.kind(), says.kind);
        bad.add(Some(id), "bad_kind", why);
        return None;
    }
    if matches!(verb, ImportVerb::Create | ImportVerb::Update) {
        let before = bad.0.len();
        let known = says.kind == AREA || says.kind == LESSON || cfg.kind(&says.kind).is_ok();
        if !known || says.kind == "spec" || says.kind == CONFLICT {
            let why = format!("«{}» is not a kind that an import can write", says.kind);
            bad.add(Some(id), "bad_kind", why);
        }
        if says.title.is_empty() {
            bad.add(Some(id), "bad_text", "it has no title");
        }
        if says.content.is_empty() {
            bad.add(Some(id), "bad_text", "it has no content");
        }
        if says.kind == AREA && says.area.is_none() {
            bad.add(Some(id), "bad_text", "an area needs its key in «area»");
        }
        if let Some(c) = says.cue.as_ref().filter(|c| c.cue(says.area.as_deref()).is_empty()) {
            let why = format!("the lesson «{}» needs an area, a stack, a role or a failure", c.when);
            bad.add(Some(id), "bad_text", why);
        }
        if says.kind != LESSON && p.cue.is_some() || says.kind != AREA && !says.paths.is_empty() {
            bad.add(
                Some(id),
                "bad_text",
                "«cue» is for a lesson and «paths» are for an area",
            );
        }
        if bad.0.len() > before {
            return None;
        }
    }
    Some(Step {
        verb,
        says,
        adr: p.adr,
        source,
        id: id.to_string(),
        target: target.map(Owner::target),
    })
}

type Verb<'a> = std::result::Result<(ImportVerb, Option<Owner<'a>>), (&'static str, String)>;

fn verb<'a>(s: &Standing<'a>, p: &ImportProposal, says: &Previous) -> Verb<'a> {
    let current = |o: Owner<'a>, verb: ImportVerb| -> Verb<'a> {
        let now = o.target();
        match &p.target {
            Some(t) if *t == now => Ok((verb, Some(o))),
            Some(t) if t.key == now.key => Err((
                "target_changed",
                format!(
                    "{} is at {}, not at {}: take a new preview",
                    now.key, now.version, t.version
                ),
            )),
            _ => Err((
                "target_changed",
                format!(
                    "{} was imported from this text: take a new preview, or name it as the target",
                    now.key
                ),
            )),
        }
    };
    let wrong = |r: Resolve| {
        let why = format!("«{}» is no answer here", r.as_str());
        Err(("disputed", why))
    };
    match (s.status, s.target, p.resolve) {
        (ImportStatus::New, _, None | Some(Resolve::New)) if p.target.is_none() => Ok((ImportVerb::Create, None)),
        (ImportStatus::New, _, None | Some(Resolve::New)) => Err((
            "target_changed",
            "its target does not come from this text any more: take a new preview".into(),
        )),
        (ImportStatus::Unchanged, Some(o), None | Some(Resolve::Keep)) if !edits(o, says) => {
            Ok((ImportVerb::Unchanged, Some(o)))
        }
        (ImportStatus::Unchanged, Some(o), None | Some(Resolve::Update)) if o.active() => {
            current(o, ImportVerb::Update)
        }
        (ImportStatus::Changed, Some(o), None | Some(Resolve::Update)) => current(o, ImportVerb::Update),
        (ImportStatus::Changed, Some(o), Some(Resolve::Keep)) => current(o, ImportVerb::Keep),
        (ImportStatus::Disputed, _, answer) => {
            let options: Vec<&str> = s.options.iter().map(|r| r.as_str()).collect();
            let ask = |why: String| {
                let of = options.join(", ");
                Err((
                    "disputed",
                    format!("{why}: read both and set \"resolve\" to one of {of}"),
                ))
            };
            let Some(answer) = answer else {
                return ask(s.notes.join("; "));
            };
            if !s.options.contains(&answer) {
                return ask(format!("«{}» is no answer to: {}", answer.as_str(), s.notes.join("; ")));
            }
            if answer == Resolve::New {
                return Ok((ImportVerb::Create, None));
            }
            let Some(t) = &p.target else {
                return Err(("disputed", "name the record in \"target\": its key and version".into()));
            };
            let Some(o) = s.candidates.iter().copied().find(|o| o.key() == t.key) else {
                return Err(("disputed", format!("{} is not one of its candidates", t.key)));
            };
            if answer == Resolve::Update && !o.active() {
                return Err(("disputed", format!("{}: it cannot be updated", o.state())));
            }
            let verb = if answer == Resolve::Keep {
                ImportVerb::Keep
            } else {
                ImportVerb::Update
            };
            current(o, verb)
        }
        (_, _, Some(r)) => wrong(r),
        (_, o, None) => Err((
            "disputed",
            format!("{}: it cannot be changed", o.map(Owner::state).unwrap_or_default()),
        )),
    }
}

/// Whether a proposal says something else than its record.
fn edits(o: Owner, says: &Previous) -> bool {
    let now = o.says();
    let more = says.paths.iter().any(|p| !now.paths.contains(p));
    let title = says.kind != LESSON && now.title != says.title;
    more || title
        || (&now.kind, &now.area, &now.short, now.content.trim_end(), &now.cue)
            != (&says.kind, &says.area, &says.short, says.content.as_str(), &says.cue)
}

/// The rules between proposals: areas that must come along, one change for one record.
fn together(memory: &Memory, steps: &[Step], list: &ImportList, bad: &mut Problems) {
    let writes = |s: &&Step| !matches!(s.verb, ImportVerb::Unchanged);
    let mut targets: BTreeMap<&str, &str> = BTreeMap::new();
    for s in steps.iter().filter(writes) {
        if let Some(t) = &s.target
            && let Some(other) = targets.insert(&t.key, &s.id)
        {
            let why = format!("{other} changes {} too: choose one", t.key);
            bad.add(Some(&s.id), "conflict", why);
        }
    }
    let created: Vec<&Step> = steps.iter().filter(|s| s.verb == ImportVerb::Create).collect();
    for (n, s) in created.iter().enumerate() {
        let same = |x: &&&Step| {
            x.says.kind == s.says.kind
                && match s.says.kind.as_str() {
                    AREA => x.says.area == s.says.area,
                    LESSON => is_same(&x.says.title, &s.says.title) && is_same(&x.says.content, &s.says.content),
                    _ => is_same(&x.says.title, &s.says.title),
                }
        };
        if let Some(x) = created[..n].iter().find(same) {
            let what = if s.says.kind == AREA {
                format!("the area {}", s.says.area.as_deref().unwrap_or(""))
            } else {
                format!("the {} «{}»", s.says.kind, s.says.title)
            };
            bad.add(Some(&s.id), "conflict", format!("{} makes {what} too", x.id));
        }
    }
    for s in steps.iter().filter(|s| s.says.kind != AREA) {
        let Some(area) = s.says.area.as_deref() else { continue };
        let here = memory.areas.iter().any(|a| a.key == area)
            || created
                .iter()
                .any(|c| c.says.kind == AREA && c.says.area.as_deref() == Some(area));
        if here || !matches!(s.verb, ImportVerb::Create | ImportVerb::Update) {
            continue;
        }
        let needs = list
            .proposals
            .iter()
            .find(|p| p.source.path == s.source.path && p.source.fragment == s.source.fragment);
        let from = needs.map(|p| p.needs.join(", ")).filter(|n| !n.is_empty());
        let from = from.map(|n| format!(" ({n})")).unwrap_or_default();
        let why = format!("the area {area} is not in the memory: choose its proposal{from} too, or name another area");
        bad.add(Some(&s.id), "missing_area", why);
    }
}

// ---- writing ----

fn slug_for(store: &Store, cfg: &Config, says: &Previous) -> Result<Option<String>> {
    let template = cfg.kind(&says.kind)?.key_template();
    if template.var != Var::Slug {
        return Ok(None);
    }
    let mut name = slug(&says.title);
    // A slug has at most six words, the number is one of them.
    let base: Vec<&str> = name.split('-').take(5).collect();
    let base = base.join("-");
    let mut n = 1;
    while !base.is_empty() && store.current(&template.render(&name))?.is_some() {
        n += 1;
        name = format!("{base}-{n}");
    }
    Ok(Some(name))
}

impl Step {
    fn from(&self, content: String) -> Provenance {
        Provenance {
            path: self.source.path.clone(),
            fragment: self.source.fragment.clone(),
            source: self.source.hash.clone(),
            content,
        }
    }

    fn action(&self, now: Owner, previous: Option<Previous>) -> ImportAction {
        let t = now.target();
        ImportAction {
            id: self.id.clone(),
            action: self.verb,
            key: t.key,
            version: t.version,
            says: now.says(),
            source: self.source.clone(),
            previous,
        }
    }

    fn write_area(&self, store: &Store, tx: &Transaction) -> Result<ImportAction> {
        let key = self.says.area.clone().unwrap_or_default();
        let old = store.areas()?.into_iter().find(|a| a.key == key);
        let mut a = match &old {
            Some(a) => a.clone(),
            None => Area {
                key,
                title: String::new(),
                position: store.areas()?.len() as i64 + 1,
                parent: None,
                paths: Vec::new(),
                about: String::new(),
            },
        };
        let mut text = area_text(&a.about).to_string();
        if self.verb != ImportVerb::Keep {
            a.title = self.says.title.clone();
            text = self.says.content.clone();
            for p in &self.says.paths {
                if !a.paths.contains(p) {
                    a.paths.push(p.clone());
                }
            }
        }
        a.about = self.from(area_print(&a.title, &text)).about(&text);
        store.put_area_in(tx, &a)?;
        let before = old.as_ref().filter(|_| self.verb == ImportVerb::Update);
        Ok(self.action(Owner::Area(&a), before.map(|o| Owner::Area(o).says())))
    }

    /// The fields of the record: a lesson has its own way to write them.
    fn fields(&self, by: &By) -> New {
        let says = &self.says;
        let mut n = match &says.cue {
            Some(cue) if says.kind == LESSON => NewLesson {
                cue: cue.cue(says.area.as_deref()),
                lesson: says.content.clone(),
                evidence: format!("imported from {}#{}", self.source.path, self.source.fragment),
                ..NewLesson::default()
            }
            .record(),
            _ => New {
                kind: says.kind.clone(),
                area: says.area.clone(),
                title: says.title.clone(),
                short: says.short.clone(),
                body: says.content.clone(),
                adr: self.adr,
                ..New::default()
            },
        };
        n.author = by.author.clone();
        n.human = by.human;
        n.at = by.at.clone();
        n
    }

    fn write_record(&self, store: &Store, tx: &Transaction, cfg: &Config, by: &By) -> Result<ImportAction> {
        let link = LinkExpr::exactly(&self.source.path);
        let Some(target) = &self.target else {
            let mut n = self.fields(by);
            n.slug = slug_for(store, cfg, &self.says)?;
            n.refs = vec![link];
            let print = record_print(&Record {
                key: String::new(),
                kind: n.kind.clone(),
                number: None,
                area: n.area.clone(),
                state: State::Active,
                version: String::new(),
                seq: 1,
                base: None,
                author: String::new(),
                human: false,
                adr: n.adr,
                title: n.title.clone(),
                short: n.short.clone(),
                replaces: Vec::new(),
                replaced_by: None,
                why: Vec::new(),
                refs: Vec::new(),
                at: String::new(),
                body: n.body.clone(),
                extra: n.extra.clone(),
            });
            n.extra.extend(self.from(print).fields());
            let r = store.add_in(tx, cfg, n)?.record;
            return Ok(self.action(Owner::Record(&r), None));
        };
        let old = store.record(&target.key)?;
        let mut r = old.clone();
        r.extra.retain(|k, _| !is_provenance(k));
        if self.verb == ImportVerb::Update {
            let n = self.fields(by);
            if r.kind == LESSON {
                r.extra.retain(|k, _| !k.starts_with("cue_"));
            }
            r.extra.extend(n.extra);
            (r.title, r.short, r.body, r.area) = (n.title, n.short, n.body, n.area);
            r.adr |= n.adr;
        }
        let was = Provenance::of_record(&old).map(|p| p.path);
        let names = |e: &String, path: &str| LinkExpr::parse(e).is_ok_and(|e| e.names(path));
        if let Some(was) = was.filter(|w| *w != self.source.path) {
            r.refs.retain(|e| !names(e, &was));
        }
        if !r.refs.iter().any(|e| names(e, &self.source.path)) {
            r.refs.push(link);
        }
        let print = record_print(&r);
        r.extra.extend(self.from(print).fields());
        let edit = Edit {
            title: Some(r.title),
            short: Some(r.short),
            body: Some(r.body),
            area: (r.area != old.area).then(|| r.area.unwrap_or_default()),
            why: None,
            refs: Some(r.refs),
            adr: Some(r.adr),
            extra: Some(r.extra),
            author: by.author.clone(),
            human: by.human,
            at: by.at.clone(),
        };
        let r = store.edit_in(tx, cfg, &old.key, &target.version, edit)?.record;
        let before = (self.verb == ImportVerb::Update).then(|| Owner::Record(&old).says());
        Ok(self.action(Owner::Record(&r), before))
    }
}

/// Writes the steps into an open transaction: areas first, the records may need them.
fn write(
    store: &Store,
    tx: &Transaction,
    cfg: &Config,
    memory: &Memory,
    steps: &[Step],
    by: &By,
) -> std::result::Result<Vec<ImportAction>, (String, Error)> {
    let mut out: Vec<Option<ImportAction>> = vec![None; steps.len()];
    for areas in [true, false] {
        for (n, s) in steps.iter().enumerate().filter(|(_, s)| (s.says.kind == AREA) == areas) {
            let done = if s.verb == ImportVerb::Unchanged {
                let key = s.target.as_ref().map(|t| t.key.as_str()).unwrap_or("");
                let all = super::owners(memory);
                let o = all.into_iter().find(|o| o.key() == key);
                o.map(|o| s.action(o, None)).ok_or_else(|| Error::NotFound(key.into()))
            } else if areas {
                s.write_area(store, tx)
            } else {
                s.write_record(store, tx, cfg, by)
            };
            out[n] = Some(done.map_err(|e| (s.id.clone(), e))?);
        }
    }
    Ok(out.into_iter().flatten().collect())
}

/// Problems a memory has now and did not have before.
fn new_problems(cfg: &Config, before: &Memory, after: &Memory) -> Vec<String> {
    let old = validate(cfg, &before.areas, &before.records);
    let now = validate(cfg, &after.areas, &after.records);
    now.into_iter()
        .filter(|p| !old.contains(p))
        .map(|p| p.message)
        .collect()
}

/// The files of the written records and areas, each read back to be sure that the next sync
/// takes it.
fn files_of(store: &Store, cfg: &Config, actions: &[ImportAction]) -> Result<Vec<File>> {
    let keys: Vec<String> = actions
        .iter()
        .filter(|a| a.action != ImportVerb::Unchanged)
        .map(|a| a.key.clone())
        .collect();
    let files = store.export_keys(cfg, &keys)?;
    let texts: BTreeMap<String, String> = files.iter().map(|f| (f.path.clone(), f.text.clone())).collect();
    let back = load_files(cfg, &texts)?;
    let same = |k: &String| match k.strip_prefix("area:") {
        Some(a) => Ok::<_, Error>(back.areas.iter().find(|x| x.key == a) == Some(&store.area(a)?)),
        None => Ok(back.records.iter().find(|x| x.key == *k) == Some(&store.record(k)?)),
    };
    for k in &keys {
        let exported = k.starts_with("area:") || store.is_exported(cfg, &store.record(k)?)?;
        if exported && !same(k)? {
            return Err(Error::Rule(format!("the text of {k} does not survive the export")));
        }
    }
    Ok(files)
}

/// The configuration a list needs: the first lesson brings its kind.
fn config_for(text: &str, steps: &[Step]) -> Result<(Option<String>, Config)> {
    let cfg = Config::parse(text)?;
    let lesson = steps
        .iter()
        .any(|s| s.says.kind == LESSON && s.verb == ImportVerb::Create);
    if !lesson || cfg.kinds.contains_key(LESSON) {
        return Ok((None, cfg));
    }
    let (text, cfg) = with_kind(text, LESSON, &cm_kinds()[LESSON])?;
    Ok((Some(text), cfg))
}

fn problem(id: Option<&str>, e: &Error) -> ImportProblem {
    let rule = if matches!(e, Error::Stale { .. }) {
        "target_changed"
    } else {
        "rule"
    };
    ImportProblem {
        id: id.map(String::from),
        rule: rule.into(),
        message: e.to_string(),
    }
}

/// Validates a list and says what it would do, on a copy of the memory. Nothing is opened
/// and nothing is written. `config` is the text of lorebook.toml.
pub fn check_import(
    config: &str,
    memory: &Memory,
    sources: &Sources,
    list: &ImportList,
    by: &By,
) -> Result<ImportOutcome> {
    Ok(checked(config, memory, sources, list, by)?.0)
}

fn checked(
    config: &str,
    memory: &Memory,
    sources: &Sources,
    list: &ImportList,
    by: &By,
) -> Result<(ImportOutcome, Vec<Step>)> {
    let cfg = Config::parse(config)?;
    let (steps, problems) = plan(&cfg, memory, sources, list);
    let mut out = ImportOutcome {
        problems,
        ..ImportOutcome::default()
    };
    if !out.problems.is_empty() {
        return Ok((out, steps));
    }
    let (text, cfg) = match config_for(config, &steps) {
        Ok(c) => c,
        Err(e) => {
            out.problems.push(problem(None, &e));
            return Ok((out, steps));
        }
    };
    let store = Store::in_memory(&cfg)?;
    let tx = store.write()?;
    // A memory that is not sound already takes no import.
    if let Err(e) = store.load_in(&tx, &cfg, &memory.areas, &memory.records) {
        out.problems.push(problem(None, &e));
        return Ok((out, steps));
    }
    match write(&store, &tx, &cfg, memory, &steps, by) {
        Ok(actions) => {
            let broken = new_problems(&cfg, memory, &Memory::of(&store)?);
            let broken = broken.into_iter().map(|m| problem(None, &Error::Rule(m)));
            out.problems.extend(broken);
            if let Err(e) = files_of(&store, &cfg, &actions) {
                out.problems.push(problem(None, &e));
            }
            out.actions = actions;
        }
        Err((id, e)) => out.problems.push(problem(Some(&id), &e)),
    }
    if !out.problems.is_empty() {
        out.actions.clear();
    } else if text.is_some() {
        out.kinds_added.push(LESSON.into());
    }
    drop(tx);
    Ok((out, steps))
}

/// Files that change together. Each new text is written next to its file first; then they
/// take their places, and when one cannot, every file is as it was.
struct Swap {
    files: Vec<Swapped>,
    folders: Vec<PathBuf>,
}

struct Swapped {
    path: PathBuf,
    new: PathBuf,
    old: Option<Vec<u8>>,
    done: bool,
}

impl Swap {
    fn stage(files: &[(PathBuf, String)]) -> Result<Swap> {
        let mut s = Swap {
            files: Vec::new(),
            folders: Vec::new(),
        };
        match s.write_new(files) {
            Ok(()) => Ok(s),
            Err(e) => {
                s.undo();
                Err(e)
            }
        }
    }

    fn write_new(&mut self, files: &[(PathBuf, String)]) -> Result<()> {
        for (path, text) in files {
            let old = match std::fs::read(path) {
                Ok(b) => Some(b),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
                Err(e) => return Err(named(path, e)),
            };
            if old.as_deref() == Some(text.as_bytes()) {
                continue;
            }
            let dir = path.parent().unwrap_or(Path::new(""));
            self.folders.extend(make_dirs(dir).map_err(|e| named(dir, e))?);
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            let new = dir.join(format!(".{name}.new-{}", std::process::id()));
            self.files.push(Swapped {
                path: path.clone(),
                new: new.clone(),
                old,
                done: false,
            });
            std::fs::write(&new, text).map_err(|e| named(path, e))?;
            if let Ok(m) = std::fs::metadata(path) {
                std::fs::set_permissions(&new, m.permissions()).map_err(|e| named(path, e))?;
            }
        }
        Ok(())
    }

    fn put(&mut self) -> Result<()> {
        for f in &mut self.files {
            std::fs::rename(&f.new, &f.path).map_err(|e| named(&f.path, e))?;
            f.done = true;
        }
        Ok(())
    }

    /// Puts everything back. A file that cannot be put back is named.
    fn undo(&mut self) -> Vec<String> {
        let mut lost = Vec::new();
        for f in self.files.iter_mut().rev() {
            let back = match (&f.old, f.done) {
                (_, false) => std::fs::remove_file(&f.new).or_else(absent),
                (Some(old), true) => std::fs::write(&f.new, old).and_then(|()| std::fs::rename(&f.new, &f.path)),
                (None, true) => std::fs::remove_file(&f.path),
            };
            if let Err(e) = back {
                lost.push(format!("{}: {e}", f.path.display()));
            }
        }
        for d in self.folders.iter().rev() {
            // Only an empty folder goes; another program may have put something there.
            std::fs::remove_dir(d).ok();
        }
        lost
    }
}

fn absent(e: std::io::Error) -> std::io::Result<()> {
    if e.kind() == std::io::ErrorKind::NotFound {
        Ok(())
    } else {
        Err(e)
    }
}

fn named(path: &Path, e: std::io::Error) -> Error {
    Error::File {
        path: path.display().to_string(),
        msg: e.to_string(),
    }
}

/// Makes a folder and those above it; returns the ones that were not there.
fn make_dirs(dir: &Path) -> std::io::Result<Vec<PathBuf>> {
    let mut new: Vec<PathBuf> = dir
        .ancestors()
        .take_while(|d| !d.as_os_str().is_empty() && !d.exists())
        .map(Path::to_path_buf)
        .collect();
    new.reverse();
    std::fs::create_dir_all(dir)?;
    Ok(new)
}

/// Validates a list and writes it. With a problem, or when a write fails, the memory, its
/// export and lorebook.toml are as they were; a store that did not exist is not left behind.
/// A list that changes nothing writes nothing.
pub fn apply_import(place: &ImportPlace, sources: &Sources, list: &ImportList, by: &By) -> Result<ImportOutcome> {
    let config = std::fs::read_to_string(&place.config)?;
    let cfg = Config::parse(&config)?;
    let memory = Memory::read(&cfg, &place.export, Some(&place.store))?;
    let (out, steps) = checked(&config, &memory, sources, list, by)?;
    let idle = out.actions.iter().all(|a| a.action == ImportVerb::Unchanged);
    if !out.problems.is_empty() || idle {
        return Ok(out);
    }
    let there = place.store.exists();
    let folders = match place.store.parent() {
        Some(dir) if !there => make_dirs(dir).map_err(|e| named(dir, e))?,
        _ => Vec::new(),
    };
    let done = written(place, &config, &memory, sources, list, &steps, by);
    let failed = done.as_ref().map_or(true, |o| !o.problems.is_empty());
    if failed && !there {
        forget_store(&place.store, &folders);
    }
    done
}

/// Removes a store this import made, unless another program uses it by now.
fn forget_store(path: &Path, folders: &[PathBuf]) {
    let alone = rusqlite::Connection::open(path).and_then(|c| {
        c.busy_timeout(std::time::Duration::ZERO)?;
        // Leaving the write-ahead log needs the store for itself alone.
        c.pragma_update_and_check(None, "journal_mode", "DELETE", |r| r.get::<_, String>(0))
    });
    if alone.is_ok_and(|mode| mode == "delete") && std::fs::remove_file(path).is_ok() {
        std::fs::remove_file(path.with_extension("lock")).ok();
        for d in folders.iter().rev() {
            std::fs::remove_dir(d).ok();
        }
    }
}

fn written(
    place: &ImportPlace,
    config: &str,
    seen: &Memory,
    sources: &Sources,
    list: &ImportList,
    steps: &[Step],
    by: &By,
) -> Result<ImportOutcome> {
    let refused = |problems: Vec<ImportProblem>| {
        Ok(ImportOutcome {
            problems,
            ..ImportOutcome::default()
        })
    };
    let old = Config::parse(config)?;
    let (new_config, cfg) = config_for(config, steps)?;
    let store = Store::open(&place.store, &old)?;
    let _held = store.lock()?;
    let tx = store.write()?;
    // Everything was checked on a copy; under the lock it must still be so.
    store.sync_with(&old, &place.export, Some(&tx))?;
    let memory = Memory::of(&store)?.sorted();
    let again;
    let mut steps = steps;
    if memory != seen.clone().sorted() {
        let (now, problems) = plan(&old, &memory, sources, list);
        if !problems.is_empty() {
            return refused(problems);
        }
        again = now;
        steps = &again;
    }
    let mut changed: Vec<ImportProblem> = Vec::new();
    for s in steps {
        let doc = sources.documents.iter().find(|d| d.path == s.source.path);
        let now = std::fs::read_to_string(place.project.join(&s.source.path)).ok();
        if now.map(|t| super::text::normal(&t)).as_deref() != doc.map(|d| d.text()) {
            changed.push(ImportProblem {
                id: Some(s.id.clone()),
                rule: "source_changed".into(),
                message: format!("{} changed just now: take a new preview", s.source.path),
            });
        }
    }
    if std::fs::read_to_string(&place.config)? != config {
        changed.push(ImportProblem {
            id: None,
            rule: "target_changed".into(),
            message: "lorebook.toml changed just now: try again".into(),
        });
    }
    if !changed.is_empty() {
        return refused(changed);
    }
    let actions = match write(&store, &tx, &cfg, &memory, steps, by) {
        Ok(a) => a,
        Err((id, e)) => return refused(vec![problem(Some(&id), &e)]),
    };
    let broken = new_problems(&cfg, &memory, &Memory::of(&store)?);
    if !broken.is_empty() {
        return refused(broken.into_iter().map(|m| problem(None, &Error::Rule(m))).collect());
    }
    let files = files_of(&store, &cfg, &actions)?;
    let mut all: Vec<(PathBuf, String)> = Vec::new();
    all.extend(new_config.clone().map(|t| (place.config.clone(), t)));
    all.extend(files.iter().map(|f| (place.export.join(&f.path), f.text.clone())));
    let mut swap = Swap::stage(&all)?;
    let finish = |swap: &mut Swap| -> Result<()> {
        swap.put()?;
        let mut states: BTreeMap<String, FileState> = BTreeMap::new();
        for f in &files {
            let (size, mtime) = stat(&place.export.join(&f.path))?;
            let hash = hash(&f.text);
            states.insert(f.path.clone(), FileState { hash, size, mtime });
        }
        Store::remember_in(&tx, &states, false)?;
        tx.commit()?;
        Ok(())
    };
    if let Err(e) = finish(&mut swap) {
        let lost = swap.undo();
        if lost.is_empty() {
            return Err(e);
        }
        return Err(Error::Rule(format!(
            "{e}; and these files could not be put back: {}",
            lost.join("; ")
        )));
    }
    Ok(ImportOutcome {
        problems: Vec::new(),
        actions,
        kinds_added: new_config.map(|_| LESSON.to_string()).into_iter().collect(),
        written: files.into_iter().map(|f| f.path).collect(),
    })
}
