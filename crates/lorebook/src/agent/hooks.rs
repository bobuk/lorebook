//! `lb agent hook`: one event of an agent in, memory for the agent or nothing out.
//!
//! The rules: the whole run stays under 200 ms, nothing but the answer is ever printed, and
//! whatever goes wrong the agent goes on as if there were no hook. A thread does the work and
//! the main one only watches the clock, so nothing the work waits for can hold the agent:
//! stdin, a lock or a slow disk. Git is asked beside the work ([`Looking`]) and waited for only a
//! part of the time.
//!
//! What a hook adds to an *allowed* edit reaches the model after the change (seen with Claude
//! Code 2.1.354 and Codex 0.171.0; Gemini CLI 0.74.1 drops it). So an edit that has unread
//! memory is refused once with that memory as the reason, and the agent makes it again.

use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::Result;
use lorebook_core::{Ask, Checkout, Config, Deliveries, Git, Occasion, Scope, Store, count, words};
use serde_json::{Value, json};

use super::Client;
use super::clock::{Receiver, Sender, age, channel};
use crate::ctx::{Place, in_project, included, locate, store_path};

/// Tokens of a whole message, with its lead.
pub const HOOK_BUDGET: usize = 2000;
/// Claude Code and Codex cut a hook's text at about 10000 characters, Cursor drops a longer one.
const MAX_BYTES: usize = 9800;
/// What a run may take, as the agent sees it.
pub const DEADLINE_MS: u64 = 200;
/// After this no answer is given, and after the second the run ends whatever is left to do. The
/// rest of [`DEADLINE_MS`] is for the start and the end of the process and for a clock that is
/// late: on a busy Mac each takes 10 to 30 ms.
const ANSWER: Duration = Duration::from_millis(DEADLINE_MS - 90);
const END: Duration = Duration::from_millis(DEADLINE_MS - 70);
/// The most of the start of the process that counts. A wrapper that becomes lb gives it its own
/// age; without a limit such an lb would never have time for an answer.
const START: Duration = Duration::from_millis(DEADLINE_MS - 150);
/// How long the choice waits for git to say what moved. When nothing did, the links are right
/// without it; after a move they are as any command last saw them.
const LINKS: Duration = Duration::from_millis(DEADLINE_MS - 160);
/// How long a start waits for git to say what the work is: without it there is little to choose
/// by. The choice itself takes 10 to 20 ms.
const SIGNALS: Duration = Duration::from_millis(DEADLINE_MS - 115);
/// A claim outlives the run that made it, and not much more.
const HOLD_MS: i64 = 1000;
/// Sessions this old are over.
const KEEP_MS: i64 = 30 * 24 * 3600 * 1000;
/// Changed files that say what the work is about, at most.
const FILES: usize = 40;

const START_LEAD: &str = "Project memory (lorebook) for the work that is open in this checkout, chosen by its changed files and the name of its branch. Before you change other files: `lb context <files>`.\n\n";
const EDIT_LEAD: &str = "lorebook: this edit was NOT made yet. The first edit in a part of the project waits once, so that you read what the memory of the project says about it. Read this, then make the edit again, changed if the memory asks for it.\n\n";

/// What happened, the same for every agent.
#[derive(Debug, PartialEq, Eq)]
enum Moment {
    /// `anew`: the session lost what it was given before.
    Start { anew: bool },
    /// The files that will change, as the agent names them.
    Edit(Vec<String>),
}

#[derive(Debug, PartialEq, Eq)]
struct Event {
    session: String,
    cwd: Option<PathBuf>,
    moment: Moment,
}

/// The files of a patch in the format of `apply_patch`.
fn patched(patch: &str) -> Vec<String> {
    const MARKS: [&str; 4] = [
        "*** Add File: ",
        "*** Update File: ",
        "*** Delete File: ",
        "*** Move to: ",
    ];
    let of = |l: &str| {
        MARKS
            .iter()
            .find_map(|m| l.strip_prefix(m))
            .map(|p| p.trim().to_string())
    };
    let mut out: Vec<String> = Vec::new();
    for p in patch.lines().filter_map(of) {
        if !p.is_empty() && !out.contains(&p) {
            out.push(p);
        }
    }
    out
}

/// Reads an event; `None` for one that brings nothing.
fn event(client: Client, v: &Value) -> Option<Event> {
    let text = |k: &str| v.get(k).and_then(Value::as_str).filter(|s| !s.is_empty());
    // Cursor runs the hooks of .claude/settings.json too, and it has its own.
    if client != Client::Cursor && v.get("cursor_version").is_some() {
        return None;
    }
    let name = text("hook_event_name")?;
    let moment = if name == client.start_event() {
        Moment::Start {
            anew: matches!(text("source"), Some("clear" | "compact")),
        }
    } else if client.edit_event() == Some(name) {
        let (tool, input) = (text("tool_name")?, v.get("tool_input")?);
        let field = |k: &str| input.get(k).and_then(Value::as_str).map(String::from);
        let files = match (client, tool) {
            (Client::Codex, "apply_patch") => patched(&field("command")?),
            (Client::Claude, "NotebookEdit") => vec![field("notebook_path")?],
            (Client::Claude, "Write" | "Edit" | "MultiEdit") => vec![field("file_path")?],
            (Client::Gemini, "write_file" | "replace") => vec![field("file_path")?],
            _ => return None,
        };
        if files.is_empty() {
            return None;
        }
        Moment::Edit(files)
    } else {
        return None;
    };
    // Without a session nobody can say what it has read. An agent inside a session has a
    // context of its own.
    let id = match client {
        Client::Cursor => text("conversation_id").or(text("session_id"))?,
        _ => text("session_id")?,
    };
    let inner = text("agent_id").map(|a| format!("/{a}")).unwrap_or_default();
    let roots = v.get("workspace_roots").and_then(|r| r.get(0)).and_then(Value::as_str);
    Some(Event {
        session: format!("{}:{id}{inner}", client.key()),
        cwd: text("cwd").or(roots).map(PathBuf::from),
        moment,
    })
}

/// The answer of an agent's protocol that carries a text.
fn answer(client: Client, moment: &Moment, text: &str) -> Value {
    let event = match moment {
        Moment::Start { .. } => client.start_event(),
        Moment::Edit(_) => client.edit_event().unwrap_or_default(),
    };
    match (client, moment) {
        (Client::Cursor, _) => json!({ "additional_context": text }),
        (_, Moment::Start { .. }) => {
            json!({ "hookSpecificOutput": { "hookEventName": event, "additionalContext": text } })
        }
        (Client::Gemini, _) => json!({ "decision": "deny", "reason": text }),
        _ => json!({ "hookSpecificOutput": {
            "hookEventName": event, "permissionDecision": "deny", "permissionDecisionReason": text,
        } }),
    }
}

/// What git says about the checkout, as far as it said it in time.
#[derive(Default)]
struct Look {
    /// Files that are not as in the last commit.
    changed: Vec<String>,
    /// Files that the branch changed since it left main.
    landed: Vec<String>,
}

/// Asks git beside the work, so that a slow one costs what it knows and not the memory: links
/// then lead where they led when any command last looked.
struct Looking {
    changed: Receiver<Vec<String>>,
    landed: Receiver<Vec<String>>,
    links: Receiver<()>,
}

impl Looking {
    /// `start`: also what the work is about. The store is opened anew: this can take longer
    /// than the answer.
    fn begin(repo: &Path, cfg: &Config, store: &Path, start: bool) -> Result<Looking> {
        let (tell_changed, changed) = channel()?;
        let (tell_landed, landed) = channel()?;
        let (tell_links, links) = channel()?;
        let (dir, config, store) = (repo.to_path_buf(), cfg.clone(), store.to_path_buf());
        std::thread::spawn(move || -> Result<()> {
            let co = Checkout::open(&dir, &config);
            let mut now = co.changes()?;
            tell_changed.send(std::mem::take(&mut now.touched));
            // Of a clone that nobody has asked yet the memory itself comes first.
            if store.is_file() {
                Store::open(&store, &config)?.refresh_links_from(&co, &now)?;
            }
            tell_links.send(());
            Ok(())
        });
        if start {
            let (git, main) = (Git { dir: repo.into() }, cfg.git.main.clone());
            std::thread::spawn(move || {
                let main = git.main_ref(main.as_deref())?;
                if git.branch().as_ref() == Some(&main) {
                    return None;
                }
                let since = format!("{main}...HEAD");
                let out = git.run(&["diff", "--name-only", "-z", "--relative", &since]).ok()?;
                tell_landed.send(out.split('\0').filter(|s| !s.is_empty()).map(String::from).collect());
                Some(())
            });
        }
        Ok(Looking { changed, landed, links })
    }

    fn files(&self, end: Instant) -> Look {
        Look {
            changed: self.changed.until(end).unwrap_or_default(),
            landed: self.landed.until(end).unwrap_or_default(),
        }
    }
}

/// What the checkout says about the work: the files that changed and the name of the branch.
fn signals(repo: &Path, cwd: &Path, cfg: &Config, look: Look) -> Ask {
    let export = format!("{}/", cfg.root.trim_start_matches("./").trim_end_matches('/'));
    let mut paths: Vec<String> = Vec::new();
    let here = in_project(repo, cwd, Path::new(".")).filter(|p| !p.is_empty());
    for p in here.into_iter().chain(look.changed).chain(look.landed) {
        if paths.len() < FILES && !format!("{p}/").starts_with(&export) && !paths.contains(&p) {
            paths.push(p);
        }
    }
    let branch = Git { dir: repo.into() }.branch();
    Ask {
        paths,
        query: branch.as_deref().and_then(topic),
        ..Ask::default()
    }
}

/// The topic in the name of a branch; one word says too little.
fn topic(branch: &str) -> Option<String> {
    let last = branch.rsplit('/').next().unwrap_or(branch);
    let says = |w: &&str| w.chars().filter(|c| c.is_alphabetic()).count() > 2;
    let said: Vec<&str> = words(last).filter(says).collect();
    (said.len() > 1).then(|| said.join(" "))
}

fn now_ms() -> i64 {
    let d = SystemTime::now().duration_since(UNIX_EPOCH);
    d.map_or(0, |d| d.as_millis() as i64)
}

/// Does the work: sends the answer, waits to hear that it was given, and remembers it.
fn work(
    client: Client,
    dir: Option<&Path>,
    begin: Instant,
    say: &Sender<Value>,
    given: &mpsc::Receiver<bool>,
) -> Result<()> {
    let mut raw = Vec::new();
    std::io::stdin().lock().read_to_end(&mut raw)?;
    let Some(e) = event(client, &serde_json::from_slice(&raw)?) else {
        return Ok(());
    };
    let cwd = match (dir, &e.cwd) {
        (Some(d), _) => crate::ctx::start(Some(d))?,
        (None, Some(cwd)) => cwd.clone(),
        (None, None) => std::env::current_dir()?,
    };
    let Place { repo, cfg, root, .. } = locate(Some(&cwd))?;
    // cm gives its agents the memory itself (decision 22).
    if cfg.owner.as_deref() == Some("cm") {
        return Ok(());
    }
    let mut paths: Vec<String> = Vec::new();
    if let Moment::Edit(files) = &e.moment {
        for p in files.iter().filter_map(|f| in_project(&repo, &cwd, Path::new(f))) {
            if !p.is_empty() && !paths.contains(&p) {
                paths.push(p);
            }
        }
        if paths.is_empty() {
            return Ok(());
        }
    }
    let start = matches!(e.moment, Moment::Start { .. });
    let file = store_path(&repo)?;
    let looking = Looking::begin(&repo, &cfg, &file, start)?;
    // The tokenizer takes the longest to load: by the time a text is chosen it is there.
    std::thread::spawn(|| count("lorebook"));
    let (ask, lead) = if start {
        (signals(&repo, &cwd, &cfg, looking.files(begin + SIGNALS)), START_LEAD)
    } else {
        let ask = Ask {
            paths,
            ..Ask::default()
        };
        (ask, EDIT_LEAD)
    };
    if ask.paths.is_empty() && ask.query.is_none() {
        return Ok(());
    }
    let ask = Ask {
        budget: HOOK_BUDGET,
        ..ask
    };
    let mut store = Store::open(&file, &cfg)?;
    store.sync(&cfg, &root)?;
    // Only a query reads the included memories.
    let volumes = match ask.query {
        Some(_) => included(&repo, &cfg)?.0,
        None => Vec::new(),
    };
    let others: Vec<(&str, &Store)> = volumes
        .iter()
        .filter_map(|v| Some((v.name.as_deref()?, &v.store)))
        .collect();
    let co = Checkout::open(&repo, &cfg).as_seen();
    let folder = in_project(&repo, &cwd, Path::new(".")).unwrap_or_default();

    let mut state = Deliveries::open(&file.with_file_name("sessions.db"), ANSWER)?;
    let scope = Scope {
        project: repo.to_string_lossy().into_owned(),
        worktree: file.to_string_lossy().into_owned(),
        session: e.session,
    };
    if e.moment == (Moment::Start { anew: true }) {
        state.forget(&scope)?;
    }
    looking.links.until(begin + LINKS);
    let now = now_ms();
    let occasion = Occasion {
        scope: &scope,
        ask: &ask,
        lead,
        max_bytes: MAX_BYTES,
        now,
        hold: HOLD_MS,
    };
    let Some(d) = store.deliver(&mut state, &occasion, &others, Some(&co), &folder)? else {
        return Ok(());
    };
    say.send(answer(client, &e.moment, &d.text));
    match given.recv() {
        Ok(true) => state.confirm(&d)?,
        _ => state.release(&d)?,
    }
    if start {
        state.prune(now - KEEP_MS)?;
    }
    Ok(())
}

/// Prints the answer; whether it went out whole.
fn give(v: &Value) -> bool {
    let mut out = std::io::stdout().lock();
    writeln!(out, "{v}").and_then(|()| out.flush()).is_ok()
}

pub fn run(client: &str, dir: Option<&Path>) -> ! {
    let now = Instant::now();
    let begin = age(START).and_then(|a| now.checked_sub(a)).unwrap_or(now);
    // Nothing of a failure may be seen, not even that of a bug.
    std::panic::set_hook(Box::new(|_| {}));
    let client = Client::parse(client);
    if speak(client, dir, begin).is_none() && client == Some(Client::Cursor) {
        // Cursor wants JSON also when there is nothing to say.
        give(&json!({}));
    }
    std::process::exit(0)
}

/// Gives the answer that the work has in time; `None` when there is none.
fn speak(client: Option<Client>, dir: Option<&Path>, begin: Instant) -> Option<()> {
    let client = client?;
    let (say, said) = channel().ok()?;
    let (over, done) = channel::<()>().ok()?;
    let (tell, given) = mpsc::channel();
    let dir = dir.map(Path::to_path_buf);
    std::thread::spawn(move || {
        work(client, dir.as_deref(), begin, &say, &given).ok();
        // First the sender of the answer, so that no answer is known at once.
        drop(say);
        drop(over);
    });
    // A clock that jumped, or a machine that slept, is as late as slow work.
    let v = said.until(begin + ANSWER).filter(|_| begin.elapsed() <= END)?;
    tell.send(give(&v)).ok();
    done.until(begin + END);
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_patch_names_every_file_once() {
        let p = "*** Begin Patch\n*** Add File: src/a.rs\n+*** Add File: no.rs\n*** Update File: src/b.rs\n\
                 *** Move to: src/c d.rs\n@@\n-x\n+y\n*** Delete File: old.rs\n*** Update File: src/a.rs\n*** End Patch";
        assert_eq!(patched(p), ["src/a.rs", "src/b.rs", "src/c d.rs", "old.rs"]);
        assert!(patched("not a patch").is_empty());
    }

    #[test]
    fn a_branch_name_is_a_topic_from_two_words() {
        assert_eq!(topic("feature/hold-seat-longer").as_deref(), Some("hold seat longer"));
        assert_eq!(topic("fix/held_seats-12").as_deref(), Some("held seats"));
        for b in ["main", "develop", "ann/tickets-07", "x/12-a", "release-2"] {
            assert_eq!(topic(b), None, "{b}");
        }
    }

    #[test]
    fn events_of_other_kinds_bring_nothing() {
        let e = |c, v: Value| event(c, &v);
        let edit = json!({ "session_id": "s", "hook_event_name": "PreToolUse", "tool_name": "Write", "tool_input": { "file_path": "/p/a" }, "agent_id": "x" });
        let read = e(Client::Claude, edit.clone()).unwrap();
        assert_eq!(
            (read.session.as_str(), read.moment),
            ("claude:s/x", Moment::Edit(vec!["/p/a".into()]))
        );
        let mut from_cursor = edit.clone();
        from_cursor["cursor_version"] = json!("1");
        assert_eq!(e(Client::Claude, from_cursor), None);
        for (k, v) in [
            ("tool_name", json!("Bash")),
            ("tool_input", json!({ "command": "echo > a" })),
            ("session_id", json!("")),
            ("hook_event_name", json!("PostToolUse")),
        ] {
            let mut other = edit.clone();
            other[k] = v;
            assert_eq!(e(Client::Claude, other), None, "{k}");
        }
    }
}
