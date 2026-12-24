//! `lb refs` and the commands that read links, each test in its own git repositories.

use std::path::Path;
use std::process::{Command, Output};

use serde_json::Value;

fn lb(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_lb"))
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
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

fn json(dir: &Path, args: &[&str]) -> Value {
    let mut a = args.to_vec();
    a.push("--json");
    serde_json::from_str(&ok(dir, &a)).unwrap()
}

/// The command fails with a code: words on stderr as text, one object with --json.
fn fails(dir: &Path, args: &[&str], code: i32) -> String {
    let out = lb(dir, args);
    assert_eq!(out.status.code(), Some(code), "lb {args:?}: {out:?}");
    assert!(out.stdout.is_empty() && !out.stderr.is_empty(), "lb {args:?}: {out:?}");
    let mut a = args.to_vec();
    a.push("--json");
    let out = lb(dir, &a);
    assert_eq!(out.status.code(), Some(code), "lb {a:?}");
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["exit"], code);
    v["error"].as_str().unwrap().to_string()
}

fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"])
        .args(["-c", "commit.gpgsign=false"])
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn commit(dir: &Path, msg: &str) {
    git(dir, &["add", "-A"]);
    git(dir, &["commit", "-q", "-m", msg]);
}

fn write(dir: &Path, path: &str, text: &str) {
    let p = dir.join(path);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
}

fn text(seed: &str) -> String {
    (0..30).map(|i| format!("{seed} line {i}\n")).collect()
}

fn project(p: &Path) {
    std::fs::create_dir_all(p).unwrap();
    git(p, &["init", "-q", "-b", "main"]);
    ok(p, &["init"]);
    ok(
        p,
        &["area", "add", "train", "--title", "Train", "--about", "How work lands."],
    );
    for f in [
        "src/train/land.rs",
        "src/train/queue.rs",
        "docs/train.md",
        "docs/my plan.md",
    ] {
        write(p, f, &text(f));
    }
}

fn column<'a>(v: &'a Value, name: &str) -> Vec<&'a str> {
    let list = v["links"].as_array().unwrap();
    list.iter().filter_map(|l| l[name].as_str()).collect()
}

#[test]
fn command_contract() {
    let d = tempfile::tempdir().unwrap();
    let p = &d.path().join("one");
    project(p);
    let add = |title: &str, more: &[&str]| -> String {
        let mut a = vec!["add", "--area", "train", "--title", title, "--text", "It says so."];
        a.extend(more);
        json(p, &a)["key"].as_str().unwrap().to_string()
    };
    ok(
        p,
        &[
            "area",
            "set",
            "train",
            "--path",
            "src/train/**",
            "--path",
            "docs/train.md",
        ],
    );
    let first = add("Hand landing", &["--ref", "src/train/land.rs"]);
    let second = add(
        "Land by train",
        &[
            "--ref",
            "src/train/land.rs:4",
            "--ref",
            "docs/my plan.md#order",
            "--replaces",
            &first,
        ],
    );
    let third = add("No links of its own", &[]);
    commit(p, "start");

    // for: direct before inherited, replaced ones only with --all, -C and paths from there.
    let v = json(p, &["refs", "for", "src/train/land.rs"]);
    assert_eq!(column(&v, "target"), ["area:train", &second, &third]);
    assert_eq!(column(&v, "via"), ["direct", "direct", "inherited"]);
    assert_eq!(v["links"][1]["expression"], "src/train/land.rs:4");
    assert_eq!(
        (&v["links"][1]["state"], &v["links"][1]["path"]),
        (&"linked".into(), &"src/train/land.rs".into())
    );
    let v = json(p, &["refs", "for", "src/train/land.rs", "--all"]);
    assert!(column(&v, "target").contains(&first.as_str()));
    let from = json(d.path(), &["-C", "one/src/train", "refs", "for", "land.rs"]);
    assert_eq!(column(&from, "target"), ["area:train", &second, &third]);
    let t = ok(p, &["refs", "for", "src/train/land.rs"]);
    assert!(
        t.contains(&format!("{second}  Land by train\n  links to src/train/land.rs:4")),
        "{t}"
    );
    assert!(t.contains("through area:train: src/train/**"), "{t}");
    write(p, "lone.txt", "x");
    assert!(ok(p, &["refs", "for", "lone.txt"]).contains("nothing in memory is linked to lone.txt"));
    assert_eq!(json(p, &["refs", "for", "lone.txt"])["links"], Value::Array(vec![]));
    fails(p, &["refs", "for", "../outside.rs"], 2);

    // files: a record, an area, one with nothing.
    let v = json(p, &["refs", "files", &second]);
    assert_eq!(
        column(&v, "path"),
        [
            "src/train/land.rs",
            "docs/my plan.md",
            "src/train/queue.rs",
            "docs/train.md"
        ]
    );
    let t = ok(p, &["refs", "files", "area:train"]);
    assert!(
        t.contains("src/train/**\n  src/train/land.rs\n  src/train/queue.rs\n") && t.contains("docs/train.md"),
        "{t}"
    );
    fails(p, &["refs", "files", "d-0404"], 3);
    fails(p, &["refs", "files", "area:none"], 3);
    fails(p, &["refs", "suggest", "d-0404"], 3);

    // Lists are replaced and cleared; what cannot be read is refused and changes nothing.
    fails(p, &["add", "--title", "Bad", "--text", "x", "--ref", "src/[a"], 6);
    fails(p, &["area", "set", "train", "--path", "../x"], 6);
    assert_eq!(
        lb(p, &["area", "set", "train", "--path", "x", "--no-paths"])
            .status
            .code(),
        Some(2)
    );
    let version = |k: &str| json(p, &["show", k])["record"]["version"].as_str().unwrap().to_string();
    let base = version(&second);
    ok(p, &["edit", &second, "--base", &base, "--ref", "src/train"]);
    fails(p, &["edit", &second, "--base", &version(&second), "--ref", "src/{a"], 6);
    assert_eq!(
        json(p, &["show", &second])["record"]["refs"],
        serde_json::json!(["src/train"])
    );
    ok(p, &["edit", &second, "--base", &version(&second), "--no-refs"]);
    ok(p, &["area", "set", "train", "--no-paths"]);
    assert!(
        json(p, &["area", "show", "train"])["area"]["paths"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert!(ok(p, &["refs", "files", &second]).contains("has no links"));
    git(p, &["checkout", "-q", "--", ".lorebook"]);

    // A rename, a loss and a change, the same in every command.
    git(p, &["mv", "src/train/land.rs", "src/land.rs"]);
    git(p, &["rm", "-q", "docs/my plan.md"]);
    write(p, "src/train/queue.rs", "changed\n");
    commit(p, "work");
    let v = json(p, &["refs", "for", "src/land.rs"]);
    assert_eq!(column(&v, "state"), ["renamed", "renamed", "renamed"]);
    assert_eq!(v["links"][1]["evidence"][0]["from"], "src/train/land.rs");
    assert!(ok(p, &["refs", "files", &second]).contains("LOST docs/my plan.md"));
    let v = json(p, &["stale"]);
    let s = v["stale"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["key"] == second.as_str())
        .unwrap();
    let drifts: Vec<_> = s["links"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l["drift"].as_str().unwrap())
        .collect();
    assert_eq!(drifts, ["renamed", "lost", "changed"]);
    let t = ok(p, &["stale"]);
    assert!(
        t.contains("renamed: src/train/land.rs → src/land.rs") && t.contains("gone: docs/my plan.md"),
        "{t}"
    );
    assert!(t.contains("changed since in area:train: src/train/queue.rs"), "{t}");
    let out = lb(p, &["check", "--json"]);
    assert_eq!(out.status.code(), Some(4));
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(
        (v["findings"].as_array().unwrap().len(), &v["findings"][0]["rule"]),
        (1, &"missing_ref".into())
    );
    assert!(String::from_utf8_lossy(&lb(p, &["check"]).stdout).contains("docs/my plan.md"));
    let v = json(p, &["context", "src/land.rs"]);
    assert_eq!(
        (&v["areas"][0], &v["pieces"][0]["key"]),
        (&"train".into(), &second.as_str().into())
    );
    ok(
        p,
        &["edit", &second, "--base", &version(&second), "--ref", "docs/train.md"],
    );
    ok(p, &["area", "set", "train", "--no-paths"]);
    ok(p, &["check"]);
    assert!(
        ok(p, &["context", "docs/train.md"]).contains("Land by train"),
        "a direct link needs no area"
    );
    fails(p, &["context", "lone.txt"], 6);

    // suggest and apply: chosen links only, all or none.
    let k = add(
        "Queue",
        &["--short", "The queue is src/train/queue.rs, its text docs/train.md."],
    );
    assert!(ok(p, &["refs", "suggest", &k]).contains("Confident"));
    let area = json(p, &["refs", "suggest", "area:train"]);
    let moved = area["suggestions"].as_array().unwrap().iter();
    let moved = moved.clone().find(|s| s["path"] == "src/land.rs").unwrap();
    assert_eq!(moved["confidence"], "doubtful");
    assert_eq!(moved["evidence"][0]["was"], "src/train/land.rs");
    let list = json(p, &["refs", "suggest", &k]);
    assert_eq!(list["suggestions"].as_array().unwrap().len(), 2, "{list}");
    assert!(list["limitations"][0]["reason"].is_string());
    write(p, "list.json", &list.to_string());
    let id = list["suggestions"][0]["id"].as_str().unwrap();
    let export = || std::fs::read_to_string(p.join(format!(".lorebook/decisions/{k}.md"))).unwrap();
    let was = export();
    fails(p, &["refs", "apply", "--file", "list.json"], 2);
    fails(p, &["refs", "apply", "--file", "list.json", "--select", "s-none"], 2);
    fails(p, &["refs", "apply", "--file", "nothing.json"], 2);
    write(p, "broken.json", "[1]");
    fails(p, &["refs", "apply", "--file", "broken.json"], 2);
    let apply = ["refs", "apply", "--file", "list.json", "--select", id];
    let v = json(p, &[&apply[..], &["--dry-run"]].concat());
    assert_eq!(
        (&v["dry_run"], &v["changes"][0]["target"]),
        (&true.into(), &k.as_str().into())
    );
    assert_eq!(export(), was, "a preview writes nothing");
    let mut chosen = list.clone();
    for s in chosen["suggestions"].as_array_mut().unwrap() {
        s["selected"] = true.into();
    }
    let mut by_hand = chosen.clone();
    by_hand["suggestions"][1]["expression"] = "src".into();
    write(p, "by-hand.json", &by_hand.to_string());
    fails(p, &["refs", "apply", "--file", "by-hand.json"], 6);
    let mut stale = chosen.clone();
    stale["suggestions"][1]["proof"] = "e-old".into();
    write(p, "stale.json", &stale.to_string());
    fails(p, &["refs", "apply", "--file", "stale.json"], 5);
    assert_eq!(export(), was, "no part of a refused list goes in");
    write(p, "chosen.json", &chosen.to_string());
    assert!(ok(d.path(), &["-C", "one", "refs", "apply", "--file", "chosen.json"]).contains(&format!("added to {k}")));
    assert!(
        export().contains("refs = [\"docs/train.md\", \"src/train/queue.rs\"]"),
        "{}",
        export()
    );
    let now = export();
    let out = Command::new(env!("CARGO_BIN_EXE_lb"))
        .args(["refs", "apply", "--file", "-"])
        .stdin(std::fs::File::open(p.join("chosen.json")).unwrap())
        .current_dir(p)
        .output()
        .unwrap();
    assert!(out.status.success() && String::from_utf8_lossy(&out.stdout).contains("there already"));
    let v = json(p, &["refs", "apply", "--file", "chosen.json"]);
    assert_eq!(
        (&v["changed"], export()),
        (&false.into(), now),
        "a second time changes nothing"
    );
    assert!(ok(p, &["refs", "suggest", &k]).contains("no links to suggest"));
    ok(
        p,
        &[
            "edit",
            &k,
            "--base",
            &version(&k),
            "--no-refs",
            "--short",
            "Another text.",
        ],
    );
    fails(p, &["refs", "apply", "--file", "chosen.json"], 5);
    ok(p, &["check"]);
}

#[test]
fn a_folder_question_finds_masks_that_start_above() {
    let d = tempfile::tempdir().unwrap();
    let p = &d.path().join("one");
    project(p);
    ok(p, &["area", "set", "train", "--path", "src/**/*.rs"]);
    let add = [
        "add",
        "--title",
        "Notes are short",
        "--text",
        "Every note.",
        "--ref",
        "**/*.md",
    ];
    let notes = json(p, &add)["key"].as_str().unwrap().to_string();
    write(p, "src/train/notes.md", &text("notes"));
    commit(p, "start");

    let v = json(p, &["refs", "for", "src/train"]);
    assert_eq!(column(&v, "target"), ["area:train", &notes]);
    assert_eq!(column(&v, "expression"), ["src/**/*.rs", "**/*.md"]);
    assert_eq!(column(&v, "path"), ["src/train", "src/train"]);
    assert_eq!(column(&v, "state"), ["linked", "linked"]);
    // The masks match nothing in docs but the notes.
    assert_eq!(column(&json(p, &["refs", "for", "docs"]), "target"), [notes.as_str()]);
    let v = json(p, &["context", "src/train"]);
    assert_eq!(
        (&v["areas"][0], &v["pieces"][0]["key"]),
        (&"train".into(), &notes.as_str().into())
    );
    assert_eq!(json(p, &["context", "docs/"])["areas"], Value::Array(vec![]));
}

#[test]
fn ownership_and_documented_examples() {
    let d = tempfile::tempdir().unwrap();
    // The commands of the README, line by line, in a project like the one they speak of.
    let p = &d.path().join("doc");
    project(p);
    commit(p, "start");
    let readme = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../README.md");
    let readme = std::fs::read_to_string(readme).unwrap();
    let part = readme.split("## Links to code").nth(1).unwrap();
    let block = part.split("```sh\n").nth(1).unwrap().split("```").next().unwrap();
    let bin = Path::new(env!("CARGO_BIN_EXE_lb")).parent().unwrap();
    let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap());
    let run = |line: &str| -> String {
        let out = Command::new("sh")
            .args(["-c", line])
            .env("PATH", &path)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .current_dir(p)
            .output()
            .unwrap();
        assert!(out.status.success(), "{line}: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8(out.stdout).unwrap()
    };
    let lines: Vec<&str> = block.lines().collect();
    assert!(
        lines.len() >= 8 && lines.iter().all(|l| l.starts_with("lb ")),
        "{block}"
    );
    let printed: Vec<String> = lines.iter().map(|l| run(l)).collect();
    assert!(printed[2].contains("d-0001  Land one by one"), "{}", printed[2]);
    assert!(
        printed
            .iter()
            .any(|t| t.contains("would add to d-0001: src/train/land.rs"))
    );
    assert_eq!(json(p, &["show", "d-0001"])["record"]["refs"][0], "src/train/land.rs");
    let skill = ok(p, &["agent", "install", "--agent", "claude"]);
    assert!(skill.contains("SKILL.md"));
    let skill = std::fs::read_to_string(p.join(".claude/skills/lorebook/SKILL.md")).unwrap();
    for cmd in ["lb refs for", "lb refs files", "lb refs suggest", "lb refs apply"] {
        assert!(skill.contains(cmd) && readme.contains(cmd), "{cmd}");
    }

    // A memory of another program: read, suggested for, never written.
    let list = json(p, &["refs", "suggest", "area:train"]);
    let mut chosen = json(p, &["refs", "suggest"]);
    write(p, "late.json", &list.to_string());
    let toml = std::fs::read_to_string(p.join("lorebook.toml")).unwrap();
    write(p, "lorebook.toml", &format!("owner = \"cm\"\n{toml}"));
    assert_eq!(
        column(&json(p, &["refs", "files", "d-0001"]), "path")[0],
        "src/train/land.rs"
    );
    ok(p, &["refs", "for", "docs/train.md"]);
    ok(p, &["refs", "suggest"]);
    fails(p, &["refs", "apply", "--file", "links.json", "--select", "s-any"], 7);
    fails(p, &["area", "set", "train", "--no-paths"], 7);
    write(p, "lorebook.toml", &toml);

    // An included memory: its links are read there, and it takes none from here.
    let q = &d.path().join("host");
    project(q);
    let toml = std::fs::read_to_string(q.join("lorebook.toml")).unwrap();
    write(
        q,
        "lorebook.toml",
        &format!("{toml}\n[[include]]\nname = \"doc\"\npath = \"../doc\"\n"),
    );
    let v = json(q, &["refs", "files", "doc:d-0001"]);
    assert_eq!(
        (&v["links"][0]["target"], &v["links"][0]["path"]),
        (&"doc:d-0001".into(), &"src/train/land.rs".into())
    );
    fails(q, &["refs", "files", "other:d-0001"], 3);
    fails(q, &["refs", "suggest", "doc:d-0001"], 6);
    let mut item = json(p, &["show", "d-0001"])["record"].clone();
    item = serde_json::json!({
        "id": "s-1", "target": "doc:d-0001", "title": "x", "base": item["version"], "path": "docs/train.md",
        "expression": "docs/train.md", "confidence": "confident", "evidence": [], "proof": "e-1", "selected": true
    });
    chosen["suggestions"] = serde_json::json!([item]);
    write(q, "list.json", &chosen.to_string());
    let before = json(p, &["show", "d-0001"]);
    fails(q, &["refs", "apply", "--file", "list.json"], 6);
    assert_eq!(json(p, &["show", "d-0001"]), before);
}
