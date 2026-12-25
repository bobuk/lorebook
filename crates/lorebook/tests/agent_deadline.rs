//! The 200 ms of a hook, measured from outside: from the start of the process to its end with
//! both of its outputs closed, which is what an agent waits for. The memory is populated and
//! invented. Run it alone, and with `--nocapture` to read the table:
//! `cargo test -p lorebook --test agent_deadline -- --test-threads=1 --nocapture`.

use std::io::Write as _;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use lorebook_core::{Area, Config, New, Store, count};
use serde_json::{Value, json};

const DEADLINE: Duration = Duration::from_millis(200);
const AREAS: usize = 12;
const DECISIONS: usize = 300;
const RUNS: usize = 12;

/// A busy machine makes also an empty process late, so a run over the deadline is measured
/// again; one that is late each time is late by itself.
const TRIES: usize = 4;

/// The tests of this file measure time: one at a time, also when the threads are not limited.
static ALONE: Mutex<()> = Mutex::new(());

fn alone() -> MutexGuard<'static, ()> {
    ALONE.lock().unwrap_or_else(|e| e.into_inner())
}

struct Project {
    dir: tempfile::TempDir,
}

struct Run {
    took: Duration,
    out: String,
}

impl Project {
    /// A copy of the harbour: it is made once for all tests.
    fn new() -> Project {
        static MADE: OnceLock<Project> = OnceLock::new();
        let p = Project {
            dir: tempfile::tempdir().unwrap(),
        };
        copy(MADE.get_or_init(Project::harbour).path(), p.path());
        // The first question of a checkout reads git; any command that asks does it.
        p.lb(&["context", "src/pier-0/boat_0.rs"]);
        p
    }

    /// Made with the library: 300 commands would take long.
    fn harbour() -> Project {
        let p = Project {
            dir: tempfile::tempdir().unwrap(),
        };
        p.git(&["init", "-q", "-b", "main"]);
        p.lb(&["init"]);
        let cfg = Config::parse(&std::fs::read_to_string(p.path().join("lorebook.toml")).unwrap()).unwrap();
        let mut s = Store::in_memory(&cfg).unwrap();
        for a in 0..AREAS {
            let key = format!("pier-{a}");
            s.add_area(Area {
                key: key.clone(),
                title: format!("Pier {a}"),
                position: a as i64 + 1,
                parent: None,
                paths: vec![format!("src/{key}/**")],
                about: "A pier of the invented harbour.".into(),
            })
            .unwrap();
            let bullets: String = (0..20)
                .map(|n| {
                    format!(
                        "- Rule {n} of pier {a}: ropes of kind {n} are changed after {} days at sea.\n",
                        n + 3
                    )
                })
                .collect();
            let body = format!("## Mandatory rules\n\n- Pier {a} is closed in a storm.\n\n## Ropes\n\n{bullets}");
            s.add(&cfg, record("spec", &key, &key, &format!("Pier {a}"), &body, vec![]))
                .unwrap();
        }
        for n in 0..DECISIONS {
            let a = n % AREAS;
            let body = format!(
                "Boat {n} moors on the left side of pier {a}. The left side is deeper by {} metres, and the wind comes \
                 from the right in most months.\n\n## Details\n\nThe harbour master measured the depth {} times, in \
                 summer and in winter. The right side stays free for boats that only unload.",
                n % 7 + 1,
                n % 5 + 2
            );
            let title = format!("Boat {n} moors on the left");
            let refs = vec![format!("src/pier-{a}/boat_{n}.rs")];
            s.add(&cfg, record("decision", &format!("pier-{a}"), "", &title, &body, refs))
                .unwrap();
            p.write(&format!("src/pier-{a}/boat_{n}.rs"), "// boat\n");
        }
        for f in s.export(&cfg).unwrap() {
            p.write(&format!(".lorebook/{}", f.path), &f.text);
        }
        p.lb(&["sync"]);
        p.git(&["add", "-A"]);
        p.git(&["commit", "-q", "-m", "harbour"]);
        p
    }

    fn path(&self) -> &Path {
        self.dir.path()
    }

    fn write(&self, name: &str, text: &str) {
        let p = self.path().join(name);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }

    fn git(&self, args: &[&str]) {
        let who = ["-c", "user.name=Ann", "-c", "user.email=ann@example.com"];
        let s = Command::new("git")
            .args(who)
            .args(args)
            .current_dir(self.path())
            .status();
        assert!(s.unwrap().success());
    }

    fn lb(&self, args: &[&str]) {
        let mut c = Command::new(env!("CARGO_BIN_EXE_lb"));
        let out = c.args(args).current_dir(self.path()).output().unwrap();
        assert!(out.status.success(), "lb {args:?}: {out:?}");
    }

    fn state(&self, name: &str) -> std::path::PathBuf {
        self.path().join(".git/lorebook").join(name)
    }

    fn edit(&self, session: &str, area: usize) -> Value {
        json!({
            "session_id": session, "cwd": self.path(), "hook_event_name": "PreToolUse", "tool_name": "Write",
            "tool_input": { "file_path": self.path().join(format!("src/pier-{area}/boat_{area}.rs")), "content": "" },
        })
    }

    fn start(&self, session: &str) -> Value {
        json!({ "session_id": session, "cwd": self.path(), "hook_event_name": "SessionStart", "source": "startup" })
    }

    fn run(&self, input: &str, close: bool, path: Option<&str>) -> Run {
        let mut c = Command::new(env!("CARGO_BIN_EXE_lb"));
        c.args(["agent", "hook", "claude"]).current_dir(self.path());
        c.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        if let Some(p) = path {
            c.env("PATH", p);
        }
        let begin = Instant::now();
        let mut child = c.spawn().unwrap();
        let mut stdin = child.stdin.take().unwrap();
        stdin.write_all(input.as_bytes()).ok();
        // An agent that forgets to close the input.
        let open = (!close).then_some(stdin);
        let out = child.wait_with_output().unwrap();
        let took = begin.elapsed();
        drop(open);
        assert_eq!(out.status.code(), Some(0));
        assert!(out.stderr.is_empty(), "{}", String::from_utf8_lossy(&out.stderr));
        Run {
            took,
            out: String::from_utf8(out.stdout).unwrap(),
        }
    }

    /// The runs of one case, each inside the deadline.
    fn measure(&self, what: &str, runs: usize, mut one: impl FnMut(usize) -> Run) -> Vec<Run> {
        let mut again = 0;
        let mut n = 0;
        let mut all = Vec::new();
        for _ in 0..runs {
            let mut tries = 0;
            let r = loop {
                let r = one(n);
                (n, tries) = (n + 1, tries + 1);
                if r.took <= DEADLINE {
                    break r;
                }
                assert!(
                    tries < TRIES,
                    "{what}: {:?} and {tries} times over {DEADLINE:?}",
                    r.took
                );
                again += 1;
            };
            all.push(r);
        }
        let mut ms: Vec<f64> = all.iter().map(|r| r.took.as_secs_f64() * 1000.0).collect();
        ms.sort_by(f64::total_cmp);
        let said = all.iter().filter(|r| !r.out.is_empty()).count();
        println!(
            "{what:<44} {runs:>3} runs   min {:>5.1}   median {:>5.1}   max {:>5.1} ms   {said:>2} with memory{}",
            ms[0],
            ms[ms.len() / 2],
            ms[ms.len() - 1],
            if again > 0 {
                format!("   ({again} measured again)")
            } else {
                String::new()
            }
        );
        all
    }
}

fn copy(from: &Path, to: &Path) {
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let there = to.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            std::fs::create_dir_all(&there).unwrap();
            copy(&e.path(), &there);
        } else {
            std::fs::copy(e.path(), there).unwrap();
        }
    }
}

fn record(kind: &str, area: &str, slug: &str, title: &str, body: &str, refs: Vec<String>) -> New {
    New {
        kind: kind.into(),
        area: Some(area.into()),
        slug: Some(slug.to_string()).filter(|s| !s.is_empty()),
        title: title.into(),
        body: body.into(),
        refs,
        author: "agent".into(),
        at: "2026-12-24".into(),
        ..New::default()
    }
}

fn text_of(out: &str) -> String {
    let v: Value = serde_json::from_str(out).unwrap();
    let h = &v["hookSpecificOutput"];
    let t = h["permissionDecisionReason"]
        .as_str()
        .or(h["additionalContext"].as_str());
    t.unwrap().to_string()
}

fn environment(p: &Project) {
    let bytes = std::fs::metadata(p.state("store.db")).unwrap().len();
    let load = std::fs::read_to_string("/proc/loadavg").unwrap_or_default();
    println!(
        "\nmemory: {AREAS} areas, {} records, store {:.1} MB; {DECISIONS} source files; {} build; {} {}, {} threads, load {}",
        AREAS + DECISIONS,
        bytes as f64 / 1e6,
        if cfg!(debug_assertions) { "debug" } else { "release" },
        std::env::consts::OS,
        std::env::consts::ARCH,
        std::thread::available_parallelism().map_or(0, |n| n.get()),
        load.split(' ').next().unwrap_or("?"),
    );
}

#[test]
fn a_prepared_memory_is_delivered_inside_the_deadline() {
    let _alone = alone();
    let p = Project::new();
    environment(&p);

    // Cold: the first process of the session, with no state file yet.
    let cold = p.measure("cold: first edit, no state yet", RUNS, |n| {
        for end in ["", "-wal", "-shm"] {
            std::fs::remove_file(p.state(&format!("sessions.db{end}"))).ok();
        }
        p.run(&p.edit(&format!("cold-{n}"), 1).to_string(), true, None)
    });
    let warm = p.measure("warm: first edit of a new session", RUNS, |n| {
        p.run(&p.edit(&format!("warm-{n}"), 2).to_string(), true, None)
    });
    for (area, runs) in [(1, &cold), (2, &warm)] {
        let said: Vec<String> = runs
            .iter()
            .filter(|r| !r.out.is_empty())
            .map(|r| text_of(&r.out))
            .collect();
        // A run that a busy machine cut off is silent; most are not.
        assert!(
            said.len() * 2 > RUNS,
            "only {} of {RUNS} brought the memory",
            said.len()
        );
        for t in &said {
            assert!(t.contains(&format!("Pier {area} is closed in a storm.")), "{t}");
            assert!(
                t.contains(&format!("Boat {area} moors on the left side of pier {area}.")),
                "{t}"
            );
            let next = format!("Pier {} is closed", area + 1);
            assert!(!t.contains(&next), "{t}");
            assert!(
                count(t) <= 2000 && t.len() <= 9800,
                "{} tokens, {} bytes",
                count(t),
                t.len()
            );
            assert!(count(t) > 500, "the budget is used: {}", count(t));
        }
    }

    let done = p.measure("warm: an area the session has", RUNS, |n| {
        let s = format!("known-{}", n / 100);
        if n == 0 {
            while p.run(&p.edit(&s, 3).to_string(), true, None).out.is_empty() {
                std::thread::sleep(Duration::from_millis(1100));
            }
        }
        p.run(&p.edit(&s, 3).to_string(), true, None)
    });
    assert!(done.iter().all(|r| r.out.is_empty()));

    p.write("src/pier-4/boat_4.rs", "// changed\n");
    let start = p.measure("warm: start of a session", RUNS, |n| {
        p.run(&p.start(&format!("start-{n}")).to_string(), true, None)
    });
    let said: Vec<String> = start
        .iter()
        .filter(|r| !r.out.is_empty())
        .map(|r| text_of(&r.out))
        .collect();
    assert!(
        said.len() * 2 > RUNS,
        "only {} of {RUNS} brought the memory",
        said.len()
    );
    assert!(said.iter().all(|t| t.contains("Pier 4 is closed in a storm.")));
}

#[test]
fn a_fresh_clone_is_in_time_and_ready_after_any_command() {
    let _alone = alone();
    let p = Project::new();
    // The whole export has to be read: a run may give up, and must not leave half a store.
    p.measure("fresh clone: no store yet", 3, |n| {
        std::fs::remove_dir_all(p.path().join(".git/lorebook")).ok();
        p.run(&p.edit(&format!("clone-{n}"), 5).to_string(), true, None)
    });
    p.lb(&["sync"]);
    p.lb(&["context", "src/pier-5/boat_5.rs"]);
    let begin = Instant::now();
    let mut n = 0;
    while p
        .run(&p.edit(&format!("ready-{n}"), 5).to_string(), true, None)
        .out
        .is_empty()
    {
        n += 1;
        assert!(begin.elapsed() < Duration::from_secs(20));
    }
}

#[test]
fn locks_do_not_hold_the_agent() {
    let _alone = alone();
    let p = Project::new();
    p.run(&p.edit("first", 0).to_string(), true, None);
    for file in ["store.db", "sessions.db"] {
        let c = rusqlite::Connection::open(p.state(file)).unwrap();
        c.busy_timeout(Duration::from_secs(5)).unwrap();
        c.execute_batch("BEGIN EXCLUSIVE").unwrap();
        let held = p.measure(&format!("{file} locked by another process"), 5, |n| {
            p.run(&p.edit(&format!("{file}-{n}"), 6).to_string(), true, None)
        });
        c.execute_batch("ROLLBACK").unwrap();
        if file == "sessions.db" {
            assert!(
                held.iter().all(|r| r.out.is_empty()),
                "nothing is given that cannot be noted"
            );
            // The same session gets it with its next event.
            let begin = Instant::now();
            while p
                .run(&p.edit("sessions.db-0", 6).to_string(), true, None)
                .out
                .is_empty()
            {
                assert!(begin.elapsed() < Duration::from_secs(20));
                std::thread::sleep(Duration::from_millis(300));
            }
        }
    }
    // Six agents at once, each with a session of its own.
    let all = p.measure("6 sessions at once, the slowest", 3, |n| {
        let runs: Vec<Run> = std::thread::scope(|t| {
            let p = &p;
            let each: Vec<_> = (0..6)
                .map(|i| t.spawn(move || p.run(&p.edit(&format!("many-{n}-{i}"), i).to_string(), true, None)))
                .collect();
            each.into_iter().map(|r| r.join().unwrap()).collect()
        });
        runs.into_iter().max_by_key(|r| r.took).unwrap()
    });
    assert_eq!(all.len(), 3);
}

#[test]
fn bad_input_and_slow_work_end_in_time() {
    let _alone = alone();
    let p = Project::new();
    let silent = |runs: Vec<Run>| assert!(runs.iter().all(|r| r.out.is_empty()));
    silent(p.measure("malformed input", 5, |_| p.run("{ \"session_id\": ", true, None)));
    silent(p.measure("input that is never closed", 5, |n| {
        p.run(&p.edit(&format!("open-{n}"), 7).to_string(), false, None)
    }));
    let big = "x".repeat(20_000_000);
    p.measure("an edit of 20 MB", 3, |n| {
        let mut e = p.edit(&format!("big-{n}"), 7);
        e["tool_input"]["content"] = big.as_str().into();
        p.run(&e.to_string(), true, None)
    });
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        // Every git call takes three seconds.
        let bin = tempfile::tempdir().unwrap();
        let git = bin.path().join("git");
        std::fs::write(&git, "#!/bin/sh\nexec sleep 3\n").unwrap();
        std::fs::set_permissions(&git, std::fs::Permissions::from_mode(0o755)).unwrap();
        let path = format!("{}:{}", bin.path().display(), std::env::var("PATH").unwrap());
        silent(p.measure("a git that takes 3 s, first edit", 5, |n| {
            p.run(&p.edit(&format!("slow-{n}"), 8).to_string(), true, Some(&path))
        }));
        silent(p.measure("a git that takes 3 s, start", 5, |n| {
            p.run(&p.start(&format!("slow-{n}")).to_string(), true, Some(&path))
        }));
    }
}
