//! The commands of lb.

use std::io::Read as _;
use std::path::Path;

use anyhow::{Result, bail};
use lorebook_core::{
    Area, Ask, CONFLICT, Checkout, ConflictChange, Cue, CueSpace, Edit, Error, Filter, INIT_TEXT, LESSON, New,
    NewConflict, NewLesson, Query, Reader, Record, Resolution, Selection, Severity, States, Store, adopt,
    check_diagnosed, date_of_unix, split_key,
};
use serde_json::json;

use crate::ctx::{CONFIG, Ctx, find, in_project, includes, open, reader, start};
use crate::diagnostics::{audit_json, audit_text, cue_counts, written_json, written_text};
use crate::fail::{Fail, WARNED};
use crate::git_cmd;
use crate::out::{
    Out, area_list, area_show, chunk_one, conflict_list, conflict_one, findings, hit_list, record_list, record_show,
};
use crate::{AddArgs, AreaArgs, AreaCmd, Cli, Cmd, ConflictCmd, CuesArg, EditArgs, LessonArgs, Text};

pub fn today() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    date_of_unix(secs)
}

/// A file of the command line, relative to the folder lb runs in; `-` is stdin.
pub fn read_input(dir: Option<&Path>, file: &Path) -> Result<String> {
    if file.as_os_str() == "-" {
        let mut s = String::new();
        std::io::stdin().read_to_string(&mut s)?;
        return Ok(s);
    }
    let read = std::fs::read_to_string(start(dir)?.join(file));
    Ok(read.map_err(|e| Fail::new(2, format!("{}: {e}", file.display())))?)
}

fn body(t: &Text) -> Result<Option<String>> {
    let raw = match (&t.text, &t.file) {
        (Some(_), Some(_)) => bail!(Fail::new(2, "give --text or --file, not both")),
        (Some(s), None) => s.clone(),
        (None, Some(p)) if p.as_os_str() == "-" => {
            let mut s = String::new();
            std::io::stdin().read_to_string(&mut s)?;
            s
        }
        (None, Some(p)) => std::fs::read_to_string(p)?,
        (None, None) => return Ok(None),
    };
    Ok(Some(raw.trim_matches('\n').trim_end().to_string()))
}

/// Writes are refused in a memory cm owns (decision 22).
pub fn writable(c: &Ctx) -> Result<()> {
    writable_cfg(&c.cfg)
}

pub fn writable_cfg(cfg: &lorebook_core::Config) -> Result<()> {
    if let Some(owner) = &cfg.owner {
        bail!(Fail::new(
            7,
            format!("this memory belongs to {owner}: write it with `{owner} memory add` or `{owner} memory edit`")
        ));
    }
    Ok(())
}

pub fn export(c: &mut Ctx, keys: &[String]) -> Result<Vec<String>> {
    let files = c.store.export_keys(&c.cfg, keys)?;
    Ok(c.store.write_export(&c.root, &files)?)
}

/// What a write says: the same for the command and for `lb mcp`.
pub struct Done {
    pub json: serde_json::Value,
    pub text: String,
    /// Records of other branches on the same topic.
    pub notes: Vec<String>,
    /// How many things there are to look at; the write is saved all the same.
    pub warnings: usize,
}

/// Adds a record and writes its export files.
pub fn save_new(dir: Option<&Path>, c: &mut Ctx, new: New, cues: Option<&CueSpace>) -> Result<Done> {
    let held = c.begin()?;
    let w = c.store.add_diagnosed(&c.cfg, new, cues)?;
    let written = export(c, &w.change.touched)?;
    drop(held);
    let r = &w.change.record;
    let notes = git_cmd::same_topic(dir, &r.kind, r.area.as_deref(), &r.title);
    let mut json = json!({ "key": w.key, "version": w.version, "touched": w.change.touched, "written": written, "same_topic_pending": notes });
    written_json(&mut json, &w);
    Ok(Done {
        json,
        text: format!("{} {} ({}){}", w.key, r.title, w.version, written_text(&w)),
        notes,
        warnings: w.diagnostics.warnings(),
    })
}

/// Changes a record on the version that was read and writes its export files.
pub fn save_edit(c: &mut Ctx, key: &str, base: &str, edit: Edit, cues: Option<&CueSpace>) -> Result<Done> {
    let held = c.begin()?;
    let w = c.store.edit_diagnosed(&c.cfg, key, base, edit, cues)?;
    let written = export(c, &w.change.touched)?;
    drop(held);
    let what = if w.saved { "changed" } else { "unchanged" };
    let mut json = json!({ "key": w.key, "version": w.version, "changed": w.saved, "written": written });
    written_json(&mut json, &w);
    Ok(Done {
        json,
        text: format!("{} {what} ({}){}", w.key, w.version, written_text(&w)),
        notes: Vec::new(),
        warnings: w.diagnostics.warnings(),
    })
}

/// One record or one chunk (`KEY#N`) as JSON and as text.
pub fn show(reader: &Reader, target: &str, full: bool) -> Result<(serde_json::Value, String)> {
    let (key, n) = match target.split_once('#') {
        Some((k, n)) => {
            let n = n.parse::<usize>();
            let n = n.map_err(|_| Fail::new(2, format!("«{}» is not a chunk number", &target[k.len() + 1..])))?;
            (k, Some(n))
        }
        None => (target, None),
    };
    let (memory, bare) = split_key(key);
    if let Some(name) = memory
        && !reader.volumes().iter().any(|v| v.name.as_deref() == Some(name))
    {
        bail!(Fail::new(3, format!("no include named {name} in {CONFIG}")));
    }
    let shown = reader.show(memory, bare)?;
    let (r, chunks, views) = (&shown.record, &shown.chunks, &shown.conflicts);
    let Some(n) = n else {
        let text = match &shown.conflict {
            Some(x) => conflict_one(x),
            None => record_show(r, chunks, &shown.backlinks, views, full),
        };
        return Ok((json!(shown), text));
    };
    let ch = chunks
        .iter()
        .find(|ch| ch.n == n)
        .ok_or_else(|| Fail::new(3, format!("{key} has chunks #1 to #{}", chunks.len())))?;
    Ok((
        json!({ "key": key, "version": r.version, "chunk": ch, "conflicts": views }),
        chunk_one(key, ch, views),
    ))
}

pub fn run(cli: Cli) -> Result<()> {
    let o = Out { json: cli.json };
    let dir = cli.dir.as_deref();
    // Before the work and at its end: an agent knows lb by the texts lb put into the project.
    if matches!(cli.cmd, Cmd::Context { .. } | Cmd::Check { .. } | Cmd::Status) {
        let old = crate::agent::keep_current(dir);
        let says = !cli.json && !matches!(cli.cmd, Cmd::Context { .. });
        if let Some(note) = crate::agent::note(&old).filter(|_| says) {
            eprintln!("lb: {note}");
        }
    }
    match cli.cmd {
        Cmd::Init { cm } => init(&o, dir, cm),
        Cmd::Import {
            prompt,
            area,
            apply,
            yes,
            cm,
        } => match (cm, apply) {
            (Some(cm), _) => import(&o, dir, &cm),
            (None, Some(list)) => crate::import_cmd::apply(&o, dir, &list, yes),
            (None, None) if prompt => crate::agent::import_prompt(&o, dir, area.as_deref()),
            (None, None) => crate::import_cmd::preview(&o, dir),
        },
        Cmd::Defrag { prompt } => {
            if prompt {
                return crate::agent::defrag_prompt(&o, dir);
            }
            let c = open(dir)?;
            let hs = lorebook_core::hints(&c.cfg, &c.store)?;
            let mut s: String = hs.iter().map(|h| format!("[{}] {}\n", h.rule, h.message)).collect();
            if hs.is_empty() {
                s = "memory is clean".into();
            } else {
                s += "lb defrag --prompt prints the cleaning task for an agent";
            }
            o.print(&json!({ "hints": hs }), &s);
            Ok(())
        }
        Cmd::Agent { cmd } => match cmd {
            crate::AgentCmd::Install { agents, dry_run } => crate::agent::install(&o, dir, &agents, dry_run),
            crate::AgentCmd::Uninstall { agents, dry_run } => crate::agent::uninstall(&o, dir, &agents, dry_run),
            crate::AgentCmd::Hook { client } => crate::agent::hook(&client, dir),
        },
        Cmd::Mcp => crate::agent::mcp(dir),
        Cmd::Area { cmd } => area(&o, dir, cmd),
        Cmd::Add(a) => add(&o, dir, a),
        Cmd::Edit(e) => edit(&o, dir, e),
        Cmd::Retire { key, base } => {
            let mut c = open(dir)?;
            writable(&c)?;
            if key.contains(':') {
                bail!(Fail::new(
                    6,
                    format!("{key} belongs to another repository: write it with lb -C <its folder>")
                ));
            }
            let _held = c.begin()?;
            let open_ids = |c: &Ctx| -> Result<Vec<String>> {
                let of = c.store.conflicts_of(&key)?;
                Ok(of.into_iter().filter(|x| x.is_open()).map(|x| x.id).collect())
            };
            let closed = open_ids(&c)?;
            let r = c.store.retire(&key, &base)?;
            let written = export(&mut c, std::slice::from_ref(&key))?;
            let mut s = format!("{key} retired ({})", r.version);
            if !closed.is_empty() {
                s += &format!("\nclosed {}", closed.join(", "));
            }
            o.done(
                &json!({ "key": key, "version": r.version, "state": r.state, "closed_conflicts": closed, "written": written }),
                &s,
            );
            Ok(())
        }
        Cmd::Conflict { cmd } => conflict(&o, dir, cmd),
        Cmd::Conflicts { all } => {
            let found = open(dir)?.store.conflicts(all)?;
            o.print(&json!({ "conflicts": found }), &conflict_list(&found, all));
            Ok(())
        }
        Cmd::Show { target, full } => {
            let c = open(dir)?;
            let (reader, _) = reader(c)?;
            let (json, text) = show(&reader, &target, full)?;
            o.print(&json, &text);
            Ok(())
        }
        Cmd::Search {
            words,
            kind,
            area,
            all,
            limit,
            pending,
        } => {
            let c = open(dir)?;
            let text = words.join(" ");
            if pending {
                let q = Query {
                    text,
                    kind,
                    areas: area,
                    all,
                    limit,
                    ..Query::default()
                };
                return git_cmd::search_pending(&o, dir, &c.store, &c.cfg, &q);
            }
            let s = Selection {
                kind,
                areas: area,
                states: if all { States::Every } else { States::Active },
                ..Selection::default()
            };
            let hits: Vec<_> = reader(c)?
                .0
                .search(&text, &s, limit)?
                .into_iter()
                .map(|f| f.hit)
                .collect();
            o.print(&json!({ "hits": hits }), &hit_list(&hits));
            Ok(())
        }
        Cmd::SearchEval {
            timings,
            check,
            budget_ms,
            revision,
        } => crate::search_eval::run(&o, timings, check, budget_ms, revision),
        Cmd::Context {
            paths,
            area,
            query,
            budget,
            decisions,
        } => {
            let c = open(dir)?;
            let cwd = start(dir)?;
            let mut rel = Vec::new();
            for p in &paths {
                let r = in_project(&c.repo, &cwd, p)
                    .ok_or_else(|| Fail::new(2, format!("{} is outside {}", p.display(), c.repo.display())))?;
                rel.push(r);
            }
            let inc = includes(&c)?;
            let others: Vec<(&str, &Store)> = inc.iter().map(|(n, s)| (n.as_str(), s)).collect();
            let co = Checkout::open(&c.repo, &c.cfg);
            // The commands in the answer are for the folder this one runs in.
            let folder = in_project(&c.repo, &cwd, Path::new(".")).unwrap_or_default();
            let ctx = c.store.context_from(
                &Ask {
                    paths: rel,
                    areas: area,
                    query,
                    budget,
                    decisions,
                    ..Ask::default()
                },
                &others,
                Some(&co),
                &folder,
            )?;
            o.whole(&json!(ctx), &ctx.render());
            Ok(())
        }
        Cmd::List { kind, area, all } => {
            let c = open(dir)?;
            // Conflicts have their own list; here only when asked for by kind.
            let links = kind.as_deref() == Some(CONFLICT) || c.cfg.conflict_kind().is_err();
            let mut recs = c.store.records(&Filter { kind, area, all })?;
            recs.retain(|r| links || r.kind != CONFLICT);
            let tokens = c.store.token_totals()?;
            let tok = |k: &str| tokens.get(k).copied().unwrap_or(0);
            let rows: Vec<_> = recs
                .iter()
                .map(|r| json!({ "key": r.key, "kind": r.kind, "area": r.area, "state": r.state, "title": r.title, "tokens": tok(&r.key) }))
                .collect();
            o.print(&json!(rows), &record_list(&recs, &tokens));
            Ok(())
        }
        Cmd::View => crate::view::run(&o, dir),
        Cmd::Check { cues } => {
            let from = start(dir)?;
            let repo = find(&from).ok_or_else(|| Fail::new(3, format!("no {CONFIG} here or above")))?;
            let cfg = lorebook_core::Config::parse(&std::fs::read_to_string(repo.join(CONFIG))?)?;
            let cues = conditions(dir, &cues)?;
            // The store may not load the export; what it keeps of git's history still serves.
            let store = crate::ctx::store_path(&repo)
                .and_then(|p| Ok(Store::open(&p, &cfg)?))
                .ok();
            let co = Checkout::open(&repo, &cfg);
            let checked = check_diagnosed(&cfg, &repo.join(&cfg.root), &co, store.as_ref(), cues.as_ref())?;
            let (mut found, audit) = (checked.findings, checked.audit);
            let c = open(dir).ok();
            // The export does not carry conflicts with records that are never exported.
            for w in c.iter().flat_map(|c| c.store.conflict_warnings().unwrap_or_default()) {
                if !found.iter().any(|f| f.rule == w.rule && f.key == w.key) {
                    found.push(w);
                }
            }
            let errors = found.iter().filter(|f| f.severity == Severity::Error).count();
            let note = c
                .filter(|_| errors == 0)
                .and_then(|c| crate::agent::cleaning_note(&c.store, &c.cfg));
            let mut text = findings(&found);
            if let Some((_, n)) = &note {
                text = format!("{}\n{n}", text.trim_end());
            }
            let more = audit_text(&audit);
            if !more.is_empty() {
                text = format!("{}\n{more}", text.trim_end());
            }
            o.print(
                &json!({ "findings": found, "errors": errors, "warnings": found.len() - errors, "cleaning_hints": note.map(|n| n.0).unwrap_or(0),
                    "diagnostics": audit_json(&audit), "new_warnings": audit.warnings(), "cues": cue_counts(&audit) }),
                &text,
            );
            if errors > 0 {
                std::process::exit(4);
            }
            if audit.warnings() > 0 {
                std::process::exit(WARNED);
            }
            Ok(())
        }
        Cmd::Sync => {
            let c = open(dir)?;
            let n = c
                .store
                .records(&Filter {
                    all: true,
                    ..Filter::default()
                })?
                .len();
            o.print(
                &json!({ "records": n }),
                &format!("{n} records, store up to date with {}", c.root.display()),
            );
            Ok(())
        }
        Cmd::Status => git_cmd::status_cmd(&o, dir),
        Cmd::Renumber { dry_run } => git_cmd::renumber_cmd(&o, dir, dry_run),
        Cmd::History { key, limit } => git_cmd::history_cmd(&o, dir, &key, limit),
        Cmd::Stale => git_cmd::stale_cmd(&o, dir),
        Cmd::Refs { cmd } => crate::refs_cmd::run(&o, dir, cmd),
        Cmd::Pending => git_cmd::pending_cmd(&o, dir),
        Cmd::Adopt { files } => {
            let from = start(dir)?;
            let repo = find(&from).ok_or_else(|| Fail::new(3, format!("no {CONFIG} here or above")))?;
            let cfg = lorebook_core::Config::parse(&std::fs::read_to_string(repo.join(CONFIG))?)?;
            if cfg.owner.is_some() {
                writable(&open(dir)?)?;
            }
            let changed = adopt(&repo.join(&cfg.root), &files)?;
            let c = open(dir)?;
            drop(c);
            o.print(
                &json!({ "adopted": changed }),
                &if changed.is_empty() {
                    "nothing to adopt".to_string()
                } else {
                    format!("adopted:\n  {}", changed.join("\n  "))
                },
            );
            Ok(())
        }
    }
}

/// The host's description of conditions, read and checked before anything is written.
fn conditions(dir: Option<&Path>, a: &CuesArg) -> Result<Option<CueSpace>> {
    let Some(file) = &a.cues else { return Ok(None) };
    let text = read_input(dir, file)?;
    let cues = CueSpace::parse(&text).map_err(|e| Fail::new(2, format!("{}: {e}", file.display())))?;
    Ok(Some(cues))
}

fn one_stdin(t: &Text, c: &CuesArg) -> Result<()> {
    let stdin = |p: &Option<std::path::PathBuf>| p.as_ref().is_some_and(|p| p.as_os_str() == "-");
    if stdin(&t.file) && stdin(&c.cues) {
        bail!(Fail::new(2, "--file and --cues cannot both read stdin"));
    }
    Ok(())
}

/// A lesson has its text from its fields: other texts given with them would be lost.
fn only_fields(taken: &[(&str, bool)]) -> Result<()> {
    let extra: Vec<&str> = taken.iter().filter(|(_, given)| *given).map(|(n, _)| *n).collect();
    if !extra.is_empty() {
        bail!(Fail::new(
            2,
            format!(
                "leave out {}: a lesson given by its fields has its area, title, short part and body from --cue-area, \
                 the other --cue options, --lesson and --evidence",
                extra.join(", ")
            )
        ));
    }
    Ok(())
}

/// The lesson with the given fields put in.
fn with_fields(mut l: NewLesson, a: LessonArgs) -> NewLesson {
    if !a.areas.is_empty() {
        l.cue.areas = a.areas;
    }
    if !a.stacks.is_empty() {
        l.cue.stacks = a.stacks;
    }
    if a.role.is_some() {
        l.cue.role = a.role;
    }
    l.cue.failure = a.failure.unwrap_or(l.cue.failure);
    l.lesson = a.lesson.unwrap_or(l.lesson);
    l.evidence = a.evidence.unwrap_or(l.evidence);
    l
}

fn add(o: &Out, dir: Option<&Path>, a: AddArgs) -> Result<()> {
    let mut c = open(dir)?;
    writable(&c)?;
    one_stdin(&a.text, &a.cues)?;
    let cues = conditions(dir, &a.cues)?;
    let mut new = if a.lesson.given() {
        if a.kind != LESSON {
            bail!(Fail::new(
                2,
                "--cue options, --lesson and --evidence need --kind lesson"
            ));
        }
        only_fields(&[
            ("--area", a.area.is_some()),
            ("--title", a.title.is_some()),
            ("--short", !a.short.is_empty()),
            ("--text", a.text.text.is_some()),
            ("--file", a.text.file.is_some()),
            ("--slug", a.slug.is_some()),
        ])?;
        c.cfg.kind(LESSON)?;
        let l = NewLesson {
            author: a.who.author,
            human: a.who.human,
            at: today(),
            ..NewLesson::default()
        };
        c.store.lesson_record(&with_fields(l, a.lesson))?
    } else {
        New {
            kind: a.kind,
            area: a.area,
            title: a.title.unwrap_or_default(),
            short: a.short,
            body: body(&a.text)?.unwrap_or_default(),
            slug: a.slug,
            author: a.who.author,
            human: a.who.human,
            at: today(),
            ..New::default()
        }
    };
    (new.replaces, new.why, new.refs, new.adr) = (a.replaces, a.why, a.refs, a.adr);
    let done = save_new(dir, &mut c, new, cues.as_ref())?;
    for n in done.notes.iter().filter(|_| !o.json) {
        eprintln!("lb: note: {n}");
    }
    o.done(&done.json, &done.text);
    finish(c, done.warnings)
}

fn edit(o: &Out, dir: Option<&Path>, e: EditArgs) -> Result<()> {
    let mut c = open(dir)?;
    writable(&c)?;
    one_stdin(&e.text, &e.cues)?;
    let cues = conditions(dir, &e.cues)?;
    let mut edit = if e.lesson.given() {
        only_fields(&[
            ("--area", e.area.is_some()),
            ("--title", e.title.is_some()),
            ("--short", e.short.is_some()),
            ("--text", e.text.text.is_some()),
            ("--file", e.text.file.is_some()),
        ])?;
        let cur = c.store.record(&e.key)?;
        if cur.version != e.base {
            bail!(Error::Stale {
                key: e.key,
                base: e.base,
                current: cur.version,
            });
        }
        let l = NewLesson {
            author: e.who.author,
            human: e.who.human,
            at: today(),
            ..lesson_of(&cur, &e.lesson)?
        };
        c.store.lesson_edit(&e.key, &with_fields(l, e.lesson))?
    } else {
        Edit {
            title: e.title,
            short: e.short,
            body: body(&e.text)?,
            area: e.area,
            author: e.who.author,
            human: e.who.human,
            at: today(),
            ..Edit::default()
        }
    };
    let list = |items: Vec<String>, clear: bool| (clear || !items.is_empty()).then_some(items);
    edit.why = list(e.why, e.no_why);
    edit.refs = list(e.refs, e.no_refs);
    edit.adr = (e.adr || e.no_adr).then_some(e.adr);
    let done = save_edit(&mut c, &e.key, &e.base, edit, cues.as_ref())?;
    o.done(&done.json, &done.text);
    finish(c, done.warnings)
}

/// The lesson an edit starts from. One written by hand has no fields to keep, so the edit
/// gives the whole text: a part of it is never lost silently.
fn lesson_of(r: &Record, a: &LessonArgs) -> Result<NewLesson> {
    if r.kind != LESSON {
        bail!(Fail::new(
            2,
            format!(
                "{} is a {}: --cue options, --lesson and --evidence are for lessons",
                r.key, r.kind
            )
        ));
    }
    match NewLesson::of(r) {
        Some(l) => Ok(l),
        None if a.lesson.is_some() && a.evidence.is_some() => Ok(NewLesson {
            // The free text of the old cue goes with the old title.
            cue: Cue {
                text: String::new(),
                ..Cue::of(r)
            },
            ..NewLesson::default()
        }),
        None => bail!(Fail::new(
            6,
            format!(
                "{} was written as free text: read it with lb show {} --full and give both --lesson and --evidence",
                r.key, r.key
            )
        )),
    }
}

/// Ends a write: 8 when there is something to look at. The store is closed before that.
fn finish(c: Ctx, warnings: usize) -> Result<()> {
    drop(c);
    if warnings > 0 {
        std::process::exit(WARNED);
    }
    Ok(())
}

fn conflict(o: &Out, dir: Option<&Path>, cmd: ConflictCmd) -> Result<()> {
    let mut c = open(dir)?;
    writable(&c)?;
    let _held = c.begin()?;
    let done = |c: &mut Ctx, ch: &ConflictChange, changed: &str, verb: &str| -> Result<()> {
        let written = export(c, &ch.touched)?;
        let now = !ch.touched.is_empty();
        let head = if now { verb } else { "is there already" };
        o.done(
            &json!({ "conflict": ch.conflict, changed: now, "written": written }),
            &format!("{} {head}\n{}", ch.conflict.id, conflict_one(&ch.conflict)),
        );
        Ok(())
    };
    match cmd {
        ConflictCmd::Add { a, b, reason, who } => {
            let n = NewConflict {
                a,
                b,
                reason,
                author: who.author,
                human: who.human,
                at: today(),
            };
            let ch = c.store.add_conflict(&c.cfg, n)?;
            done(&mut c, &ch, "created", "added")
        }
        ConflictCmd::Resolve { id, base, reason, who } => {
            let n = Resolution {
                explanation: reason,
                author: who.author,
                human: who.human,
                at: today(),
            };
            let ch = c.store.resolve_conflict(&c.cfg, &id, &base, n)?;
            done(&mut c, &ch, "changed", "resolved")
        }
    }
}

fn init(o: &Out, dir: Option<&Path>, cm: bool) -> Result<()> {
    let here = start(dir)?;
    if here.join(CONFIG).exists() {
        bail!(Fail::new(6, format!("{} exists", here.join(CONFIG).display())));
    }
    std::fs::create_dir_all(&here)?;
    if cm {
        if !here.join("docs/memory").is_dir() {
            bail!(Fail::new(
                3,
                format!("no docs/memory/ in {}: is it a cm project?", here.display())
            ));
        }
        std::fs::write(here.join(CONFIG), lorebook_core::CM_INIT_TEXT)?;
        let c = open(dir)?;
        let n = c.store.records(&Filter::default())?.len();
        o.done(
            &json!({ "config": here.join(CONFIG), "root": c.root, "owner": "cm", "records": n }),
            &format!("lorebook.toml made: lb reads cm's docs/memory ({n} active records) and leaves writes to cm"),
        );
        return Ok(());
    }
    std::fs::write(here.join(CONFIG), INIT_TEXT)?;
    std::fs::create_dir_all(here.join(".lorebook/areas"))?;
    o.done(
        &json!({ "config": here.join(CONFIG), "root": here.join(".lorebook") }),
        "lorebook.toml and .lorebook/ made; next: lb area add <key> --title … --about …",
    );
    Ok(())
}

fn import(o: &Out, dir: Option<&Path>, src: &Path) -> Result<()> {
    let mut c = open(dir)?;
    writable(&c)?;
    let src = start(dir)?.join(src);
    if !src.join("decisions").is_dir() && !src.join("areas").is_dir() {
        bail!(Fail::new(
            3,
            format!("{} is not a cm export (no decisions/ or areas/)", src.display())
        ));
    }
    let _held = c.begin()?;
    // cm's kinds go into lorebook.toml once the import is done, so the memory can hold them.
    let mut added = Vec::new();
    for (name, def) in lorebook_core::cm_kinds() {
        if !c.cfg.kinds.contains_key(&name) {
            c.cfg.kinds.insert(name.clone(), def);
            added.push(name);
        }
    }
    let rep = lorebook_core::import_cm(&c.cfg, &mut c.store, &src)?;
    if !added.is_empty() {
        let path = c.repo.join(CONFIG);
        let mut text = std::fs::read_to_string(&path)?;
        for name in &added {
            text += &lorebook_core::kind_text(name, &c.cfg.kinds[name]);
        }
        std::fs::write(&path, text)?;
    }
    let files = c.store.export(&c.cfg)?;
    let written = c.store.write_export(&c.root, &files)?;
    let mut s = format!(
        "imported {} areas and {} records from {}",
        rep.areas,
        rep.records,
        src.display()
    );
    if !added.is_empty() {
        s += &format!("\nkinds added to lorebook.toml: {}", added.join(", "));
    }
    if rep.links_completed > 0 {
        s += &format!(
            "\n{} replaces links added where cm wrote only replaced_by",
            rep.links_completed
        );
    }
    for (from, to) in &rep.why_dropped {
        s += &format!("\nwhy link {from} → {to} dropped: it closed a cycle with replaces");
    }
    for f in &rep.skipped {
        s += &format!("\nskipped {}: {}", f.path.as_deref().unwrap_or(""), f.message);
    }
    o.done(
        &json!({ "areas": rep.areas, "records": rep.records, "links_completed": rep.links_completed, "why_dropped": rep.why_dropped, "skipped": rep.skipped, "kinds_added": added, "written": written.len() }),
        &s,
    );
    Ok(())
}

fn area(o: &Out, dir: Option<&Path>, cmd: Option<AreaCmd>) -> Result<()> {
    let mut c = open(dir)?;
    match cmd {
        None => {
            let areas = c.store.areas()?;
            let mut counts = Vec::new();
            for a in &areas {
                let n = c
                    .store
                    .records(&Filter {
                        area: Some(a.key.clone()),
                        ..Filter::default()
                    })?
                    .len();
                counts.push(n);
            }
            let rows: Vec<_> = areas
                .iter()
                .zip(&counts)
                .map(|(a, n)| json!({ "area": a, "records": n }))
                .collect();
            o.print(&json!(rows), &area_list(&areas, &counts));
        }
        Some(AreaCmd::Show { key }) => {
            let a = c.store.area(&key)?;
            let recs = c.store.records(&Filter {
                area: Some(key.clone()),
                ..Filter::default()
            })?;
            let spec = recs.iter().find(|r| r.kind == "spec").map(|r| r.key.clone());
            let spec_chunks = match &spec {
                Some(k) => c.store.chunks(k)?,
                None => vec![],
            };
            o.print(
                &json!({ "area": a, "spec": spec, "spec_chunks": spec_chunks, "records": recs.iter().map(|r| json!({"key": r.key, "kind": r.kind, "title": r.title})).collect::<Vec<_>>() }),
                &area_show(&a, &spec_chunks, &recs),
            );
        }
        Some(AreaCmd::Add { key, a }) => {
            writable(&c)?;
            let _held = c.begin()?;
            let title = a
                .title
                .clone()
                .ok_or_else(|| Fail::new(2, "a new area needs --title"))?;
            let area = Area {
                key: key.clone(),
                title,
                position: a.position.unwrap_or(c.store.areas()?.len() as i64 + 1),
                parent: a.parent.clone(),
                paths: a.paths.clone(),
                about: a.about.clone().unwrap_or_default(),
            };
            c.store.add_area(area)?;
            let written = export(&mut c, &[format!("area:{key}")])?;
            o.done(
                &json!({ "area": key, "written": written }),
                &format!("area {key} added"),
            );
        }
        Some(AreaCmd::Set { key, a }) => {
            writable(&c)?;
            let _held = c.begin()?;
            let mut area = c.store.area(&key)?;
            apply(&mut area, a);
            c.store.put_area(area)?;
            let written = export(&mut c, &[format!("area:{key}")])?;
            o.done(
                &json!({ "area": key, "written": written }),
                &format!("area {key} changed"),
            );
        }
    }
    Ok(())
}

fn apply(area: &mut Area, a: AreaArgs) {
    if let Some(t) = a.title {
        area.title = t;
    }
    if let Some(t) = a.about {
        area.about = t;
    }
    if let Some(p) = a.parent {
        area.parent = (!p.is_empty()).then_some(p);
    }
    if a.no_paths || !a.paths.is_empty() {
        area.paths = a.paths;
    }
    if let Some(p) = a.position {
        area.position = p;
    }
}
