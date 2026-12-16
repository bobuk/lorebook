//! What a host program (cm) uses beyond lb's commands: plan-cm, part 1.

use lorebook_core::*;

const CFG: &str = r#"
[search]
language = "ru"

[kinds.history]
folder = "history"
key = "h-{slug}"
export = false
"#;

fn cfg() -> Config {
    Config::parse(CFG).unwrap()
}

fn add(s: &mut Store, kind: &str, area: Option<&str>, title: &str, body: &str) -> Record {
    s.add(
        &cfg(),
        New {
            kind: kind.into(),
            area: area.map(Into::into),
            title: title.into(),
            body: body.into(),
            author: "agent".into(),
            at: "2026-12-16".into(),
            ..New::default()
        },
    )
    .unwrap()
    .record
}

fn store() -> Store {
    let mut s = Store::in_memory(&cfg()).unwrap();
    for key in ["train", "ui"] {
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

#[test]
fn numbers_start_above_the_floor_and_the_floor_never_goes_down() {
    let mut s = store();
    s.set_number_floor("decision", 40).unwrap();
    s.set_number_floor("decision", 10).unwrap();
    assert_eq!(s.number_floor("decision").unwrap(), 40);
    assert_eq!(add(&mut s, "decision", None, "First", "x").key, "d-0041");
}

#[test]
fn a_record_is_retired_and_brought_back() {
    let mut s = store();
    let r = add(&mut s, "decision", None, "Keep logs", "Keep them.");
    assert!(matches!(s.retire(&r.key, "v-old"), Err(Error::Stale { .. })));
    let gone = s.retire(&r.key, &r.version).unwrap();
    assert_eq!((gone.state, gone.replaced_by), (State::Replaced, None));
    let all = s
        .records(&Filter {
            all: true,
            ..Filter::default()
        })
        .unwrap();
    assert!(
        validate(&cfg(), &s.areas().unwrap(), &all).is_empty(),
        "a retired record breaks no rule"
    );
    assert!(
        s.search(&Query {
            text: "logs".into(),
            ..Query::default()
        })
        .unwrap()
        .is_empty()
    );
    assert_eq!(s.bring_back(&r.key).unwrap().state, State::Active);
}

#[test]
fn versions_and_journal_come_from_the_store() {
    let mut s = store();
    let a = add(&mut s, "decision", None, "Deploy from main", "Only main.");
    add(&mut s, "decision", None, "Dark theme", "Dark.");
    let c = cfg();
    s.edit(
        &c,
        &a.key,
        &a.version,
        Edit {
            body: Some("Only main, by the train.".into()),
            author: "agent".into(),
            at: "2026-12-16".into(),
            ..Edit::default()
        },
    )
    .unwrap();
    let v = s.versions(&a.key).unwrap();
    assert_eq!(
        v.iter().map(|r| r.body.as_str()).collect::<Vec<_>>(),
        vec!["Only main.", "Only main, by the train."]
    );
    let j: Vec<String> = s
        .journal(Some("decision"), 0)
        .unwrap()
        .into_iter()
        .map(|r| r.key)
        .collect();
    assert_eq!(j, vec!["d-0001", "d-0002"], "the edit makes d-0001 the newest");
    assert_eq!(s.journal(None, 1).unwrap().len(), 1);
}

#[test]
fn translations_are_cached() {
    let mut s = store();
    assert_eq!(s.translation("ru", "Deploy from main").unwrap(), None);
    s.put_translation("ru", "Deploy from main", "Выкладка из main").unwrap();
    assert_eq!(
        s.translation("ru", "Deploy from main").unwrap().as_deref(),
        Some("Выкладка из main")
    );
    assert_eq!(s.translation("de", "Deploy from main").unwrap(), None);
}

#[test]
fn search_takes_the_persons_language_other_texts_and_records() {
    let mut s = store();
    add(
        &mut s,
        "decision",
        Some("train"),
        "Выкладка только из main",
        "Выкладки идут поездом.",
    );
    add(&mut s, "decision", Some("ui"), "Dark theme", "The app starts dark.");
    for i in 0..5 {
        add(&mut s, "decision", Some("ui"), &format!("Deploy note {i}"), "Deploys.");
    }
    add(
        &mut s,
        "decision",
        Some("train"),
        "Deploy by the train",
        "The train deploys.",
    );
    // Russian word forms meet through their stems.
    let ru = s
        .search(&Query {
            text: "выкладку".into(),
            ..Query::default()
        })
        .unwrap();
    assert_eq!(ru[0].key, "d-0001");
    // The English of a query in the person's language, as another text.
    let both = s
        .search_records(&Query {
            text: "тёмная тема".into(),
            also: vec!["dark theme".into()],
            ..Query::default()
        })
        .unwrap();
    assert_eq!(
        (both[0].key.as_str(), both[0].number, both[0].short.as_str()),
        ("d-0002", Some(2), "The app starts dark.")
    );
    // The area filter is in the query: the limit fills from the area.
    let train = s
        .search_records(&Query {
            text: "deploy".into(),
            areas: vec!["train".into()],
            limit: 2,
            ..Query::default()
        })
        .unwrap();
    assert_eq!(train.iter().map(|h| h.key.as_str()).collect::<Vec<_>>(), vec!["d-0008"]);
}

#[test]
fn kinds_that_are_never_exported_survive_a_sync() {
    let mut s = store();
    let c = cfg();
    add(&mut s, "decision", None, "Deploy from main", "Only main.");
    add(&mut s, "history", None, "Retro refused a merge", "Too big.");
    let files = s.export(&c).unwrap();
    assert!(files.iter().all(|f| !f.path.starts_with("history/")), "{files:?}");
    let loaded = parse(&c, &files.iter().map(|f| (f.path.clone(), f.text.clone())).collect());
    s.load(&c, &loaded.areas, &loaded.records).unwrap();
    assert_eq!(
        s.record("h-retro-refused-a-merge").unwrap().title,
        "Retro refused a merge"
    );
    assert_eq!(
        s.search(&Query {
            text: "refused".into(),
            ..Query::default()
        })
        .unwrap()[0]
            .key,
        "h-retro-refused-a-merge"
    );
}
