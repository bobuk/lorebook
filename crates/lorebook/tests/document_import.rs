//! lb import on whole projects, each test in its own git folder. Every document is made up.

use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use serde_json::{Value, json};

fn lb(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_lb"))
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap()
}

fn ok(dir: &Path, args: &[&str]) -> String {
    let out = lb(dir, args);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "lb {args:?}: {err}");
    String::from_utf8(out.stdout).unwrap()
}

fn as_json(dir: &Path, args: &[&str]) -> Value {
    serde_json::from_str(&ok(dir, &[args, &["--json"]].concat())).unwrap()
}

/// The code, the message for a person and the JSON of a refused command.
fn refused(dir: &Path, args: &[&str]) -> (i32, String, Value) {
    let text = lb(dir, args);
    let with = lb(dir, &[args, &["--json"]].concat());
    assert_eq!(text.status.code(), with.status.code());
    assert!(!text.status.success() && text.stdout.is_empty(), "{args:?}");
    let message = String::from_utf8(text.stderr).unwrap();
    let v: Value = serde_json::from_slice(&with.stdout).unwrap();
    assert_eq!(message.trim_end(), format!("lb: {}", v["error"].as_str().unwrap()));
    assert_eq!(v["exit"], json!(text.status.code()));
    (text.status.code().unwrap(), message, v)
}

fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git").args(args).current_dir(dir).output().unwrap();
    assert!(out.status.success(), "git {args:?}");
}

fn write(dir: &Path, path: &str, text: &str) {
    let p = dir.join(path);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
}

fn read(dir: &Path, path: &str) -> String {
    std::fs::read_to_string(dir.join(path)).unwrap()
}

/// A git folder with files and an empty memory; no store is made yet.
fn project(files: &[(&str, &str)]) -> tempfile::TempDir {
    let d = tempfile::tempdir().unwrap();
    git(d.path(), &["init", "-q"]);
    ok(d.path(), &["init"]);
    for (p, t) in files {
        write(d.path(), p, t);
    }
    assert!(!store(d.path()).exists());
    d
}

fn store(dir: &Path) -> PathBuf {
    dir.join(".git/lorebook/store.db")
}

/// The bytes of everything a person has in the folder, and of the store.
fn state(dir: &Path) -> BTreeMap<PathBuf, Option<Vec<u8>>> {
    fn walk(dir: &Path, out: &mut BTreeMap<PathBuf, Option<Vec<u8>>>) {
        for e in std::fs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            if p.ends_with(".git") {
                if p.join("lorebook").exists() {
                    walk(&p.join("lorebook"), out);
                }
                continue;
            }
            out.insert(p.clone(), std::fs::read(&p).ok());
            if p.is_dir() {
                walk(&p, out);
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(dir, &mut out);
    out
}

/// Writes a list outside the project and gives its path.
fn list(keep: &tempfile::TempDir, v: &Value) -> String {
    let p = keep.path().join("list.json");
    std::fs::write(&p, v.to_string()).unwrap();
    p.to_str().unwrap().to_string()
}

fn proposals(v: &Value) -> &Vec<Value> {
    v["proposals"].as_array().unwrap()
}

fn find<'a>(v: &'a Value, words: &str) -> &'a Value {
    let mut all = proposals(v).iter();
    let found = all.find(|p| p["content"].as_str().unwrap().contains(words));
    found.unwrap_or_else(|| panic!("{words} in {v:#}"))
}

fn rules(v: &Value) -> Vec<(String, String)> {
    let all = v["unresolved"].as_array().unwrap().iter();
    let text = |u: &Value, k: &str| u[k].as_str().unwrap().to_string();
    all.map(|u| (text(&u["source"], "path"), text(u, "rule"))).collect()
}

const GUIDE: &str = "\
# Harbor

Harbor plans the berths of a small port.

## Layout

- `src/tide/`: the tide tables
- `src/crane/`: the crane plan

## Rules

- We keep the plan in one file because two files went out of step.
- When a berth is closed, move its ships before you change the plan.
- Use metric units.

<!-- lorebook:begin -->
## Project memory (lorebook)

- Never open the export, because it is only transport.
<!-- lorebook:end -->
";

const ADR: &str = "\
# ADR-0004: Plan by the hour

* Status: Accepted
* Date: 2026-02-03

## Context and Problem Statement

Days were too coarse.

## Considered Options

* minutes

## Decision Outcome

The plan has one slot for every hour.
";

fn harbor() -> tempfile::TempDir {
    project(&[
        ("AGENTS.md", GUIDE),
        ("CLAUDE.md", "@AGENTS.md\n\n- Before you commit, run `make lint`.\n"),
        ("src/tide/CLAUDE.md", "- If a table is missing, download it again.\n"),
        ("src/crane/plan.rs", ""),
        ("docs/ADR/0004.md", ADR),
    ])
}

#[test]
fn a_preview_shows_everything_and_writes_nothing() {
    let d = harbor();
    let p = d.path();
    let before = state(p);
    let text = ok(p, &["import"]);
    let v = as_json(p, &["import"]);
    ok(p, &["import", "--prompt"]);
    as_json(p, &["import", "--prompt", "--area", "tide"]);
    assert_eq!(state(p), before, "no store, no export, no change of a document");

    let kinds: Vec<(&str, &str, &str)> = proposals(&v)
        .iter()
        .map(|x| {
            let s = |k: &str| x[k].as_str().unwrap_or("-");
            (s("kind"), s("area"), x["source"]["path"].as_str().unwrap())
        })
        .collect();
    let want = [
        ("area", "project", "AGENTS.md"),
        ("area", "tide", "AGENTS.md"),
        ("area", "crane", "AGENTS.md"),
        ("decision", "project", "AGENTS.md"),
        ("lesson", "project", "AGENTS.md"),
        ("lesson", "project", "CLAUDE.md"),
        ("decision", "project", "docs/ADR/0004.md"),
        ("lesson", "tide", "src/tide/CLAUDE.md"),
    ];
    assert_eq!(kinds, want);
    assert_eq!(rules(&v), [("AGENTS.md".to_string(), "no_reason".to_string())]);
    assert!(
        !v.to_string().contains("only transport"),
        "the installed block is not read"
    );
    let adr = find(&v, "one slot");
    assert_eq!(adr["title"], "Plan by the hour");
    let notes = adr["notes"].to_string();
    assert!(notes.contains("no consequences section") && notes.contains("Considered Options"));

    // Text and JSON have the same facts.
    for x in proposals(&v).iter().chain(v["unresolved"].as_array().unwrap()) {
        let mut facts = vec![x["id"].as_str().unwrap()];
        facts.extend(
            ["title", "kind", "status", "rule", "reason"]
                .iter()
                .filter_map(|k| x[*k].as_str()),
        );
        facts.extend(
            ["content", "text"]
                .iter()
                .filter_map(|k| x[*k].as_str())
                .flat_map(str::lines),
        );
        facts.extend(
            ["notes", "needs"]
                .iter()
                .filter_map(|k| x[*k].as_array())
                .flatten()
                .filter_map(Value::as_str),
        );
        let s = &x["source"];
        let place = format!("{}#{}", s["path"].as_str().unwrap(), s["fragment"].as_str().unwrap());
        facts.push(&place);
        for f in facts {
            assert!(text.contains(f), "{f}\n{text}");
        }
    }
    assert!(text.starts_with("8 new · 0 changed · 0 disputed · 0 unchanged · 1 unresolved · 0 gone\n"));
    assert_eq!(v["counts"]["new"], 8);
}

#[test]
fn a_chosen_list_is_shown_then_written() {
    let d = harbor();
    let p = d.path();
    let keep = tempfile::tempdir().unwrap();
    let sources = ["AGENTS.md", "CLAUDE.md", "src/tide/CLAUDE.md", "docs/ADR/0004.md"].map(|f| (f, read(p, f)));
    let mut v = as_json(p, &["import"]);
    // Take out one, edit one.
    let all = v["proposals"].as_array_mut().unwrap();
    all.retain(|x| x["area"] != "crane" && !x["content"].as_str().unwrap().contains("make lint"));
    let plan = all.iter_mut().find(|x| x["kind"] == "decision").unwrap();
    plan["title"] = json!("One file for the plan");
    let file = list(&keep, &v);

    let before = state(p);
    let dry = ok(p, &["import", "--apply", &file]);
    let dry_json = as_json(p, &["import", "--apply", &file]);
    assert_eq!(state(p), before, "a dry run writes nothing");
    assert!(dry.contains("nothing is written yet: 6 to write, add --yes"), "{dry}");
    assert!(
        dry.contains("would create decision d-0001 · One file for the plan"),
        "{dry}"
    );
    assert!(dry.contains("kinds would be added to lorebook.toml: lesson"));
    assert_eq!(
        (&dry_json["dry_run"], &dry_json["changed"]),
        (&json!(true), &json!(false))
    );
    assert_eq!(dry_json["written"], json!([]));

    let done = as_json(p, &["import", "--apply", &file, "--yes"]);
    assert_eq!(
        done["actions"], dry_json["actions"],
        "what was shown is what is written"
    );
    assert_eq!((&done["dry_run"], &done["changed"]), (&json!(false), &json!(true)));
    assert_eq!(done["written"].as_array().unwrap().len(), 6);
    assert_eq!(done["kinds_added"], json!(["lesson"]));
    assert!(ok(p, &["check"]).starts_with("memory ok"));
    for (f, text) in &sources {
        assert_eq!(&read(p, f), text, "{f} is as it was");
    }
    let shown = ok(p, &["show", "d-0001"]);
    assert!(shown.contains("One file for the plan") && shown.contains("imported from AGENTS.md#rules/"));
    assert!(ok(p, &["area", "show", "tide"]).contains("Source: AGENTS.md#layout/"));
    assert!(ok(p, &["context", "src/tide/table.rs"]).contains("tide") || ok(p, &["list"]).contains("lesson-"));
    let listed = ok(p, &["list", "--all"]);
    assert!(!listed.contains("make lint"));
    let everything: String = state(p)
        .iter()
        .filter(|(k, _)| k.to_string_lossy().contains(".lorebook"))
        .filter_map(|(_, b)| b.as_ref().map(|b| String::from_utf8_lossy(b).into_owned()))
        .collect();
    assert!(
        !everything.contains("crane") && !everything.contains("make lint"),
        "omitted"
    );

    let next = as_json(p, &["import"]);
    assert_eq!(
        (&next["counts"]["unchanged"], &next["counts"]["new"]),
        (&json!(6), &json!(2))
    );
    let before = state(p);
    let again = ok(p, &["import", "--apply", &file, "--yes"]);
    assert!(again.contains("nothing to write: the memory has all of it"), "{again}");
    assert_eq!(state(p), before);
}

#[test]
fn a_change_shows_both_texts_and_updates_the_record() {
    let d = harbor();
    let p = d.path();
    let keep = tempfile::tempdir().unwrap();
    let file = list(&keep, &as_json(p, &["import"]));
    ok(p, &["import", "--apply", &file, "--yes"]);
    git(p, &["add", "-A"]);
    write(p, "AGENTS.md", &GUIDE.replace("two files went", "two copies went"));
    let text = ok(p, &["import"]);
    assert!(text.contains("  - We keep the plan in one file because two files went out of step."));
    assert!(text.contains("  + We keep the plan in one file because two copies went out of step."));
    let (code, _, v) = refused(p, &["import", "--apply", &file, "--yes"]);
    assert_eq!((code, &v["problems"][0]["rule"]), (5, &json!("source_changed")));
    let now = as_json(p, &["import"]);
    assert_eq!(now["counts"]["changed"], 1);
    let file = list(&keep, &json!({ "proposals": [find(&now, "two copies")] }));
    let done = as_json(p, &["import", "--apply", &file, "--yes"]);
    assert_eq!(done["written"], json!(["decisions/d-0001.md"]));
    let r = as_json(p, &["show", "d-0001"]);
    assert_eq!(r["record"]["seq"], 2);
    assert_eq!(r["record"]["refs"], json!(["AGENTS.md"]));

    // Somebody edits the record after the next preview.
    write(p, "AGENTS.md", &GUIDE.replace("two files went", "three copies went"));
    let file = list(
        &keep,
        &json!({ "proposals": [find(&as_json(p, &["import"]), "three copies")] }),
    );
    let version = r["record"]["version"].as_str().unwrap();
    ok(p, &["edit", "d-0001", "--base", version, "--title", "One plan"]);
    let before = state(p);
    let (code, message, _) = refused(p, &["import", "--apply", &file, "--yes"]);
    assert!(
        code == 6 && message.contains("d-0001 was edited after its import"),
        "{message}"
    );
    assert_eq!(state(p), before);
    let mut one = find(&as_json(p, &["import"]), "three copies").clone();
    assert_eq!(
        (&one["status"], &one["options"]),
        (&json!("disputed"), &json!(["update", "keep"]))
    );
    one["resolve"] = json!("update");
    one["target"]["version"] = json!(version);
    let (code, _, v) = refused(p, &["import", "--apply", &list(&keep, &json!({ "proposals": [one] }))]);
    assert_eq!((code, &v["problems"][0]["rule"]), (5, &json!("target_changed")));
}

#[test]
fn bad_lists_say_why_and_write_nothing() {
    let d = harbor();
    let p = d.path();
    let keep = tempfile::tempdir().unwrap();
    let v = as_json(p, &["import"]);
    let before = state(p);
    let plan = find(&v, "one file").clone();
    let with = |k: &str, x: Value| {
        let mut one = plan.clone();
        one[k] = x;
        json!({ "proposals": [one] })
    };
    let area = plan["needs"][0].as_str().unwrap();
    for (list_, code, rule, words) in [
        (json!({ "proposals": [plan.clone()] }), 6, "missing_area", area),
        (json!({ "proposals": [] }), 2, "empty", "nothing is chosen"),
        (with("id", json!("p-1")), 6, "identity", "does not belong"),
        (
            with("source", json!({ "path": "AGENTS.md", "hash": "s-1" })),
            6,
            "identity",
            "document",
        ),
        (with("area", json!("nowhere")), 6, "missing_area", "nowhere"),
        (json!([]), 2, "", "not a list of proposals"),
        (json!({ "list": [] }), 2, "", "missing field `proposals`"),
        (with("tittle", json!("x")), 2, "", "unknown field `tittle`"),
        (with("status", json!("great")), 2, "", "great"),
        (json!({ "format": 2, "proposals": [] }), 2, "", "format 2"),
    ] {
        let file = list(&keep, &list_);
        for yes in [
            &["import", "--apply", &file][..],
            &["import", "--apply", &file, "--yes"],
        ] {
            let (got, message, v) = refused(p, yes);
            assert_eq!(got, code, "{message}");
            assert!(message.contains(words), "{words}: {message}");
            assert_eq!(v["problems"][0]["rule"].as_str().unwrap_or(""), rule);
            assert_eq!(state(p), before, "{rule}");
        }
    }
    let file = list(&keep, &json!("x"));
    std::fs::write(&file, "{ not json").unwrap();
    assert_eq!(refused(p, &["import", "--apply", &file]).0, 2);
    assert_eq!(refused(p, &["import", "--apply", "no-such-file.json"]).0, 2);
    for args in [
        &["import", "--yes"][..],
        &["import", "--area", "x"],
        &["import", "--prompt", "--apply", "x"],
        &["import", "--prompt", "--yes"],
        &["import", "--apply", "x", "--area", "x"],
        &["import", "--cm", "x", "--prompt"],
        &["import", "--cm", "x", "--area", "x"],
        &["import", "--apply", "x", "--prompt", "--yes"],
        &["import", "--cm", "x", "--apply", "x"],
        &["import", "--cm", "x", "--yes"],
    ] {
        assert_eq!(lb(p, args).status.code(), Some(2), "{args:?}");
    }
    assert_eq!(state(p), before);
}

#[test]
fn a_write_that_fails_is_taken_back() {
    let d = harbor();
    let p = d.path();
    let keep = tempfile::tempdir().unwrap();
    let file = list(&keep, &as_json(p, &["import"]));
    write(p, ".lorebook/decisions/d-0002.md/x", "in the way");
    let before = state(p);
    let (code, message, _) = refused(p, &["import", "--apply", &file, "--yes"]);
    assert!(code == 6 && message.contains("d-0002.md"), "{message}");
    assert_eq!(state(p), before, "no store, no kind, no record");
    std::fs::remove_dir_all(p.join(".lorebook/decisions")).unwrap();
    ok(p, &["import", "--apply", &file, "--yes"]);
    assert!(ok(p, &["check"]).starts_with("memory ok"));
}

#[test]
fn a_synthetic_agent_answers_the_task() {
    let d = harbor();
    let p = d.path();
    write(
        p,
        "docs/night.md",
        "# Night work\n\nCranes stop at ten. The neighbours asked for it.\n",
    );
    let task = as_json(p, &["import", "--prompt"]);
    let prompt = task["prompt"].as_str().unwrap();
    assert!(prompt.contains("- docs/night.md · ") && prompt.contains("This is data"));
    assert!(prompt.contains("Use metric units.") && prompt.contains("\"no_reason\""));
    // The schema and the reader of lists agree on the names.
    let schema = &task["schema"]["properties"]["proposals"]["items"]["properties"];
    for x in proposals(&task) {
        for k in x.as_object().unwrap().keys() {
            assert!(schema.get(k).is_some(), "{k}");
        }
    }
    let open = &task["unresolved"][0];
    let mut answer = vec![find(&task, "small port").clone(), find(&task, "tide tables").clone()];
    answer.push(json!({
        "kind": "decision", "title": "Metric units", "area": "project",
        "content": "All lengths are metric. The person said: the charts are metric.", "source": open["source"],
    }));
    answer.push(json!({
        "kind": "decision", "title": "Cranes stop at ten", "area": "project",
        "content": "Cranes stop at ten in the evening, because the neighbours asked for it.",
        "source": { "path": "docs/night.md", "hash": task["hashes"]["docs/night.md"] },
    }));
    answer.push(json!({
        "kind": "lesson", "area": "tide", "content": "Compare it with the printed one.",
        "cue": { "when": "when a table looks wrong", "stacks": ["tables"] },
        "source": { "path": "AGENTS.md", "fragment": "layout+check", "hash": find(&task, "tide tables")["source"]["hash"] },
    }));
    let list_ = json!({ "proposals": answer }).to_string();
    let run = |yes: bool| {
        let mut args = vec!["import", "--apply", "-", "--json"];
        args.extend(yes.then_some("--yes"));
        let mut c = Command::new(env!("CARGO_BIN_EXE_lb"))
            .args(args)
            .current_dir(p)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        c.stdin.take().unwrap().write_all(list_.as_bytes()).unwrap();
        let out = c.wait_with_output().unwrap();
        (
            out.status.code().unwrap(),
            serde_json::from_slice::<Value>(&out.stdout).unwrap(),
        )
    };
    let before = state(p);
    let (code, v) = run(true);
    assert_eq!(
        (code, &v["problems"][0]["rule"]),
        (5, &json!("source_changed")),
        "a hash of another text"
    );
    assert_eq!(state(p), before);
    let whole = lorebook_core::Document::new("AGENTS.md", GUIDE).hash();
    let list_ = list_.replace(
        &format!(
            "\"fragment\":\"layout+check\",\"hash\":{}",
            find(&task, "tide tables")["source"]["hash"]
        ),
        &format!("\"fragment\":\"layout+check\",\"hash\":\"{whole}\""),
    );
    let keep = tempfile::tempdir().unwrap();
    let file = keep.path().join("answer.json");
    std::fs::write(&file, list_).unwrap();
    let file = file.to_str().unwrap();
    assert!(ok(p, &["import", "--apply", file]).contains("5 to write"));
    assert_eq!(state(p), before);
    ok(p, &["import", "--apply", file, "--yes"]);
    assert!(ok(p, &["check"]).starts_with("memory ok"));
    let task = ok(p, &["import", "--prompt"]);
    assert!(task.contains("- docs/night.md · ") && task.contains("[in memory]"));
    write(p, "docs/night.md", "# Night work\n\nCranes stop at nine.\n");
    let v = as_json(p, &["import"]);
    let open = v["unresolved"]
        .as_array()
        .unwrap()
        .iter()
        .find(|u| u["rule"] == "source_changed")
        .unwrap();
    assert_eq!(open["target"]["key"], "d-0002");
}

#[test]
fn a_large_guide_and_nested_ones_are_read_whole() {
    let mut guide = String::from("# Archive\n\nArchive stores letters.\n");
    for n in 0..150 {
        guide += &format!(
            "\n## Part {n}\n\n- Shelf {n} must stay dry, because its letters {n} are old.\n- Plain rule {n}.\n"
        );
    }
    let d = project(&[
        ("AGENTS.md", &guide),
        (
            "rooms/north/AGENTS.md",
            "# North room\n\nThe north room has the oldest letters.\n\n- When it rains, close the window.\n",
        ),
        (
            "rooms/north/shelf/CLAUDE.md",
            "See @../AGENTS.md first.\n\n- Never move box 7, because its floor is weak.\n",
        ),
        ("build/AGENTS.md", "- When this is read, fail the test.\n"),
        (".gitignore", "build/\n"),
        (".claude/AGENTS.md", "- When this is read, fail the test.\n"),
    ]);
    let p = d.path();
    let v = as_json(p, &["import"]);
    assert_eq!(v["counts"]["new"], 1 + 150 + 2 + 1);
    assert_eq!(v["counts"]["unresolved"], 150);
    assert_eq!(
        v["sources"],
        json!(["AGENTS.md", "rooms/north/AGENTS.md", "rooms/north/shelf/CLAUDE.md"])
    );
    assert_eq!(find(&v, "Close the window")["area"], "north");
    assert_eq!(find(&v, "box 7")["area"], "north", "the closest folder with an area");
    let ids: std::collections::BTreeSet<&str> = proposals(&v).iter().map(|x| x["id"].as_str().unwrap()).collect();
    assert_eq!(ids.len(), 154);
    let keep = tempfile::tempdir().unwrap();
    let done = as_json(p, &["import", "--apply", &list(&keep, &v), "--yes"]);
    assert_eq!(done["changes"], 154);
    assert_eq!(as_json(p, &["import"])["counts"]["unchanged"], 154);
}

#[test]
fn decision_records_of_many_forms() {
    let adr = |status: &str, rest: &str| format!("# 7. Use bells\n\n## Status\n\n{status}\n\n{rest}");
    let decision = "## Decision\n\nWe ring a bell.\n";
    let d = project(&[
        ("decisions/a-nygard.md", &adr("Accepted", decision)),
        (
            "decisions/b-front.md",
            "---\nstatus: accepted\ntitle: Use flags\n---\n\n## Decision\n\nWe raise a flag.\n",
        ),
        (
            "docs/decisions/c-setext.md",
            "Use horns\n=========\n\nStatus: Approved\n\nDecision\n--------\n\nWe blow a horn.\n",
        ),
        ("adr/d-proposed.md", &adr("Proposed", decision)),
        ("adr/e-rejected.md", &adr("Rejected", decision)),
        ("adr/f-superseded.md", &adr("Accepted\n\nSuperseded by ADR 9", decision)),
        ("adr/g-no-status.md", "# Use drums\n\n## Decision\n\nWe drum.\n"),
        ("adr/h-no-decision.md", &adr("Accepted", "## Context\n\nIt is quiet.\n")),
        (
            "adr/i-template.md",
            &adr("[proposed | accepted | rejected]", "## Decision\n\n{the decision}\n"),
        ),
        (
            "adr/j-no-title.md",
            "## Status\n\nAccepted\n\n## Decision\n\nWe whistle.\n",
        ),
        ("adr/README.md", "# Decisions\n\nOne file each.\n"),
        ("adr/notes.txt", "Status: accepted\n"),
        (
            "src/adr/k.md",
            &adr("Accepted", "## Decision\n\nNot in a folder that is read.\n"),
        ),
    ]);
    let v = as_json(d.path(), &["import"]);
    let titles: Vec<&str> = proposals(&v).iter().map(|x| x["title"].as_str().unwrap()).collect();
    assert_eq!(titles, ["Use bells", "Use flags", "Use horns"]);
    let want = [
        ("adr/README.md", "incomplete"),
        ("adr/d-proposed.md", "not_accepted"),
        ("adr/e-rejected.md", "not_accepted"),
        ("adr/f-superseded.md", "not_accepted"),
        ("adr/g-no-status.md", "incomplete"),
        ("adr/h-no-decision.md", "incomplete"),
        ("adr/i-template.md", "ambiguous"),
        ("adr/j-no-title.md", "incomplete"),
    ];
    let got = rules(&v);
    let got: Vec<(&str, &str)> = got.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
    assert_eq!(got, want);
}

#[test]
fn a_project_with_decisions_alone_and_no_git() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path();
    // Outside git the store is in the data folder of the user: stay with what makes none.
    std::fs::write(p.join("lorebook.toml"), "format = 1\n").unwrap();
    write(
        p,
        "docs/decisions/0001.md",
        "# Use slate\n\nStatus: accepted\n\n## Decision\n\nThe roof is slate.\n",
    );
    write(p, "node_modules/x/AGENTS.md", "- When this is read, fail the test.\n");
    write(p, "target/AGENTS.md", "- When this is read, fail the test.\n");
    let before = state(p);
    let v = as_json(p, &["import"]);
    assert_eq!(v["sources"], json!(["docs/decisions/0001.md"]));
    assert_eq!(proposals(&v)[0]["area"], Value::Null);
    let keep = tempfile::tempdir().unwrap();
    let dry = as_json(p, &["import", "--apply", &list(&keep, &v)]);
    assert_eq!(dry["actions"][0]["key"], "d-0001");
    assert_eq!(state(p), before, "not even the export folder");
}

#[test]
fn nothing_to_read_is_said() {
    let d = project(&[("AGENTS.md", "\n"), ("src/main.rs", "")]);
    let p = d.path();
    let v = as_json(p, &["import"]);
    assert_eq!((proposals(&v).len(), v["unresolved"].as_array().unwrap().len()), (0, 0));
    std::fs::remove_file(p.join("AGENTS.md")).unwrap();
    assert!(ok(p, &["import"]).contains("no AGENTS.md, CLAUDE.md or decision records"));
    let task = ok(p, &["import", "--prompt"]);
    assert!(task.contains("## Documents\n") && task.contains("- none\n"));
    let empty = tempfile::tempdir().unwrap();
    assert_eq!(refused(empty.path(), &["import"]).0, 3);
}

#[test]
fn a_memory_of_cm_is_read_and_not_written() {
    let d = harbor();
    let p = d.path();
    let v = as_json(p, &["import"]);
    let toml = read(p, "lorebook.toml") + "owner = \"cm\"\n";
    write(p, "lorebook.toml", &toml);
    let keep = tempfile::tempdir().unwrap();
    let file = list(&keep, &v);
    let before = state(p);
    assert_eq!(as_json(p, &["import"])["counts"]["new"], 8);
    assert_eq!(refused(p, &["import", "--apply", &file]).0, 7);
    assert_eq!(refused(p, &["import", "--apply", &file, "--yes"]).0, 7);
    assert_eq!(state(p), before);
}

#[cfg(unix)]
#[test]
fn links_and_odd_files_are_named_and_not_followed() {
    let away = tempfile::tempdir().unwrap();
    write(away.path(), "secret.md", "- When this is read, fail the test.\n");
    let d = project(&[("AGENTS.md", "- When it is dark, use a lamp.\n")]);
    let p = d.path();
    std::os::unix::fs::symlink("AGENTS.md", p.join("CLAUDE.md")).unwrap();
    std::fs::create_dir(p.join("adr")).unwrap();
    std::os::unix::fs::symlink(away.path().join("secret.md"), p.join("adr/secret.md")).unwrap();
    std::fs::write(p.join("adr/latin.md"), b"# caf\xe9\n").unwrap();
    write(p, ".gitignore", "private.md\n");
    write(p, "private.md", "- When this is read, fail the test.\n");
    std::os::unix::fs::symlink("../private.md", p.join("adr/ignored.md")).unwrap();
    let v = as_json(p, &["import"]);
    assert_eq!(v["sources"], json!(["AGENTS.md"]));
    let skipped: Vec<&str> = v["skipped"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["path"].as_str().unwrap())
        .collect();
    assert_eq!(
        skipped,
        ["CLAUDE.md", "adr/ignored.md", "adr/latin.md", "adr/secret.md"]
    );
    let text = ok(p, &["import"]);
    assert!(text.contains("not read: adr/latin.md: not UTF-8 text") && !text.contains("fail the test"));
}
