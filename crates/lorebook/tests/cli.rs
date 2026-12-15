//! lb end to end, each test in its own git folder (the store goes into its .git).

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
        "lb {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

fn json(dir: &Path, args: &[&str]) -> serde_json::Value {
    let mut a = args.to_vec();
    a.push("--json");
    serde_json::from_str(&ok(dir, &a)).unwrap()
}

fn project() -> tempfile::TempDir {
    let d = tempfile::tempdir().unwrap();
    let g = Command::new("git")
        .args(["init", "-q"])
        .current_dir(d.path())
        .status()
        .unwrap();
    assert!(g.success());
    ok(d.path(), &["init"]);
    ok(
        d.path(),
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
    d
}

#[test]
fn a_decision_is_added_shown_and_edited() {
    let d = project();
    let p = d.path();
    let added = json(
        p,
        &[
            "add",
            "--area",
            "core",
            "--title",
            "Use SQLite",
            "--text",
            "SQLite is the store.\n\n## Why\n\nOne file.",
        ],
    );
    assert_eq!(added["key"], "d-0001");
    assert!(p.join(".lorebook/decisions/d-0001.md").exists());
    let shown = ok(p, &["show", "d-0001"]);
    assert!(
        shown.contains("SQLite is the store.") && !shown.contains("One file."),
        "{shown}"
    );
    assert!(ok(p, &["show", "d-0001#2"]).contains("One file."));

    let v1 = added["version"].as_str().unwrap().to_string();
    let edited = json(p, &["edit", "d-0001", "--base", &v1, "--title", "Use SQLite, one file"]);
    assert_eq!(edited["changed"], true);
    let stale = lb(p, &["edit", "d-0001", "--base", &v1, "--title", "Again"]);
    assert_eq!(stale.status.code(), Some(5));
    assert_eq!(ok(p, &["check"]).trim(), "memory ok");
}

#[test]
fn a_hand_edit_fails_check_until_adopted() {
    let d = project();
    let p = d.path();
    ok(p, &["add", "--area", "core", "--title", "T", "--text", "Body."]);
    let f = p.join(".lorebook/decisions/d-0001.md");
    std::fs::write(&f, std::fs::read_to_string(&f).unwrap().replace("Body.", "Changed.")).unwrap();
    let out = lb(p, &["check"]);
    assert_eq!(out.status.code(), Some(4));
    assert!(String::from_utf8_lossy(&out.stdout).contains("edited_outside"));
    ok(p, &["adopt"]);
    assert_eq!(ok(p, &["check"]).trim(), "memory ok");
    assert!(
        ok(p, &["show", "d-0001"]).contains("Changed."),
        "the store follows the export"
    );
}

#[test]
fn replacing_and_listing() {
    let d = project();
    let p = d.path();
    ok(p, &["add", "--area", "core", "--title", "Old", "--text", "Old."]);
    ok(
        p,
        &[
            "add",
            "--area",
            "core",
            "--title",
            "New",
            "--text",
            "New.",
            "--replaces",
            "d-0001",
        ],
    );
    let list = ok(p, &["list"]);
    assert!(list.contains("d-0002") && !list.contains("d-0001"), "{list}");
    assert!(ok(p, &["list", "--all"]).contains("d-0001  core  Old (replaced)"));
    let again = lb(
        p,
        &[
            "add",
            "--area",
            "core",
            "--title",
            "X",
            "--text",
            "x",
            "--replaces",
            "d-0001",
        ],
    );
    assert_eq!(again.status.code(), Some(6));
    assert_eq!(lb(p, &["show", "d-0099"]).status.code(), Some(3));
}

#[test]
fn a_cm_memory_is_read_only() {
    let d = project();
    let p = d.path();
    ok(p, &["add", "--area", "core", "--title", "T", "--text", "Body."]);
    let cfg = p.join("lorebook.toml");
    std::fs::write(
        &cfg,
        format!("owner = \"cm\"\n{}", std::fs::read_to_string(&cfg).unwrap()),
    )
    .unwrap();
    assert!(ok(p, &["show", "d-0001"]).contains("Body."));
    let out = lb(p, &["add", "--area", "core", "--title", "U", "--text", "x"]);
    assert_eq!(out.status.code(), Some(7));
    assert!(String::from_utf8_lossy(&out.stderr).contains("cm memory add"));
}

#[test]
fn no_config_is_not_found() {
    let d = tempfile::tempdir().unwrap();
    assert_eq!(lb(d.path(), &["list"]).status.code(), Some(3));
}

#[test]
fn search_and_context() {
    let d = project();
    let p = d.path();
    ok(
        p,
        &[
            "add",
            "--area",
            "core",
            "--title",
            "Deploy only from main",
            "--text",
            "No deploys from branches.",
            "--ref",
            "src/deploy.rs",
        ],
    );
    let found = json(p, &["search", "deploying"]);
    assert_eq!(found["hits"][0]["key"], "d-0001");
    std::fs::create_dir_all(p.join("src")).unwrap();
    let ctx = json(&p.join("src"), &["context", "deploy.rs", "--budget", "200"]);
    assert_eq!(ctx["areas"][0], "core");
    assert_eq!(ctx["pieces"][0]["key"], "d-0001");
    assert!(ctx["tokens"].as_u64().unwrap() <= 200);
    assert_eq!(lb(p, &["context", "README.md"]).status.code(), Some(6));
}
