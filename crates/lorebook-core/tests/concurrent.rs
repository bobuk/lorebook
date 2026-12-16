//! Writers in parallel on one store file: every write lands, numbers are taken in turn.

use std::path::Path;
use std::sync::{Arc, Barrier};

use lorebook_core::*;

const WRITERS: usize = 8;
const EACH: usize = 5;

fn cfg() -> Config {
    let mut c = Config::parse("").unwrap();
    c.kinds.extend(cm_kinds());
    c
}

fn area(s: &mut Store) {
    s.add_area(Area {
        key: "train".into(),
        title: "Train".into(),
        position: 0,
        parent: None,
        paths: Vec::new(),
        about: String::new(),
    })
    .unwrap();
}

fn numbers(path: &Path, kind: &str) -> Vec<i64> {
    let s = Store::open(path, &cfg()).unwrap();
    let mut n: Vec<i64> = s
        .records(&Filter {
            kind: Some(kind.into()),
            all: true,
            ..Filter::default()
        })
        .unwrap()
        .into_iter()
        .filter_map(|r| r.number)
        .collect();
    n.sort();
    n
}

#[test]
fn parallel_writers_get_every_number_once() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    area(&mut Store::open(&path, &cfg()).unwrap());
    Store::open(&path, &cfg())
        .unwrap()
        .set_number_floor(LESSON, 35)
        .unwrap();
    let start = Arc::new(Barrier::new(WRITERS));
    let threads: Vec<_> = (0..WRITERS)
        .map(|w| {
            let (path, start) = (path.clone(), start.clone());
            std::thread::spawn(move || {
                let c = cfg();
                let mut s = Store::open(&path, &c).unwrap();
                start.wait();
                for i in 0..EACH {
                    s.add(
                        &c,
                        New {
                            kind: "decision".into(),
                            area: Some("train".into()),
                            title: format!("Writer {w} decision {i}"),
                            body: format!("Decision {i} of writer {w}."),
                            author: "agent".into(),
                            at: "2026-12-16".into(),
                            ..New::default()
                        },
                    )
                    .unwrap();
                    s.write_lesson(
                        &c,
                        &NewLesson {
                            cue: Cue {
                                failure: format!("writer{w}.case{i}"),
                                ..Cue::default()
                            },
                            lesson: format!("Lesson {i} of writer {w}."),
                            evidence: "a test".into(),
                            author: "foreman".into(),
                            human: false,
                            at: "2026-12-16".into(),
                        },
                    )
                    .unwrap();
                }
            })
        })
        .collect();
    for t in threads {
        t.join().unwrap();
    }
    let all = (WRITERS * EACH) as i64;
    assert_eq!(numbers(&path, "decision"), (1..=all).collect::<Vec<_>>());
    assert_eq!(numbers(&path, LESSON), (36..36 + all).collect::<Vec<_>>());
}

#[test]
fn parallel_edits_on_one_base_let_one_through() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    let c = cfg();
    let base = {
        let mut s = Store::open(&path, &c).unwrap();
        area(&mut s);
        s.add(
            &c,
            New {
                kind: "decision".into(),
                area: Some("train".into()),
                title: "Deploy only from main".into(),
                body: "No deploys from branches.".into(),
                at: "2026-12-16".into(),
                ..New::default()
            },
        )
        .unwrap()
        .record
        .version
    };
    let start = Arc::new(Barrier::new(WRITERS));
    let threads: Vec<_> = (0..WRITERS)
        .map(|w| {
            let (path, start, base) = (path.clone(), start.clone(), base.clone());
            std::thread::spawn(move || {
                let c = cfg();
                let mut s = Store::open(&path, &c).unwrap();
                start.wait();
                let e = Edit {
                    body: Some(format!("No deploys from branches, says writer {w}.")),
                    ..Edit::default()
                };
                match s.edit(&c, "d-0001", &base, e) {
                    Ok(_) => true,
                    Err(Error::Stale { .. }) => false,
                    Err(other) => panic!("writer {w}: {other}"),
                }
            })
        })
        .collect();
    let through = threads.into_iter().map(|t| t.join().unwrap()).filter(|ok| *ok).count();
    assert_eq!(through, 1);
}
