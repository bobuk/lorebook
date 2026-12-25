//! git, called as a subprocess from an explicit folder (as spruce does). Only plumbing
//! commands with explicit options, so the user's git config does not change the result.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::config::Config;
use crate::gitdir::Layout;
use crate::{Error, Result};

/// The git id of a blob with this text (as `git hash-object`).
pub fn blob_id(text: &str) -> String {
    let mut h = sha1_smol::Sha1::new();
    h.update(format!("blob {}\0", text.len()).as_bytes());
    h.update(text.as_bytes());
    h.digest().to_string()
}

/// One commit of a file's history.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Commit {
    pub id: String,
    pub date: String,
    pub time: i64,
    pub subject: String,
}

/// How this process uses git. The library reads no environment, so the program says it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitSetup {
    /// The git to start.
    pub program: PathBuf,
    /// Whether the files of a plain checkout may answer in place of git: where its git dir is,
    /// its branches and the current one. Not when the environment sends git elsewhere.
    pub read_files: bool,
}

static SETUP: OnceLock<GitSetup> = OnceLock::new();

/// Says once, before the first use, how this process uses git; whether it was the first to say
/// so. Without it git is `git`, and it is asked everything.
pub fn set_up_git(setup: GitSetup) -> bool {
    SETUP.set(setup).is_ok()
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
        if g.layout().is_some() {
            return Some(g);
        }
        g.run(&["rev-parse", "--is-inside-work-tree"])
            .ok()
            .filter(|s| s.trim() == "true")?;
        Some(g)
    }

    fn layout(&self) -> Option<Layout> {
        SETUP
            .get()
            .filter(|s| s.read_files)
            .and_then(|_| Layout::find(&self.dir))
    }

    /// The git dir of this worktree; `None` outside git.
    pub fn git_dir(&self) -> Option<PathBuf> {
        if let Some(l) = self.layout() {
            return Some(l.git_dir);
        }
        let out = self.run(&["rev-parse", "--absolute-git-dir"]).ok()?;
        Some(PathBuf::from(out.trim_end_matches(['\n', '\r'])))
    }

    fn command(&self) -> Command {
        let mut c = Command::new(SETUP.get().map_or(Path::new("git"), |s| &s.program));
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
        if let Some(l) = self.layout() {
            return Ok(l.top);
        }
        Ok(PathBuf::from(self.run(&["rev-parse", "--show-toplevel"])?.trim()))
    }

    /// The current branch; `None` when HEAD is detached.
    pub fn branch(&self) -> Option<String> {
        if let Some(said) = self.layout().and_then(|l| l.branch()) {
            return said;
        }
        self.run(&["symbolic-ref", "--quiet", "--short", "HEAD"])
            .ok()
            .map(|s| s.trim().to_string())
    }

    /// The main line: the configured one, origin/main in a spruce repository, origin's
    /// HEAD, else the first of origin/main, main, origin/master, master that exists.
    pub fn main_ref(&self, configured: Option<&str>) -> Option<String> {
        let layout = self.layout();
        if let Some(c) = configured {
            // It can also be a tag or a commit.
            let there = layout.is_some_and(|l| l.has_branch(c)) || self.has(c);
            return there.then(|| c.to_string());
        }
        let has = |r: &str| layout.as_ref().map_or_else(|| self.has(r), |l| l.has_branch(r));
        let top = layout.as_ref().map_or_else(|| self.toplevel(), |l| Ok(l.top.clone()));
        let spruce = top.is_ok_and(|t| t.join(".spruce/config.toml").exists());
        if spruce && has("origin/main") {
            return Some("origin/main".into());
        }
        let head = match &layout {
            Some(l) => l.origin_head(),
            None => self
                .run(&["symbolic-ref", "--quiet", "--short", "refs/remotes/origin/HEAD"])
                .ok()
                .map(|h| h.trim().to_string()),
        };
        if let Some(h) = head.filter(|h| has(h)) {
            return Some(h);
        }
        ["origin/main", "main", "origin/master", "master"]
            .into_iter()
            .find(|r| has(r))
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

/// The project as the links of a memory see it: the folder of lorebook.toml, the export
/// inside it and git around it. Every git call for links goes through here and is counted.
#[derive(Debug)]
pub struct Checkout {
    pub(crate) dir: PathBuf,
    cfg: Option<Config>,
    /// The export folder relative to `dir`; `None` when it is elsewhere.
    pub(crate) export: Option<String>,
    git: Option<Git>,
    /// `dir` relative to the top of the git checkout, with a closing slash.
    prefix: String,
    /// The commits where a shallow clone ends.
    pub(crate) shallow: BTreeSet<String>,
    calls: AtomicUsize,
    /// See [`Checkout::as_seen`].
    pub(crate) as_seen: bool,
}

/// The files of a checkout now.
#[derive(Debug, Default)]
pub(crate) struct Files {
    pub present: BTreeSet<String>,
    /// In HEAD, not on the disk: removed or moved and not committed.
    pub removed: BTreeSet<String>,
}

/// One line of `git diff-tree --raw`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Raw {
    pub op: char,
    pub score: u8,
    pub old: String,
    pub new: String,
    pub path: String,
    /// Where a rename or a copy went.
    pub to: Option<String>,
}

/// What changed in the checkout: its commit, and files added or removed since.
#[derive(Debug)]
pub struct Changes {
    pub(crate) mark: String,
    removed: BTreeSet<String>,
    /// Every file that is not as in HEAD, relative to the project: first those git knows, then
    /// new ones. Empty outside git.
    pub touched: Vec<String>,
}

/// More sources times targets than this squared, and git does not compare contents.
pub(crate) const RENAME_LIMIT: usize = 1000;

impl Checkout {
    /// The project at a folder; it need not be in git. `cfg` says where the export is.
    pub fn open(dir: &Path, cfg: &Config) -> Checkout {
        let export = cfg.root.trim_start_matches("./").trim_end_matches('/');
        let mut c = Checkout::at(dir, (!export.is_empty() && export != ".").then_some(export));
        c.cfg = Some(cfg.clone());
        c
    }

    /// The project at a folder with its export folder, relative to it.
    pub fn at(dir: &Path, export: Option<&str>) -> Checkout {
        let mut c = Checkout {
            dir: dir.to_path_buf(),
            cfg: None,
            export: export
                .filter(|e| !Path::new(e).is_absolute() && !e.split('/').any(|p| p == ".."))
                .map(String::from),
            git: None,
            prefix: String::new(),
            shallow: BTreeSet::new(),
            calls: AtomicUsize::new(0),
            as_seen: false,
        };
        let git = Git { dir: dir.to_path_buf() };
        let shallow = |common: &Path| -> BTreeSet<String> {
            let text = std::fs::read_to_string(common.join("shallow")).unwrap_or_default();
            text.lines().map(String::from).collect()
        };
        if let Some(l) = git.layout() {
            c.shallow = shallow(&l.common);
            c.prefix = l.prefix;
            c.git = Some(git);
            return c;
        }
        c.calls.fetch_add(1, Ordering::Relaxed);
        let Ok(out) = git.run(&[
            "rev-parse",
            "--is-inside-work-tree",
            "--show-prefix",
            "--path-format=absolute",
            "--git-common-dir",
        ]) else {
            return c;
        };
        let mut lines = out.lines();
        if lines.next() != Some("true") {
            return c;
        }
        c.prefix = lines.next().unwrap_or("").to_string();
        if let Some(common) = lines.next() {
            c.shallow = shallow(Path::new(common));
        }
        c.git = Some(git);
        c
    }

    /// The same checkout for somebody who cannot wait for git: links are as the last
    /// [`Store::refresh_links`](crate::Store::refresh_links) left them, and new ones as they are
    /// written. A file that was renamed since then is not followed.
    pub fn as_seen(mut self) -> Checkout {
        self.as_seen = true;
        self
    }

    pub fn in_git(&self) -> bool {
        self.git.is_some()
    }

    /// How many times git was started through this checkout.
    pub fn git_calls(&self) -> usize {
        self.calls.load(Ordering::Relaxed)
    }

    /// The export file of a record, relative to the project; `None` for one that git does
    /// not have.
    pub(crate) fn file_of(&self, kind: &str, key: &str) -> Option<String> {
        let def = self.cfg.as_ref()?.kinds.get(kind).filter(|d| d.export)?;
        Some(format!(
            "{}/{}/{}",
            self.export.as_ref()?,
            def.folder,
            def.file_name(key)
        ))
    }

    pub(crate) fn file_of_area(&self, key: &str) -> Option<String> {
        Some(format!("{}/{}", self.export.as_ref()?, crate::export::area_path(key)))
    }

    /// Whether a path belongs to the export.
    pub(crate) fn in_export(&self, path: &str) -> bool {
        self.export.as_deref().is_some_and(|e| crate::model::holds(e, path))
    }

    pub(crate) fn exists(&self, path: &str) -> bool {
        self.dir.join(path).exists()
    }

    /// Runs git with an input; its output as bytes made text.
    fn feed(&self, args: &[&str], input: String) -> Result<Vec<u8>> {
        let git = self
            .git
            .as_ref()
            .ok_or_else(|| Error::Rule("not in a git checkout".into()))?;
        self.calls.fetch_add(1, Ordering::Relaxed);
        let mut child = git
            .command()
            // A partial clone must not fetch: lorebook opens no connection.
            .env("GIT_NO_LAZY_FETCH", "1")
            .arg("--literal-pathspecs")
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let mut stdin = child.stdin.take().expect("piped");
        let writer = std::thread::spawn(move || stdin.write_all(input.as_bytes()));
        let out = child.wait_with_output()?;
        writer.join().ok();
        if !out.status.success() {
            return Err(Error::Rule(format!(
                "git {}: {}",
                args[0],
                String::from_utf8_lossy(&out.stderr).trim()
            )));
        }
        Ok(out.stdout)
    }

    fn text(&self, args: &[&str]) -> Result<String> {
        Ok(String::from_utf8_lossy(&self.feed(args, String::new())?).into_owned())
    }

    /// The commit of the checkout and what was added or removed since, in one git call.
    /// Files changed in place move no link; they are only in [`Changes::touched`].
    pub fn changes(&self) -> Result<Changes> {
        let mut c = Changes {
            mark: format!("{}\n{:?}\n", self.export.as_deref().unwrap_or(""), self.shallow),
            removed: BTreeSet::new(),
            touched: Vec::new(),
        };
        if self.git.is_none() {
            for f in self.walk()? {
                c.mark += &f;
                c.mark.push('\n');
            }
            return Ok(c);
        }
        let out = self.text(&[
            "status",
            "--porcelain=v2",
            "--branch",
            "-z",
            "--no-ahead-behind",
            "--untracked-files=all",
            "--no-renames",
            "--ignore-submodules=all",
            "--",
            ".",
        ])?;
        for line in out.split('\0') {
            let fields = match line.chars().next() {
                Some('1') => 9,
                Some('u') => 11,
                Some('?') => 2,
                Some('#') if line.starts_with("# branch.oid ") => {
                    c.mark += line;
                    c.mark.push('\n');
                    continue;
                }
                _ => continue,
            };
            let xy = line.split(' ').nth(1).unwrap_or("");
            let Some(path) = line
                .splitn(fields, ' ')
                .last()
                .and_then(|p| p.strip_prefix(&self.prefix))
            else {
                continue;
            };
            c.touched.push(path.to_string());
            if fields != 9 || xy.contains(['A', 'D']) {
                c.mark += &format!("{} {path}\n", if fields == 2 { "?" } else { xy });
            }
            if fields == 9 && xy.contains('D') {
                c.removed.insert(path.to_string());
            }
        }
        Ok(c)
    }

    /// The files git knows or would take, outside the export; without git, the files on disk.
    pub(crate) fn files(&self, changes: &Changes) -> Result<Files> {
        if self.git.is_none() {
            return Ok(Files {
                present: self.walk()?.into_iter().collect(),
                removed: BTreeSet::new(),
            });
        }
        let out = self.text(&["ls-files", "-z", "-c", "-o", "--exclude-standard"])?;
        let present: BTreeSet<String> = out
            .split('\0')
            .map(|p| p.trim_end_matches('/'))
            .filter(|p| !p.is_empty() && !self.in_export(p))
            .filter(|p| !changes.removed.contains(*p) || self.exists(p))
            .map(String::from)
            .collect();
        Ok(Files {
            removed: changes
                .removed
                .iter()
                .filter(|p| !present.contains(*p))
                .cloned()
                .collect(),
            present,
        })
    }

    fn walk(&self) -> Result<Vec<String>> {
        let mut out = Vec::new();
        let mut folders = vec![self.dir.clone()];
        while let Some(d) = folders.pop() {
            for e in std::fs::read_dir(&d)? {
                let e = e?;
                let name = e.file_name();
                if name == ".git" || name == "target" || name == "node_modules" {
                    continue;
                }
                let path = e.path();
                let Ok(rel) = path.strip_prefix(&self.dir) else {
                    continue;
                };
                let rel = rel.to_string_lossy().replace('\\', "/");
                if self.in_export(&rel) {
                    continue;
                }
                if e.file_type()?.is_dir() {
                    folders.push(path);
                } else {
                    out.push(rel);
                }
            }
        }
        out.sort();
        Ok(out)
    }

    /// Every commit of HEAD with its parents, ancestors first. Empty before the first commit.
    pub(crate) fn commits(&self) -> Result<Vec<(Commit, Vec<String>)>> {
        if self
            .text(&["rev-parse", "--verify", "--quiet", "HEAD^{commit}"])
            .is_err()
        {
            return Ok(Vec::new());
        }
        let out = self.text(&[
            "log",
            "--topo-order",
            "--reverse",
            "--no-show-signature",
            "--no-patch",
            "--no-color",
            "--date=short",
            "--format=%H%x1f%P%x1f%ad%x1f%ct%x1f%s",
            "HEAD",
        ])?;
        Ok(out
            .lines()
            .filter_map(|l| {
                let mut p = l.splitn(5, '\x1f');
                let id = p.next()?.to_string();
                let parents = p
                    .next()?
                    .split(' ')
                    .filter(|p| !p.is_empty())
                    .map(String::from)
                    .collect();
                Some((
                    Commit {
                        id,
                        date: p.next()?.to_string(),
                        time: p.next()?.parse().ok()?,
                        subject: p.next().unwrap_or("").to_string(),
                    },
                    parents,
                ))
            })
            .collect())
    }

    /// The commits of HEAD that changed the export.
    pub(crate) fn export_commits(&self) -> Result<BTreeSet<String>> {
        let Some(export) = &self.export else {
            return Ok(BTreeSet::new());
        };
        let out = self.text(&["rev-list", "--full-history", "HEAD", "--", export])?;
        Ok(out.lines().map(String::from).collect())
    }

    /// What each pair of commit and parent changed (no parent: the whole tree), in one git
    /// call. With `copies` a copy comes back as one, so a rename with two targets shows.
    pub(crate) fn diffs(&self, pairs: &[(&str, Option<&str>)], copies: bool) -> Result<Vec<Vec<Raw>>> {
        if pairs.is_empty() {
            return Ok(Vec::new());
        }
        let mut input = String::new();
        for (c, p) in pairs {
            input += c;
            if let Some(p) = p {
                input.push(' ');
                input += p;
            }
            input.push('\n');
        }
        let limit = format!("-l{RENAME_LIMIT}");
        let out = self.feed(
            &[
                "diff-tree",
                "--stdin",
                "--always",
                "--root",
                "-m",
                "-r",
                "-z",
                "--raw",
                "--no-abbrev",
                "--relative",
                if copies { "-C" } else { "-M" },
                &limit,
            ],
            input,
        )?;
        let out = String::from_utf8_lossy(&out);
        let bad = || Error::Rule("git diff-tree: an output lorebook cannot read".into());
        let mut diffs: Vec<Vec<Raw>> = Vec::new();
        let mut parts = out.split('\0').filter(|p| !p.is_empty());
        while let Some(head) = parts.next() {
            let Some(meta) = head.strip_prefix(':') else {
                diffs.push(Vec::new());
                continue;
            };
            let mut m = meta.split(' ').skip(2);
            let (old, new, op) = (m.next(), m.next(), m.next());
            let (Some(old), Some(new), Some(op)) = (old, new, op) else {
                return Err(bad());
            };
            let kind = op.chars().next().unwrap_or('M');
            diffs.last_mut().ok_or_else(bad)?.push(Raw {
                op: kind,
                score: op[1..].parse().unwrap_or(0),
                old: old.into(),
                new: new.into(),
                path: parts.next().ok_or_else(bad)?.into(),
                to: match kind {
                    'R' | 'C' => Some(parts.next().ok_or_else(bad)?.into()),
                    _ => None,
                },
            });
        }
        if diffs.len() != pairs.len() {
            return Err(bad());
        }
        Ok(diffs)
    }

    /// The blobs of the export at HEAD: path inside the project to blob id.
    pub(crate) fn export_at_head(&self) -> Result<BTreeMap<String, String>> {
        let Some(export) = &self.export else {
            return Ok(BTreeMap::new());
        };
        let out = self.text(&["ls-tree", "-r", "-z", "HEAD", "--", export])?;
        Ok(out
            .split('\0')
            .filter_map(|e| {
                let (meta, path) = e.split_once('\t')?;
                Some((path.to_string(), meta.rsplit(' ').next()?.to_string()))
            })
            .collect())
    }

    /// The texts of blobs, in the same order.
    pub(crate) fn blobs(&self, ids: &[String]) -> Result<Vec<String>> {
        let git = self
            .git
            .as_ref()
            .ok_or_else(|| Error::Rule("not in a git checkout".into()))?;
        if !ids.is_empty() {
            self.calls.fetch_add(1, Ordering::Relaxed);
        }
        git.blobs(ids)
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
