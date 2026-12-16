//! The commands of lb.

use std::io::Read as _;
use std::path::Path;

use anyhow::{Result, bail};
use lorebook_core::{Area, Ask, Edit, Filter, INIT_TEXT, New, Query, adopt, check, date_of_unix};
use serde_json::json;

use crate::ctx::{CONFIG, Ctx, find, open, repo_relative, start};
use crate::fail::Fail;
use crate::git_cmd;
use crate::out::{Out, area_list, area_show, chunk_one, findings, hit_list, record_list, record_show};
use crate::{AreaArgs, AreaCmd, Cli, Cmd, Text};

fn today() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    date_of_unix(secs)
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
fn writable(c: &Ctx) -> Result<()> {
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

fn export(c: &mut Ctx, keys: &[String]) -> Result<Vec<String>> {
    let files = c.store.export_keys(&c.cfg, keys)?;
    Ok(c.store.write_export(&c.root, &files)?)
}

pub fn run(cli: Cli) -> Result<()> {
    let o = Out { json: cli.json };
    let dir = cli.dir.as_deref();
    match cli.cmd {
        Cmd::Init => init(&o, dir),
        Cmd::Area { cmd } => area(&o, dir, cmd),
        Cmd::Add(a) => {
            let mut c = open(dir)?;
            writable(&c)?;
            let new = New {
                kind: a.kind,
                area: a.area,
                title: a.title,
                short: a.short,
                body: body(&a.text)?.unwrap_or_default(),
                slug: a.slug,
                replaces: a.replaces,
                why: a.why,
                refs: a.refs,
                adr: a.adr,
                author: a.who.author,
                human: a.who.human,
                at: today(),
            };
            let ch = c.store.add(&c.cfg, new)?;
            let written = export(&mut c, &ch.touched)?;
            let warn = git_cmd::same_topic(dir, &ch.record.kind, ch.record.area.as_deref(), &ch.record.title);
            for w in &warn {
                if !o.json {
                    eprintln!("lb: note: {w}");
                }
            }
            o.done(
                &json!({ "key": ch.record.key, "version": ch.record.version, "touched": ch.touched, "written": written, "same_topic_pending": warn }),
                &format!("{} {} ({})", ch.record.key, ch.record.title, ch.record.version),
            );
            Ok(())
        }
        Cmd::Edit(e) => {
            let mut c = open(dir)?;
            writable(&c)?;
            let list = |items: Vec<String>, clear: bool| (clear || !items.is_empty()).then_some(items);
            let edit = Edit {
                title: e.title,
                short: e.short,
                body: body(&e.text)?,
                area: e.area,
                why: list(e.why, e.no_why),
                refs: list(e.refs, e.no_refs),
                adr: if e.adr {
                    Some(true)
                } else if e.no_adr {
                    Some(false)
                } else {
                    None
                },
                author: e.who.author,
                human: e.who.human,
                at: today(),
            };
            let ch = c.store.edit(&c.cfg, &e.key, &e.base, edit)?;
            let written = export(&mut c, &ch.touched)?;
            let what = if ch.touched.is_empty() { "unchanged" } else { "changed" };
            o.done(
                &json!({ "key": ch.record.key, "version": ch.record.version, "changed": !ch.touched.is_empty(), "written": written }),
                &format!("{} {what} ({})", ch.record.key, ch.record.version),
            );
            Ok(())
        }
        Cmd::Show { target, full } => {
            let c = open(dir)?;
            let (key, n) = match target.split_once('#') {
                Some((k, n)) => (
                    k.to_string(),
                    Some(
                        n.parse::<usize>()
                            .map_err(|_| Fail::new(2, format!("«{n}» is not a chunk number")))?,
                    ),
                ),
                None => (target.clone(), None),
            };
            let r = c.store.record(&key)?;
            let chunks = c.store.chunks(&key)?;
            match n {
                Some(n) => {
                    let ch = chunks
                        .iter()
                        .find(|ch| ch.n == n)
                        .ok_or_else(|| Fail::new(3, format!("{key} has chunks #1 to #{}", chunks.len())))?;
                    o.print(
                        &json!({ "key": key, "version": r.version, "chunk": ch }),
                        &chunk_one(&key, ch),
                    );
                }
                None => {
                    let back = c.store.backlinks(&key)?;
                    o.print(
                        &json!({ "record": r, "chunks": chunks, "backlinks": back }),
                        &record_show(&r, &chunks, &back, full),
                    );
                }
            }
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
            let q = Query {
                text: words.join(" "),
                kind,
                areas: area,
                all,
                limit,
                per_record: 0,
            };
            if pending {
                return git_cmd::search_pending(&o, dir, &c.store, &c.cfg, &q);
            }
            let hits = c.store.search(&q)?;
            o.print(&json!({ "hits": hits }), &hit_list(&hits));
            Ok(())
        }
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
                let r = repo_relative(&c.repo, &cwd, p)
                    .ok_or_else(|| Fail::new(2, format!("{} is outside {}", p.display(), c.repo.display())))?;
                rel.push(r);
            }
            let ctx = c.store.context(&Ask {
                paths: rel,
                areas: area,
                query,
                budget,
                decisions,
            })?;
            o.print(&json!(ctx), &ctx.render());
            Ok(())
        }
        Cmd::List { kind, area, all } => {
            let c = open(dir)?;
            let recs = c.store.records(&Filter { kind, area, all })?;
            let tokens = c.store.token_totals()?;
            let tok = |k: &str| tokens.get(k).copied().unwrap_or(0);
            let rows: Vec<_> = recs
                .iter()
                .map(|r| json!({ "key": r.key, "kind": r.kind, "area": r.area, "state": r.state, "title": r.title, "tokens": tok(&r.key) }))
                .collect();
            o.print(&json!(rows), &record_list(&recs, &tokens));
            Ok(())
        }
        Cmd::Check => {
            let from = start(dir)?;
            let repo = find(&from).ok_or_else(|| Fail::new(3, format!("no {CONFIG} here or above")))?;
            let cfg = lorebook_core::Config::parse(&std::fs::read_to_string(repo.join(CONFIG))?)?;
            let found = check(&cfg, &repo.join(&cfg.root), &repo)?;
            o.print(&json!({ "findings": found }), &findings(&found));
            if !found.is_empty() {
                std::process::exit(4);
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

fn init(o: &Out, dir: Option<&Path>) -> Result<()> {
    let here = start(dir)?;
    if here.join(CONFIG).exists() {
        bail!(Fail::new(6, format!("{} exists", here.join(CONFIG).display())));
    }
    std::fs::create_dir_all(&here)?;
    std::fs::write(here.join(CONFIG), INIT_TEXT)?;
    std::fs::create_dir_all(here.join(".lorebook/areas"))?;
    o.done(
        &json!({ "config": here.join(CONFIG), "root": here.join(".lorebook") }),
        "lorebook.toml and .lorebook/ made; next: lb area add <key> --title … --about …",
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
    if !a.paths.is_empty() {
        area.paths = a.paths;
    }
    if let Some(p) = a.position {
        area.position = p;
    }
}
