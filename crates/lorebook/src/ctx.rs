//! Where the memory is: lorebook.toml found by walking up (decision 26), the export root,
//! and the store file.

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context as _, Result, bail};
use lorebook_core::{Config, Store};
use sha2::{Digest, Sha256};

pub const CONFIG: &str = "lorebook.toml";

/// An open memory.
pub struct Ctx {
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

/// Opens the memory around a folder and brings its store up to the export.
pub fn open(dir: Option<&Path>) -> Result<Ctx> {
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
    let mut store = Store::open(&store_path(&repo)?, &cfg)?;
    store.sync(&cfg, &root)?;
    Ok(Ctx { cfg, root, store })
}
