//! The export (decisions 14, 18, 21): one text file per area and per record under the export
//! root. lb writes it; sync loads it back when git changed it; check refuses what lb did not write.

use std::collections::BTreeMap;
use std::path::Path;

use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::config::Config;
use crate::head::{read_area, read_record, write_area, write_record};
use crate::model::{Area, Record};
use crate::store::{Filter, Store};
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

/// One finding of `lb check`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Finding {
    pub path: Option<String>,
    pub key: Option<String>,
    pub rule: String,
    pub message: String,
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
            Ok(r) => {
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
        let mut hashes = BTreeMap::new();
        for f in files {
            let path = root.join(&f.path);
            if std::fs::read_to_string(&path).ok().as_deref() != Some(f.text.as_str()) {
                if let Some(dir) = path.parent() {
                    std::fs::create_dir_all(dir)?;
                }
                std::fs::write(&path, &f.text)?;
                written.push(f.path.clone());
            }
            hashes.insert(f.path.clone(), hash(&f.text));
        }
        self.remember_files(&hashes, false)?;
        Ok(written)
    }

    /// Brings the store up to the export on disk (decision 17): when any export file differs
    /// from what the store last wrote or read, the whole memory is loaded again. Returns
    /// whether it was.
    pub fn sync(&mut self, cfg: &Config, root: &Path) -> Result<bool> {
        let files = read_files(root)?;
        let hashes: BTreeMap<String, String> = files.iter().map(|(p, t)| (p.clone(), hash(t))).collect();
        if hashes == self.file_hashes()? {
            return Ok(false);
        }
        let l = parse(cfg, &files);
        if let Some(f) = l.bad.first() {
            return Err(Error::Rule(format!(
                "the export cannot be loaded: {}: {} (lb check lists every problem)",
                f.path.as_deref().unwrap_or(""),
                f.message
            )));
        }
        self.load(cfg, &l.areas, &l.records)?;
        self.remember_files(&hashes, true)?;
        Ok(true)
    }
}

/// Checks an export (decision 18): every file is readable and in its place, byte for byte
/// what lb writes, its version matches its content, and the memory keeps its rules.
/// `repo` is the folder refs are relative to.
pub fn check(cfg: &Config, root: &Path, repo: &Path) -> Result<Vec<Finding>> {
    let files = read_files(root)?;
    let l = parse(cfg, &files);
    let mut out = l.bad.clone();
    let path_of = |key: &str| l.paths.get(key).cloned();
    for a in &l.areas {
        let path = area_path(&a.key);
        if files.get(&path).map(String::as_str) != Some(write_area(a).as_str()) {
            out.push(Finding {
                path: Some(path),
                key: Some(a.key.clone()),
                rule: "not_canonical".into(),
                message: "not the form lb writes: lb adopt rewrites it".into(),
            });
        }
    }
    for r in &l.records {
        let path = path_of(&r.key);
        let text = path.as_ref().and_then(|p| files.get(p));
        let (rule, message) = if r.version != r.content_version() {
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
            });
        }
        for refpath in &r.refs {
            if !repo.join(refpath).exists() {
                out.push(Finding {
                    path: path.clone(),
                    key: Some(r.key.clone()),
                    rule: "missing_ref".into(),
                    message: format!("refs names {refpath}, which does not exist"),
                });
            }
        }
    }
    for p in validate(cfg, &l.areas, &l.records) {
        out.push(Finding {
            path: path_of(&p.key).or_else(|| path_of(&format!("area:{}", p.key))),
            key: Some(p.key),
            rule: p.rule.into(),
            message: p.message,
        });
    }
    out.sort_by(|a, b| (&a.path, &a.rule, &a.message).cmp(&(&b.path, &b.rule, &b.message)));
    out.dedup();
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
