//! `lb view` from outside: the real program on 127.0.0.1, asked over plain HTTP, against what
//! the other commands of lb say about the same memory.

mod viewer;

use std::net::{TcpListener, TcpStream};
use std::os::unix::process::{CommandExt as _, ExitStatusExt as _};
use std::path::Path;
use std::process::Command;
use std::time::Duration;

use lorebook_core::{Config, Memories, Reader, Selection, States, Store, Volume};
use serde_json::{Value, json};
use viewer::{Place, Viewer, both, ferry, files, until};

/// The keys of rows or hits, with the name of their memory.
fn keys(of: &Value) -> Vec<String> {
    let full = |v: &Value| match v["memory"].as_str() {
        Some(m) => format!("{m}:{}", v["id"].as_str().unwrap()),
        None => v["id"].as_str().unwrap().to_string(),
    };
    of.as_array().unwrap().iter().map(full).collect()
}

/// What the library gives, as it looks after a trip through JSON.
fn sent(x: Value) -> Value {
    serde_json::from_str(&x.to_string()).unwrap()
}

#[test]
fn it_opens_the_browser_and_ends_with_ctrl_c() {
    let p = Place::new();
    let dir = p.project("ferry");
    // From another folder, by -C.
    let mut c = p.command(env!("CARGO_BIN_EXE_lb"), &p.path("home"));
    c.args(["-C", "../ferry", "view"]);
    let mut v = Viewer::start(c);
    assert_eq!(v.key.len(), 64, "{}", v.url);
    assert_eq!(v.first, v.url, "the first line is the address alone");
    assert!(v.line().contains("Ctrl+C"));
    // The browser gets a ticket that is good once: others can see the arguments of a program.
    let opened = until("the opener", || p.opened().strip_suffix('\n').map(String::from));
    let ticket = opened.strip_prefix(&format!("http://{}/#ticket=", v.host())).unwrap();
    assert!(ticket.len() == 64 && ticket != v.key);
    let (host, ask) = (v.host(), |what: &str, key: &str| {
        let host = v.host();
        v.send("GET", what, &[("Host", &host), ("X-Lorebook-Key", key)])
    });
    assert_eq!(ask("/api/memory", ticket).status, 403, "it is not the key");
    assert_eq!(v.send("GET", "/api/session", &[("Host", &host)]).status, 403);
    let got = ask("/api/session", ticket);
    assert_eq!(
        serde_json::from_str::<Value>(&got.body).unwrap(),
        json!({ "key": v.key })
    );
    assert_eq!(ask("/api/session", ticket).status, 403, "it is spent");
    assert_eq!(v.read("memory", &[])["project"], "ferry");
    assert!(v.silent(), "nothing to say about a browser that opened");

    // Nothing but 127.0.0.1 listens.
    for other in ["127.0.0.2", "::1"] {
        let at = std::net::SocketAddr::new(other.parse().unwrap(), v.port);
        assert!(
            TcpStream::connect_timeout(&at, Duration::from_secs(2)).is_err(),
            "{other}"
        );
    }

    let other = p.view(&dir, &["--json"]);
    assert!(other.port != v.port && other.key != v.key, "a session has its own key");
    v.interrupt();
    assert!(TcpStream::connect(("127.0.0.1", v.port)).is_err(), "nobody answers");
    until("the port to be free", || TcpListener::bind(("127.0.0.1", v.port)).ok());
    assert_eq!(other.read("memory", &[])["project"], "ferry", "the other one goes on");
}

/// A shell ignores Ctrl+C for what it starts with `&`, and so do programs that run others in the
/// background. What they start inherits that, and must not stay behind for it.
#[test]
fn ctrl_c_ends_it_also_when_its_starter_ignores_ctrl_c() {
    let p = Place::new();
    let dir = p.project("ferry");
    let mut c = p.command("sh", &dir);
    c.args(["-c", "trap '' INT; exec \"$0\" view --json", env!("CARGO_BIN_EXE_lb")]);
    let mut v = Viewer::start(c);
    assert_eq!(v.read("memory", &[])["project"], "ferry");
    assert_eq!(v.interrupt().signal(), Some(2), "a shell sees what ended it");
    assert!(TcpStream::connect(("127.0.0.1", v.port)).is_err(), "nobody answers");
}

/// A terminal sends Ctrl+C to the whole process group of lb, and the browser that lb started
/// must not be in it.
#[test]
fn ctrl_c_does_not_close_the_browser() {
    let p = Place::new();
    // It stays open, as a browser does that did not run before, and says so when lb has ended.
    let browser = "#!/bin/sh\necho open > \"$HOME/browser\"\nn=0\n\
        while [ ! -e \"$HOME/ended\" ] && [ $n -lt 600 ]; do sleep 0.05; n=$((n + 1)); done\n\
        echo still open > \"$HOME/browser\"\n";
    for name in ["xdg-open", "open"] {
        std::fs::write(p.path("bin").join(name), browser).unwrap();
    }
    let dir = p.project("ferry");
    let says = |what: &str| {
        until(what, || {
            let said = std::fs::read_to_string(p.path("home/browser")).ok()?;
            (said.trim_end() == what).then_some(())
        });
    };
    let mut c = p.command(env!("CARGO_BIN_EXE_lb"), &dir);
    // A group of its own, as a shell gives to what it runs in a terminal.
    c.arg("view").process_group(0);
    let mut v = Viewer::start(c);
    says("open");
    let group = format!("-{}", v.child.id());
    assert!(
        Command::new("kill")
            .args(["-INT", "--", &group])
            .status()
            .unwrap()
            .success()
    );
    until("the end of lb view", || v.child.try_wait().unwrap());
    std::fs::write(p.path("home/ended"), "").unwrap();
    says("still open");
}

#[test]
fn it_goes_on_when_the_browser_does_not_open() {
    let p = Place::new();
    let dir = p.project("ferry");
    let mut c = p.command(env!("CARGO_BIN_EXE_lb"), &dir);
    c.arg("view").env("OPENER_EXIT", "3");
    let v = Viewer::start(c);
    let note = loop {
        let l = v.line();
        if l.starts_with("stderr: ") {
            break l;
        }
    };
    assert!(note.contains("the browser did not open"), "{note}");
    assert_eq!(v.read("memory", &[])["project"], "ferry");
}

#[test]
fn json_is_one_line_and_opens_nothing() {
    let p = Place::new();
    let dir = p.project("ferry");
    let mut v = p.view(&dir, &["--json"]);
    assert_eq!(
        serde_json::from_str::<Value>(&v.first).unwrap(),
        json!({ "ready": true, "url": v.url })
    );
    assert_eq!(v.read("memory", &[])["areas"], json!([]));
    v.interrupt();
    assert!(v.silent(), "one line and nothing else");
    assert_eq!(p.opened(), "");

    // Errors before the start are those of every command.
    let fails = |dir: &Path, code: i32| {
        let out = p
            .command(env!("CARGO_BIN_EXE_lb"), dir)
            .args(["view", "--json"])
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(code), "{}", both(&out));
        let e: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(e["exit"], code);
        e["error"].as_str().unwrap().to_string()
    };
    assert!(fails(&p.path("home"), 3).contains("no lorebook.toml"));
    p.lb(&dir, &["area", "add", "a", "--title", "A"]);
    std::fs::write(dir.join(".lorebook/areas/a.md"), "<<<<<<< ours\n").unwrap();
    fails(&dir, 6);
    std::fs::write(dir.join("lorebook.toml"), "format = 9\n").unwrap();
    fails(&dir, 6);
}

#[test]
fn only_the_page_itself_can_read() {
    let p = Place::new();
    let dir = p.project("ferry");
    p.lb(&dir, &["add", "--title", "Secretive", "--text", "Only for the page."]);
    let v = p.view(&dir, &["--json"]);
    let (host, own) = (v.host(), format!("http://{}", v.host()));
    let good = [("Host", host.as_str()), ("X-Lorebook-Key", v.key.as_str())];
    let with = |more: &[(&'static str, &str)]| {
        let mut h: Vec<(&str, &str)> = good.to_vec();
        for (k, x) in more {
            h.retain(|(name, _)| name != k);
            if !x.is_empty() {
                h.push((k, x));
            }
        }
        v.send("GET", "/api/records", &h)
    };
    assert_eq!(with(&[]).status, 200);
    assert_eq!(with(&[("Origin", &own), ("Sec-Fetch-Site", "same-origin")]).status, 200);

    let wrong = "0".repeat(64);
    let localhost = format!("localhost:{}", v.port);
    let refused: &[&[(&'static str, &str)]] = &[
        &[("X-Lorebook-Key", "")],
        &[("X-Lorebook-Key", &wrong)],
        &[("X-Lorebook-Key", &v.key[..63])],
        &[("Host", "")],
        &[("Host", "127.0.0.1")],
        &[("Host", "ferry.example")],
        &[("Host", &localhost)],
        &[("Origin", "https://ferry.example")],
        &[("Origin", "http://127.0.0.1:1")],
        &[("Origin", "null")],
        &[("Sec-Fetch-Site", "cross-site")],
        &[("Sec-Fetch-Site", "same-site")],
    ];
    for h in refused {
        let r = with(h);
        assert_eq!(r.status, 403, "{h:?}");
        assert!(!r.body.contains("Secretive") && !r.body.contains(&v.key), "{h:?}");
    }
    let twice = format!(
        "GET /api/records HTTP/1.1\r\nHost: {host}\r\nHost: x\r\nX-Lorebook-Key: {}\r\n\r\n",
        v.key
    );
    assert_eq!(v.raw(&twice).status, 403);
    // The key counts in the header only.
    let r = v.send("GET", &format!("/api/records?key={}", v.key), &[("Host", &host)]);
    assert_eq!(r.status, 403);
    // The page has no memory in it, and another site cannot even open it.
    for path in ["/", "/app.js", "/style.css"] {
        let r = v.send("GET", path, &[("Host", &host), ("Sec-Fetch-Site", "none")]);
        assert_eq!(r.status, 200);
        assert!(!r.body.contains(&v.key) && !r.body.contains("Secretive"));
        let cross = v.send("GET", path, &[("Host", &host), ("Sec-Fetch-Site", "cross-site")]);
        assert_eq!(cross.status, 403);
        assert_eq!(v.send("GET", path, &[("Host", "ferry.example")]).status, 403);
    }

    for method in ["POST", "PUT", "PATCH", "DELETE", "OPTIONS", "HEAD"] {
        let r = v.send(method, "/api/records", &good);
        assert_eq!(r.status, 405, "{method}");
        assert!(r.head.contains("allow: get"));
    }
    let body = format!(
        "POST /api/record HTTP/1.1\r\nHost: {host}\r\nX-Lorebook-Key: {}\r\nContent-Length: 5\r\n\r\nhello",
        v.key
    );
    assert_eq!(v.raw(&body).status, 405);

    for path in [
        "/lorebook.toml",
        "/../lorebook.toml",
        "/%2e%2e/lorebook.toml",
        "/.lorebook/decisions/d-0001.md",
        "/api/",
        "/api/../lorebook.toml",
        "/api/file?path=/etc/hosts",
        "//etc/hosts",
    ] {
        let r = v.send("GET", path, &good);
        assert_eq!(r.status, 404, "{path}");
        assert!(!r.body.contains("format = 1") && !r.body.contains("Only for"), "{path}");
    }
    assert_eq!(v.api("record", &[("id", "../../lorebook.toml")]).0, 404);
    assert_eq!(v.api("record", &[("id", "d-0001"), ("memory", "../ferry")]).0, 404);
    assert_eq!(v.api("record", &[]).0, 400);
    assert_eq!(v.api("records", &[("state", "open")]).0, 400);
    assert_eq!(v.api("records", &[("in", "port")]).0, 400);
    assert_eq!(v.api("search", &[]).0, 400);
    assert_eq!(v.raw("nonsense\r\n\r\n").status, 400);
    assert_eq!(
        v.raw(&format!("GET / HTTP/1.1\r\nX: {}", "x".repeat(20_000))).status,
        400
    );

    // What every answer says, also a refusal.
    for r in [with(&[]), with(&[("Host", "x")]), v.send("GET", "/", &good[..1])] {
        for h in [
            "cache-control: no-store",
            "content-security-policy: default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self';",
            "frame-ancestors 'none'",
            "x-content-type-options: nosniff",
            "referrer-policy: no-referrer",
            "x-dns-prefetch-control: off",
            "cross-origin-resource-policy: same-origin",
        ] {
            assert!(r.head.contains(h), "{h}: {}", r.head);
        }
        assert!(!r.head.contains("access-control") && !r.head.contains("set-cookie"));
    }
    assert!(v.child.id() > 0 && v.read("records", &[])["records"][0]["title"] == "Secretive");
}

/// Everything the viewer can be asked about a memory.
fn read_all(v: &Viewer) {
    v.read("memory", &[]);
    v.read("search", &[("q", "seat"), ("state", "all")]);
    let all = v.read("records", &[("state", "all")]);
    for r in all["records"].as_array().unwrap() {
        let mut ask = vec![("id", r["id"].as_str().unwrap())];
        ask.extend(r["memory"].as_str().map(|m| ("memory", m)));
        v.read("record", &ask);
        v.read("history", &ask);
    }
}

#[test]
fn reading_changes_nothing() {
    let p = Place::new();
    let dir = ferry(&p);
    let state = || {
        let mut shown = Vec::new();
        for d in [&dir, &p.path("port")] {
            for r in p.json(d, &["list", "--all"]).as_array().unwrap() {
                shown.push(p.json(d, &["show", r["key"].as_str().unwrap()]));
            }
        }
        let git = p.ok("git", &dir, &["status", "--porcelain"]);
        (files(&dir), files(&p.path("port")), shown, git)
    };
    let before = state();
    let mut v = p.view(&dir, &["--json"]);
    read_all(&v);
    let note = v.read("record", &[("id", "note-rota")]);
    assert_eq!(note["exported"], false);
    assert_eq!(v.read("history", &[("id", "note-rota")]), json!({ "state": "local" }));
    v.interrupt();
    assert!(before == state(), "records, configuration and export are as they were");
    assert!(!files(&dir).keys().any(|f| f.to_string_lossy().contains("rota")));
    assert_eq!(p.lb(&dir, &["check"]).trim(), "memory ok");
}

/// The store of lorebook 0.1.2 (schema 6), with a record that only the store has.
const OLD_STORE: &str = include_str!("viewer/store_0_1_2.sql");

#[test]
fn an_older_store_and_export_are_read_and_kept() {
    let p = Place::new();
    let dir = p.project("old");
    let toml = std::fs::read_to_string(dir.join("lorebook.toml")).unwrap();
    std::fs::write(
        dir.join("lorebook.toml"),
        format!("{toml}\n[kinds.note]\nfolder = \"notes\"\nkey = \"note-{{slug}}\"\nexport = false\n"),
    )
    .unwrap();
    // The export as 0.1.2 left it; no part of it came later.
    let write = |path: &str, text: &str| {
        let f = dir.join(".lorebook").join(path);
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(f, text).unwrap();
    };
    std::fs::create_dir_all(dir.join("src/train")).unwrap();
    std::fs::write(dir.join("src/train/land.rs"), "").unwrap();
    write("areas/train.md", include_str!("viewer/export_0_1_2/train.md"));
    write("decisions/d-0001.md", include_str!("viewer/export_0_1_2/d-0001.md"));
    write("decisions/d-0002.md", include_str!("viewer/export_0_1_2/d-0002.md"));
    let store = dir.join(".git/lorebook/store.db");
    std::fs::create_dir_all(store.parent().unwrap()).unwrap();
    let _ = std::fs::remove_file(&store);
    rusqlite::Connection::open(&store)
        .unwrap()
        .execute_batch(OLD_STORE)
        .unwrap();

    let before = files(&dir);
    let v = p.view(&dir, &["--json"]);
    let all = v.read("records", &[("state", "all")]);
    assert_eq!(keys(&all["records"]), ["d-0001", "d-0002", "note-keys"]);
    read_all(&v);
    let page = v.read("record", &[("id", "d-0002")]);
    assert_eq!(page["record"]["title"], "The train deploys");
    assert_eq!(page["chain"][0]["id"], "d-0001");
    let found = v.read("search", &[("q", "кто выкатывает")]);
    assert_eq!(keys(&found["hits"])[0], "d-0002");
    assert_eq!(
        v.read("record", &[("id", "note-keys")])["record"]["body"],
        "The spare keys are in the drawer."
    );
    drop(v);
    assert!(before == files(&dir));
    assert_eq!(p.lb(&dir, &["check"]).trim(), "memory ok");
}

/// The library opened on the same stores as the program.
fn library(p: &Place, dir: &Path) -> Reader {
    let volume = |name: Option<&str>, dir: &Path| {
        let cfg = Config::parse(&std::fs::read_to_string(dir.join("lorebook.toml")).unwrap()).unwrap();
        Volume {
            name: name.map(String::from),
            store: Store::open(&dir.join(".git/lorebook/store.db"), &cfg).unwrap(),
            cfg,
            dir: dir.to_path_buf(),
        }
    };
    Reader::new(volume(None, dir), vec![volume(Some("port"), &p.path("port"))])
}

#[test]
fn it_says_what_the_commands_say() {
    let p = Place::new();
    let dir = ferry(&p);
    let port = p.path("port");
    let v = p.view(&dir, &["--json"]);
    let lib = library(&p, &dir);

    // Areas and their specs.
    let m = v.read("memory", &[]);
    let cli = p.json(&dir, &["area"]);
    let mine: Vec<Value> = m["areas"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|a| a["memory"].is_null())
        .map(|a| json!({ "area": a["area"], "records": a["records"] }))
        .collect();
    assert_eq!(json!(mine), cli);
    assert_eq!(m["areas"][0]["spec"], "spec-booking");
    assert_eq!(m["areas"][2]["memory"], "port");
    assert_eq!(m["areas"], sent(json!(lib.areas().unwrap())));
    assert_eq!(m["kinds"], json!(["decision", "note", "spec"]));

    // Lists: the order and the filters of lb list.
    type Case<'a> = (&'a [&'a str], &'a [(&'a str, &'a str)]);
    let lists: &[Case] = &[
        (&[], &[]),
        (&["--all"], &[("state", "all")]),
        (&["--area", "timetable"], &[("area", "timetable")]),
        (
            &["--area", "booking", "--all"],
            &[("area", "booking"), ("state", "all")],
        ),
        (&["--kind", "spec"], &[("kind", "spec")]),
        (&["--kind", "map"], &[("kind", "map")]),
    ];
    for (args, ask) in lists {
        let mut a = vec!["list"];
        a.extend(*args);
        let cli: Vec<String> = p
            .json(&dir, &a)
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["key"].as_str().unwrap().into())
            .collect();
        let mut ask = ask.to_vec();
        ask.push(("in", "this"));
        assert_eq!(keys(&v.read("records", &ask)["records"]), cli, "{args:?}");
    }
    assert_eq!(
        keys(&v.read("records", &[("state", "replaced")])["records"]),
        ["d-0001", "d-0003"]
    );
    assert_eq!(
        keys(&v.read("records", &[("in", "include:port")])["records"]),
        ["port:d-0001"]
    );
    assert_eq!(
        keys(&v.read("records", &[("in", "include:port"), ("area", "booking")])["records"]),
        ["port:d-0001"]
    );

    // Search: the hits, their order and their texts, in both languages, over both memories.
    type Search<'a> = (&'a str, &'a [&'a str], &'a [(&'a str, &'a str)]);
    let searches: &[Search] = &[
        ("held seat", &[], &[]),
        ("how long is a berth held", &[], &[]),
        ("почему место держат", &[], &[]),
        ("задержка рейса", &[], &[]),
        ("seat", &["--all"], &[("state", "all")]),
        ("места", &["--area", "booking"], &[("area", "booking")]),
        ("seat", &["--kind", "spec"], &[("kind", "spec")]),
        ("zzzz", &[], &[]),
    ];
    for (q, args, ask) in searches {
        let mut a = vec!["search", q, "--limit", "50"];
        a.extend(*args);
        let cli = p.json(&dir, &a);
        let mut ask = ask.to_vec();
        ask.push(("q", q));
        let http = v.read("search", &ask);
        let hits: Vec<&Value> = http["hits"].as_array().unwrap().iter().map(|h| &h["hit"]).collect();
        assert_eq!(json!(hits), cli["hits"], "{q}");
        let named: Vec<&str> = hits.iter().map(|h| h["key"].as_str().unwrap()).collect();
        assert_eq!(keys(&http["hits"]), named, "a hit knows its memory");
        assert_eq!(*q == "zzzz", hits.is_empty(), "{q}");
        let s = Selection {
            kind: ask.iter().find(|a| a.0 == "kind").map(|a| a.1.into()),
            areas: ask.iter().filter(|a| a.0 == "area").map(|a| a.1.into()).collect(),
            states: if args.contains(&"--all") {
                States::Every
            } else {
                States::Active
            },
            ..Selection::default()
        };
        assert_eq!(sent(json!(lib.search(q, &s, 50).unwrap())), http["hits"], "{q}");
    }
    let both = keys(&v.read("search", &[("q", "паром опоздал на час")])["hits"]);
    assert_eq!(both[0], "port:d-0001", "{both:?}");
    let old = v.read("search", &[("q", "seat"), ("state", "replaced")]);
    let all = v.read("search", &[("q", "seat"), ("state", "all")]);
    let of_all: Vec<&Value> = all["hits"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|h| h["hit"]["state"] == "replaced")
        .collect();
    assert_eq!(json!(of_all), old["hits"]);
    assert!(!of_all.is_empty());
    // One memory alone answers as lb does there.
    let alone = v.read("search", &[("q", "berth"), ("in", "include:port"), ("area", "booking")]);
    let there = p.json(&port, &["search", "berth", "--area", "booking"]);
    assert_eq!(
        alone["hits"].as_array().unwrap().len(),
        there["hits"].as_array().unwrap().len()
    );
    assert!(keys(&alone["hits"]).iter().all(|k| k == "port:d-0001"));

    // Records with their links; equal keys of two memories are two records.
    for (memory, id) in [
        (None, "d-0001"),
        (None, "d-0002"),
        (None, "d-0004"),
        (None, "d-0005"),
        (None, "spec-booking"),
        (None, "note-rota"),
        (Some("port"), "d-0001"),
    ] {
        let key = memory.map_or(id.to_string(), |m| format!("{m}:{id}"));
        let mut ask = vec![("id", id)];
        ask.extend(memory.map(|m| ("memory", m)));
        let mut page = v.read("record", &ask);
        // What the keys in its text lead to is for the page of the viewer alone.
        assert!(page.as_object_mut().unwrap().remove("targets").is_some());
        let cli = p.json(&dir, &["show", &key]);
        for (field, value) in cli.as_object().unwrap() {
            assert_eq!(&page[field], value, "{key} {field}");
        }
        assert_eq!(page, sent(json!(lib.page(memory, id).unwrap())));
    }
    let four = v.read("record", &[("id", "d-0004")]);
    assert_eq!(
        four["why"],
        json!([
            { "link": "why", "id": "d-0003", "title": "A seat is held for fifteen minutes", "state": "replaced" },
            { "link": "why", "id": "d-0002", "title": "A delay is told as soon as the bridge reports it", "state": "active" },
        ])
    );
    let spec = v.read("record", &[("id", "spec-booking")]);
    let named: Vec<&str> = spec["named"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["id"].as_str().unwrap())
        .collect();
    assert_eq!(named, ["d-0005", "d-0004"], "the decisions its bullets end with");
    let three = v.read("record", &[("id", "d-0003")]);
    assert_eq!(three["linked_from"][0]["id"], "d-0004");
    for id in ["d-0001", "d-0003", "d-0005"] {
        let chain = v.read("record", &[("id", id)])["chain"].clone();
        let ids: Vec<&str> = chain
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["id"].as_str().unwrap())
            .collect();
        assert_eq!(ids, ["d-0001", "d-0003", "d-0005"], "from {id}");
    }
    assert_eq!(v.api("record", &[("id", "d-0999")]).0, 404);

    // Commits, from the repository of the record's own memory.
    for id in ["d-0001", "d-0004", "spec-booking"] {
        let past = v.read("history", &[("id", id)]);
        assert_eq!(past["state"], "committed");
        assert_eq!(past["current"], true);
        assert_eq!(past["steps"], p.json(&dir, &["history", id])["steps"], "{id}");
    }
    let four = v.read("history", &[("id", "d-0004")]);
    let subjects: Vec<&str> = four["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["commit"]["subject"].as_str().unwrap())
        .collect();
    assert_eq!(
        subjects,
        [
            "Name the file that cancels a sailing",
            "Release the seats of a cancelled sailing"
        ]
    );
    let there = v.read("history", &[("id", "d-0001"), ("memory", "port")]);
    assert_eq!(there["steps"], p.json(&port, &["history", "d-0001"])["steps"]);
    assert_eq!(there["steps"][0]["commit"]["subject"], "Port: hold a berth");
    assert_eq!(
        v.read("history", &[("id", "d-0006")]),
        json!({ "state": "uncommitted" })
    );
    assert!(p.lb(&dir, &["history", "d-0006"]).contains("not committed yet"));

    // An edit that is not committed, made while the viewer runs.
    let version = three["record"]["version"].as_str().unwrap();
    p.lb(
        &dir,
        &[
            "edit",
            "d-0003",
            "--base",
            version,
            "--title",
            "A seat was held for fifteen minutes",
        ],
    );
    assert_eq!(
        v.read("record", &[("id", "d-0003")])["record"]["title"],
        "A seat was held for fifteen minutes"
    );
    assert_eq!(v.read("history", &[("id", "d-0003")])["current"], false);
    let list = lib
        .list(&Selection {
            memories: Memories::Named("port".into()),
            ..Selection::default()
        })
        .unwrap();
    assert_eq!(list.len(), 1);
}

#[test]
fn without_git_or_commits_the_rest_is_readable() {
    let p = Place::new();
    let dir = p.path("plain");
    std::fs::create_dir(&dir).unwrap();
    p.lb(&dir, &["init"]);
    p.lb(
        &dir,
        &["add", "--title", "Tea at four", "--text", "The kettle goes on at four."],
    );
    let toml = std::fs::read_to_string(dir.join("lorebook.toml")).unwrap();
    let include = "\n[[include]]\nname = \"away\"\npath = \"../away\"\n";
    std::fs::write(dir.join("lorebook.toml"), toml + include).unwrap();
    let v = p.view(&dir, &["--json"]);
    let past = v.read("history", &[("id", "d-0001")]);
    assert_eq!(past["state"], "unavailable");
    assert_eq!(past["reason"], "the project folder is not in a git checkout");
    assert_eq!(v.read("record", &[("id", "d-0001")])["record"]["title"], "Tea at four");
    assert_eq!(keys(&v.read("search", &[("q", "чай в четыре")])["hits"]), ["d-0001"]);
    assert_eq!(v.read("memory", &[])["missing"], json!(["away"]));

    // No git program at all.
    let mut c = p.command(env!("CARGO_BIN_EXE_lb"), &dir);
    c.args(["view", "--json"]).env("PATH", p.path("home"));
    let v = Viewer::start(c);
    let past = v.read("history", &[("id", "d-0001")]);
    assert_eq!(past["reason"], "the git command does not run on this computer");
    assert_eq!(v.read("record", &[("id", "d-0001")])["record"]["title"], "Tea at four");

    // A repository without a commit.
    let new = p.project("new");
    p.lb(&new, &["add", "--title", "Tea at five", "--text", "Later."]);
    let v = p.view(&new, &["--json"]);
    assert_eq!(
        v.read("history", &[("id", "d-0001")]),
        json!({ "state": "uncommitted" })
    );
}
