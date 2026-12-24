//! The ranking of search: one counterexample for each factor, the same order from every
//! public function, and the frozen floors of the evaluation corpus.

use lorebook_core::search_eval::{Corpus, Count, FLOORS, Lang, Quality, SHOWN_FLOORS, Split, below_floors, evaluate};
use lorebook_core::*;

fn cfg() -> Config {
    Config::parse("").unwrap()
}

/// A memory of decisions `(title, body)` in the area core, numbered from 1.
fn memory(records: &[(&str, &str)]) -> Store {
    let mut s = Store::in_memory(&cfg()).unwrap();
    for key in ["core", "ui"] {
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
    for (title, body) in records {
        add(&mut s, "core", title, body, &[]);
    }
    s
}

fn add(s: &mut Store, area: &str, title: &str, body: &str, replaces: &[&str]) -> Record {
    s.add(
        &cfg(),
        New {
            kind: "decision".into(),
            area: Some(area.into()),
            title: title.into(),
            body: body.into(),
            replaces: replaces.iter().map(|k| k.to_string()).collect(),
            author: "agent".into(),
            at: "2026-12-24".into(),
            ..New::default()
        },
    )
    .unwrap()
    .record
}

fn ask(text: &str) -> Query {
    Query {
        text: text.into(),
        ..Query::default()
    }
}

/// The records found, best first.
fn keys(s: &Store, text: &str) -> Vec<String> {
    let hits = s.search_records(&ask(text)).unwrap();
    hits.into_iter().map(|h| h.key).collect()
}

#[test]
fn a_title_weighs_more_than_text() {
    let s = memory(&[
        (
            "Notes of the week",
            "The parser was slow, so the parser was read again.",
        ),
        ("The parser reads one line", "Nothing else matters here."),
    ]);
    assert_eq!(keys(&s, "parser"), ["d-0002", "d-0001"]);
}

#[test]
fn the_short_part_weighs_more_than_a_section() {
    let s = memory(&[
        ("First", "Nothing to see.\n\n## Why\n\nThe parser was slow."),
        ("Second", "The parser was slow.\n\n## Why\n\nNothing to see."),
    ]);
    assert_eq!(keys(&s, "parser"), ["d-0002", "d-0001"]);
}

#[test]
fn words_side_by_side_win_over_the_same_words_apart() {
    let s = memory(&[
        ("One", "The read of a long book has a pause, and later a short timeout."),
        ("Two", "A long pause of the book has a read timeout, and later a short."),
    ]);
    assert_eq!(keys(&s, "read timeout"), ["d-0002", "d-0001"]);
    assert_eq!(keys(&s, "таймаут чтения")[0], "d-0002", "also through a translation");
}

#[test]
fn chunks_with_every_word_come_before_a_better_title() {
    let s = memory(&[
        ("Backup backup", "A backup of the backup."),
        (
            "Night job",
            "The nightly job makes a backup and then checks the archive.",
        ),
    ]);
    assert_eq!(keys(&s, "backup archive"), ["d-0002", "d-0001"]);
    let hits = s.search(&ask("backup archive")).unwrap();
    assert!(hits[0].score < -1.0 && hits.last().unwrap().score > -1.0, "{hits:?}");
}

#[test]
fn a_misspelled_word_finds_the_nearest_one_only_when_it_is_unknown() {
    let s = memory(&[
        ("The timeout is short", "Ten seconds."),
        ("The search index", "Built at night."),
        ("The form", "A form has fields."),
        ("The farm", "A farm has fields."),
    ]);
    assert_eq!(keys(&s, "tmieout")[0], "d-0001", "two letters swapped");
    assert_eq!(keys(&s, "serch indx"), ["d-0002"]);
    assert_eq!(keys(&s, "wrong feild"), ["d-0003", "d-0004"], "a slip and a plural");
    assert_eq!(keys(&s, "form"), ["d-0003"], "a word that is there is not a slip");
    assert_eq!(keys(&s, "поисковый индкес")[0], "d-0002", "a Russian slip");
    assert_eq!(keys(&s, "zzzzqqqq"), Vec::<String>::new());
    assert_eq!(keys(&s, "xyz"), Vec::<String>::new(), "short words are not guessed");
    let s = memory(&[("Port 5432", "The old port was 54321.")]);
    assert_eq!(
        keys(&s, "5433"),
        Vec::<String>::new(),
        "a number is not a slip of another one"
    );
}

#[test]
fn marks_of_letters_do_not_hide_a_word() {
    let s = memory(&[("The Café menu", "Größe matters."), ("Cars", "None.")]);
    for text in ["cafe", "café", "Größe", "grosse caf"] {
        assert_eq!(keys(&s, text), ["d-0001"], "{text}");
    }
}

#[test]
fn word_forms_meet_in_both_languages() {
    let s = memory(&[
        ("Logs are kept for a month", "Then they go."),
        ("Отчёты собираются ночью", "Каждый отчёт."),
        ("Reports", "A person wrote them."),
    ]);
    assert_eq!(keys(&s, "keep logs")[0], "d-0001", "an irregular form");
    assert_eq!(keys(&s, "writing reports")[0], "d-0003");
    assert_eq!(keys(&s, "сбор отчетов")[0], "d-0002", "ё is е, and no language is set");
    assert_eq!(keys(&s, "отчёт собираеться")[0], "d-0002");
}

#[test]
fn a_russian_question_finds_an_english_record_by_itself() {
    let s = memory(&[
        ("The password form has two fields", "Both are wide."),
        ("Passwords are never sent by mail", "A link is sent."),
        ("Mail goes out at night", "One letter a day."),
    ]);
    assert_eq!(keys(&s, "отправляем ли мы пароли по почте?")[0], "d-0002");
    // The question words add nothing; the caller's own translation still works.
    let own = Query {
        also: vec!["two fields".into()],
        ..ask("абракадабра")
    };
    assert_eq!(s.search_records(&own).unwrap()[0].key, "d-0001");
}

#[test]
fn a_name_is_found_by_its_russian_spelling() {
    let s = memory(&[
        ("Postgres holds the bookings", "One server."),
        ("Posters hang in the hall", "Two of them."),
    ]);
    assert_eq!(keys(&s, "постгрес"), ["d-0001"]);
}

#[test]
fn words_that_only_ask_do_not_rank_unless_they_are_all_there_is() {
    let s = memory(&[
        ("How we do what we do", "That is how it is and where it is."),
        ("Deploys", "They run at noon."),
    ]);
    assert_eq!(keys(&s, "how do we do a deploy"), ["d-0002"]);
    assert_eq!(keys(&s, "how we"), ["d-0001"]);
    assert!(s.search(&ask(" -- ")).unwrap().is_empty());
}

#[test]
fn equal_chunks_come_by_key_whatever_the_order_of_writing() {
    let same: Vec<(&str, &str)> = vec![("Same words", "Equal text."); 12];
    let a = memory(&same);
    let recs: Vec<Record> = a.records(&Filter::default()).unwrap();
    let mut back = recs.clone();
    back.reverse();
    let mut b = Store::in_memory(&cfg()).unwrap();
    b.load(&cfg(), &a.areas().unwrap(), &back).unwrap();
    let want: Vec<String> = (1..=8).map(|n| format!("d-{n:04}")).collect();
    assert_eq!(keys(&a, "equal"), want);
    assert_eq!(keys(&b, "equal"), want);
}

#[test]
fn replaced_records_follow_every_active_one() {
    let mut s = memory(&[("Deploy by hand", "Deploy by hand each day.")]);
    add(&mut s, "core", "The train", "It will deploy.", &["d-0001"]);
    for i in 0..3 {
        add(
            &mut s,
            "ui",
            &format!("Note {i}"),
            "Somebody asked about a deploy.",
            &[],
        );
    }
    let q = Query {
        all: true,
        ..ask("deploy by hand")
    };
    let mine: Vec<String> = s.search_records(&q).unwrap().into_iter().map(|h| h.key).collect();
    assert_eq!(mine.last().unwrap(), "d-0001", "the best match is replaced: {mine:?}");
    assert_eq!(mine.len(), 5);
    assert!(!keys(&s, "deploy by hand").contains(&"d-0001".to_string()));

    // Across memories too: a weak active match there stands before a strong replaced one here.
    let other = memory(&[("Other", "One more deploy.")]);
    let both = search_many(
        &[(None, &s), (Some("other"), &other)],
        &Query { limit: 50, ..q.clone() },
    )
    .unwrap();
    let states: Vec<State> = both.iter().map(|(_, h)| h.state).collect();
    let first_replaced = states.iter().position(|s| *s == State::Replaced).unwrap();
    assert!(
        states[first_replaced..].iter().all(|s| *s == State::Replaced),
        "{states:?}"
    );
    assert!(both[..first_replaced].iter().any(|(_, h)| h.key == "other:d-0001"));
    let plain = search_many(&[(None, &s), (Some("other"), &other)], &ask("deploy by hand")).unwrap();
    assert!(plain.iter().all(|(_, h)| h.state == State::Active));
}

/// "Train" is in every record of one memory and rare in the other. Ranked apart, the numbers
/// of the two would not compare; ranked together, they are those of one memory with all.
#[test]
fn memories_with_different_words_are_ranked_as_one() {
    let mut trains: Vec<(String, String)> = (0..30)
        .map(|i| (format!("Train {i}"), format!("The train number {i} waits.")))
        .collect();
    trains.push(("Signals".into(), "A red signal.".into()));
    let mut others: Vec<(String, String)> = (0..30)
        .map(|i| (format!("Signal {i}"), format!("The signal number {i} blinks.")))
        .collect();
    others.push(("A train".into(), "It has a red signal and a train.".into()));
    fn refs(v: &[(String, String)]) -> Vec<(&str, &str)> {
        v.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect()
    }
    let (a, b) = (memory(&refs(&trains)), memory(&refs(&others)));
    let mut all = trains.clone();
    all.extend(others.clone());
    let one = memory(&refs(&all));
    for text in ["train signal", "red train", "красный сигнал", "number 7"] {
        let q = Query {
            limit: 200,
            ..ask(text)
        };
        let joined: Vec<(String, f64)> = search_many(&[(None, &a), (Some("b"), &b)], &q)
            .unwrap()
            .into_iter()
            .map(|(_, h)| {
                let n: usize = h.key.rsplit('-').next().unwrap().parse().unwrap();
                let n = if h.key.starts_with("b:") { n + trains.len() } else { n };
                (format!("d-{n:04}#{}", h.n), h.score)
            })
            .collect();
        let single: Vec<(String, f64)> = one
            .search(&q)
            .unwrap()
            .into_iter()
            .map(|h| (format!("{}#{}", h.key, h.n), h.score))
            .collect();
        assert!(!single.is_empty());
        assert_eq!(joined, single, "«{text}»");
    }
}

#[test]
fn filters_limits_and_names_stay_as_they_were() {
    let mut s = memory(&[]);
    for i in 0..12 {
        let area = if i % 2 == 0 { "core" } else { "ui" };
        add(
            &mut s,
            area,
            &format!("Deploy {i}"),
            "Deploy one.\n\n## Why\n\nDeploy two.\n\n## How\n\nDeploy three.",
            &[],
        );
    }
    let other = memory(&[("Deploy there", "Deploy.")]);
    let of = |q: &Query| s.search(q).unwrap();
    let hits = of(&ask("deploy"));
    assert_eq!(hits.len(), 8, "8 by default");
    let most = |q: &Query| {
        let mut n = std::collections::BTreeMap::new();
        for h in of(q) {
            *n.entry(h.key).or_insert(0) += 1;
        }
        (n.len(), n.into_values().max())
    };
    let all = Query {
        limit: 100,
        ..ask("deploy")
    };
    assert_eq!(most(&all), (12, Some(2)), "2 chunks of a record by default");
    let q = Query {
        limit: 100,
        per_record: 3,
        ..ask("deploy")
    };
    assert_eq!(of(&q).len(), 36);
    let ui = of(&Query {
        areas: vec!["ui".into()],
        limit: 100,
        ..ask("deploy")
    });
    assert!(ui.len() == 12 && ui.iter().all(|h| h.area.as_deref() == Some("ui")));
    assert!(
        of(&Query {
            kind: Some("spec".into()),
            ..ask("deploy")
        })
        .is_empty()
    );
    let named = [(None, &s), (Some("there"), &other)];
    let both = search_many(
        &named,
        &Query {
            limit: 100,
            ..ask("deploy")
        },
    )
    .unwrap();
    assert!(both.iter().any(|(n, h)| *n == Some("there") && h.key == "there:d-0001"));
    let area = search_many(
        &named,
        &Query {
            areas: vec!["core".into()],
            limit: 100,
            ..ask("deploy")
        },
    )
    .unwrap();
    assert!(
        !area.is_empty() && area.iter().all(|(n, _)| n.is_none()),
        "an area names this memory"
    );
    let only = search_many(
        &[(Some("there"), &other)],
        &Query {
            areas: vec!["core".into()],
            ..ask("deploy")
        },
    );
    assert!(only.unwrap().is_empty());
}

fn corpus_store(c: &Corpus) -> Store {
    let mut s = Store::in_memory(&cfg()).unwrap();
    s.load(&cfg(), &c.areas, &c.records).unwrap();
    s
}

#[test]
fn the_public_functions_agree_and_a_longer_list_starts_the_same() {
    let c = Corpus::bundled().unwrap();
    let s = corpus_store(&c);
    for q in c.questions.iter().step_by(8) {
        for lang in [Lang::Ru, Lang::En] {
            let q = ask(q.text(lang));
            let hits = s.search(&q).unwrap();
            let many: Vec<Hit> = search_many(&[(None, &s)], &q)
                .unwrap()
                .into_iter()
                .map(|x| x.1)
                .collect();
            assert_eq!(hits, many);
            let one = s
                .search(&Query {
                    per_record: 1,
                    ..q.clone()
                })
                .unwrap();
            let recs = s.search_records(&q).unwrap();
            let pair = |k: &str, s: f64| (k.to_string(), s);
            assert_eq!(
                one.iter().map(|h| pair(&h.key, h.score)).collect::<Vec<_>>(),
                recs.iter().map(|h| pair(&h.key, h.score)).collect::<Vec<_>>()
            );
            let long = s.search(&Query { limit: 40, ..q.clone() }).unwrap();
            assert_eq!(hits[..], long[..hits.len()]);
            assert!(long.windows(2).all(|w| w[0].score <= w[1].score));
        }
    }
}

fn quality(c: &Corpus, s: &Store, count: Count) -> Quality {
    evaluate(&c.questions, count, |lang, q| {
        let q = ask(q.text(lang));
        Ok(match count {
            Count::Records => s.search_records(&q)?.into_iter().map(|h| h.key).collect(),
            Count::Places => s.search(&q)?.into_iter().map(|h| h.key).collect(),
        })
    })
    .unwrap()
}

#[test]
fn the_corpus_is_found_at_least_as_well_as_the_floors() {
    let c = Corpus::bundled().unwrap();
    let s = corpus_store(&c);
    for (count, floors) in [(Count::Records, FLOORS), (Count::Places, SHOWN_FLOORS)] {
        let q = quality(&c, &s, count);
        assert_eq!(below_floors(&q, floors), Vec::<String>::new(), "{count:?}");
        for lang in [Lang::Ru, Lang::En] {
            for split in [Split::Development, Split::HeldOut] {
                assert!(
                    floors.iter().any(|f| f.lang == lang && f.split == split),
                    "a floor for each part"
                );
            }
        }
    }
    // The same gate refuses a search that forgets the Russian.
    let worse = evaluate(&c.questions, Count::Records, |lang, q| {
        Ok(match lang {
            Lang::Ru => Vec::new(),
            Lang::En => q.expect.clone(),
        })
    })
    .unwrap();
    assert!(!below_floors(&worse, FLOORS).is_empty());
}
