//! Where the memory is: lorebook.toml found by walking up (decision 26), the export root,
//! and the store file.

use std::path::{Component, Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use lorebook_core::{Config, Git, GitSetup, Reader, Store, Volume};
use sha2::{Digest, Sha256};

pub const CONFIG: &str = "lorebook.toml";

/// An open memory.
pub struct Ctx {
    /// The folder of lorebook.toml.
    pub repo: PathBuf,
    pub cfg: Config,
    /// The export root.
    pub root: PathBuf,
    pub store: Store,
}

/// The folder to start from: -C or the current one.
pub fn start(dir: Option<&Path>) -> Result<PathBuf> {
    let cwd = std::env::current_dir()?;
    Ok(match dir {
        Some(d) => cwd.join(d),
        None => cwd,
    })
}

/// The nearest folder at or above `from` with lorebook.toml.
pub fn find(from: &Path) -> Option<PathBuf> {
    from.ancestors()
        .find(|d| d.join(CONFIG).is_file())
        .map(Path::to_path_buf)
}

/// Says how this process uses git, from its environment.
pub fn set_up_git() {
    // What sends git to another repository or changes how it looks for one.
    const ELSEWHERE: [&str; 6] = [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_COMMON_DIR",
        "GIT_NAMESPACE",
        "GIT_CEILING_DIRECTORIES",
        "GIT_CONFIG_COUNT",
    ];
    lorebook_core::set_up_git(GitSetup {
        program: git_program(),
        read_files: ELSEWHERE.iter().all(|v| std::env::var_os(v).is_none()),
    });
}

/// The git to start: the first in PATH. On macOS /usr/bin/git is no git: it looks for the
/// developer tools each time, which takes from 30 ms to a second, and starts the git there. When
/// it is the first, that git is taken at once.
fn git_program() -> PathBuf {
    #[cfg(target_os = "macos")]
    {
        let path = std::env::var_os("PATH").unwrap_or_default();
        let first = std::env::split_paths(&path)
            .map(|d| d.join("git"))
            .find(|g| g.is_file());
        if first.as_deref() == Some(Path::new("/usr/bin/git")) {
            // The order of xcode-select(1).
            let tools: Vec<PathBuf> = match std::env::var_os("DEVELOPER_DIR").filter(|d| !d.is_empty()) {
                Some(d) => vec![PathBuf::from(&d), Path::new(&d).join("Contents/Developer")],
                None if Path::new("/var/db/xcode_select_link").exists() => vec!["/var/db/xcode_select_link".into()],
                None => vec![
                    "/Applications/Xcode.app/Contents/Developer".into(),
                    "/Library/Developer/CommandLineTools".into(),
                ],
            };
            if let Some(g) = tools.iter().map(|d| d.join("usr/bin/git")).find(|g| g.is_file()) {
                return g;
            }
        }
    }
    "git".into()
}

/// Each memory has its own store in the git dir of the worktree, or outside git in the user's data folder.
pub fn store_path(repo: &Path) -> Result<PathBuf> {
    let git = Git {
        dir: repo.to_path_buf(),
    };
    if let Some(dir) = git.git_dir() {
        let mut path = dir.join("lorebook");
        // Keep the root store in place. Direct access and includes must agree even through ../ or a symlink.
        let folder = repo.canonicalize()?;
        let relative = folder.strip_prefix(git.toplevel()?.canonicalize()?)?;
        if !relative.as_os_str().is_empty() {
            let id = hex::encode(&Sha256::digest(relative.as_os_str().as_encoded_bytes())[..8]);
            path.push(id);
        }
        return Ok(path.join("store.db"));
    }
    let data = dirs::data_dir().context("no data folder for the store")?;
    let id = hex::encode(&Sha256::digest(repo.to_string_lossy().as_bytes())[..8]);
    Ok(data.join("lorebook").join(id).join("store.db"))
}

/// A memory that is found and not opened: nothing is made or changed by looking at it.
pub struct Place {
    /// The folder of lorebook.toml.
    pub repo: PathBuf,
    /// The text of lorebook.toml.
    pub text: String,
    pub cfg: Config,
    /// The export root.
    pub root: PathBuf,
}

/// Finds the memory around a folder.
pub fn locate(dir: Option<&Path>) -> Result<Place> {
    let from = start(dir)?;
    let Some(repo) = find(&from) else {
        bail!(crate::fail::Fail::new(
            3,
            format!("no {CONFIG} in {} or above it: lb init makes one", from.display())
        ));
    };
    let text = std::fs::read_to_string(repo.join(CONFIG))?;
    let cfg = Config::parse(&text)?;
    let root = repo.join(&cfg.root);
    Ok(Place { repo, text, cfg, root })
}

/// Opens the memory around a folder and brings its store up to the export.
pub fn open(dir: Option<&Path>) -> Result<Ctx> {
    let Place { repo, cfg, root, .. } = locate(dir)?;
    let mut store = Store::open(&store_path(&repo)?, &cfg)?;
    store.sync(&cfg, &root)?;
    Ok(Ctx { repo, cfg, root, store })
}

/// A path given on the command line, relative to the folder of lorebook.toml, with `.`
/// and `..` resolved by their names (the file need not exist yet).
fn repo_relative(repo: &Path, cwd: &Path, p: &Path) -> Option<String> {
    let abs = if p.is_absolute() { p.to_path_buf() } else { cwd.join(p) };
    let mut parts: Vec<std::ffi::OsString> = Vec::new();
    for c in abs.components() {
        match c {
            Component::ParentDir => {
                parts.pop();
            }
            Component::Normal(x) => parts.push(x.to_os_string()),
            _ => {}
        }
    }
    let norm: PathBuf = parts.iter().collect();
    let repo_parts: PathBuf = repo
        .components()
        .filter(|c| matches!(c, Component::Normal(_)))
        .collect();
    norm.strip_prefix(&repo_parts)
        .ok()
        .map(|r| r.to_string_lossy().replace('\\', "/"))
}

/// A path without its links, also when its last parts are not there yet.
fn resolved(p: &Path) -> PathBuf {
    for a in p.ancestors() {
        if let Ok(real) = a.canonicalize() {
            return match p.strip_prefix(a) {
                Ok(rest) if rest.as_os_str().is_empty() => real,
                Ok(rest) => real.join(rest),
                Err(_) => real,
            };
        }
    }
    p.to_path_buf()
}

/// A path somebody gave, as the memory names it: relative to the folder of lorebook.toml,
/// empty for that folder; `None` outside the project. It is taken by its names first; when they
/// lead outside, also by where its links lead, since a client may name the project through
/// another path than the one it was started in (/tmp and /private/tmp on macOS).
pub fn in_project(repo: &Path, cwd: &Path, p: &Path) -> Option<String> {
    repo_relative(repo, cwd, p).or_else(|| {
        let real = resolved(&cwd.join(p));
        let plain = !real.components().any(|c| c == Component::ParentDir);
        repo_relative(&resolved(repo), cwd, &real).filter(|_| plain)
    })
}

/// The memories this one includes (decision 27), synced, and the names of those that are not
/// on this machine. Says nothing itself: [`missing_notes`] has the words.
pub fn included(repo: &Path, cfg: &Config) -> Result<(Vec<Volume>, Vec<String>)> {
    let (mut found, mut missing) = (Vec::new(), Vec::new());
    for i in &cfg.include {
        let dir = repo.join(&i.path);
        let Ok(text) = std::fs::read_to_string(dir.join(CONFIG)) else {
            missing.push(i.name.clone());
            continue;
        };
        let cfg = Config::parse(&text).with_context(|| format!("include {}", i.name))?;
        let mut store = Store::open(&store_path(&dir)?, &cfg)?;
        store
            .sync(&cfg, &dir.join(&cfg.root))
            .with_context(|| format!("include {}", i.name))?;
        found.push(Volume {
            name: Some(i.name.clone()),
            store,
            cfg,
            dir,
        });
    }
    Ok((found, missing))
}

/// Which included memories were skipped, a line for each (decision 42).
pub fn missing_notes(repo: &Path, cfg: &Config, missing: &[String]) -> Vec<String> {
    let skipped = cfg.include.iter().filter(|i| missing.contains(&i.name));
    let line = |dir: PathBuf, name: &str| format!("include {name} skipped: no {CONFIG} in {}", dir.display());
    skipped.map(|i| line(repo.join(&i.path), &i.name)).collect()
}

fn note_missing(repo: &Path, cfg: &Config, missing: &[String]) {
    for n in missing_notes(repo, cfg, missing) {
        eprintln!("lb: note: {n}");
    }
}

/// The included memories, read only: (name, store).
pub fn includes(c: &Ctx) -> Result<Vec<(String, Store)>> {
    let (found, missing) = included(&c.repo, &c.cfg)?;
    note_missing(&c.repo, &c.cfg, &missing);
    Ok(found
        .into_iter()
        .map(|v| (v.name.unwrap_or_default(), v.store))
        .collect())
}

/// This memory and the included ones as one reader, and the names of the skipped ones.
pub fn reader(c: Ctx) -> Result<(Reader, Vec<String>)> {
    let (found, missing) = included(&c.repo, &c.cfg)?;
    note_missing(&c.repo, &c.cfg, &missing);
    Ok((with_includes(c, found), missing))
}

/// An open memory and the ones it includes as one reader.
pub fn with_includes(c: Ctx, included: Vec<Volume>) -> Reader {
    let this = Volume {
        name: None,
        store: c.store,
        cfg: c.cfg,
        dir: c.repo,
    };
    Reader::new(this, included)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn a_path_is_in_the_project_by_its_names_or_by_its_links() {
        let t = tempfile::tempdir().unwrap();
        let real = t.path().canonicalize().unwrap().join("real");
        let link = t.path().join("link");
        std::fs::create_dir_all(real.join("src")).unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();
        std::os::unix::fs::symlink(t.path(), real.join("out")).unwrap();
        let of = |repo: &Path, p: &Path| in_project(repo, repo, p);
        for (repo, other) in [(&real, &link), (&link, &real)] {
            for name in ["src/a.rs", "src", "new/folder/a.rs", ""] {
                assert_eq!(of(repo, &other.join(name)).as_deref(), Some(name));
                assert_eq!(of(repo, Path::new(name)).as_deref(), Some(name));
            }
            // A link in the project is a name in the project, wherever it leads.
            assert_eq!(of(repo, Path::new("out/x")).as_deref(), Some("out/x"));
            assert_eq!(of(repo, Path::new("../x")), None);
            assert_eq!(of(repo, &other.join("../x")), None);
            assert_eq!(of(repo, &t.path().join("realm/x")), None);
        }
    }
}
