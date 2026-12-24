//! Reading a memory as a whole: this one and the memories it includes, with every record
//! named by its memory and its key. `lb show`, `lb search`, `lb list` and `lb view` read
//! through here, so they answer the same. Nothing here writes: open and sync the stores
//! before you give them to a [`Reader`].

use std::collections::BTreeSet;
use std::path::PathBuf;

use serde::Serialize;

use crate::chunk::Chunk;
use crate::config::Config;
use crate::conflict::{CONFLICT, Conflict, ConflictView};
use crate::defrag::cited_numbers;
use crate::export::record_path;
use crate::git::Git;
use crate::history::{Step, history};
use crate::model::{Area, Record, State};
use crate::search::{Hit, Query, search_many};
use crate::store::{Backlink, Filter, Store};
use crate::{Error, Result};

/// One memory a [`Reader`] reads.
pub struct Volume {
    /// `None` is this memory; an included one has the name of its `[[include]]`.
    pub name: Option<String>,
    pub store: Store,
    pub cfg: Config,
    /// The folder of its lorebook.toml. The git around it has the history of its records.
    pub dir: PathBuf,
}

/// This memory and the ones it includes.
pub struct Reader {
    volumes: Vec<Volume>,
}

/// Which memories to read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Memories {
    #[default]
    Every,
    /// Only the memory without a name.
    This,
    /// Only the included memory of this name.
    Named(String),
}

/// Which states of a record to read.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum States {
    #[default]
    Active,
    /// Replaced and retired records.
    Replaced,
    Every,
}

/// What to list or to search in.
#[derive(Debug, Clone, Default)]
pub struct Selection {
    pub memories: Memories,
    pub kind: Option<String>,
    /// Only these areas, when not empty: areas of the memory in `memories`, or of this memory
    /// with [`Memories::Every`].
    pub areas: Vec<String>,
    pub states: States,
}

/// An area with its memory.
#[derive(Debug, Clone, Serialize)]
pub struct AreaEntry {
    pub memory: Option<String>,
    pub area: Area,
    /// Its active records.
    pub records: usize,
    /// The key of its active spec.
    pub spec: Option<String>,
}

/// A record of a list.
#[derive(Debug, Clone, Serialize)]
pub struct Listed {
    pub memory: Option<String>,
    pub record: Record,
}

/// A chunk found by a search.
#[derive(Debug, Clone, Serialize)]
pub struct Found {
    pub memory: Option<String>,
    /// The key inside its memory; `hit.key` has the name of an included memory before it.
    pub id: String,
    pub hit: Hit,
}

/// One record as `lb show` gives it. Keys of an included memory are `name:KEY` in `record.key`
/// and in the conflicts; the links of the record are as its memory wrote them.
#[derive(Debug, Clone, Serialize)]
pub struct Shown {
    pub record: Record,
    pub chunks: Vec<Chunk>,
    pub backlinks: Vec<Backlink>,
    pub conflicts: Vec<ConflictView>,
    /// For the record of a conflict: the conflict.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub conflict: Option<Conflict>,
}

/// The other end of a link. `title` and `state` are `None` when its memory does not have it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Related {
    /// The kind of the link: `why`, `replaces`, or `text` for a key the text names.
    pub link: String,
    pub id: String,
    pub title: Option<String>,
    pub state: Option<State>,
}

/// One record of a replacement chain.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ChainLink {
    pub id: String,
    pub title: Option<String>,
    pub state: Option<State>,
    pub at: Option<String>,
}

/// One record with the ends of its links looked up in its own memory.
#[derive(Debug, Clone, Serialize)]
pub struct Page {
    pub memory: Option<String>,
    /// The key inside its memory.
    pub id: String,
    #[serde(flatten)]
    pub shown: Shown,
    /// The records that are the reason for this one.
    pub why: Vec<Related>,
    /// The records that link to this one.
    pub linked_from: Vec<Related>,
    /// Other records of this memory that the text names, by key (`d-0004`) or by number
    /// ("decisions 3 and 4"), in the order of the text.
    pub named: Vec<Related>,
    /// Every record this one replaced, itself and what replaced it, oldest first; empty when
    /// it neither replaced a record nor was replaced.
    pub chain: Vec<ChainLink>,
    /// Whether records of its kind go into the export; `false` stays on this computer.
    pub exported: bool,
}

/// What git says about a record.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Past {
    /// Newest first. `current` is whether the newest commit has the version shown now.
    Committed { steps: Vec<Step>, current: bool },
    /// Git has no commit with this record yet.
    Uncommitted,
    /// The kind of the record is never exported, so git never sees it.
    Local,
    /// Git cannot be asked; the memory itself is readable.
    Unavailable { reason: String },
}

/// A record whose history can be read without the store: git may take its time.
#[derive(Debug, Clone)]
pub struct Trail {
    dir: PathBuf,
    root: String,
    path: String,
    version: String,
    exported: bool,
}

/// `name:KEY` as the name of the memory and the key inside it.
pub fn split_key(key: &str) -> (Option<&str>, &str) {
    match key.split_once(':') {
        Some((name, id)) => (Some(name), id),
        None => (None, key),
    }
}

fn full_key(name: Option<&str>, id: &str) -> String {
    match name {
        Some(n) => format!("{n}:{id}"),
        None => id.to_string(),
    }
}

impl States {
    fn all(self) -> bool {
        self != States::Active
    }

    pub fn has(self, s: State) -> bool {
        match self {
            States::Active => s == State::Active,
            States::Replaced => s == State::Replaced,
            States::Every => true,
        }
    }
}

impl Reader {
    /// `this` first, then the memories it includes, in the order of lorebook.toml.
    pub fn new(this: Volume, includes: Vec<Volume>) -> Reader {
        let mut volumes = vec![this];
        volumes.extend(includes);
        Reader { volumes }
    }

    pub fn volumes(&self) -> &[Volume] {
        &self.volumes
    }

    fn volume(&self, name: Option<&str>) -> Result<&Volume> {
        self.volumes
            .iter()
            .find(|v| v.name.as_deref() == name)
            .ok_or_else(|| Error::NotFound(full_key(name, "")))
    }

    fn of(&self, m: &Memories) -> Result<Vec<&Volume>> {
        Ok(match m {
            Memories::Every => self.volumes.iter().collect(),
            Memories::This => vec![self.volume(None)?],
            Memories::Named(n) => vec![self.volume(Some(n))?],
        })
    }

    /// The areas of every memory, each memory in its own order.
    pub fn areas(&self) -> Result<Vec<AreaEntry>> {
        let mut out = Vec::new();
        for v in &self.volumes {
            let active = v.store.records(&Filter::default())?;
            for area in v.store.areas()? {
                let mut of = active.iter().filter(|r| r.area.as_deref() == Some(&area.key));
                out.push(AreaEntry {
                    memory: v.name.clone(),
                    records: of.clone().count(),
                    spec: of.find(|r| r.kind == "spec").map(|r| r.key.clone()),
                    area,
                });
            }
        }
        Ok(out)
    }

    /// The records of a selection, memory by memory, in the order of [`Store::records`].
    /// Conflicts have their own list: they are here only when asked for by kind.
    pub fn list(&self, s: &Selection) -> Result<Vec<Listed>> {
        let volumes = match &s.memories {
            Memories::Every if !s.areas.is_empty() => vec![self.volume(None)?],
            m => self.of(m)?,
        };
        let here = |r: &Record| s.areas.is_empty() || r.area.as_ref().is_some_and(|a| s.areas.contains(a));
        let mut out = Vec::new();
        for v in volumes {
            let links = s.kind.as_deref() == Some(CONFLICT) || v.cfg.conflict_kind().is_err();
            let records = v.store.records(&Filter {
                kind: s.kind.clone(),
                area: None,
                all: s.states.all(),
            })?;
            out.extend(
                records
                    .into_iter()
                    .filter(|r| (links || r.kind != CONFLICT) && s.states.has(r.state) && here(r))
                    .map(|record| Listed {
                        memory: v.name.clone(),
                        record,
                    }),
            );
        }
        Ok(out)
    }

    /// Searches the selected memories as one ([`search_many`]). `limit` 0 means 8.
    pub fn search(&self, text: &str, s: &Selection, limit: usize) -> Result<Vec<Found>> {
        let limit = if limit == 0 { 8 } else { limit };
        let volumes = self.of(&s.memories)?;
        // An area names areas of a memory without a name: a memory asked alone goes in so.
        let alone = match &s.memories {
            Memories::Named(n) => Some(n.as_str()),
            _ => None,
        };
        let stores: Vec<(Option<&str>, &Store)> = volumes
            .iter()
            .map(|v| (v.name.as_deref().filter(|_| alone.is_none()), &v.store))
            .collect();
        let q = Query {
            text: text.to_string(),
            kind: s.kind.clone(),
            areas: s.areas.clone(),
            all: s.states.all(),
            // Replaced records come after every active one, so all of those have to fit.
            limit: if s.states == States::Replaced {
                usize::MAX
            } else {
                limit
            },
            ..Query::default()
        };
        let hits = search_many(&stores, &q)?;
        Ok(hits
            .into_iter()
            .filter(|(_, h)| s.states.has(h.state))
            .take(limit)
            .map(|(name, mut hit)| {
                let memory = name.or(alone);
                let id = match name {
                    Some(n) => hit.key[n.len() + 1..].to_string(),
                    None => hit.key.clone(),
                };
                hit.key = full_key(memory, &id);
                Found {
                    memory: memory.map(String::from),
                    id,
                    hit,
                }
            })
            .collect())
    }

    /// One record of a memory with its chunks, backlinks and conflicts.
    pub fn show(&self, memory: Option<&str>, id: &str) -> Result<Shown> {
        let store = &self.volume(memory)?.store;
        let key = full_key(memory, id);
        let mut record = store.record(id)?;
        record.key = key.clone();
        let named = |c: Conflict| match memory {
            Some(name) => c.prefixed(name),
            None => c,
        };
        let conflict = match record.kind.as_str() {
            CONFLICT => store.conflict(id).ok().map(named),
            _ => None,
        };
        Ok(Shown {
            chunks: store.chunks(id)?,
            backlinks: store.backlinks(id)?,
            conflicts: store
                .conflicts_of(id)?
                .into_iter()
                .filter_map(|c| named(c).seen_from(&key))
                .collect(),
            conflict,
            record,
        })
    }

    /// One record with its links followed one step, and its whole replacement chain.
    pub fn page(&self, memory: Option<&str>, id: &str) -> Result<Page> {
        let v = self.volume(memory)?;
        let shown = self.show(memory, id)?;
        let related = |link: &str, id: &str| -> Result<Related> {
            let r = found(&v.store, id)?;
            Ok(Related {
                link: link.to_string(),
                id: id.to_string(),
                title: r.as_ref().map(|r| r.title.clone()),
                state: r.map(|r| r.state),
            })
        };
        Ok(Page {
            memory: memory.map(String::from),
            id: id.to_string(),
            why: shown
                .record
                .why
                .iter()
                .map(|k| related("why", k))
                .collect::<Result<_>>()?,
            linked_from: shown
                .backlinks
                .iter()
                .map(|b| related(&b.kind, &b.from))
                .collect::<Result<_>>()?,
            named: named(v, &shown.record, id)?
                .iter()
                .map(|k| related("text", k))
                .collect::<Result<_>>()?,
            chain: chain(&v.store, &shown.record, id)?,
            exported: v.cfg.kind(&shown.record.kind).map_or(true, |k| k.export),
            shown,
        })
    }

    /// Where the history of a record is; [`Trail::read`] asks git for it.
    pub fn trail(&self, memory: Option<&str>, id: &str) -> Result<Trail> {
        let v = self.volume(memory)?;
        let r = v.store.record(id)?;
        Ok(Trail {
            dir: v.dir.clone(),
            root: v.cfg.root.trim_end_matches('/').to_string(),
            path: record_path(&v.cfg, &r)?,
            exported: v.cfg.kind(&r.kind)?.export,
            version: r.version,
        })
    }
}

impl Trail {
    /// The commits that changed the record in the git repository of its own memory, newest
    /// first, at most `limit` of them (0 is all). Trouble with git is an answer, no error.
    pub fn read(&self, limit: usize) -> Past {
        if !self.exported {
            return Past::Local;
        }
        let unavailable = |reason: String| Past::Unavailable { reason };
        if self.root.starts_with('/') || self.root.starts_with("..") {
            return unavailable(format!("the export {} is outside the project folder", self.root));
        }
        let git = Git { dir: self.dir.clone() };
        match git.run(&["rev-parse", "--is-inside-work-tree"]) {
            Ok(s) if s.trim() == "true" => {}
            Err(Error::Io(_)) => return unavailable("the git command does not run on this computer".into()),
            _ => return unavailable("the project folder is not in a git checkout".into()),
        }
        if !git.has("HEAD") {
            return Past::Uncommitted;
        }
        match history(&git, &format!("{}/{}", self.root, self.path), limit) {
            Ok(steps) if steps.is_empty() => Past::Uncommitted,
            Ok(steps) => Past::Committed {
                current: steps[0].version.as_deref() == Some(&self.version),
                steps,
            },
            Err(e) => unavailable(e.to_string()),
        }
    }
}

/// A record, or `None` when the memory does not have it.
fn found(store: &Store, id: &str) -> Result<Option<Record>> {
    match store.record(id) {
        Ok(r) => Ok(Some(r)),
        Err(Error::NotFound(_)) => Ok(None),
        Err(e) => Err(e),
    }
}

/// The keys a text names that its memory has, without the record itself.
fn named(v: &Volume, r: &Record, id: &str) -> Result<Vec<String>> {
    let kinds: Vec<_> = v.cfg.kinds.values().map(|k| k.key_template()).collect();
    let decision = v.cfg.kind("decision").ok().filter(|k| k.numbered());
    let mut out: Vec<String> = Vec::new();
    for line in r.short.lines().chain(r.body.lines()) {
        let words = line
            .split(|c: char| !c.is_alphanumeric() && c != '-' && c != '_')
            .map(|w| w.trim_matches('-'))
            .filter(|w| kinds.iter().any(|k| k.value_of(w).is_some()))
            .map(String::from);
        let numbers = cited_numbers(line, "decision").into_iter();
        let numbers = numbers.filter_map(|n| Some(decision?.key_template().render(&n.to_string())));
        for k in words.chain(numbers) {
            if k != id && !out.contains(&k) && found(&v.store, &k)?.is_some() {
                out.push(k);
            }
        }
    }
    Ok(out)
}

fn chain(store: &Store, r: &Record, id: &str) -> Result<Vec<ChainLink>> {
    let mut seen = BTreeSet::from([id.to_string()]);
    let mut older = Vec::new();
    let mut next: Vec<String> = r.replaces.clone();
    while let Some(id) = next.pop() {
        if !seen.insert(id.clone()) {
            continue;
        }
        let r = found(store, &id)?;
        next.extend(r.iter().flat_map(|r| r.replaces.clone()));
        older.push(chain_link(id, r));
    }
    older.reverse();
    older.push(chain_link(id.to_string(), Some(r.clone())));
    let mut after = r.replaced_by.clone();
    while let Some(id) = after.take().filter(|id| seen.insert(id.clone())) {
        let r = found(store, &id)?;
        after = r.as_ref().and_then(|r| r.replaced_by.clone());
        older.push(chain_link(id, r));
    }
    Ok(if older.len() > 1 { older } else { Vec::new() })
}

fn chain_link(id: String, r: Option<Record>) -> ChainLink {
    ChainLink {
        id,
        title: r.as_ref().map(|r| r.title.clone()),
        state: r.as_ref().map(|r| r.state),
        at: r.map(|r| r.at),
    }
}
