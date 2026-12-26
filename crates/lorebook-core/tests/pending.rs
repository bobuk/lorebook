//! Drafts on carriers and their landing: plan-cm, part 2.

use std::collections::BTreeMap;

use lorebook_core::*;

fn cfg() -> Config {
    Config::parse("").unwrap()
}

fn store() -> Store {
    let mut s = Store::in_memory(&cfg()).unwrap();
    s.add_area(Area {
        key: "train".into(),
        title: "Train".into(),
        position: 0,
        parent: None,
        paths: Vec::new(),
        about: String::new(),
    })
    .unwrap();
    let c = cfg();
    for t in ["Deploy by hand", "Keep logs"] {
        s.add(
            &c,
            New {
                kind: "decision".into(),
                area: Some("train".into()),
                title: t.into(),
                body: format!("{t}."),
                author: "agent".into(),
                at: "2026-12-16".into(),
                ..New::default()
            },
        )
        .unwrap();
    }
    s
}

fn new(kind: &str, title: &str, carrier: &str) -> Proposal {
    Proposal {
        subject: Subject::New {
            kind: kind.into(),
            area: Some("train".into()),
            slug: String::new(),
        },
        carrier: carrier.into(),
        author: "worker".into(),
        human: false,
        adr: false,
        title: title.into(),
        short: String::new(),
        body: format!("{title}, as the ticket found."),
        base: None,
        replaces: Vec::new(),
        why: Vec::new(),
        refs: Vec::new(),
        extra: toml::Table::new(),
        at: "2026-12-16".into(),
    }
}

#[test]
fn a_draft_waits_on_its_carrier_and_a_retry_replaces_it() {
    let mut s = store();
    let c = cfg();
    let d = s
        .propose(&c, &new("decision", "Deploy through the train", "ticket:7"))
        .unwrap();
    assert_eq!(d.record, "new-deploy-through-the-train");
    // Not current: lists, search and record() do not see it; show() does.
    assert!(matches!(s.record(&d.record), Err(Error::NotFound(_))));
    assert!(
        s.search(&Query {
            text: "ticket found".into(),
            ..Query::default()
        })
        .unwrap()
        .is_empty()
    );
    assert_eq!(s.records(&Filter::default()).unwrap().len(), 2);
    assert_eq!(s.show(&d.record).unwrap().state, State::Pending);
    let mut again = new("decision", "Deploy through the train", "ticket:7");
    again.body = "Second try.".into();
    s.propose(&c, &again).unwrap();
    assert_eq!(s.drafts("ticket:7").unwrap().len(), 1);
    assert_eq!(s.show(&d.record).unwrap().body, "Second try.");
    assert_eq!(s.carriers("ticket:").unwrap(), vec!["ticket:7"]);
}

#[test]
fn an_edit_on_a_stale_base_is_refused_and_the_current_version_stays() {
    let mut s = store();
    let c = cfg();
    let cur = s.record("d-0001").unwrap();
    let mut p = new("decision", "Deploy by hand, twice a week", "change:1");
    p.subject = Subject::Existing("d-0001".into());
    p.base = Some("v-old".into());
    assert!(matches!(s.propose(&c, &p), Err(Error::Stale { .. })));
    p.base = Some(cur.version.clone());
    s.propose(&c, &p).unwrap();
    assert_eq!(s.record("d-0001").unwrap().version, cur.version);
    assert_eq!(s.chunks("d-0001").unwrap()[0].text, "Deploy by hand.");
}

#[test]
fn landing_numbers_new_records_fixes_links_and_returns_files() {
    let mut s = store();
    let c = cfg();
    s.set_number_floor("decision", 10).unwrap();
    let mut a = new("decision", "Deploy through the train", "ticket:7");
    a.replaces = vec!["d-0001".into()];
    s.propose(&c, &a).unwrap();
    let mut b = new("decision", "Deploys wait for green", "ticket:8");
    b.why = vec!["new-deploy-through-the-train".into()];
    s.propose(&c, &b).unwrap();

    let l = s.land(&c, &["ticket:7".into()]).unwrap();
    assert_eq!(
        l.keys,
        vec![("new-deploy-through-the-train".to_string(), "d-0011".to_string())]
    );
    assert_eq!(l.records, vec!["d-0011"]);
    let paths: Vec<&str> = l.files.keys().map(String::as_str).collect();
    assert_eq!(paths, vec!["decisions/d-0001.md", "decisions/d-0011.md"]);
    let old = s.record("d-0001").unwrap();
    assert_eq!(
        (old.state, old.replaced_by.as_deref()),
        (State::Replaced, Some("d-0011"))
    );
    assert_eq!(
        s.search(&Query {
            text: "ticket found".into(),
            ..Query::default()
        })
        .unwrap()[0]
            .key,
        "d-0011"
    );
    // The other ticket's draft now names the landed key.
    assert_eq!(s.show("new-deploys-wait-for-green").unwrap().why, vec!["d-0011"]);
    let l2 = s.land(&c, &["ticket:8".into()]).unwrap();
    assert_eq!(l2.keys[0].1, "d-0012");
    assert_eq!(s.record("d-0012").unwrap().why, vec!["d-0011"]);
    let all = s
        .records(&Filter {
            all: true,
            ..Filter::default()
        })
        .unwrap();
    assert!(validate(&c, &s.areas().unwrap(), &all).iter().all(|p| !p.fatal));
    assert!(s.carriers("").unwrap().is_empty());
}

/// A draft of the spec of the area with this text.
fn spec(body: &str, carrier: &str) -> Proposal {
    Proposal {
        short: "Rules, see new-foo.".into(),
        body: body.into(),
        ..new("spec", "train spec", carrier)
    }
}

/// A draft of the decision new-foo, which names itself.
fn foo(carrier: &str) -> Proposal {
    Proposal {
        subject: Subject::New {
            kind: "decision".into(),
            area: Some("train".into()),
            slug: "foo".into(),
        },
        short: "What new-foo says.".into(),
        body: "`new-foo` holds (decision new-foo).".into(),
        ..new("decision", "Foo", carrier)
    }
}

/// The files of a landing pass the check of the export and load back byte for byte.
fn assert_sealed(s: &Store, l: &Landing) {
    let c = cfg();
    let all: BTreeMap<String, String> = s.export(&c).unwrap().into_iter().map(|f| (f.path, f.text)).collect();
    for (path, text) in &l.files {
        assert_eq!(text.as_ref(), all.get(path), "{path}");
    }
    let dir = tempfile::tempdir().unwrap();
    for (path, text) in &all {
        let path = dir.path().join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    assert_eq!(check(&c, dir.path(), dir.path()).unwrap(), []);
    let loaded = parse(&c, &all);
    let mut again = Store::in_memory(&c).unwrap();
    again.load(&c, &loaded.areas, &loaded.records).unwrap();
    let back: BTreeMap<String, String> = again
        .export(&c)
        .unwrap()
        .into_iter()
        .map(|f| (f.path, f.text))
        .collect();
    assert_eq!(back, all);
}

fn names_the_number(order: [&str; 2], carriers: &[&str]) {
    let mut s = store();
    let c = cfg();
    for (i, what) in order.into_iter().enumerate() {
        let carrier = carriers[i.min(carriers.len() - 1)];
        let p = match what {
            "spec" => spec(
                "- One rule. (decision new-foo)\n- Two rules. (decisions 1, new-foo)",
                carrier,
            ),
            _ => foo(carrier),
        };
        s.propose(&c, &p).unwrap();
    }
    let carriers: Vec<String> = carriers.iter().map(|c| c.to_string()).collect();
    let l = s.land(&c, &carriers).unwrap();
    assert_eq!(l.keys, [("new-foo".to_string(), "d-0003".to_string())]);
    let r = s.record("spec-train").unwrap();
    assert_eq!(r.short, "Rules, see d-0003.");
    assert_eq!(r.body, "- One rule. (decision 3)\n- Two rules. (decisions 1, 3)");
    assert_eq!(cited_numbers(&r.body, "decision"), [3, 1, 3]);
    let d = s.record("d-0003").unwrap();
    assert_eq!(
        (d.short.as_str(), d.body.as_str()),
        ("What d-0003 says.", "`d-0003` holds (decision 3).")
    );
    assert_eq!(s.chunks("d-0003").unwrap()[0].text, "What d-0003 says.");
    assert_sealed(&s, &l);
}

#[test]
fn landing_names_the_number_in_the_text_in_any_order() {
    names_the_number(["spec", "foo"], &["ticket:7"]);
    names_the_number(["foo", "spec"], &["ticket:7"]);
}

#[test]
fn landing_names_the_number_in_the_text_across_carriers() {
    names_the_number(["spec", "foo"], &["ticket:7", "ticket:8"]);
    names_the_number(["foo", "spec"], &["ticket:7", "ticket:8"]);
}

#[test]
fn a_draft_that_waits_gets_the_number_and_keeps_its_version() {
    let mut s = store();
    let c = cfg();
    let waits = s
        .propose(&c, &spec("- One rule. (decision new-foo)", "ticket:8"))
        .unwrap();
    s.propose(&c, &spec("- Dropped. (decision new-foo)", "ticket:9"))
        .unwrap();
    s.drop_carrier("ticket:9").unwrap();
    s.propose(&c, &foo("ticket:7")).unwrap();
    s.land(&c, &["ticket:7".into()]).unwrap();
    // The host finds its draft by the version it was given.
    assert_eq!(s.drafts("ticket:8").unwrap(), std::slice::from_ref(&waits));
    let d = s.show("spec-train").unwrap();
    assert_eq!(
        (d.version.as_str(), d.short.as_str(), d.body.as_str()),
        (waits.version.as_str(), "Rules, see d-0003.", "- One rule. (decision 3)")
    );
    // What was dropped stays as it was.
    let dropped = s.drafts_of("spec-train").unwrap().pop().unwrap();
    assert_eq!(
        (dropped.state, dropped.body.as_str()),
        (State::Dropped, "- Dropped. (decision new-foo)")
    );
    let l = s.land(&c, &["ticket:8".into()]).unwrap();
    let r = s.record("spec-train").unwrap();
    assert_eq!(r.body, "- One rule. (decision 3)");
    assert_eq!(r.version, r.content_version());
    assert_sealed(&s, &l);
}

#[test]
fn landing_changes_only_whole_keys() {
    let mut s = store();
    let c = cfg();
    s.propose(
        &c,
        &spec("new-foo-bar, renew-foo and new-foo (decision new-foo-bar)", "ticket:7"),
    )
    .unwrap();
    s.propose(&c, &foo("ticket:7")).unwrap();
    let mut longer = foo("ticket:8");
    longer.subject = Subject::New {
        kind: "decision".into(),
        area: None,
        slug: "foo-bar".into(),
    };
    s.propose(&c, &longer).unwrap();
    s.land(&c, &["ticket:7".into()]).unwrap();
    assert_eq!(
        s.record("spec-train").unwrap().body,
        "new-foo-bar, renew-foo and d-0003 (decision new-foo-bar)"
    );
    assert_eq!(s.show("new-foo-bar").unwrap().body, "`d-0003` holds (decision 3).");
}

#[test]
fn a_dropped_carrier_stays_visible_and_a_load_keeps_drafts() {
    let mut s = store();
    let c = cfg();
    s.propose(&c, &new("decision", "Deploy through the train", "ticket:7"))
        .unwrap();
    s.propose(&c, &new("logic", "How the train deploys", "ticket:9"))
        .unwrap();
    assert_eq!(s.drop_carrier("ticket:9").unwrap(), 1);
    assert!(s.drafts("ticket:9").unwrap().is_empty());
    assert_eq!(
        s.drafts_of("logic-how-the-train-deploys").unwrap()[0].state,
        State::Dropped
    );
    let files = s.export(&c).unwrap();
    let loaded = parse(&c, &files.iter().map(|f| (f.path.clone(), f.text.clone())).collect());
    s.load(&c, &loaded.areas, &loaded.records).unwrap();
    assert_eq!(s.drafts("ticket:7").unwrap().len(), 1);
    assert_eq!(
        s.drafts_of("logic-how-the-train-deploys").unwrap()[0].state,
        State::Dropped
    );
    assert_eq!(s.land(&c, &["ticket:7".into()]).unwrap().keys[0].1, "d-0003");
}

#[test]
fn a_numbered_draft_takes_its_number_now_and_lands_under_it() {
    let mut s = store();
    let c = cfg();
    s.set_number_floor("decision", 40).unwrap();
    let mut p = new("decision", "Deploys wait for green", "change:3");
    p.subject = Subject::Numbered {
        kind: "decision".into(),
        area: Some("train".into()),
        number: None,
    };
    let d = s.propose(&c, &p).unwrap();
    assert_eq!(d.record, "d-0041");
    assert_eq!(s.show("d-0041").unwrap().state, State::Pending);
    // A retry of the same carrier edits the same draft.
    p.subject = Subject::Existing("d-0041".into());
    p.body = "Again.".into();
    s.propose(&c, &p).unwrap();
    assert_eq!(s.drafts("change:3").unwrap().len(), 1);
    let l = s.land(&c, &["change:3".into()]).unwrap();
    assert!(l.keys.is_empty());
    assert_eq!(l.records, vec!["d-0041"]);
    assert_eq!(s.record("d-0041").unwrap().body, "Again.");
    // The next number goes above it.
    let mut q = new("decision", "Keep logs a week", "ticket:9");
    q.subject = Subject::Numbered {
        kind: "decision".into(),
        area: None,
        number: None,
    };
    assert_eq!(s.propose(&c, &q).unwrap().record, "d-0042");
    // A number given before is kept, once.
    let mut kept = new("decision", "Kept number", "change:9");
    kept.subject = Subject::Numbered {
        kind: "decision".into(),
        area: None,
        number: Some(7),
    };
    assert_eq!(s.propose(&c, &kept).unwrap().record, "d-0007");
    assert!(matches!(s.propose(&c, &kept), Err(Error::Rule(_))));
    q.subject = Subject::Numbered {
        kind: "spec".into(),
        area: Some("train".into()),
        number: None,
    };
    assert!(matches!(s.propose(&c, &q), Err(Error::Rule(_))));
}
