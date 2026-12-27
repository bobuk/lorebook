//! Several lb at one moment on one memory: what one of them reported as saved is in the
//! export, whatever the others did meanwhile.

use std::collections::BTreeSet;
use std::path::Path;
use std::process::{Child, Command, Output, Stdio};

use serde_json::Value;

fn start(dir: &Path, args: &[&str]) -> Child {
    Command::new(env!("CARGO_BIN_EXE_lb"))
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap()
}

/// What a command printed as JSON; it must have done its work (8: with something to look at).
fn done(out: &Output) -> Value {
    assert!(
        matches!(out.status.code(), Some(0 | 8)),
        "{:?}: {}{}",
        out.status,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}

fn did(dir: &Path, args: &[&str]) -> Value {
    done(&start(dir, args).wait_with_output().unwrap())
}

/// Runs all commands at once and gives what each of them printed.
fn at_once(runs: Vec<Child>) -> Vec<Output> {
    runs.into_iter().map(|c| c.wait_with_output().unwrap()).collect()
}

fn memory() -> tempfile::TempDir {
    let tmp = tempfile::tempdir().unwrap();
    let git = Command::new("git")
        .args(["init", "-q"])
        .current_dir(tmp.path())
        .status();
    assert!(git.unwrap().success());
    did(tmp.path(), &["init", "--json"]);
    tmp
}

/// The texts of the decisions on disk.
fn texts(dir: &Path) -> Vec<String> {
    let files = std::fs::read_dir(dir.join(".lorebook/decisions")).unwrap();
    files
        .map(|f| std::fs::read_to_string(f.unwrap().path()).unwrap())
        .collect()
}

fn key(v: &Value) -> String {
    v["key"].as_str().unwrap().to_string()
}

const WRITERS: usize = 16;

#[test]
fn every_record_that_was_reported_as_saved_is_on_disk() {
    let tmp = memory();
    let dir = tmp.path();
    // The first round also makes the store, the others find one.
    for round in 1..=3 {
        let mut runs = Vec::new();
        for i in 0..WRITERS {
            let (title, text) = (format!("Title {round}-{i}"), format!("Text {round}-{i}-end."));
            runs.push(start(dir, &["add", "--title", &title, "--text", &text, "--json"]));
            // One that only reads loads the files again too.
            runs.push(start(dir, &["list", "--json"]));
        }
        let outs = at_once(runs);
        let keys: BTreeSet<String> = outs.iter().step_by(2).map(|o| key(&done(o))).collect();
        assert_eq!(keys.len(), WRITERS, "round {round}: a key was given twice");
        outs.iter().skip(1).step_by(2).for_each(|o| drop(done(o)));

        let all = texts(dir);
        assert_eq!(all.len(), round * WRITERS);
        for i in 0..WRITERS {
            let text = format!("Text {round}-{i}-end.");
            assert_eq!(all.iter().filter(|t| t.contains(&text)).count(), 1, "{text}");
        }
    }
    did(dir, &["check", "--json"]);
}

#[test]
fn edits_of_several_records_all_stay_and_of_one_version_only_one() {
    let tmp = memory();
    let dir = tmp.path();
    let made: Vec<Value> = (0..WRITERS)
        .map(|i| {
            did(
                dir,
                &["add", "--title", &format!("Title {i}"), "--text", "Old.", "--json"],
            )
        })
        .collect();
    let edit = |v: &Value, text: &str| {
        let (key, base) = (key(v), v["version"].as_str().unwrap().to_string());
        start(dir, &["edit", &key, "--base", &base, "--text", text, "--json"])
    };

    let runs = made.iter().enumerate().map(|(i, v)| edit(v, &format!("New {i}-end.")));
    let now: Vec<Value> = at_once(runs.collect()).iter().map(done).collect();
    let all = texts(dir);
    for i in 0..WRITERS {
        assert!(all.iter().any(|t| t.contains(&format!("New {i}-end."))), "edit {i}");
    }

    let outs = at_once((0..WRITERS).map(|i| edit(&now[0], &format!("Last {i}-end."))).collect());
    let won: Vec<usize> = (0..WRITERS).filter(|&i| outs[i].status.code() != Some(5)).collect();
    assert_eq!(won.len(), 1, "one edit of a version goes through");
    done(&outs[won[0]]);
    assert!(texts(dir).iter().any(|t| t.contains(&format!("Last {}-end.", won[0]))));
}
