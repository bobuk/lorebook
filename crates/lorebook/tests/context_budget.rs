//! `lb context` end to end: text, JSON and the library agree, every command it prints runs,
//! and a budget that is too small is refused. Each test has its own git repositories.

use std::collections::BTreeMap;
use std::path::Path;
use std::process::{Command, Output};

use lorebook_core::{Ask, Checkout, Config, Context, Store};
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

/// A command as it is printed, through a shell.
fn shell(dir: &Path, line: &str) -> String {
    let bin = Path::new(env!("CARGO_BIN_EXE_lb")).parent().unwrap();
    let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap());
    let out = Command::new("sh")
        .args(["-c", line])
        .env("PATH", path)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(out.status.success(), "{line}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8(out.stdout).unwrap()
}

fn git(dir: &Path, args: &[&str]) {
    let who = ["-c", "user.name=T", "-c", "user.email=t@example.org"];
    let out = Command::new("git")
        .args(who)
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

fn write(dir: &Path, path: &str, text: &str) {
    let p = dir.join(path);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
}

/// The tokens of what was printed.
fn recount(text: &str) -> u64 {
    lorebook_core::count(text) as u64
}

fn area(p: &Path, key: &str, path: &str, parent: Option<&str>) {
    let mut args = vec!["area", "add", key, "--title", key, "--about", "Text.", "--path", path];
    args.extend(parent.iter().flat_map(|k| ["--parent", k]));
    ok(p, &args);
}

/// A harbour with a long spec, mandatory rules in two areas and an included memory.
fn harbour(root: &Path) -> std::path::PathBuf {
    let (p, other) = (root.join("harbour"), root.join("weather"));
    for d in [&p, &other] {
        std::fs::create_dir_all(d).unwrap();
        git(d, &["init", "-q"]);
        ok(d, &["init"]);
    }
    let add = |d: &Path, args: &[&str]| drop(ok(d, &[&["add"], args].concat()));
    add(
        &other,
        &["--title", "Storm bell", "--text", "The bell rings before a storm."],
    );
    add(
        &other,
        &[
            "--title",
            "Quiet bell",
            "--text",
            "The bell is quiet at night, also in a storm.",
        ],
    );
    let toml = std::fs::read_to_string(p.join("lorebook.toml")).unwrap();
    write(
        &p,
        "lorebook.toml",
        &format!("{toml}\n[[include]]\nname = \"weather\"\npath = \"../weather\"\n"),
    );
    area(&p, "port", "port/**", None);
    area(&p, "crane", "port/crane/**", Some("port"));
    write(
        &p,
        "port/crane/arm.rs",
        "fn arm() {\n    // turns the arm of the crane\n}\n",
    );
    write(&p, "port/tea.rs", "fn tea() {}\n");
    let bolts: String = (0..150)
        .map(|i| format!("- Bolt {i} of the crane is greased by the crew of day {i}.\n"))
        .collect();
    let spec = format!(
        "# Crane\n\n{bolts}\n## Storm\n\n- In a storm the arm of the crane turns with the wind.\n\n\
         ## Обязательные правила\n\n- Кран не поднимает людей.\n"
    );
    write(root, "crane.md", &spec);
    write(
        root,
        "port.md",
        "# Port\n\n- Tea is at four.\n\n## Mandatory rules\n\nHelmets are worn on the quay.\n",
    );
    for a in ["crane", "port"] {
        let file = root.join(format!("{a}.md"));
        let title = format!("{a} spec");
        add(
            &p,
            &[
                "--kind",
                "spec",
                "--area",
                a,
                "--title",
                &title,
                "--file",
                file.to_str().unwrap(),
            ],
        );
    }
    let arm = ["--ref", "port/crane/arm.rs"];
    add(
        &p,
        &[
            &[
                "--title",
                "The arm is one function",
                "--text",
                "One function turns the arm.",
            ][..],
            &arm,
        ]
        .concat(),
    );
    let text = "In a storm the arm of the crane turns with the wind.";
    add(&p, &["--area", "crane", "--title", "Arm in a storm", "--text", text]);
    for i in 0..7 {
        let (title, text) = (
            format!("Crane note {i}"),
            format!("Note {i}.\n\n## Why\n\nA crane stood still."),
        );
        add(&p, &["--area", "crane", "--title", &title, "--text", &text]);
    }
    git(&p, &["add", "-A"]);
    git(&p, &["commit", "-qm", "start"]);
    p
}

/// The same ask to the library, on the store lb has made.
fn library(p: &Path, ask: &Ask) -> lorebook_core::Result<Context> {
    let open = |p: &Path| {
        let cfg = Config::parse(&std::fs::read_to_string(p.join("lorebook.toml")).unwrap()).unwrap();
        (Store::open(&p.join(".git/lorebook/store.db"), &cfg).unwrap(), cfg)
    };
    let ((s, cfg), (weather, _)) = (open(p), open(&p.join("../weather")));
    s.context_in(ask, &[("weather", &weather)], Some(&Checkout::open(p, &cfg)))
}

/// Text, JSON and library for one ask; gives the JSON.
fn agree(p: &Path, ask: &Ask) -> Value {
    let (budget, decisions) = (ask.budget.to_string(), ask.decisions.max(1).to_string());
    let mut args: Vec<&str> = vec!["context"];
    args.extend(ask.paths.iter().map(String::as_str));
    args.extend(ask.areas.iter().flat_map(|a| ["--area", a]));
    args.extend(ask.query.iter().flat_map(|q| ["--query", q]));
    args.extend(["--budget", &budget]);
    if ask.decisions > 0 {
        args.extend(["--decisions", &decisions]);
    }
    let (text, v) = std::thread::scope(|scope| {
        let text = scope.spawn(|| ok(p, &args));
        let v = json(p, &args);
        (text.join().unwrap(), v)
    });
    let c = library(p, ask).unwrap();
    assert_eq!(text, c.render(), "to the last line end");
    assert_eq!(v, serde_json::to_value(&c).unwrap());
    assert_eq!(v["tokens"], recount(&text));
    assert!(v["tokens"].as_u64() <= v["budget"].as_u64());
    v
}

fn strings(v: &Value, list: &str, field: &str) -> Vec<String> {
    let of = |x: &Value| x[field].as_str().map(String::from);
    v[list].as_array().unwrap().iter().filter_map(of).collect()
}

#[test]
fn text_json_and_the_library_are_one_answer() {
    let d = tempfile::tempdir().unwrap();
    let p = &harbour(d.path());
    let ask = |paths: &[&str], areas: &[&str], query: Option<&str>, budget| Ask {
        paths: paths.iter().map(|x| x.to_string()).collect(),
        areas: areas.iter().map(|x| x.to_string()).collect(),
        query: query.map(Into::into),
        budget,
        decisions: 0,
        ..Ask::default()
    };
    let arm = ["port/crane/arm.rs"];
    for a in [
        ask(&arm, &[], None, 0),
        ask(&arm, &[], Some("crane arm in a storm"), 700),
        ask(&arm, &[], Some("стрела крана в шторм"), 700),
        ask(&[], &["crane"], Some("storm"), 400),
        ask(&[], &[], Some("storm bell"), 0),
        Ask {
            decisions: 2,
            ..ask(&arm, &["port"], None, 1500)
        },
    ] {
        let v = agree(p, &a);
        assert_eq!(v["budget"], if a.budget == 0 { 4000 } else { a.budget });
        let text: Vec<String> = strings(&v, "pieces", "text");
        assert_eq!(
            !a.paths.is_empty() || !a.areas.is_empty(),
            text.iter().any(|t| t.contains("Helmets"))
        );
        let decisions = |k: &String| k.starts_with("d-");
        let mut keys: Vec<String> = strings(&v, "pieces", "key").into_iter().filter(decisions).collect();
        keys.dedup();
        assert!(keys.len() <= if a.decisions == 0 { 5 } else { a.decisions }, "{keys:?}");
    }
    // The default of the command line is the same as zero, and `-C` changes nothing.
    let default = ok(p, &["context", arm[0]]);
    assert_eq!(default, ok(p, &["context", arm[0], "--budget", "0"]));
    assert_eq!(default, ok(d.path(), &["-C", "harbour", "context", arm[0]]));
    assert!(default.contains("### Обязательные правила\n- Кран не поднимает людей."));

    // The end of the long spec is found, and the decision that says the same stands for it.
    let v = agree(p, &ask(&arm, &[], Some("crane arm in a storm"), 700));
    let storm = v["pieces"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["key"] == "d-0002")
        .unwrap();
    assert_eq!(storm["same_as"][0], "spec-crane#151");
    assert!(!strings(&v, "omissions", "address").contains(&"spec-crane#151".into()));
}

#[test]
fn a_budget_that_is_too_small_is_refused_with_the_one_that_is_enough() {
    let d = tempfile::tempdir().unwrap();
    let p = &harbour(d.path());
    let refused = |budget: u64| -> u64 {
        let budget = budget.to_string();
        let args = ["context", "port/crane/arm.rs", "--query", "storm", "--budget", &budget];
        let text = lb(p, &args);
        let j = lb(p, &[&args[..], &["--json"]].concat());
        assert_eq!((text.status.code(), j.status.code()), (Some(6), Some(6)));
        assert!(text.stdout.is_empty(), "no part of a context");
        let v: Value = serde_json::from_slice(&j.stdout).unwrap();
        let least = v["minimum_budget"].as_u64().unwrap();
        assert_eq!(
            (&v["exit"], &v["budget"]),
            (&6.into(), &budget.parse::<u64>().unwrap().into())
        );
        assert!(v.get("pieces").is_none() && v.get("areas").is_none());
        let message = String::from_utf8(text.stderr).unwrap();
        assert!(message.contains(&format!("--budget {least}")), "{message}");
        assert!(message.contains(v["error"].as_str().unwrap()));
        least
    };
    let least = refused(1);
    assert_eq!(refused(least - 1), least);
    let ask = Ask {
        paths: vec!["port/crane/arm.rs".into()],
        query: Some("storm".into()),
        budget: least as usize,
        ..Ask::default()
    };
    let v = agree(p, &ask);
    assert!(v["pieces"].as_array().unwrap().iter().all(|x| x["mandatory"] == true));
    // The other errors are what they were.
    assert_eq!(lb(p, &["context", "nowhere.txt"]).status.code(), Some(6));
    assert_eq!(lb(p, &["context", "--area", "none"]).status.code(), Some(3));
    assert_eq!(lb(p, &["context", "../outside.rs"]).status.code(), Some(2));
}

#[test]
fn every_command_in_the_answer_runs() {
    let d = tempfile::tempdir().unwrap();
    let p = &harbour(d.path());
    let query = "the storm bell's \"ring\"";
    let small = ["--query", query, "--budget", "330"];
    // From a folder of the project too: the paths are written for it.
    let inside = p.join("port/crane");
    for (dir, paths) in [
        (p.as_path(), ["port/crane/arm.rs", "port/tea.rs"]),
        (&inside, ["arm.rs", "../tea.rs"]),
    ] {
        let args = [&["context"], &paths[..], &small].concat();
        let (text, v) = (ok(dir, &args), json(dir, &args));
        let (listed, all) = (
            v["listed"].as_u64().unwrap() as usize,
            v["omissions"].as_array().unwrap(),
        );
        assert!(listed < all.len(), "{text}");
        let last = text.lines().last().unwrap();
        assert!(last.starts_with(&format!(
            "+{} more: `lb context {} {}",
            all.len() - listed,
            paths[0],
            paths[1]
        )));
        let request = last.split_once('`').unwrap().1.trim_end_matches('`');
        assert_eq!(v["request"], request);
        let again: Value = serde_json::from_str(&shell(dir, request)).unwrap();
        assert_eq!(again, v, "the same answer, with every omission");
    }

    // At the smallest budget the included memory is left out too, under its name.
    let ask = ["context", "port/crane/arm.rs", "--query", query, "--budget"];
    let refused = lb(p, &[&ask[..], &["1", "--json"]].concat());
    let least = serde_json::from_slice::<Value>(&refused.stdout).unwrap()["minimum_budget"].to_string();
    let v = json(p, &[&ask[..], &[&least]].concat());
    let all = v["omissions"].as_array().unwrap();
    let shows = strings(&v, "omissions", "show");
    assert!(shows.iter().any(|o| o.starts_with("lb show weather:d-")), "{shows:?}");
    // Each one of the first, and some of the others.
    let some = all.iter().enumerate().filter(|(i, _)| *i < 8 || i % 25 == 0);
    for (_, o) in some {
        let show = o["show"].as_str().unwrap();
        assert_eq!(show, format!("lb show {}", o["address"].as_str().unwrap()));
        let chunk: Value = serde_json::from_str(&shell(p, &format!("{show} --json"))).unwrap();
        assert_eq!(chunk["chunk"]["tokens"], o["tokens"]);
        assert_eq!(chunk["key"], o["address"].as_str().unwrap().split('#').next().unwrap());
        assert!(shell(p, show).contains(chunk["chunk"]["text"].as_str().unwrap()));
    }
}

#[test]
fn a_moved_file_keeps_its_links_and_nothing_is_written() {
    let d = tempfile::tempdir().unwrap();
    let p = &harbour(d.path());
    let export = || -> BTreeMap<String, String> { lorebook_core::read_files(&p.join(".lorebook")).unwrap() };
    let before = export();
    std::fs::create_dir_all(p.join("lib")).unwrap();
    git(p, &["mv", "port/crane/arm.rs", "lib/arm.rs"]);
    git(p, &["commit", "-qm", "move"]);
    let ask = Ask {
        paths: vec!["lib/arm.rs".into()],
        ..Ask::default()
    };
    let v = agree(p, &ask);
    let keys = strings(&v, "pieces", "key");
    assert!(
        keys.contains(&"d-0001".into()),
        "the decision of the file, without an area of lib: {keys:?}"
    );
    assert!(ok(p, &["context", "lib/arm.rs"]).contains("One function turns the arm."));

    // A context writes no memory: the export keeps its bytes, also from a store made anew.
    assert_eq!(export(), before);
    std::fs::remove_dir_all(p.join(".git/lorebook")).unwrap();
    ok(p, &["sync"]);
    assert_eq!(agree(p, &ask), v);
    let cfg = Config::parse(&std::fs::read_to_string(p.join("lorebook.toml")).unwrap()).unwrap();
    let s = Store::open(&p.join(".git/lorebook/store.db"), &cfg).unwrap();
    let again: BTreeMap<String, String> = s.export(&cfg).unwrap().into_iter().map(|f| (f.path, f.text)).collect();
    assert_eq!(again, before);
    assert!(ok(p, &["check"]).starts_with("memory ok"));
}

#[test]
fn the_documents_say_the_same_as_the_command() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let read = |p: &str| std::fs::read_to_string(root.join(p)).unwrap();
    let one_line = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    let help = ok(&root, &["context", "--help"]);
    assert!(
        help.contains("[default: 4000]") && help.contains("[default: 5]"),
        "{help}"
    );
    let skill = read("crates/lorebook/src/agent/skill.md");
    for (name, text) in [
        ("README.md", read("README.md")),
        ("skill.md", skill),
        ("CHANGELOG.md", read("CHANGELOG.md")),
    ] {
        let text = one_line(&text);
        for part in [
            "Mandatory rules",
            "Обязательные правила",
            "4000",
            "minimum_budget",
            "Did not fit",
            "lb show KEY#n",
        ] {
            assert!(text.contains(part), "{name} does not say: {part}");
        }
        assert!(!text.contains("[--budget 1500]"), "{name} has the old default");
    }
    for part in ["exit 6", "--json", "omissions", "docs/context-evaluation.md"] {
        assert!(
            one_line(&read("README.md")).contains(part),
            "README.md does not say: {part}"
        );
    }
}
