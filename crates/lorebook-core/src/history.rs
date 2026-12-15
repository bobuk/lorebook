//! A record's history and records whose code moved on (decision 17): both read from git.

use std::path::Path;

use serde::Serialize;

use crate::Result;
use crate::git::{Commit, Git};
use crate::head::read_record;
use crate::model::Record;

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

/// A record whose referenced files changed after it, or are gone.
#[derive(Debug, Clone, Serialize)]
pub struct Stale {
    pub key: String,
    pub title: String,
    /// The last commit of the record.
    pub since: Commit,
    /// Referenced files with commits after the record, and the newest of them.
    pub changed: Vec<(String, Commit)>,
    /// Referenced files that are not in the checkout.
    pub missing: Vec<String>,
}

/// The file part of a ref: refs may carry `:line` or `#anchor`.
fn ref_path(r: &str) -> &str {
    let r = r.split('#').next().unwrap_or(r);
    match r.rsplit_once(':') {
        Some((p, l)) if l.chars().all(|c| c.is_ascii_digit() || c == '-') => p,
        _ => r,
    }
}

/// Active records whose refs changed in commits after the record's own last commit.
/// `files` maps each record key to its export path relative to the git folder; `repo` is
/// the folder refs are relative to. Records not committed yet are skipped.
pub fn stale(git: &Git, repo: &Path, records: &[(Record, String)]) -> Result<Vec<Stale>> {
    let mut out = Vec::new();
    for (r, rel) in records {
        if r.refs.is_empty() {
            continue;
        }
        let Some(since) = git.log(std::slice::from_ref(rel), 1)?.into_iter().next() else {
            continue;
        };
        let mut st = Stale {
            key: r.key.clone(),
            title: r.title.clone(),
            since: since.clone(),
            changed: Vec::new(),
            missing: Vec::new(),
        };
        for reference in &r.refs {
            let p = ref_path(reference);
            if p.contains(['*', '?', '[']) {
                continue;
            }
            if !repo.join(p).exists() {
                st.missing.push(p.to_string());
                continue;
            }
            let after = git.run(&[
                "log",
                "-1",
                "--format=%H%x1f%ad%x1f%ct%x1f%s",
                "--date=short",
                &format!("{}..HEAD", since.id),
                "--",
                p,
            ])?;
            let mut f = after.trim().split('\x1f');
            if let (Some(id), Some(date), Some(time), subject) = (f.next(), f.next(), f.next(), f.next()) {
                if id.is_empty() {
                    continue;
                }
                st.changed.push((
                    p.to_string(),
                    Commit {
                        id: id.into(),
                        date: date.into(),
                        time: time.parse().unwrap_or(0),
                        subject: subject.unwrap_or("").into(),
                    },
                ));
            }
        }
        if !st.changed.is_empty() || !st.missing.is_empty() {
            out.push(st);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    #[test]
    fn refs_lose_lines_and_anchors() {
        assert_eq!(super::ref_path("src/a.rs:12-20"), "src/a.rs");
        assert_eq!(super::ref_path("docs/x.md#why"), "docs/x.md");
        assert_eq!(super::ref_path("src/a.rs"), "src/a.rs");
    }
}
