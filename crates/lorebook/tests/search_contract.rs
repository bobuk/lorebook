//! What `lb search` promises, seen from outside: the shown order of chunks, JSON, included
//! memories, replaced records and other branches. Each test has its own repositories.

use std::path::Path;
use std::process::{Command, Output};

use lorebook_core::search_eval::{Corpus, Count, Lang, SHOWN_FLOORS, below_floors, evaluate};
use lorebook_core::{Config, INIT_TEXT, Query, Store, search_many};
use serde_json::Value;

fn run(program: &str, dir: &Path, args: &[&str]) -> Output {
    let mut c = Command::new(program);
    c.args(args)
        .current_dir(dir)
        .env("HOME", dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1");
    for (k, v) in [("NAME", "t"), ("EMAIL", "t@example.invalid")] {
        c.env(format!("GIT_AUTHOR_{k}"), v).env(format!("GIT_COMMITTER_{k}"), v);
    }
    c.output().unwrap()
}

fn ok(program: &str, dir: &Path, args: &[&str]) -> String {
    let out = run(program, dir, args);
    assert!(
        out.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

fn lb(dir: &Path, args: &[&str]) -> String {
    ok(env!("CARGO_BIN_EXE_lb"), dir, args)
}

fn hits(dir: &Path, args: &[&str]) -> Vec<Value> {
    let mut a = vec!["search", "--json"];
    a.extend(args);
    let v: Value = serde_json::from_str(&lb(dir, &a)).unwrap();
    v["hits"].as_array().unwrap().clone()
}

fn places(hits: &[Value]) -> Vec<String> {
    hits.iter()
        .map(|h| format!("{}#{}", h["key"].as_str().unwrap(), h["n"]))
        .collect()
}

fn project(dir: &Path) {
    std::fs::create_dir_all(dir).unwrap();
    ok("git", dir, &["init", "-q", "-b", "main"]);
    lb(dir, &["init"]);
    lb(dir, &["area", "add", "core", "--title", "Core", "--about", "The core."]);
}

fn add(dir: &Path, title: &str, text: &str, more: &[&str]) {
    let mut a = vec!["add", "--area", "core", "--title", title, "--text", text];
    a.extend(more);
    lb(dir, &a);
}

/// The corpus asked through the program: its places are the library's, and they are as good
/// as the floors of the places, which count a second chunk of a record as a place.
#[test]
fn the_shown_order_is_the_library_order_and_good_enough() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path();
    ok("git", p, &["init", "-q"]);
    std::fs::write(p.join("lorebook.toml"), INIT_TEXT).unwrap();
    let (c, cfg) = (Corpus::bundled().unwrap(), Config::parse(INIT_TEXT).unwrap());
    let mut s = Store::in_memory(&cfg).unwrap();
    s.load(&cfg, &c.areas, &c.records).unwrap();
    let files = s.export(&cfg).unwrap();
    s.write_export(&p.join(&cfg.root), &files).unwrap();
    lb(p, &["sync"]);
    // The processes run side by side; their answers are counted in order after that.
    let texts: Vec<&str> = c
        .questions
        .iter()
        .flat_map(|q| [q.ru.as_str(), q.en.as_str()])
        .collect();
    let answers: Vec<Vec<Value>> = std::thread::scope(|t| {
        let parts: Vec<_> = texts
            .chunks(texts.len().div_ceil(6))
            .map(|part| t.spawn(|| part.iter().map(|text| hits(p, &[text])).collect::<Vec<_>>()))
            .collect();
        parts.into_iter().flat_map(|h| h.join().unwrap()).collect()
    });
    let mut answers = answers.into_iter();
    let mut twice = 0;
    let shown = evaluate(&c.questions, Count::Places, |lang, q| {
        let text = match lang {
            Lang::Ru => &q.ru,
            Lang::En => &q.en,
        };
        let found = answers.next().unwrap();
        let q = Query {
            text: text.clone(),
            ..Query::default()
        };
        let library: Vec<String> = search_many(&[(None, &s)], &q)?
            .into_iter()
            .map(|(_, h)| format!("{}#{}", h.key, h.n))
            .collect();
        assert_eq!(places(&found), library, "«{text}»");
        let keys: Vec<String> = found.iter().map(|h| h["key"].as_str().unwrap().into()).collect();
        twice += usize::from((1..keys.len().min(5)).any(|i| keys[..i].contains(&keys[i])));
        Ok(keys)
    })
    .unwrap();
    assert!(twice > 0, "a record does take two of the first five places somewhere");
    assert_eq!(below_floors(&shown, SHOWN_FLOORS), Vec::<String>::new());
}

#[test]
fn json_and_text_show_the_same_chunks() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path();
    project(p);
    add(
        p,
        "Deploy only from main",
        "No deploys from branches.\n\n## Why\n\nA deploy went wrong.",
        &[],
    );
    add(p, "Dark theme", "The app starts dark.", &[]);
    let found = hits(p, &["deploy"]);
    assert_eq!(places(&found), ["d-0001#1", "d-0001#2"]);
    let mut fields: Vec<&str> = found[0].as_object().unwrap().keys().map(String::as_str).collect();
    fields.sort();
    assert_eq!(
        fields,
        [
            "area", "chunk", "heading", "key", "kind", "n", "score", "state", "text", "title", "tokens"
        ]
    );
    let text = lb(p, &["search", "deploy"]);
    let heads: Vec<&str> = text.lines().filter(|l| l.starts_with("d-")).collect();
    assert!(heads[0].starts_with("d-0001#1 Deploy only from main · "), "{text}");
    assert!(
        heads[1].starts_with("d-0001#2 Deploy only from main · Why · "),
        "{text}"
    );
    // Words apart or as one question, in either language.
    assert_eq!(places(&hits(p, &["тёмная", "тема"])), ["d-0002#1"]);
    assert_eq!(places(&hits(p, &["тёмная тема?"])), ["d-0002#1"]);
    assert_eq!(places(&hits(p, &["deploy", "--limit", "1"])), ["d-0001#1"]);
    assert!(hits(p, &["deploy", "--kind", "spec"]).is_empty());
    assert_eq!(lb(p, &["search", "zzzz"]).trim(), "nothing found");
}

#[test]
fn included_memories_are_ranked_with_this_one() {
    let d = tempfile::tempdir().unwrap();
    let (main, sub) = (d.path().join("main"), d.path().join("sub"));
    project(&main);
    project(&sub);
    // "Ferry" is in every record there and in one here; "seat" is the other way round.
    for i in 0..6 {
        add(&main, &format!("Ferry {i}"), "The ferry waits.", &[]);
        add(&sub, &format!("Seat {i}"), "The seat is free.", &[]);
    }
    add(&main, "A seat on the ferry", "One seat of the ferry is kept.", &[]);
    add(
        &main,
        "Seats are painted",
        "Each seat is blue.",
        &["--replaces", "d-0001"],
    );
    add(
        &sub,
        "The ferry seat map",
        "It is drawn by hand.",
        &["--replaces", "d-0001"],
    );
    let cfg = sub.join("lorebook.toml");
    let text = std::fs::read_to_string(&cfg).unwrap();
    std::fs::write(
        &cfg,
        format!("{text}\n[[include]]\nname = \"main\"\npath = \"../main\"\n"),
    )
    .unwrap();

    let found = hits(&sub, &["ferry seat", "--limit", "50"]);
    let first: Vec<&str> = found[..2].iter().map(|h| h["key"].as_str().unwrap()).collect();
    assert!(first.contains(&"main:d-0007") && first.contains(&"d-0007"), "{first:?}");
    let scores: Vec<f64> = found.iter().map(|h| h["score"].as_f64().unwrap()).collect();
    assert!(scores.windows(2).all(|w| w[0] <= w[1]), "{scores:?}");
    assert!(found.iter().all(|h| h["state"] == "active"));
    assert_eq!(places(&hits(&sub, &["карта мест"]))[0], "d-0007#1", "in Russian too");

    let all = hits(&sub, &["ferry seat", "--limit", "50", "--all"]);
    let states: Vec<&str> = all.iter().map(|h| h["state"].as_str().unwrap()).collect();
    let old = states.iter().position(|s| *s == "replaced").unwrap();
    assert_eq!(
        places(&all[..old]),
        places(&found),
        "active ones first, in the same order"
    );
    assert!(states[old..].iter().all(|s| *s == "replaced"));
    let mut names: Vec<&str> = all[old..].iter().map(|h| h["key"].as_str().unwrap()).collect();
    names.sort();
    assert_eq!(names, ["d-0001", "main:d-0001"], "the replaced ones of both memories");
    assert!(
        hits(&sub, &["ferry", "--area", "core", "--limit", "50"])
            .iter()
            .all(|h| !h["key"].as_str().unwrap().contains(':')),
        "an area names areas of this memory only"
    );
}

#[test]
fn other_branches_are_searched_the_same_way() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path();
    let commit = |m: &str| {
        ok("git", p, &["add", "-A"]);
        ok("git", p, &["commit", "-qm", m]);
    };
    project(p);
    add(p, "Deploy only from main", "No deploys from branches.", &[]);
    commit("start");
    ok("git", p, &["checkout", "-qb", "work"]);
    add(
        p,
        "Passwords are never sent by mail",
        "A link is sent.\n\n## Why\n\nMail is read by many.",
        &[],
    );
    add(p, "Mail goes out at night", "One letter a day.", &[]);
    commit("work");
    ok("git", p, &["checkout", "-q", "main"]);
    assert!(hits(p, &["пароли по почте"]).is_empty());
    let found = places(&hits(p, &["отправляем ли пароли по почте", "--pending"]));
    assert_eq!(found[0], "work:d-0002#1", "{found:?}");
    assert!(found.iter().all(|k| k.starts_with("work:")), "{found:?}");
    assert_eq!(
        places(&hits(p, &["pasword", "--pending"]))[0],
        "work:d-0002#1",
        "a slip"
    );
    assert!(lb(p, &["search", "mail", "--pending"]).starts_with("other branches, pending:\nwork:d-000"));
}
