//! The export (decisions 14, 18, 21): one text file per area and per record under the export
//! root. lb writes it; sync loads it back when git changed it; check refuses what lb did not write.

use std::collections::BTreeMap;
use std::path::Path;

use rusqlite::Transaction;
use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::config::Config;
use crate::conflict::conflicts_in;
use crate::git::Checkout;
use crate::head::{read_area, read_record, write_area, write_record};
use crate::history::{LinkState, World};
use crate::model::{Area, LinkExpr, Record};
use crate::store::{FileState, Filter, Store};
use crate::validate::validate;
use crate::{Error, Result};

/// One file of the export: its path under the export root ('/' separators) and its text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct File {
    pub path: String,
    pub text: String,
}

/// The hash of a file's text.
pub fn hash(text: &str) -> String {
    hex::encode(&Sha256::digest(text.as_bytes())[..12])
}

/// Whether records of a kind go into the export.
pub fn exported(cfg: &Config, kind: &str) -> bool {
    cfg.kinds.get(kind).is_none_or(|d| d.export)
}

pub fn area_path(key: &str) -> String {
    format!("areas/{key}.md")
}

pub fn record_path(cfg: &Config, r: &Record) -> Result<String> {
    let def = cfg.kind(&r.kind)?;
    Ok(format!("{}/{}", def.folder, def.file_name(&r.key)))
}

/// The text files under the export root: path → text. A missing root is empty.
pub fn read_files(root: &Path) -> Result<BTreeMap<String, String>> {
    let mut out = BTreeMap::new();
    if !root.exists() {
        return Ok(out);
    }
    for dir in std::fs::read_dir(root)? {
        let dir = dir?;
        if !dir.file_type()?.is_dir() {
            continue;
        }
        let folder = dir.file_name().to_string_lossy().to_string();
        for f in std::fs::read_dir(dir.path())? {
            let f = f?;
            let name = f.file_name().to_string_lossy().to_string();
            if f.file_type()?.is_file() && name.ends_with(".md") {
                out.insert(format!("{folder}/{name}"), std::fs::read_to_string(f.path())?);
            }
        }
    }
    Ok(out)
}

/// How serious a finding is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    /// The memory is broken: `lb check` exits 4.
    Error,
    /// The memory is sound, but somebody should look (an open conflict).
    Warning,
}

/// One finding of `lb check`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Finding {
    pub path: Option<String>,
    pub key: Option<String>,
    pub rule: String,
    pub message: String,
    pub severity: Severity,
}

/// A memory read from its export files.
#[derive(Debug, Default)]
pub struct Loaded {
    pub areas: Vec<Area>,
    pub records: Vec<Record>,
    /// Where each key came from.
    pub paths: BTreeMap<String, String>,
    /// Files that cannot be read or are in the wrong place.
    pub bad: Vec<Finding>,
}

/// Reads a memory from export files.
pub fn parse(cfg: &Config, files: &BTreeMap<String, String>) -> Loaded {
    let mut l = Loaded::default();
    let bad = |path: &str, rule: &str, message: String| Finding {
        path: Some(path.into()),
        key: None,
        rule: rule.into(),
        message,
        severity: Severity::Error,
    };
    for (path, text) in files {
        let folder = path.split('/').next().unwrap_or("");
        if folder == "areas" {
            match read_area(path, text) {
                Ok(a) => {
                    if path != &area_path(&a.key) {
                        let f = bad(
                            path,
                            "wrong_place",
                            format!("the area {} belongs in {}", a.key, area_path(&a.key)),
                        );
                        l.bad.push(f);
                    }
                    l.paths.insert(format!("area:{}", a.key), path.clone());
                    l.areas.push(a);
                }
                Err(e) => {
                    let f = bad(path, "unreadable", e.to_string());
                    l.bad.push(f);
                }
            }
            continue;
        }
        let Some(kind) = cfg.kind_of_folder(folder) else {
            let f = bad(
                path,
                "unknown_folder",
                format!("{folder}/ is not the folder of any kind"),
            );
            l.bad.push(f);
            continue;
        };
        match read_record(path, text) {
            Ok(mut r) => {
                // cm's lessons carry their number only in the key.
                if r.number.is_none()
                    && let Ok(def) = cfg.kind(kind)
                    && def.numbered()
                {
                    r.number = def.key_template().value_of(&r.key).and_then(|v| v.parse().ok());
                }
                if r.kind != kind {
                    let f = bad(path, "wrong_place", format!("{} is a {}, not a {kind}", r.key, r.kind));
                    l.bad.push(f);
                } else if record_path(cfg, &r).ok().as_deref() != Some(path.as_str()) {
                    let f = bad(
                        path,
                        "wrong_place",
                        format!("{} belongs in {}", r.key, record_path(cfg, &r).unwrap_or_default()),
                    );
                    l.bad.push(f);
                }
                l.paths.insert(r.key.clone(), path.clone());
                l.records.push(r);
            }
            Err(e) => {
                let f = bad(path, "unreadable", e.to_string());
                l.bad.push(f);
            }
        }
    }
    l
}

impl Store {
    /// Every file of the export as the store would write it.
    pub fn export(&self, cfg: &Config) -> Result<Vec<File>> {
        let mut out = Vec::new();
        for a in self.areas()? {
            out.push(File {
                path: area_path(&a.key),
                text: write_area(&a),
            });
        }
        for r in self.records(&Filter {
            all: true,
            ..Filter::default()
        })? {
            if !self.is_exported(cfg, &r)? {
                continue;
            }
            out.push(File {
                path: record_path(cfg, &r)?,
                text: write_record(&r),
            });
        }
        Ok(out)
    }

    /// The export files of some records and areas (`area:KEY` for an area).
    pub fn export_keys(&self, cfg: &Config, keys: &[String]) -> Result<Vec<File>> {
        let mut out = Vec::new();
        for k in keys {
            if let Some(a) = k.strip_prefix("area:") {
                let a = self.area(a)?;
                out.push(File {
                    path: area_path(&a.key),
                    text: write_area(&a),
                });
            } else {
                let r = self.record(k)?;
                if !self.is_exported(cfg, &r)? {
                    continue;
                }
                out.push(File {
                    path: record_path(cfg, &r)?,
                    text: write_record(&r),
                });
            }
        }
        Ok(out)
    }

    /// Writes export files that differ from the disk and remembers them; returns the written paths.
    pub fn write_export(&mut self, root: &Path, files: &[File]) -> Result<Vec<String>> {
        let mut written = Vec::new();
        let mut states = BTreeMap::new();
        for f in files {
            let path = root.join(&f.path);
            if std::fs::read_to_string(&path).ok().as_deref() != Some(f.text.as_str()) {
                if let Some(dir) = path.parent() {
                    std::fs::create_dir_all(dir)?;
                }
                std::fs::write(&path, &f.text)?;
                written.push(f.path.clone());
            }
            let (size, mtime) = stat(&path)?;
            states.insert(
                f.path.clone(),
                FileState {
                    hash: hash(&f.text),
                    size,
                    mtime,
                },
            );
        }
        self.remember_files(&states, false)?;
        Ok(written)
    }

    /// Brings the store up to the export on disk: files whose size and modification time
    /// are as the store last saw them are not read; when any file's text differs, the whole
    /// memory is loaded again. Returns whether it was. Files that changed are read only while
    /// no other process changes the memory ([`Store::lock`]): it may be about to write them.
    pub fn sync(&mut self, cfg: &Config, root: &Path) -> Result<bool> {
        // A file can go away while they are listed; then they are read again under the lock.
        if stat_files(root).is_ok_and(|stats| self.file_states().is_ok_and(|known| as_known(&stats, &known))) {
            return Ok(false);
        }
        let _held = self.lock()?;
        self.sync_with(cfg, root, None)
    }

    /// [`Store::sync`] for a caller that holds the memory; `within` is its write transaction,
    /// else each write takes its own.
    pub(crate) fn sync_with(&self, cfg: &Config, root: &Path, within: Option<&Transaction>) -> Result<bool> {
        let write = |all: &dyn Fn(&Transaction) -> Result<()>| -> Result<()> {
            match within {
                Some(tx) => all(tx),
                None => {
                    let tx = self.write()?;
                    all(&tx)?;
                    tx.commit()?;
                    Ok(())
                }
            }
        };
        let stats = stat_files(root)?;
        let known = self.file_states()?;
        if as_known(&stats, &known) {
            return Ok(false);
        }
        let files = read_files(root)?;
        let states: BTreeMap<String, FileState> = files
            .iter()
            .map(|(p, t)| {
                let (size, mtime) = stats.get(p).copied().unwrap_or((-1, -1));
                (
                    p.clone(),
                    FileState {
                        hash: hash(t),
                        size,
                        mtime,
                    },
                )
            })
            .collect();
        let same_text = states.len() == known.len()
            && states
                .iter()
                .all(|(p, s)| known.get(p).is_some_and(|k| k.hash == s.hash));
        if same_text {
            write(&|tx| Store::remember_in(tx, &states, true))?;
            return Ok(false);
        }
        let l = load_files(cfg, &files)?;
        write(&|tx| {
            self.load_in(tx, cfg, &l.areas, &l.records)?;
            Store::remember_in(tx, &states, true)
        })?;
        Ok(true)
    }
}

/// A memory from export files, whole or not at all: refused when a file has conflict markers
/// or cannot be read.
pub(crate) fn load_files(cfg: &Config, files: &BTreeMap<String, String>) -> Result<Loaded> {
    let marked: Vec<&str> = files
        .iter()
        .filter(|(_, t)| crate::branch::has_markers(t))
        .map(|(p, _)| p.as_str())
        .collect();
    if !marked.is_empty() {
        let links = if marked.iter().any(|p| cfg.is_conflict_path(p)) {
            "; in conflicts/ keep one side with git checkout --ours or --theirs, then lb conflict resolve"
        } else {
            ""
        };
        return Err(Error::Rule(format!(
            "conflict markers in {}: lb renumber settles two new records with one number, lb status shows the rest{links}",
            marked.join(", ")
        )));
    }
    let l = parse(cfg, files);
    if let Some(f) = l.bad.first() {
        return Err(Error::Rule(format!(
            "the export cannot be loaded: {}: {} (lb check lists every problem)",
            f.path.as_deref().unwrap_or(""),
            f.message
        )));
    }
    Ok(l)
}

pub(crate) fn stat(path: &Path) -> Result<(i64, i64)> {
    let m = std::fs::metadata(path)?;
    let mtime = m
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_nanos() as i64)
        .unwrap_or(-1);
    Ok((m.len() as i64, mtime))
}

/// Whether the files are as the store last saw them, by size and modification time.
fn as_known(stats: &BTreeMap<String, (i64, i64)>, known: &BTreeMap<String, FileState>) -> bool {
    stats.len() == known.len()
        && stats
            .iter()
            .all(|(p, (size, mtime))| known.get(p).is_some_and(|k| k.size == *size && k.mtime == *mtime))
}

/// The size and modification time of every export file.
fn stat_files(root: &Path) -> Result<BTreeMap<String, (i64, i64)>> {
    let mut out = BTreeMap::new();
    if !root.exists() {
        return Ok(out);
    }
    for dir in std::fs::read_dir(root)? {
        let dir = dir?;
        if !dir.file_type()?.is_dir() {
            continue;
        }
        let folder = dir.file_name().to_string_lossy().to_string();
        for f in std::fs::read_dir(dir.path())? {
            let f = f?;
            let name = f.file_name().to_string_lossy().to_string();
            if f.file_type()?.is_file() && name.ends_with(".md") {
                out.insert(format!("{folder}/{name}"), stat(&f.path())?);
            }
        }
    }
    Ok(out)
}

/// Checks an export (decision 18): every file is readable and in its place, byte for byte
/// what lb writes, its version matches its content, and the memory keeps its rules. Those
/// are errors; an open conflict is a warning ([`Finding::severity`]).
/// `repo` is the folder refs are relative to.
pub fn check(cfg: &Config, root: &Path, repo: &Path) -> Result<Vec<Finding>> {
    check_in(cfg, root, &Checkout::open(repo, cfg), None)
}

/// [`check`] in an open checkout. `store` may keep what git said about earlier commits;
/// only that is read from it.
pub fn check_in(cfg: &Config, root: &Path, co: &Checkout, store: Option<&Store>) -> Result<Vec<Finding>> {
    let files = read_files(root)?;
    let l = parse(cfg, &files);
    check_loaded(cfg, &files, &l, co, store)
}

/// [`check_in`] of files that are read already.
pub(crate) fn check_loaded(
    cfg: &Config,
    files: &BTreeMap<String, String>,
    l: &Loaded,
    co: &Checkout,
    store: Option<&Store>,
) -> Result<Vec<Finding>> {
    let mut out = l.bad.clone();
    let path_of = |key: &str| l.paths.get(key).cloned();
    // The owner of a memory (cm) writes and seals it its own way (decision 22).
    let own = cfg.owner.is_none();
    for a in l.areas.iter().filter(|_| own) {
        let path = area_path(&a.key);
        if files.get(&path).map(String::as_str) != Some(write_area(a).as_str()) {
            out.push(Finding {
                path: Some(path),
                key: Some(a.key.clone()),
                rule: "not_canonical".into(),
                message: "not the form lb writes: lb adopt rewrites it".into(),
                severity: Severity::Error,
            });
        }
    }
    for r in &l.records {
        let path = path_of(&r.key);
        let text = path.as_ref().and_then(|p| files.get(p));
        let (rule, message) = if !own {
            ("", String::new())
        } else if r.version != r.content_version() {
            (
                "edited_outside",
                format!(
                    "the content does not match version {}: it was changed without lb",
                    r.version
                ),
            )
        } else if text.map(String::as_str) != Some(write_record(r).as_str()) {
            (
                "not_canonical",
                "not the form lb writes: lb adopt rewrites it".to_string(),
            )
        } else {
            ("", String::new())
        };
        if !rule.is_empty() {
            out.push(Finding {
                path: path.clone(),
                key: Some(r.key.clone()),
                rule: rule.into(),
                message,
                severity: Severity::Error,
            });
        }
    }
    out.extend(lost_links(co, l, store)?);
    for p in validate(cfg, &l.areas, &l.records) {
        out.push(Finding {
            path: path_of(&p.key).or_else(|| path_of(&format!("area:{}", p.key))),
            key: Some(p.key),
            rule: p.rule.into(),
            message: p.message,
            severity: Severity::Error,
        });
    }
    for c in conflicts_in(&l.records).iter().filter(|c| c.is_open()) {
        out.push(c.warning(path_of(&c.id)));
    }
    out.sort_by(|a, b| (&a.path, &a.rule, &a.message).cmp(&(&b.path, &b.rule, &b.message)));
    out.dedup();
    Ok(out)
}

/// Links that lead nowhere. A ref must lead somewhere; an area may name code to come, so
/// its path counts only when it had files and lost them. A folder or a mask is whole while
/// one file is in it: what it lost is for `stale`. A file under the linked name can be another
/// one, so every link is resolved with git's history, as `Store::refs_files` does.
fn lost_links(co: &Checkout, l: &Loaded, store: Option<&Store>) -> Result<Vec<Finding>> {
    let mut links: Vec<(String, &str, LinkExpr, bool)> = Vec::new();
    let mut out = Vec::new();
    let areas = l.areas.iter().flat_map(|a| {
        a.paths
            .iter()
            .map(move |p| (format!("area:{}", a.key), a.key.as_str(), p, true))
    });
    let records = l
        .records
        .iter()
        .flat_map(|r| r.refs.iter().map(move |p| (r.key.clone(), r.key.as_str(), p, false)));
    for (owner, key, source, area) in areas.chain(records) {
        match LinkExpr::parse(source) {
            Ok(e) => links.push((owner, key, e, area)),
            // An old ref may be a name the rules of today refuse.
            Err(_) if co.exists(source) => {}
            Err(e) => out.push(Finding {
                path: l.paths.get(&owner).cloned(),
                key: Some(key.into()),
                rule: "bad_ref".into(),
                message: e.to_string(),
                severity: Severity::Error,
            }),
        }
    }
    if links.is_empty() {
        return Ok(out);
    }
    let kept = store.map_or_else(|| Ok(Default::default()), |s| s.kept(co))?;
    let world = World::read(co, &co.changes()?, &kept)?;
    for (owner, key, e, area) in links {
        let path = l.paths.get(&owner).cloned();
        let file = path
            .as_ref()
            .zip(co.export.as_ref())
            .map(|(p, root)| format!("{root}/{p}"));
        let r = world.resolve(&e, file.as_deref());
        let known = !area || !r.members.is_empty();
        let (rule, what) = match r.state {
            LinkState::Lost if known => ("missing_ref", "which does not exist"),
            LinkState::Unmatched if !area => ("missing_ref", "which does not exist"),
            LinkState::Unresolved if known => ("unresolved_ref", "which cannot be followed"),
            _ => continue,
        };
        out.push(Finding {
            path,
            key: Some(key.into()),
            rule: rule.into(),
            message: format!(
                "{} names {}, {what}: {}",
                if area { "paths" } else { "refs" },
                e.source,
                r.reason.unwrap_or_default()
            ),
            severity: Severity::Error,
        });
    }
    Ok(out)
}

/// Takes files that lb did not write into the memory as they say (as cm's adopt): each
/// gets its content version and the canonical form. All files when `paths` is empty.
/// Returns the rewritten paths.
pub fn adopt(root: &Path, paths: &[String]) -> Result<Vec<String>> {
    let files = read_files(root)?;
    let mut changed = Vec::new();
    for (path, text) in &files {
        if !paths.is_empty() && !paths.iter().any(|p| p == path) {
            continue;
        }
        let new = if path.starts_with("areas/") {
            write_area(&read_area(path, text)?)
        } else {
            let mut r = read_record(path, text)?;
            r.version = r.content_version();
            write_record(&r)
        };
        if &new != text {
            std::fs::write(root.join(path), new)?;
            changed.push(path.clone());
        }
    }
    for p in paths {
        if !files.contains_key(p) {
            return Err(Error::NotFound(p.clone()));
        }
    }
    Ok(changed)
}
