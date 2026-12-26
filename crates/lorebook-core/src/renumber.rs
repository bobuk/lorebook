//! Renumbering (decision 16): two branches that each added a record take the same next
//! number. The one that lands second moves its record to the next free number and
//! rewrites its own references to it. Main's record keeps the number.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde::Serialize;

use crate::branch::has_markers;
use crate::config::{Config, Template};
use crate::export::{read_files, record_path};
use crate::git::{Git, blob_id};
use crate::head::{read_record, write_record};
use crate::model::Record;
use crate::{Error, Result};

/// One record moved to a new number.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Move {
    pub from: String,
    pub to: String,
    pub title: String,
}

/// The kind and number of a record file, from its path.
pub fn number_of_path(cfg: &Config, path: &str) -> Option<(String, u64)> {
    let (folder, name) = path.split_once('/')?;
    let kind = cfg.kind_of_folder(folder)?;
    let def = cfg.kind(kind).ok()?;
    if !def.numbered() {
        return None;
    }
    let value = match &def.file {
        None => def.key_template().value_of(name.strip_suffix(".md")?)?.to_string(),
        Some(f) => Template::parse(f).ok()?.value_of(name)?.to_string(),
    };
    Some((kind.to_string(), value.parse().ok()?))
}

/// Rewrites the numbers of one kind in prose: "decision 40", "decisions 39, 40 and 41".
pub fn rewrite_prose(text: &str, word: &str, map: &BTreeMap<u64, u64>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(word) {
        let before_ok = rest[..at].chars().next_back().is_none_or(|c| !c.is_alphanumeric());
        out.push_str(&rest[..at + word.len()]);
        rest = &rest[at + word.len()..];
        if !before_ok {
            continue;
        }
        if let Some(r) = rest.strip_prefix('s') {
            out.push('s');
            rest = r;
        }
        // A list of numbers: " N", ", N", " and N".
        loop {
            let sep = [", ", " and ", ",", " "]
                .into_iter()
                .find(|s| rest.starts_with(s) && rest[s.len()..].starts_with(|c: char| c.is_ascii_digit()));
            let Some(sep) = sep else { break };
            let digits = rest[sep.len()..].chars().take_while(char::is_ascii_digit).count();
            let num = &rest[sep.len()..sep.len() + digits];
            let after = &rest[sep.len() + digits..];
            if after.starts_with(|c: char| c.is_alphanumeric()) {
                break;
            }
            out.push_str(sep);
            match num.parse::<u64>().ok().and_then(|n| map.get(&n)) {
                Some(new) => out.push_str(&new.to_string()),
                None => out.push_str(num),
            }
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

/// Rewrites whole keys (`d-0040`), not parts of longer words.
pub fn rewrite_keys(text: &str, keys: &BTreeMap<String, String>) -> String {
    let mut out = text.to_string();
    for (from, to) in keys {
        let mut res = String::with_capacity(out.len());
        let mut rest = out.as_str();
        while let Some(at) = rest.find(from.as_str()) {
            let before = rest[..at].chars().next_back();
            let after = rest[at + from.len()..].chars().next();
            let word = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '-' || c == '_');
            res.push_str(&rest[..at]);
            res.push_str(if word(before) || word(after) { from } else { to });
            rest = &rest[at + from.len()..];
        }
        res.push_str(rest);
        out = res;
    }
    out
}

/// A new record that got its number: its draft key and the key it has now.
pub(crate) struct Numbered {
    pub kind: String,
    pub from: String,
    pub to: String,
    pub number: i64,
}

/// Rewrites the draft keys of records that got their numbers: "(decision new-foo)" becomes
/// "(decision 98)", which [`crate::cited_numbers`] reads, any other `new-foo` becomes `d-0098`.
/// Longer words, paths, addresses and keys of other memories (`port:new-foo`) stay.
pub(crate) fn rewrite_drafts(text: &str, numbered: &[Numbered]) -> String {
    let mut hits: BTreeMap<usize, &Numbered> = BTreeMap::new();
    for n in numbered {
        for (at, _) in text.match_indices(n.from.as_str()) {
            if stands_alone(&text[..at], &text[at + n.from.len()..]) {
                hits.insert(at, n);
            }
        }
    }
    let mut out = String::with_capacity(text.len());
    let mut done = 0;
    for (at, n) in hits {
        out.push_str(&text[done..at]);
        if is_cited(&text[..at], &n.kind) {
            out.push_str(&n.number.to_string());
        } else {
            out.push_str(&n.to);
        }
        done = at + n.from.len();
    }
    out.push_str(&text[done..]);
    out
}

/// Whether what is between two texts is a key by itself, as `lb view` tells it: no part of a
/// longer word, a path or an address. A `_` around it is emphasis.
fn stands_alone(before: &str, after: &str) -> bool {
    let word = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
    let mut b = before.chars().rev();
    let mut a = after.chars();
    let starts = match b.next() {
        Some('_') => !word(b.next()),
        c => !word(c) && !c.is_some_and(|c| ":/.\\@-".contains(c)),
    };
    let ends = match a.next() {
        Some('_' | '.' | ':') => !word(a.next()),
        c => !word(c) && !c.is_some_and(|c| "/@-".contains(c)),
    };
    starts && ends
}

/// Whether a text ends where a number of the kind is read: after "decision " or inside a list
/// such as "decisions 39, new-foo and ", whose draft keys may get their numbers later.
fn is_cited(before: &str, kind: &str) -> bool {
    let mut rest = before;
    loop {
        let word = rest
            .strip_suffix(' ')
            .and_then(|r| r.strip_suffix(kind).or_else(|| r.strip_suffix('s')?.strip_suffix(kind)));
        if let Some(b) = word {
            return !b.chars().next_back().is_some_and(char::is_alphanumeric);
        }
        let Some(list) = [", ", " and ", ",", " "].iter().find_map(|sep| rest.strip_suffix(sep)) else {
            return false;
        };
        rest = list.trim_end_matches(|c: char| c.is_alphanumeric() || c == '-' || c == '_');
        let item = &list[rest.len()..];
        let number = item.starts_with(|c: char| c.is_ascii_digit()) && !item.contains(char::is_alphabetic);
        if !number && !item.starts_with("new-") {
            return false;
        }
    }
}

/// The records a renumbering moved: old key to new key, and old number to new number by kind.
pub(crate) struct Moved {
    keys: BTreeMap<String, String>,
    numbers: BTreeMap<String, BTreeMap<u64, u64>>,
}

impl Moved {
    pub(crate) fn new(cfg: &Config, moves: &[Move]) -> Moved {
        let mut numbers: BTreeMap<String, BTreeMap<u64, u64>> = BTreeMap::new();
        for m in moves {
            for (kind, def) in cfg.kinds.iter().filter(|(_, d)| d.numbered()) {
                let t = def.key_template();
                let number = |k: &str| t.value_of(k).and_then(|v| v.parse::<u64>().ok());
                if let (Some(from), Some(to)) = (number(&m.from), number(&m.to)) {
                    numbers.entry(kind.clone()).or_default().insert(from, to);
                }
            }
        }
        Moved {
            keys: moves.iter().map(|m| (m.from.clone(), m.to.clone())).collect(),
            numbers,
        }
    }

    /// Where the record of a key is now.
    pub(crate) fn key(&self, key: &str) -> String {
        self.keys.get(key).cloned().unwrap_or_else(|| key.into())
    }

    /// A text with the keys and the numbers of moved records rewritten.
    pub(crate) fn prose(&self, text: &str) -> String {
        let mut out = rewrite_keys(text, &self.keys);
        for (kind, map) in &self.numbers {
            out = rewrite_prose(&out, kind, map);
        }
        out
    }

    /// Rewrites every reference of a record to moved records; the sides of a conflict too.
    pub(crate) fn rewrite(&self, r: &mut Record) {
        for k in r.replaces.iter_mut().chain(&mut r.why).chain(&mut r.replaced_by) {
            *k = self.key(k);
        }
        r.body = self.prose(&r.body);
        r.short = self.prose(&r.short);
        crate::conflict::follow(r, self);
    }
}

/// This branch's last commit and text of a file before a pull left conflict markers in it.
fn ours_before_markers(git: &Git, rel: &str) -> Result<(String, String)> {
    let commits = git.run(&["log", "--first-parent", "--format=%H", "HEAD", "--", rel])?;
    for c in commits.lines() {
        if let Ok(t) = git.show(c, rel)
            && !has_markers(&t)
        {
            return Ok((c.to_string(), t));
        }
    }
    Err(Error::Rule(format!(
        "{rel}: no version of this branch without conflict markers"
    )))
}

/// Moves this branch's new records off the numbers main has taken. `folder` is the export
/// folder relative to the git folder, `root` the same folder on disk. With `dry` nothing
/// is written. Conflicts that are never exported are only in the store: a caller that has
/// some moves them with [`crate::Store::follow_moves`] before the next sync.
pub fn renumber(git: &Git, cfg: &Config, folder: &str, root: &Path, dry: bool) -> Result<Vec<Move>> {
    let Some(main) = git.main_ref(cfg.git.main.as_deref()) else {
        return Ok(Vec::new());
    };
    let main_tree = git.tree(&main, folder)?;
    let base_tree = match git.merge_base("HEAD", &main) {
        Some(b) => git.tree(&b, folder)?,
        None => BTreeMap::new(),
    };
    let mut files = read_files(root)?;
    let rel = |p: &str| format!("{}/{p}", folder.trim_end_matches('/'));

    // Our records whose number main has taken, and main's text for their paths.
    let mut ours: Vec<(String, Record)> = Vec::new();
    let mut theirs: BTreeMap<String, String> = BTreeMap::new();
    for (p, text) in &files {
        if number_of_path(cfg, p).is_none() {
            continue;
        }
        let Some(main_id) = main_tree.get(p) else { continue };
        // Whether this branch added the file: against the merge base of the time before
        // the pull when the pull left markers.
        let (mine, added) = if has_markers(text) {
            let (commit, mine) = ours_before_markers(git, &rel(p))?;
            let before = match git.merge_base(&commit, &main) {
                Some(b) => git.tree(&b, folder)?,
                None => BTreeMap::new(),
            };
            (mine, !before.contains_key(p))
        } else {
            (text.clone(), !base_tree.contains_key(p))
        };
        // A record both sides changed is a conflict for a person, not a new number.
        if !added || blob_id(&mine) == *main_id {
            continue;
        }
        let main_text = git.blobs(std::slice::from_ref(main_id))?.remove(0);
        ours.push((p.clone(), read_record(p, &mine)?));
        theirs.insert(p.clone(), main_text);
    }
    if ours.is_empty() {
        return Ok(Vec::new());
    }

    // Free numbers: past every number main or this checkout uses.
    let mut taken: BTreeMap<String, BTreeSet<u64>> = BTreeMap::new();
    for p in main_tree.keys().chain(files.keys()) {
        if let Some((k, n)) = number_of_path(cfg, p) {
            taken.entry(k).or_default().insert(n);
        }
    }
    ours.sort_by_key(|(_, r)| (r.kind.clone(), r.number));
    let mut moves = Vec::new();
    let mut next_of = BTreeMap::new();
    for (_, r) in &ours {
        let set = taken.entry(r.kind.clone()).or_default();
        let next = set.iter().next_back().copied().unwrap_or(0) + 1;
        set.insert(next);
        let def = cfg.kind(&r.kind)?;
        let to = def.key_template().render(&next.to_string());
        next_of.insert(r.key.clone(), next);
        moves.push(Move {
            from: r.key.clone(),
            to,
            title: r.title.clone(),
        });
    }
    if dry {
        return Ok(moves);
    }

    let moved = Moved::new(cfg, &moves);
    // Main's records keep their paths; ours move; every file this branch changed is rewritten.
    for (p, t) in &theirs {
        files.insert(p.clone(), t.clone());
    }
    let mut writes: BTreeMap<String, String> = theirs.clone();
    for (_, mut r) in ours {
        r.number = Some(next_of[&r.key] as i64);
        r.key = moved.key(&r.key);
        moved.rewrite(&mut r);
        r.version = r.content_version();
        let path = record_path(cfg, &r)?;
        let text = write_record(&r);
        files.insert(path.clone(), text.clone());
        writes.insert(path, text);
    }
    for (p, text) in &files {
        if writes.contains_key(p)
            || base_tree.get(p) == Some(&blob_id(text))
            || main_tree.get(p) == Some(&blob_id(text))
        {
            continue;
        }
        let Ok(mut r) = read_record(p, text) else { continue };
        let before = write_record(&r);
        moved.rewrite(&mut r);
        if write_record(&r) != before {
            r.version = r.content_version();
            writes.insert(p.clone(), write_record(&r));
        }
    }
    for (p, t) in writes {
        let path = root.join(&p);
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d)?;
        }
        std::fs::write(path, t)?;
    }
    Ok(moves)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prose_numbers_are_rewritten() {
        let map = BTreeMap::from([(40, 42), (41, 43)]);
        assert_eq!(
            rewrite_prose(
                "See decision 40; decisions 39, 40 and 41. (decision 400) indecision 40",
                "decision",
                &map
            ),
            "See decision 42; decisions 39, 42 and 43. (decision 400) indecision 40"
        );
    }

    #[test]
    fn draft_keys_become_numbers_and_keys() {
        let n = |kind: &str, from: &str, to: &str, number| Numbered {
            kind: kind.into(),
            from: from.into(),
            to: to.into(),
            number,
        };
        let numbered = [
            n("decision", "new-foo", "d-0098", 98),
            n("decision", "new-foo-bar", "d-0099", 99),
            n("lesson", "new-lesson-foo", "lesson-7", 7),
        ];
        for (text, want) in [
            ("(decision new-foo)", "(decision 98)"),
            ("(decisions 39, new-foo and new-foo-bar)", "(decisions 39, 98 and 99)"),
            (
                "(decisions 38-41, new-later, new-foo)",
                "(decisions 38-41, new-later, 98)",
            ),
            ("(decisions d-0039, new-foo)", "(decisions d-0039, d-0098)"),
            ("indecision new-foo", "indecision d-0098"),
            ("this decision and new-foo", "this decision and d-0098"),
            ("(lesson new-lesson-foo)", "(lesson 7)"),
            ("decision new-lesson-foo", "decision lesson-7"),
            (
                "new-foo: `new-foo`, _new-foo_, [[new-foo]].",
                "d-0098: `d-0098`, _d-0098_, [[d-0098]].",
            ),
            ("Решение new-foo, «new-foo»", "Решение d-0098, «d-0098»"),
        ] {
            assert_eq!(rewrite_drafts(text, &numbered), want);
        }
        for text in [
            "renew-foo new-foo-baz new-foo_x new-foonew-foo",
            "drafts/new-foo.md new-foo.md https://a.b/new-foo port:new-foo",
        ] {
            assert_eq!(rewrite_drafts(text, &numbered), text);
        }
    }

    #[test]
    fn whole_keys_are_rewritten() {
        let keys = BTreeMap::from([("d-0040".to_string(), "d-0042".to_string())]);
        assert_eq!(
            rewrite_keys("d-0040, d-00401, xd-0040 and [d-0040]", &keys),
            "d-0042, d-00401, xd-0040 and [d-0042]"
        );
    }
}
