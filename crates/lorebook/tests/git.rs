//! lb and branches, each test in its own git repository with a local main.

use std::path::Path;
use std::process::{Command, Output};

fn lb(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_lb"))
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap()
}

fn ok(dir: &Path, args: &[&str]) -> String {
    let out = lb(dir, args);
    assert!(
        out.status.success(),
        "lb {args:?}: {}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

fn json(dir: &Path, args: &[&str]) -> serde_json::Value {
    let mut a = args.to_vec();
    a.push("--json");
    serde_json::from_str(&ok(dir, &a)).unwrap()
}

fn git(dir: &Path, args: &[&str]) -> Output {
    Command::new("git")
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.invalid",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap()
}

fn g(dir: &Path, args: &[&str]) {
    let out = git(dir, args);
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// A repository with main holding one area and one decision, and branches a and b from it.
fn repo() -> tempfile::TempDir {
    let d = tempfile::tempdir().unwrap();
    let p = d.path();
    g(p, &["init", "-q", "-b", "main"]);
    ok(p, &["init"]);
    ok(
        p,
        &[
            "area",
            "add",
            "core",
            "--title",
            "Core",
            "--about",
            "The core.",
            "--path",
            "src/**",
        ],
    );
    ok(
        p,
        &[
            "add",
            "--area",
            "core",
            "--title",
            "Keep one store",
            "--text",
            "One store per checkout.",
        ],
    );
    g(p, &["add", "-A"]);
    g(p, &["commit", "-qm", "start"]);
    g(p, &["branch", "a"]);
    g(p, &["branch", "b"]);
    d
}

fn commit(p: &Path, msg: &str) {
    g(p, &["add", "-A"]);
    g(p, &["commit", "-qm", msg]);
}

#[test]
fn a_number_taken_on_main_moves_before_the_pull() {
    let d = repo();
    let p = d.path();
    g(p, &["checkout", "-q", "a"]);
    ok(
        p,
        &[
            "add",
            "--area",
            "core",
            "--title",
            "Search by stems",
            "--text",
            "Words match by stem.",
        ],
    );
    commit(p, "a");
    g(p, &["checkout", "-q", "main"]);
    g(p, &["merge", "-q", "--no-ff", "a", "-m", "land a"]);
    g(p, &["checkout", "-q", "b"]);
    ok(
        p,
        &[
            "add",
            "--area",
            "core",
            "--title",
            "Budget the context",
            "--why",
            "d-0001",
            "--text",
            "Builds on decision 1; this is decision 2.",
        ],
    );
    commit(p, "b");

    let st = json(p, &["status"]);
    assert_eq!(st["status"]["added"][0]["key"], "d-0002");
    assert_eq!(st["renumber"][0]["to"], "d-0003");
    let moved = json(p, &["renumber"]);
    assert_eq!(moved["moves"][0]["from"], "d-0002");
    let r = json(p, &["show", "d-0003"]);
    assert_eq!(r["record"]["title"], "Budget the context");
    assert_eq!(r["record"]["body"], "Builds on decision 1; this is decision 3.");
    assert_eq!(r["record"]["why"][0], "d-0001");
    assert_eq!(json(p, &["show", "d-0002"])["record"]["title"], "Search by stems");
    ok(p, &["check"]);
    commit(p, "renumber");
    assert!(
        git(p, &["merge", "-q", "main", "-m", "pull"]).status.success(),
        "the pull is clean now"
    );
    ok(p, &["check"]);
    assert_eq!(json(p, &["list"]).as_array().unwrap().len(), 3);
}

#[test]
fn a_pull_with_conflict_markers_is_settled_by_renumber() {
    let d = repo();
    let p = d.path();
    g(p, &["checkout", "-q", "a"]);
    ok(
        p,
        &[
            "add",
            "--area",
            "core",
            "--title",
            "Search by stems",
            "--text",
            "Words match by stem.",
        ],
    );
    commit(p, "a");
    g(p, &["checkout", "-q", "main"]);
    g(p, &["merge", "-q", "--no-ff", "a", "-m", "land a"]);
    g(p, &["checkout", "-q", "b"]);
    ok(
        p,
        &[
            "add",
            "--area",
            "core",
            "--title",
            "Budget the context",
            "--text",
            "Never over the budget.",
        ],
    );
    commit(p, "b");
    // A pull that conflicts and is committed with its markers (as spruce does).
    assert!(!git(p, &["merge", "-q", "main", "-m", "pull"]).status.success());
    commit(p, "pull with conflicts");

    let out = lb(p, &["list"]);
    assert_eq!(out.status.code(), Some(6));
    assert!(String::from_utf8_lossy(&out.stderr).contains("lb renumber"));
    let moved = json(p, &["renumber"]);
    assert_eq!(
        (moved["moves"][0]["from"].as_str(), moved["moves"][0]["to"].as_str()),
        (Some("d-0002"), Some("d-0003"))
    );
    ok(p, &["check"]);
    assert_eq!(json(p, &["show", "d-0002"])["record"]["title"], "Search by stems");
    assert_eq!(json(p, &["show", "d-0003"])["record"]["title"], "Budget the context");
}

#[test]
fn pending_history_and_stale() {
    let d = repo();
    let p = d.path();
    std::fs::create_dir_all(p.join("src")).unwrap();
    std::fs::write(p.join("src/store.rs"), "fn a() {}\n").unwrap();
    g(p, &["checkout", "-q", "a"]);
    ok(
        p,
        &[
            "add",
            "--area",
            "core",
            "--title",
            "Search by stems",
            "--ref",
            "src/store.rs",
            "--text",
            "Words match by stem.",
        ],
    );
    commit(p, "a: search");
    g(p, &["checkout", "-q", "b"]);
    // Branch a's record is pending elsewhere: hidden unless asked for.
    assert_eq!(json(p, &["search", "stems"])["hits"].as_array().unwrap().len(), 0);
    let found = json(p, &["search", "stems", "--pending"]);
    assert_eq!(found["hits"][0]["key"], "a:d-0002");
    assert_eq!(json(p, &["pending"])["pending"][0]["branch"], "a");
    let added = json(
        p,
        &[
            "add",
            "--area",
            "core",
            "--title",
            "Search by word stems",
            "--text",
            "Again.",
        ],
    );
    assert_eq!(added["same_topic_pending"][0], "a has pending d-0002 «Search by stems»");

    g(p, &["checkout", "-q", "-f", "a"]);
    let h = json(p, &["history", "d-0002"]);
    assert_eq!(h["steps"].as_array().unwrap().len(), 1);
    assert_eq!(h["steps"][0]["commit"]["subject"], "a: search");
    // d-0001 has no refs: the file came after it, through the paths of its area.
    let st = json(p, &["stale"]);
    assert_eq!(st["stale"].as_array().unwrap().len(), 1);
    assert_eq!(st["stale"][0]["key"], "d-0001");
    assert_eq!(st["stale"][0]["links"][0]["from"], "area:core");
    std::fs::write(p.join("src/store.rs"), "fn b() {}\n").unwrap();
    commit(p, "change the store");
    let st = json(p, &["stale"]);
    let own = st["stale"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["key"] == "d-0002")
        .unwrap();
    assert_eq!(own["changed"][0][0], "src/store.rs");
}
