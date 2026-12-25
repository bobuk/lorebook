//! `lb agent install` and `lb agent uninstall`: lb's own parts of the files of agents.
//!
//! Everything is planned first, over texts in memory; a file that cannot be read as what it
//! has to be ends it there. Then all files change, or none. What lb puts in is marked, or
//! found again by its command; what is not as lb wrote it stays and is reported. What cannot
//! be told from the text (did lb make this file, this line?) is noted in `agents.json` in the
//! git folder, or next to the store outside git: nothing of it is committed.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use jsonc_parser::ParseOptions;
use jsonc_parser::cst::{CstInputValue, CstNode, CstObject, CstRootNode};
use lorebook_core::Git;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::{BLOCK, Client, SKILL};
use crate::ctx::{Ctx, open, store_path};
use crate::fail::Fail;
use crate::out::Out;

const BEGIN: &str = "<!-- lorebook:begin -->";
const END: &str = "<!-- lorebook:end -->";
const TOML_BEGIN: &str = "# lorebook:begin";
const TOML_END: &str = "# lorebook:end";
pub(super) const SKILL_FILE: &str = ".claude/skills/lorebook/SKILL.md";
const POINTER: &str = "@AGENTS.md\n";

/// The skill as earlier versions of lb wrote it (SHA-256): such a file is lb's own.
pub(super) const OLD_SKILLS: [&str; 9] = [
    "9e87140e7ffdeaba74c0871bef797e5233c0bfcdedb08128b334e316cbf76197",
    "505dd4dfb935a57c5ed2e8ceadc1277d6ec6812fcf3740594a4ff1c49c4eff5e",
    "6e109f92bb2295d538ad94962916b5490367484460493b44e5b138626f010794",
    "90db61d1d451e725808d4d0b7763bbd1275695427ad92bf27f911b71ca926ef4",
    "c5012a4f71d9394e044e786984f547834183f8a7770f8da95f5c747b47ef6656",
    "6d62e987bb7ca4cb72b3b372863926f303f1b44390fad662a7b0036fff927337",
    "8cbb7079731bac4802bb48640528fd21f50a080141b2ab5e1af24da89113ee80",
    "bcfbe3966e7802c0aa558b5fae48633ae65edcfc89bd0ae5d1228c2e8e5f6a4a",
    "57a6999143d9c5c1e0de8e54198e0074303223b6e067b1e4f6d8fbbee509f2df",
];

/// The blocks earlier versions of lb put into AGENTS.md and the others, without their marks.
pub(super) const OLD_BLOCKS: [&str; 1] = ["5acc2a59aa8d5e5928218609ba00d08a98ca19e4a95fa5c477b63e9b2992278d"];

pub(super) fn sha(text: &str) -> String {
    hex::encode(Sha256::digest(text.as_bytes()))
}

/// Where a marked block is in a text.
enum Marked {
    No,
    /// From the first mark to the end of the line of the last one.
    At(usize, usize),
    /// Marks without a pair, or more than one pair.
    Broken,
}

fn marked(text: &str, begin: &str, end: &str) -> Marked {
    match (text.matches(begin).count(), text.matches(end).count()) {
        (0, 0) => Marked::No,
        (1, 1) => match (text.find(begin), text.find(end)) {
            (Some(b), Some(e)) if b < e => {
                let e = e + end.len();
                Marked::At(b, if text[e..].starts_with('\n') { e + 1 } else { e })
            }
            _ => Marked::Broken,
        },
        _ => Marked::Broken,
    }
}

/// What stands between lb's marks, when there is one pair of them.
pub(super) fn block_in(text: &str) -> Option<&str> {
    let Marked::At(b, e) = marked(text, BEGIN, END) else {
        return None;
    };
    text[b..e].trim_end().strip_prefix(BEGIN)?.strip_suffix(END)
}

/// A text with lb's block put in, or put back where it was; `None` when its marks are broken.
pub fn with_block(text: &str) -> Option<String> {
    let block = format!("{BEGIN}\n{}\n{END}\n", BLOCK.trim_end());
    match marked(text, BEGIN, END) {
        Marked::Broken => None,
        Marked::At(b, e) => Some(format!("{}{block}{}", &text[..b], &text[e..])),
        Marked::No if text.trim().is_empty() => Some(block),
        Marked::No => Some(format!("{}\n\n{block}", text.trim_end())),
    }
}

/// A text without lb's block; `None` when its marks are broken.
fn without_block(text: &str) -> Option<String> {
    let Marked::At(b, e) = marked(text, BEGIN, END) else {
        return matches!(marked(text, BEGIN, END), Marked::No).then(|| text.to_string());
    };
    let (before, after) = (text[..b].trim_end(), &text[e..]);
    Some(if before.is_empty() {
        after.trim_start_matches('\n').to_string()
    } else {
        format!("{before}\n{after}")
    })
}

/// What lb did in one project that its files do not say.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Owned {
    /// Files and folders that were not there.
    files: BTreeSet<String>,
    folders: BTreeSet<String>,
    /// Whole files of lb: the hash of what it wrote.
    texts: BTreeMap<String, String>,
    /// Entries of settings by `file: place`, as lb wrote them.
    entries: BTreeMap<String, Value>,
    /// Lists and objects made for the entries, and lines added to a file, by `file: place`.
    made: BTreeSet<String>,
}

fn slot(file: &str, at: &str) -> String {
    format!("{file}: {at}")
}

/// Something that stays as it is, and why.
#[derive(Debug, Serialize)]
struct Kept {
    path: String,
    entry: String,
    reason: String,
}

/// A file of the plan: as it is and as it will be; `None` is no file.
struct Planned {
    name: String,
    before: Option<String>,
    after: Option<String>,
}

/// The files of the project as they will be. Two names of one file (a link) are one file here.
struct Plan {
    repo: PathBuf,
    files: Vec<(PathBuf, Planned)>,
    owned: Owned,
    conflicts: Vec<Kept>,
    /// Everything of lb goes: when nothing stays, nothing is noted any more.
    over: bool,
}

fn refuse(path: &str, why: impl std::fmt::Display) -> anyhow::Error {
    Fail::new(6, format!("{path}: {why}; nothing was changed")).into()
}

impl Plan {
    /// The place of a file, behind links; never outside the project.
    fn place(&self, name: &str) -> Result<PathBuf> {
        let path = self.repo.join(name);
        let mut there = path.as_path();
        let mut rest = PathBuf::new();
        // `symlink_metadata` sees a link that leads nowhere, which must not be written through.
        while std::fs::symlink_metadata(there).is_err() {
            let part = there.file_name().context("a path without a name")?;
            rest = if rest.as_os_str().is_empty() {
                part.into()
            } else {
                Path::new(part).join(rest)
            };
            there = there.parent().context("a path without a folder")?;
        }
        let real = there.canonicalize().map_err(|e| refuse(name, e))?;
        let real = if rest.as_os_str().is_empty() {
            real
        } else {
            real.join(rest)
        };
        if !real.starts_with(&self.repo) {
            return Err(refuse(
                name,
                format!("it leads outside the project, to {}", real.display()),
            ));
        }
        Ok(real)
    }

    fn index(&mut self, name: &str) -> Result<usize> {
        let place = self.place(name)?;
        if let Some(i) = self.files.iter().position(|(p, _)| *p == place) {
            return Ok(i);
        }
        let text = match std::fs::read(&place) {
            Ok(b) => Some(String::from_utf8(b).map_err(|_| refuse(name, "it is not a UTF-8 text"))?),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(refuse(name, e)),
        };
        let file = Planned {
            name: name.into(),
            before: text.clone(),
            after: text,
        };
        self.files.push((place, file));
        Ok(self.files.len() - 1)
    }

    fn read(&mut self, name: &str) -> Result<Option<String>> {
        let i = self.index(name)?;
        Ok(self.files[i].1.after.clone())
    }

    fn write(&mut self, name: &str, text: String) -> Result<()> {
        let i = self.index(name)?;
        let f = &mut self.files[i].1;
        if f.before.is_none() {
            self.owned.files.insert(name.into());
        }
        f.after = Some(text);
        Ok(())
    }

    /// Writes what is left of a file after lb's part is gone. A file with nothing left goes
    /// when lb made it, or when nobody noted who did.
    fn shrink(&mut self, name: &str, text: String, empty: bool, unknown: bool) -> Result<()> {
        let mine = self.owned.files.contains(name) || unknown;
        let i = self.index(name)?;
        self.files[i].1.after = if empty && mine { None } else { Some(text) };
        if self.files[i].1.after.is_none() {
            self.owned.files.remove(name);
        }
        Ok(())
    }

    fn keep(&mut self, path: &str, entry: &str, reason: &str) {
        self.conflicts.push(Kept {
            path: path.into(),
            entry: entry.into(),
            reason: reason.into(),
        });
    }

    // ---- texts ----

    fn put_block(&mut self, name: &str) -> Result<()> {
        let text = self.read(name)?.unwrap_or_default();
        match with_block(&text) {
            Some(new) => self.write(name, new),
            None => {
                self.keep(
                    name,
                    "block",
                    "its lorebook:begin and lorebook:end marks are not one pair",
                );
                Ok(())
            }
        }
    }

    fn drop_block(&mut self, name: &str, unknown: bool) -> Result<()> {
        let Some(text) = self.read(name)? else { return Ok(()) };
        match without_block(&text) {
            Some(new) if new == text => Ok(()),
            Some(new) => {
                let empty = new.trim().is_empty();
                self.shrink(name, new, empty, unknown)
            }
            None => {
                self.keep(
                    name,
                    "block",
                    "its lorebook:begin and lorebook:end marks are not one pair",
                );
                Ok(())
            }
        }
    }

    fn is_own_skill(&self, text: &str) -> bool {
        let h = sha(text);
        text == SKILL || self.owned.texts.get(SKILL_FILE) == Some(&h) || OLD_SKILLS.contains(&h.as_str())
    }

    fn put_skill(&mut self) -> Result<()> {
        match self.read(SKILL_FILE)? {
            Some(t) if !self.is_own_skill(&t) => {
                self.keep(
                    SKILL_FILE,
                    "skill",
                    "it was changed by hand: move it away and install again",
                );
                return Ok(());
            }
            _ => self.write(SKILL_FILE, SKILL.into())?,
        }
        self.owned.texts.insert(SKILL_FILE.into(), sha(SKILL));
        Ok(())
    }

    fn drop_skill(&mut self) -> Result<()> {
        match self.read(SKILL_FILE)? {
            Some(t) if self.is_own_skill(&t) => self.shrink(SKILL_FILE, String::new(), true, true)?,
            Some(_) => self.keep(SKILL_FILE, "skill", "it was changed by hand"),
            None => {}
        }
        self.owned.texts.remove(SKILL_FILE);
        Ok(())
    }

    /// CLAUDE.md points to AGENTS.md, or has the block itself.
    fn put_pointer(&mut self) -> Result<()> {
        match self.read("CLAUDE.md")? {
            Some(t) if t.contains("@AGENTS.md") => Ok(()),
            Some(_) => self.put_block("CLAUDE.md"),
            None => self.write("CLAUDE.md", POINTER.into()),
        }
    }

    fn drop_pointer(&mut self, unknown: bool) -> Result<()> {
        if self.read("CLAUDE.md")?.as_deref() == Some(POINTER) {
            if self.owned.files.contains("CLAUDE.md") {
                return self.shrink("CLAUDE.md", String::new(), true, false);
            }
            self.keep("CLAUDE.md", "@AGENTS.md", "nothing says that lb made this file");
            return Ok(());
        }
        self.drop_block("CLAUDE.md", unknown)
    }

    fn put_ignore(&mut self, root: &str) -> Result<()> {
        let line = format!("{root}/");
        let t = self.read(".ignore")?.unwrap_or_default();
        if t.lines().any(|l| l.trim() == line || l.trim() == root) {
            return Ok(());
        }
        let gap = if t.is_empty() || t.ends_with('\n') { "" } else { "\n" };
        self.owned.made.insert(slot(".ignore", &line));
        self.write(".ignore", format!("{t}{gap}{line}\n"))
    }

    fn drop_ignore(&mut self, root: &str) -> Result<()> {
        let line = format!("{root}/");
        let Some(t) = self.read(".ignore")? else { return Ok(()) };
        if !t.lines().any(|l| l.trim() == line) {
            return Ok(());
        }
        if !self.owned.made.remove(&slot(".ignore", &line)) {
            self.keep(".ignore", &line, "nothing says that lb wrote this line");
            return Ok(());
        }
        let mut gone = false;
        let left = t.split_inclusive('\n').filter(|l| {
            let mine = !gone && l.trim() == line;
            gone |= mine;
            !mine
        });
        let left: String = left.collect();
        let empty = left.is_empty();
        self.shrink(".ignore", left, empty, false)
    }

    // ---- JSON settings ----

    /// Reads settings with their comments; the root has to be an object.
    fn settings(&mut self, name: &str) -> Result<Option<(CstRootNode, CstObject)>> {
        let Some(text) = self.read(name)? else { return Ok(None) };
        let strict = ParseOptions {
            allow_comments: true,
            allow_trailing_commas: true,
            allow_loose_object_property_names: false,
            allow_missing_commas: false,
            allow_single_quoted_strings: false,
            allow_hexadecimal_numbers: false,
            allow_unary_plus_numbers: false,
            allow_bare_decimal_point_numbers: false,
            allow_non_finite_numbers: false,
            allow_extended_string_escapes: false,
        };
        let root = CstRootNode::parse(&text, &strict).map_err(|e| refuse(name, format!("not valid JSON: {e}")))?;
        let object = match root.value() {
            None => root.object_value_or_set(),
            Some(v) => v.as_object().ok_or_else(|| refuse(name, "it is not a JSON object"))?,
        };
        Ok(Some((root, object)))
    }

    /// Puts an entry into a list (`path` ends at the list) or under a key (`path` ends with it).
    fn put_entry(&mut self, name: &str, e: &Entry) -> Result<()> {
        let (root, object) = match self.settings(name)? {
            Some(x) => x,
            None => {
                let root = CstRootNode::parse("{}\n", &ParseOptions::default()).expect("an empty object");
                let object = root.object_value_or_set();
                (root, object)
            }
        };
        let id = slot(name, &e.at());
        if let Some(found) = e.find(&object, name)? {
            let value = found.to_serde_value();
            if value.as_ref() == Some(&e.value) {
                return Ok(());
            }
            if value.is_none() || value.as_ref() != self.owned.entries.get(&id) {
                self.keep(name, &e.at(), e.taken());
                return Ok(());
            }
            if let Some(p) = found.parent().and_then(|p| p.as_object_prop()) {
                p.set_value(input(&e.value));
            } else if let Some(list) = found.parent().and_then(|p| p.as_array()) {
                let at = list.elements().iter().position(|x| x.to_serde_value() == value);
                found.remove();
                list.insert(at.unwrap_or(0), input(&e.value));
            }
        } else {
            let (key, above) = e.path.split_last().expect("a path");
            let mut at = object.clone();
            let mut so_far = Vec::new();
            for k in above {
                so_far.push(*k);
                if at.get(k).is_none() {
                    self.owned.made.insert(slot(name, &so_far.join(".")));
                }
                at = at
                    .object_value_or_create(k)
                    .ok_or_else(|| wrong(name, &so_far, "an object"))?;
            }
            if e.list {
                if at.get(key).is_none() {
                    self.owned.made.insert(slot(name, &e.path.join(".")));
                }
                let list = at
                    .array_value_or_create(key)
                    .ok_or_else(|| wrong(name, &e.path, "a list"))?;
                list.ensure_multiline();
                list.append(input(&e.value));
            } else {
                at.append(key, input(&e.value));
            }
        }
        // Cursor reads no hooks without it.
        if e.versioned && object.get("version").is_none() {
            object.insert(0, "version", CstInputValue::Number("1".into()));
            self.owned.made.insert(slot(name, "version"));
        }
        self.owned.entries.insert(id, e.value.clone());
        self.write(name, root.to_string())
    }

    fn drop_entry(&mut self, name: &str, e: &Entry, unknown: bool) -> Result<()> {
        let Some((root, object)) = self.settings(name)? else {
            return Ok(());
        };
        let id = slot(name, &e.at());
        let known = self.owned.entries.remove(&id);
        let Some(found) = e.find(&object, name)? else {
            return Ok(());
        };
        let value = found.to_serde_value();
        if value.is_none() || (value.as_ref() != Some(&e.value) && value != known) {
            self.keep(name, &e.at(), e.taken());
            return Ok(());
        }
        match found.parent().and_then(|p| p.as_object_prop()) {
            Some(p) => p.remove(),
            None => found.remove(),
        }
        // The lists and objects around it, from the inside, when lb made them.
        let depth = if e.list { e.path.len() } else { e.path.len() - 1 };
        for n in (1..=depth).rev() {
            let place = slot(name, &e.path[..n].join("."));
            let mut at = Some(object.clone());
            for k in &e.path[..n - 1] {
                at = at.and_then(|o| o.object_value(k));
            }
            let Some(prop) = at.and_then(|o| o.get(e.path[n - 1])) else {
                break;
            };
            let empty = prop
                .value()
                .is_some_and(|v| v.children_exclude_trivia_and_tokens().is_empty());
            if !empty || !(unknown || self.owned.made.contains(&place)) || has_comment(&prop.value()) {
                break;
            }
            self.owned.made.remove(&place);
            prop.remove();
        }
        let left = object.properties();
        let only_version = left.len() == 1 && object.get("version").is_some();
        if e.versioned && only_version && self.owned.made.remove(&slot(name, "version")) {
            left[0].clone().remove();
        }
        let text = root.to_string();
        let bare: String = text.split_whitespace().collect();
        let empty = bare == "{}" || (e.versioned && unknown && bare == "{\"version\":1}");
        self.shrink(name, text, empty, unknown)
    }

    // ---- config.toml of Codex ----

    fn put_toml(&mut self, name: &str, at: &str, body: &str) -> Result<()> {
        let text = self.read(name)?.unwrap_or_default();
        let read = |t: &str| t.parse::<toml::Table>();
        let now = read(&text).map_err(|e| refuse(name, format!("not valid TOML: {}", e.message())))?;
        let block = format!("{TOML_BEGIN}\n{body}{TOML_END}\n");
        let id = slot(name, at);
        let new = match marked(&text, TOML_BEGIN, TOML_END) {
            Marked::Broken => {
                self.keep(name, at, "its lorebook:begin and lorebook:end marks are not one pair");
                return Ok(());
            }
            Marked::At(b, e) => {
                let old = text[b..e].trim_end();
                let mine = old == block.trim_end() || self.owned.entries.get(&id) == Some(&json!(old));
                if !mine {
                    self.keep(name, at, "it was changed by hand");
                    return Ok(());
                }
                format!("{}{block}{}", &text[..b], &text[e..])
            }
            Marked::No => {
                if now.get("mcp_servers").and_then(|s| s.get("lorebook")).is_some() {
                    self.keep(name, at, "another entry has this name");
                    return Ok(());
                }
                let gap = match text.as_str() {
                    "" => "",
                    t if t.ends_with('\n') => "\n",
                    _ => "\n\n",
                };
                format!("{text}{gap}{block}")
            }
        };
        if read(&new).is_err() {
            self.keep(name, at, "the servers here are written in a way lb cannot add to");
            return Ok(());
        }
        self.owned.entries.insert(id, json!(block.trim_end()));
        self.write(name, new)
    }

    fn drop_toml(&mut self, name: &str, at: &str, body: &str, unknown: bool) -> Result<()> {
        let Some(text) = self.read(name)? else { return Ok(()) };
        let read = |t: &str| t.parse::<toml::Table>();
        let mut now = read(&text).map_err(|e| refuse(name, format!("not valid TOML: {}", e.message())))?;
        let known = self.owned.entries.remove(&slot(name, at));
        let (b, e) = match marked(&text, TOML_BEGIN, TOML_END) {
            Marked::No => return Ok(()),
            Marked::Broken => {
                self.keep(name, at, "its lorebook:begin and lorebook:end marks are not one pair");
                return Ok(());
            }
            Marked::At(b, e) => (b, e),
        };
        let old = text[b..e].trim_end();
        let mut before = &text[..b];
        if before.ends_with("\n\n") {
            before = &before[..before.len() - 1];
        }
        let new = format!("{before}{}", &text[e..]);
        // Keys written after the block would become a part of the table before it.
        if let Some(servers) = now.get_mut("mcp_servers").and_then(toml::Value::as_table_mut) {
            servers.remove("lorebook");
            if servers.is_empty() {
                now.remove("mcp_servers");
            }
        }
        let same = read(&new).is_ok_and(|t| t == now);
        let block = format!("{TOML_BEGIN}\n{body}{TOML_END}");
        if !(old == block || known == Some(json!(old))) || !same {
            self.keep(name, at, "it was changed by hand");
            return Ok(());
        }
        let empty = new.trim().is_empty();
        self.shrink(name, new, empty, unknown)
    }

    // ---- writing ----

    fn changed(&self) -> impl Iterator<Item = &(PathBuf, Planned)> {
        self.files.iter().filter(|(_, f)| f.before != f.after)
    }

    /// Writes every file of the plan and the note of what is lb's, or puts all back.
    fn apply(&mut self, book: &Book) -> Result<()> {
        let mut done = Undo::default();
        let result = self.write_all(book, &mut done);
        if let Err(e) = result {
            let left = done.back();
            let after = if left.is_empty() {
                "nothing was changed".to_string()
            } else {
                format!("could not put back: {}", left.join(", "))
            };
            bail!(Fail::new(1, format!("{e:#}; {after}")));
        }
        for t in done.temps {
            std::fs::remove_file(t).ok();
        }
        Ok(())
    }

    fn write_all(&mut self, book: &Book, done: &mut Undo) -> Result<()> {
        let mut ready = Vec::new();
        for (place, f) in self.files.iter().filter(|(_, f)| f.before != f.after) {
            let new = match &f.after {
                Some(text) => {
                    let dir = place.parent().context("a file without a folder")?;
                    for d in make_dirs(dir, done).with_context(|| f.name.clone())? {
                        if let Ok(d) = d.strip_prefix(&self.repo) {
                            self.owned.folders.insert(d.to_string_lossy().into_owned());
                        }
                    }
                    Some(beside(place, text, done).with_context(|| f.name.clone())?)
                }
                None => None,
            };
            ready.push((place, f, new));
        }
        let folders: Vec<String> = self.owned.folders.iter().rev().cloned().collect();
        for (place, f, new) in ready {
            let now = std::fs::read(place).ok();
            if now.as_deref() != f.before.as_ref().map(|t| t.as_bytes()) {
                bail!("{} changed while lb was at work", f.name);
            }
            match new {
                Some(temp) => std::fs::rename(temp, place),
                None => std::fs::remove_file(place),
            }
            .with_context(|| f.name.clone())?;
            done.files.push((place.clone(), f.before.clone()));
        }
        // Folders lb made go with the last file in them, the inner ones first.
        for d in folders {
            let path = self.repo.join(&d);
            let empty = std::fs::read_dir(&path).is_ok_and(|mut l| l.next().is_none());
            if empty && std::fs::remove_dir(&path).is_ok() {
                done.gone.push(path.clone());
            }
            if !path.exists() {
                self.owned.folders.remove(&d);
            }
        }
        if self.over && self.conflicts.is_empty() {
            self.owned = Owned::default();
        }
        book.save(&self.owned, done)
    }
}

/// What was done, to undo it.
#[derive(Default)]
struct Undo {
    temps: Vec<PathBuf>,
    folders: Vec<PathBuf>,
    gone: Vec<PathBuf>,
    files: Vec<(PathBuf, Option<String>)>,
}

impl Undo {
    /// Puts everything back; the files it could not.
    fn back(self) -> Vec<String> {
        for d in self.gone.iter().rev() {
            std::fs::create_dir_all(d).ok();
        }
        let mut left = Vec::new();
        for (p, before) in self.files.iter().rev() {
            let ok = match before {
                Some(t) => std::fs::write(p, t),
                None => std::fs::remove_file(p),
            };
            if ok.is_err() {
                left.push(p.display().to_string());
            }
        }
        for t in &self.temps {
            std::fs::remove_file(t).ok();
        }
        for d in self.folders.iter().rev() {
            std::fs::remove_dir(d).ok();
        }
        left
    }
}

/// Makes a folder and those above it; the ones that were not there.
fn make_dirs(dir: &Path, done: &mut Undo) -> Result<Vec<PathBuf>> {
    let missing: Vec<PathBuf> = dir
        .ancestors()
        .take_while(|d| !d.exists())
        .map(Path::to_path_buf)
        .collect();
    for d in missing.iter().rev() {
        std::fs::create_dir(d)?;
        done.folders.push(d.clone());
    }
    Ok(missing)
}

/// Writes a text next to its file, with the rights of the file.
fn beside(place: &Path, text: &str, done: &mut Undo) -> Result<PathBuf> {
    let name = place.file_name().context("a file without a name")?.to_string_lossy();
    let temp = place.with_file_name(format!(".{name}.lb-{}", std::process::id()));
    done.temps.push(temp.clone());
    std::fs::write(&temp, text)?;
    if let Ok(m) = std::fs::metadata(place) {
        std::fs::set_permissions(&temp, m.permissions())?;
    }
    Ok(temp)
}

/// The notes of what is lb's, for every project of the repository.
struct Book {
    file: PathBuf,
    project: String,
    all: BTreeMap<String, Owned>,
}

impl Book {
    fn open(c: &Ctx) -> Result<Book> {
        let git = Git { dir: c.repo.clone() };
        let said = git.run(&[
            "rev-parse",
            "--path-format=absolute",
            "--git-common-dir",
            "--show-prefix",
        ]);
        let (file, project) = match said {
            // The worktrees of a repository have the same files.
            Ok(s) => {
                let mut l = s.lines();
                let dir = PathBuf::from(l.next().unwrap_or_default()).join("lorebook");
                (dir.join("agents.json"), l.next().unwrap_or_default().to_string())
            }
            Err(_) => (store_path(&c.repo)?.with_file_name("agents.json"), String::new()),
        };
        // Notes that cannot be read are no notes: then lb takes back only what it knows by sight.
        let text = std::fs::read_to_string(&file).unwrap_or_default();
        let all = serde_json::from_str(&text).unwrap_or_default();
        Ok(Book { file, project, all })
    }

    fn owned(&self) -> Option<&Owned> {
        self.all.get(&self.project)
    }

    fn save(&self, owned: &Owned, done: &mut Undo) -> Result<()> {
        let mut all = self.all.clone();
        if *owned == Owned::default() {
            all.remove(&self.project);
        } else {
            all.insert(self.project.clone(), owned.clone());
        }
        if all == self.all {
            return Ok(());
        }
        let dir = self.file.parent().context("a file without a folder")?;
        std::fs::create_dir_all(dir)?;
        let temp = beside(&self.file, &(serde_json::to_string_pretty(&all)? + "\n"), done)?;
        std::fs::rename(temp, &self.file)?;
        Ok(())
    }
}

fn wrong(name: &str, path: &[&str], what: &str) -> anyhow::Error {
    refuse(name, format!("{} is not {what}", path.join(".")))
}

fn has_comment(v: &Option<CstNode>) -> bool {
    v.as_ref().is_some_and(|v| v.children().iter().any(CstNode::is_comment))
}

fn input(v: &Value) -> CstInputValue {
    match v {
        Value::Null => CstInputValue::Null,
        Value::Bool(b) => CstInputValue::Bool(*b),
        Value::Number(n) => CstInputValue::Number(n.to_string()),
        Value::String(s) => CstInputValue::String(s.clone()),
        Value::Array(a) => CstInputValue::Array(a.iter().map(input).collect()),
        Value::Object(o) => CstInputValue::Object(o.iter().map(|(k, v)| (k.clone(), input(v))).collect()),
    }
}

/// One entry of lb in JSON settings.
struct Entry {
    path: Vec<&'static str>,
    /// `path` is a list the entry is one of; else the entry is the value there.
    list: bool,
    value: Value,
    /// In a list: the words in the command of every entry of lb.
    sign: String,
    /// The file needs `"version": 1`.
    versioned: bool,
}

impl Entry {
    fn at(&self) -> String {
        self.path.join(".")
    }

    fn taken(&self) -> &'static str {
        if self.list {
            "it was changed by hand"
        } else {
            "another entry has this name, or it was changed by hand"
        }
    }

    /// The entry of lb, also a changed one.
    fn find(&self, root: &CstObject, name: &str) -> Result<Option<CstNode>> {
        let (key, above) = self.path.split_last().expect("a path");
        let mut at = root.clone();
        for (n, k) in above.iter().enumerate() {
            let Some(p) = at.get(k) else { return Ok(None) };
            at = p
                .object_value()
                .ok_or_else(|| wrong(name, &self.path[..=n], "an object"))?;
        }
        let Some(p) = at.get(key) else { return Ok(None) };
        if !self.list {
            return Ok(p.value());
        }
        let list = p.array_value().ok_or_else(|| wrong(name, &self.path, "a list"))?;
        let all = list.elements().into_iter();
        let mut mine = all.filter(|e| e.to_serde_value().is_some_and(|v| v.to_string().contains(&self.sign)));
        let first = mine.next();
        // The one lb wrote, when somebody added others.
        let exact = first
            .iter()
            .cloned()
            .chain(mine)
            .find(|e| e.to_serde_value().as_ref() == Some(&self.value));
        Ok(exact.or(first))
    }
}

/// The command of a hook. An lb that is missing or too old must not stop the agent: it would
/// end with code 2, which refuses an edit.
fn command(client: Client) -> String {
    format!("lb agent hook {} 2>/dev/null || true", client.key())
}

/// The settings of an agent: files with the entries of lb.
fn entries(client: Client) -> Vec<(&'static str, Entry)> {
    let run = |timeout: u64| json!({ "type": "command", "command": command(client), "timeout": timeout });
    let hook = |event: &'static str, matcher: Option<&str>, timeout: u64| {
        let mut value = json!({});
        if let Some(m) = matcher {
            value["matcher"] = m.into();
        }
        value["hooks"] = json!([run(timeout)]);
        Entry {
            path: vec!["hooks", event],
            list: true,
            value,
            sign: format!("lb agent hook {}", client.key()),
            versioned: false,
        }
    };
    match client {
        Client::Claude => vec![
            (".claude/settings.json", hook("SessionStart", None, 5)),
            (
                ".claude/settings.json",
                hook("PreToolUse", Some("Write|Edit|MultiEdit|NotebookEdit"), 5),
            ),
        ],
        Client::Codex => vec![
            (".codex/hooks.json", hook("SessionStart", None, 5)),
            (".codex/hooks.json", hook("PreToolUse", Some("apply_patch"), 5)),
        ],
        // The times of Gemini CLI are milliseconds.
        Client::Gemini => vec![
            (".gemini/settings.json", hook("SessionStart", None, 5000)),
            (
                ".gemini/settings.json",
                hook("BeforeTool", Some("write_file|replace"), 5000),
            ),
        ],
        Client::Cursor => vec![
            (
                ".cursor/hooks.json",
                Entry {
                    path: vec!["hooks", "sessionStart"],
                    list: true,
                    value: json!({ "command": command(client), "timeout": 5 }),
                    sign: "lb agent hook cursor".into(),
                    versioned: true,
                },
            ),
            (
                ".cursor/mcp.json",
                Entry {
                    path: vec!["mcpServers", "lorebook"],
                    list: false,
                    // Cursor does not say in which folder it starts a server.
                    value: json!({ "command": "lb", "args": ["-C", "${workspaceFolder}", "mcp"] }),
                    sign: String::new(),
                    versioned: false,
                },
            ),
        ],
    }
}

const CODEX_FILE: &str = ".codex/config.toml";
const CODEX_AT: &str = "mcp_servers.lorebook";
const CODEX_SERVER: &str = "[mcp_servers.lorebook]\ncommand = \"lb\"\nargs = [\"mcp\"]\n";

fn chosen(agents: &[String]) -> Result<Vec<Client>> {
    let known = Client::ALL.map(Client::key).join(", ");
    let one = |a: &String| Client::parse(a).ok_or_else(|| Fail::new(2, format!("no agent named {a}: {known}")));
    Ok(agents.iter().map(one).collect::<std::result::Result<_, _>>()?)
}

struct Work {
    c: Ctx,
    book: Book,
    plan: Plan,
    root: String,
}

fn begin(dir: Option<&Path>) -> Result<Work> {
    let c = open(dir)?;
    let book = Book::open(&c)?;
    let plan = Plan {
        repo: c.repo.canonicalize()?,
        files: Vec::new(),
        owned: book.owned().cloned().unwrap_or_default(),
        conflicts: Vec::new(),
        over: false,
    };
    let root = c.cfg.root.trim_end_matches('/').to_string();
    Ok(Work { c, book, plan, root })
}

/// `lb agent install`: AGENTS.md and .ignore always, and for each agent what it can use.
pub fn install(o: &Out, dir: Option<&Path>, agents: &[String], dry: bool) -> Result<()> {
    let named = chosen(agents)?;
    let mut w = begin(dir)?;
    let gemini = w.c.repo.join("GEMINI.md").exists();
    let wants = |a: Client| named.contains(&a) || (named.is_empty() && (a != Client::Gemini || gemini));
    let clients: Vec<Client> = Client::ALL.into_iter().filter(|a| wants(*a)).collect();

    w.plan.put_block("AGENTS.md")?;
    for a in &clients {
        match a {
            Client::Claude => {
                w.plan.put_pointer()?;
                w.plan.put_skill()?;
            }
            Client::Gemini => w.plan.put_block("GEMINI.md")?,
            _ => {}
        }
        for (file, e) in entries(*a) {
            w.plan.put_entry(file, &e)?;
        }
        if *a == Client::Codex {
            w.plan.put_toml(CODEX_FILE, CODEX_AT, CODEX_SERVER)?;
        }
    }
    w.plan.put_ignore(&w.root)?;
    finish(o, w, &clients, dry, true)
}

/// `lb agent uninstall`: the parts of the named agents, or all of them with AGENTS.md and .ignore.
pub fn uninstall(o: &Out, dir: Option<&Path>, agents: &[String], dry: bool) -> Result<()> {
    let named = chosen(agents)?;
    let mut w = begin(dir)?;
    let clients: Vec<Client> = Client::ALL
        .into_iter()
        .filter(|a| named.is_empty() || named.contains(a))
        .collect();
    // Installed by an older lb or in another clone: nobody noted what lb made.
    let unknown = w.book.owned().is_none();
    for a in &clients {
        for (file, e) in entries(*a) {
            w.plan.drop_entry(file, &e, unknown)?;
        }
        match a {
            Client::Claude => {
                w.plan.drop_skill()?;
                w.plan.drop_pointer(unknown)?;
            }
            Client::Codex => w.plan.drop_toml(CODEX_FILE, CODEX_AT, CODEX_SERVER, unknown)?,
            Client::Gemini => w.plan.drop_block("GEMINI.md", unknown)?,
            Client::Cursor => {}
        }
    }
    if named.is_empty() {
        w.plan.over = true;
        w.plan.drop_block("AGENTS.md", unknown)?;
        w.plan.drop_ignore(&w.root)?;
    }
    if unknown {
        // git keeps no empty folder: those of the files that go were made for them.
        let gone = w.plan.changed().filter(|(_, f)| f.after.is_none());
        let above = gone.flat_map(|(_, f)| Path::new(&f.name).ancestors().skip(1));
        let above = above
            .filter(|d| !d.as_os_str().is_empty())
            .map(|d| d.to_string_lossy().into_owned());
        let above: Vec<String> = above.collect();
        w.plan.owned.folders.extend(above);
    }
    finish(o, w, &clients, dry, false)
}

fn finish(o: &Out, mut w: Work, clients: &[Client], dry: bool, installs: bool) -> Result<()> {
    let changed: Vec<String> = w.plan.changed().map(|(_, f)| f.name.clone()).collect();
    let gone = w.plan.changed().filter(|(_, f)| f.after.is_none());
    let deleted: Vec<String> = gone.map(|(_, f)| f.name.clone()).collect();
    if !dry {
        w.plan.apply(&w.book)?;
    }
    let owner = w.c.cfg.owner.as_deref() == Some("cm");
    let conflicts = &w.plan.conflicts;

    let mut s = if !changed.is_empty() {
        let verb = if dry { "would change" } else { "changed" };
        let line = |f: &String| {
            let mark = if deleted.contains(f) { " (deleted)" } else { "" };
            format!("\n  {f}{mark}")
        };
        format!("{verb}:{}", changed.iter().map(line).collect::<String>())
    } else if installs {
        "agents are set up already".into()
    } else {
        "nothing of lb to take back".into()
    };
    if !conflicts.is_empty() {
        s += "\nleft as it is:";
        for k in conflicts {
            s += &format!("\n  {} ({}): {}", k.path, k.entry, k.reason);
        }
    }
    let mut json = json!({ "changed": changed, "deleted": deleted, "conflicts": conflicts, "dry_run": dry });
    if installs {
        let of = |a: &Client| {
            let mut limits: Vec<String> = a.limitations().iter().map(|l| l.to_string()).collect();
            if owner {
                limits.insert(
                    0,
                    "This memory belongs to cm, which gives it to its agents: the hooks stay silent here.".into(),
                );
            }
            (a.mode(), limits)
        };
        for a in clients {
            let (mode, limits) = of(a);
            s += &format!("\n{}: {mode}", a.name());
            for l in limits {
                s += &format!("\n  - {l}");
            }
        }
        json["agents"] = clients
            .iter()
            .map(|a| {
                json!({
                    "agent": a.key(), "mode": a.mode(), "session_start": true, "before_edit": a.edit_event().is_some(),
                    "mcp": a.has_mcp(), "limitations": of(a).1, "tried": a.tried(),
                })
            })
            .collect();
    }
    o.done(&json, &s);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_block_goes_in_once_and_comes_back_in_place() {
        let once = with_block("# Rules\n\n- be kind\n").unwrap();
        assert!(once.starts_with("# Rules\n\n- be kind\n\n<!-- lorebook:begin -->"));
        assert_eq!(with_block(&once).unwrap(), once);
        let edited = once.replace("## Project memory", "## Old memory") + "\n- more\n";
        let again = with_block(&edited).unwrap();
        assert!(again.contains("## Project memory") && !again.contains("Old memory") && again.ends_with("- more\n"));
        assert_eq!(without_block(&again).unwrap(), "# Rules\n\n- be kind\n\n- more\n");
        assert_eq!(without_block(&with_block("").unwrap()).unwrap(), "");
        for broken in [
            format!("{BEGIN}\n"),
            format!("{END}\n{BEGIN}\n"),
            format!("{once}{once}"),
        ] {
            assert!(with_block(&broken).is_none() && without_block(&broken).is_none());
        }
    }
}
