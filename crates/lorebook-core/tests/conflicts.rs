//! Conflicts between records: the pair, its lifecycle, the context and the transport.

use std::collections::BTreeMap;
use std::sync::{Arc, Barrier};

use lorebook_core::*;

/// Records of the kind `history` never leave the store.
const CFG: &str = "[kinds.history]\nfolder = \"history\"\nkey = \"h-{slug}\"\nexport = false\n";

fn cfg() -> Config {
    Config::parse(CFG).unwrap()
}

fn area(key: &str) -> Area {
    Area {
        key: key.into(),
        title: key.to_uppercase(),
        position: 1,
        parent: None,
        paths: vec![format!("src/{key}/**")],
        about: format!("All about {key}."),
    }
}

fn store() -> Store {
    let mut s = Store::in_memory(&cfg()).unwrap();
    s.add_area(area("core")).unwrap();
    s
}

fn new(kind: &str, title: &str, body: &str) -> New {
    New {
        kind: kind.into(),
        area: Some("core".into()),
        title: title.into(),
        body: body.into(),
        author: "agent".into(),
        at: "2026-12-24".into(),
        ..New::default()
    }
}

fn add(s: &mut Store, title: &str, body: &str) -> Record {
    s.add(&cfg(), new("decision", title, body)).unwrap().record
}

fn pair(a: &str, b: &str, reason: &str) -> NewConflict {
    NewConflict {
        a: a.into(),
        b: b.into(),
        reason: reason.into(),
        author: "agent".into(),
        human: false,
        at: "2026-12-24".into(),
    }
}

fn link(s: &mut Store, a: &str, b: &str, reason: &str) -> Conflict {
    s.add_conflict(&cfg(), pair(a, b, reason)).unwrap().conflict
}

fn explain(text: &str) -> Resolution {
    Resolution {
        explanation: text.into(),
        author: "person".into(),
        human: true,
        at: "2026-12-25".into(),
    }
}

fn all(s: &Store) -> Vec<Record> {
    s.records(&Filter {
        all: true,
        ..Filter::default()
    })
    .unwrap()
}

fn files(s: &Store) -> BTreeMap<String, String> {
    s.export(&cfg())
        .unwrap()
        .into_iter()
        .map(|f| (f.path, f.text))
        .collect()
}

#[test]
fn conflict_pair_contract() {
    let mut s = store();
    add(&mut s, "Deploy daily", "Every day.");
    add(&mut s, "Deploy weekly", "Once a week.");
    let before = all(&s);

    let made = s
        .add_conflict(
            &cfg(),
            pair("d-0002", "d-0001", "  Daily and weekly.\n\nBoth cannot hold. "),
        )
        .unwrap();
    let c = &made.conflict;
    assert_eq!(made.touched, vec![c.id.clone()]);
    assert_eq!([&c.sides[0].key, &c.sides[1].key], ["d-0001", "d-0002"]);
    assert_eq!(c.reason, "Daily and weekly.\n\nBoth cannot hold.");
    assert_eq!((c.state, c.closed_by.len()), (ConflictState::Open, 0));
    assert_eq!(
        all(&s)[..],
        [vec![s.record(&c.id).unwrap()], before.clone()].concat()[..]
    );

    // The same pair in any order, with another reason: the first link, nothing written.
    for (a, b) in [("d-0001", "d-0002"), ("d-0002", "d-0001")] {
        let again = s.add_conflict(&cfg(), pair(a, b, "Another reason.")).unwrap();
        assert_eq!((&again.conflict, again.touched.len()), (c, 0));
    }
    // Both sides derive the same link.
    for (key, other, title) in [
        ("d-0001", "d-0002", "Deploy weekly"),
        ("d-0002", "d-0001", "Deploy daily"),
    ] {
        let v = s.conflicts_of(key).unwrap()[0].seen_from(key).unwrap();
        assert_eq!(
            (v.id.as_str(), v.other.as_str(), v.other_title.as_str()),
            (c.id.as_str(), other, title)
        );
        assert_eq!((v.reason.as_str(), v.state), (c.reason.as_str(), ConflictState::Open));
    }
    assert!(c.seen_from("d-0003").is_none());

    // Refused, and nothing is left behind.
    let proposal = |subject: Subject| Proposal {
        subject,
        carrier: "ticket:1".into(),
        author: "agent".into(),
        human: false,
        adr: false,
        title: "Draft".into(),
        short: String::new(),
        body: "Not yet.".into(),
        base: None,
        replaces: vec![],
        why: vec![],
        refs: vec![],
        extra: toml::Table::new(),
        at: "2026-12-24".into(),
    };
    let fresh = |kind: &str| Subject::New {
        kind: kind.into(),
        area: None,
        slug: "draft".into(),
    };
    let draft = s.propose(&cfg(), &proposal(fresh("decision"))).unwrap().record;
    for subject in [Subject::Existing(c.id.clone()), fresh(CONFLICT)] {
        assert!(matches!(s.propose(&cfg(), &proposal(subject)), Err(Error::Rule(_))));
    }
    let now = all(&s);
    for (a, b, reason, says) in [
        ("d-0001", "d-0001", "x", "itself"),
        ("d-0001", "d-0099", "x", "d-0099"),
        ("d-0099", "d-0001", "x", "d-0099"),
        ("d-0001", draft.as_str(), "x", "draft"),
        ("d-0001", "other:d-0002", "x", "another repository"),
        ("d-0001", c.id.as_str(), "x", "conflict itself"),
        ("d-0001", "d-0002", " \n\t", "needs a reason"),
    ] {
        let e = s.add_conflict(&cfg(), pair(a, b, reason)).unwrap_err().to_string();
        assert!(e.contains(says), "{a} {b}: {e}");
    }
    assert_eq!(all(&s), now);

    // The link is a service record: the ordinary writes leave it alone, search and the
    // cleaning hints do not see it.
    let v = c.version.clone();
    assert!(matches!(s.retire(&c.id, &v), Err(Error::Rule(_))));
    assert!(matches!(
        s.edit(&cfg(), &c.id, &v, Edit::default()),
        Err(Error::Rule(_))
    ));
    assert!(matches!(s.add(&cfg(), new("conflict", "x", "y")), Err(Error::Rule(_))));
    let mut over = new("decision", "x", "y");
    over.replaces = vec![c.id.clone()];
    assert!(matches!(s.add(&cfg(), over), Err(Error::Rule(_))));
    assert_eq!(all(&s), now);
    let q = Query {
        text: "contradicts daily weekly".into(),
        limit: 50,
        ..Query::default()
    };
    assert!(s.search(&q).unwrap().iter().all(|h| h.kind != CONFLICT));

    // Writers in parallel: one link, one reason.
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("store.db");
    let mut s = Store::open(&db, &cfg()).unwrap();
    s.add_area(area("core")).unwrap();
    add(&mut s, "A", "a");
    add(&mut s, "B", "b");
    let gate = Arc::new(Barrier::new(4));
    let made: Vec<ConflictChange> = (0..4)
        .map(|i| {
            let (db, gate) = (db.clone(), gate.clone());
            std::thread::spawn(move || {
                let mut s = Store::open(&db, &cfg()).unwrap();
                gate.wait();
                s.add_conflict(&cfg(), pair("d-0001", "d-0002", &format!("Reason {i}.")))
                    .unwrap()
            })
        })
        .collect::<Vec<_>>()
        .into_iter()
        .map(|t| t.join().unwrap())
        .collect();
    assert_eq!(made.iter().filter(|m| !m.touched.is_empty()).count(), 1);
    assert!(made.iter().all(|m| m.conflict == made[0].conflict));
    assert_eq!(s.conflicts(true).unwrap().len(), 1);
}

#[test]
fn conflict_lifecycle_contract() {
    let mut s = store();
    let a = add(&mut s, "Deploy daily", "Every day.");
    let b = add(&mut s, "Deploy weekly", "Once a week.");
    let c = link(&mut s, "d-0001", "d-0002", "Daily and weekly.");
    let state = |s: &Store| {
        let x = s.conflict(&c.id).unwrap();
        assert_eq!(x.reason, "Daily and weekly.", "the reason stays");
        assert_eq!(
            [&x.sides[0].key, &x.sides[1].key],
            ["d-0001", "d-0002"],
            "the sides stay"
        );
        assert_eq!(s.conflicts(false).unwrap().len(), usize::from(x.is_open()));
        assert_eq!(s.conflicts(true).unwrap().len(), 1);
        (x.state, x.closed_by)
    };
    assert_eq!(state(&s), (ConflictState::Open, vec![]));

    // An edit of a side does not close it.
    let edit = Edit {
        body: Some("Every day at noon.".into()),
        author: "agent".into(),
        at: "2026-12-24".into(),
        ..Edit::default()
    };
    let a = s.edit(&cfg(), "d-0001", &a.version, edit).unwrap().record;
    assert_eq!(state(&s).0, ConflictState::Open);

    // Retiring closes it, bringing back opens it only when both sides are active.
    let retired = |key: &str| Closure::Retired { key: key.into() };
    s.retire("d-0001", &a.version).unwrap();
    assert_eq!(state(&s), (ConflictState::Closed, vec![retired("d-0001")]));
    s.retire("d-0002", &b.version).unwrap();
    assert_eq!(state(&s).1, vec![retired("d-0001"), retired("d-0002")]);
    s.bring_back("d-0001").unwrap();
    assert_eq!(state(&s).1, vec![retired("d-0002")]);
    s.bring_back("d-0002").unwrap();
    assert_eq!(state(&s), (ConflictState::Open, vec![]));

    // Resolving: blank and stale are refused with nothing changed.
    let link_now = s.record(&c.id).unwrap();
    assert!(matches!(
        s.resolve_conflict(&cfg(), &c.id, &c.version, explain(" \n")),
        Err(Error::Rule(_))
    ));
    assert!(matches!(
        s.resolve_conflict(&cfg(), &c.id, "v-old", explain("Fine.")),
        Err(Error::Stale { .. })
    ));
    assert!(matches!(
        s.resolve_conflict(&cfg(), "d-0001", &a.version, explain("Fine.")),
        Err(Error::Rule(_))
    ));
    assert_eq!(s.record(&c.id).unwrap(), link_now);
    let done = s
        .resolve_conflict(&cfg(), &c.id, &c.version, explain(" Daily is staging. "))
        .unwrap();
    assert_eq!(done.touched, vec![c.id.clone()]);
    let compatible = Closure::Compatible {
        explanation: "Daily is staging.".into(),
    };
    assert_eq!(state(&s), (ConflictState::Closed, vec![compatible.clone()]));
    let r = s.record(&c.id).unwrap();
    assert_eq!((r.seq, r.base.as_deref(), r.human), (2, Some(c.version.as_str()), true));
    assert_eq!(s.versions(&c.id).unwrap().len(), 2);
    // The old base is stale now, for a second explanation too.
    assert!(matches!(
        s.resolve_conflict(&cfg(), &c.id, &c.version, explain("Other.")),
        Err(Error::Stale { .. })
    ));
    let same = s
        .resolve_conflict(&cfg(), &c.id, &done.conflict.version, explain("Daily is staging."))
        .unwrap();
    assert!(same.touched.is_empty());
    // Linking the pair again gives the closed link; the explanation outlives a retire.
    let again = s.add_conflict(&cfg(), pair("d-0002", "d-0001", "Again.")).unwrap();
    assert_eq!((again.conflict.state, again.touched.len()), (ConflictState::Closed, 0));
    s.retire("d-0002", &b.version).unwrap();
    assert_eq!(state(&s).1, vec![compatible.clone(), retired("d-0002")]);
    s.bring_back("d-0002").unwrap();
    assert_eq!(state(&s), (ConflictState::Closed, vec![compatible]));

    // Replacement closes; the link does not move to the new record.
    add(&mut s, "Logs for a day", "One day.");
    add(&mut s, "Logs for a year", "One year.");
    let logs = link(&mut s, "d-0003", "d-0004", "A day and a year.");
    let mut n = new("decision", "Logs for a month", "One month.");
    n.replaces = vec!["d-0003".into()];
    s.add(&cfg(), n).unwrap();
    let x = s.conflict(&logs.id).unwrap();
    assert_eq!(
        (x.state, x.closed_by),
        (
            ConflictState::Closed,
            vec![Closure::Replaced {
                key: "d-0003".into(),
                by: "d-0005".into()
            }]
        )
    );
    assert_eq!(x.reason, "A day and a year.");
    assert!(s.conflicts_of("d-0005").unwrap().is_empty());
}

fn keys(c: &Context, reason: Reason) -> Vec<&str> {
    c.pieces
        .iter()
        .filter(|p| p.reason == reason)
        .map(|p| p.key.as_str())
        .collect()
}

/// The context of a small budget; none when the budget is refused, and then the budget the
/// error names is the first one that is enough.
fn tight(s: &Store, ask: &Ask, others: &[(&str, &Store)]) -> Option<Context> {
    match s.context_with(ask, others) {
        Ok(c) => Some(c),
        Err(Error::Budget { budget, minimum }) => {
            assert_eq!(budget, ask.budget);
            assert!(minimum > budget);
            let enough = |budget| s.context_with(&Ask { budget, ..ask.clone() }, others).is_ok();
            assert!(enough(minimum) && !enough(minimum - 1));
            None
        }
        Err(e) => panic!("{e}"),
    }
}

/// What must hold for every context, whatever its budget.
fn sound(ctx: &Context, stores: &[(Option<&str>, &Store)]) {
    let text = ctx.render();
    assert_eq!(ctx.tokens, count(&text));
    assert!(ctx.tokens <= ctx.budget, "{} over {}:\n{text}", ctx.tokens, ctx.budget);
    let mut ids: Vec<&str> = ctx.conflicts.iter().map(|n| n.id.as_str()).collect();
    let mut pieces: Vec<(&str, usize)> = ctx.pieces.iter().map(|p| (p.key.as_str(), p.n)).collect();
    let (n, m) = (ids.len(), pieces.len());
    ids.sort();
    ids.dedup();
    pieces.sort();
    pieces.dedup();
    assert_eq!((ids.len(), pieces.len()), (n, m), "something is there twice:\n{text}");
    for (name, s) in stores {
        for c in s.conflicts(false).unwrap() {
            let c = match name {
                Some(name) => c.prefixed(name),
                None => c,
            };
            let selected = |k: &str| ctx.pieces.iter().any(|p| p.key == k && p.reason != Reason::Conflict);
            let there = ctx.conflicts.iter().find(|n| n.id == c.id);
            assert_eq!(
                there.is_some(),
                selected(&c.sides[0].key) || selected(&c.sides[1].key),
                "a notice comes exactly with a side:\n{text}"
            );
            if let Some(n) = there {
                assert!(text.contains(&render_notice(n)));
                for side in &c.sides {
                    assert!(render_notice(n).contains(&format!("`lb show {}`", side.key)));
                }
            }
        }
    }
}

#[test]
fn conflict_context_contract() {
    let mut s = store();
    s.add_area(area("ui")).unwrap();
    s.add(
        &cfg(),
        new("spec", "Core spec", "- Deploy from main.\n- Keep logs a day."),
    )
    .unwrap();
    let with_ref = |title: &str, body: &str, path: &str| {
        let mut n = new("decision", title, body);
        n.refs = vec![path.into()];
        n.area = None;
        n
    };
    s.add(&cfg(), with_ref("Deploy daily", "Ship each morning.", "bin/ship.rs"))
        .unwrap();
    s.add(&cfg(), with_ref("Deploy weekly", "Ship on Friday.", "bin/week.rs"))
        .unwrap();
    s.add(&cfg(), with_ref("Deploy never", "Do not ship.", "bin/never.rs"))
        .unwrap();
    s.add(&cfg(), with_ref("Zebra stripes", "Paint the zebra.", "bin/zebra.rs"))
        .unwrap();
    let ask = |paths: &[&str], areas: &[&str], query: Option<&str>, budget: usize| Ask {
        paths: paths.iter().map(|p| p.to_string()).collect(),
        areas: areas.iter().map(|p| p.to_string()).collect(),
        query: query.map(Into::into),
        budget,
        decisions: 0,
        ..Ask::default()
    };
    // Without conflicts the text has nothing new.
    let plain = s.context(&ask(&["bin/ship.rs"], &["ui"], None, 0)).unwrap();
    assert_eq!(
        plain.render(),
        "# Memory · areas ui\n\n## Decisions\nd-0001#1 Deploy daily: Ship each morning.\n"
    );

    // A triangle 1-2-3 and the spec against 4.
    link(&mut s, "d-0001", "d-0002", "Morning or Friday.");
    link(&mut s, "d-0002", "d-0003", "Friday or never.");
    link(&mut s, "d-0003", "d-0001", "Morning or never.");
    link(&mut s, "spec-core", "d-0004", "The spec has no zebra.");
    let closed = link(&mut s, "d-0001", "d-0004", "No longer matters.");
    s.resolve_conflict(&cfg(), &closed.id, &closed.version, explain("Two things."))
        .unwrap();
    let stores = [(None, &s)];

    // By path, from either end: every direct conflict, and one step only.
    for (path, me, others) in [
        ("bin/ship.rs", "d-0001", ["d-0002", "d-0003"]),
        ("bin/week.rs", "d-0002", ["d-0001", "d-0003"]),
    ] {
        let c = s.context(&ask(&[path], &["ui"], None, 0)).unwrap();
        sound(&c, &stores);
        assert_eq!(keys(&c, Reason::Decision), [me]);
        assert_eq!(c.conflicts.len(), 2, "not the link between the two others");
        let mut extra = keys(&c, Reason::Conflict);
        extra.sort();
        assert_eq!(extra, others);
        assert!(!c.render().contains("No longer matters"));
    }
    // By area: the spec.
    let c = s.context(&ask(&[], &["core"], None, 0)).unwrap();
    sound(&c, &stores);
    assert_eq!(keys(&c, Reason::Spec), ["spec-core", "spec-core"]);
    assert_eq!((c.conflicts.len(), keys(&c, Reason::Conflict)), (1, vec!["d-0004"]));
    // By query: found pieces, both ends selected, each notice once.
    let c = s.context(&ask(&[], &[], Some("ship deploy"), 0)).unwrap();
    sound(&c, &stores);
    assert!(c.conflicts.len() >= 3, "{}", c.render());
    s.add(&cfg(), {
        let mut n = new("logic", "Quokka feeding", "Feed the quokka at noon.");
        n.area = None;
        n
    })
    .unwrap();
    link(&mut s, "logic-quokka-feeding", "d-0004", "Noon is for the zebra.");
    let stores = [(None, &s)];
    let c = s.context(&ask(&[], &[], Some("quokka"), 0)).unwrap();
    sound(&c, &stores);
    assert_eq!(
        (keys(&c, Reason::Found), keys(&c, Reason::Conflict)),
        (vec!["logic-quokka-feeding"], vec!["d-0004"])
    );

    // Every budget keeps the rules; the notices come before the other side's text, and a
    // record whose notices do not fit is left out with its address.
    let (mut bare, mut noticed) = (0, 0);
    for budget in 1..260 {
        for a in [
            ask(&["bin/ship.rs"], &["ui"], None, budget),
            ask(&["bin/ship.rs"], &["core"], Some("zebra deploy"), budget),
        ] {
            let Some(c) = tight(&s, &a, &[]) else { continue };
            sound(&c, &stores);
            if a.query.is_none() {
                let out: Vec<&str> = c.omissions.iter().map(|o| o.address.as_str()).collect();
                bare += usize::from(c.pieces.is_empty() && out == ["d-0001#1"]);
                noticed += usize::from(c.conflicts.len() == 2 && keys(&c, Reason::Conflict).is_empty());
            }
        }
    }
    assert!(bare > 0 && noticed > 0, "{bare} {noticed}");

    // A long reason is cut; the whole one stays in the record.
    let long = "because of this and that ".repeat(100);
    add(&mut s, "Long A", "a");
    add(&mut s, "Long B", "b");
    let l = link(&mut s, "d-0005", "d-0006", &long);
    let c = s.context(&ask(&[], &[], Some("long"), 400)).unwrap();
    sound(&c, &[(None, &s)]);
    assert!(c.conflicts[0].reason.ends_with('…') && count(&c.conflicts[0].reason) <= 40);
    assert_eq!(l.reason, long.trim());

    // An included memory: its own links, keys and commands with its prefix.
    let mut other = store();
    add(&mut other, "Walrus tusks", "The walrus keeps its tusks.");
    add(&mut other, "Short teeth", "No long teeth.");
    link(&mut other, "d-0001", "d-0002", "Tusks are long teeth.");
    let others = [("zoo", &other)];
    for budget in 1..160 {
        let Some(c) = tight(&s, &ask(&[], &[], Some("walrus"), budget), &others) else {
            continue;
        };
        sound(&c, &[(None, &s), (Some("zoo"), &other)]);
    }
    let c = s.context_with(&ask(&[], &[], Some("walrus"), 0), &others).unwrap();
    assert_eq!(keys(&c, Reason::Found), ["zoo:d-0001"]);
    assert_eq!(keys(&c, Reason::Conflict), ["zoo:d-0002"]);
    assert_eq!(c.conflicts.len(), 1);
    assert_eq!(c.conflicts[0].read, ["lb show zoo:d-0001", "lb show zoo:d-0002"]);
    assert!(c.conflicts[0].id.starts_with("zoo:conflict-"));
}

/// A store as the first and the latest release before conflicts made it.
fn old_store(path: &std::path::Path, latest: bool) {
    let c = rusqlite::Connection::open(path).unwrap();
    c.execute_batch(
        "CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
         CREATE TABLE areas (key TEXT PRIMARY KEY, title TEXT NOT NULL, position INTEGER NOT NULL, parent TEXT,
             paths TEXT NOT NULL, about TEXT NOT NULL);
         CREATE TABLE records (id INTEGER PRIMARY KEY, key TEXT NOT NULL UNIQUE, kind TEXT NOT NULL, number INTEGER,
             area TEXT, state TEXT NOT NULL, replaced_by TEXT);
         CREATE UNIQUE INDEX records_number ON records(kind, number) WHERE number IS NOT NULL;
         CREATE TABLE versions (id INTEGER PRIMARY KEY,
             record_id INTEGER NOT NULL REFERENCES records(id) ON DELETE CASCADE, vkey TEXT NOT NULL,
             seq INTEGER NOT NULL, base TEXT, author TEXT NOT NULL, human INTEGER NOT NULL, adr INTEGER NOT NULL,
             title TEXT NOT NULL, short TEXT NOT NULL, body TEXT NOT NULL, at TEXT NOT NULL, extra TEXT NOT NULL,
             carrier TEXT, UNIQUE (record_id, seq));
         CREATE TABLE links (kind TEXT NOT NULL, from_key TEXT NOT NULL, pos INTEGER NOT NULL, to_key TEXT NOT NULL,
             PRIMARY KEY (kind, from_key, pos));
         CREATE INDEX links_to ON links(to_key);
         CREATE TABLE chunks (version_id INTEGER NOT NULL REFERENCES versions(id) ON DELETE CASCADE,
             n INTEGER NOT NULL, kind TEXT NOT NULL, heading TEXT, text TEXT NOT NULL, tokens INTEGER NOT NULL,
             PRIMARY KEY (version_id, n));
         CREATE TABLE files (path TEXT PRIMARY KEY, hash TEXT NOT NULL);",
    )
    .unwrap();
    if latest {
        c.execute_batch(
            "CREATE VIRTUAL TABLE chunks_fts USING fts5(key UNINDEXED, n UNINDEXED, title, surface, stems,
                 tokenize = 'unicode61 remove_diacritics 2');
             ALTER TABLE files ADD COLUMN size INTEGER NOT NULL DEFAULT -1;
             ALTER TABLE files ADD COLUMN mtime INTEGER NOT NULL DEFAULT -1;
             CREATE TABLE translations (lang TEXT NOT NULL, hash TEXT NOT NULL, text TEXT NOT NULL,
                 PRIMARY KEY (lang, hash));
             ALTER TABLE versions ADD COLUMN links TEXT;
             ALTER TABLE versions ADD COLUMN dropped INTEGER NOT NULL DEFAULT 0;
             CREATE INDEX versions_carrier ON versions(carrier) WHERE carrier IS NOT NULL;
             CREATE TABLE landed (path TEXT PRIMARY KEY, text TEXT NOT NULL);
             CREATE TABLE discards (path TEXT PRIMARY KEY);",
        )
        .unwrap();
    }
    c.execute_batch(
        "INSERT INTO areas VALUES ('core', 'Core', 1, NULL, '[\"src/**\"]', 'The core.');
         INSERT INTO records VALUES (1, 'd-0001', 'decision', 1, 'core', 'replaced', 'd-0002');
         INSERT INTO records VALUES (2, 'd-0002', 'decision', 2, 'core', 'active', NULL);
         INSERT INTO records VALUES (3, 'd-0003', 'decision', 3, 'core', 'active', NULL);
         INSERT INTO versions (record_id, vkey, seq, base, author, human, adr, title, short, body, at, extra) VALUES
             (1, 'v-1', 1, NULL, 'agent', 0, 0, 'Old way', '', 'By hand.', '2026-12-15', ''),
             (2, 'v-2a', 1, NULL, 'agent', 0, 0, 'New way', '', 'By train.', '2026-12-15', ''),
             (2, 'v-2b', 2, 'v-2a', 'person', 1, 1, 'New way', 'Short.', 'By night train.', '2026-12-16', 'x_mark = \"kept\"'),
             (3, 'v-3', 1, NULL, 'agent', 0, 0, 'Other way', '', 'On foot.', '2026-12-15', '');
         INSERT INTO links VALUES ('replaces', 'd-0002', 0, 'd-0001'), ('refs', 'd-0002', 0, 'src/train.rs');
         INSERT INTO chunks VALUES (1, 1, 'short', NULL, 'By hand.', 3), (3, 1, 'short', NULL, 'Short.', 2),
             (3, 2, 'section', NULL, 'By night train.', 4), (4, 1, 'short', NULL, 'On foot.', 3);",
    )
    .unwrap();
    c.pragma_update(None, "user_version", if latest { 6 } else { 1 })
        .unwrap();
}

#[test]
fn conflict_legacy_transport_contract() {
    let dir = tempfile::tempdir().unwrap();

    // Old stores open with everything in them, and take a conflict.
    for latest in [false, true] {
        let db = dir.path().join(format!("old-{latest}.db"));
        old_store(&db, latest);
        let mut s = Store::open(&db, &cfg()).unwrap();
        let two = s.record("d-0002").unwrap();
        assert_eq!((two.version.as_str(), two.seq, two.adr), ("v-2b", 2, true));
        assert_eq!(two.extra["x_mark"].as_str(), Some("kept"));
        assert_eq!(
            (two.replaces, two.refs),
            (vec!["d-0001".to_string()], vec!["src/train.rs".to_string()])
        );
        assert_eq!(s.versions("d-0002").unwrap().len(), 2);
        assert_eq!(s.record("d-0001").unwrap().replaced_by.as_deref(), Some("d-0002"));
        assert_eq!(all(&s).len(), 3);
        assert_eq!(s.chunks("d-0002").unwrap().len(), 2);
        let q = Query {
            text: "night".into(),
            ..Query::default()
        };
        assert_eq!(s.search(&q).unwrap()[0].key, "d-0002");
        let before = files(&s);
        let c = link(&mut s, "d-0002", "d-0003", "Train or foot.");
        let mut after = files(&s);
        after.remove(&format!("conflicts/{}.md", c.id)).unwrap();
        assert_eq!(after, before, "the old records keep their bytes and versions");
        drop(s);
        assert_eq!(Store::open(&db, &cfg()).unwrap().conflicts(false).unwrap(), vec![c]);
    }

    // An export made before conflicts comes back byte for byte, unknown fields too.
    let old = BTreeMap::from([
        (
            "areas/core.md".to_string(),
            "```toml\nkey = \"core\"\ntitle = \"Core\"\nposition = 1\npaths = [\"src/**\"]\n```\n\nThe core.\n".to_string(),
        ),
        (
            "decisions/d-0001.md".to_string(),
            "```toml\nkey = \"d-0001\"\nkind = \"decision\"\nnumber = 1\narea = \"core\"\nstate = \"replaced\"\nversion = \"v-1\"\nseq = 1\nauthor = \"agent\"\nhuman = false\nadr = false\ntitle = \"Old\"\nreplaced_by = \"d-0002\"\nat = 2026-12-15\n```\n\nOld way.\n".to_string(),
        ),
        (
            "decisions/d-0002.md".to_string(),
            "```toml\nkey = \"d-0002\"\nkind = \"decision\"\nnumber = 2\narea = \"core\"\nstate = \"active\"\nversion = \"v-2\"\nseq = 3\nbase = \"v-0\"\nauthor = \"person\"\nhuman = true\nadr = true\ntitle = \"New\"\nshort = \"Say \\\"new\\\".\"\nreplaces = [\"d-0001\"]\nrefs = [\"src/a.rs\"]\na_field = [\"x\", \"y\"]\nz_field = 7\nat = 2026-12-16T10:20:30Z\n```\n\n# Why\n\nBetter.\n".to_string(),
        ),
        (
            "logic/logic-x.md".to_string(),
            "```toml\nkey = \"logic-x\"\nkind = \"logic\"\nstate = \"active\"\nversion = \"v-3\"\nseq = 1\nauthor = \"agent\"\nhuman = false\nadr = false\ntitle = \"X\"\nat = 2026-12-15\n```\n".to_string(),
        ),
    ]);
    let root = dir.path().join("export");
    for (p, t) in &old {
        let p = root.join(p);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, t).unwrap();
    }
    let db = dir.path().join("store.db");
    let mut s = Store::open(&db, &cfg()).unwrap();
    assert!(s.sync(&cfg(), &root).unwrap());
    assert_eq!(files(&s), old);

    // A conflict and its explanation go through the export into another store.
    let c = link(&mut s, "logic-x", "d-0002", "Line one.\n\n```\ncode \"quoted\"\n```");
    let text = "Both \"hold\":\n\tone by day,\n<<<<<<< a\n>>>>>>> b\none by night.";
    let c = s
        .resolve_conflict(&cfg(), &c.id, &c.version, explain(text))
        .unwrap()
        .conflict;
    let export = s.export(&cfg()).unwrap();
    s.write_export(&root, &export).unwrap();
    let path = format!("conflicts/{}.md", c.id);
    let on_disk = read_files(&root).unwrap();
    assert_eq!(on_disk.len(), old.len() + 1);
    assert!(old.iter().all(|(p, t)| on_disk[p] == *t));
    let r = read_record(&path, &on_disk[&path]).unwrap();
    assert_eq!(
        (write_record(&r), r.content_version()),
        (on_disk[&path].clone(), r.version)
    );
    let mut other = Store::in_memory(&cfg()).unwrap();
    assert!(other.sync(&cfg(), &root).unwrap());
    assert_eq!(other.conflicts(true).unwrap(), vec![c.clone()]);
    assert_eq!(files(&other), on_disk);
    drop(s);
    let mut s = Store::open(&db, &cfg()).unwrap();
    assert!(!s.sync(&cfg(), &root).unwrap());
    assert_eq!(s.conflicts(true).unwrap(), vec![c.clone()]);

    // An unknown field of a link stays through a new explanation.
    let mut marked = read_record(&path, &on_disk[&path]).unwrap();
    marked.extra.insert("later_field".into(), "kept".into());
    marked.version = marked.content_version();
    std::fs::write(root.join(&path), write_record(&marked)).unwrap();
    s.sync(&cfg(), &root).unwrap();
    s.resolve_conflict(&cfg(), &c.id, &marked.version, explain("Shorter."))
        .unwrap();
    assert_eq!(s.record(&c.id).unwrap().extra["later_field"].as_str(), Some("kept"));

    // A record that is never exported takes its conflicts with it: not in the export, kept
    // by a sync, also while the other side is on another branch.
    s.add(&cfg(), {
        let mut n = new("history", "Board day", "What happened.");
        n.area = None;
        n
    })
    .unwrap();
    let secret = link(&mut s, "d-0002", "h-board-day", "Known only here.");
    let export = s.export(&cfg()).unwrap();
    assert!(
        export
            .iter()
            .all(|f| !f.text.contains("Known only") && !f.text.contains("h-board-day"))
    );
    assert!(
        s.export_keys(&cfg(), std::slice::from_ref(&secret.id))
            .unwrap()
            .is_empty()
    );
    s.write_export(&root, &export).unwrap();
    let area_file = root.join("areas/core.md");
    let touched = std::fs::read_to_string(&area_file)
        .unwrap()
        .replace("The core.", "Changed.");
    std::fs::write(&area_file, touched).unwrap();
    assert!(s.sync(&cfg(), &root).unwrap());
    assert_eq!(s.conflict(&secret.id).unwrap(), secret);
    assert_eq!(s.versions(&secret.id).unwrap().len(), 1);
    let full = read_files(&root).unwrap();
    for p in ["decisions/d-0001.md", "decisions/d-0002.md", path.as_str()] {
        std::fs::remove_file(root.join(p)).unwrap();
    }
    assert!(s.sync(&cfg(), &root).unwrap());
    let away = s.conflict(&secret.id).unwrap();
    assert_eq!(away.closed_by, vec![Closure::Missing { key: "d-0002".into() }]);
    assert!(s.export(&cfg()).unwrap().iter().all(|f| !f.text.contains("Known only")));
    for (p, t) in &full {
        std::fs::write(root.join(p), t).unwrap();
    }
    assert!(s.sync(&cfg(), &root).unwrap());
    assert_eq!(s.conflict(&secret.id).unwrap(), secret);

    // A project that had a kind or a folder of this name keeps it, without conflicts.
    for own in [
        "[kinds.conflict]\nfolder = \"fights\"\nkey = \"fight-{number}\"\n",
        "[kinds.fight]\nfolder = \"conflicts\"\nkey = \"fight-{number}\"\n",
    ] {
        let own_cfg = Config::parse(own).unwrap();
        let kind = if own.contains("kinds.fight") {
            "fight"
        } else {
            "conflict"
        };
        let mut s = Store::in_memory(&own_cfg).unwrap();
        for t in ["One", "Two"] {
            let mut n = new(kind, t, "A fight.");
            n.area = None;
            s.add(&own_cfg, n).unwrap();
        }
        assert_eq!(s.chunks("fight-1").unwrap().len(), 1);
        assert!(s.conflicts(true).unwrap().is_empty());
        let e = s.add_conflict(&own_cfg, pair("fight-1", "fight-2", "x")).unwrap_err();
        assert!(matches!(e, Error::Config(_)), "{e}");
    }
}
