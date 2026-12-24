//! How much of what a task needs is in its context: invented tasks in Russian and English with
//! fixed expected keys and useful fragments, measured before and after the ranking of `lb
//! context` (docs/context-evaluation.md). This file uses only what the core had
//! before that change, so it makes the baseline on the old revision too.

use std::collections::BTreeMap;
use std::path::PathBuf;

use lorebook_core::search_eval::{Corpus, Lang};
use lorebook_core::*;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

const FIXTURE: &str = include_str!("../fixtures/context_eval.json");
/// The default before the change, and the default since.
const BUDGETS: [usize; 2] = [1500, 4000];

/// One task in one language.
struct Task {
    id: String,
    kind: String,
    ask: Ask,
    /// The keys that may carry a fact, and the fragment that has to be in the selected text.
    expect: Vec<(Vec<String>, String)>,
}

fn words(v: &Value) -> Vec<String> {
    v.as_array()
        .map(|a| a.iter().map(|x| x.as_str().unwrap().to_string()).collect())
        .unwrap_or_default()
}

/// Text on one line without the marks of Markdown.
fn plain(s: &str) -> String {
    s.replace(['*', '`'], "")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// The memory (the corpus of the search evaluation and the records of the fixture), its tasks
/// and the hash of all of it.
fn frozen() -> (Store, Vec<Task>, String) {
    let f: Value = serde_json::from_str(FIXTURE).unwrap();
    let corpus = Corpus::bundled().unwrap();
    let (mut areas, mut records) = (corpus.areas.clone(), corpus.records.clone());
    for a in f["areas"].as_array().unwrap() {
        areas.push(Area {
            key: a["key"].as_str().unwrap().into(),
            title: a["title"].as_str().unwrap().into(),
            position: areas.len() as i64 + 1,
            parent: a["parent"].as_str().map(Into::into),
            paths: words(&a["paths"]),
            about: String::new(),
        });
    }
    for r in f["records"].as_array().unwrap() {
        let key = r["key"].as_str().unwrap();
        let mut new = corpus.records[0].clone();
        new.key = key.into();
        new.kind = r["kind"].as_str().unwrap().into();
        new.number = key.strip_prefix("d-").map(|n| n.parse().unwrap());
        new.area = r["area"].as_str().map(Into::into);
        new.state = State::Active;
        (new.replaces, new.replaced_by) = (Vec::new(), None);
        new.title = r["title"].as_str().unwrap().into();
        new.short = String::new();
        new.body = r["body"].as_str().unwrap().into();
        new.refs = words(&r["refs"]);
        new.version = new.content_version();
        records.push(new);
    }
    let cfg = Config::parse("").unwrap();
    let mut s = Store::in_memory(&cfg).unwrap();
    s.load(&cfg, &areas, &records).unwrap();

    let mut tasks = Vec::new();
    for t in f["tasks"].as_array().unwrap() {
        let texts: Vec<(&str, Option<String>)> = ["ru", "en"]
            .into_iter()
            .filter_map(|l| Some((l, Some(t[l].as_str()?.to_string()))))
            .collect();
        for (lang, query) in if texts.is_empty() { vec![("", None)] } else { texts } {
            tasks.push(Task {
                id: format!("{} {lang}", t["id"].as_str().unwrap()).trim().into(),
                kind: t["kind"].as_str().unwrap().into(),
                ask: Ask {
                    paths: words(&t["paths"]),
                    areas: words(&t["areas"]),
                    query,
                    ..Ask::default()
                },
                expect: t["expect"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|e| (words(&e["keys"]), e["useful"].as_str().unwrap().to_string()))
                    .collect(),
            });
        }
    }
    // Every fourth question of the search evaluation: words alone, among 1000 records.
    let step = f["search_questions_step"].as_u64().unwrap() as usize;
    for q in corpus.questions.iter().step_by(step) {
        for (name, lang) in [("ru", Lang::Ru), ("en", Lang::En)] {
            let useful = s.record(&q.expect[0]).unwrap().short_text();
            tasks.push(Task {
                id: format!("search-{} {name}", q.id),
                kind: "search_question".into(),
                ask: Ask {
                    query: Some(q.text(lang).into()),
                    ..Ask::default()
                },
                expect: vec![(q.expect.clone(), useful)],
            });
        }
    }
    let mut h = Sha256::new();
    h.update(FIXTURE.as_bytes());
    h.update(corpus.digest.as_bytes());
    let digest = h.finalize()[..12].iter().map(|b| format!("{b:02x}")).collect();
    (s, tasks, digest)
}

/// What the tasks get at one budget: for each task the tokens of the whole text, the tokens of
/// the selected chunks that have a useful fragment, and the records found by such a fragment.
/// A title, an address or a line about what did not fit never counts as found.
fn measure(s: &Store, tasks: &[Task], budget: usize) -> Value {
    let mut out = Vec::new();
    for t in tasks {
        let ctx = s
            .context(&Ask {
                budget,
                ..t.ask.clone()
            })
            .unwrap();
        let has = |p: &Piece, (keys, useful): &(Vec<String>, String)| {
            keys.contains(&p.key) && plain(&p.text).contains(&plain(useful))
        };
        let useful = ctx.pieces.iter().filter(|p| t.expect.iter().any(|e| has(p, e)));
        let useful: usize = useful.map(|p| count(&p.text)).sum();
        let missed: Vec<&str> = t
            .expect
            .iter()
            .filter(|e| !ctx.pieces.iter().any(|p| has(p, e)))
            .map(|e| e.0[0].as_str())
            .collect();
        out.push(json!({
            "id": t.id, "kind": t.kind, "tokens": count(&ctx.render()), "useful_tokens": useful,
            "expected": t.expect.len(), "recalled": t.expect.len() - missed.len(), "missed": missed,
        }));
    }
    Value::Array(out)
}

/// The measurements at each budget, every budget with a memory of its own at the same time.
fn measure_all() -> (BTreeMap<String, Value>, String) {
    std::thread::scope(|scope| {
        let runs = BUDGETS.map(|b| {
            scope.spawn(move || {
                let (s, tasks, digest) = frozen();
                (b.to_string(), measure(&s, &tasks, b), digest)
            })
        });
        let mut digest = String::new();
        let mut out = BTreeMap::new();
        for r in runs {
            let (b, rows, d) = r.join().unwrap();
            out.insert(b, rows);
            digest = d;
        }
        (out, digest)
    })
}

fn sum(rows: &Value, kind: Option<&str>, field: &str) -> u64 {
    let rows = rows.as_array().unwrap().iter();
    rows.filter(|r| kind.is_none_or(|k| r["kind"] == k))
        .map(|r| r[field].as_u64().unwrap())
        .sum()
}

/// Prints the measurements as JSON: how docs/context-evaluation/baseline.json was made.
#[test]
#[ignore = "prints the measurements of this revision, see docs/context-evaluation.md"]
fn print_measurements() {
    let (runs, digest) = measure_all();
    println!(
        "{}",
        serde_json::to_string_pretty(&json!({ "fixture_digest": digest, "budgets": runs })).unwrap()
    );
}

/// One line for each task and each kind: before → after.
fn compare(name: &str, before: &Value, after: &Value) -> Vec<String> {
    println!("\n{name}: recall, tokens (useful) before → after");
    let mut worse = Vec::new();
    for (b, a) in before.as_array().unwrap().iter().zip(after.as_array().unwrap()) {
        assert_eq!((&b["id"], &b["expected"]), (&a["id"], &a["expected"]));
        println!(
            "  {:<24} {}/{e} → {}/{e}  {:>5} ({:>3}) → {:>5} ({:>3})",
            b["id"].as_str().unwrap(),
            b["recalled"],
            a["recalled"],
            b["tokens"],
            b["useful_tokens"],
            a["tokens"],
            a["useful_tokens"],
            e = b["expected"],
        );
        if a["recalled"].as_u64() < b["recalled"].as_u64() {
            worse.push(format!("{}: {} is lost", b["id"], a["missed"]));
        }
    }
    let mut kinds: Vec<&str> = Vec::new();
    for r in before.as_array().unwrap() {
        let k = r["kind"].as_str().unwrap();
        if !kinds.contains(&k) {
            kinds.push(k);
        }
    }
    for k in kinds.into_iter().map(Some).chain([None]) {
        let of = |rows: &Value, f: &str| sum(rows, k, f);
        println!(
            "  = {:<22} {}/{e} → {}/{e}  {:>6} ({:>4}) → {:>6} ({:>4})",
            k.unwrap_or("all"),
            of(before, "recalled"),
            of(after, "recalled"),
            of(before, "tokens"),
            of(before, "useful_tokens"),
            of(after, "tokens"),
            of(after, "useful_tokens"),
            e = of(before, "expected"),
        );
    }
    for w in &worse {
        println!("  REGRESSION {w}");
    }
    worse
}

#[test]
fn recall_does_not_fall_and_long_specs_gain() {
    let file = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/context-evaluation/baseline.json");
    let baseline: Value = serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap();
    let (after, digest) = measure_all();
    assert_eq!(
        baseline["fixture_digest"], digest,
        "another fixture needs a new baseline"
    );
    let before = &baseline["budgets"];
    let (old, new) = (&BUDGETS[0].to_string(), &BUDGETS[1].to_string());

    compare("Equal budget, 4000", &before["4000"], &after["4000"]);
    compare("Equal budget, 1500 (the old default)", &before[old], &after[old]);
    compare("Old default 1500 → new default 4000", &before[old], &after[new]);

    for (b, now) in BUDGETS.iter().map(|b| (b, &after[&b.to_string()])) {
        let then = &before[b.to_string()];
        assert!(
            sum(now, None, "recalled") >= sum(then, None, "recalled"),
            "recall fell at {b}"
        );
        assert!(
            sum(now, Some("long_prefix"), "recalled") > sum(then, Some("long_prefix"), "recalled"),
            "the end of a long spec is not found better at {b}"
        );
        for r in now.as_array().unwrap() {
            assert!(r["tokens"].as_u64().unwrap() <= *b as u64, "{r}");
        }
    }
}
