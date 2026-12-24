//! Conflicts through lb, each test in its own git repositories in a temp folder.

use std::path::Path;
use std::process::{Command, Output};

use serde_json::Value;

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

fn json(dir: &Path, args: &[&str]) -> Value {
    serde_json::from_str(&ok(dir, &[args, &["--json"]].concat())).unwrap()
}

/// One command in text and with --json, at the same time.
fn both(dir: &Path, args: &[&str]) -> (Output, Output) {
    std::thread::scope(|scope| {
        let text = scope.spawn(|| lb(dir, args));
        let json = lb(dir, &[args, &["--json"]].concat());
        (text.join().unwrap(), json)
    })
}

/// A refused command: its exit code and message, the same in text and JSON.
fn refused(dir: &Path, args: &[&str]) -> (i32, String) {
    let (text, json) = both(dir, args);
    let code = text.status.code().unwrap();
    assert!(code != 0 && text.stdout.is_empty(), "lb {args:?}");
    let j: Value = serde_json::from_slice(&json.stdout).unwrap();
    assert_eq!(j["exit"], code, "lb {args:?}");
    let message = j["error"].as_str().unwrap().to_string();
    assert!(String::from_utf8_lossy(&text.stderr).contains(&message));
    (code, message)
}

/// `lb check`: its exit code, text and findings.
fn check(dir: &Path) -> (i32, String, Vec<Value>) {
    let (text, j) = both(dir, &["check"]);
    assert_eq!(text.status.code(), j.status.code());
    let v: Value = serde_json::from_slice(&j.stdout).unwrap();
    let found = v["findings"].as_array().unwrap().clone();
    for (name, severity) in [("errors", "error"), ("warnings", "warning")] {
        let n = found.iter().filter(|f| f["severity"] == severity).count();
        assert_eq!(v[name], n, "{v}");
    }
    (j.status.code().unwrap(), String::from_utf8(text.stdout).unwrap(), found)
}

fn rules(found: &[Value], severity: &str) -> Vec<String> {
    let of = found.iter().filter(|f| f["severity"] == severity);
    of.map(|f| f["rule"].as_str().unwrap().to_string()).collect()
}

fn git(dir: &Path, args: &[&str]) -> bool {
    Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"])
        .args(["-c", "commit.gpgsign=false", "-c", "core.hooksPath="])
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap()
        .status
        .success()
}

fn g(dir: &Path, args: &[&str]) {
    assert!(git(dir, args), "git {args:?}");
}

fn commit(dir: &Path, message: &str) {
    g(dir, &["add", "-A"]);
    g(dir, &["commit", "-qm", message]);
}

fn add(dir: &Path, title: &str, text: &str) -> String {
    let r = json(dir, &["add", "--area", "core", "--title", title, "--text", text]);
    r["key"].as_str().unwrap().into()
}

/// A repository with an area, a kind that is never exported, and nothing else.
fn project(dir: &Path) {
    std::fs::create_dir_all(dir).unwrap();
    g(dir, &["init", "-q", "-b", "main"]);
    ok(dir, &["init"]);
    let cfg = dir.join("lorebook.toml");
    let text = std::fs::read_to_string(&cfg).unwrap();
    let local = "\n[kinds.history]\nfolder = \"history\"\nkey = \"h-{slug}\"\nexport = false\n";
    std::fs::write(&cfg, text + local).unwrap();
    let about = ["--title", "Core", "--about", "The core.", "--path", "src/**"];
    ok(dir, &[&["area", "add", "core"][..], &about].concat());
}

/// The same with two decisions on main and the branches a and b.
fn branches() -> tempfile::TempDir {
    let d = tempfile::tempdir().unwrap();
    project(d.path());
    add(d.path(), "Deploy daily", "Every day.");
    add(d.path(), "Deploy weekly", "Once a week.");
    commit(d.path(), "start");
    g(d.path(), &["branch", "a"]);
    g(d.path(), &["branch", "b"]);
    d
}

fn link(dir: &Path, a: &str, b: &str, reason: &str) -> Value {
    json(dir, &["conflict", "add", a, b, "--reason", reason])["conflict"].clone()
}

fn s(v: &Value) -> &str {
    v.as_str().unwrap()
}

fn sides(c: &Value) -> [&str; 2] {
    [s(&c["sides"][0]["key"]), s(&c["sides"][1]["key"])]
}

fn list(dir: &Path) -> Vec<Value> {
    json(dir, &["conflicts", "--all"])["conflicts"]
        .as_array()
        .unwrap()
        .clone()
}

/// Every export file and its text.
fn export(dir: &Path) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for folder in std::fs::read_dir(dir.join(".lorebook")).unwrap() {
        for f in std::fs::read_dir(folder.unwrap().path()).unwrap() {
            let p = f.unwrap().path();
            out.push((p.display().to_string(), std::fs::read_to_string(p).unwrap()));
        }
    }
    out.sort();
    out
}

#[test]
fn conflict_cli_contract() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path();
    project(p);
    add(p, "Deploy daily", "Every day.");
    add(p, "Deploy weekly", "Once a week.");
    assert_eq!(ok(p, &["conflicts"]).trim(), "no open conflicts");
    assert_eq!(ok(p, &["conflicts", "--all"]).trim(), "no conflicts");
    assert_eq!(json(p, &["show", "d-0001"])["conflicts"], serde_json::json!([]));

    // Refused adds leave no trace.
    let before = export(p);
    let bad = [
        (vec!["d-0001", "d-0001", "--reason", "x"], 6, "itself"),
        (vec!["d-0001", "d-0099", "--reason", "x"], 3, "d-0099"),
        (vec!["d-0001", "d-0002", "--reason", "  "], 6, "reason"),
        (vec!["d-0001", "zoo:d-0002", "--reason", "x"], 6, "another repository"),
    ];
    for (args, code, says) in bad {
        let got = refused(p, &[&["conflict", "add"][..], &args].concat());
        assert!(got.0 == code && got.1.contains(says), "{got:?}");
    }
    assert_eq!(lb(p, &["conflict", "add", "d-0001", "d-0002"]).status.code(), Some(2));
    assert_eq!(export(p), before);

    // Added once, in either order.
    let made = json(
        p,
        &["conflict", "add", "d-0002", "d-0001", "--reason", "- daily or weekly"],
    );
    assert_eq!(made["created"], true);
    let c = made["conflict"].clone();
    let (id, version) = (s(&c["id"]), s(&c["version"]));
    assert_eq!(made["written"], serde_json::json!([format!("conflicts/{id}.md")]));
    assert_eq!((sides(&c), &c["state"]), (["d-0001", "d-0002"], &"open".into()));
    let again = json(p, &["conflict", "add", "d-0001", "d-0002", "--reason", "Other."]);
    assert_eq!((&again["created"], &again["conflict"]), (&false.into(), &c));
    let text = ok(p, &["conflict", "add", "d-0001", "d-0002", "--reason", "Other."]);
    assert!(
        text.contains("is there already") && text.contains("- daily or weekly"),
        "{text}"
    );

    // Listed and shown from both sides; not among the records.
    assert_eq!(list(p), vec![c.clone()]);
    for (key, other) in [("d-0001", "d-0002"), ("d-0002", "d-0001")] {
        let v = &json(p, &["show", key])["conflicts"][0];
        assert_eq!((s(&v["id"]), s(&v["version"]), s(&v["other"])), (id, version, other));
        assert_eq!((s(&v["reason"]), s(&v["state"])), ("- daily or weekly", "open"));
        let text = ok(p, &["show", key]);
        for part in [id, version, other, "open", "- daily or weekly"] {
            assert!(text.contains(part), "{part} in {text}");
        }
    }
    assert_eq!(json(p, &["show", "d-0001#1"])["conflicts"][0]["id"], id);
    let text = ok(p, &["show", "d-0001#1"]);
    assert!(
        text.contains("Every day.") && text.contains("with d-0002 Deploy weekly"),
        "{text}"
    );
    let text = ok(p, &["show", id]);
    assert!(
        text.contains("d-0001 Deploy daily (active)") && text.contains(version),
        "{text}"
    );
    assert_eq!(json(p, &["show", id])["conflict"], c);
    assert_eq!(json(p, &["list", "--all"]).as_array().unwrap().len(), 2);
    assert_eq!(json(p, &["list", "--kind", "conflict"])[0]["key"], id);

    // The context has the warning, in text and JSON, inside its budget.
    let ctx = json(p, &["context", "src/x.rs", "--decisions", "1"]);
    assert_eq!(ctx["conflicts"][0]["read"][0], "lb show d-0001");
    assert!(ctx["tokens"].as_u64() <= ctx["budget"].as_u64());
    let text = ok(p, &["context", "src/x.rs"]);
    assert!(
        text.contains("d-0001 contradicts d-0002: - daily or weekly (read `lb show d-0001`"),
        "{text}"
    );
    let tight = json(p, &["context", "src/x.rs", "--budget", "40"]);
    assert_eq!(
        (&tight["pieces"], &tight["conflicts"]),
        (&serde_json::json!([]), &serde_json::json!([]))
    );

    // Resolving: blank, stale and not a conflict are refused.
    let before = export(p);
    let resolve =
        |id: &str, base: &str, why: &str| refused(p, &["conflict", "resolve", id, "--base", base, "--reason", why]);
    assert_eq!(resolve(id, version, " ").0, 6);
    assert_eq!(resolve(id, "v-old", "Fine.").0, 5);
    assert_eq!(resolve("d-0001", version, "Fine.").0, 6);
    assert_eq!(resolve("conflict-none", version, "Fine.").0, 3);
    assert_eq!(refused(p, &["edit", id, "--base", version, "--title", "x"]).0, 6);
    assert_eq!(export(p), before);
    let done = json(
        p,
        &[
            "conflict",
            "resolve",
            id,
            "--base",
            version,
            "--reason",
            "Daily is staging.",
        ],
    );
    assert_eq!(
        (&done["changed"], &done["conflict"]["state"]),
        (&true.into(), &"closed".into())
    );
    assert_eq!(resolve(id, version, "Late.").0, 5);
    assert_eq!(ok(p, &["conflicts"]).trim(), "no open conflicts");
    let text = ok(p, &["conflicts", "--all"]);
    assert!(
        text.contains("compatible: Daily is staging.") && text.contains("- daily or weekly"),
        "{text}"
    );
    let v = &json(p, &["show", "d-0002"])["conflicts"][0];
    assert_eq!((s(&v["state"]), s(&v["closed_by"][0]["why"])), ("closed", "compatible"));
    assert_eq!(v["closed_by"][0]["explanation"], "Daily is staging.");
    assert!(ok(p, &["show", "d-0001"]).contains("closed: compatible: Daily is staging."));

    // Retiring and replacing close.
    add(p, "Logs for a day", "One day.");
    add(p, "Logs for a year", "One year.");
    add(p, "Logs for ever", "All of them.");
    let one = link(p, "d-0003", "d-0004", "A day or a year.");
    let two = link(p, "d-0004", "d-0005", "A year or ever.");
    let base = s(&json(p, &["show", "d-0003"])["record"]["version"]).to_string();
    let before = export(p);
    assert_eq!(refused(p, &["retire", "d-0003", "--base", "v-old"]).0, 5);
    assert_eq!(refused(p, &["retire", "d-0099", "--base", &base]).0, 3);
    assert_eq!(refused(p, &["retire", "zoo:d-0003", "--base", &base]).0, 6);
    assert_eq!(
        refused(p, &["retire", s(&one["id"]), "--base", s(&one["version"])]).0,
        6
    );
    assert_eq!(export(p), before);
    let gone = json(p, &["retire", "d-0003", "--base", &base]);
    assert_eq!(
        (&gone["state"], &gone["version"]),
        (&"replaced".into(), &Value::from(base.as_str()))
    );
    assert_eq!(gone["closed_conflicts"], serde_json::json!([one["id"]]));
    assert_eq!(refused(p, &["retire", "d-0003", "--base", &base]).0, 6);
    let text = ok(p, &["show", "d-0003"]);
    assert!(
        text.contains("RETIRED") && text.contains("closed: d-0003 is retired"),
        "{text}"
    );
    ok(
        p,
        &[
            "add",
            "--title",
            "Logs for a week",
            "--text",
            "Seven days.",
            "--replaces",
            "d-0004",
        ],
    );
    let v = json(p, &["show", s(&two["id"])])["conflict"].clone();
    assert_eq!(
        (&v["closed_by"][0]["by"], sides(&v)),
        (&"d-0006".into(), ["d-0004", "d-0005"])
    );
    let base = s(&json(p, &["show", "d-0005"])["record"]["version"]).to_string();
    assert!(ok(p, &["retire", "d-0005", "--base", &base]).contains("d-0005 retired"));
    assert_eq!(check(p).0, 0);

    // A memory another program owns refuses all three writes.
    let cfg = p.join("lorebook.toml");
    std::fs::write(
        &cfg,
        format!("owner = \"cm\"\n{}", std::fs::read_to_string(&cfg).unwrap()),
    )
    .unwrap();
    for args in [
        vec!["conflict", "add", "d-0001", "d-0006", "--reason", "x"],
        vec!["conflict", "resolve", id, "--base", version, "--reason", "x"],
        vec!["retire", "d-0001", "--base", "v"],
    ] {
        assert_eq!(refused(p, &args).0, 7);
    }
    assert_eq!(list(p).len(), 3);
}

#[test]
fn conflict_check_severity_contract() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path();
    project(p);
    add(p, "Deploy daily", "Every day.");
    add(p, "Deploy weekly", "Once a week.");
    assert_eq!(check(p), (0, "memory ok\n".into(), vec![]));
    let c = link(p, "d-0001", "d-0002", "Daily or weekly.");

    // One warning with both sides and the reason; exit 0.
    let (code, text, found) = check(p);
    assert_eq!((code, found.len()), (0, 1));
    let f = &found[0];
    assert_eq!(
        (s(&f["severity"]), s(&f["rule"]), &f["key"]),
        ("warning", "open_conflict", &c["id"])
    );
    for part in ["d-0001", "d-0002", "Daily or weekly."] {
        assert!(s(&f["message"]).contains(part) && text.contains(part), "{text}");
    }
    assert!(
        text.starts_with("warning: ") && text.ends_with("memory ok, 1 warning\n"),
        "{text}"
    );

    // A conflict that is only in the store is a warning too, and never in the export.
    ok(
        p,
        &[
            "add",
            "--kind",
            "history",
            "--title",
            "Board day",
            "--text",
            "It happened.",
        ],
    );
    let local = json(
        p,
        &[
            "conflict",
            "add",
            "h-board-day",
            "d-0001",
            "--reason",
            "Seen here only.",
        ],
    );
    assert_eq!(local["written"], serde_json::json!([]));
    assert!(
        export(p)
            .iter()
            .all(|(_, t)| !t.contains("Seen here only") && !t.contains("h-board-day"))
    );
    let (code, _, found) = check(p);
    assert_eq!((code, rules(&found, "warning").len()), (0, 2));

    // An error with the warnings exits 4; so does an error alone.
    let file = p.join(".lorebook/decisions/d-0001.md");
    let sealed = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, sealed.replace("Every day.", "Each day.")).unwrap();
    let (code, text, found) = check(p);
    assert_eq!((code, rules(&found, "error")), (4, vec!["edited_outside".to_string()]));
    assert_eq!(rules(&found, "warning").len(), 2);
    assert!(text.ends_with("1 problems, 2 warnings\n"), "{text}");
    std::fs::write(&file, &sealed).unwrap();

    // Closed conflicts are silent, whatever closed them.
    let (id, version) = (s(&c["id"]), s(&c["version"]));
    ok(
        p,
        &["conflict", "resolve", id, "--base", version, "--reason", "Two stages."],
    );
    let link_file = p.join(format!(".lorebook/conflicts/{id}.md"));
    let link_text = std::fs::read_to_string(&link_file).unwrap();
    assert_eq!(check(p).2.len(), 1);
    let base = s(&json(p, &["show", "h-board-day"])["record"]["version"]).to_string();
    ok(p, &["retire", "h-board-day", "--base", &base]);
    assert_eq!(check(p), (0, "memory ok\n".into(), vec![]));
    std::fs::write(&file, sealed.replace("Every day.", "Each day.")).unwrap();
    assert_eq!(check(p).0, 4);
    std::fs::write(&file, &sealed).unwrap();

    // A link edited by hand is an error: its words, and its side.
    for (from, to, rule) in [
        ("Two stages.", "Whatever.", "edited_outside"),
        ("[\"d-0001\", \"d-0002\"]", "[\"d-0001\", \"d-0042\"]", "missing_link"),
        ("[\"d-0001\", \"d-0002\"]", "[\"d-0001\"]", "bad_conflict"),
    ] {
        std::fs::write(&link_file, link_text.replace(from, to)).unwrap();
        let (code, _, found) = check(p);
        assert!(
            code == 4 && rules(&found, "error").contains(&rule.to_string()),
            "{found:?}"
        );
    }
}

#[test]
fn conflict_include_contract() {
    let d = tempfile::tempdir().unwrap();
    let (zoo, home) = (d.path().join("zoo"), d.path().join("home"));
    project(&zoo);
    project(&home);
    add(&zoo, "Walrus tusks", "The walrus keeps its tusks.");
    add(&zoo, "Short teeth", "No long teeth.");
    let c = link(&zoo, "d-0001", "d-0002", "Tusks are long teeth.");
    add(&home, "Plain walls", "No pictures.");
    let cfg = home.join("lorebook.toml");
    let text = std::fs::read_to_string(&cfg).unwrap();
    std::fs::write(&cfg, text + "\n[[include]]\nname = \"zoo\"\npath = \"../zoo\"\n").unwrap();

    // Keys and commands carry the prefix, and the commands work as printed.
    let ctx = json(&home, &["context", "--query", "walrus"]);
    let n = &ctx["conflicts"][0];
    assert_eq!(n["sides"], serde_json::json!(["zoo:d-0001", "zoo:d-0002"]));
    assert_eq!(n["id"], format!("zoo:{}", s(&c["id"])));
    let pieces: Vec<&str> = ctx["pieces"].as_array().unwrap().iter().map(|p| s(&p["key"])).collect();
    assert_eq!(pieces, ["zoo:d-0001", "zoo:d-0002"]);
    for (read, title) in [(&n["read"][0], "Walrus tusks"), (&n["read"][1], "Short teeth")] {
        let args: Vec<&str> = s(read).split(' ').skip(1).collect();
        assert!(ok(&home, &args).contains(title));
    }
    let v = json(&home, &["show", "zoo:d-0002"])["conflicts"][0].clone();
    assert_eq!(
        (s(&v["other"]), &v["id"], &v["reason"]),
        ("zoo:d-0001", &n["id"], &c["reason"])
    );
    assert_eq!(json(&home, &["show", s(&n["id"])])["conflict"]["state"], "open");

    // They are the other memory's: not listed or checked here, and never written from here.
    assert!(list(&home).is_empty());
    assert_eq!(check(&home), (0, "memory ok\n".into(), vec![]));
    let (before, here) = (export(&zoo), export(&home));
    let base = s(&json(&zoo, &["show", "d-0001"])["record"]["version"]).to_string();
    for args in [
        vec!["conflict", "add", "d-0001", "zoo:d-0001", "--reason", "x"],
        vec!["conflict", "add", "zoo:d-0001", "zoo:d-0002", "--reason", "x"],
        vec![
            "conflict",
            "resolve",
            s(&n["id"]),
            "--base",
            s(&c["version"]),
            "--reason",
            "x",
        ],
        vec!["retire", "zoo:d-0001", "--base", &base],
    ] {
        assert_eq!(refused(&home, &args).0, 6);
    }
    assert_eq!((export(&zoo), export(&home)), (before, here));
    assert_eq!(list(&zoo), vec![c]);
}

/// Merges a branch that must stop on one conflict file; returns that file.
fn stops(p: &Path, branch: &str, says: [&str; 2]) -> String {
    assert!(!git(p, &["merge", "-q", branch]), "the merge of {branch} must stop");
    let (code, message) = refused(p, &["conflicts"]);
    assert!(
        code == 6 && message.contains("git checkout --ours or --theirs"),
        "{message}"
    );
    assert_eq!(check(p).0, 4);
    let st = json(p, &["status"]);
    let files = st["status"]["conflicted"].as_array().unwrap();
    assert_eq!(files.len(), 1);
    let file = format!(".lorebook/{}", s(&files[0]));
    let text = std::fs::read_to_string(p.join(&file)).unwrap();
    assert!(says.iter().all(|x| text.contains(x)), "both are there to read: {text}");
    assert!(ok(p, &["status"]).contains("both sides wrote one conflict"));
    file
}

/// Runs parts of a test that share nothing at the same time.
fn together(parts: &[fn()]) {
    std::thread::scope(|scope| {
        for part in parts {
            scope.spawn(part);
        }
    });
}

#[test]
fn conflict_merge_contract() {
    together(&[
        independent_links_merge_and_two_explanations_stop,
        one_pair_with_two_reasons_stops,
        two_links_of_one_pair_fail_the_check,
        two_closures_merge,
    ]);
}

fn independent_links_merge_and_two_explanations_stop() {
    // Independent links merge by themselves.
    let d = branches();
    let p = d.path();
    let logic = ["--kind", "logic", "--title", "Clock", "--text", "It ticks."];
    g(p, &["checkout", "-q", "a"]);
    let a = link(p, "d-0001", "d-0002", "Daily or weekly.");
    commit(p, "a");
    g(p, &["checkout", "-q", "b"]);
    ok(p, &[&["add"][..], &logic].concat());
    let b = link(p, "d-0002", "logic-clock", "Weeks do not tick.");
    commit(p, "b");
    g(p, &["checkout", "-q", "main"]);
    g(p, &["merge", "-q", "a"]);
    g(p, &["merge", "-q", "--no-edit", "b"]);
    assert_eq!(list(p), vec![a.clone(), b]);
    assert_eq!((check(p).0, check(p).2.len()), (0, 2));

    // Two explanations of one link: no winner until somebody picks a side.
    for br in ["c", "e"] {
        g(p, &["branch", br]);
    }
    let (id, version) = (s(&a["id"]), s(&a["version"]));
    for (br, why) in [("c", "Daily is staging."), ("e", "Weekly is holidays.")] {
        g(p, &["checkout", "-q", br]);
        ok(p, &["conflict", "resolve", id, "--base", version, "--reason", why]);
        commit(p, br);
    }
    let file = stops(p, "c", ["Daily is staging.", "Weekly is holidays."]);
    g(p, &["checkout", "--ours", "--", &file]);
    commit(p, "keep ours");
    let now = json(p, &["show", id])["conflict"].clone();
    assert_eq!(now["closed_by"][0]["explanation"], "Weekly is holidays.");
    let both = "Weekly is holidays, daily is staging.";
    ok(
        p,
        &[
            "conflict",
            "resolve",
            id,
            "--base",
            s(&now["version"]),
            "--reason",
            both,
        ],
    );
    let now = json(p, &["show", id])["conflict"].clone();
    assert_eq!(
        (s(&now["closed_by"][0]["explanation"]), &now["reason"]),
        (both, &a["reason"])
    );
    assert!(!rules(&check(p).2, "error").contains(&"edited_outside".to_string()) && check(p).0 == 0);
}

/// One pair linked twice with other reasons: no winner either.
fn one_pair_with_two_reasons_stops() {
    let d = branches();
    let p = d.path();
    let mut made = Vec::new();
    for (br, why) in [("a", "Reason of a."), ("b", "Reason of b.")] {
        g(p, &["checkout", "-q", br]);
        made.push(link(p, "d-0001", "d-0002", why));
        commit(p, br);
    }
    assert_eq!(made[0]["id"], made[1]["id"]);
    let file = stops(p, "a", ["Reason of a.", "Reason of b."]);
    g(p, &["checkout", "--theirs", "--", &file]);
    commit(p, "keep theirs");
    assert_eq!(list(p), vec![made[0].clone()]);
    assert_eq!(check(p).0, 0);
}

/// A side was edited on one branch, so git sees two files: lb check is the one to stop.
fn two_links_of_one_pair_fail_the_check() {
    let d = branches();
    let p = d.path();
    g(p, &["checkout", "-q", "a"]);
    let one = link(p, "d-0001", "d-0002", "Reason of a.");
    commit(p, "a");
    g(p, &["checkout", "-q", "b"]);
    let base = s(&json(p, &["show", "d-0001"])["record"]["version"]).to_string();
    ok(p, &["edit", "d-0001", "--base", &base, "--text", "Every day at noon."]);
    let two = link(p, "d-0002", "d-0001", "Reason of b.");
    commit(p, "b");
    g(p, &["merge", "-q", "--no-edit", "a"]);
    let (code, text, found) = check(p);
    assert_eq!(
        (code, rules(&found, "error")),
        (4, vec!["ambiguous_conflict".to_string()])
    );
    assert_eq!(rules(&found, "warning").len(), 2);
    assert!(text.contains("Reason of a.") && text.contains("Reason of b."), "{text}");
    let text = ok(p, &["context", "src/x.rs"]);
    assert!(text.contains("Reason of a.") && text.contains("Reason of b."), "{text}");
    ok(
        p,
        &[
            "conflict",
            "resolve",
            s(&two["id"]),
            "--base",
            s(&two["version"]),
            "--reason",
            "The same as a.",
        ],
    );
    let (code, _, found) = check(p);
    assert_eq!((code, found.len(), &found[0]["key"]), (0, 1, &one["id"]));
}

/// Closed on both branches in two ways: both causes stay. An undone retirement opens a link.
fn two_closures_merge() {
    let d = branches();
    let p = d.path();
    let c = link(p, "d-0001", "d-0002", "Daily or weekly.");
    commit(p, "link");
    for br in ["c", "e"] {
        g(p, &["branch", br]);
    }
    g(p, &["checkout", "-q", "c"]);
    ok(
        p,
        &[
            "conflict",
            "resolve",
            s(&c["id"]),
            "--base",
            s(&c["version"]),
            "--reason",
            "Fine.",
        ],
    );
    commit(p, "c");
    g(p, &["checkout", "-q", "e"]);
    let base = s(&json(p, &["show", "d-0001"])["record"]["version"]).to_string();
    ok(p, &["retire", "d-0001", "--base", &base]);
    commit(p, "e");
    g(p, &["revert", "--no-edit", "HEAD"]);
    assert_eq!(
        json(p, &["conflicts"])["conflicts"],
        serde_json::json!([c]),
        "open again"
    );
    g(p, &["reset", "-q", "--hard", "HEAD~1"]);
    g(p, &["merge", "-q", "--no-edit", "c"]);
    let now = &list(p)[0];
    let why: Vec<&str> = now["closed_by"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| s(&x["why"]))
        .collect();
    assert_eq!((why, &now["reason"]), (vec!["compatible", "retired"], &c["reason"]));
    assert_eq!(check(p).0, 0);
}

#[test]
fn conflict_renumber_contract() {
    together(&[
        || links_follow_their_records(false),
        || links_follow_their_records(true),
    ]);
}

/// Renumbering before the pull, or after a pull that left conflict markers.
fn links_follow_their_records(pulled: bool) {
    let d = branches();
    let p = d.path();
    // Main takes the numbers 3 and 4, and links its 3.
    g(p, &["checkout", "-q", "a"]);
    add(p, "Main three", "Of main.");
    add(p, "Main four", "Of main too.");
    let main_link = link(p, "d-0001", "d-0003", "Main says so.");
    commit(p, "a");
    // The branch has its own 3 and 4, and links them in every way.
    g(p, &["checkout", "-q", "b"]);
    add(p, "Branch three", "Of the branch.");
    add(p, "Branch four", "Of the branch too.");
    ok(
        p,
        &[
            "add",
            "--kind",
            "history",
            "--title",
            "Board day",
            "--text",
            "It happened.",
        ],
    );
    let open = link(p, "d-0003", "d-0001", "Branch says so.");
    let own = link(p, "d-0004", "d-0003", "See d-0003 and decision 4, not d-0001.");
    let why = "Both hold: decision 3 is for tests.";
    ok(
        p,
        &[
            "conflict",
            "resolve",
            s(&own["id"]),
            "--base",
            s(&own["version"]),
            "--reason",
            why,
        ],
    );
    let local = link(p, "h-board-day", "d-0004", "Seen here only.");
    commit(p, "b");
    g(p, &["checkout", "-q", "main"]);
    g(p, &["merge", "-q", "a"]);
    g(p, &["checkout", "-q", "b"]);
    ok(p, &["sync"]);
    if pulled {
        assert!(!git(p, &["merge", "-q", "main"]));
    }
    assert_eq!(
        json(p, &["renumber", "--dry-run"])["moves"].as_array().unwrap().len(),
        2
    );
    let moves = json(p, &["renumber"])["moves"].clone();
    assert_eq!((&moves[0]["to"], &moves[1]["to"]), (&"d-0005".into(), &"d-0006".into()));
    for (key, title) in [
        ("d-0003", "Main three"),
        ("d-0005", "Branch three"),
        ("d-0006", "Branch four"),
    ] {
        assert_eq!(json(p, &["show", key])["record"]["title"], title);
    }

    // Before and after the pull: every link has its id, its words and its own records.
    for landed in [pulled, true] {
        if landed && !pulled {
            commit(p, "renumbered");
            g(p, &["merge", "-q", "--no-edit", "main"]);
        } else if landed {
            g(p, &["add", "-A"]);
        }
        let all = list(p);
        let find = |c: &Value| all.iter().find(|x| x["id"] == c["id"]).unwrap();
        assert_eq!(all.len(), if landed { 4 } else { 3 });
        let x = find(&open);
        assert_eq!(
            (sides(x), &x["reason"], s(&x["state"])),
            (["d-0001", "d-0005"], &open["reason"], "open")
        );
        assert_eq!(x["sides"][1]["title"], "Branch three");
        let x = find(&own);
        assert_eq!((sides(x), s(&x["state"])), (["d-0005", "d-0006"], "closed"));
        // Numbers in the words follow their records, as in every record; the rest stays.
        assert_eq!(x["reason"], "See d-0005 and decision 6, not d-0001.");
        assert_eq!(x["closed_by"][0]["explanation"], "Both hold: decision 5 is for tests.");
        let x = find(&local);
        assert_eq!((sides(x), &x["reason"]), (["d-0006", "h-board-day"], &local["reason"]));
        if landed {
            assert_eq!(*find(&main_link), main_link, "main's link stays on main's record");
        }
        assert!(export(p).iter().all(|(_, t)| !t.contains("Seen here only")));
        let (code, text, _) = check(p);
        assert_eq!(code, 0, "{text}");
    }
    if pulled {
        commit(p, "landed");
    }
    assert_eq!(json(p, &["renumber"])["moves"], serde_json::json!([]));
    // The freed pair can be linked, next to the link that had these numbers before.
    let fresh = link(p, "d-0003", "d-0004", "Main against main.");
    assert_ne!(fresh["id"], own["id"]);
}

#[test]
fn conflict_documentation_contract() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let read = |p: &str| {
        let text = std::fs::read_to_string(root.join(p)).unwrap();
        text.split_whitespace().collect::<Vec<_>>().join(" ")
    };
    let has = |p: &str, parts: &[&str]| {
        let text = read(p);
        for part in parts {
            assert!(text.contains(part), "{p} does not say: {part}");
        }
    };
    has(
        "README.md",
        &[
            "lb conflict add ",
            "lb conflicts",
            "--all",
            "lb conflict resolve ",
            "lb retire ",
            "\"severity\": \"error\"",
            "\"severity\": \"warning\"",
            "exit 0",
            "exits 4",
            "opens again",
            "count toward `--budget`",
            "Did not fit",
            "git checkout --ours",
            "git checkout --theirs",
            "ambiguous_conflict",
            "export = false",
        ],
    );
    has(
        "CHANGELOG.md",
        &[
            "lb conflict add",
            "lb conflicts [--all]",
            "lb conflict resolve",
            "lb retire",
            "severity",
            "ambiguous_conflict",
        ],
    );
    has(
        "crates/lorebook/src/agent/skill.md",
        &[
            "lb conflict add",
            "lb conflicts [--all]",
            "lb conflict resolve",
            "lb retire",
            "severity",
            "git checkout --ours",
            "opens again",
        ],
    );
    has(
        "crates/lorebook-core/README.md",
        &[
            "Store::add_conflict",
            "Store::conflicts",
            "Store::resolve_conflict",
            "Store::retire",
            "Store::bring_back",
            "Store::follow_moves",
            "Severity::Warning",
            "inside the budget",
            "ambiguous_conflict",
        ],
    );
    // The new sections are English for everybody: plain ASCII words, nobody's folders.
    let readme = std::fs::read_to_string(root.join("README.md")).unwrap();
    let section = readme.split("## Records that contradict each other").nth(1).unwrap();
    let section = section.split("\n## ").next().unwrap();
    assert!(section.is_ascii() && !section.contains("/home/") && !section.contains("/Users/"));

    // The commands of that section run as they are written, on synthetic records.
    let d = tempfile::tempdir().unwrap();
    let p = d.path();
    project(p);
    for i in 1..=7 {
        add(p, &format!("Record {i}"), "Text.");
    }
    let block = section.split("```sh\n").nth(1).unwrap().split("```").next().unwrap();
    let mut ran = 0;
    for line in block.lines().filter(|l| !l.trim().is_empty()) {
        let command = line.split(" #").next().unwrap();
        // Words, with "quoted ones" whole.
        let mut args: Vec<String> = Vec::new();
        for (i, part) in command.split('"').enumerate() {
            match i % 2 {
                0 => args.extend(part.split_whitespace().map(String::from)),
                _ => args.push(part.into()),
            }
        }
        assert_eq!(args.remove(0), "lb");
        let open = json(p, &["conflicts"])["conflicts"][0].clone();
        let base = match args[0].as_str() {
            "retire" => json(p, &["show", &args[1]])["record"]["version"].clone(),
            _ => open["version"].clone(),
        };
        for a in &mut args {
            match a.as_str() {
                "conflict-1a2b3c4d5e6f" => *a = s(&open["id"]).into(),
                "<version>" => *a = s(&base).into(),
                _ => {}
            }
        }
        ok(p, &args.iter().map(String::as_str).collect::<Vec<_>>());
        ran += 1;
    }
    assert_eq!((ran, list(p)[0]["closed_by"].as_array().unwrap().len()), (4, 2));
}
