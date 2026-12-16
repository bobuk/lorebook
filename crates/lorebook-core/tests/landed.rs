//! The export as a host's main has it, and discards: plan-cm.

use std::collections::BTreeMap;

use lorebook_core::*;

fn cfg() -> Config {
    let mut c = Config::parse("").unwrap();
    c.kinds.extend(cm_kinds());
    c
}

fn store() -> Store {
    let c = cfg();
    let mut s = Store::in_memory(&c).unwrap();
    s.add_area(Area {
        key: "train".into(),
        title: "Train".into(),
        position: 0,
        parent: None,
        paths: Vec::new(),
        about: String::new(),
    })
    .unwrap();
    s.add(
        &c,
        New {
            kind: "decision".into(),
            area: Some("train".into()),
            title: "Deploy by hand".into(),
            body: "Deploy by hand.".into(),
            author: "agent".into(),
            at: "2026-12-16".into(),
            ..New::default()
        },
    )
    .unwrap();
    s
}

fn main_has(s: &Store) -> BTreeMap<String, String> {
    s.export(&cfg())
        .unwrap()
        .into_iter()
        .map(|f| (f.path, f.text))
        .collect()
}

fn lesson() -> NewLesson {
    NewLesson {
        cue: Cue {
            failure: "flaky test".into(),
            ..Cue::default()
        },
        lesson: "Run it twice before you blame the code.".into(),
        evidence: "run 12".into(),
        author: "foreman".into(),
        human: false,
        at: "2026-12-16".into(),
    }
}

#[test]
fn a_store_that_does_not_track_lands_as_before_and_waits_for_nothing() {
    let mut s = store();
    let c = cfg();
    assert!(!s.tracks_landed().unwrap());
    s.write_lesson(&c, &lesson()).unwrap();
    assert!(!s.waiting(&c).unwrap());
    let l = s.land(&c, &[]).unwrap();
    assert!(l.files.is_empty());
}

#[test]
fn a_change_with_no_carrier_waits_and_lands_with_the_next_landing() {
    let mut s = store();
    let c = cfg();
    let main = main_has(&s);
    s.set_landed(&main).unwrap();
    assert!(!s.waiting(&c).unwrap());

    let r = s.write_lesson(&c, &lesson()).unwrap();
    assert!(s.waiting(&c).unwrap());
    let path = format!("lessons/{}.md", r.key);
    assert_eq!(s.unlanded(&c).unwrap().keys().collect::<Vec<_>>(), vec![&path]);
    // What main has does not change until a landing.
    assert_eq!(s.landed().unwrap(), main);

    let l = s.land(&c, &[]).unwrap();
    assert_eq!(l.files.keys().collect::<Vec<_>>(), vec![&path]);
    assert!(!s.waiting(&c).unwrap());
    assert_eq!(s.landed().unwrap(), main_has(&s));

    // A retire with no carrier lands too.
    let cur = s.record(&r.key).unwrap();
    s.retire(&r.key, &cur.version).unwrap();
    let l = s.land(&c, &[]).unwrap();
    assert!(
        l.files
            .get(&path)
            .unwrap()
            .as_deref()
            .unwrap()
            .contains("state = \"replaced\"")
    );
}

#[test]
fn a_carrier_lands_its_drafts_and_the_waiting_lesson_together() {
    let mut s = store();
    let c = cfg();
    s.set_landed(&main_has(&s)).unwrap();
    let r = s.write_lesson(&c, &lesson()).unwrap();
    s.propose(
        &c,
        &Proposal {
            subject: Subject::New {
                kind: "decision".into(),
                area: Some("train".into()),
                slug: "deploy-through-the-train".into(),
            },
            carrier: "ticket:7".into(),
            author: "worker".into(),
            human: false,
            adr: false,
            title: "Deploy through the train".into(),
            short: String::new(),
            body: "Deploy through the train.".into(),
            base: None,
            replaces: vec!["d-0001".into()],
            why: Vec::new(),
            refs: Vec::new(),
            extra: toml::Table::new(),
            at: "2026-12-16".into(),
        },
    )
    .unwrap();
    let l = s.land(&c, &["ticket:7".into()]).unwrap();
    let paths: Vec<&str> = l.files.keys().map(String::as_str).collect();
    let lesson_path = format!("lessons/{}.md", r.key);
    assert_eq!(
        paths,
        vec!["decisions/d-0001.md", "decisions/d-0002.md", lesson_path.as_str()]
    );
}

#[test]
fn discarded_files_are_removed_by_the_next_landing_once() {
    let mut s = store();
    let c = cfg();
    let mut main = main_has(&s);
    main.insert("decisions/d-0099.md".into(), "foreign".into());
    s.set_landed(&main).unwrap();
    // A foreign file of main is not the store's: it does not wait by itself.
    assert_eq!(
        s.unlanded(&c).unwrap(),
        BTreeMap::from([("decisions/d-0099.md".to_string(), None)])
    );
    s.discard(&["decisions/d-0099.md".into()]).unwrap();
    assert_eq!(s.discards().unwrap(), vec!["decisions/d-0099.md"]);
    let l = s.land(&c, &[]).unwrap();
    assert_eq!(l.files, BTreeMap::from([("decisions/d-0099.md".to_string(), None)]));
    assert!(s.discards().unwrap().is_empty());
    assert!(s.land(&c, &[]).unwrap().files.is_empty());
}

#[test]
fn take_puts_a_file_of_main_as_it_is_and_refuses_a_broken_link() {
    let mut s = store();
    let c = cfg();
    let mut r = s.record("d-0001").unwrap();
    r.body = "Deploy by hand, said main.".into();
    r.version = "v-from-main".into();
    s.take(&c, &r).unwrap();
    let now = s.record("d-0001").unwrap();
    assert_eq!((now.version.as_str(), now.seq), ("v-from-main", 2));
    assert_eq!(s.versions("d-0001").unwrap().len(), 2);
    r.why = vec!["d-0404".into()];
    assert!(s.take(&c, &r).is_err());
    assert_eq!(s.record("d-0001").unwrap().version, "v-from-main");
}
