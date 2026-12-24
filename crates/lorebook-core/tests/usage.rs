//! What agents did with records: the rows, the counts and the order they give a context.

use lorebook_core::{
    Area, Ask, Config, DEFAULT_LESSONS, Edit, FEW_DELIVERIES, Filter, Fitting, Form, LeftOut, New, NewConflict, Reason,
    Signal, Store, UsageRun, Use, count, unix_of_at,
};

const RULES: &str = "## Mandatory rules\n\n- Never delete a store without a copy.\n\n## Work\n\n- The train lands one branch at a time.\n";

fn config() -> Config {
    Config::parse("[kinds.lesson]\nfolder = \"lessons\"\nkey = \"lesson-{number}\"\n").unwrap()
}

fn add(s: &mut Store, cfg: &Config, kind: &str, title: &str, short: &str) -> String {
    let new = New {
        kind: kind.into(),
        area: Some("train".into()),
        title: title.into(),
        short: short.into(),
        body: format!("{short}\n\nThe reasons of {title}."),
        author: "test".into(),
        at: "2026-01-01".into(),
        ..New::default()
    };
    s.add(cfg, new).unwrap().record.key
}

/// An area with a spec and `n` decisions that nothing but the area leads to.
fn store(n: usize) -> (Store, Config, Vec<String>) {
    let cfg = config();
    let mut s = Store::in_memory(&cfg).unwrap();
    s.add_area(Area {
        key: "train".into(),
        title: "Train".into(),
        position: 1,
        parent: None,
        paths: vec!["src/train/**".into()],
        about: String::new(),
    })
    .unwrap();
    s.add(
        &cfg,
        New {
            kind: "spec".into(),
            area: Some("train".into()),
            title: "Train".into(),
            body: RULES.into(),
            author: "test".into(),
            at: "2026-01-01".into(),
            ..New::default()
        },
    )
    .unwrap();
    let keys = (1..=n)
        .map(|i| {
            add(
                &mut s,
                &cfg,
                "decision",
                &format!("Choice {i}"),
                &format!("Take way {i}."),
            )
        })
        .collect();
    (s, cfg, keys)
}

fn uses(s: &Store, key: &str, runs: std::ops::Range<usize>, signal: Signal) -> Vec<Use> {
    let version = s.record(key).unwrap().version;
    runs.map(|i| Use {
        run: format!("run-{i}"),
        key: key.into(),
        version: version.clone(),
        signal,
        at: 1000 + i as i64,
        source: "test".into(),
        form: (signal == Signal::Delivered).then_some(Form::Short),
        note: String::new(),
    })
    .collect()
}

fn note(s: &mut Store, key: &str, delivered: usize, opened: usize) {
    let mut all = uses(s, key, 0..delivered, Signal::Delivered);
    all.extend(uses(s, key, 0..opened, Signal::Opened));
    s.note_uses(&all).unwrap();
}

fn area(decisions: usize, budget: usize) -> Ask {
    Ask {
        areas: vec!["train".into()],
        decisions,
        budget,
        ..Ask::default()
    }
}

fn chosen(s: &Store, ask: &Ask) -> Vec<String> {
    let c = s.context(ask).unwrap();
    assert_eq!(c.tokens, count(&c.render()));
    assert!(c.tokens <= c.budget);
    let mut keys: Vec<String> = Vec::new();
    for p in c.pieces.iter().filter(|p| p.reason == Reason::Decision) {
        if !keys.contains(&p.key) {
            keys.push(p.key.clone());
        }
    }
    keys
}

#[test]
fn a_signal_counts_once_for_a_run_and_a_version() {
    let (mut s, cfg, k) = store(1);
    let one = uses(&s, &k[0], 0..1, Signal::Delivered);
    assert!(s.note_uses(&one).is_err(), "nothing is observed yet");
    assert_eq!(s.usage_since().unwrap(), None);
    assert_eq!(s.start_usage(500).unwrap(), 500);
    assert_eq!(s.start_usage(900).unwrap(), 500, "it starts once");
    assert_eq!(s.note_uses(&one).unwrap(), 1);
    let mut again = one.clone();
    again[0].at = 9000;
    again[0].form = Some(Form::Full);
    assert_eq!(s.note_uses(&again).unwrap(), 0);
    let kept = s.uses_of(&k[0]).unwrap();
    assert_eq!(kept.len(), 1);
    assert_eq!((kept[0].at, kept[0].form), (1000, Some(Form::Full)));
    // Opened twice and applied is one useful run; a mention adds none.
    for signal in [Signal::Opened, Signal::Opened, Signal::Applied, Signal::Mentioned] {
        s.note_uses(&uses(&s, &k[0], 0..1, signal)).unwrap();
    }
    s.note_uses(&uses(&s, &k[0], 1..2, Signal::Delivered)).unwrap();
    s.note_uses(&uses(&s, &k[0], 1..2, Signal::Mentioned)).unwrap();
    // Opened by a run that did not get it: a sign, but no useful delivery.
    s.note_uses(&uses(&s, &k[0], 2..3, Signal::Opened)).unwrap();
    let c = s.usage_counts(None).unwrap().remove(0);
    assert_eq!(
        (c.delivered, c.opened, c.mentioned, c.applied, c.useful),
        (2, 2, 2, 1, 1)
    );
    assert_eq!(c.rank(), 2 * 1_000_000 / 4);
    assert_eq!((c.last_delivery, c.last_signal), (Some(1001), Some(1002)));
    assert_eq!(s.usage_counts(Some(1002)).unwrap()[0].delivered, 0);

    // A new version starts anew, and the old one keeps its counts.
    let old = s.record(&k[0]).unwrap().version;
    let edit = Edit {
        body: Some("Another text.".into()),
        author: "test".into(),
        at: "2026-02-01".into(),
        ..Edit::default()
    };
    s.edit(&cfg, &k[0], &old, edit).unwrap();
    s.note_uses(&uses(&s, &k[0], 0..1, Signal::Delivered)).unwrap();
    let counts = s.usage_counts(None).unwrap();
    assert_eq!(counts.len(), 2);
    assert_eq!(counts.iter().map(|c| c.delivered).sum::<usize>(), 3);
    // What the store does not have is no record.
    let mut ghost = one;
    ghost[0].key = "d-9999".into();
    assert_eq!(s.note_uses(&ghost).unwrap(), 0);
}

#[test]
fn a_run_with_no_agent_is_known_as_such() {
    let (mut s, _, _) = store(1);
    let run = UsageRun {
        run: "run-7".into(),
        role: "land".into(),
        agent: false,
        at: 7,
    };
    s.note_run(&run).unwrap();
    s.note_run(&UsageRun {
        agent: true,
        ..run.clone()
    })
    .unwrap();
    assert_eq!(s.usage_run("run-7").unwrap(), Some(run));
    assert!(s.uses_in("run-7").unwrap().is_empty());
}

#[test]
fn a_rebuild_keeps_what_was_observed_and_the_export_has_none_of_it() {
    let (mut s, cfg, k) = store(2);
    let before = s.export(&cfg).unwrap();
    s.start_usage(1).unwrap();
    note(&mut s, &k[0], 3, 1);
    assert_eq!(s.export(&cfg).unwrap(), before);
    let areas = s.areas().unwrap();
    let all = Filter {
        all: true,
        ..Filter::default()
    };
    let records = s.records(&all).unwrap();
    s.load(&cfg, &areas, &records).unwrap();
    let c = s.usage_counts(None).unwrap().remove(0);
    assert_eq!((c.key.as_str(), c.delivered, c.opened), (k[0].as_str(), 3, 1));
}

#[test]
fn equals_are_ordered_by_how_often_they_helped() {
    let (mut s, _, k) = store(8);
    // The newest first, while nothing is observed.
    assert_eq!(chosen(&s, &area(3, 0)), [&k[7], &k[6], &k[5]].map(Clone::clone));
    s.start_usage(1).unwrap();
    for key in &k {
        note(&mut s, key, FEW_DELIVERIES, 0);
    }
    assert_eq!(chosen(&s, &area(3, 0)), [&k[7], &k[6], &k[5]].map(Clone::clone));
    // 4 of 5 beats 5 of 20: often is not useful.
    note(&mut s, &k[0], 5, 4);
    note(&mut s, &k[1], 20, 5);
    let got = chosen(&s, &area(3, 0));
    assert_eq!(got, [&k[0], &k[1], &k[7]].map(Clone::clone));
}

#[test]
fn a_new_record_gets_one_place_among_its_equals() {
    let (mut s, _, k) = store(6);
    s.start_usage(1).unwrap();
    for key in &k[2..] {
        note(&mut s, key, 10, 10);
    }
    note(&mut s, &k[0], 4, 0);
    // The fewest deliveries, not the first key.
    let got = chosen(&s, &area(2, 0));
    assert_eq!(got.len(), 2);
    assert!(got.contains(&k[1]) && !got.contains(&k[0]), "{got:?}");
    // The same deliveries: the first key.
    note(&mut s, &k[1], 4, 0);
    assert!(chosen(&s, &area(2, 0)).contains(&k[0]));
    // At five nobody keeps a place for it.
    note(&mut s, &k[0], 5, 0);
    note(&mut s, &k[1], 5, 0);
    let got = chosen(&s, &area(2, 0));
    assert!(!got.contains(&k[0]) && !got.contains(&k[1]), "{got:?}");
}

#[test]
fn a_new_record_takes_no_place_of_a_closer_or_a_mandatory_one() {
    let (mut s, cfg, k) = store(5);
    let close = s
        .add(
            &cfg,
            New {
                kind: "decision".into(),
                area: Some("train".into()),
                title: "Rollback".into(),
                body: "Roll back with the saved snapshot.".into(),
                refs: vec!["src/train/rollback.rs".into()],
                author: "test".into(),
                at: "2026-01-01".into(),
                ..New::default()
            },
        )
        .unwrap()
        .record
        .key;
    s.start_usage(1).unwrap();
    note(&mut s, &close, 50, 0);
    for key in &k {
        note(&mut s, key, 6, 6);
    }
    let fresh = add(&mut s, &cfg, "decision", "Fresh", "A fresh choice.");
    let ask = Ask {
        paths: vec!["src/train/rollback.rs".into()],
        ..area(1, 0)
    };
    assert_eq!(chosen(&s, &ask), std::slice::from_ref(&close));
    let ask = Ask { decisions: 2, ..ask };
    assert_eq!(chosen(&s, &ask), [close, fresh]);
    // Only the mandatory part fits: the error and the rules are as they were.
    let e = s.context(&area(2, 1)).unwrap_err();
    let lorebook_core::Error::Budget { minimum, .. } = e else {
        panic!("{e}")
    };
    let c = s.context(&area(2, minimum)).unwrap();
    assert!(c.pieces.iter().all(|p| p.mandatory) && c.pieces.len() == 1);
    assert!(!c.records.iter().any(|r| r.key != "spec-train"));
}

#[test]
fn every_budget_holds_with_usage() {
    let (mut s, cfg, k) = store(12);
    s.start_usage(1).unwrap();
    for (i, key) in k.iter().enumerate() {
        note(&mut s, key, i, i / 2);
    }
    s.add_conflict(
        &cfg,
        NewConflict {
            a: k[11].clone(),
            b: k[10].clone(),
            reason: "They name two ways for one case.".into(),
            author: "test".into(),
            at: "2026-01-02".into(),
            ..NewConflict::default()
        },
    )
    .unwrap();
    let lorebook_core::Error::Budget { minimum, .. } = s.context(&area(6, 1)).unwrap_err() else {
        panic!()
    };
    for budget in minimum..minimum + 200 {
        let c = s.context(&area(6, budget)).unwrap();
        assert!(c.tokens <= budget && c.tokens == count(&c.render()));
        let there = |key: &str| c.pieces.iter().any(|p| p.key == key);
        if there(&k[11]) || there(&k[10]) {
            assert_eq!(c.conflicts.len(), 1, "budget {budget}");
        }
        for r in &c.records {
            assert!(c.pieces.iter().any(|p| p.key == r.key));
        }
        assert!(c.pieces.iter().any(|p| p.mandatory));
    }
}

#[test]
fn lessons_share_the_ranking_the_budget_and_the_kept_place() {
    let (mut s, cfg, _) = store(1);
    let l: Vec<String> = (1..=7)
        .map(|i| {
            add(
                &mut s,
                &cfg,
                "lesson",
                &format!("role: fix; case {i}"),
                &format!("Do step {i}."),
            )
        })
        .collect();
    let fit = |matched: &[(usize, usize)]| Ask {
        lessons: matched
            .iter()
            .map(|(i, n)| Fitting {
                key: l[*i].clone(),
                matched: *n,
            })
            .collect(),
        ..area(1, 0)
    };
    let lessons = |s: &Store, ask: &Ask| -> Vec<String> {
        let c = s.context(ask).unwrap();
        let of = c.pieces.iter().filter(|p| p.reason == Reason::Lesson);
        of.map(|p| p.key.clone()).collect()
    };
    let all: Vec<(usize, usize)> = (0..7).map(|i| (i, if i == 0 { 2 } else { 1 })).collect();
    let got = lessons(&s, &fit(&all));
    assert_eq!(got.len(), DEFAULT_LESSONS);
    assert_eq!(got[0], l[0], "more matched fields first");
    let c = s.context(&fit(&all)).unwrap();
    let out = |cause| c.omissions.iter().filter(|o| o.cause == cause).count();
    assert_eq!(out(LeftOut::Lessons), 2);
    assert!(
        c.render()
            .contains("\n## Lessons\nlesson-1#1 role: fix; case 1: Do step 1."),
        "{}",
        c.render()
    );
    assert!(c.records.iter().any(|r| r.key == l[0] && !r.full));

    s.start_usage(1).unwrap();
    for key in &l {
        note(&mut s, key, 10, 0);
    }
    note(&mut s, &l[1], 10, 9);
    assert_eq!(lessons(&s, &fit(&all))[..2], [l[0].clone(), l[1].clone()]);
    // Lessons alone need no area.
    let alone = Ask {
        areas: Vec::new(),
        lesson_places: 1,
        ..fit(&all)
    };
    assert_eq!(lessons(&s, &alone), [l[0].clone()]);
    let r = s.record(&l[0]).unwrap();
    s.retire(&l[0], &r.version).unwrap();
    assert_eq!(lessons(&s, &alone), [l[1].clone()]);
    assert!(unix_of_at("2026-01-01").is_some());
}
