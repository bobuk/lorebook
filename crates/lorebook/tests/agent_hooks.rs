//! `lb agent hook` as the agents run it. A harness reads the settings `lb agent install`
//! wrote, as the client does, runs the commands of an event and keeps what the model gets to
//! read, in order. Its events have the fields that the clients really sent in the versions
//! named in [`Client`]; Cursor's come from its program and documents.
//!
//! The tests at the end run the clients themselves, against a model server in this file. They
//! need the clients on this machine, so they are ignored:
//! `cargo test -p lorebook --test agent_hooks -- --ignored --nocapture --test-threads=1`.

use std::fs::File;
use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Client {
    /// Claude Code 2.1.354.
    Claude,
    /// Codex 0.171.0.
    Codex,
    /// Cursor 2026.12.23.
    Cursor,
    /// Gemini CLI 0.74.1.
    Gemini,
}

use Client::*;

impl Client {
    fn key(self) -> &'static str {
        match self {
            Claude => "claude",
            Codex => "codex",
            Cursor => "cursor",
            Gemini => "gemini",
        }
    }

    fn settings(self) -> &'static str {
        match self {
            Claude => ".claude/settings.json",
            Codex => ".codex/hooks.json",
            Cursor => ".cursor/hooks.json",
            Gemini => ".gemini/settings.json",
        }
    }
}

fn path_with_lb() -> String {
    let dir = Path::new(env!("CARGO_BIN_EXE_lb")).parent().unwrap();
    format!("{}:{}", dir.display(), std::env::var("PATH").unwrap())
}

/// The lock of the tests that run hooks, those of agent_deadline.rs too, also when every test is
/// a process of its own. A hook has 200 ms: `alone` it does not share them with the setup of the
/// other tests.
fn quiet(alone: bool) -> File {
    let f = File::create(Path::new(env!("CARGO_TARGET_TMPDIR")).join("hooks.lock")).unwrap();
    if alone { f.lock() } else { f.lock_shared() }.unwrap();
    f
}

/// Starts one process at a time. macOS makes a pipe and only then closes it for other programs,
/// so a process that starts in between, from another thread, holds it too: a hook then looks as
/// slow as whoever got its pipe.
fn launch(c: &mut Command) -> Child {
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    c.spawn().unwrap()
}

/// A ferry line: every name in it is invented.
struct Project {
    dir: tempfile::TempDir,
    home: tempfile::TempDir,
}

impl Project {
    fn new() -> Project {
        let p = Project {
            dir: tempfile::tempdir().unwrap(),
            home: tempfile::tempdir().unwrap(),
        };
        p.git(&["init", "-q", "-b", "main"]);
        p.ok(&["init"]);
        for (key, rule) in [
            ("seats", "A paid seat is never dropped."),
            ("ships", "Life boats are counted twice."),
        ] {
            let mask = format!("src/{key}/**");
            p.ok(&[
                "area", "add", key, "--title", key, "--about", "A part.", "--path", &mask,
            ]);
            let title = format!("Rules of {key}");
            let text = format!("## Mandatory rules\n\n- {rule}");
            p.ok(&[
                "add", "--kind", "spec", "--area", key, "--slug", key, "--title", &title, "--text", &text,
            ]);
        }
        p.add("seats", "Hold a seat for ten minutes", "Ten minutes are enough to pay.");
        p.add("ships", "Paint the ships white", "White paint keeps the deck cool.");
        p.write("src/seats/hold.rs", "// hold\n");
        p.write("src/ships/deck.rs", "// deck\n");
        p.write("notes.txt", "notes\n");
        p.commit();
        p
    }

    /// With what `lb agent install --agent …` sets up.
    fn with(c: Client) -> Project {
        let p = Project::new();
        p.ok(&["agent", "install", "--agent", c.key()]);
        p.commit();
        p
    }

    fn path(&self) -> &Path {
        self.dir.path()
    }

    fn git(&self, args: &[&str]) {
        let _shared = quiet(false);
        let mut c = Command::new("git");
        c.args(["-c", "user.name=Ann", "-c", "user.email=ann@example.com"])
            .args(["-c", "commit.gpgsign=false"])
            .args(args)
            .current_dir(self.path());
        assert!(launch(&mut c).wait().unwrap().success());
    }

    fn commit(&self) {
        self.git(&["add", "-A"]);
        self.git(&["commit", "-q", "-m", "work"]);
    }

    fn ok(&self, args: &[&str]) -> String {
        let _shared = quiet(false);
        let mut c = Command::new(env!("CARGO_BIN_EXE_lb"));
        c.args(args).current_dir(self.path()).env("HOME", self.home.path());
        c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let out = launch(&mut c).wait_with_output().unwrap();
        assert!(
            out.status.success(),
            "lb {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    }

    fn add(&self, area: &str, title: &str, text: &str) {
        self.ok(&["add", "--area", area, "--title", title, "--text", text]);
    }

    fn write(&self, name: &str, text: &str) {
        let p = self.path().join(name);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }

    fn has(&self, name: &str) -> bool {
        self.path().join(name).exists()
    }

    fn session<'a>(&'a self, client: Client, id: &str) -> Session<'a> {
        Session {
            project: self,
            client,
            id: id.into(),
            agent: None,
            model: Vec::new(),
        }
    }

    /// Runs a command of a hook in a shell, as every client does. A run that came to a deadline
    /// on a busy machine, its own or that of its git, says nothing and takes 80 ms or more; the
    /// same event is then given again, after the claim of that run is over. Silence each time is
    /// the answer: a test that waits for memory fails on it.
    fn shell(&self, command: &str, event: &Value) -> Output {
        self.shell_with(command, event, || Some(quiet(true)))
    }

    fn shell_with(&self, command: &str, event: &Value, lock: impl Fn() -> Option<File>) -> Output {
        const TRIES: usize = 8;
        for n in 1.. {
            let held = lock();
            let mut c = Command::new("sh");
            c.args(["-c", command])
                .current_dir(self.path())
                .env("PATH", path_with_lb())
                .env("HOME", self.home.path())
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            let begin = Instant::now();
            let mut child = launch(&mut c);
            // A run that needs no event may be over before it is written.
            child.stdin.take().unwrap().write_all(event.to_string().as_bytes()).ok();
            let out = child.wait_with_output().unwrap();
            let said = out.stdout.iter().filter(|b| !b.is_ascii_whitespace()).count() > 2;
            if said || begin.elapsed() < Duration::from_millis(80) || n == TRIES {
                return out;
            }
            drop(held);
            std::thread::sleep(Duration::from_millis(1100));
        }
        unreachable!()
    }
}

/// What the model of a session reads, and the changes that were made, in their order.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Step {
    Reads(String),
    Changed(String),
}

struct Session<'a> {
    project: &'a Project,
    client: Client,
    id: String,
    agent: Option<String>,
    model: Vec<Step>,
}

impl Session<'_> {
    fn base(&self, event: &str) -> Value {
        let cwd = self.project.path().to_str().unwrap();
        let mut v = match self.client {
            Cursor => json!({
                "conversation_id": self.id, "session_id": self.id, "generation_id": "g", "hook_event_name": event,
                "cursor_version": "2026.12.23", "workspace_roots": [cwd], "is_background_agent": false,
            }),
            _ => json!({
                "session_id": self.id, "transcript_path": "/invented/log.jsonl", "cwd": cwd, "hook_event_name": event,
            }),
        };
        if let Some(a) = &self.agent {
            v["agent_id"] = a.as_str().into();
        }
        v
    }

    /// The commands of an event in the settings of the project; `tool` has to match.
    fn commands(&self, event: &str, tool: Option<&str>) -> Vec<String> {
        let text = std::fs::read_to_string(self.project.path().join(self.client.settings())).unwrap();
        let settings: Value = serde_json::from_str(&text).unwrap();
        let mut out = Vec::new();
        for entry in settings["hooks"][event].as_array().into_iter().flatten() {
            let fits = match (entry["matcher"].as_str(), tool) {
                (Some(m), Some(t)) => m.split('|').any(|m| m == t),
                _ => true,
            };
            let command = |v: &Value| v["command"].as_str().map(String::from);
            if fits {
                out.extend(command(entry));
                out.extend(entry["hooks"].as_array().into_iter().flatten().filter_map(command));
            }
        }
        out
    }

    /// Runs an event; the answers as JSON. An answer that is not one is an error in every client.
    fn fire(&self, event: &str, tool: Option<&str>, more: Value) -> Vec<Value> {
        let mut v = self.base(event);
        for (k, x) in more.as_object().unwrap() {
            v[k] = x.clone();
        }
        let mut answers = Vec::new();
        for c in self.commands(event, tool) {
            let out = self.project.shell(&c, &v);
            assert_eq!(out.status.code(), Some(0));
            assert!(out.stderr.is_empty(), "{}", String::from_utf8_lossy(&out.stderr));
            if !out.stdout.is_empty() {
                answers.push(serde_json::from_slice(&out.stdout).unwrap());
            }
        }
        answers
    }

    fn start(&mut self, source: &str) {
        let event = if self.client == Cursor {
            "sessionStart"
        } else {
            "SessionStart"
        };
        for a in self.fire(event, None, json!({ "source": source })) {
            let text = match self.client {
                Cursor => a.get("additional_context"),
                _ => {
                    assert_eq!(a["hookSpecificOutput"]["hookEventName"], event);
                    a["hookSpecificOutput"].get("additionalContext")
                }
            };
            if let Some(t) = text {
                self.model.push(Step::Reads(t.as_str().unwrap().into()));
            }
        }
    }

    /// The model asks for a change of some files; whether it was made.
    fn change(&mut self, files: &[&str]) -> bool {
        let whole = |f: &str| self.project.path().join(f).to_string_lossy().into_owned();
        let (event, tool, input) = match self.client {
            Claude => (
                "PreToolUse",
                "Write",
                json!({ "file_path": whole(files[0]), "content": "new\n" }),
            ),
            Gemini => (
                "BeforeTool",
                "write_file",
                json!({ "file_path": whole(files[0]), "content": "new\n" }),
            ),
            Codex => {
                let parts: String = files.iter().map(|f| format!("*** Add File: {f}\n+new\n")).collect();
                let patch = format!("*** Begin Patch\n{parts}*** End Patch\n");
                ("PreToolUse", "apply_patch", json!({ "command": patch }))
            }
            Cursor => (
                "preToolUse",
                "Write",
                json!({ "file_path": whole(files[0]), "content": "new\n" }),
            ),
        };
        assert!(self.client == Codex || files.len() == 1, "one file a call");
        let more = json!({ "tool_name": tool, "tool_input": input, "tool_use_id": "call-1" });
        if let Some(a) = self.fire(event, Some(tool), more).first() {
            let h = &a["hookSpecificOutput"];
            let refused = match self.client {
                Gemini => (a["decision"] == "deny").then(|| a["reason"].clone()),
                _ => (h["permissionDecision"] == "deny").then(|| h["permissionDecisionReason"].clone()),
            };
            // Any other text would come after the change, or not at all.
            let reason = refused.unwrap_or_else(|| panic!("an answer that is no refusal: {a}"));
            self.model.push(Step::Reads(reason.as_str().unwrap().into()));
            return false;
        }
        for f in files {
            self.project.write(f, "new\n");
            self.model.push(Step::Changed(f.to_string()));
        }
        true
    }

    fn read(&self) -> Vec<&str> {
        let of = |s: &Step| matches!(s, Step::Reads(_));
        let all = self.model.iter().filter(|s| of(s));
        all.map(|s| match s {
            Step::Reads(t) | Step::Changed(t) => t.as_str(),
        })
        .collect()
    }
}

const SEATS: [&str; 2] = ["A paid seat is never dropped.", "Ten minutes are enough to pay."];
const SHIPS: [&str; 2] = ["Life boats are counted twice.", "White paint keeps the deck cool."];

fn says(text: &str, all: &[&str]) -> bool {
    all.iter().all(|s| text.contains(s))
}

fn silent_on(text: &str, all: &[&str]) -> bool {
    !all.iter().any(|s| text.contains(s))
}

#[test]
fn memory_is_read_at_the_start_when_the_checkout_says_what_the_work_is() {
    for c in [Claude, Codex, Cursor, Gemini] {
        let p = Project::with(c);
        // Nothing is open: nothing to say, also no heading.
        let mut quiet = p.session(c, "quiet");
        quiet.start("startup");
        assert!(quiet.model.is_empty(), "{c:?}: {:?}", quiet.model);

        p.write("src/seats/hold.rs", "// changed\n");
        let mut s = p.session(c, "one");
        s.start("startup");
        let [text] = s.read()[..] else {
            panic!("{c:?}: {:?}", s.model)
        };
        assert!(text.starts_with("Project memory (lorebook)"), "{text}");
        assert!(says(text, &SEATS) && silent_on(text, &SHIPS), "{c:?}: {text}");
        // Again only when the session lost it.
        s.start("resume");
        assert_eq!(s.model.len(), 1);
        if c != Cursor {
            s.start("clear");
            assert_eq!(s.read()[1], s.read()[0]);
        }
    }
}

#[test]
fn the_name_of_a_branch_and_its_commits_are_signals_too() {
    let p = Project::with(Claude);
    p.git(&["switch", "-q", "-c", "ann/paint-ships-white"]);
    let mut s = p.session(Claude, "one");
    s.start("startup");
    assert!(
        says(s.read()[0], &SHIPS[1..]) && silent_on(s.read()[0], &SEATS),
        "{:?}",
        s.model
    );
    // Files that landed on the branch.
    p.git(&["switch", "-q", "-c", "work", "main"]);
    p.write("src/seats/new.rs", "// new\n");
    p.commit();
    let mut s = p.session(Claude, "two");
    s.start("startup");
    assert!(
        says(s.read()[0], &SEATS) && silent_on(s.read()[0], &SHIPS),
        "{:?}",
        s.model
    );
}

#[test]
fn the_model_reads_the_memory_of_an_area_before_its_first_change() {
    for c in [Claude, Codex, Gemini] {
        let p = Project::with(c);
        let mut s = p.session(c, "one");
        // A file that is not there yet, in a folder that is not there yet.
        let new = "src/seats/queue/first.rs";
        assert!(!s.change(&[new]), "{c:?}");
        assert!(!p.has(new));
        let text = s.read()[0].to_string();
        assert!(text.starts_with("lorebook: this edit was NOT made yet."), "{text}");
        assert!(says(&text, &SEATS) && silent_on(&text, &SHIPS), "{c:?}: {text}");
        // It makes the edit again; the rest of the area is open.
        for f in [new, "src/seats/hold.rs", "src/seats/other.rs"] {
            assert!(s.change(&[f]), "{c:?}: {f}");
        }
        // Another area, once.
        assert!(!s.change(&["src/ships/deck.rs"]));
        assert!(
            says(s.read()[1], &SHIPS) && silent_on(s.read()[1], &SEATS),
            "{c:?}: {:?}",
            s.model
        );
        assert!(s.change(&["src/ships/deck.rs"]));
        let order: Vec<bool> = s.model.iter().map(|m| matches!(m, Step::Reads(_))).collect();
        assert_eq!(order, [true, false, false, false, true, false]);
    }
}

#[test]
fn an_edit_of_several_files_waits_for_all_their_areas_at_once() {
    let p = Project::with(Codex);
    let mut s = p.session(Codex, "one");
    let both = ["src/seats/a.rs", "src/ships/b.rs", "notes/c.txt"];
    assert!(!s.change(&both));
    assert!(both.iter().all(|f| !p.has(f)));
    assert!(says(s.read()[0], &SEATS) && says(s.read()[0], &SHIPS), "{:?}", s.model);
    assert!(s.change(&both));
}

#[test]
fn nothing_is_said_without_a_reason() {
    let p = Project::with(Claude);
    let mut s = p.session(Claude, "one");
    // No area, outside the project, the memory itself.
    for f in ["notes.txt", "docs/new.md", "../elsewhere.txt"] {
        assert!(s.change(&[f]), "{f}");
    }
    std::fs::remove_file(p.path().join("../elsewhere.txt")).ok();
    assert!(s.read().is_empty());
    // Cursor has no hook before an edit: its answer would not be read in time.
    let p = Project::with(Cursor);
    let mut s = p.session(Cursor, "one");
    assert!(s.commands("preToolUse", Some("Write")).is_empty());
    assert!(s.change(&["src/seats/hold.rs"]) && s.read().is_empty());
}

#[test]
fn a_file_that_moved_keeps_its_decisions_also_without_git() {
    let p = Project::with(Claude);
    let text = "Notes are kept for a year.";
    p.ok(&["add", "--title", "Keep notes", "--text", text, "--ref", "notes.txt"]);
    p.commit();
    p.git(&["mv", "notes.txt", "list.txt"]);
    p.commit();
    // Any command that asks for a file looks where the links went.
    p.ok(&["context", "list.txt"]);
    let mut s = p.session(Claude, "one");
    assert!(!s.change(&["list.txt"]));
    assert!(s.read()[0].contains(text), "{:?}", s.model);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        // The hook has the same when git does not answer.
        let bin = tempfile::tempdir().unwrap();
        let git = bin.path().join("git");
        std::fs::write(&git, "#!/bin/sh\nexit 1\n").unwrap();
        std::fs::set_permissions(&git, std::fs::Permissions::from_mode(0o755)).unwrap();
        let s = p.session(Claude, "two");
        let command = &s.commands("PreToolUse", Some("Write"))[0];
        let mut e = s.base("PreToolUse");
        e["tool_name"] = "Write".into();
        e["tool_input"] = json!({ "file_path": p.path().join("list.txt"), "content": "" });
        let out = p.shell(&format!("PATH='{}':\"$PATH\"; {command}", bin.path().display()), &e);
        assert!(says(&String::from_utf8_lossy(&out.stdout), &[text]), "{out:?}");
    }
}

#[test]
fn a_change_of_the_memory_is_told_and_the_rest_is_not_repeated() {
    let p = Project::with(Claude);
    let mut s = p.session(Claude, "one");
    assert!(!s.change(&["src/seats/hold.rs"]) && s.change(&["src/seats/hold.rs"]));
    let version: Value = serde_json::from_str(&p.ok(&["show", "d-0001", "--json"])).unwrap();
    let base = version["record"]["version"].as_str().unwrap();
    p.ok(&[
        "edit",
        "d-0001",
        "--base",
        base,
        "--text",
        "Twenty minutes are enough to pay.",
    ]);
    assert!(!s.change(&["src/seats/hold.rs"]));
    let text = s.read()[1];
    assert!(text.contains("Twenty minutes") && !text.contains(SEATS[0]), "{text}");
    assert!(s.change(&["src/seats/hold.rs"]));
}

#[test]
fn sessions_worktrees_and_agents_inside_know_nothing_of_each_other() {
    let p = Project::with(Claude);
    let edit = "src/seats/hold.rs";
    let mut one = p.session(Claude, "one");
    assert!(!one.change(&[edit]) && one.change(&[edit]));
    let mut two = p.session(Claude, "two");
    assert!(!two.change(&[edit]) && two.change(&[edit]));
    let mut inner = p.session(Claude, "one");
    inner.agent = Some("a1".into());
    assert!(!inner.change(&[edit]) && inner.change(&[edit]));

    // The same session id in another worktree of the repository.
    p.commit();
    let there = tempfile::tempdir().unwrap();
    let tree = there.path().join("tree");
    p.git(&["worktree", "add", "-q", tree.to_str().unwrap()]);
    let command = &one.commands("PreToolUse", Some("Write"))[0];
    let mut e = one.base("PreToolUse");
    e["cwd"] = tree.to_str().unwrap().into();
    e["tool_name"] = "Write".into();
    e["tool_input"] = json!({ "file_path": tree.join(edit), "content": "" });
    let out = p.shell(command, &e);
    assert!(says(&String::from_utf8_lossy(&out.stdout), &SEATS), "{out:?}");
}

#[test]
fn events_at_once_bring_the_memory_once() {
    let p = Project::with(Claude);
    let s = p.session(Claude, "one");
    let command = &s.commands("PreToolUse", Some("Edit"))[0];
    let mut e = s.base("PreToolUse");
    e["tool_name"] = "Edit".into();
    e["tool_input"] = json!({ "file_path": p.path().join("src/seats/hold.rs"), "old_string": "a", "new_string": "b" });
    let _alone = quiet(true);
    let given: usize = std::thread::scope(|t| {
        let one = || p.shell_with(command, &e, || None);
        let runs: Vec<_> = (0..6).map(|_| t.spawn(one)).collect();
        let all = runs.into_iter().map(|r| r.join().unwrap());
        all.filter(|o| !o.stdout.is_empty()).count()
    });
    assert_eq!(given, 1);
}

#[test]
fn a_text_nobody_took_comes_again() {
    let p = Project::with(Claude);
    let mut s = p.session(Claude, "one");
    let mut e = s.base("PreToolUse");
    e["tool_name"] = "Write".into();
    e["tool_input"] = json!({ "file_path": p.path().join("src/seats/hold.rs"), "content": "" });
    let mut c = Command::new(env!("CARGO_BIN_EXE_lb"));
    c.args(["agent", "hook", "claude"]).current_dir(p.path());
    let mut child = launch(c.stdin(Stdio::piped()).stdout(Stdio::piped()));
    drop(child.stdout.take());
    child.stdin.take().unwrap().write_all(e.to_string().as_bytes()).unwrap();
    child.wait().unwrap();
    // At once when the run could say that it failed, else when its claim is over.
    let begin = Instant::now();
    while s.change(&["src/seats/hold.rs"]) {
        assert!(begin.elapsed() < Duration::from_secs(20), "it never came");
        std::thread::sleep(Duration::from_millis(300));
    }
    assert!(says(s.read()[0], &SEATS));
}

#[test]
fn a_memory_of_cm_gets_nothing_from_hooks() {
    for c in [Claude, Codex, Cursor, Gemini] {
        let p = Project::with(c);
        let toml = std::fs::read_to_string(p.path().join("lorebook.toml")).unwrap();
        p.write("lorebook.toml", &format!("owner = \"cm\"\n{toml}"));
        p.write("src/seats/hold.rs", "// changed\n");
        let mut s = p.session(c, "one");
        s.start("startup");
        assert!(s.change(&["src/seats/hold.rs"]), "{c:?}");
        assert!(s.read().is_empty(), "{c:?}: {:?}", s.model);
        // What a person or cm asks for is there.
        assert!(says(&p.ok(&["context", "src/seats/hold.rs"]), &SEATS));
    }
}

#[test]
fn whatever_comes_in_the_agent_goes_on() {
    let p = Project::with(Claude);
    let s = p.session(Claude, "one");
    let run = |client: &str, input: &str| {
        let mut c = Command::new(env!("CARGO_BIN_EXE_lb"));
        c.args(["agent", "hook", client]).current_dir(p.path());
        c.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = launch(&mut c);
        child.stdin.take().unwrap().write_all(input.as_bytes()).ok();
        let out = child.wait_with_output().unwrap();
        assert_eq!(out.status.code(), Some(0), "{input}");
        assert!(
            out.stderr.is_empty(),
            "{input}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    };
    let mut edit = s.base("PreToolUse");
    edit["tool_name"] = "Write".into();
    edit["tool_input"] = json!({ "file_path": p.path().join("src/seats/hold.rs") });
    let with = |k: &str, v: Value| {
        let mut e = edit.clone();
        e[k] = v;
        e.to_string()
    };
    for input in [
        String::new(),
        "{".into(),
        "[]".into(),
        "null".into(),
        "\"text\"".into(),
        "\u{0}\u{1}".into(),
        with("hook_event_name", json!("Stop")),
        with("hook_event_name", json!(7)),
        with("tool_name", json!("Bash")),
        with("tool_input", json!("src/seats/hold.rs")),
        with("tool_input", json!({})),
        with("session_id", Value::Null),
        with("cwd", json!("/not/there")),
        // Cursor runs these hooks too, next to its own.
        with("cursor_version", json!("2026.12.23")),
    ] {
        assert_eq!(run("claude", &input), "", "{input}");
        // Cursor reads an answer in every case.
        assert_eq!(run("cursor", &input).trim_end(), "{}", "{input}");
    }
    assert_eq!(run("abacus", &edit.to_string()), "");
    // A folder without a memory, and a broken configuration.
    let empty = tempfile::tempdir().unwrap();
    assert_eq!(run("claude", &with("cwd", json!(empty.path()))), "");
    p.write("lorebook.toml", "tokens = [");
    assert_eq!(run("claude", &edit.to_string()), "");
}

#[test]
fn a_missing_or_old_lb_stops_no_edit() {
    let p = Project::with(Claude);
    let command = &p.session(Claude, "one").commands("PreToolUse", Some("Write"))[0];
    let bin = tempfile::tempdir().unwrap();
    let run = || {
        let mut c = Command::new("/bin/sh");
        c.args(["-c", command])
            .env("PATH", bin.path())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        launch(&mut c).wait_with_output().unwrap()
    };
    let missing = run();
    assert!(missing.status.success() && missing.stdout.is_empty() && missing.stderr.is_empty());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let old = bin.path().join("lb");
        std::fs::write(&old, "#!/bin/sh\necho 'no such command: hook' >&2\nexit 2\n").unwrap();
        std::fs::set_permissions(&old, std::fs::Permissions::from_mode(0o755)).unwrap();
        let out = run();
        assert!(out.status.success() && out.stdout.is_empty() && out.stderr.is_empty());
    }
}

// ---- the clients themselves ----

/// What the model of a test answers, in turn.
enum Say {
    /// A call of a tool with its input: an object, or a text for a free-form tool.
    Call(&'static str, Value),
    Done,
}

/// A model server for the three protocols. It keeps every request that has tools: what the
/// model reads.
struct Model {
    port: u16,
    asked: Arc<Mutex<Vec<String>>>,
}

impl Model {
    fn new(script: Vec<Say>) -> Model {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = server.local_addr().unwrap().port();
        let asked = Arc::new(Mutex::new(Vec::new()));
        let (log, script) = (asked.clone(), Arc::new(script));
        std::thread::spawn(move || {
            for c in server.incoming().flatten() {
                let (log, script) = (log.clone(), script.clone());
                std::thread::spawn(move || serve(c, &log, &script));
            }
        });
        Model { port, asked }
    }

    fn requests(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }
}

fn serve(mut c: TcpStream, log: &Mutex<Vec<String>>, script: &[Say]) -> Option<()> {
    let mut r = BufReader::new(c.try_clone().ok()?);
    let mut first = String::new();
    r.read_line(&mut first).ok()?;
    let path = first.split(' ').nth(1)?.to_string();
    let mut length = 0;
    loop {
        let mut line = String::new();
        r.read_line(&mut line).ok()?;
        if line.trim().is_empty() {
            break;
        }
        if let Some((k, v)) = line.split_once(':')
            && k.eq_ignore_ascii_case("content-length")
        {
            length = v.trim().parse().ok()?;
        }
    }
    let mut body = vec![0; length];
    r.read_exact(&mut body).ok()?;
    let asked: Value = serde_json::from_slice(&body).unwrap_or_default();
    let turn = path.contains("/messages") && !path.contains("count_tokens")
        || path.ends_with("/responses")
        || path.contains("enerateContent");
    let main = turn && asked["tools"].as_array().is_some_and(|t| !t.is_empty());
    let n = if main {
        let mut l = log.lock().unwrap();
        l.push(asked.to_string());
        l.len() - 1
    } else {
        usize::MAX
    };
    let say = script.get(n).unwrap_or(&Say::Done);
    let (kind, text) = match () {
        _ if path.contains("count") => ("application/json", r#"{"input_tokens":1,"totalTokens":1}"#.to_string()),
        _ if path.contains("/messages") => ("text/event-stream", anthropic(say, n)),
        _ if path.ends_with("/responses") => ("text/event-stream", openai(say, n)),
        _ if path.contains("enerateContent") => {
            let g = gemini(say, n).to_string();
            let stream = path.contains("stream");
            let text = if stream { format!("data: {g}\n\n") } else { g };
            (
                if stream {
                    "text/event-stream"
                } else {
                    "application/json"
                },
                text,
            )
        }
        _ => ("application/json", r#"{"data":[],"models":[]}"#.to_string()),
    };
    write!(
        c,
        "HTTP/1.1 200 OK\r\ncontent-type: {kind}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{text}",
        text.len()
    )
    .ok()
}

fn events(all: &[Value]) -> String {
    let line = |v: &Value| format!("event: {}\ndata: {v}\n\n", v["type"].as_str().unwrap());
    all.iter().map(line).collect()
}

fn anthropic(say: &Say, n: usize) -> String {
    let (block, delta, stop) = match say {
        Say::Call(tool, input) => (
            json!({ "type": "tool_use", "id": format!("toolu_{n}"), "name": tool, "input": {} }),
            json!({ "type": "input_json_delta", "partial_json": input.to_string() }),
            "tool_use",
        ),
        Say::Done => (
            json!({ "type": "text", "text": "" }),
            json!({ "type": "text_delta", "text": "done" }),
            "end_turn",
        ),
    };
    let usage = json!({ "input_tokens": 1, "output_tokens": 1 });
    events(&[
        json!({ "type": "message_start", "message": { "id": "msg", "type": "message", "role": "assistant", "model": "mock",
            "content": [], "stop_reason": null, "stop_sequence": null, "usage": usage } }),
        json!({ "type": "content_block_start", "index": 0, "content_block": block }),
        json!({ "type": "content_block_delta", "index": 0, "delta": delta }),
        json!({ "type": "content_block_stop", "index": 0 }),
        json!({ "type": "message_delta", "delta": { "stop_reason": stop, "stop_sequence": null }, "usage": { "output_tokens": 1 } }),
        json!({ "type": "message_stop" }),
    ])
}

fn openai(say: &Say, n: usize) -> String {
    let (id, call) = (format!("item_{n}"), format!("call_{n}"));
    let item = match say {
        Say::Call(tool, Value::String(input)) => {
            json!({ "type": "custom_tool_call", "id": id, "call_id": call, "name": tool, "input": input, "status": "completed" })
        }
        Say::Call(tool, input) => match tool.split_once('/') {
            Some((space, name)) => {
                json!({ "type": "function_call", "id": id, "call_id": call, "namespace": space, "name": name,
                "arguments": input.to_string(), "status": "completed" })
            }
            None => json!({ "type": "function_call", "id": id, "call_id": call, "name": tool,
                "arguments": input.to_string(), "status": "completed" }),
        },
        Say::Done => json!({ "type": "message", "id": id, "role": "assistant", "status": "completed",
            "content": [{ "type": "output_text", "text": "done", "annotations": [] }] }),
    };
    let usage = json!({ "input_tokens": 1, "input_tokens_details": { "cached_tokens": 0 }, "output_tokens": 1,
        "output_tokens_details": { "reasoning_tokens": 0 }, "total_tokens": 2 });
    events(&[
        json!({ "type": "response.created", "response": { "id": format!("resp_{n}") } }),
        json!({ "type": "response.output_item.done", "output_index": 0, "item": item }),
        json!({ "type": "response.completed", "response": { "id": format!("resp_{n}"), "object": "response",
            "status": "completed", "output": [item], "usage": usage } }),
    ])
}

fn gemini(say: &Say, n: usize) -> Value {
    let part = match say {
        Say::Call(tool, input) => json!({ "functionCall": { "name": tool, "args": input, "id": format!("c{n}") } }),
        Say::Done => json!({ "text": "done" }),
    };
    json!({
        "candidates": [{ "content": { "role": "model", "parts": [part] }, "finishReason": "STOP", "index": 0 }],
        "usageMetadata": { "promptTokenCount": 1, "candidatesTokenCount": 1, "totalTokenCount": 2 }, "modelVersion": "mock",
    })
}

/// Runs a client in a project with a home of its own, no account and a key that is none.
fn real(p: &Project, program: &str, args: &[&str], env: &[(&str, String)]) -> String {
    let version = Command::new(program)
        .arg("--version")
        .env("HOME", p.home.path())
        .output();
    let version = version.unwrap_or_else(|e| panic!("{program}: {e}"));
    println!("{program} {}", String::from_utf8_lossy(&version.stdout).trim());
    let mut c = Command::new("timeout");
    c.arg("100").arg(program).args(args).current_dir(p.path()).env_clear();
    c.env("PATH", path_with_lb())
        .env("HOME", p.home.path())
        .stdin(Stdio::null());
    c.envs(env.iter().map(|(k, v)| (k, v)));
    let out = c.output().unwrap();
    let said = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    println!("{}", said.chars().take(1500).collect::<String>());
    said
}

/// A client takes a whole core or more when it starts, and on a busy machine the hook of the
/// start then comes to its deadline and is silent. Such a run is made again, with a new project.
fn in_time(run: impl Fn() -> bool) {
    for n in 1..=5 {
        if run() {
            return;
        }
        println!("run {n}: the hook of the start came to its deadline");
    }
    panic!("no run had its memory at the start");
}

/// The work of the script: one file of an area, twice, and one of another area. False when the
/// start brought nothing; then the edit in that area has to bring it.
fn check_requests(p: &Project, m: &Model, files: [&str; 2]) -> bool {
    let r = m.requests();
    assert!(r.len() >= 5, "{} requests", r.len());
    if silent_on(&r[0], &SHIPS) {
        assert!(
            says(r.last().unwrap(), &SHIPS),
            "missed at the start, and not made up for"
        );
        return false;
    }
    assert!(
        says(&r[0], &SHIPS),
        "the start: before the first answer of the model: {}",
        r[0]
    );
    assert!(silent_on(&r[0], &SEATS));
    // The first edit came back with the memory, and the file was not there.
    assert!(
        says(&r[1], &SEATS) && r[1].contains("NOT made yet. The first edit"),
        "{}",
        r[1]
    );
    let last = r.last().unwrap();
    assert_eq!(last.matches(SEATS[1]).count(), 1, "once in a session");
    assert_eq!(last.matches(SHIPS[1]).count(), 1);
    assert_eq!(
        last.matches("NOT made yet. The first edit").count(),
        1,
        "the second edit and the other area went through"
    );
    assert!(files.iter().all(|f| p.has(f)));
    true
}

fn work(p: &Project) {
    p.write("src/ships/deck.rs", "// changed\n");
}

#[test]
#[ignore = "runs the installed Claude Code against the model server of this file"]
fn real_claude_code_reads_the_memory_before_the_change() {
    in_time(|| {
        let p = Project::with(Claude);
        work(&p);
        let file = |f: &str| json!({ "file_path": p.path().canonicalize().unwrap().join(f), "content": "new\n" });
        let m = Model::new(vec![
            Say::Call("Write", file("src/seats/new.rs")),
            Say::Call("Write", file("src/seats/new.rs")),
            Say::Call("Write", file("src/seats/more.rs")),
            Say::Call("Write", file("src/ships/more.rs")),
        ]);
        real(
            &p,
            "claude",
            &[
                "-p",
                "edit",
                "--permission-mode",
                "acceptEdits",
                "--model",
                "claude-sonnet-5-6",
            ],
            &[
                ("ANTHROPIC_BASE_URL", format!("http://127.0.0.1:{}", m.port)),
                ("ANTHROPIC_API_KEY", "mock".into()),
                ("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1".into()),
            ],
        );
        check_requests(&p, &m, ["src/seats/new.rs", "src/ships/more.rs"])
    });
}

fn codex(p: &Project, m: &Model, more: &[&str]) -> String {
    let home = p.home.path().join(".codex");
    std::fs::create_dir_all(&home).unwrap();
    let project = p.path().canonicalize().unwrap();
    let config = format!(
        "model = \"gpt-5.5\"\nmodel_provider = \"mock\"\n[model_providers.mock]\nname = \"mock\"\n\
         base_url = \"http://127.0.0.1:{}/v1\"\nwire_api = \"responses\"\n[projects.\"{}\"]\ntrust_level = \"trusted\"\n",
        m.port,
        project.display()
    );
    std::fs::write(home.join("config.toml"), config).unwrap();
    let args = [&["exec"], more, &["-s", "workspace-write", "edit"]].concat();
    real(
        p,
        "codex",
        &args,
        &[("CODEX_HOME", home.to_string_lossy().into_owned())],
    )
}

#[test]
#[ignore = "runs the installed Codex against the model server of this file"]
fn real_codex_reads_the_memory_before_the_change() {
    in_time(|| {
        let p = Project::with(Codex);
        work(&p);
        let add = |f: &str| json!(format!("*** Begin Patch\n*** Add File: {f}\n+new\n*** End Patch\n"));
        let m = Model::new(vec![
            Say::Call("apply_patch", add("src/seats/new.rs")),
            Say::Call("apply_patch", add("src/seats/new.rs")),
            Say::Call("apply_patch", add("src/seats/more.rs")),
            Say::Call("apply_patch", add("src/ships/more.rs")),
        ]);
        // A person trusts the hooks in /hooks; a run without a person says it here.
        codex(&p, &m, &["--dangerously-bypass-hook-trust"]);
        check_requests(&p, &m, ["src/seats/new.rs", "src/ships/more.rs"])
    });
}

#[test]
#[ignore = "runs the installed Codex against the model server of this file"]
fn real_codex_without_trusted_hooks_has_the_mcp_tools() {
    let p = Project::with(Codex);
    work(&p);
    let ask = json!({ "paths": ["src/seats/hold.rs"] });
    let m = Model::new(vec![Say::Call("mcp__lorebook/context", ask)]);
    codex(&p, &m, &["--dangerously-bypass-approvals-and-sandbox"]);
    let r = m.requests();
    assert!(silent_on(&r[0], &SHIPS), "MCP pushes nothing");
    assert!(r[0].contains("lorebook"), "the tools are named: {}", r[0]);
    assert!(says(&r[1], &SEATS), "{}", r[1]);
}

#[test]
#[ignore = "runs the installed Gemini CLI against the model server of this file"]
fn real_gemini_cli_reads_the_memory_before_the_change() {
    in_time(|| {
        let p = Project::with(Gemini);
        work(&p);
        let own = json!({ "security": { "auth": { "selectedType": "gemini-api-key" } }, "telemetry": { "enabled": false },
        "privacy": { "usageStatisticsEnabled": false }, "general": { "enableAutoUpdate": false } });
        let home: PathBuf = p.home.path().join(".gemini");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::write(home.join("settings.json"), own.to_string()).unwrap();
        let file = |f: &str| json!({ "file_path": p.path().canonicalize().unwrap().join(f), "content": "new\n" });
        let m = Model::new(vec![
            Say::Call("write_file", file("src/seats/new.rs")),
            Say::Call("write_file", file("src/seats/new.rs")),
            Say::Call("write_file", file("src/seats/more.rs")),
            Say::Call("write_file", file("src/ships/more.rs")),
        ]);
        real(
            &p,
            "gemini",
            &["-m", "gemini-2.5-flash", "--approval-mode", "yolo", "-p", "edit"],
            &[
                ("GEMINI_API_KEY", "mock".into()),
                ("GOOGLE_GEMINI_BASE_URL", format!("http://127.0.0.1:{}", m.port)),
                ("GEMINI_CLI_TRUST_WORKSPACE", "true".into()),
            ],
        );
        check_requests(&p, &m, ["src/seats/new.rs", "src/ships/more.rs"])
    });
}
