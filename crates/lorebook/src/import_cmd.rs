//! `lb import`: what the project's documents could become in memory, and the writing of a
//! chosen list. Only [`apply`] with --yes opens the store.

use std::path::Path;

use anyhow::Result;
use lorebook_core::{
    By, Document, DocumentKind, FragmentRef, ImportAction, ImportOutcome, ImportPlace, ImportProposal, ImportStatus,
    ImportVerb, Memory, Previous, Sources, apply_import, check_import, document_kind, parse_list, preview_import,
};
use serde_json::{Value, json};

use crate::agent::{is_document, project_files};
use crate::cmd::{read_input, today, writable_cfg};
use crate::ctx::{CONFIG, Place, locate, store_path};
use crate::fail::Fail;
use crate::out::Out;

/// The documents of the project, and those that could not be read with the reason.
pub struct Found {
    pub sources: Sources,
    pub skipped: Vec<(String, String)>,
}

/// Reads every document of the project.
pub fn gather(at: &Place) -> Result<Found> {
    let files = project_files(&at.repo, &at.cfg)?;
    let mut documents = Vec::new();
    let mut skipped = Vec::new();
    let home = at.repo.canonicalize()?;
    for f in &files {
        let wanted = document_kind(f) != DocumentKind::Other;
        if !wanted && !is_document(f) {
            continue;
        }
        let path = at.repo.join(f);
        // git also lists files that are not in the folder now.
        let Ok(meta) = path.symlink_metadata() else { continue };
        if meta.is_symlink() {
            let to = path.canonicalize().ok();
            let inside = to.as_deref().and_then(|t| t.strip_prefix(&home).ok());
            let inside = inside.map(|t| t.to_string_lossy().replace('\\', "/"));
            match inside {
                Some(t) if !files.contains(&t) => {
                    skipped.push((f.clone(), format!("a link to {t}, which is not a file of the project")));
                    continue;
                }
                Some(t) if is_document(&t) || document_kind(&t) != DocumentKind::Other => {
                    skipped.push((f.clone(), format!("a link to {t}, which is read itself")));
                    continue;
                }
                Some(_) => {}
                None => {
                    skipped.push((f.clone(), "a link that leads out of the project or nowhere".into()));
                    continue;
                }
            }
        }
        match std::fs::read(&path).map(String::from_utf8) {
            Ok(Ok(text)) => documents.push(Document::new(f.as_str(), &text)),
            Ok(Err(_)) => skipped.push((f.clone(), "not UTF-8 text".into())),
            Err(e) => skipped.push((f.clone(), e.to_string())),
        }
    }
    Ok(Found {
        sources: Sources { documents, files },
        skipped,
    })
}

pub fn skipped(f: &Found) -> Value {
    let all = f.skipped.iter();
    all.map(|(path, why)| json!({ "path": path, "reason": why })).collect()
}

/// The memory as it is on disk; the store is not made and not changed.
pub fn read_memory(at: &Place) -> Result<Memory> {
    Ok(Memory::read(&at.cfg, &at.root, Some(&store_path(&at.repo)?))?)
}

fn quoted(text: &str, mark: &str) -> String {
    text.lines()
        .map(|l| format!("  {mark} {l}").trim_end().to_string() + "\n")
        .collect()
}

fn place(s: &FragmentRef) -> String {
    let lines = match s.lines {
        Some([a, b]) if a == b => format!(" (line {a})"),
        Some([a, b]) => format!(" (lines {a}-{b})"),
        None => String::new(),
    };
    format!("{}#{}{lines}", s.path, s.fragment)
}

/// Everything a record or an area says, each line after a mark.
fn says(p: &Previous, mark: &str) -> String {
    let mut s = String::new();
    if let Some(c) = &p.cue {
        let mut cue = vec![format!("when: {}", c.when)];
        if !c.stacks.is_empty() {
            cue.push(format!("stacks: {}", c.stacks.join(", ")));
        }
        cue.extend(c.role.iter().map(|r| format!("role: {r}")));
        cue.extend(
            Some(&c.failure)
                .filter(|f| !f.is_empty())
                .map(|f| format!("failure: {f}")),
        );
        s += &quoted(&cue.join("\n"), mark);
    }
    if !p.paths.is_empty() {
        s += &quoted(&format!("paths: {}", p.paths.join(", ")), mark);
    }
    if !p.short.is_empty() {
        s += &quoted(&format!("short: {}", p.short), mark);
    }
    s + &quoted(&p.content, mark)
}

fn before(p: &Previous) -> String {
    format!(
        "  now: {} · area {}\n{}",
        p.title,
        p.area.as_deref().unwrap_or("—"),
        says(p, "-")
    )
}

fn of(p: &ImportProposal) -> Previous {
    Previous {
        kind: p.kind.clone(),
        title: p.title.clone(),
        area: p.area.clone(),
        short: p.short.clone(),
        content: p.content.clone(),
        cue: p.cue.clone(),
        paths: p.paths.clone(),
    }
}

fn proposal(p: &ImportProposal) -> String {
    let status = p.status.unwrap_or(ImportStatus::New);
    let mut s = format!("{} · {} · {} · {}\n", p.id, status.as_str(), p.kind, p.title);
    s += &format!("  area {} · {}\n", p.area.as_deref().unwrap_or("—"), place(&p.source));
    if let Some(t) = &p.target {
        s += &format!("  target {} {}\n", t.key, t.version);
    }
    if let Some(old) = &p.previous {
        s += &before(old);
        s += "  proposed:\n";
    }
    s += &says(&of(p), if p.previous.is_some() { "+" } else { "|" });
    if p.adr {
        s += "  a decision record of its own (ADR)\n";
    }
    if !p.needs.is_empty() {
        s += &format!("  needs {}\n", p.needs.join(", "));
    }
    for c in &p.candidates {
        s += &format!("  candidate {} {} «{}»\n", c.key, c.version, c.title);
    }
    for n in &p.notes {
        s += &format!("  note: {n}\n");
    }
    if !p.options.is_empty() {
        let all: Vec<&str> = p.options.iter().map(|r| r.as_str()).collect();
        s += &format!("  answer with \"resolve\": {}\n", all.join(", "));
    }
    s
}

/// `lb import`: the proposals. Nothing is written.
pub fn preview(o: &Out, dir: Option<&Path>) -> Result<()> {
    let at = locate(dir)?;
    let found = gather(&at)?;
    let list = preview_import(&at.cfg, &read_memory(&at)?, &found.sources);
    let count = |s: ImportStatus| list.proposals.iter().filter(|p| p.status == Some(s)).count();
    let counts = json!({
        "new": count(ImportStatus::New),
        "changed": count(ImportStatus::Changed),
        "disputed": count(ImportStatus::Disputed),
        "unchanged": count(ImportStatus::Unchanged),
        "unresolved": list.unresolved.len(),
        "gone": list.gone.len(),
    });
    let numbers = counts.as_object().into_iter().flatten();
    let mut s = numbers.map(|(k, n)| format!("{n} {k}")).collect::<Vec<_>>().join(" · ") + "\n";
    if list.sources.is_empty() {
        s += "no AGENTS.md, CLAUDE.md or decision records (adr/, docs/adr/, decisions/, docs/decisions/) here\n";
    } else {
        s += &format!("read: {}\n", list.sources.join(", "));
    }
    for p in &list.proposals {
        s += &format!("\n{}", proposal(p));
    }
    if !list.unresolved.is_empty() {
        s += "\nUnresolved: not proposed, for you or an agent to decide\n";
    }
    for u in &list.unresolved {
        let area = u.area.as_deref().unwrap_or("—");
        s += &format!("\n{} · {} · {}\n", u.id, u.rule, u.reason);
        s += &format!("  area {area} · {}\n", place(&u.source));
        if let Some(t) = &u.target {
            s += &format!("  target {} {}\n", t.key, t.version);
        }
        s += &quoted(&u.text, "|");
    }
    if !list.gone.is_empty() {
        s += "\nGone: the source of these is not there any more; they stay in the memory\n";
    }
    for g in &list.gone {
        s += &format!("  {} {} · {}#{} · {}\n", g.key, g.title, g.path, g.fragment, g.reason);
    }
    for (path, why) in &found.skipped {
        s += &format!("\nnot read: {path}: {why}");
    }
    s += "\nNothing is written. To choose: lb import --json > list.json, take out of \"proposals\" what you do not want, \
then lb import --apply list.json shows the result and --yes writes it. lb import --prompt prints a task for an agent.\n";
    let mut out = serde_json::to_value(&list)?;
    if let Some(all) = out.as_object_mut() {
        all.insert("counts".into(), counts);
        all.insert("skipped".into(), skipped(&found));
        all.insert("written".into(), json!([]));
    }
    o.print(&out, &s);
    Ok(())
}

fn action(a: &ImportAction, dry: bool) -> String {
    let verb = match (a.action, dry) {
        (ImportVerb::Unchanged, _) => "unchanged",
        (v, true) => match v {
            ImportVerb::Create => "would create",
            ImportVerb::Update => "would update",
            _ => "would keep, with its source,",
        },
        (ImportVerb::Create, _) => "created",
        (ImportVerb::Update, _) => "updated",
        (ImportVerb::Keep, _) => "kept, with its source,",
    };
    let mut s = format!(
        "{} · {verb} {} {} · {} · {}\n",
        a.id, a.says.kind, a.key, a.says.title, a.version
    );
    s += &format!(
        "  area {} · {}\n",
        a.says.area.as_deref().unwrap_or("—"),
        place(&a.source)
    );
    if let Some(old) = &a.previous {
        s += &before(old);
        s += "  after:\n";
    }
    s + &says(&a.says, if a.previous.is_some() { "+" } else { "|" })
}

/// The refusal of a list: every problem, and the code of the way out.
fn refuse(out: &ImportOutcome) -> Fail {
    let code = if out.problems.iter().any(|p| p.is_stale()) {
        5
    } else if out.problems.iter().any(|p| p.rule == "empty") {
        2
    } else {
        6
    };
    let lines: Vec<String> = out
        .problems
        .iter()
        .map(|p| {
            format!(
                "{}{}: {}",
                p.id.as_deref().map(|i| format!("{i}: ")).unwrap_or_default(),
                p.rule,
                p.message
            )
        })
        .collect();
    let n = lines.len();
    let text = format!(
        "nothing is written, the list has {n} problem{}:\n  {}",
        if n == 1 { "" } else { "s" },
        lines.join("\n  ")
    );
    Fail::new(code, text)
        .with("problems", json!(out.problems))
        .with("written", json!([]))
}

/// `lb import --apply FILE`: what a chosen list would write; with `yes` it is written.
pub fn apply(o: &Out, dir: Option<&Path>, file: &Path, yes: bool) -> Result<()> {
    let at = locate(dir)?;
    writable_cfg(&at.cfg)?;
    let text = read_input(dir, file)?;
    let list = parse_list(&text).map_err(|e| Fail::new(2, format!("{}: {e}", file.display())))?;
    let found = gather(&at)?;
    let by = By {
        author: "import".into(),
        human: false,
        at: today(),
    };
    let out = if yes {
        let place = ImportPlace {
            project: at.repo.clone(),
            config: at.repo.join(CONFIG),
            export: at.root.clone(),
            store: store_path(&at.repo)?,
        };
        apply_import(&place, &found.sources, &list, &by)?
    } else {
        check_import(&at.text, &read_memory(&at)?, &found.sources, &list, &by)?
    };
    if !out.problems.is_empty() {
        return Err(refuse(&out).into());
    }
    let changes = out.actions.iter().filter(|a| a.action != ImportVerb::Unchanged).count();
    let mut s: String = out.actions.iter().map(|a| action(a, !yes) + "\n").collect();
    if !out.kinds_added.is_empty() {
        let verb = if yes { "added" } else { "would be added" };
        s += &format!("kinds {verb} to {CONFIG}: {}\n", out.kinds_added.join(", "));
    }
    s += &match (changes, yes) {
        (0, _) => "nothing to write: the memory has all of it".to_string(),
        (n, false) => format!("nothing is written yet: {n} to write, add --yes to write all of it"),
        (n, true) => format!("{n} written: {}", out.written.join(", ")),
    };
    o.done(
        &json!({ "dry_run": !yes, "changed": yes && changes > 0, "changes": changes, "actions": out.actions, "kinds_added": out.kinds_added, "written": out.written, "problems": [] }),
        &s,
    );
    Ok(())
}
