//! The budget of the first Russian answer on a machine that pauses: `lb search-eval` starts a
//! stand-in for lb here, which sleeps before it answers one question.
#![cfg(unix)]

use std::path::Path;
use std::process::Command;

use lorebook_core::search_eval::Corpus;
use serde_json::Value;

/// Longer than an answer of a debug build on a busy machine.
const STALL_MS: f64 = 2000.0;

/// Makes the stand-in. `search-eval` starts the program it is itself, so the copy of lb that runs
/// is replaced while it runs, by the `git init` it calls before it measures. Linux then names the
/// running program "lb (deleted)", macOS still "lb". Only other processes write the scripts: a
/// program that this process has open for writing could not be started by a test beside this one.
const SET_UP: &str = r#"
set -e
mkdir bin tmp
cp "$LB" lb
cat > stand-in <<'END'
#!/bin/sh
case "$*" in
*"$STALL_QUESTION"*)
    if [ "$STALL_ALWAYS" = 1 ] || [ ! -e "$STALL_DIR/stalled" ]; then
        : > "$STALL_DIR/stalled"
        sleep 2
    fi ;;
esac
exec "$LB" "$@"
END
cat > bin/git <<'END'
#!/bin/sh
if [ ! -e "$STALL_DIR/replaced" ]; then
    : > "$STALL_DIR/replaced"
    rm "$STALL_DIR/lb"
    cp "$STALL_DIR/stand-in" "$STALL_DIR/lb"
    cp "$STALL_DIR/stand-in" "$STALL_DIR/lb (deleted)"
fi
PATH=${PATH#*:}
exec git "$@"
END
chmod +x stand-in bin/git
"#;

/// Runs the timings with a pause before the first question: once, or each time it is asked.
fn eval(dir: &Path, always: bool) -> (Option<i32>, Value) {
    let lb = env!("CARGO_BIN_EXE_lb");
    let made = Command::new("sh")
        .args(["-c", SET_UP])
        .current_dir(dir)
        .env("LB", lb)
        .status()
        .unwrap();
    assert!(made.success());
    let path = std::env::var("PATH").unwrap();
    let out = Command::new(dir.join("lb"))
        .args(["search-eval", "--timings", "--check", "--json"])
        .current_dir(dir)
        .env("PATH", format!("{}:{path}", dir.join("bin").display()))
        .env("TMPDIR", dir.join("tmp"))
        .env("LB", lb)
        .env("STALL_DIR", dir)
        .env("STALL_QUESTION", &Corpus::bundled().unwrap().questions[0].ru)
        .env("STALL_ALWAYS", if always { "1" } else { "0" })
        .output()
        .unwrap();
    assert!(dir.join("stalled").exists(), "no answer was held up: {out:?}");
    let v =
        serde_json::from_slice(&out.stdout).unwrap_or_else(|e| panic!("{e}: {}", String::from_utf8_lossy(&out.stderr)));
    (out.status.code(), v)
}

/// The tries over the budget that took at least the pause.
fn held_up(v: &Value) -> usize {
    let tries = v["times"]["first_russian_answers_slow_tries_ms"].as_array().unwrap();
    tries.iter().filter(|t| t.as_f64().unwrap() >= STALL_MS).count()
}

#[test]
fn one_pause_of_the_machine_is_no_slow_answer() {
    let d = tempfile::tempdir().unwrap();
    let (_, v) = eval(d.path(), false);
    let first = &v["times"]["first_russian_answer"];
    assert!(first["max_ms"].as_f64().unwrap() < STALL_MS, "{first}");
    assert_eq!(first["samples"], 12, "each question counts once");
    assert_eq!(held_up(&v), 1, "the pause is reported: {}", v["times"]);
}

#[test]
fn an_answer_that_is_slow_each_time_is_refused() {
    let d = tempfile::tempdir().unwrap();
    let (code, v) = eval(d.path(), true);
    assert_eq!(code, Some(4));
    let first = &v["times"]["first_russian_answer"];
    assert!(first["max_ms"].as_f64().unwrap() >= STALL_MS, "{first}");
    assert_eq!(held_up(&v), 3, "{}", v["times"]);
    let problems = v["problems"].to_string();
    assert!(problems.contains("the budget is 300 ms"), "{problems}");
}
