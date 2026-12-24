//! `lb refs`: links between memory and code, asked both ways, suggested and applied.

use std::io::Read as _;
use std::path::{Path, PathBuf};

use anyhow::{Result, bail};
use lorebook_core::{
    By, Checkout, Confidence, Config, Link, LinkState, Links, Source, State, Suggestion, Suggestions, Via,
};
use serde_json::json;

use crate::cmd::{export, today, writable};
use crate::ctx::{CONFIG, Ctx, includes, open, repo_relative, start};
use crate::fail::Fail;
use crate::out::Out;
use crate::{RefsCmd, Who};

pub fn run(o: &Out, dir: Option<&Path>, cmd: RefsCmd) -> Result<()> {
    match cmd {
        RefsCmd::For { path, all } => links_for(o, dir, &path, all),
        RefsCmd::Files { target } => files(o, dir, &target),
        RefsCmd::Suggest { targets } => suggest(o, dir, &targets),
        RefsCmd::Apply {
            file,
            select,
            dry_run,
            who,
        } => apply(o, dir, &file, &select, dry_run, who),
    }
}

fn links_for(o: &Out, dir: Option<&Path>, path: &Path, all: bool) -> Result<()> {
    let c = open(dir)?;
    let rel = repo_relative(&c.repo, &start(dir)?, path)
        .ok_or_else(|| Fail::new(2, format!("{} is outside {}", path.display(), c.repo.display())))?;
    let found = c.store.refs_for(&Checkout::open(&c.repo, &c.cfg), &rel, all)?;
    let mut s = String::new();
    for l in &found.links {
        s += &format!("{}  {}{}\n", l.target, l.title, mark(l));
        s += &format!("  {}\n", how(l, &found.of));
    }
    if found.links.is_empty() {
        s = format!("nothing in memory is linked to {}\n", name(&found.of));
    }
    s += &limits(&found);
    o.print(&json!(found), &s);
    Ok(())
}

fn name(path: &str) -> &str {
    if path.is_empty() { "." } else { path }
}

fn mark(l: &Link) -> &'static str {
    if l.target_state == State::Replaced {
        " (replaced)"
    } else {
        ""
    }
}

/// How a target is linked to the asked path.
fn how(l: &Link, asked: &str) -> String {
    let mut s = match &l.from {
        Some(a) => format!("through {a}: {}", l.expression),
        None => format!("links to {}", l.expression),
    };
    if l.state != LinkState::Linked || l.path.as_deref() != Some(asked) {
        s += &format!(" · {}", place(l));
    }
    s
}

/// The path of a link now, and how it came there.
fn place(l: &Link) -> String {
    let path = l.path.as_deref().map(name).unwrap_or("");
    let was = l.was.as_deref().unwrap_or(&l.expression);
    let why = l.reason.as_deref().unwrap_or("");
    match l.state {
        LinkState::Linked => path.to_string(),
        LinkState::Renamed => {
            let steps: Vec<String> = l
                .evidence
                .iter()
                .map(|s| format!("{} {}", s.commit.date, &s.commit.id[..10]))
                .collect();
            format!("{path} (renamed from {was}: {})", steps.join(", "))
        }
        LinkState::Lost => format!("LOST {was}: {why}"),
        LinkState::Unresolved => format!("UNCLEAR {was}: {why}"),
        LinkState::Unmatched => format!("matches nothing: {why}"),
        LinkState::Invalid => format!("cannot be read: {why}"),
        LinkState::Absent => format!("{path}: {why}"),
    }
}

fn limits(l: &Links) -> String {
    l.limitations.iter().map(|x| format!("note: {x}\n")).collect()
}

fn files(o: &Out, dir: Option<&Path>, target: &str) -> Result<()> {
    let c = open(dir)?;
    let found = match target.split_once(':') {
        // An included memory is only read; its paths are those of its own repository.
        Some((inc, key)) if inc != "area" => {
            let stores = includes(&c)?;
            let Some((_, store)) = stores.iter().find(|(n, _)| n == inc) else {
                bail!(Fail::new(3, format!("no include named {inc} in {CONFIG}")));
            };
            let at = c
                .cfg
                .include
                .iter()
                .find(|i| i.name == inc)
                .map(|i| c.repo.join(&i.path));
            let at = at.unwrap_or_default();
            let cfg = Config::parse(&std::fs::read_to_string(at.join(CONFIG))?)?;
            let mut l = store.refs_files(&Checkout::open(&at, &cfg), key)?;
            l.of = target.to_string();
            for x in &mut l.links {
                x.target = format!("{inc}:{}", x.target);
            }
            l
        }
        _ => c.store.refs_files(&Checkout::open(&c.repo, &c.cfg), target)?,
    };
    let mut s = String::new();
    let mut last: Option<(Via, &str)> = None;
    for l in &found.links {
        if l.state == LinkState::Linked && l.path.as_ref() == Some(&l.expression) {
            let from = l.from.as_ref().map(|a| format!(" (through {a})")).unwrap_or_default();
            s += &format!("{}{from}\n", l.expression);
            last = None;
            continue;
        }
        if last != Some((l.via, &l.expression)) {
            s += &match &l.from {
                Some(a) => format!("{} (through {a})\n", l.expression),
                None => format!("{}\n", l.expression),
            };
            last = Some((l.via, &l.expression));
        }
        s += &format!("  {}\n", place(l));
    }
    if found.links.is_empty() {
        s = format!("{target} has no links: lb refs suggest {target}\n");
    }
    s += &limits(&found);
    o.print(&json!(found), &s);
    Ok(())
}

fn suggest(o: &Out, dir: Option<&Path>, targets: &[String]) -> Result<()> {
    let c = open(dir)?;
    for t in targets {
        own(&c, t)?;
    }
    let found = c.store.suggest_refs(&Checkout::open(&c.repo, &c.cfg), targets)?;
    let mut s = String::new();
    for (confidence, title) in [
        (Confidence::Confident, "Confident: the text names the path"),
        (Confidence::Doubtful, "Doubtful: read the record and the file first"),
    ] {
        let of: Vec<&Suggestion> = found
            .suggestions
            .iter()
            .filter(|x| x.confidence == confidence)
            .collect();
        if of.is_empty() {
            continue;
        }
        s += &format!("{title}\n");
        for x in of {
            s += &format!("  {}  {} → {}  ({})\n", x.id, x.target, x.expression, reasons(x));
        }
    }
    if found.suggestions.is_empty() {
        s += "no links to suggest\n";
    } else {
        s += "nothing is written: save the list with --json, then lb refs apply --file <list> --select <id>\n";
    }
    for l in &found.limitations {
        match &l.target {
            Some(t) => s += &format!("note: {t}: {}\n", l.reason),
            None => s += &format!("note: {}\n", l.reason),
        }
    }
    o.print(&json!(found), &s);
    Ok(())
}

fn reasons(x: &Suggestion) -> String {
    let mut out = Vec::new();
    for e in &x.evidence {
        let mut r = match e.source {
            Source::Text => format!(
                "{} names {}",
                e.record.as_deref().unwrap_or("the text"),
                e.named.as_deref().unwrap_or("")
            ),
            Source::History => format!(
                "changed in its first commit {}",
                e.commit.as_deref().and_then(|c| c.get(..10)).unwrap_or("")
            ),
        };
        if let Some(w) = &e.was {
            r += &format!(", then {w}");
        }
        if let Some(n) = &e.note {
            r += &format!(", {n}");
        }
        out.push(r);
    }
    out.join("; ")
}

/// Refuses a target of an included memory: it is written in its own repository.
fn own(c: &Ctx, target: &str) -> Result<()> {
    if let Some((name, _)) = target.split_once(':')
        && c.cfg.include.iter().any(|i| i.name == name && name != "area")
    {
        bail!(Fail::new(
            6,
            format!("{name} is included read only: use lb -C with the folder of its {CONFIG}")
        ));
    }
    Ok(())
}

fn apply(o: &Out, dir: Option<&Path>, file: &PathBuf, select: &[String], dry: bool, who: Who) -> Result<()> {
    let mut c = open(dir)?;
    writable(&c)?;
    let text = if file.as_os_str() == "-" {
        let mut s = String::new();
        std::io::stdin().read_to_string(&mut s)?;
        s
    } else {
        std::fs::read_to_string(start(dir)?.join(file)).map_err(|e| Fail::new(2, format!("{}: {e}", file.display())))?
    };
    let list: Suggestions = serde_json::from_str(&text).map_err(|e| {
        Fail::new(
            2,
            format!("{} is not a list of lb refs suggest --json: {e}", file.display()),
        )
    })?;
    if let Some(id) = select.iter().find(|id| !list.suggestions.iter().any(|s| s.id == **id)) {
        bail!(Fail::new(2, format!("{id} is not in the list")));
    }
    let chosen: Vec<Suggestion> = list
        .suggestions
        .into_iter()
        .filter(|s| s.selected || select.contains(&s.id))
        .collect();
    if chosen.is_empty() {
        bail!(Fail::new(
            2,
            "nothing is chosen: give --select <id>, or set \"selected\": true in the list"
        ));
    }
    for s in &chosen {
        own(&c, &s.target)?;
    }
    let by = By {
        author: who.author,
        human: who.human,
        at: today(),
    };
    let co = Checkout::open(&c.repo, &c.cfg);
    let done = c.store.apply_refs(&co, &chosen, &by, dry)?;
    let written = if dry {
        Vec::new()
    } else {
        export(&mut c, &done.touched)?
    };
    let verb = if dry { "would add to" } else { "added to" };
    let mut s: String = done
        .changes
        .iter()
        .map(|x| format!("{verb} {}: {} ({})\n", x.target, x.added.join(", "), x.version))
        .collect();
    if done.changes.is_empty() {
        s = "every chosen link is there already".into();
    }
    o.done(
        &json!({ "dry_run": dry, "changed": !done.changes.is_empty(), "changes": done.changes, "written": written }),
        &s,
    );
    Ok(())
}
