//! What the files of a git checkout say without git: where its git dir is, the branch, and
//! which branches there are. Starting git costs 10 ms and on a busy Mac 100, and a hook has 200
//! for everything.
//!
//! Only the plain cases are read here. Whatever is unusual (another owner, a bare repository, a
//! config that moves the work tree or includes another file, refs kept in another format)
//! gives `None`, and then git is asked: it knows its own rules.

use std::path::{Component, Path, PathBuf};

/// The checkout around a folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Layout {
    /// The top of the work tree, without links.
    pub top: PathBuf,
    /// The git dir of this worktree.
    pub git_dir: PathBuf,
    /// The git dir that all worktrees share.
    pub common: PathBuf,
    /// The folder relative to `top`, with a closing slash; empty at the top.
    pub prefix: String,
}

impl Layout {
    /// `None` when there is no checkout, and when only git can say.
    pub fn find(dir: &Path) -> Option<Layout> {
        let dir = dir.canonicalize().ok()?;
        if dir.components().any(|c| c == Component::Normal(".git".as_ref())) {
            return None;
        }
        // Git looks at every folder on the way: one can be a bare repository itself.
        let bare = |a: &Path| a.join("HEAD").is_file() && a.join("objects").is_dir();
        let top = dir.ancestors().find(|a| a.join(".git").exists() || bare(a))?;
        let entry = top.join(".git");
        let git_dir = if entry.is_dir() {
            entry.canonicalize().ok()?
        } else {
            let text = std::fs::read_to_string(&entry).ok()?;
            let to = text.strip_prefix("gitdir: ")?.trim_end_matches(['\n', '\r']);
            top.join(to).canonicalize().ok()?
        };
        let common = match std::fs::read_to_string(git_dir.join("commondir")) {
            Ok(to) => git_dir.join(to.trim_end()).canonicalize().ok()?,
            Err(_) => git_dir.clone(),
        };
        let whole = git_dir.join("HEAD").is_file() && common.join("objects").is_dir() && common.join("refs").is_dir();
        if !whole || !trusted(&dir, &[top, &entry, &git_dir]) {
            return None;
        }
        let config = std::fs::read_to_string(common.join("config")).ok()?;
        let own = std::fs::read_to_string(git_dir.join("config.worktree")).unwrap_or_default();
        if !(plain(&config) && plain(&own)) {
            return None;
        }
        let rel = dir.strip_prefix(top).ok()?.to_str()?;
        // Git may write such a name in another form (core.precomposeUnicode).
        if !rel.is_ascii() {
            return None;
        }
        let prefix = if rel.is_empty() {
            String::new()
        } else {
            format!("{rel}/")
        };
        Some(Layout {
            top: top.to_path_buf(),
            git_dir,
            common,
            prefix,
        })
    }

    /// The current branch, `Some(None)` when HEAD is detached; `None` when only git can say.
    pub fn branch(&self) -> Option<Option<String>> {
        let file = self.git_dir.join("HEAD");
        if file.is_symlink() {
            return None;
        }
        let head = std::fs::read_to_string(file).ok()?;
        match head.trim_end().strip_prefix("ref: ") {
            Some(r) => r.strip_prefix("refs/heads/").map(|b| Some(b.to_string())),
            None => Some(None),
        }
    }

    /// Whether a branch is there, a local one or one of a remote (`origin/main`).
    pub fn has_branch(&self, name: &str) -> bool {
        // A name comes from the configuration: it must not lead out of the refs.
        if name.is_empty() || name.split('/').any(|p| matches!(p, "" | "." | "..")) {
            return false;
        }
        let refs = [format!("refs/heads/{name}"), format!("refs/remotes/{name}")];
        if refs.iter().any(|r| self.common.join(r).is_file()) {
            return true;
        }
        let packed = std::fs::read_to_string(self.common.join("packed-refs")).unwrap_or_default();
        packed
            .lines()
            .filter_map(|l| l.split_once(' '))
            .any(|(_, r)| refs.iter().any(|x| x == r))
    }

    /// The branch origin's HEAD names, as `origin/main`.
    pub fn origin_head(&self) -> Option<String> {
        let head = std::fs::read_to_string(self.common.join("refs/remotes/origin/HEAD")).ok()?;
        let to = head.trim_end().strip_prefix("ref: refs/remotes/")?;
        Some(to.to_string())
    }
}

/// Whether a config leaves the work tree and the refs where they are by default.
fn plain(config: &str) -> bool {
    config.lines().all(|l| {
        let l = l.trim().to_ascii_lowercase();
        let (key, value) = l
            .split_once('=')
            .map_or((l.as_str(), ""), |(k, v)| (k.trim(), v.trim()));
        match key {
            "bare" => value == "false",
            "worktree" | "refstorage" => false,
            // Also a key on the line of its section.
            _ if key.starts_with('[') => !key.starts_with("[include") && key.ends_with(']') && value.is_empty(),
            _ => true,
        }
    })
}

/// Git refuses a repository of another user, and looks for one on the same disk only.
#[cfg(unix)]
fn trusted(dir: &Path, all: &[&Path]) -> bool {
    use std::os::unix::fs::MetadataExt as _;
    let me = rustix::process::geteuid().as_raw();
    let Ok(here) = dir.metadata() else {
        return false;
    };
    let mine = |p: &&Path| p.metadata().is_ok_and(|m| m.uid() == me);
    all.iter().all(mine) && all[0].metadata().is_ok_and(|m| m.dev() == here.dev())
}

#[cfg(not(unix))]
fn trusted(_: &Path, _: &[&Path]) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Git;

    fn git(dir: &Path, args: &[&str]) {
        let who = [
            "user.name=Ann",
            "user.email=ann@example.com",
            "init.defaultBranch=main",
            "commit.gpgsign=false",
        ];
        let g = Git { dir: dir.to_path_buf() };
        let args = who.iter().flat_map(|w| ["-c", w]).chain(args.iter().copied());
        g.run(&args.collect::<Vec<_>>()).unwrap();
    }

    /// Everything the files say is what git says.
    fn same(dir: &Path) -> Layout {
        let l = Layout::find(dir).unwrap_or_else(|| panic!("{}", dir.display()));
        let g = Git { dir: dir.to_path_buf() };
        let ask = |args: &[&str]| g.run(args).map(|s| s.trim_end().to_string());
        let path = |p: &Path| p.to_string_lossy().into_owned();
        assert_eq!(ask(&["rev-parse", "--show-toplevel"]).unwrap(), path(&l.top));
        assert_eq!(ask(&["rev-parse", "--absolute-git-dir"]).unwrap(), path(&l.git_dir));
        let common = ask(&["rev-parse", "--path-format=absolute", "--git-common-dir"]);
        assert_eq!(common.unwrap(), path(&l.common));
        assert_eq!(ask(&["rev-parse", "--show-prefix"]).unwrap(), l.prefix);
        assert_eq!(
            ask(&["symbolic-ref", "--quiet", "--short", "HEAD"]).ok(),
            l.branch().unwrap()
        );
        for b in ["main", "topic/a", "origin/main", "origin/none", "none"] {
            assert_eq!(g.has(b), l.has_branch(b), "{b}");
        }
        let head = ask(&["symbolic-ref", "--quiet", "--short", "refs/remotes/origin/HEAD"]);
        // Newer git shortens it to `origin`.
        assert_eq!(head.is_ok(), l.origin_head().is_some());
        l
    }

    #[test]
    fn the_files_say_what_git_says() {
        let t = tempfile::tempdir().unwrap();
        let from = t.path().join("from");
        std::fs::create_dir_all(from.join("a/b")).unwrap();
        git(&from, &["init", "-q"]);
        // Before the first commit.
        assert_eq!(same(&from).branch(), Some(Some("main".into())));
        std::fs::write(from.join("a/b/c.txt"), "c\n").unwrap();
        git(&from, &["add", "-A"]);
        git(&from, &["commit", "-q", "-m", "one"]);
        git(&from, &["branch", "topic/a"]);
        assert_eq!(same(&from.join("a/b")).prefix, "a/b/");
        git(&from, &["pack-refs", "--all"]);
        same(&from);
        git(&from, &["checkout", "-q", "--detach"]);
        assert_eq!(same(&from).branch(), Some(None));

        // A worktree, also of a repository with a config for each.
        git(&from, &["worktree", "add", "-q", "../tree", "topic/a"]);
        let tree = same(&t.path().join("tree/a"));
        assert_ne!(tree.git_dir, tree.common);
        git(&from, &["config", "extensions.worktreeConfig", "true"]);
        git(&from, &["config", "--worktree", "core.logAllRefUpdates", "true"]);
        same(&from);
        same(&t.path().join("tree"));

        git(t.path(), &["clone", "-q", "-b", "main", "from", "clone"]);
        let clone = same(&t.path().join("clone"));
        assert!(clone.has_branch("origin/topic/a"));
        assert!(!clone.has_branch("../heads/main"));
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(t.path().join("clone"), t.path().join("link")).unwrap();
            assert_eq!(same(&t.path().join("link/a")).top, clone.top);
        }
    }

    #[test]
    fn what_is_unusual_is_left_to_git() {
        let t = tempfile::tempdir().unwrap();
        assert_eq!(Layout::find(t.path()), None);
        git(t.path(), &["init", "-q"]);
        assert!(Layout::find(t.path()).is_some());
        assert_eq!(Layout::find(&t.path().join(".git/refs")), None);
        assert_eq!(Layout::find(&t.path().join("not-there")), None);
        for (key, value) in [
            ("core.bare", "true"),
            ("core.worktree", "/elsewhere"),
            ("include.path", "other"),
            ("includeIf.onbranch:x.path", "other"),
            ("extensions.refStorage", "reftable"),
        ] {
            let file = t.path().join(".git/config");
            let before = std::fs::read_to_string(&file).unwrap();
            git(t.path(), &["config", key, value]);
            assert_eq!(Layout::find(t.path()), None, "{key}");
            std::fs::write(&file, before).unwrap();
        }
        assert!(!plain("[core] bare = true\n") && !plain("[core]\n\tBare\n"));
        // A .git that is none, and a bare repository.
        let broken = t.path().join("broken");
        std::fs::create_dir_all(broken.join(".git")).unwrap();
        assert_eq!(Layout::find(&broken), None);
        git(t.path(), &["init", "-q", "--bare", "bare.git"]);
        assert_eq!(Layout::find(&t.path().join("bare.git/refs")), None);
    }
}
