//! `lb mcp`: the protocol over pipes, as a client speaks it. The project is invented.

use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, Output, Stdio};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

fn lb(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_lb"))
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap()
}

fn ok(dir: &Path, args: &[&str]) -> String {
    let out = lb(dir, args);
    assert!(
        out.status.success(),
        "lb {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

/// What a command says with `--json`, on whichever stream its result goes.
fn json(dir: &Path, args: &[&str]) -> Value {
    let out = lb(dir, &[args, &["--json"]].concat());
    let said = if out.stdout.is_empty() {
        &out.stderr
    } else {
        &out.stdout
    };
    serde_json::from_slice(said).unwrap()
}

fn project() -> tempfile::TempDir {
    let d = tempfile::tempdir().unwrap();
    let git = Command::new("git").args(["init", "-q"]).current_dir(d.path()).status();
    assert!(git.unwrap().success());
    let p = d.path();
    ok(p, &["init"]);
    ok(
        p,
        &[
            "area",
            "add",
            "seats",
            "--title",
            "Seats",
            "--about",
            "Seats of a ferry.",
            "--path",
            "src/seats/**",
        ],
    );
    ok(
        p,
        &[
            "add",
            "--area",
            "seats",
            "--title",
            "Hold a seat for ten minutes",
            "--text",
            "Ten minutes are enough to pay.",
        ],
    );
    d
}

struct Server {
    child: Child,
    input: Option<ChildStdin>,
    output: BufReader<ChildStdout>,
    n: u64,
}

impl Server {
    fn new(dir: &Path) -> Server {
        Server::with(dir, &["mcp"])
    }

    fn with(dir: &Path, args: &[&str]) -> Server {
        let mut child = Command::new(env!("CARGO_BIN_EXE_lb"))
            .args(args)
            .current_dir(dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        Server {
            input: child.stdin.take(),
            output: BufReader::new(child.stdout.take().unwrap()),
            child,
            n: 0,
        }
    }

    fn send(&mut self, line: &str) {
        let input = self.input.as_mut().unwrap();
        input.write_all(line.as_bytes()).unwrap();
        input.flush().unwrap();
    }

    fn receive(&mut self) -> Value {
        let mut line = String::new();
        self.output.read_line(&mut line).unwrap();
        assert!(line.ends_with('\n'), "a whole line: {line:?}");
        serde_json::from_str(&line).unwrap()
    }

    fn ask(&mut self, method: &str, params: Value) -> Value {
        self.n += 1;
        let m = json!({ "jsonrpc": "2.0", "id": self.n, "method": method, "params": params });
        self.send(&format!("{m}\n"));
        let a = self.receive();
        assert_eq!((&a["jsonrpc"], &a["id"]), (&json!("2.0"), &json!(self.n)), "{a}");
        a
    }

    /// The result of a tool: whether it failed, its text and its JSON.
    fn call(&mut self, tool: &str, args: Value) -> (bool, String, Value) {
        let a = self.ask("tools/call", json!({ "name": tool, "arguments": args }));
        let r = &a["result"];
        assert_eq!(r["content"].as_array().map(Vec::len), Some(1), "{a}");
        assert_eq!(r["content"][0]["type"], "text");
        let text = r["content"][0]["text"].as_str().unwrap().to_string();
        (r["isError"].as_bool().unwrap(), text, r["structuredContent"].clone())
    }

    fn good(&mut self, tool: &str, args: Value) -> (String, Value) {
        let (failed, text, json) = self.call(tool, args);
        assert!(!failed, "{tool}: {text}");
        (text, json)
    }

    fn bad(&mut self, tool: &str, args: Value, exit: i64) -> (String, Value) {
        let (failed, text, json) = self.call(tool, args);
        assert!(failed, "{tool}: {text}");
        assert_eq!(json["exit"], exit, "{tool}: {json}");
        (text, json)
    }

    /// Closes the input; the rest of the output, what it said to stderr, and the time it took.
    fn end(mut self) -> (String, String, Duration) {
        let begin = Instant::now();
        drop(self.input.take());
        let (mut out, mut err) = (String::new(), String::new());
        self.output.read_to_string(&mut out).unwrap();
        self.child.stderr.take().unwrap().read_to_string(&mut err).unwrap();
        assert!(self.child.wait().unwrap().success());
        (out, err, begin.elapsed())
    }
}

/// Everything the export has, by name.
fn export(dir: &Path) -> Vec<(String, String)> {
    let list = Command::new("find")
        .args([".lorebook", "-type", "f"])
        .current_dir(dir)
        .output()
        .unwrap();
    let mut names: Vec<String> = String::from_utf8(list.stdout)
        .unwrap()
        .lines()
        .map(String::from)
        .collect();
    names.sort();
    let read = |n: String| (n.clone(), std::fs::read_to_string(dir.join(&n)).unwrap());
    names.into_iter().map(read).collect()
}

#[test]
fn a_session_starts_names_its_tools_and_ends_with_its_input() {
    let d = project();
    let mut s = Server::new(d.path());
    for (asked, given) in [
        ("2025-11-25", "2025-11-25"),
        ("2025-06-18", "2025-06-18"),
        ("2024-11-05", "2024-11-05"),
        ("1999-01-01", "2025-11-25"),
    ] {
        let who = json!({ "name": "test", "version": "1" });
        let a = s.ask(
            "initialize",
            json!({ "protocolVersion": asked, "capabilities": {}, "clientInfo": who }),
        );
        let r = &a["result"];
        assert_eq!(r["protocolVersion"], given);
        assert_eq!(
            r["serverInfo"],
            json!({ "name": "lorebook", "version": env!("CARGO_PKG_VERSION") })
        );
        assert_eq!(r["capabilities"], json!({ "tools": {} }));
        assert!(r["instructions"].as_str().unwrap().contains("Nothing comes by itself"));
    }
    s.send("{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n");
    assert_eq!(s.ask("ping", json!({}))["result"], json!({}));
    let list = s.ask("tools/list", json!({}));
    let tools = list["result"]["tools"].as_array().unwrap().clone();
    let names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["context", "search", "show", "add", "edit"]);
    for t in &tools {
        let schema = &t["inputSchema"];
        assert_eq!(
            (&schema["type"], &schema["additionalProperties"]),
            (&json!("object"), &json!(false))
        );
        for r in schema["required"].as_array().unwrap() {
            assert!(schema["properties"].get(r.as_str().unwrap()).is_some(), "{t}");
        }
        let writes = ["add", "edit"].contains(&t["name"].as_str().unwrap());
        assert_eq!(t["annotations"]["readOnlyHint"], !writes);
    }

    // A process of the session only: no socket, no process of its own, gone with its input.
    #[cfg(target_os = "linux")]
    {
        let of = Path::new("/proc").join(s.child.id().to_string());
        for fd in std::fs::read_dir(of.join("fd")).unwrap() {
            let to = std::fs::read_link(fd.unwrap().path()).unwrap_or_default();
            assert!(!to.to_string_lossy().starts_with("socket:"), "{}", to.display());
        }
        let children = std::fs::read_to_string(of.join(format!("task/{}/children", s.child.id())));
        assert_eq!(children.unwrap_or_default(), "");
    }
    #[cfg(target_os = "macos")]
    {
        let id = s.child.id().to_string();
        // Each lists what there is and says nothing when there is none.
        for (program, args) in [
            ("/usr/sbin/lsof", vec!["-nP", "-a", "-i", "-p", &id]),
            ("/usr/bin/pgrep", vec!["-P", &id]),
        ] {
            let said = Command::new(program).args(args).output().unwrap();
            assert_eq!(String::from_utf8_lossy(&said.stdout), "", "{program}");
        }
    }
    let (out, err, took) = s.end();
    assert_eq!((out.as_str(), err.as_str()), ("", ""));
    assert!(took < Duration::from_secs(5), "{took:?}");
}

#[test]
fn lines_are_messages_whatever_is_in_them() {
    let d = project();
    let mut s = Server::new(d.path());
    let mut code = |line: &str| {
        s.send(line);
        let a = s.receive();
        (a["error"]["code"].as_i64(), a["id"].clone())
    };
    let null = Value::Null;
    assert_eq!(code("{\"jsonrpc\":\n"), (Some(-32700), null.clone()));
    assert_eq!(code("\u{0}\n"), (Some(-32700), null.clone()));
    assert_eq!(code("[]\n"), (Some(-32600), null.clone()));
    assert_eq!(code("7\n"), (Some(-32600), null.clone()));
    assert_eq!(code("{\"id\":1,\"method\":\"ping\"}\n"), (Some(-32600), null.clone()));
    assert_eq!(
        code("{\"jsonrpc\":\"2.0\",\"id\":{},\"method\":\"ping\"}\n"),
        (Some(-32600), null)
    );
    assert_eq!(code("{\"jsonrpc\":\"2.0\",\"id\":\"x\"}\n"), (Some(-32600), json!("x")));
    assert_eq!(
        code("{\"jsonrpc\":\"2.0\",\"id\":\"x\",\"method\":\"resources/list\"}\n"),
        (Some(-32601), json!("x"))
    );
    let call =
        |params: &str| format!("{{\"jsonrpc\":\"2.0\",\"id\":5,\"method\":\"tools/call\",\"params\":{params}}}\n");
    assert_eq!(code(&call("{}")).0, Some(-32602));
    assert_eq!(code(&call("{\"name\":\"drop\"}")).0, Some(-32602));
    assert_eq!(code(&call("{\"name\":\"search\",\"arguments\":[]}")).0, Some(-32602));

    // Empty lines, notifications and answers have no answer; the next message has.
    s.send("\n\r\n{\"jsonrpc\":\"2.0\",\"method\":\"notifications/cancelled\"}\n{\"jsonrpc\":\"2.0\",\"id\":9,\"result\":{}}\n");
    // A message in two parts, and with CR LF.
    s.send("{\"jsonrpc\":\"2.0\",");
    std::thread::sleep(Duration::from_millis(30));
    s.send("\"id\":\"half\",\"method\":\"ping\"}\r\n");
    assert_eq!(s.receive()["id"], "half");
    // Two messages at once, then a batch of older clients.
    s.send("{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\"}\n{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"ping\"}\n");
    assert_eq!(
        (s.receive()["id"].clone(), s.receive()["id"].clone()),
        (json!(1), json!(2))
    );
    s.send("[{\"jsonrpc\":\"2.0\",\"id\":3,\"method\":\"ping\"},{\"jsonrpc\":\"2.0\",\"method\":\"x\"},{\"jsonrpc\":\"2.0\",\"id\":4,\"method\":\"no\"}]\n");
    let batch = s.receive();
    let ids: Vec<&Value> = batch.as_array().unwrap().iter().map(|a| &a["id"]).collect();
    assert_eq!(ids, [&json!(3), &json!(4)]);
    // The last line may have no end.
    s.send("{\"jsonrpc\":\"2.0\",\"id\":10,\"method\":\"ping\"}");
    let (out, err, _) = s.end();
    assert_eq!(
        (out.trim_end(), err.as_str()),
        ("{\"jsonrpc\":\"2.0\",\"id\":10,\"result\":{}}", "")
    );
}

#[test]
fn reading_says_what_the_commands_say() {
    let d = project();
    let p = d.path();
    let mut s = Server::new(p);
    let (text, value) = s.good("context", json!({ "paths": ["src/seats/hold.rs"], "query": "pay" }));
    let args = ["context", "src/seats/hold.rs", "--query", "pay"];
    assert_eq!((text.trim_end(), &value), (ok(p, &args).trim_end(), &json(p, &args)));
    let (_, whole) = s.good(
        "context",
        json!({ "paths": [p.join("src/seats/hold.rs")], "query": "pay" }),
    );
    assert_eq!(whole, value, "an absolute path");
    #[cfg(unix)]
    {
        // Through a link, as /tmp is one on macOS: the project and the file by either name.
        let away = tempfile::tempdir().unwrap();
        let link = away.path().join("link");
        std::os::unix::fs::symlink(p, &link).unwrap();
        let by_link = json!({ "paths": [link.join("src/seats/hold.rs")], "query": "pay" });
        assert_eq!(s.good("context", by_link.clone()).1, value);
        let mut other = Server::with(away.path(), &["-C", "link", "mcp"]);
        for paths in [
            by_link,
            json!({ "paths": [p.canonicalize().unwrap().join("src/seats/hold.rs")], "query": "pay" }),
        ] {
            let (text, _) = other.good("context", paths);
            assert!(text.contains("Ten minutes are enough to pay."), "{text}");
        }
        s.bad("context", json!({ "paths": [away.path().join("elsewhere.rs")] }), 2);
    }

    let (text, value) = s.good("search", json!({ "query": "ten minutes", "limit": 1 }));
    assert_eq!(value["hits"][0]["key"], "d-0001");
    assert_eq!(
        text.trim_end(),
        ok(p, &["search", "ten", "minutes", "--limit", "1"]).trim_end()
    );
    for (args, command) in [
        (json!({ "target": "d-0001" }), vec!["show", "d-0001"]),
        (
            json!({ "target": "d-0001", "full": true }),
            vec!["show", "d-0001", "--full"],
        ),
        (json!({ "target": "d-0001#1" }), vec!["show", "d-0001#1"]),
    ] {
        let (text, value) = s.good("show", args);
        assert_eq!(
            (text.trim_end(), &value),
            (ok(p, &command).trim_end(), &json(p, &command))
        );
    }

    // Errors have the words and the code of the commands.
    let (text, e) = s.bad("show", json!({ "target": "d-0099" }), 3);
    assert_eq!(e, json(p, &["show", "d-0099"]));
    assert_eq!(e["error"], text);
    let (_, e) = s.bad("context", json!({ "paths": ["src/seats/hold.rs"], "budget": 1 }), 6);
    assert_eq!(e, json(p, &["context", "src/seats/hold.rs", "--budget", "1"]));
    assert!(e["minimum_budget"].as_u64().unwrap() > 1, "{e}");
    s.bad("context", json!({}), 6);
    s.bad("context", json!({ "paths": ["../elsewhere"] }), 2);
    for (tool, args, says) in [
        ("search", json!({}), "the argument query is missing"),
        ("search", json!({ "query": 7 }), "the argument query must be a text"),
        (
            "search",
            json!({ "query": "a", "limit": -1 }),
            "the argument limit must be a whole number",
        ),
        (
            "search",
            json!({ "query": "a", "budget": 1 }),
            "no argument named budget",
        ),
        (
            "context",
            json!({ "paths": "src" }),
            "the argument paths must be a list of texts",
        ),
    ] {
        assert_eq!(s.bad(tool, args, 2).0, says);
    }
    // It is alive after all of them.
    s.good("search", json!({ "query": "seat" }));
}

#[test]
fn writes_are_kept_and_stale_ones_refused() {
    let d = project();
    let p = d.path();
    let mut s = Server::new(p);
    let new = json!({
        "title": "A held seat has a mark", "text": "\nThe seat map shows a held seat in grey.\n\n## Why\n\nPeople asked.\n\n",
        "area": "seats", "why": ["d-0001"], "refs": ["src/seats/"],
    });
    std::fs::create_dir_all(p.join("src/seats")).unwrap();
    std::fs::write(p.join("src/seats/map.rs"), "").unwrap();
    let (text, value) = s.good("add", new);
    assert!(text.starts_with("d-0002 "), "{text}");
    // Another process sees it, and git will.
    let shown = json(p, &["show", "d-0002"]);
    let version = shown["record"]["version"].as_str().unwrap().to_string();
    assert_eq!(value["version"], version.as_str(), "{value}");
    assert_eq!(
        shown["record"]["body"],
        "The seat map shows a held seat in grey.\n\n## Why\n\nPeople asked."
    );
    assert_eq!(
        (&shown["record"]["author"], &shown["record"]["human"]),
        (&json!("agent"), &json!(false))
    );
    let has = |words: &str| export(p).iter().any(|(_, t)| t.contains(words));
    assert!(has("The seat map shows a held seat in grey."));

    let edit = |base: &str, text: &str| json!({ "key": "d-0002", "base": base, "text": text });
    let (_, changed) = s.good("edit", edit(&version, "The seat map shows a held seat in blue."));
    assert_ne!(changed["version"], version.as_str());
    assert!(has("held seat in blue") && !has("held seat in grey"));
    // The version from before the edit is stale.
    let before = export(p);
    let (_, e) = s.bad("edit", edit(&version, "The seat map shows a held seat in red."), 5);
    assert_eq!(e, json(p, &["edit", "d-0002", "--base", &version, "--text", "x"]));
    s.bad("edit", json!({ "key": "d-0002", "text": "x" }), 2);
    let (_, e) = s.bad("add", json!({ "title": "x", "text": "x", "area": "nope" }), 6);
    assert_eq!(e, json(p, &["add", "--title", "x", "--text", "x", "--area", "nope"]));
    assert_eq!(export(p), before);

    // Like one that is there: it is saved, says so, and is no failure.
    let same =
        json!({ "title": "Hold a seat for ten minutes", "text": "Ten minutes are enough to pay.", "area": "seats" });
    let (text, value) = s.good("add", same);
    assert_eq!((&value["saved"], &value["key"]), (&json!(true), &json!("d-0003")));
    assert!(value["new_warnings"].as_u64() > Some(0), "{value}");
    assert!(
        value["diagnostics"].to_string().contains("d-0001") && text.contains("do not repeat"),
        "{text}"
    );
    let other =
        json!({ "key": "d-0003", "base": value["version"], "title": "Gulls", "text": "Gulls are not fed on board." });
    assert_eq!(s.good("edit", other).1["new_warnings"], 0);

    // A change of another process is seen by the next call.
    ok(
        p,
        &[
            "add",
            "--area",
            "seats",
            "--title",
            "Dogs sit on the deck",
            "--text",
            "Dogs sit on the deck.",
        ],
    );
    assert_eq!(
        s.good("search", json!({ "query": "dogs" })).1["hits"][0]["key"],
        "d-0004"
    );
    drop(s);
    assert!(ok(p, &["check"]).contains("memory ok"));
}

#[test]
fn a_memory_with_an_owner_is_read_only() {
    let d = project();
    let p = d.path();
    let toml = std::fs::read_to_string(p.join("lorebook.toml")).unwrap();
    for owner in ["cm", "another-host"] {
        std::fs::write(p.join("lorebook.toml"), format!("owner = \"{owner}\"\n{toml}")).unwrap();
        let before = export(p);
        let mut s = Server::new(p);
        let (_, shown) = s.good("show", json!({ "target": "d-0001" }));
        let version = &shown["record"]["version"];
        let (text, _) = s.bad("add", json!({ "title": "New", "text": "New.", "area": "seats" }), 7);
        assert!(text.contains(owner), "{text}");
        s.bad("edit", json!({ "key": "d-0001", "base": version, "text": "Other." }), 7);
        assert_eq!(export(p), before);
        for (tool, args) in [
            ("context", json!({ "paths": ["src/seats/hold.rs"] })),
            ("search", json!({ "query": "seat" })),
        ] {
            assert!(s.good(tool, args).0.contains("Hold a seat for ten minutes"), "{tool}");
        }
    }
}

#[test]
fn an_included_memory_is_read_and_never_written() {
    let (d, other) = (project(), project());
    let (p, o) = (d.path(), other.path());
    ok(
        o,
        &[
            "add",
            "--area",
            "seats",
            "--title",
            "Crane radio channel",
            "--text",
            "The crane radio channel is nine.",
        ],
    );
    let toml = std::fs::read_to_string(p.join("lorebook.toml")).unwrap();
    let include = format!(
        "{toml}\n[[include]]\nname = \"port\"\npath = {:?}\n",
        o.to_str().unwrap()
    );
    std::fs::write(p.join("lorebook.toml"), include).unwrap();
    let mut s = Server::new(p);
    let (_, found) = s.good("search", json!({ "query": "crane radio" }));
    assert_eq!(found["hits"][0]["key"], "port:d-0002", "{found}");
    assert!(
        s.good("context", json!({ "query": "crane radio channel" }))
            .0
            .contains("port:d-0002")
    );
    let (_, shown) = s.good("show", json!({ "target": "port:d-0002" }));
    let version = &shown["record"]["version"];

    let before = (export(p), export(o));
    let (text, _) = s.bad(
        "edit",
        json!({ "key": "port:d-0002", "base": version, "text": "Eleven." }),
        6,
    );
    assert!(text.contains("belongs to another repository"), "{text}");
    for list in ["replaces", "why"] {
        let mut new = json!({ "title": "New", "text": "New.", "area": "seats" });
        new[list] = json!(["port:d-0002"]);
        s.bad("add", new, 6);
    }
    assert_eq!((export(p), export(o)), before);

    // One that is not on this machine is skipped, and every answer says so.
    let toml = std::fs::read_to_string(p.join("lorebook.toml")).unwrap();
    std::fs::write(
        p.join("lorebook.toml"),
        toml.replace(o.to_str().unwrap(), "../not-there"),
    )
    .unwrap();
    let skipped = |(text, json): (String, Value)| {
        let note = json["notes"][0].as_str().unwrap().to_string();
        assert!(
            note.starts_with("include port skipped: ") && text.contains(&note),
            "{text}"
        );
    };
    skipped(s.good("search", json!({ "query": "seat" })));
    skipped(s.good("context", json!({ "query": "seat" })));
    skipped(s.good("show", json!({ "target": "d-0001" })));
    skipped(s.bad("show", json!({ "target": "port:d-0002" }), 3));
}

#[test]
fn another_folder_and_no_memory() {
    let d = project();
    let away = tempfile::tempdir().unwrap();
    let mut s = Server::with(away.path(), &["-C", d.path().to_str().unwrap(), "mcp"]);
    assert!(s.good("search", json!({ "query": "seat" })).0.contains("d-0001"));
    let mut s = Server::new(away.path());
    s.ask("initialize", json!({ "protocolVersion": "2025-06-18" }));
    let (failed, text, _) = s.call("search", json!({ "query": "seat" }));
    assert!(failed && text.contains("lb init"), "{text}");
    // The protocol is the same with --json, which every command takes.
    let mut s = Server::with(d.path(), &["mcp", "--json"]);
    assert_eq!(s.ask("ping", json!({}))["result"], json!({}));
}
