//! The commands that read git: status, renumber, history, stale, pending (decisions 16, 17, 23).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use anyhow::Result;
use lorebook_core::{
    Checkout, Commit, Config, Drift, Git, Pending, Query, Stale, Store, others_pending, record_path, renumber, status,
    stems,
};
use serde_json::json;

use crate::ctx::{CONFIG, find, open, start, store_path};
use crate::fail::Fail;
use crate::out::{Out, hit_list};

/// A memory seen from git, without opening the store (its export may not load).
pub struct Repo {
    pub repo: PathBuf,
    pub cfg: Config,
    pub root: PathBuf,
    pub git: Git,
    /// The export folder relative to the folder of lorebook.toml.
    pub folder: String,
}

pub fn repo(dir: Option<&Path>) -> Result<Repo> {
    let from = start(dir)?;
    let repo = find(&from).ok_or_else(|| Fail::new(3, format!("no {CONFIG} in {} or above it", from.display())))?;
    let cfg = Config::parse(&std::fs::read_to_string(repo.join(CONFIG))?)?;
    let root = repo.join(&cfg.root);
    if Path::new(&cfg.root).is_absolute() || cfg.root.starts_with("..") {
        anyhow::bail!(Fail::new(
            6,
            format!("the export {} is outside this repository: git is not read", cfg.root)
        ));
    }
    let git = Git::open(&repo).ok_or_else(|| Fail::new(6, "not in a git checkout"))?;
    let folder = cfg.root.trim_end_matches('/').to_string();
    Ok(Repo {
        repo,
        cfg,
        root,
        git,
        folder,
    })
}

fn lines(title: &str, items: &[lorebook_core::Entry]) -> String {
    if items.is_empty() {
        return String::new();
    }
    let mut s = format!("{title}:\n");
    for e in items {
        match (&e.key, &e.title) {
            (Some(k), Some(t)) => s += &format!("  {k} {t}\n"),
            _ => s += &format!("  {}\n", e.path),
        }
    }
    s
}

pub fn status_cmd(o: &Out, dir: Option<&Path>) -> Result<()> {
    let r = repo(dir)?;
    let st = status(&r.git, &r.cfg, &r.folder, &r.root)?;
    let moves = if st.main.is_some() {
        renumber(&r.git, &r.cfg, &r.folder, &r.root, true)?
    } else {
        Vec::new()
    };
    let mut s = format!(
        "branch {} · main {}\n",
        st.branch.as_deref().unwrap_or("(detached)"),
        st.main.as_deref().unwrap_or("(none)")
    );
    s += &lines("added here (pending)", &st.added);
    s += &lines("changed here (pending)", &st.changed);
    if !st.behind.is_empty() {
        s += &format!(
            "main changed {} files since this branch left it: pull main\n",
            st.behind.len()
        );
    }
    if !st.conflicted.is_empty() {
        s += &format!("conflict markers in:\n  {}\n", st.conflicted.join("\n  "));
        if st.conflicted.iter().any(|p| r.cfg.is_conflict_path(p)) {
            s += "both sides wrote one conflict: read both, keep one with git checkout --ours or --theirs, then lb conflict resolve\n";
        }
    }
    if !moves.is_empty() {
        s += "numbers taken on main: lb renumber moves\n";
        for m in &moves {
            s += &format!("  {} → {} {}\n", m.from, m.to, m.title);
        }
    }
    if st.added.is_empty() && st.changed.is_empty() && st.conflicted.is_empty() && moves.is_empty() {
        s += "nothing pending\n";
    }
    o.print(&json!({ "status": st, "renumber": moves }), &s);
    Ok(())
}

pub fn renumber_cmd(o: &Out, dir: Option<&Path>, dry: bool) -> Result<()> {
    let r = repo(dir)?;
    if r.cfg.owner.is_some() && !dry {
        crate::cmd::writable_cfg(&r.cfg)?;
    }
    let moves = if dry {
        renumber(&r.git, &r.cfg, &r.folder, &r.root, true)?
    } else {
        let mut store = Store::open(&store_path(&r.repo)?, &r.cfg)?;
        let held = store.lock()?;
        let moves = renumber(&r.git, &r.cfg, &r.folder, &r.root, false)?;
        if !moves.is_empty() {
            // Conflicts that are never exported are only in the store: they follow first.
            store.follow_moves(&r.cfg, &moves)?;
            drop(held);
            drop(open(dir)?); // load the moved records
        }
        moves
    };
    let verb = if dry { "would move" } else { "moved" };
    let text = if moves.is_empty() {
        "no number of this branch is taken on main".to_string()
    } else {
        moves
            .iter()
            .map(|m| format!("{verb} {} → {} {}", m.from, m.to, m.title))
            .collect::<Vec<_>>()
            .join("\n")
    };
    o.print(&json!({ "moves": moves, "dry_run": dry }), &text);
    Ok(())
}

pub fn history_cmd(o: &Out, dir: Option<&Path>, key: &str, limit: usize) -> Result<()> {
    let r = repo(dir)?;
    let c = open(dir)?;
    let rec = c.store.record(key)?;
    let rel = format!("{}/{}", r.folder, record_path(&r.cfg, &rec)?);
    let steps = lorebook_core::history(&r.git, &rel, limit)?;
    let mut s = format!(
        "{} {} · now {} ({})\n",
        rec.key,
        rec.title,
        rec.version,
        rec.state.as_str()
    );
    if steps.is_empty() {
        s += "not committed yet\n";
    }
    for st in &steps {
        s += &format!(
            "{} {} {} · {}{}\n",
            st.commit.date,
            &st.commit.id[..10],
            st.version.as_deref().unwrap_or("—"),
            st.state.as_deref().unwrap_or("—"),
            if st.commit.subject.is_empty() {
                String::new()
            } else {
                format!(" · {}", st.commit.subject)
            }
        );
    }
    o.print(&json!({ "key": rec.key, "steps": steps }), &s);
    Ok(())
}

/// The files of an area a line names before it only counts them.
const NAMED: usize = 3;

/// What happened to the links of one stale record: its own refs file by file, the files of
/// its area in one line per kind of change.
pub fn stale_lines(f: &Stale) -> Vec<String> {
    let at = |c: &Option<Commit>| match c {
        Some(c) => format!(" ({} {})", c.date, &c.id[..10]),
        None => String::new(),
    };
    let mut out = Vec::new();
    for l in f.links.iter().filter(|l| l.from.is_none()) {
        let path = l.path.as_deref().unwrap_or("");
        let was = l.was.as_deref().unwrap_or("");
        out.push(match l.drift {
            Drift::Changed => format!("changed since: {path}{}", at(&l.commit)),
            Drift::Renamed => format!("renamed: {was} → {path}{}", at(&l.commit)),
            Drift::Lost => format!("gone: {was}{}", at(&l.commit)),
            Drift::Unresolved => format!("gone, unclear where to: {was} ({})", l.reason.as_deref().unwrap_or("")),
            Drift::Unmatched => format!("gone: {} matches nothing", l.expression),
        });
    }
    for (drift, what) in [
        (Drift::Changed, "changed since"),
        (Drift::Renamed, "renamed"),
        (Drift::Lost, "gone"),
        (Drift::Unresolved, "gone, unclear where to"),
    ] {
        let of: Vec<_> = f
            .links
            .iter()
            .filter(|l| l.from.is_some() && l.drift == drift)
            .collect();
        let Some(from) = of.first().and_then(|l| l.from.as_deref()) else {
            continue;
        };
        let mut names: Vec<String> = of
            .iter()
            .take(NAMED)
            .map(|l| match (&l.was, &l.path) {
                (Some(w), Some(p)) => format!("{w} → {p}"),
                (w, p) => p.clone().or(w.clone()).unwrap_or_default(),
            })
            .collect();
        if of.len() > NAMED {
            names.push(format!("and {} more", of.len() - NAMED));
        }
        out.push(format!("{what} in {from}: {}", names.join(", ")));
    }
    out
}

pub fn stale_cmd(o: &Out, dir: Option<&Path>) -> Result<()> {
    let r = repo(dir)?;
    let c = open(dir)?;
    let found = c.store.stale(&Checkout::open(&r.repo, &r.cfg))?;
    let mut s = String::new();
    for f in &found {
        s += &format!("{} {} · last changed {}\n", f.key, f.title, f.since.date);
        for l in stale_lines(f) {
            s += &format!("  {l}\n");
        }
    }
    if found.is_empty() {
        s = "no record is linked to code that changed after it".into();
    }
    o.print(&json!({ "stale": found }), &s);
    Ok(())
}

/// Other branches' pending versions; empty outside git.
pub fn pending_of(dir: Option<&Path>) -> Result<Vec<Pending>> {
    let Ok(r) = repo(dir) else { return Ok(Vec::new()) };
    Ok(others_pending(&r.git, &r.cfg, &r.folder)?)
}

pub fn pending_cmd(o: &Out, dir: Option<&Path>) -> Result<()> {
    let p = pending_of(dir)?;
    let mut s = String::new();
    for x in &p {
        s += &format!("{} · {} {}\n", x.branch, x.record.key, x.record.title);
    }
    if p.is_empty() {
        s = "no other branch has pending memory".into();
    }
    let rows: Vec<_> = p
        .iter()
        .map(|x| json!({ "branch": x.branch, "path": x.path, "key": x.record.key, "kind": x.record.kind, "area": x.record.area, "title": x.record.title, "version": x.record.version }))
        .collect();
    o.print(&json!({ "pending": rows }), &s);
    Ok(())
}

/// Search over other branches' pending versions: keys come back as `branch:KEY`.
pub fn search_pending(o: &Out, dir: Option<&Path>, store: &Store, cfg: &Config, q: &Query) -> Result<()> {
    let p = pending_of(dir)?;
    let recs: Vec<_> = p
        .iter()
        .map(|x| {
            let mut r = x.record.clone();
            r.key = format!("{}:{}", x.branch, r.key);
            r
        })
        .collect();
    let scratch = Store::scratch(cfg, &store.areas()?, &recs)?;
    let hits = scratch.search(q)?;
    o.print(
        &json!({ "hits": hits }),
        &format!("other branches, pending:\n{}", hit_list(&hits)),
    );
    Ok(())
}

/// A pending record of another branch on the same topic as a new one: the same kind and
/// area, and at least half of the title's stems.
pub fn same_topic(dir: Option<&Path>, kind: &str, area: Option<&str>, title: &str) -> Vec<String> {
    let Ok(p) = pending_of(dir) else { return Vec::new() };
    let mine: BTreeSet<String> = stems(title)
        .split(' ')
        .filter(|w| w.len() > 2)
        .map(String::from)
        .collect();
    if mine.is_empty() {
        return Vec::new();
    }
    p.iter()
        .filter(|x| x.record.kind == kind && x.record.area.as_deref() == area)
        .filter(|x| {
            let theirs: BTreeSet<String> = stems(&x.record.title).split(' ').map(String::from).collect();
            mine.intersection(&theirs).count() * 2 >= mine.len()
        })
        .map(|x| format!("{} has pending {} «{}»", x.branch, x.record.key, x.record.title))
        .collect()
}
