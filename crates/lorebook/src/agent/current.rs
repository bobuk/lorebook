//! The texts lb put into a project stay those of this lb: an agent that works by older ones
//! does not know the newer commands. Only a text that an earlier lb wrote and nobody changed is
//! touched, so two people with different versions never write over each other. A file that git
//! tracks is the project's: lb says that it is old, and a person or an agent commits the update.
//! What a link leads to outside the project is not lb's to touch, as in `lb agent install`.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use super::SKILL;
use super::install::{OLD_BLOCKS, OLD_SKILLS, SKILL_FILE, block_in, sha, with_block};
use crate::ctx::locate;

/// The text of `name` with this lb's part in it, when an earlier lb wrote the part.
fn newer(name: &str, text: &str) -> Option<String> {
    if name == SKILL_FILE {
        return OLD_SKILLS.contains(&sha(text).as_str()).then(|| SKILL.to_string());
    }
    let old = OLD_BLOCKS.contains(&sha(block_in(text)?.trim()).as_str());
    old.then(|| with_block(text)).flatten()
}

/// Whether the file is the project's to commit: git tracks it, or does not say.
fn tracked(file: &Path) -> bool {
    let (Some(dir), Some(name)) = (file.parent(), file.file_name()) else {
        return true;
    };
    let git = |args: &[&str]| {
        let mut c = Command::new("git");
        c.args(args).arg(name).current_dir(dir);
        c.env("LC_ALL", "C").stdin(Stdio::null()).output()
    };
    match git(&["ls-files", "--error-unmatch", "--"]) {
        Ok(o) if o.status.code() == Some(1) => false,
        Ok(o) => !String::from_utf8_lossy(&o.stderr).contains("not a git repository"),
        Err(e) => e.kind() != std::io::ErrorKind::NotFound,
    }
}

fn replace(file: &Path, text: &str) -> std::io::Result<()> {
    let dir = file.parent().ok_or(std::io::ErrorKind::NotFound)?;
    let mut temp = tempfile::NamedTempFile::new_in(dir)?;
    temp.write_all(text.as_bytes())?;
    let mode = std::fs::metadata(file)?.permissions();
    temp.as_file().set_permissions(mode)?;
    temp.persist(file)?;
    Ok(())
}

/// Brings lb's texts in the project around `dir` up to date and returns the files that stay
/// old. It never fails: the command that asked goes on. In a project of cm nothing is done.
pub fn keep_current(dir: Option<&Path>) -> Vec<String> {
    let Ok(place) = locate(dir) else { return Vec::new() };
    if place.cfg.owner.as_deref() == Some("cm") {
        return Vec::new();
    }
    let Ok(repo) = place.repo.canonicalize() else {
        return Vec::new();
    };
    let mut stay = Vec::new();
    for name in ["AGENTS.md", "CLAUDE.md", "GEMINI.md", SKILL_FILE] {
        // A link has its text once, in the file it leads to.
        let Ok(file) = repo.join(name).canonicalize() else {
            continue;
        };
        // Not reported either: `lb agent install` refuses such a file.
        if !file.starts_with(&repo) {
            continue;
        }
        let Some(new) = read(&file).and_then(|t| newer(name, &t)) else {
            continue;
        };
        if tracked(&file) || replace(&file, &new).is_err() {
            stay.push(name.to_string());
        }
    }
    stay
}

fn read(file: &PathBuf) -> Option<String> {
    std::fs::read_to_string(file).ok()
}

/// What to say about files that stay old.
pub fn note(stay: &[String]) -> Option<String> {
    let files = stay.join(", ");
    let why = "written by an older lb: run `lb agent install` and commit the change";
    (!stay.is_empty()).then(|| format!("the lorebook instructions in {files} were {why}"))
}

#[cfg(test)]
mod tests {
    use super::super::BLOCK;
    use super::*;

    /// When this fails because a text changed: put the hash that is here at the end of
    /// `OLD_SKILLS` or `OLD_BLOCKS`, then the new one here.
    #[test]
    fn a_text_that_changes_leaves_its_hash() {
        let skill = sha(SKILL);
        let block = sha(BLOCK.trim());
        assert_eq!(
            skill,
            "89ed981261456925aef9773afb4ee9828a00083b648d2d5846b5cd2c5501a487"
        );
        assert_eq!(
            block,
            "7c5833c7adf385158afa1b786fbe7ce585c38b45a56ea0955f539e664fde8736"
        );
        assert!(!OLD_SKILLS.contains(&&*skill) && !OLD_BLOCKS.contains(&&*block));
    }
}
