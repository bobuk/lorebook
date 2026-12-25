//! `Store::deliver` and `Deliveries`: context for a session that did not ask for it. The
//! library alone, with every input given; no `lb` runs here. All records are invented.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Barrier;
use std::time::Duration;

use lorebook_core::*;

const DAY: i64 = 24 * 3600 * 1000;
const NOW: i64 = 1_800_000_000_000;

/// The tokens of a text, counted here and not by the library.
fn recount(text: &str) -> usize {
    tiktoken_rs::o200k_base_singleton().encode_ordinary(text).len()
}

fn cfg() -> Config {
    Config::parse("").unwrap()
}

fn area(s: &mut Store, key: &str, parent: Option<&str>, path: &str) {
    let position = s.areas().unwrap().len() as i64 + 1;
    s.add_area(Area {
        key: key.into(),
        title: key.into(),
        position,
        parent: parent.map(Into::into),
        paths: vec![path.into()],
        about: String::new(),
    })
    .unwrap();
}

fn put(s: &mut Store, kind: &str, area: &str, title: &str, body: &str, refs: &[&str]) -> Record {
    let new = New {
        kind: kind.into(),
        area: Some(area.to_string()).filter(|a| !a.is_empty()),
        title: title.into(),
        body: body.into(),
        refs: refs.iter().map(|r| r.to_string()).collect(),
        author: "agent".into(),
        at: "2026-12-24".into(),
        ..New::default()
    };
    s.add(&cfg(), new).unwrap().record
}

fn rewrite(s: &mut Store, key: &str, body: &str) {
    let base = s.record(key).unwrap().version;
    let e = Edit {
        body: Some(body.into()),
        author: "agent".into(),
        at: "2026-12-25".into(),
        ..Edit::default()
    };
    s.edit(&cfg(), key, &base, e).unwrap();
}

/// A ferry line: seats, ships, and a rule above both.
fn ferry(s: &mut Store) {
    area(s, "line", None, "src/**");
    area(s, "seats", Some("line"), "src/seats/**");
    area(s, "ships", Some("line"), "src/ships/**");
    put(
        s,
        "spec",
        "line",
        "line spec",
        "## Mandatory rules\n\n- Times are in UTC.",
        &[],
    );
    let seats = "## Mandatory rules\n\n- A paid seat is never dropped.\n\n## Seats\n\n- A seat is held for ten minutes.\n- Children sit next to an adult.";
    put(s, "spec", "seats", "seats spec", seats, &[]);
    put(
        s,
        "decision",
        "seats",
        "Hold for ten minutes",
        "Ten minutes are enough to pay.",
        &["src/seats/hold.rs"],
    );
    put(
        s,
        "decision",
        "ships",
        "White paint",
        "White paint keeps the deck cool.",
        &["src/ships/deck.rs"],
    );
}

fn memory() -> Store {
    let mut s = Store::in_memory(&cfg()).unwrap();
    ferry(&mut s);
    s
}

fn scope(session: &str) -> Scope {
    Scope {
        project: "/invented/ferry".into(),
        worktree: "/invented/ferry/.git".into(),
        session: session.into(),
    }
}

fn paths(p: &[&str]) -> Ask {
    Ask {
        paths: p.iter().map(|p| p.to_string()).collect(),
        ..Ask::default()
    }
}

fn query(q: &str) -> Ask {
    Ask {
        query: Some(q.into()),
        ..Ask::default()
    }
}

const LEAD: &str = "Read this before the change.\n\n";

fn occasion<'a>(scope: &'a Scope, ask: &'a Ask, now: i64) -> Occasion<'a> {
    Occasion {
        scope,
        ask,
        lead: LEAD,
        max_bytes: 0,
        now,
        hold: 1000,
    }
}

/// A delivery that is given and confirmed.
fn give(s: &Store, d: &mut Deliveries, scope: &Scope, ask: &Ask) -> Option<Delivery> {
    let got = s.deliver(d, &occasion(scope, ask, NOW), &[], None, "").unwrap()?;
    d.confirm(&got).unwrap();
    Some(got)
}

fn shown(d: &Delivery) -> Vec<String> {
    d.context.pieces.iter().map(|p| format!("{}#{}", p.key, p.n)).collect()
}

#[test]
fn a_session_gets_an_area_once_and_another_session_gets_it_too() {
    let s = memory();
    let mut d = Deliveries::in_memory().unwrap();
    let (one, ask) = (scope("one"), paths(&["src/seats/hold.rs"]));
    let first = give(&s, &mut d, &one, &ask).unwrap();
    assert!(
        first.text.starts_with(&format!("{LEAD}# Memory · areas seats, line\n")),
        "{}",
        first.text
    );
    for said in [
        "Times are in UTC",
        "A paid seat is never dropped",
        "Ten minutes are enough",
    ] {
        assert!(first.text.contains(said), "{said}: {}", first.text);
    }
    assert!(!first.text.contains("White paint"), "another area:\n{}", first.text);
    assert_eq!(first.tokens, recount(&first.text));

    // The same file, another one of the area and a new one: nothing, not even a heading.
    for p in ["src/seats/hold.rs", "src/seats/refund.rs", "src/seats/new/file.rs"] {
        assert!(give(&s, &mut d, &one, &paths(&[p])).is_none(), "{p}");
    }
    // A new area brings its own part; what is above both was read.
    let ships = give(&s, &mut d, &one, &paths(&["src/seats/hold.rs", "src/ships/deck.rs"])).unwrap();
    assert_eq!(shown(&ships), ["d-0002#1"], "{}", ships.text);

    for other in [
        scope("two"),
        Scope {
            worktree: "/invented/other/.git".into(),
            ..one.clone()
        },
        Scope {
            project: "/invented/ferry/inner".into(),
            ..one.clone()
        },
    ] {
        assert_eq!(give(&s, &mut d, &other, &ask).unwrap().text, first.text);
    }
    // After a clear or a compaction the session has nothing.
    d.forget(&one).unwrap();
    assert!(d.delivered(&one).unwrap().is_empty());
    assert_eq!(give(&s, &mut d, &one, &ask).unwrap().text, first.text);
}

#[test]
fn a_linked_decision_comes_also_in_a_known_area() {
    let mut s = memory();
    let mut d = Deliveries::in_memory().unwrap();
    let one = scope("one");
    give(&s, &mut d, &one, &paths(&["src/seats/refund.rs"])).unwrap();
    put(
        &mut s,
        "decision",
        "seats",
        "Queue by time",
        "First come, first served.",
        &["src/seats/queue.rs"],
    );
    // The area is known: a new decision about another file is no reason to stop an edit.
    assert!(give(&s, &mut d, &one, &paths(&["src/seats/refund.rs"])).is_none());
    let linked = give(&s, &mut d, &one, &paths(&["src/seats/queue.rs"])).unwrap();
    assert_eq!(shown(&linked), ["d-0003#1"]);
    // One without an area, too.
    put(
        &mut s,
        "decision",
        "",
        "Licence header",
        "Every file starts with it.",
        &["build.rs"],
    );
    assert_eq!(
        shown(&give(&s, &mut d, &one, &paths(&["build.rs"])).unwrap()),
        ["d-0004#1"]
    );
    assert!(give(&s, &mut d, &one, &paths(&["build.rs"])).is_none());
}

#[test]
fn a_new_version_brings_what_changed_and_nothing_else() {
    let mut s = memory();
    let mut d = Deliveries::in_memory().unwrap();
    let (one, ask) = (scope("one"), paths(&["src/seats/hold.rs"]));
    give(&s, &mut d, &one, &ask).unwrap();
    let before = d.delivered(&one).unwrap();
    rewrite(
        &mut s,
        "spec-seats",
        "## Mandatory rules\n\n- A paid seat is never dropped.\n\n## Seats\n\n- Dogs sit on the deck.\n- A seat is held for twenty minutes.\n- Children sit next to an adult.",
    );
    let new = give(&s, &mut d, &one, &ask).unwrap();
    assert!(
        new.text.contains("twenty minutes") && new.text.contains("Dogs"),
        "{}",
        new.text
    );
    assert!(
        !new.text.contains("Children") && !new.text.contains("never dropped"),
        "{}",
        new.text
    );
    assert!(give(&s, &mut d, &one, &ask).is_none());

    // What is kept names the source, the record, the chunk and the version.
    let spec = s.record("spec-seats").unwrap();
    assert!(before.iter().all(|i| i.source.is_none() && i.version != spec.version));
    let after = d.delivered(&one).unwrap();
    assert_eq!(&after[..before.len()], &before[..]);
    assert!(
        after[before.len()..]
            .iter()
            .all(|i| i.record == "spec-seats" && i.version == spec.version)
    );
}

#[test]
fn a_new_conflict_brings_its_record_again() {
    let mut s = memory();
    let mut d = Deliveries::in_memory().unwrap();
    let (one, ask) = (scope("one"), paths(&["src/seats/hold.rs"]));
    give(&s, &mut d, &one, &ask).unwrap();
    let n = NewConflict {
        a: "d-0001".into(),
        b: "d-0002".into(),
        reason: "Both want the deck.".into(),
        author: "agent".into(),
        human: false,
        at: "2026-12-25".into(),
    };
    s.add_conflict(&cfg(), n).unwrap();
    let again = give(&s, &mut d, &one, &ask).unwrap();
    assert!(again.text.contains("## Open conflicts") && again.text.contains("Both want the deck."));
    assert_eq!(shown(&again), ["d-0001#1", "d-0002#1"], "the record and the other side");
    assert!(give(&s, &mut d, &one, &ask).is_none());
}

#[test]
fn weak_matches_say_nothing() {
    let mut s = memory();
    for i in 0..12 {
        put(
            &mut s,
            "decision",
            "ships",
            &format!("Rope {i}"),
            &format!("Rope {i} is checked on the pier each week."),
            &[],
        );
    }
    let mut d = Deliveries::in_memory().unwrap();
    let one = scope("one");
    // `lb context` shows what little there is; nobody asked here.
    let weak = query("why does the pier printer use so much blue ink");
    assert!(!s.context(&weak).unwrap().pieces.is_empty());
    for ask in [
        weak,
        query("quantum flamingo"),
        paths(&["docs/readme.txt"]),
        Ask::default(),
    ] {
        assert!(give(&s, &mut d, &one, &ask).is_none(), "{ask:?}");
    }
    assert!(d.delivered(&one).unwrap().is_empty());
    let strong = give(&s, &mut d, &one, &query("white paint")).unwrap();
    assert_eq!(shown(&strong), ["d-0002#1"], "{}", strong.text);
}

#[test]
fn the_budget_and_the_bytes_hold_for_the_whole_text() {
    let mut s = memory();
    for i in 0..60 {
        let body = format!("Choice {i} about seats holds for every ship of the line, in summer and in winter.");
        put(&mut s, "decision", "seats", &format!("Seat choice {i}"), &body, &[]);
    }
    let ask = |budget| Ask {
        budget,
        decisions: 60,
        ..paths(&["src/seats/hold.rs"])
    };
    for (budget, max_bytes) in [
        (200, 0),
        (400, 0),
        (1000, 0),
        (4000, 0),
        (0, 0),
        (4000, 3000),
        (2000, 1200),
    ] {
        let mut d = Deliveries::in_memory().unwrap();
        let (one, ask) = (scope("one"), ask(budget));
        let o = Occasion {
            max_bytes,
            ..occasion(&one, &ask, NOW)
        };
        let got = s.deliver(&mut d, &o, &[], None, "").unwrap().unwrap();
        let most = if budget == 0 { DEFAULT_BUDGET } else { budget };
        assert_eq!(got.tokens, recount(&got.text));
        assert!(got.tokens <= most, "{} over {most}", got.tokens);
        assert!(max_bytes == 0 || got.text.len() <= max_bytes, "{}", got.text.len());
        assert!(
            got.text.contains("A paid seat is never dropped"),
            "the mandatory rules stay"
        );
        // It is filled, not cut short.
        if max_bytes == 0 && got.context.omissions.len() > 1 {
            assert!(got.tokens * 10 > most * 8, "{} of {most}", got.tokens);
        }
        // The rest of the area does not come drop by drop.
        d.confirm(&got).unwrap();
        assert!(s.deliver(&mut d, &o, &[], None, "").unwrap().is_none());
    }
    // Too little for the mandatory rules: the error of every context, and nothing is claimed.
    let mut d = Deliveries::in_memory().unwrap();
    let (one, small) = (scope("one"), ask(30));
    let e = s
        .deliver(&mut d, &occasion(&one, &small, NOW), &[], None, "")
        .unwrap_err();
    let Error::Budget { budget: 30, minimum } = e else {
        panic!("{e}")
    };
    let enough = ask(minimum + 5);
    assert!(
        s.deliver(&mut d, &occasion(&one, &enough, NOW), &[], None, "")
            .unwrap()
            .is_some()
    );
}

#[test]
fn a_delivery_that_fails_or_runs_out_of_time_comes_again() {
    let s = memory();
    let mut d = Deliveries::in_memory().unwrap();
    let (one, ask) = (scope("one"), paths(&["src/seats/hold.rs"]));
    let at = |d: &mut Deliveries, now| s.deliver(d, &occasion(&one, &ask, now), &[], None, "").unwrap();
    let first = at(&mut d, NOW).unwrap();
    assert!(d.delivered(&one).unwrap().is_empty(), "claimed is not delivered");
    assert!(at(&mut d, NOW + 999).is_none(), "another event is giving it");
    // Nobody confirmed it.
    let second = at(&mut d, NOW + 1000).unwrap();
    assert_eq!(second.text, first.text);
    d.release(&second).unwrap();
    let third = at(&mut d, NOW + 1001).unwrap();
    d.confirm(&third).unwrap();
    assert!(at(&mut d, NOW + 90 * DAY).is_none());
    assert_eq!(d.delivered(&one).unwrap(), third.items);
    d.prune(NOW + 1000).unwrap();
    assert!(!d.delivered(&one).unwrap().is_empty(), "not old enough");
    d.prune(NOW + 2 * DAY).unwrap();
    assert!(d.delivered(&one).unwrap().is_empty());
}

#[test]
fn events_at_once_bring_each_text_once() {
    let dir = tempfile::tempdir().unwrap();
    let (store, state) = (dir.path().join("store.db"), dir.path().join("sessions.db"));
    ferry(&mut Store::open(&store, &cfg()).unwrap());
    let start = Barrier::new(8);
    let texts: Vec<Option<String>> = std::thread::scope(|t| {
        let runs: Vec<_> = (0..8)
            .map(|_| {
                t.spawn(|| {
                    let s = Store::open(&store, &cfg()).unwrap();
                    let mut d = Deliveries::open(&state, Duration::from_secs(10)).unwrap();
                    start.wait();
                    give(&s, &mut d, &scope("one"), &paths(&["src/seats/hold.rs"])).map(|d| d.text)
                })
            })
            .collect();
        runs.into_iter().map(|r| r.join().unwrap()).collect()
    });
    assert_eq!(texts.iter().flatten().count(), 1, "{texts:?}");
}

#[test]
fn a_damaged_file_is_made_anew() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("deep/sessions.db");
    let s = memory();
    let (one, ask) = (scope("one"), paths(&["src/seats/hold.rs"]));
    let open = || Deliveries::open(&state, Duration::from_secs(1)).unwrap();
    give(&s, &mut open(), &one, &ask).unwrap();
    assert!(give(&s, &mut open(), &one, &ask).is_none(), "it is kept in the file");
    std::fs::write(
        &state,
        "this is not a database, and it is long enough to be looked at".repeat(20),
    )
    .unwrap();
    assert!(give(&s, &mut open(), &one, &ask).is_some());
}

#[test]
fn included_memories_are_told_apart() {
    let (mut s, mut port, mut yard) = (
        memory(),
        Store::in_memory(&cfg()).unwrap(),
        Store::in_memory(&cfg()).unwrap(),
    );
    for other in [&mut port, &mut yard] {
        put(
            other,
            "decision",
            "",
            "Crane radio channel",
            "The crane radio channel is nine.",
            &[],
        );
    }
    put(
        &mut s,
        "decision",
        "ships",
        "Crane radio check",
        "The crane radio channel is checked daily.",
        &[],
    );
    let mut d = Deliveries::in_memory().unwrap();
    let (one, ask) = (scope("one"), query("crane radio channel"));
    let give = |d: &mut Deliveries, others: &[(&str, &Store)]| {
        let got = s.deliver(d, &occasion(&one, &ask, NOW), others, None, "").unwrap()?;
        d.confirm(&got).unwrap();
        Some(got)
    };
    let first = give(&mut d, &[("port", &port)]).unwrap();
    assert_eq!(shown(&first), ["d-0003#1", "port:d-0001#1"], "{}", first.text);
    let item = |source: Option<&str>, record: &str, of: &Store| DeliveredItem {
        source: source.map(Into::into),
        record: record.into(),
        chunk: 1,
        version: of.record(record).unwrap().version,
    };
    assert_eq!(
        d.delivered(&one).unwrap(),
        [item(None, "d-0003", &s), item(Some("port"), "d-0001", &port)]
    );
    assert!(give(&mut d, &[("port", &port)]).is_none());
    // The same key and text in another memory is another record.
    assert_eq!(
        shown(&give(&mut d, &[("port", &port), ("yard", &yard)]).unwrap()),
        ["yard:d-0001#1"]
    );
    rewrite(&mut port, "d-0001", "The crane radio channel is eleven.");
    let new = give(&mut d, &[("port", &port), ("yard", &yard)]).unwrap();
    assert_eq!(shown(&new), ["port:d-0001#1"]);
}

// ---- memories of earlier versions ----

fn files(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(base: &Path, dir: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
        for e in std::fs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                walk(base, &p, out);
            } else {
                let name = p.strip_prefix(base).unwrap().to_string_lossy().into_owned();
                out.insert(name, std::fs::read(&p).unwrap());
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(dir, dir, &mut out);
    out
}

/// Takes a store back to what an lb before the link index and the export notes of a host had.
fn age(store: &Path) {
    let c = rusqlite::Connection::open(store).unwrap();
    c.execute_batch(
        "DROP TABLE usage; DROP TABLE usage_runs; DROP TABLE ref_links; DROP TABLE ref_members; DROP TABLE ref_paths; DROP TABLE ref_commits; \
         DROP TABLE ref_blobs; DROP INDEX records_area; DROP TABLE landed; DROP TABLE discards; \
         DELETE FROM meta WHERE key LIKE 'refs%'; UPDATE meta SET value = '1' WHERE key = 'fts'; DELETE FROM chunks_fts; PRAGMA user_version = 5;",
    )
    .unwrap();
}

#[test]
fn an_old_store_and_its_export_are_read_and_stay_as_they_are() {
    let dir = tempfile::tempdir().unwrap();
    let (root, file) = (dir.path().join(".lorebook"), dir.path().join("git/store.db"));
    // The export as version 0.1.0 wrote it: a decision with its seal, and an area.
    let decision = {
        let mut s = memory();
        area(&mut s, "piers", None, "src/piers/**");
        put(
            &mut s,
            "decision",
            "piers",
            "Старый причал",
            "Старый причал закрыт зимой.",
            &["src/piers/old.rs"],
        );
        s.export(&cfg()).unwrap()
    };
    for (path, text) in decision.iter().map(|f| (&f.path, &f.text)) {
        std::fs::create_dir_all(root.join(path).parent().unwrap()).unwrap();
        std::fs::write(root.join(path), text).unwrap();
    }
    let before = files(&root);
    let records = {
        let mut s = Store::open(&file, &cfg()).unwrap();
        s.sync(&cfg(), &root).unwrap();
        s.records(&Filter {
            all: true,
            ..Filter::default()
        })
        .unwrap()
    };
    age(&file);

    let mut s = Store::open(&file, &cfg()).unwrap();
    s.sync(&cfg(), &root).unwrap();
    assert_eq!(
        s.records(&Filter {
            all: true,
            ..Filter::default()
        })
        .unwrap(),
        records,
        "nothing is lost"
    );
    let mut d = Deliveries::open(&file.with_file_name("sessions.db"), Duration::from_secs(1)).unwrap();
    let (secret, ask) = (
        scope("a-session-nobody-else-has"),
        paths(&["src/piers/old.rs", "src/seats/hold.rs"]),
    );
    let got = give(&s, &mut d, &secret, &ask).unwrap();
    assert!(got.text.contains("Старый причал закрыт зимой.") && got.text.contains("Ten minutes are enough"));

    // The export has the same bytes and the same order, and a new one says nothing of sessions.
    assert_eq!(files(&root), before);
    let again = s.export(&cfg()).unwrap();
    let list = |f: &[File]| f.iter().map(|f| (f.path.clone(), f.text.clone())).collect::<Vec<_>>();
    assert_eq!(list(&again), list(&decision));
    drop((s, d));
    let holds = |p: &Path| {
        let all = files(p);
        all.into_iter()
            .filter(|(_, b)| b.windows(12).any(|w| w == b"nobody-else-"))
            .map(|(n, _)| n)
            .collect::<Vec<_>>()
    };
    assert!(holds(&root).is_empty());
    let named = holds(file.parent().unwrap());
    assert!(
        !named.is_empty() && named.iter().all(|n| n.starts_with("sessions.db")),
        "{named:?}"
    );
}
