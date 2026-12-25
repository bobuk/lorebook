//! `lb agent hook`: one event of an agent in, memory for the agent or nothing out.
//!
//! The rules: the whole run stays under 200 ms, nothing but the answer is ever printed, and
//! whatever goes wrong the agent goes on as if there were no hook. A thread does the work and
//! the main one only watches the clock, so nothing the work waits for can hold the agent:
//! stdin, git, a lock or a slow disk.
//!
//! What a hook adds to an *allowed* edit reaches the model after the change (seen with Claude
//! Code 2.1.354 and Codex 0.171.0; Gemini CLI 0.74.1 drops it). So an edit that has unread
//! memory is refused once with that memory as the reason, and the agent makes it again.

use std::io::{Read as _, Write as _};
use std::path::{Component, Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::Result;
use lorebook_core::{Ask, Checkout, Config, Deliveries, Git, Occasion, Scope, Store, count, words};
use serde_json::{Value, json};

use super::Client;
use crate::ctx::{Place, included, locate, repo_relative, store_path};

/// Tokens of a whole message, with its lead.
pub const HOOK_BUDGET: usize = 2000;
/// Claude Code and Codex cut a hook's text at about 10000 characters, Cursor drops a longer one.
const MAX_BYTES: usize = 9800;
/// What a run may take, as the agent sees it.
pub const DEADLINE_MS: u64 = 200;
/// After this no answer is given, and after the second the run ends whatever is left to do. The
/// rest of [`DEADLINE_MS`] is for the start and the end of the process.
const ANSWER: Duration = Duration::from_millis(DEADLINE_MS - 45);
const END: Duration = Duration::from_millis(DEADLINE_MS - 25);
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

/// A file as the memory names it; `None` outside the project.
fn in_project(repo: &Path, cwd: &Path, file: &str) -> Option<String> {
    let inside = |r: &String| !r.is_empty();
    repo_relative(repo, cwd, Path::new(file)).filter(inside).or_else(|| {
        let real = resolved(&cwd.join(file));
        let plain = !real.components().any(|c| c == Component::ParentDir);
        repo_relative(&resolved(repo), cwd, &real).filter(|r| plain && inside(r))
    })
}

/// What the checkout says about the work: the files that changed and the name of the branch.
fn signals(repo: &Path, cwd: &Path, cfg: &Config) -> Ask {
    let git = Git {
        dir: repo.to_path_buf(),
    };
    let files = |args: &[&str]| -> Vec<String> {
        let out = git.run(args).unwrap_or_default();
        out.split('\0').filter(|s| !s.is_empty()).map(String::from).collect()
    };
    let (changed, new, landed, branch) = std::thread::scope(|s| {
        let changed = s.spawn(|| files(&["diff", "--name-only", "-z", "--relative", "HEAD"]));
        let new = s.spawn(|| files(&["ls-files", "-o", "--exclude-standard", "-z"]));
        let landed = s.spawn(|| match git.main_ref(cfg.git.main.as_deref()) {
            Some(main) => files(&["diff", "--name-only", "-z", "--relative", &format!("{main}...HEAD")]),
            None => Vec::new(),
        });
        let branch = git.branch();
        let of = |t: std::thread::ScopedJoinHandle<Vec<String>>| t.join().unwrap_or_default();
        (of(changed), of(new), of(landed), branch)
    });
    let export = format!("{}/", cfg.root.trim_start_matches("./").trim_end_matches('/'));
    let mut paths: Vec<String> = Vec::new();
    let here = repo_relative(repo, cwd, Path::new(".")).filter(|p| !p.is_empty());
    for p in here.into_iter().chain(changed).chain(new).chain(landed) {
        if paths.len() < FILES && !format!("{p}/").starts_with(&export) && !paths.contains(&p) {
            paths.push(p);
        }
    }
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
fn work(client: Client, dir: Option<&Path>, say: &Sender<Value>, given: &Receiver<bool>) -> Result<()> {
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
    let (ask, lead) = match &e.moment {
        Moment::Start { .. } => (signals(&repo, &cwd, &cfg), START_LEAD),
        Moment::Edit(files) => {
            let mut paths: Vec<String> = Vec::new();
            for p in files.iter().filter_map(|f| in_project(&repo, &cwd, f)) {
                if !paths.contains(&p) {
                    paths.push(p);
                }
            }
            let ask = Ask {
                paths,
                ..Ask::default()
            };
            (ask, EDIT_LEAD)
        }
    };
    if ask.paths.is_empty() && ask.query.is_none() {
        return Ok(());
    }
    let ask = Ask {
        budget: HOOK_BUDGET,
        ..ask
    };
    // The tokenizer takes the longest to load: by the time a text is chosen it is there.
    std::thread::spawn(|| count("lorebook"));
    let file = store_path(&repo)?;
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
    let co = Checkout::open(&repo, &cfg);
    let folder = repo_relative(&repo, &cwd, Path::new(".")).unwrap_or_default();

    let mut state = Deliveries::open(&file.with_file_name("sessions.db"), ANSWER)?;
    let scope = Scope {
        project: repo.to_string_lossy().into_owned(),
        worktree: file.to_string_lossy().into_owned(),
        session: e.session,
    };
    if e.moment == (Moment::Start { anew: true }) {
        state.forget(&scope)?;
    }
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
    say.send(answer(client, &e.moment, &d.text))?;
    match given.recv() {
        Ok(true) => state.confirm(&d)?,
        _ => state.release(&d)?,
    }
    if matches!(e.moment, Moment::Start { .. }) {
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
    let begin = Instant::now();
    let left = |end: Duration| end.saturating_sub(begin.elapsed());
    // Nothing of a failure may be seen, not even that of a bug.
    std::panic::set_hook(Box::new(|_| {}));
    let client = Client::parse(client);
    let (say, said) = channel();
    let (tell, given) = channel();
    let (over, done) = channel::<()>();
    if let Some(client) = client {
        let dir = dir.map(Path::to_path_buf);
        std::thread::spawn(move || {
            work(client, dir.as_deref(), &say, &given).ok();
            // First the sender of the answer, so that no answer is known at once.
            drop(say);
            drop(over);
        });
    } else {
        drop((say, over));
    }
    match said.recv_timeout(left(ANSWER)) {
        // A clock that jumped, or a machine that slept, is as late as slow work.
        Ok(v) if begin.elapsed() <= END => {
            tell.send(give(&v)).ok();
            done.recv_timeout(left(END)).ok();
        }
        // Cursor wants JSON also when there is nothing to say.
        _ if client == Some(Client::Cursor) => {
            give(&json!({}));
        }
        _ => {}
    }
    std::process::exit(0)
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
