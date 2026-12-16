//! git, called as a subprocess from an explicit folder (as spruce does). Only plumbing
//! commands with explicit options, so the user's git config does not change the result.

use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::{Error, Result};

/// The git id of a blob with this text (as `git hash-object`).
pub fn blob_id(text: &str) -> String {
    let mut h = sha1_smol::Sha1::new();
    h.update(format!("blob {}\0", text.len()).as_bytes());
    h.update(text.as_bytes());
    h.digest().to_string()
}

/// One commit of a file's history.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Commit {
    pub id: String,
    pub date: String,
    pub time: i64,
    pub subject: String,
}

/// A git checkout, seen from the folder of lorebook.toml.
#[derive(Debug, Clone)]
pub struct Git {
    pub dir: PathBuf,
}

impl Git {
    /// The git checkout around a folder; `None` outside git.
    pub fn open(dir: &Path) -> Option<Git> {
        let g = Git { dir: dir.to_path_buf() };
        g.run(&["rev-parse", "--is-inside-work-tree"])
            .ok()
            .filter(|s| s.trim() == "true")?;
        Some(g)
    }

    fn command(&self) -> Command {
        let mut c = Command::new("git");
        c.current_dir(&self.dir)
            .env("GIT_OPTIONAL_LOCKS", "0")
            .args(["-c", "core.quotepath=false"]);
        c
    }

    pub fn run(&self, args: &[&str]) -> Result<String> {
        let out = self.command().args(args).output()?;
        if !out.status.success() {
            return Err(Error::Rule(format!(
                "git {}: {}",
                args.join(" "),
                String::from_utf8_lossy(&out.stderr).trim()
            )));
        }
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    }

    /// Whether a revision exists.
    pub fn has(&self, rev: &str) -> bool {
        self.run(&["rev-parse", "--verify", "--quiet", &format!("{rev}^{{commit}}")])
            .is_ok()
    }

    pub fn toplevel(&self) -> Result<PathBuf> {
        Ok(PathBuf::from(self.run(&["rev-parse", "--show-toplevel"])?.trim()))
    }

    /// The current branch; `None` when HEAD is detached.
    pub fn branch(&self) -> Option<String> {
        self.run(&["symbolic-ref", "--quiet", "--short", "HEAD"])
            .ok()
            .map(|s| s.trim().to_string())
    }

    /// The main line: the configured one, origin/main in a spruce repository, origin's
    /// HEAD, else the first of origin/main, main, origin/master, master that exists.
    pub fn main_ref(&self, configured: Option<&str>) -> Option<String> {
        if let Some(c) = configured {
            return self.has(c).then(|| c.to_string());
        }
        let spruce = self
            .toplevel()
            .map(|t| t.join(".spruce/config.toml").exists())
            .unwrap_or(false);
        if spruce && self.has("origin/main") {
            return Some("origin/main".into());
        }
        if let Ok(h) = self.run(&["symbolic-ref", "--quiet", "--short", "refs/remotes/origin/HEAD"]) {
            let h = h.trim().to_string();
            if self.has(&h) {
                return Some(h);
            }
        }
        ["origin/main", "main", "origin/master", "master"]
            .into_iter()
            .find(|r| self.has(r))
            .map(String::from)
    }

    pub fn merge_base(&self, a: &str, b: &str) -> Option<String> {
        self.run(&["merge-base", a, b]).ok().map(|s| s.trim().to_string())
    }

    /// The blobs under a folder (relative to `self.dir`) at a revision: path under the
    /// folder → blob id. Empty when the folder is not there.
    pub fn tree(&self, rev: &str, folder: &str) -> Result<BTreeMap<String, String>> {
        let out = self.run(&["ls-tree", "-r", "-z", rev, "--", folder])?;
        let prefix = format!("{}/", folder.trim_end_matches('/'));
        let mut files = BTreeMap::new();
        for entry in out.split('\0').filter(|e| !e.is_empty()) {
            let Some((meta, path)) = entry.split_once('\t') else {
                continue;
            };
            let mut m = meta.split(' ');
            let (_, kind, id) = (m.next(), m.next(), m.next());
            if kind != Some("blob") || !path.ends_with(".md") {
                continue;
            }
            if let (Some(rel), Some(id)) = (path.strip_prefix(&prefix), id) {
                files.insert(rel.to_string(), id.to_string());
            }
        }
        Ok(files)
    }

    /// The texts of blobs, in the same order (`git cat-file --batch`).
    pub fn blobs(&self, ids: &[String]) -> Result<Vec<String>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let mut child = self
            .command()
            .args(["cat-file", "--batch"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let mut stdin = child.stdin.take().expect("piped");
        let input: String = ids.iter().map(|i| format!("{i}\n")).collect();
        let writer = std::thread::spawn(move || stdin.write_all(input.as_bytes()));
        let out = child.wait_with_output()?;
        writer.join().ok();
        let mut texts = Vec::new();
        let mut rest: &[u8] = &out.stdout;
        for id in ids {
            let nl = rest
                .iter()
                .position(|&b| b == b'\n')
                .ok_or_else(|| Error::Rule(format!("git cat-file: no {id}")))?;
            let header = String::from_utf8_lossy(&rest[..nl]).to_string();
            let size: usize = header
                .rsplit(' ')
                .next()
                .and_then(|s| s.parse().ok())
                .ok_or_else(|| Error::Rule(format!("git cat-file: {header}")))?;
            let body = &rest[nl + 1..nl + 1 + size];
            texts.push(String::from_utf8_lossy(body).into_owned());
            rest = &rest[(nl + 2 + size).min(rest.len())..];
        }
        Ok(texts)
    }

    /// The commits that touched some paths, newest first (`log -- paths`); `limit` 0 is all.
    pub fn log(&self, paths: &[String], limit: usize) -> Result<Vec<Commit>> {
        let mut args: Vec<String> = vec![
            "log".into(),
            "--format=%H%x1f%ad%x1f%ct%x1f%s".into(),
            "--date=short".into(),
            "--no-color".into(),
        ];
        if limit > 0 {
            args.push(format!("-{limit}"));
        }
        args.push("--".into());
        args.extend(paths.iter().cloned());
        let a: Vec<&str> = args.iter().map(String::as_str).collect();
        let out = self.run(&a)?;
        Ok(out
            .lines()
            .filter_map(|l| {
                let mut p = l.split('\x1f');
                Some(Commit {
                    id: p.next()?.to_string(),
                    date: p.next()?.to_string(),
                    time: p.next()?.parse().ok()?,
                    subject: p.next().unwrap_or("").to_string(),
                })
            })
            .collect())
    }

    /// The text of a file at a revision.
    pub fn show(&self, rev: &str, path: &str) -> Result<String> {
        self.run(&["show", &format!("{rev}:./{path}")])
    }

    /// Branches other than the current one and main, local and remote-tracking:
    /// (name, commit).
    pub fn other_branches(&self, main: Option<&str>) -> Result<Vec<(String, String)>> {
        let cur = self.branch();
        let out = self.run(&[
            "for-each-ref",
            "--format=%(refname:short)%09%(objectname)",
            "refs/heads",
            "refs/remotes",
        ])?;
        Ok(out
            .lines()
            .filter_map(|l| l.split_once('\t'))
            .filter(|(n, _)| {
                Some(*n) != main && Some(*n) != cur.as_deref() && !n.ends_with("/HEAD") && *n != "origin" && {
                    // origin/<current branch> is this branch too
                    cur.as_deref().is_none_or(|c| n.strip_prefix("origin/") != Some(c))
                }
            })
            .map(|(n, c)| (n.to_string(), c.to_string()))
            .collect())
    }

    /// The other worktrees of this clone: (folder, branch).
    pub fn worktrees(&self) -> Result<Vec<(PathBuf, Option<String>)>> {
        let out = self.run(&["worktree", "list", "--porcelain"])?;
        let here = self.toplevel()?;
        let mut list = Vec::new();
        let mut path: Option<PathBuf> = None;
        for line in out.lines().chain(std::iter::once("")) {
            if let Some(p) = line.strip_prefix("worktree ") {
                path = Some(PathBuf::from(p));
            } else if let Some(b) = line.strip_prefix("branch ") {
                if let Some(p) = &path {
                    list.push((p.clone(), Some(b.trim_start_matches("refs/heads/").to_string())));
                    path = None;
                }
            } else if line.is_empty()
                && let Some(p) = path.take()
            {
                list.push((p, None));
            }
        }
        Ok(list.into_iter().filter(|(p, _)| p != &here).collect())
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn blob_ids_are_git_ids() {
        // `printf 'hello\n' | git hash-object --stdin`
        assert_eq!(super::blob_id("hello\n"), "ce013625030ba8dba906f756967f9e9ca394464a");
    }
}
