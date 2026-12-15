//! Memory and branches (decisions 16, 23). The export of a branch carries its pending
//! versions: a file that differs from the merge base with main is pending on the branch;
//! a file that main changed since the merge base is behind. Other branches' pending
//! versions are read from git (and from the disk of other worktrees) when asked for.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde::Serialize;

use crate::Result;
use crate::config::Config;
use crate::export::read_files;
use crate::git::{Git, blob_id};
use crate::head::read_record;
use crate::model::Record;

/// One file of a status.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Entry {
    pub path: String,
    pub key: Option<String>,
    pub title: Option<String>,
}

/// The memory of this checkout against main.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Status {
    pub main: Option<String>,
    pub branch: Option<String>,
    /// New on this branch (pending).
    pub added: Vec<Entry>,
    /// Changed on this branch (pending).
    pub changed: Vec<Entry>,
    /// Changed on main since the merge base and not here yet.
    pub behind: Vec<Entry>,
    /// Files with git conflict markers.
    pub conflicted: Vec<String>,
}

/// Whether a text has git conflict markers.
pub fn has_markers(text: &str) -> bool {
    let mut open = false;
    for line in text.lines() {
        if line.starts_with("<<<<<<< ") || line == "<<<<<<<" {
            open = true;
        } else if open && (line.starts_with(">>>>>>> ") || line == ">>>>>>>") {
            return true;
        }
    }
    false
}

fn entry(path: &str, text: Option<&str>) -> Entry {
    let r = text.and_then(|t| read_record(path, t).ok());
    Entry {
        path: path.into(),
        key: r.as_ref().map(|r| r.key.clone()),
        title: r.map(|r| r.title),
    }
}

/// The status of the export folder `folder` (relative to the git folder) whose files are at `root`.
pub fn status(git: &Git, cfg: &Config, folder: &str, root: &Path) -> Result<Status> {
    let files = read_files(root)?;
    let mut st = Status {
        branch: git.branch(),
        main: git.main_ref(cfg.git.main.as_deref()),
        conflicted: files
            .iter()
            .filter(|(_, t)| has_markers(t))
            .map(|(p, _)| p.clone())
            .collect(),
        ..Status::default()
    };
    let Some(main) = st.main.clone() else {
        st.added = files.iter().map(|(p, t)| entry(p, Some(t))).collect();
        return Ok(st);
    };
    let base_tree = match git.merge_base("HEAD", &main) {
        Some(b) => git.tree(&b, folder)?,
        None => BTreeMap::new(),
    };
    let main_tree = git.tree(&main, folder)?;
    for (p, text) in &files {
        match base_tree.get(p) {
            None => st.added.push(entry(p, Some(text))),
            Some(id) if *id != blob_id(text) => st.changed.push(entry(p, Some(text))),
            _ => {}
        }
    }
    for (p, id) in &main_tree {
        let here = files.get(p).map(|t| blob_id(t));
        if base_tree.get(p) != Some(id) && here.as_ref() != Some(id) {
            st.behind.push(Entry {
                path: p.clone(),
                key: None,
                title: None,
            });
        }
    }
    Ok(st)
}

/// A pending version on another branch.
#[derive(Debug, Clone, Serialize)]
pub struct Pending {
    pub branch: String,
    pub path: String,
    pub record: Record,
}

/// The pending versions of the other branches (local, remote-tracking, and the disk of
/// other worktrees): files that differ from their merge base with main and from main.
pub fn others_pending(git: &Git, cfg: &Config, folder: &str) -> Result<Vec<Pending>> {
    let main = git.main_ref(cfg.git.main.as_deref());
    let main_tree = match &main {
        Some(m) => git.tree(m, folder)?,
        None => BTreeMap::new(),
    };
    let mut seen_blobs: BTreeSet<String> = main_tree.values().cloned().collect();
    // This checkout's own files are not "other".
    let here = read_files(&git.dir.join(folder))?;
    seen_blobs.extend(here.values().map(|t| blob_id(t)));
    let mut out = Vec::new();
    let mut texts: Vec<(String, String, String)> = Vec::new(); // (branch, path, text)

    let worktrees = git.worktrees()?;
    let prefix = git.run(&["rev-parse", "--show-prefix"])?.trim().to_string();
    let wt_branches: BTreeSet<String> = worktrees.iter().filter_map(|(_, b)| b.clone()).collect();
    for (path, branch) in &worktrees {
        let name = branch.clone().unwrap_or_else(|| path.display().to_string());
        for (p, t) in read_files(&path.join(&prefix).join(folder))? {
            if seen_blobs.insert(blob_id(&t)) {
                texts.push((name.clone(), p, t));
            }
        }
    }
    let main_root = main
        .as_ref()
        .and_then(|m| git.run(&["rev-parse", &format!("{m}:./{folder}")]).ok());
    for (name, commit) in git.other_branches(main.as_deref())? {
        let short = name.strip_prefix("origin/").unwrap_or(&name).to_string();
        if wt_branches.contains(&name) || wt_branches.contains(&short) {
            continue;
        }
        // A branch this one grew from carries nothing new.
        if git.run(&["merge-base", "--is-ancestor", &commit, "HEAD"]).is_ok() {
            continue;
        }
        let root = git.run(&["rev-parse", &format!("{commit}:./{folder}")]).ok();
        if root.is_none() || root == main_root {
            continue;
        }
        let base_tree = match main.as_ref().and_then(|m| git.merge_base(&commit, m)) {
            Some(b) => git.tree(&b, folder)?,
            None => BTreeMap::new(),
        };
        let tree = git.tree(&commit, folder)?;
        let mut ids = Vec::new();
        let mut paths = Vec::new();
        for (p, id) in tree {
            if base_tree.get(&p) != Some(&id) && seen_blobs.insert(id.clone()) {
                paths.push(p);
                ids.push(id);
            }
        }
        for (p, t) in paths.into_iter().zip(git.blobs(&ids)?) {
            texts.push((short.clone(), p, t));
        }
    }
    for (branch, path, text) in texts {
        if let Ok(record) = read_record(&path, &text)
            && cfg.kinds.contains_key(&record.kind)
        {
            out.push(Pending { branch, path, record });
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    #[test]
    fn markers_are_found() {
        assert!(super::has_markers("a\n<<<<<<< HEAD\nb\n=======\nc\n>>>>>>> main\n"));
        assert!(!super::has_markers("a\n<<<<<<< not closed\n"));
    }
}
