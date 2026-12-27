//! Included memories, a cm-owned memory and the import of a cm export, in temp folders.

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

fn project(p: &Path) {
    std::fs::create_dir_all(p).unwrap();
    assert!(
        Command::new("git")
            .args(["init", "-q"])
            .current_dir(p)
            .status()
            .unwrap()
            .success()
    );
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
}

/// A small export in cm's form: Unix times, a lesson without a number, a replace written
/// only on the older record.
fn cm_export(root: &Path) {
    let w = |p: &str, t: &str| {
        let f = root.join(p);
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(f, t).unwrap();
    };
    w("format.toml", "format = 1\n");
    w(
        "decisions/d-0001.md",
        "```toml\nkey = \"d-0001\"\nkind = \"decision\"\nnumber = 1\nversion = \"v-1\"\nstate = \"replaced\"\nseq = 1\nauthor = \"import\"\nhuman = false\nadr = false\ntitle = \"Deploy by hand\"\nreplaced_by = \"d-0002\"\nat = 1795707760\n```\n\nA person deploys by hand.\n",
    );
    w(
        "decisions/d-0002.md",
        "```toml\nkey = \"d-0002\"\nkind = \"decision\"\nnumber = 2\nversion = \"v-2\"\nstate = \"active\"\nseq = 1\nauthor = \"import\"\nhuman = false\nadr = false\ntitle = \"Deploy through the train\"\nat = 1795707760\n```\n\nThe train deploys what landed.\n",
    );
    w(
        "lessons/lesson-1.md",
        "```toml\nkey = \"lesson-1\"\nkind = \"lesson\"\nversion = \"l-lesson-1-1\"\nstate = \"active\"\nseq = 1\nauthor = \"foreman\"\nhuman = false\nadr = false\ntitle = \"stack: rust; failure: ticket.red\"\ncue_stacks = [\"rust\"]\nat = 1796396889\n```\n\nLesson: run the deploy check before landing.\n",
    );
}

#[test]
fn a_cm_memory_is_read_and_never_written() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path();
    cm_export(&p.join("docs/memory"));
    assert!(
        Command::new("git")
            .args(["init", "-q"])
            .current_dir(p)
            .status()
            .unwrap()
            .success()
    );
    ok(p, &["init", "--cm"]);
    assert_eq!(json(p, &["show", "lesson-1"])["record"]["number"], 1);
    assert_eq!(json(p, &["search", "deploy"])["hits"][0]["key"], "d-0002");
    let out = lb(p, &["add", "--title", "x", "--text", "y"]);
    assert_eq!(out.status.code(), Some(7));
    let out = lb(p, &["check", "--json"]);
    assert_eq!(out.status.code(), Some(4));
    let found: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(found["findings"][0]["rule"], "one_sided_replace");
    assert_eq!(
        found["findings"].as_array().unwrap().len(),
        1,
        "only cm's one-sided replace: {found}"
    );
}

#[test]
fn a_cm_export_is_imported() {
    let d = tempfile::tempdir().unwrap();
    cm_export(&d.path().join("cm"));
    let p = d.path().join("lb");
    project(&p);
    let rep = json(&p, &["import", "--cm", "../cm"]);
    assert_eq!(
        (rep["records"].as_u64(), rep["links_completed"].as_u64()),
        (Some(3), Some(1))
    );
    assert_eq!(rep["kinds_added"][0], "lesson");
    // The memory is ok; exit 8 because its lesson and d-0002 say nearly the same.
    let out = lb(&p, &["check", "--json"]);
    assert_eq!(out.status.code(), Some(8));
    let found: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(
        (&found["errors"], &found["warnings"]),
        (&0.into(), &0.into()),
        "{found}"
    );
    assert_eq!(json(&p, &["show", "d-0002"])["record"]["replaces"][0], "d-0001");
    assert_eq!(
        json(
            &p,
            &[
                "add",
                "--kind",
                "lesson",
                "--title",
                "stack: go",
                "--text",
                "Lesson: x."
            ]
        )["key"],
        "lesson-2"
    );
    assert_eq!(
        lb(&p, &["import", "--cm", "../cm"]).status.code(),
        Some(6),
        "a second import is refused"
    );
}

#[test]
fn memories_in_one_worktree_can_share_a_record_key() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    project(root);
    ok(root, &["add", "--title", "Root", "--text", "Root policy."]);
    let cfg = root.join("lorebook.toml");
    let mut text = std::fs::read_to_string(&cfg).unwrap();
    for name in ["train", "ferry"] {
        let path = format!("{name}/rules");
        let book = root.join(&path);
        std::fs::create_dir_all(&book).unwrap();
        ok(&book, &["init"]);
        ok(&book, &["add", "--title", name, "--text", &format!("{name} policy.")]);
        text += &format!("\n[[include]]\nname = \"{name}\"\npath = \"{path}\"\n");
    }
    std::fs::write(cfg, text).unwrap();

    for (key, title) in [("d-0001", "Root"), ("train:d-0001", "train"), ("ferry:d-0001", "ferry")] {
        assert_eq!(json(root, &["show", key])["record"]["title"], title);
    }
    let results = json(root, &["search", "ferry"]);
    assert_eq!(results["hits"][0]["key"], "ferry:d-0001");
    assert!(root.join(".git/lorebook/store.db").is_file());
}

#[test]
fn an_included_memory_is_searched_and_shown() {
    let d = tempfile::tempdir().unwrap();
    let main = d.path().join("main");
    let sub = d.path().join("sub");
    project(&main);
    project(&sub);
    ok(
        &main,
        &[
            "add",
            "--area",
            "core",
            "--title",
            "Deploy through the train",
            "--text",
            "The train deploys what landed.",
        ],
    );
    ok(
        &sub,
        &[
            "add",
            "--area",
            "core",
            "--title",
            "Sub keeps its own config",
            "--text",
            "Config lives in sub.",
        ],
    );
    let cfg = sub.join("lorebook.toml");
    let mut text = std::fs::read_to_string(&cfg).unwrap();
    text += "\n[[include]]\nname = \"main\"\npath = \"../main\"\n";
    std::fs::write(&cfg, text).unwrap();

    let hits = json(&sub, &["search", "deploy"]);
    assert_eq!(hits["hits"][0]["key"], "main:d-0001");
    assert_eq!(
        json(&sub, &["show", "main:d-0001"])["record"]["title"],
        "Deploy through the train"
    );
    assert_eq!(
        json(&sub, &["search", "deploy", "--area", "core"])["hits"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
    let ctx = json(&sub, &["context", "--area", "core", "--query", "deploy config"]);
    let keys: Vec<&str> = ctx["pieces"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["key"].as_str().unwrap())
        .collect();
    assert!(keys.contains(&"main:d-0001") && keys.contains(&"d-0001"), "{keys:?}");
    assert_eq!(lb(&sub, &["show", "other:d-0001"]).status.code(), Some(3));
}
