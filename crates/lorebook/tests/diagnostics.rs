//! What add, edit and check say about similar records and cues that never come: text, JSON
//! and exit codes. Each test has its own git folder, and the store is in its .git.

use std::path::Path;
use std::process::{Command, Output};

use lorebook_core::{Config, CueSpace, CueStatus, Store};
use serde_json::{Value, json};

fn lb(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_lb"))
        .args(args)
        .current_dir(dir)
        .env("HOME", dir)
        .output()
        .unwrap()
}

/// The exit code and the standard output.
fn run(dir: &Path, args: &[&str]) -> (i32, String) {
    let out = lb(dir, args);
    (out.status.code().unwrap(), String::from_utf8(out.stdout).unwrap())
}

fn json(dir: &Path, args: &[&str]) -> (i32, Value) {
    let mut a = args.to_vec();
    a.push("--json");
    let (code, out) = run(dir, &a);
    (
        code,
        serde_json::from_str(&out).unwrap_or_else(|e| panic!("{args:?}: {e}: {out}")),
    )
}

const LESSONS: &str = "\n[kinds.lesson]\nfolder = \"lessons\"\nkey = \"lesson-{number}\"\n";

fn project() -> tempfile::TempDir {
    let d = tempfile::tempdir().unwrap();
    let p = d.path();
    let git = Command::new("git").args(["init", "-q"]).current_dir(p).status();
    assert!(git.unwrap().success());
    assert_eq!(run(p, &["init"]).0, 0);
    let config = p.join("lorebook.toml");
    std::fs::write(&config, std::fs::read_to_string(&config).unwrap() + LESSONS).unwrap();
    for a in ["shop", "kiosk"] {
        assert_eq!(run(p, &["area", "add", a, "--title", a, "--about", a]).0, 0);
    }
    std::fs::write(p.join("host.json"), HOST).unwrap();
    d
}

const HOST: &str = r#"{"combinations": [
    {"role": ["fix", "build"], "failure": ["test.failed"]},
    {"role": ["review"], "failure": ["review.blocked"], "areas": ["shop"]}
]}"#;

const BACKUP: [&str; 5] = [
    "add",
    "--title",
    "The order database is backed up every hour",
    "--text",
    "Each hour a job copies the order database, because losing a day of orders is too much.",
];
const AGAIN: [&str; 5] = [
    "add",
    "--title",
    "Copy the order database hourly",
    "--text",
    "A job makes a backup of the order database every hour, so a crash loses few orders.",
];
const COLOUR: [&str; 5] = [
    "add",
    "--title",
    "The kiosk has a green button",
    "--text",
    "Green is seen best in the dark hall.",
];

fn lesson<'a>(cue: &[&'a str], text: &'a str) -> Vec<&'a str> {
    let mut a = vec!["add", "--kind", "lesson"];
    a.extend(cue);
    a.extend(["--lesson", text, "--evidence", "build 12"]);
    a
}

/// Everything the export has, to see that nothing was written.
fn files(dir: &Path) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for folder in std::fs::read_dir(dir.join(".lorebook")).unwrap() {
        for f in std::fs::read_dir(folder.unwrap().path()).unwrap() {
            let f = f.unwrap().path();
            out.push((f.display().to_string(), std::fs::read_to_string(&f).unwrap()));
        }
    }
    out.sort();
    out
}

#[test]
fn an_add_like_an_earlier_one_is_saved_and_exits_8() {
    let d = project();
    let p = d.path();
    let (code, first) = json(p, &BACKUP);
    assert_eq!(code, 0);
    assert_eq!(
        (&first["saved"], &first["new_warnings"], &first["diagnostics"]),
        (&json!(true), &json!(0), &json!([]))
    );
    assert_eq!(first["cue_status"], Value::Null);
    assert_eq!(run(p, &COLOUR).0, 0);
    let (code, w) = json(p, &AGAIN);
    assert_eq!(code, 8);
    assert_eq!((&w["key"], &w["saved"]), (&json!("d-0003"), &json!(true)));
    // The fields an older caller reads.
    assert_eq!(w["touched"], json!(["d-0003"]));
    assert_eq!(w["written"], json!(["decisions/d-0003.md"]));
    assert_eq!(w["same_topic_pending"], json!([]));
    let x = &w["diagnostics"][0];
    assert_eq!(
        (&x["kind"], &x["severity"], &x["keys"]),
        (
            &json!("similar_record"),
            &json!("warning"),
            &json!(["d-0003", "d-0001"])
        )
    );
    assert_eq!(x["titles"][1], BACKUP[2]);
    assert!((50..=100).contains(&x["similarity"].as_u64().unwrap()), "{x}");
    assert!(x["matches"].as_array().unwrap().contains(&json!("database")), "{x}");
    assert!(x["advice"].as_str().unwrap().contains("replace d-0001"), "{x}");
    let shown = json(p, &["show", "d-0003"]).1;
    assert_eq!(shown["record"]["version"], w["version"], "saved, once");
    assert_eq!(json(p, &["list"]).1.as_array().unwrap().len(), 3);
}

#[test]
fn the_text_says_first_that_the_write_is_saved() {
    let d = project();
    let p = d.path();
    let (code, clean) = run(p, &BACKUP);
    assert_eq!((code, clean.lines().count()), (0, 1), "{clean}");
    let (code, out) = run(p, &AGAIN);
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(code, 8);
    assert!(
        lines[0].starts_with("d-0002 Copy the order database hourly (v-"),
        "{out}"
    );
    assert_eq!(lines[1], "saved, with something to look at: do not repeat the command");
    assert!(
        lines[2].starts_with("warning: similar to d-0001 «The order database is backed up every hour»: "),
        "{out}"
    );
}

#[test]
fn an_edit_tells_saved_from_unchanged() {
    let d = project();
    let p = d.path();
    run(p, &BACKUP);
    let v1 = json(p, &COLOUR).1["version"].as_str().unwrap().to_string();
    let same = |base: &str| {
        [
            "edit", "d-0002", "--base", base, "--title", AGAIN[2], "--text", AGAIN[4],
        ]
        .map(String::from)
    };
    let call = |a: [String; 8]| json(p, &a.iter().map(String::as_str).collect::<Vec<_>>());
    let (code, w) = call(same(&v1));
    assert_eq!((code, &w["changed"], &w["saved"]), (8, &json!(true), &json!(true)));
    assert_eq!(w["written"], json!(["decisions/d-0002.md"]));
    let v2 = w["version"].as_str().unwrap().to_string();
    let (code, again) = call(same(&v2));
    assert_eq!(
        (code, &again["changed"], &again["saved"]),
        (8, &json!(false), &json!(false))
    );
    assert_eq!((&again["version"], &again["written"]), (&json!(v2), &json!([])));
    let (_, text) = run(p, &["edit", "d-0002", "--base", &v2, "--title", AGAIN[2]]);
    assert!(
        text.starts_with(&format!("d-0002 unchanged ({v2})\nnothing to save, with something")),
        "{text}"
    );
    let (code, stale) = call(same(&v1));
    assert_eq!((code, &stale["exit"]), (5, &json!(5)));
    let (code, w) = json(
        p,
        &[
            "edit", "d-0002", "--base", &v2, "--title", COLOUR[2], "--text", COLOUR[4],
        ],
    );
    assert_eq!((code, &w["saved"], &w["new_warnings"]), (0, &json!(true), &json!(0)));
}

#[test]
fn a_lesson_is_added_by_its_fields_and_its_cue_is_corrected() {
    let d = project();
    let p = d.path();
    let mut a = lesson(
        &[
            "--cue-role",
            "review",
            "--cue-failure",
            "test.failed",
            "--cue-stack",
            "rust",
        ],
        "Read the log first.",
    );
    a.extend(["--cues", "host.json"]);
    let (code, w) = json(p, &a);
    assert_eq!((code, &w["cue_status"]), (8, &json!("unreachable")));
    let x = &w["diagnostics"][0];
    assert_eq!((&x["kind"], &x["keys"]), (&json!("cue"), &json!(["lesson-1"])));
    assert_eq!(
        x["failed"][0],
        json!({ "field": "role", "values": ["review"], "allowed": ["fix", "build"],
                "with": ["failure", "stacks"], "change": 1, "occurs": true })
    );
    let shown = json(p, &["show", "lesson-1"]).1;
    assert_eq!(
        shown["record"]["body"],
        "Cue: stack: rust; role: review; failure: test.failed\nLesson: Read the log first.\nEvidence: build 12"
    );
    let base = w["version"].as_str().unwrap();
    let fix = [
        "edit",
        "lesson-1",
        "--base",
        base,
        "--cue-role",
        "fix",
        "--cues",
        "host.json",
    ];
    let (code, w) = json(p, &fix);
    assert_eq!(
        (code, &w["cue_status"], &w["new_warnings"]),
        (0, &json!("reachable"), &json!(0))
    );
    let r = json(p, &["show", "lesson-1"]).1["record"].clone();
    assert_eq!(r["extra"]["cue_role"], "fix");
    assert_eq!(
        (&r["extra"]["cue_stacks"], &r["short"]),
        (&json!(["rust"]), &json!("Read the log first.")),
        "the other fields stay"
    );
    // An empty value clears a field, and the area of a lesson is its first cue area.
    let base = w["version"].as_str().unwrap();
    let more = [
        "edit",
        "lesson-1",
        "--base",
        base,
        "--cue-stack",
        "",
        "--cue-area",
        "shop",
        "--cue-area",
        "kiosk",
    ];
    assert_eq!(json(p, &more).0, 0);
    let r = json(p, &["show", "lesson-1"]).1["record"].clone();
    assert_eq!(r["title"], "area: shop, kiosk; role: fix; failure: test.failed");
    assert_eq!(r["area"], "shop");
    assert_eq!(run(p, &["edit", "lesson-1", "--base", base, "--cue-role", "x"]).0, 5);
    assert_eq!(run(p, &["check"]).0, 0);
}

#[test]
fn a_lesson_can_replace_another_one() {
    let d = project();
    let p = d.path();
    let text = "Run the failing test alone before you read the whole log.";
    assert_eq!(run(p, &lesson(&["--cue-role", "fix"], text)).0, 0);
    let mut a = lesson(&["--cue-role", "build"], text);
    assert_eq!(json(p, &a).0, 8, "the same instruction under another cue");
    a.extend(["--replaces", "lesson-1", "--replaces", "lesson-2"]);
    let (code, w) = json(p, &a);
    assert_eq!((code, &w["touched"]), (0, &json!(["lesson-3", "lesson-1", "lesson-2"])));
}

#[test]
fn a_lesson_that_is_not_whole_is_refused() {
    let d = project();
    let p = d.path();
    let before = files(p);
    for (code, args) in [
        (
            6,
            vec!["add", "--kind", "lesson", "--cue-role", "fix", "--lesson", "Read."],
        ),
        (
            6,
            vec!["add", "--kind", "lesson", "--cue-role", "fix", "--evidence", "b"],
        ),
        (
            6,
            vec!["add", "--kind", "lesson", "--lesson", "Read.", "--evidence", "b"],
        ),
        (3, lesson(&["--cue-area", "attic"], "Read.")),
        (
            2,
            vec!["add", "--cue-role", "fix", "--lesson", "Read.", "--evidence", "b"],
        ),
        (
            2,
            [lesson(&["--cue-role", "fix"], "Read."), vec!["--title", "T"]].concat(),
        ),
        (
            2,
            [lesson(&["--cue-role", "fix"], "Read."), vec!["--area", "shop"]].concat(),
        ),
        (2, vec!["add", "--kind", "lesson"]),
    ] {
        assert_eq!(run(p, &args).0, code, "{args:?}");
    }
    assert_eq!(files(p), before);
    // Without the kind there is nothing to write a lesson as.
    std::fs::write(p.join("lorebook.toml"), lorebook_core::INIT_TEXT).unwrap();
    let out = lb(p, &lesson(&["--cue-role", "fix"], "Read."));
    assert_eq!(out.status.code(), Some(6));
}

#[test]
fn free_text_lessons_work_as_before() {
    let d = project();
    let p = d.path();
    let a = [
        "add",
        "--kind",
        "lesson",
        "--title",
        "When it rains",
        "--text",
        "Close the roof.\n\nThen the door.",
    ];
    let (code, w) = json(p, &[&a[..], &["--cues", "host.json"]].concat());
    assert_eq!((code, &w["cue_status"]), (0, &json!("legacy_text")));
    assert_eq!(w["diagnostics"][0]["severity"], "note");
    let base = w["version"].as_str().unwrap().to_string();
    // A part of a text written by hand is not replaced silently.
    let part = ["edit", "lesson-1", "--base", &base, "--cue-role", "fix"];
    assert_eq!(run(p, &part).0, 6);
    let (code, w) = json(
        p,
        &[
            "edit",
            "lesson-1",
            "--base",
            &base,
            "--short",
            "Close the roof at once.",
        ],
    );
    assert_eq!((code, &w["changed"]), (0, &json!(true)));
    let base = w["version"].as_str().unwrap().to_string();
    let whole = [
        "edit",
        "lesson-1",
        "--base",
        &base,
        "--cue-role",
        "fix",
        "--lesson",
        "Close the roof.",
        "--evidence",
        "storm",
    ];
    assert_eq!(json(p, &whole).1["cue_status"], "unchecked");
    assert_eq!(json(p, &["show", "lesson-1"]).1["record"]["title"], "role: fix");
    run(p, &COLOUR);
    let v = json(p, &["show", "d-0001"]).1["record"]["version"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(run(p, &["edit", "d-0001", "--base", &v, "--cue-role", "fix"]).0, 2);
}

#[test]
fn a_description_that_cannot_be_read_stops_before_the_write() {
    let d = project();
    let p = d.path();
    let v = json(p, &BACKUP).1["version"].as_str().unwrap().to_string();
    let before = files(p);
    std::fs::write(p.join("bad.json"), "{\"combinations\": [{\"rolle\": [\"fix\"]}]}").unwrap();
    std::fs::write(p.join("none.json"), "{\"combinations\": []}").unwrap();
    std::fs::write(p.join("text.json"), "no json").unwrap();
    for file in ["bad.json", "none.json", "text.json", "missing.json", "."] {
        for args in [
            AGAIN.to_vec(),
            vec!["edit", "d-0001", "--base", &v, "--title", "Other"],
            vec!["edit", "d-0001", "--base", "v-old", "--title", "Other"],
            vec!["check"],
        ] {
            let (code, out) = json(p, &[&args[..], &["--cues", file]].concat());
            assert_eq!((code, &out["exit"]), (2, &json!(2)), "{file} {args:?}");
        }
    }
    assert_eq!(files(p), before);
    assert_eq!(json(p, &["list"]).1.as_array().unwrap().len(), 1);
}

#[test]
fn check_shows_pairs_and_cues_next_to_what_it_showed_before() {
    let d = project();
    let p = d.path();
    let (code, clean) = json(p, &["check"]);
    assert_eq!(code, 0);
    assert_eq!(
        (
            &clean["findings"],
            &clean["errors"],
            &clean["warnings"],
            &clean["cleaning_hints"]
        ),
        (&json!([]), &json!(0), &json!(0), &json!(0))
    );
    assert_eq!((&clean["diagnostics"], &clean["new_warnings"]), (&json!([]), &json!(0)));
    run(p, &BACKUP);
    run(p, &COLOUR);
    run(
        p,
        &lesson(&["--cue-role", "baker"], "Heat the oven before the dough is ready."),
    );
    run(
        p,
        &[
            "add",
            "--kind",
            "lesson",
            "--title",
            "When it rains",
            "--text",
            "Close the roof.",
        ],
    );
    // Notes alone: nothing was described, nobody is warned.
    let (code, c) = json(p, &["check"]);
    assert_eq!(code, 0);
    assert_eq!(
        c["cues"],
        json!({ "reachable": 0, "unreachable": 0, "unchecked": 1, "legacy_text": 1 })
    );
    let (_, text) = run(p, &["check"]);
    assert!(text.starts_with("memory ok\nnote: cues not checked"), "{text}");
    // A conflict alone is an old warning and exits 0.
    run(
        p,
        &[
            "conflict",
            "add",
            "d-0001",
            "d-0002",
            "--reason",
            "Both want the night.",
        ],
    );
    let (code, c) = json(p, &["check"]);
    assert_eq!((code, &c["warnings"], &c["new_warnings"]), (0, &json!(1), &json!(0)));

    run(p, &AGAIN);
    let (code, c) = json(p, &["check", "--cues", "host.json"]);
    assert_eq!(code, 8);
    assert_eq!(
        (&c["errors"], &c["warnings"], &c["new_warnings"]),
        (&json!(0), &json!(1), &json!(2))
    );
    let kinds: Vec<_> = c["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| (&x["kind"], &x["keys"]))
        .collect();
    assert_eq!(
        kinds,
        [
            (&json!("similar_record"), &json!(["d-0001", "d-0003"])),
            (&json!("cue"), &json!(["lesson-1"])),
            (&json!("cue"), &json!(["lesson-2"])),
        ]
    );
    let (code, text) = run(p, &["check", "--cues", "host.json"]);
    assert_eq!(code, 8);
    assert!(text.contains("memory ok, 1 warning\n"), "{text}");
    assert!(text.contains("\nwarning: similar records: d-0001 «The order"), "{text}");
    assert!(
        text.contains(
            "\nwarning: lesson-1: the lesson never applies: role «baker» never occurs (allowed: fix, build, review)"
        ),
        "{text}"
    );
    assert_eq!(run(p, &["check", "--cues", "host.json"]).1, text, "the same every time");

    // Problems of the export come first, and the warnings are still there.
    let f = p.join(".lorebook/decisions/d-0002.md");
    std::fs::write(&f, std::fs::read_to_string(&f).unwrap().replace("Green is", "Red is")).unwrap();
    let (code, broken) = json(p, &["check", "--cues", "host.json"]);
    assert_eq!((code, &broken["errors"]), (4, &json!(1)));
    assert_eq!(broken["diagnostics"], c["diagnostics"]);
}

#[test]
fn check_says_what_the_library_says() {
    let d = project();
    let p = d.path();
    for a in [BACKUP, COLOUR, AGAIN] {
        run(p, &a);
    }
    run(
        p,
        &lesson(&["--cue-role", "baker"], "Heat the oven before the dough is ready."),
    );
    let cfg = Config::parse(&std::fs::read_to_string(p.join("lorebook.toml")).unwrap()).unwrap();
    let store = Store::open(&p.join(".git/lorebook/store.db"), &cfg).unwrap();
    let audit = store.audit(Some(&CueSpace::parse(HOST).unwrap())).unwrap();
    let c = json(p, &["check", "--cues", "host.json"]).1;
    let of = |kind: &str| -> Vec<Value> {
        let all = c["diagnostics"].as_array().unwrap().iter();
        all.filter(|x| x["kind"] == kind).cloned().collect()
    };
    let pairs = of("similar_record");
    assert_eq!((pairs.len(), audit.similar.len()), (1, 1));
    for (x, p) in pairs.iter().zip(&audit.similar) {
        assert_eq!(
            (&x["keys"], &x["similarity"], &x["matches"]),
            (&json!(p.keys), &json!(p.similarity), &json!(p.matches))
        );
    }
    let cues = of("cue");
    assert_eq!(cues.len(), 1);
    assert_eq!(audit.cues[0].status, CueStatus::Unreachable);
    assert_eq!(cues[0]["reason"], json!(audit.cues[0].reason));
}

/// Decision 57: CI must not fail for a contradiction the project knows.
#[test]
fn a_known_contradiction_does_not_exit_8() {
    let d = project();
    let p = d.path();
    run(p, &BACKUP);
    assert_eq!(run(p, &AGAIN).0, 8);
    assert_eq!(run(p, &["check"]).0, 8, "nobody has looked at the pair");
    let link = [
        "conflict",
        "add",
        "d-0001",
        "d-0002",
        "--reason",
        "Hourly, or at night?",
    ];
    assert_eq!(run(p, &link).0, 0);
    let (code, c) = json(p, &["check"]);
    assert_eq!((code, &c["warnings"], &c["new_warnings"]), (0, &json!(1), &json!(0)));

    let listed = json(p, &["conflicts"]).1;
    let field = |name: &str| listed["conflicts"][0][name].as_str().unwrap();
    let why = [
        "conflict",
        "resolve",
        field("id"),
        "--base",
        field("version"),
        "--reason",
        "One job for both.",
    ];
    assert_eq!(run(p, &why).0, 0);
    let (code, c) = json(p, &["check"]);
    assert_eq!((code, &c["warnings"], &c["new_warnings"]), (0, &json!(0), &json!(0)));
    assert_eq!(c["diagnostics"], json!([]));
}

#[test]
fn agents_are_told_about_the_options_and_the_exit_code() {
    let d = project();
    let p = d.path();
    assert_eq!(run(p, &["agent", "install"]).0, 0);
    let skill = std::fs::read_to_string(p.join(".claude/skills/lorebook/SKILL.md")).unwrap();
    for text in [
        "--cues",
        "--cue-role",
        "--evidence",
        "exit 8",
        "Never repeat",
        "unreachable",
        "unchecked",
        "legacy_text",
        "`saved`",
    ] {
        assert!(skill.contains(text), "{text}");
    }
    let readme = include_str!("../../../README.md");
    for text in [
        "--cues",
        "--cue-role",
        "combinations",
        "exit 8",
        "unreachable",
        "legacy_text",
    ] {
        assert!(readme.contains(text), "{text}");
    }
    for cmd in ["add", "edit", "check"] {
        let help = run(p, &[cmd, "--help"]).1;
        assert!(help.contains("--cues") && help.contains("xit 8"), "{cmd}: {help}");
    }
}
