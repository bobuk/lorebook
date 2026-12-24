//! `lb search-eval` from outside: what it prints, that it leaves the project it is started in
//! alone, that its gate refuses, and the budget of the first Russian answer.

use std::collections::BTreeMap;
use std::path::Path;
use std::process::{Command, Output};

use lorebook_core::search_eval::{Corpus, EVALUATOR_VERSION, FLOORS, Floor, Lang, SHOWN_FLOORS, Split};
use serde_json::Value;

fn lb(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_lb"))
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap()
}

fn eval(dir: &Path, args: &[&str]) -> (Option<i32>, Value) {
    let mut a = vec!["search-eval", "--json"];
    a.extend(args);
    let out = lb(dir, &a);
    let v =
        serde_json::from_slice(&out.stdout).unwrap_or_else(|e| panic!("{e}: {}", String::from_utf8_lossy(&out.stderr)));
    (out.status.code(), v)
}

/// Every file under a folder with its bytes and modification time.
fn tree(dir: &Path) -> BTreeMap<String, (Vec<u8>, std::time::SystemTime)> {
    let mut out = BTreeMap::new();
    let mut todo = vec![dir.to_path_buf()];
    while let Some(d) = todo.pop() {
        for e in std::fs::read_dir(d).unwrap() {
            let e = e.unwrap();
            if e.file_type().unwrap().is_dir() {
                todo.push(e.path());
            } else {
                let time = e.metadata().unwrap().modified().unwrap();
                let name = e.path().to_string_lossy().into_owned();
                out.insert(name, (std::fs::read(e.path()).unwrap(), time));
            }
        }
    }
    out
}

#[test]
fn the_result_has_every_part_and_agrees_with_itself() {
    let d = tempfile::tempdir().unwrap();
    let (code, v) = eval(d.path(), &["--check", "--revision", "abc"]);
    assert_eq!(code, Some(0), "{}", v["problems"]);
    assert!(tree(d.path()).is_empty(), "no project is needed and none is made");
    let c = Corpus::bundled().unwrap();
    assert_eq!(v["schema"], 1);
    assert_eq!(v["evaluator_version"], EVALUATOR_VERSION);
    assert_eq!(v["revision"], "abc");
    assert_eq!(v["corpus"]["digest"], c.digest.as_str());
    assert_eq!(v["corpus"]["records"], 1000);
    assert_eq!(v["corpus"]["question_pairs"], c.questions.len());
    assert_eq!(v["times"], Value::Null, "times are measured only when asked");
    assert_eq!(v["problems"], serde_json::json!([]));
    let mut goal = true;
    for view in ["records", "shown"] {
        for lang in ["ru", "en"] {
            let s = &v[view][lang];
            for (part, split) in [("development", Split::Development), ("held_out", Split::HeldOut)] {
                let n = c.questions.iter().filter(|q| q.split == split).count();
                assert_eq!(s[part]["questions"], n);
            }
            for hit in ["questions", "hits_at_1", "hits_at_5"] {
                let of = |part: &str| s[part][hit].as_u64().unwrap();
                assert_eq!(
                    of("combined"),
                    of("development") + of("held_out"),
                    "{view} {lang} {hit}"
                );
            }
            for part in ["development", "held_out", "combined"] {
                let s = &s[part];
                let num = |k: &str| s[k].as_f64().unwrap();
                assert!((num("hit_at_5") - num("hits_at_5") / num("questions")).abs() < 1e-9);
                assert!((num("hit_at_1") - num("hits_at_1") / num("questions")).abs() < 1e-9);
                let missed = s["missed"].as_array().unwrap();
                assert_eq!(missed.len() as f64, num("questions") - num("hits_at_5"));
                for m in missed {
                    let expect = m["expect"][0].as_str().unwrap();
                    let got = m["got"].as_array().unwrap();
                    assert!(got.len() <= 5 && got.iter().all(|k| k != expect), "{m}");
                    assert!(!m["question"].as_str().unwrap().is_empty());
                }
                goal &= num("hit_at_5") >= 0.9;
            }
        }
    }
    assert_eq!(v["goal_met"], goal);

    let text = String::from_utf8(lb(d.path(), &["search-eval"]).stdout).unwrap();
    for part in [
        "Russian",
        "English",
        "development",
        "held out",
        "combined",
        "Hit@1",
        "Hit@5",
        "goal: ",
    ] {
        assert!(text.contains(part), "no «{part}» in {text}");
    }
}

#[test]
fn the_project_it_is_started_in_is_not_touched() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path();
    let git = Command::new("git")
        .args(["init", "-q"])
        .current_dir(p)
        .status()
        .unwrap();
    assert!(git.success());
    assert!(lb(p, &["init"]).status.success());
    assert!(
        lb(p, &["add", "--title", "Mine", "--text", "My own record."])
            .status
            .success()
    );
    // An export changed after the last sync: any opening of this memory would write its store.
    let file = p.join(".lorebook/decisions/d-0001.md");
    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, text.replace("My own", "My changed")).unwrap();
    let before = tree(p);
    assert!(before.keys().any(|k| k.ends_with("store.db")));
    assert_eq!(eval(p, &[]).0, Some(0));
    assert!(tree(p) == before, "search-eval changed the project around it");

    // A configuration nothing could open does not matter either.
    std::fs::write(p.join("lorebook.toml"), "not = [toml").unwrap();
    assert_eq!(lb(p, &["list"]).status.code(), Some(6));
    assert_eq!(eval(p, &[]).0, Some(0));
}

/// The gate runs over real measured times here, so a gate that only reports would fail this.
#[test]
#[cfg_attr(debug_assertions, ignore = "times a release build: cargo test --release")]
fn an_answer_over_the_budget_is_refused() {
    let d = tempfile::tempdir().unwrap();
    let (code, v) = eval(d.path(), &["--timings", "--check", "--budget-ms", "0.001"]);
    assert_eq!(code, Some(4));
    let problems = v["problems"].as_array().unwrap();
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].as_str().unwrap().contains("the budget is 0.001 ms"));
    for name in [
        "first_russian_answer",
        "repeated_russian_answers",
        "repeated_english_answers",
        "library_russian_calls",
        "library_english_calls",
        "index_preparation",
        "first_answer_of_an_old_store",
    ] {
        let t = &v["times"][name];
        assert!(t["samples"].as_u64().unwrap() > 0, "{name}");
        let of = |k: &str| t[k].as_f64().unwrap();
        assert!(0.0 < of("p50_ms") && of("p50_ms") <= of("p95_ms") && of("p95_ms") <= of("max_ms"));
    }
    for bad in ["301", "0", "-5", "nan"] {
        let arg = format!("--budget-ms={bad}");
        let out = lb(d.path(), &["search-eval", &arg]);
        assert_eq!(
            out.status.code(),
            Some(2),
            "a budget of {bad} would only weaken the gate"
        );
    }
}

/// The floors in the code are the committed final result, not a softer copy of it.
#[test]
fn the_floors_are_the_committed_final_result() {
    let docs = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/search-evaluation");
    let read = |f: &str| -> Value { serde_json::from_str(&std::fs::read_to_string(docs.join(f)).unwrap()).unwrap() };
    let (baseline, last) = (read("baseline.json"), read("final.json"));
    let c = Corpus::bundled().unwrap();
    for r in [&baseline["result"], &last["result"]] {
        assert_eq!(r["evaluator_version"], EVALUATOR_VERSION);
        assert_eq!(r["corpus"]["digest"], c.digest.as_str());
        assert_eq!(r["build"], "release");
        assert_eq!(r["revision"].as_str().unwrap().len(), 40);
    }
    assert_eq!(baseline["result"]["machine"], last["result"]["machine"]);
    let same = |view: &str, floors: &[Floor]| {
        assert_eq!(floors.len(), 4);
        for f in floors {
            let lang = if f.lang == Lang::Ru { "ru" } else { "en" };
            let split = if f.split == Split::HeldOut {
                "held_out"
            } else {
                "development"
            };
            let s = &last["result"][view][lang][split];
            assert_eq!(s["hits_at_1"], f.hits_at_1, "{view} {lang} {split}");
            assert_eq!(s["hits_at_5"], f.hits_at_5, "{view} {lang} {split}");
        }
    };
    same("records", FLOORS);
    same("shown", SHOWN_FLOORS);
    if last["result"]["goal_met"] == false {
        for part in ["reasons", "stopping_point"] {
            assert!(
                last["shortfall"][part].as_str().is_some_and(|s| !s.is_empty()),
                "{part}"
            );
        }
    }
}

/// The promise of the first Russian answer, on the program people run: launched fresh on a
/// prepared memory, it answers within the budget and as well as the floors.
#[test]
#[cfg_attr(debug_assertions, ignore = "times a release build: cargo test --release")]
fn cold_russian_search_meets_budget() {
    let d = tempfile::tempdir().unwrap();
    let (code, v) = eval(d.path(), &["--timings", "--check"]);
    assert_eq!(code, Some(0), "{}", v["problems"]);
    assert_eq!(v["build"], "release");
    assert_eq!(v["budget_ms"], 300.0);
    let first = &v["times"]["first_russian_answer"];
    assert!(first["samples"].as_u64().unwrap() >= 10);
    assert!(first["max_ms"].as_f64().unwrap() <= 300.0, "{first}");
    let held = &v["shown"]["ru"]["held_out"];
    let floor = SHOWN_FLOORS
        .iter()
        .find(|f| f.lang == Lang::Ru && f.split == Split::HeldOut)
        .unwrap();
    assert!(held["hits_at_5"].as_u64().unwrap() >= floor.hits_at_5 as u64);
}
