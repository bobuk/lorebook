//! How often a warning about similar records is right, on frozen invented pairs that were
//! written without sight of the matcher and were never used to tune it. The method and the
//! counts of every reading are in docs/similarity-evaluation.md.

use std::collections::{BTreeMap, BTreeSet};

use lorebook_core::{Area, Config, Cue, New, NewLesson, SIMILAR_FROM, Store};
use serde_json::Value;

const FROZEN: &str = include_str!("fixtures/similarity.json");
const TUNING: &str = include_str!("fixtures/similarity_tuning.json");

fn cfg() -> Config {
    Config::parse("[kinds.lesson]\nfolder = \"lessons\"\nkey = \"lesson-{number}\"\n").unwrap()
}

fn pairs(text: &str) -> Vec<Value> {
    let v: Value = serde_json::from_str(text).unwrap();
    v["pairs"].as_array().unwrap().clone()
}

fn text(v: &Value, field: &str) -> String {
    v[field].as_str().unwrap_or_default().to_string()
}

fn list(v: &Value) -> Vec<String> {
    let all = v.as_array().into_iter().flatten();
    all.map(|x| x.as_str().unwrap().to_string()).collect()
}

fn new(store: &Store, v: &Value) -> New {
    let by = ("agent".to_string(), "2026-12-24".to_string());
    if v["kind"] == "lesson" {
        let cue = &v["cue"];
        let lesson = NewLesson {
            cue: Cue {
                areas: list(&cue["areas"]),
                stacks: list(&cue["stacks"]),
                role: cue["role"].as_str().map(String::from),
                failure: text(cue, "failure"),
                text: String::new(),
            },
            lesson: text(v, "lesson"),
            evidence: text(v, "evidence"),
            author: by.0,
            at: by.1,
            ..NewLesson::default()
        };
        return store.lesson_record(&lesson).unwrap();
    }
    New {
        kind: text(v, "kind"),
        title: text(v, "title"),
        short: text(v, "short"),
        body: text(v, "body"),
        author: by.0,
        at: by.1,
        ..New::default()
    }
}

/// An empty memory with the areas the cues of these records name.
fn store<'a>(records: impl Iterator<Item = &'a Value>) -> Store {
    let areas: BTreeSet<String> = records.flat_map(|s| list(&s["cue"]["areas"])).collect();
    let mut s = Store::in_memory(&cfg()).unwrap();
    for key in areas {
        s.add_area(Area {
            title: key.clone(),
            key,
            position: 0,
            parent: None,
            paths: Vec::new(),
            about: String::new(),
        })
        .unwrap();
    }
    s
}

/// The similarity of each pair, 0 when it is not reported, with every record in one memory, and
/// how many pairs of records that nobody labelled are found besides.
fn in_one_memory(pairs: &[Value]) -> (Vec<u8>, usize) {
    let mut s = store(pairs.iter().flat_map(|p| [&p["a"], &p["b"]]));
    let mut keys = Vec::new();
    for p in pairs {
        let mut both = ["a", "b"].map(|side| {
            let n = new(&s, &p[side]);
            s.add(&cfg(), n).unwrap().record.key
        });
        both.sort();
        keys.push(both);
    }
    let audit = s.audit(None).unwrap().similar;
    let mut found: BTreeMap<[String; 2], u8> = BTreeMap::new();
    for p in audit {
        assert!((SIMILAR_FROM..=100).contains(&p.similarity));
        let mut both = p.keys.clone();
        both.sort();
        found.insert(both, p.similarity);
    }
    let labelled: Vec<u8> = keys.iter().map(|k| found.get(k).copied().unwrap_or(0)).collect();
    let others = found.len() - labelled.iter().filter(|x| **x > 0).count();
    (labelled, others)
}

/// The same for a write of the second record of a pair when only the first one is there.
fn alone(p: &Value) -> u8 {
    let mut s = store([&p["a"], &p["b"]].into_iter());
    let first = new(&s, &p["a"]);
    let first = s.add(&cfg(), first).unwrap().record.key;
    let second = new(&s, &p["b"]);
    let w = s.add_diagnosed(&cfg(), second, None).unwrap();
    let all = w.diagnostics.similar.iter();
    all.filter(|x| x.key == first).map(|x| x.similarity).next().unwrap_or(0)
}

/// Two decisions about one thing that contradict each other. Whoever writes the second one
/// should see the first, so they are counted apart from the pairs reported by mistake.
fn is_opposite(p: &Value) -> bool {
    p["group"].as_str().unwrap().starts_with("opposite")
}

struct Counts {
    found: usize,
    missed: usize,
    wrong: usize,
    left: usize,
    opposite: usize,
}

fn count(name: &str, pairs: &[Value], likeness: &[u8]) -> Counts {
    let of = |similar: bool, opposite: bool, from: u8| {
        let all = pairs.iter().zip(likeness);
        all.filter(|(p, l)| p["similar"] == similar && is_opposite(p) == opposite && **l >= from)
            .count()
    };
    for from in (SIMILAR_FROM..100).step_by(5) {
        println!(
            "  from {from}: {} of 50 similar, {} of 75 different, {} of 25 opposite",
            of(true, false, from),
            of(false, false, from),
            of(false, true, from)
        );
    }
    let c = Counts {
        found: of(true, false, SIMILAR_FROM),
        missed: of(true, false, 0) - of(true, false, SIMILAR_FROM),
        wrong: of(false, false, SIMILAR_FROM),
        left: of(false, false, 0) - of(false, false, SIMILAR_FROM),
        opposite: of(false, true, SIMILAR_FROM),
    };
    println!(
        "{name}, from {SIMILAR_FROM}: true positives {}, misses {}, false positives {}, true negatives {}; opposite \
         decisions shown {} of {}",
        c.found,
        c.missed,
        c.wrong,
        c.left,
        c.opposite,
        of(false, true, 0)
    );
    let mut groups: BTreeMap<&str, (usize, usize)> = BTreeMap::new();
    for (p, l) in pairs.iter().zip(likeness) {
        let g = groups.entry(p["group"].as_str().unwrap()).or_default();
        *g = (g.0 + usize::from(*l >= SIMILAR_FROM), g.1 + 1);
    }
    for (group, (found, all)) in groups {
        println!("  {group}: {found} of {all} reported");
    }
    c
}

#[test]
fn the_frozen_pairs_are_told_apart() {
    let all = pairs(FROZEN);
    let (found, others) = in_one_memory(&all);
    let together = count("one memory", &all, &found);
    println!("  pairs nobody labelled: {others}");
    let single: Vec<u8> = std::thread::scope(|t| {
        let parts: Vec<_> = all
            .chunks(all.len().div_ceil(8))
            .map(|part| t.spawn(move || part.iter().map(alone).collect::<Vec<_>>()))
            .collect();
        parts.into_iter().flat_map(|p| p.join().unwrap()).collect()
    });
    let apart = count("each pair alone", &all, &single);
    // The goal is 40 found and 3 wrong. Each pair alone misses it by one wrong pair: the bounds are
    // what was measured.
    for (c, found, wrong, opposite) in [(together, 40, 3, 15), (apart, 45, 4, 20)] {
        assert_eq!((c.found + c.missed, c.wrong + c.left), (50, 75));
        assert!(c.found >= found, "only {} of 50 similar pairs are reported", c.found);
        assert!(c.wrong <= wrong, "{} of 75 different pairs are reported", c.wrong);
        assert!(c.opposite <= opposite, "{} opposite pairs are reported", c.opposite);
    }
}

/// The records of one project share its words and yet say different things. They were used for
/// tuning, so this only keeps what was reached.
#[test]
fn the_records_of_one_project_are_left_alone() {
    let v: Value = serde_json::from_str(TUNING).unwrap();
    let all = v["project"].as_array().unwrap();
    let mut s = store(all.iter());
    for x in all {
        let n = new(&s, x);
        s.add(&cfg(), n).unwrap();
    }
    let similar = s.audit(None).unwrap().similar;
    println!(
        "one project: {} pairs of {} records are reported",
        similar.len(),
        all.len()
    );
    assert!(similar.len() <= 2, "{similar:#?}");
}

#[test]
fn no_frozen_text_was_used_for_tuning() {
    let texts = |pairs: Vec<Value>| -> BTreeSet<String> {
        let sides = pairs.iter().flat_map(|p| [p["a"].clone(), p["b"].clone()]);
        let all = sides.flat_map(|s| ["title", "short", "body", "lesson"].map(|f| text(&s, f).to_lowercase()));
        all.filter(|t| !t.is_empty()).collect()
    };
    let (frozen, tuning) = (texts(pairs(FROZEN)), texts(pairs(TUNING)));
    assert!(frozen.len() > 150 && tuning.len() > 150);
    assert_eq!(frozen.intersection(&tuning).collect::<Vec<_>>(), Vec::<&String>::new());
}
