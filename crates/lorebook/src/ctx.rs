//! Where the memory is: lorebook.toml found by walking up (decision 26), the export root,
//! and the store file.

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context as _, Result, bail};
use lorebook_core::{Config, Reader, Store, Volume};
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

/// The store of a memory. In a git checkout it lives in the git dir of the worktree (until
/// branches are carriers, stage 3 of the roadmap); outside git in the user's data folder.
pub fn store_path(repo: &Path) -> Result<PathBuf> {
    let out = Command::new("git")
        .args(["rev-parse", "--absolute-git-dir"])
        .current_dir(repo)
        .output();
    if let Ok(out) = out
        && out.status.success()
    {
        let dir = String::from_utf8_lossy(&out.stdout).trim().to_string();
        return Ok(PathBuf::from(dir).join("lorebook").join("store.db"));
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
pub fn repo_relative(repo: &Path, cwd: &Path, p: &Path) -> Option<String> {
    use std::path::Component;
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
