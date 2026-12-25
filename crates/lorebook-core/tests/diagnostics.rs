//! Diagnostics of writes and of whole memories: similar records and cues that never come.

use std::path::Path;

use lorebook_core::*;

const CFG: &str = r#"
[kinds.lesson]
folder = "lessons"
key = "lesson-{number}"

[kinds.journal]
folder = "journal"
key = "journal-{slug}"
export = false
"#;

fn cfg() -> Config {
    Config::parse(CFG).unwrap()
}

fn with_areas(mut s: Store) -> Store {
    for key in ["shop", "kiosk"] {
        s.add_area(Area {
            key: key.into(),
            title: key.into(),
            position: 0,
            parent: None,
            paths: Vec::new(),
            about: String::new(),
        })
        .unwrap();
    }
    s
}

fn store() -> Store {
    with_areas(Store::in_memory(&cfg()).unwrap())
}

fn new(kind: &str, title: &str, body: &str) -> New {
    New {
        kind: kind.into(),
        title: title.into(),
        body: body.into(),
        author: "agent".into(),
        at: "2026-12-24".into(),
        ..New::default()
    }
}

const BACKUP: (&str, &str) = (
    "The order database is backed up every hour",
    "Each hour a job copies the order database, because losing a day of orders is too much.",
);
const BACKUP_AGAIN: (&str, &str) = (
    "Back up the order database hourly",
    "A job copies the order database every hour, because losing a day of orders is too much.",
);
const BACKUP_RU: (&str, &str) = (
    "Резервная копия базы заказов каждый час",
    "Каждый час задание копирует базу заказов: потерять заказы за день слишком дорого.",
);
const COLOUR: (&str, &str) = ("The kiosk has a green button", "Green is seen best in the dark hall.");

fn add(s: &mut Store, (title, body): (&str, &str)) -> Written {
    s.add_diagnosed(&cfg(), new("decision", title, body), None).unwrap()
}

fn found(w: &Written) -> Vec<&str> {
    w.diagnostics.similar.iter().map(|x| x.key.as_str()).collect()
}

fn body(text: &str) -> Edit {
    Edit {
        body: Some(text.into()),
        author: "agent".into(),
        at: "2026-12-25".into(),
        ..Edit::default()
    }
}

fn list(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| s.to_string()).collect()
}

fn lesson(cue: Cue, text: &str) -> NewLesson {
    NewLesson {
        cue,
        lesson: text.into(),
        evidence: "build 12".into(),
        author: "agent".into(),
        human: false,
        at: "2026-12-24".into(),
    }
}

fn cue(role: Option<&str>, failure: &str, areas: &[&str], stacks: &[&str]) -> Cue {
    Cue {
        role: role.map(String::from),
        failure: failure.into(),
        areas: list(areas),
        stacks: list(stacks),
        text: String::new(),
    }
}

/// Two combinations; the areas of the first and the stacks of both are open.
const HOST: &str = r#"{"combinations": [
    {"role": ["fix", "build"], "failure": ["test.failed", "lint.failed"]},
    {"role": ["review"], "failure": ["review.blocked"], "areas": ["shop"]},
    {"role": ["plan"], "failure": [], "areas": ["shop", "kiosk"]}
]}"#;

fn host() -> CueSpace {
    CueSpace::parse(HOST).unwrap()
}

#[test]
fn a_write_names_the_similar_record_and_is_saved_once() {
    let mut s = store();
    let first = add(&mut s, BACKUP);
    assert_eq!(first.diagnostics, Diagnostics::default());
    add(&mut s, COLOUR);
    let w = add(&mut s, BACKUP_AGAIN);
    assert_eq!((w.key.as_str(), w.saved, found(&w)), ("d-0003", true, vec!["d-0001"]));
    assert_eq!(w.version, s.record("d-0003").unwrap().version);
    let x = &w.diagnostics.similar[0];
    assert_eq!(x.title, BACKUP.0);
    assert!((SIMILAR_FROM..=100).contains(&x.similarity), "{x:?}");
    assert!(x.matches.iter().any(|m| m == "database"), "{x:?}");
    assert_eq!(
        x.advice,
        "either the same is said again, or the two contradict each other. The same: keep one, amend d-0001 and retire \
         d-0003, or let d-0003 replace d-0001. A contradiction: settle which one holds and let it replace the other, or \
         link them as a conflict. Neither: leave both"
    );
    assert_eq!(s.records(&Filter::default()).unwrap().len(), 3);
    assert_eq!(s.versions("d-0003").unwrap().len(), 1);
    assert_eq!(
        s.record("d-0001").unwrap(),
        first.change.record,
        "the earlier record stays"
    );
}

#[test]
fn an_edit_is_compared_as_it_is_after_the_edit() {
    let mut s = store();
    add(&mut s, BACKUP);
    let w = add(&mut s, COLOUR);
    assert!(found(&w).is_empty());
    let c = cfg();
    let e = Edit {
        title: Some(BACKUP_AGAIN.0.into()),
        ..body(BACKUP_AGAIN.1)
    };
    let to_same = s.edit_diagnosed(&c, &w.key, &w.version, e.clone(), None).unwrap();
    assert_eq!((to_same.saved, found(&to_same)), (true, vec!["d-0001"]), "never itself");
    // The earlier version of a record is history and is met by nobody.
    let third = add(
        &mut s,
        (
            "The button of the kiosk is green",
            "In the dark hall green is seen best.",
        ),
    );
    assert!(found(&third).is_empty(), "{third:?}");
    let same = s.edit_diagnosed(&c, &w.key, &to_same.version, e.clone(), None).unwrap();
    assert_eq!(
        (same.saved, same.version.as_str(), found(&same)),
        (false, to_same.version.as_str(), vec!["d-0001"])
    );
    assert_eq!(s.versions(&w.key).unwrap().len(), 2, "an unchanged edit saves nothing");
    assert!(matches!(
        s.edit_diagnosed(&c, &w.key, &w.version, e, None),
        Err(Error::Stale { .. })
    ));
    assert_eq!(s.versions(&w.key).unwrap().len(), 2);
}

#[test]
fn replaced_and_retired_records_do_not_count() {
    let mut s = store();
    let old = add(&mut s, BACKUP);
    let w = s
        .add_diagnosed(
            &cfg(),
            New {
                replaces: vec![old.key.clone()],
                ..new("decision", BACKUP_AGAIN.0, BACKUP_AGAIN.1)
            },
            None,
        )
        .unwrap();
    assert!(found(&w).is_empty(), "the target of the replacement: {w:?}");
    let next = add(&mut s, BACKUP);
    assert_eq!(found(&next), [w.key.as_str()], "only the active one");
    s.retire(&w.key, &w.version).unwrap();
    s.retire(&next.key, &next.version).unwrap();
    assert!(found(&add(&mut s, BACKUP)).is_empty());
    assert!(s.audit(None).unwrap().similar.is_empty());
}

#[test]
fn a_spec_may_say_what_its_decisions_say() {
    let mut s = store();
    let spec = New {
        area: Some("shop".into()),
        ..new("spec", BACKUP.0, BACKUP.1)
    };
    s.add(&cfg(), spec).unwrap();
    let w = add(&mut s, BACKUP);
    assert!(found(&w).is_empty(), "{:?}", found(&w));
    assert_eq!(s.audit(None).unwrap().warnings(), 0);
    // Two decisions are compared as before.
    assert_eq!(found(&add(&mut s, BACKUP_AGAIN)), [w.change.record.key]);
}

#[test]
fn many_matches_are_all_there_in_a_stable_order() {
    let mut s = store();
    for n in 0..12 {
        add(&mut s, (BACKUP.0, &format!("{} Job {n}.", BACKUP.1)));
    }
    let w = add(&mut s, BACKUP);
    let all = &w.diagnostics.similar;
    assert_eq!(all.len(), 12, "more than a search shows");
    let order: Vec<_> = all
        .iter()
        .map(|x| (std::cmp::Reverse(x.similarity), x.key.clone()))
        .collect();
    assert!(order.is_sorted(), "{order:?}");
}

#[test]
fn both_languages_meet_whichever_came_first() {
    let mut s = store();
    add(&mut s, BACKUP);
    let ru = add(&mut s, BACKUP_RU);
    assert_eq!(found(&ru), ["d-0001"]);
    assert!(ru.diagnostics.similar[0].matches.iter().any(|m| m.contains(" = ")));
    let mut s = store();
    add(&mut s, BACKUP_RU);
    assert_eq!(found(&add(&mut s, BACKUP)), ["d-0001"], "Russian first");
}

#[test]
fn records_that_are_only_a_title_are_compared_too() {
    let mut s = store();
    add(&mut s, (BACKUP.0, ""));
    let w = add(&mut s, (BACKUP.0, ""));
    assert_eq!(found(&w), ["d-0001"]);
    assert_eq!(s.audit(None).unwrap().similar.len(), 1);
}

#[test]
fn lessons_are_compared_by_what_they_tell_to_do() {
    let mut s = store();
    let c = cfg();
    let one = cue(Some("fix"), "test.failed", &["shop"], &["rust"]);
    let run = "Run the failing test alone before you read the whole log.";
    s.write_lesson_diagnosed(&c, &lesson(one.clone(), run), None).unwrap();
    let other = lesson(one, "Ask for a free port when a test starts a server.");
    let w = s.write_lesson_diagnosed(&c, &other, None).unwrap();
    assert!(found(&w).is_empty(), "one cue is not enough: {w:?}");
    let two = cue(None, "", &[], &["swift"]);
    let w = s
        .write_lesson_diagnosed(
            &c,
            &lesson(two, "Before you read the log, run the failing test alone."),
            None,
        )
        .unwrap();
    assert_eq!(found(&w), ["lesson-1"], "another cue does not hide it");
    // A lesson written by hand: its title is the cue.
    let title = "When the nightly build of the shop is red";
    s.add_diagnosed(&c, new("lesson", title, "Look at the disk first."), None)
        .unwrap();
    let w = s
        .add_diagnosed(&c, new("lesson", title, "Tell the baker about the delay."), None)
        .unwrap();
    assert!(found(&w).is_empty(), "{w:?}");
}

#[test]
fn the_calls_without_diagnostics_write_the_same() {
    let (mut old, mut new_) = (store(), store());
    let c = cfg();
    let l = lesson(cue(Some("fix"), "", &["shop"], &[]), "Read the log first.");
    let l2 = lesson(cue(Some("build"), "", &["kiosk"], &[]), "Read the log first.");
    let r = old.add(&c, new("decision", BACKUP.0, BACKUP.1)).unwrap().record;
    old.edit(&c, &r.key, &r.version, body("Other.")).unwrap();
    let r = old.write_lesson(&c, &l).unwrap();
    old.rewrite_lesson(&c, &r.key, &r.version, &l2).unwrap();

    let w = new_
        .add_diagnosed(&c, new("decision", BACKUP.0, BACKUP.1), None)
        .unwrap();
    new_.edit_diagnosed(&c, &w.key, &w.version, body("Other."), None)
        .unwrap();
    let w = new_.write_lesson_diagnosed(&c, &l, Some(&host())).unwrap();
    new_.rewrite_lesson_diagnosed(&c, &w.key, &w.version, &l2, Some(&host()))
        .unwrap();
    assert_eq!(old.export(&c).unwrap(), new_.export(&c).unwrap());
}

fn status(c: Cue) -> CueReport {
    let mut s = store();
    let w = s
        .write_lesson_diagnosed(&cfg(), &lesson(c, "Read the log first."), Some(&host()))
        .unwrap();
    w.diagnostics.cue.unwrap()
}

#[test]
fn a_cue_is_reachable_by_one_whole_combination() {
    for c in [
        cue(Some("fix"), "test.failed", &[], &[]),
        cue(Some(" FIX "), "Test.Failed", &[], &[]),
        cue(Some("review"), "", &["kiosk", "shop"], &[]),
        cue(Some("build"), "", &["kiosk"], &["cobol"]),
        cue(None, "", &[], &["anything"]),
        cue(Some("plan"), "", &["kiosk"], &[]),
    ] {
        let r = status(c.clone());
        assert_eq!((r.status, r.failed.len()), (CueStatus::Reachable, 0), "{c:?} {r:?}");
    }
}

#[test]
fn a_cue_that_never_comes_says_which_condition_and_what_is_allowed() {
    let r = status(cue(Some("baker"), "test.failed", &[], &[]));
    assert_eq!(r.status, CueStatus::Unreachable);
    assert_eq!(
        r.failed,
        [FailedCondition {
            field: CueField::Role,
            values: list(&["baker"]),
            allowed: list(&["fix", "build"]),
            with: vec![CueField::Failure],
            change: 1,
            occurs: false,
        }]
    );
    assert_eq!(
        r.reason,
        "the lesson never applies: role «baker» never occurs (allowed: fix, build)"
    );

    // Each value occurs, but never together: either one can be changed.
    let r = status(cue(Some("review"), "test.failed", &[], &[]));
    let ways: Vec<_> = r
        .failed
        .iter()
        .map(|f| (f.field, f.allowed.clone(), f.occurs, f.change))
        .collect();
    assert_eq!(
        ways,
        [
            (CueField::Role, list(&["fix", "build"]), true, 1),
            (CueField::Failure, list(&["review.blocked"]), true, 2),
        ]
    );
    assert!(
        r.reason
            .contains("role «review» does not occur with failure «test.failed»")
    );

    // A role that never has a failure.
    let r = status(cue(Some("plan"), "", &["kiosk"], &[]));
    assert_eq!(r.status, CueStatus::Reachable);
    let only = CueSpace::parse(r#"{"combinations": [{"role": ["plan"], "failure": []}]}"#).unwrap();
    let mut s = store();
    let l = lesson(cue(Some("plan"), "test.failed", &[], &[]), "Read the log first.");
    let w = s.write_lesson_diagnosed(&cfg(), &l, Some(&only)).unwrap();
    let r = w.diagnostics.cue.unwrap();
    assert!(r.failed[0].allowed.is_empty());
    assert!(r.reason.ends_with("(leave failure out)"), "{}", r.reason);

    // Values that belong together are changed together.
    let pairs =
        CueSpace::parse(r#"{"combinations": [{"role": ["a"], "failure": ["x"]}, {"role": ["b"], "failure": ["y"]}]}"#)
            .unwrap();
    let l = lesson(cue(Some("c"), "z", &[], &[]), "Read the log first.");
    let w = s.write_lesson_diagnosed(&cfg(), &l, Some(&pairs)).unwrap();
    let r = w.diagnostics.cue.unwrap();
    let ways: Vec<_> = r.failed.iter().map(|f| (f.change, f.allowed[0].as_str())).collect();
    assert_eq!(ways, [(1, "a"), (1, "x"), (2, "b"), (2, "y")]);
}

#[test]
fn reachable_means_that_the_lesson_can_be_chosen() {
    let host = host();
    for c in [
        cue(Some("fix"), "test.failed", &["kiosk"], &[]),
        cue(Some("review"), "review.blocked", &["kiosk"], &[]),
        cue(Some("review"), "review.blocked", &["shop"], &["rust"]),
        cue(Some("plan"), "test.failed", &[], &[]),
    ] {
        let fits = ["fix", "build", "review", "plan"].iter().any(|role| {
            ["test.failed", "lint.failed", "review.blocked", ""]
                .iter()
                .any(|failure| {
                    ["shop", "kiosk"].iter().any(|area| {
                        let known = match *role {
                            "review" => *failure == "review.blocked" && *area == "shop",
                            "plan" => failure.is_empty(),
                            _ => failure.ends_with(".failed"),
                        };
                        let work = Work {
                            role: Some(role.to_string()),
                            failure: Some(failure.to_string()).filter(|f| !f.is_empty()),
                            areas: list(&[area]),
                            stacks: list(&["rust"]),
                        };
                        known && score(&c, &work).is_some()
                    })
                })
        });
        assert_eq!(host.reaches(&c), fits, "{c:?}");
    }
}

#[test]
fn without_a_description_and_for_free_text_nothing_is_warned() {
    let mut s = store();
    let c = cfg();
    let w = s
        .write_lesson_diagnosed(&c, &lesson(cue(Some("baker"), "", &[], &[]), "Read the log."), None)
        .unwrap();
    assert_eq!(w.diagnostics.warnings(), 0);
    assert_eq!(w.diagnostics.cue.unwrap().status, CueStatus::Unchecked);
    let mut n = new("lesson", "When the oven is cold", "Heat it first.");
    n.extra
        .insert("cue_text".into(), toml::Value::String("the oven is cold".into()));
    for (n, cues) in [
        (n, Some(host())),
        (new("lesson", "When it rains", "Close the roof."), None),
    ] {
        let w = s.add_diagnosed(&c, n, cues.as_ref()).unwrap();
        assert_eq!(w.diagnostics.warnings(), 0);
        assert_eq!(w.diagnostics.cue.unwrap().status, CueStatus::LegacyText);
    }
    assert!(add(&mut s, COLOUR).diagnostics.cue.is_none());
}

#[test]
fn a_description_that_cannot_be_meant_is_refused_before_the_write() {
    for bad in [
        "",
        "[]",
        "{}",
        r#"{"combinations": []}"#,
        r#"{"combinations": [{"rolle": ["fix"]}]}"#,
        r#"{"combinations": [{"role": "fix"}]}"#,
        r#"{"combinations": [{"role": [" "]}]}"#,
        r#"{"combinations": [{"stacks": ["*"]}]}"#,
    ] {
        assert!(matches!(CueSpace::parse(bad), Err(Error::Rule(_))), "{bad}");
    }
    assert!(
        CueSpace::parse(r#"{"combinations": [{}]}"#)
            .unwrap()
            .reaches(&cue(Some("x"), "y", &[], &[]))
    );
    let mut s = store();
    let l = lesson(cue(Some("fix"), "", &[], &[]), "Read the log.");
    assert!(
        s.write_lesson_diagnosed(&cfg(), &l, Some(&CueSpace::default()))
            .is_err()
    );
    assert!(s.audit(Some(&CueSpace::default())).is_err());
    assert!(s.records(&Filter::default()).unwrap().is_empty());
}

#[test]
fn missing_fields_and_unknown_areas_stay_errors() {
    let mut s = store();
    let c = cfg();
    let good = lesson(cue(Some("fix"), "", &[], &[]), "Read the log.");
    let no_cue = lesson(Cue::default(), "Read the log.");
    let no_text = lesson(good.cue.clone(), " ");
    let no_evidence = NewLesson {
        evidence: String::new(),
        ..good.clone()
    };
    for l in [no_cue, no_text, no_evidence] {
        assert!(matches!(
            s.write_lesson_diagnosed(&c, &l, Some(&host())),
            Err(Error::Rule(_))
        ));
    }
    let nowhere = lesson(cue(None, "", &["shop", "attic"], &[]), "Read the log.");
    assert!(matches!(
        s.write_lesson_diagnosed(&c, &nowhere, Some(&host())),
        Err(Error::NotFound(_))
    ));
    let w = s.write_lesson_diagnosed(&c, &good, None).unwrap();
    assert!(matches!(
        s.rewrite_lesson_diagnosed(&c, &w.key, &w.version, &nowhere, None),
        Err(Error::NotFound(_))
    ));
    assert!(matches!(
        s.rewrite_lesson_diagnosed(&c, &w.key, "v-old", &good, None),
        Err(Error::Stale { .. })
    ));
    assert_eq!(s.versions(&w.key).unwrap().len(), 1);
}

#[test]
fn another_description_changes_the_result_and_not_the_lesson() {
    let mut s = store();
    let c = cfg();
    let l = lesson(cue(Some("review"), "", &["shop"], &[]), "Read the log.");
    let w = s.write_lesson_diagnosed(&c, &l, None).unwrap();
    let before = (s.versions(&w.key).unwrap(), s.export(&c).unwrap());
    let of = |text: Option<&str>| {
        let cues = text.map(|t| CueSpace::parse(t).unwrap());
        s.audit(cues.as_ref()).unwrap().cues[0].status
    };
    assert_eq!(of(None), CueStatus::Unchecked);
    assert_eq!(of(Some(HOST)), CueStatus::Reachable);
    assert_eq!(
        of(Some(r#"{"combinations": [{"role": ["fix"]}]}"#)),
        CueStatus::Unreachable
    );
    assert_eq!((s.versions(&w.key).unwrap(), s.export(&c).unwrap()), before);
}

fn write(s: &mut Store, root: &Path) {
    let files = s.export(&cfg()).unwrap();
    s.write_export(root, &files).unwrap();
}

fn audited(root: &Path) -> Checked {
    let co = Checkout::open(root.parent().unwrap(), &cfg());
    check_diagnosed(&cfg(), root, &co, None, Some(&host())).unwrap()
}

/// A memory with similar records, lessons of every status and records of no interest.
fn mixed() -> Store {
    let mut s = store();
    let c = cfg();
    for r in [BACKUP, COLOUR, BACKUP_AGAIN, BACKUP_RU] {
        add(&mut s, r);
    }
    for l in [
        lesson(cue(Some("fix"), "test.failed", &[], &[]), "Run the failing test alone."),
        lesson(
            cue(Some("baker"), "", &[], &[]),
            "Heat the oven before the dough is ready.",
        ),
    ] {
        s.write_lesson(&c, &l).unwrap();
    }
    s.add(&c, new("lesson", "When it rains", "Close the roof.")).unwrap();
    s
}

#[test]
fn the_export_and_the_host_audit_alike_and_as_the_writes_did() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join(".lorebook");
    let mut s = mixed();
    write(&mut s, &root);
    let host_audit = s.audit(Some(&host())).unwrap();
    let export = audited(&root);
    assert!(export.findings.is_empty(), "{:?}", export.findings);
    assert_eq!(export.audit, host_audit);
    let pairs: Vec<_> = host_audit.similar.iter().map(|p| p.keys.clone()).collect();
    let mut sorted = pairs.clone();
    sorted.sort();
    assert_eq!(
        sorted,
        [["d-0001", "d-0003"], ["d-0001", "d-0004"], ["d-0003", "d-0004"]],
        "each pair once"
    );
    let statuses: Vec<_> = host_audit.cues.iter().map(|x| (x.key.as_str(), x.status)).collect();
    assert_eq!(
        statuses,
        [
            ("lesson-1", CueStatus::Reachable),
            ("lesson-2", CueStatus::Unreachable),
            ("lesson-3", CueStatus::LegacyText)
        ]
    );
    assert_eq!(host_audit.warnings(), 4);
    // An edit that changes nothing sees what the audit sees.
    for p in &host_audit.similar {
        for (key, other) in [(&p.keys[0], &p.keys[1]), (&p.keys[1], &p.keys[0])] {
            let v = s.record(key).unwrap().version;
            let w = s.edit_diagnosed(&cfg(), key, &v, Edit::default(), None).unwrap();
            let x = w.diagnostics.similar.iter().find(|x| x.key == *other).unwrap();
            assert_eq!((x.similarity, &x.matches), (p.similarity, &p.matches));
        }
    }
    // The old check says what it said.
    let co = Checkout::open(d.path(), &cfg());
    assert_eq!(check_in(&cfg(), &root, &co, None).unwrap(), export.findings);
}

#[test]
fn a_broken_export_is_audited_as_far_as_it_can_be_read() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join(".lorebook");
    let mut s = mixed();
    write(&mut s, &root);
    let whole = audited(&root);
    let at = root.join("decisions/d-0002.md");
    let text = std::fs::read_to_string(&at).unwrap();
    std::fs::write(&at, text.replace("Green is", "Red is")).unwrap();
    // The same record twice, once in the wrong place, and a file nobody can read.
    let first = std::fs::read_to_string(root.join("decisions/d-0001.md")).unwrap();
    std::fs::write(root.join("decisions/d-0009.md"), first).unwrap();
    std::fs::write(root.join("decisions/d-0010.md"), "nothing").unwrap();
    let broken = audited(&root);
    let rules: Vec<&str> = broken.findings.iter().map(|f| f.rule.as_str()).collect();
    for rule in ["edited_outside", "wrong_place", "unreadable", "duplicate_key"] {
        assert!(rules.contains(&rule), "{rules:?}");
    }
    assert_eq!(broken.audit, whole.audit);
}

#[test]
fn only_the_host_audits_records_that_are_never_exported() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join(".lorebook");
    let mut s = store();
    add(&mut s, BACKUP);
    let w = s
        .add_diagnosed(&cfg(), new("journal", BACKUP_AGAIN.0, BACKUP_AGAIN.1), None)
        .unwrap();
    assert_eq!(found(&w), ["d-0001"], "a write compares with everything in the store");
    write(&mut s, &root);
    assert!(audited(&root).audit.similar.is_empty());
    let all = s.audit(None).unwrap();
    assert_eq!(all.similar.len(), 1);
    assert_eq!(all.similar[0].keys, ["d-0001".to_string(), w.key]);
}

#[test]
fn conflicts_stay_findings_and_are_no_records_to_compare() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join(".lorebook");
    let mut s = store();
    add(&mut s, BACKUP);
    add(&mut s, COLOUR);
    s.add_conflict(
        &cfg(),
        NewConflict {
            a: "d-0001".into(),
            b: "d-0002".into(),
            reason: "The order database is backed up every hour".into(),
            author: "agent".into(),
            human: false,
            at: "2026-12-24".into(),
        },
    )
    .unwrap();
    write(&mut s, &root);
    let c = audited(&root);
    assert!(c.audit.similar.is_empty(), "{:?}", c.audit);
    assert_eq!(c.findings.len(), 1);
    assert_eq!(c.findings[0].severity, Severity::Warning);
}

/// Decision 57: a project may live with a contradiction it knows, and an explained one says
/// nothing. Such a pair was looked at, however alike its words are.
#[test]
fn a_pair_that_a_conflict_links_is_not_reported_again() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join(".lorebook");
    let (c, mut s) = (cfg(), store());
    add(&mut s, BACKUP);
    assert_eq!(found(&add(&mut s, BACKUP_AGAIN)), ["d-0001"]);
    let link = NewConflict {
        a: "d-0002".into(),
        b: "d-0001".into(),
        reason: "Every hour, or only at night?".into(),
        author: "agent".into(),
        human: false,
        at: "2026-12-24".into(),
    };
    let link = s.add_conflict(&c, link).unwrap().conflict;
    // An edit of a side, the audit of the host and the one of the export.
    let findings = |s: &mut Store, text: &str| {
        let base = s.record("d-0002").unwrap().version;
        let w = s.edit_diagnosed(&c, "d-0002", &base, body(text), None).unwrap();
        assert_eq!((w.saved, found(&w)), (true, vec![]));
        assert_eq!(s.audit(None).unwrap().similar, []);
        write(s, &root);
        let checked = audited(&root);
        assert_eq!(checked.audit.similar, []);
        checked.findings.len()
    };
    let open = "A job copies the order database every hour, because losing one day of orders is too much.";
    assert_eq!(findings(&mut s, open), 1, "an open conflict is a warning of its own");
    let why = Resolution {
        explanation: "Every hour while the shop is open, once in the night.".into(),
        author: "agent".into(),
        human: false,
        at: "2026-12-25".into(),
    };
    s.resolve_conflict(&c, &link.id, &link.version, why).unwrap();
    assert_eq!(findings(&mut s, BACKUP_AGAIN.1), 0, "an explained one says nothing");

    // Only this pair is known: a third record is compared with both.
    let w = add(&mut s, BACKUP_RU);
    let mut keys = found(&w);
    keys.sort();
    assert_eq!(keys, ["d-0001", "d-0002"]);
    assert_eq!(s.audit(None).unwrap().similar.len(), 2);
}

#[test]
fn an_old_store_opens_with_the_same_export() {
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("store.db");
    let c = cfg();
    let before = {
        let mut s = with_areas(Store::open(&path, &c).unwrap());
        s.add(&c, new("decision", BACKUP.0, BACKUP.1)).unwrap();
        s.add(&c, new("decision", BACKUP_AGAIN.0, BACKUP_AGAIN.1)).unwrap();
        s.write_lesson(&c, &lesson(cue(Some("fix"), "", &["shop"], &[]), "Read the log."))
            .unwrap();
        s.export(&c).unwrap()
    };
    let mut s = Store::open(&path, &c).unwrap();
    assert_eq!(s.audit(Some(&host())).unwrap().similar.len(), 1);
    assert_eq!(s.export(&c).unwrap(), before, "bytes and order, after an audit");
    add(&mut s, COLOUR);
    let after = s.export(&c).unwrap();
    assert!(before.iter().all(|f| after.contains(f)));
}

#[test]
fn a_lesson_is_read_back_to_change_a_part_of_it() {
    let mut s = store();
    let c = cfg();
    let mut l = lesson(cue(Some("fix"), "", &["shop"], &[]), "Read the log.");
    l.evidence = "build 12\nEvidence: build 14".into();
    let r = s.write_lesson(&c, &l).unwrap();
    let back = NewLesson::of(&r).unwrap();
    assert_eq!(
        (&back.cue, &back.lesson, &back.evidence),
        (&l.cue, &l.lesson, &l.evidence)
    );
    let by_hand = s
        .add(&c, new("lesson", "When it rains", "Close the roof.\n\nThen the door."))
        .unwrap()
        .record;
    assert_eq!(NewLesson::of(&by_hand), None);
    let d = s.add(&c, new("decision", COLOUR.0, COLOUR.1)).unwrap().record;
    assert_eq!(NewLesson::of(&d), None);
}
