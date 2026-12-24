//! Search over chunks and the context of an ask.

use lorebook_core::*;

fn cfg() -> Config {
    Config::parse("").unwrap()
}

fn memory() -> Store {
    let mut s = Store::in_memory(&cfg()).unwrap();
    for (key, paths) in [("train", vec!["src/train/**"]), ("ui", vec!["src/ui/**"])] {
        s.add_area(Area {
            key: key.into(),
            title: key.into(),
            position: 0,
            parent: None,
            paths: paths.into_iter().map(Into::into).collect(),
            about: String::new(),
        })
        .unwrap();
    }
    let add = |s: &mut Store, kind: &str, area: &str, title: &str, body: &str, refs: &[&str]| {
        s.add(
            &cfg(),
            New {
                kind: kind.into(),
                area: Some(area.into()),
                title: title.into(),
                body: body.into(),
                refs: refs.iter().map(|r| r.to_string()).collect(),
                author: "agent".into(),
                at: "2026-12-16".into(),
                ..New::default()
            },
        )
        .unwrap()
    };
    add(
        &mut s,
        "spec",
        "train",
        "train spec",
        "# Train\n\n- Work lands only through the train. (decision 1)\n- A red check stops the train. (decision 2)",
        &[],
    );
    add(
        &mut s,
        "decision",
        "train",
        "Deploy only from main",
        "No deploys from branches.\n\n## Why\n\nA branch went out once and took a day to roll back.",
        &[],
    );
    add(
        &mut s,
        "decision",
        "train",
        "Red checks stop landing",
        "A red check keeps work off main.",
        &["src/train/check.rs"],
    );
    add(
        &mut s,
        "decision",
        "ui",
        "Dark theme by default",
        "The app starts dark.",
        &[],
    );
    s
}

#[test]
fn word_forms_find_chunks() {
    let s = memory();
    let hits = s
        .search(&Query {
            text: "deploying".into(),
            ..Query::default()
        })
        .unwrap();
    assert_eq!(hits[0].key, "d-0001");
    assert_eq!(hits[0].n, 1);
    let why = s
        .search(&Query {
            text: "rolled back".into(),
            ..Query::default()
        })
        .unwrap();
    assert_eq!(
        (why[0].key.as_str(), why[0].n, why[0].heading.as_deref()),
        ("d-0001", 2, Some("Why"))
    );
}

#[test]
fn filters_and_any_word_fill() {
    let s = memory();
    let ui = s
        .search(&Query {
            text: "theme".into(),
            areas: vec!["train".into()],
            ..Query::default()
        })
        .unwrap();
    assert!(ui.is_empty());
    // No chunk has both words: chunks with either one are found.
    let some = s
        .search(&Query {
            text: "dark deploys".into(),
            ..Query::default()
        })
        .unwrap();
    let keys: Vec<&str> = some.iter().map(|h| h.key.as_str()).collect();
    assert!(keys.contains(&"d-0001") && keys.contains(&"d-0003"), "{keys:?}");
    let specs = s
        .search(&Query {
            text: "red check".into(),
            kind: Some("spec".into()),
            ..Query::default()
        })
        .unwrap();
    assert_eq!((specs[0].key.as_str(), specs[0].n), ("spec-train", 2));
}

#[test]
fn context_of_a_file_has_its_spec_and_decisions() {
    let s = memory();
    let ctx = s
        .context(&Ask {
            paths: vec!["src/train/check.rs".into()],
            ..Ask::default()
        })
        .unwrap();
    assert_eq!(ctx.areas, vec!["train"]);
    let got: Vec<(Reason, &str)> = ctx.pieces.iter().map(|p| (p.reason, p.key.as_str())).collect();
    assert_eq!(
        got,
        vec![
            (Reason::Spec, "spec-train"),
            (Reason::Spec, "spec-train"),
            (Reason::Decision, "d-0002"),
            (Reason::Decision, "d-0001"),
        ],
        "the decision that refers to the file comes first"
    );
    let text = ctx.render();
    assert!(
        text.contains("## spec-train") && text.contains("d-0002#1 Red checks stop landing: A red check"),
        "{text}"
    );
    assert!(!text.contains("Dark theme"));
}

#[test]
fn context_stays_inside_its_budget() {
    let s = memory();
    let ask = |budget| Ask {
        areas: vec!["train".into()],
        query: Some("deploy".into()),
        budget,
        ..Ask::default()
    };
    let mut refused = 0;
    for budget in [20, 40, 60, 80, 120, 400] {
        match s.context(&ask(budget)) {
            Ok(ctx) => {
                assert!(count(&ctx.render()) <= budget, "budget {budget}: {} tokens", ctx.tokens);
                assert_eq!(ctx.tokens, count(&ctx.render()));
            }
            Err(Error::Budget { minimum, .. }) => {
                refused += 1;
                assert!(minimum > budget && s.context(&ask(minimum)).is_ok());
            }
            Err(e) => panic!("{e}"),
        }
    }
    assert!(refused < 4, "the headings and one line about the rest are enough");
    let small = s.context(&ask(80)).unwrap();
    assert!(!small.omissions.is_empty() && small.render().contains("## Did not fit"));
}

#[test]
fn context_needs_an_area_or_a_query() {
    let s = memory();
    assert!(
        s.context(&Ask {
            paths: vec!["README.md".into()],
            ..Ask::default()
        })
        .is_err()
    );
    let q = s
        .context(&Ask {
            paths: vec!["README.md".into()],
            query: Some("dark".into()),
            ..Ask::default()
        })
        .unwrap();
    assert_eq!(q.pieces[0].key, "d-0003");
}
