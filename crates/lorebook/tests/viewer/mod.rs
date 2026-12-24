//! What the tests of `lb view` share: a place of their own (projects, a home, a browser opener
//! that only writes down what it was given), the running program and a plain HTTP client. Every
//! setting goes to the children; the environment of the test itself stays as it is.
#![allow(dead_code)]

use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::TcpStream;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Output, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use lorebook_core::{Config, New, Store};
use serde_json::Value;

/// How long the tests wait for anything that should happen soon.
pub const SOON: Duration = Duration::from_secs(30);

pub struct Place {
    dir: tempfile::TempDir,
}

impl Place {
    pub fn new() -> Place {
        let p = Place {
            dir: tempfile::tempdir().unwrap(),
        };
        for d in ["home", "bin"] {
            std::fs::create_dir(p.dir.path().join(d)).unwrap();
        }
        for name in ["xdg-open", "open"] {
            let f = p.dir.path().join("bin").join(name);
            let text = "#!/bin/sh\nprintf '%s\\n' \"$@\" >> \"$HOME/opened\"\nexit \"${OPENER_EXIT:-0}\"\n";
            std::fs::write(&f, text).unwrap();
            std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_lb"), p.dir.path().join("bin/lb")).unwrap();
        p
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    /// A program with the home, the opener and the git identity of this place.
    pub fn command(&self, program: &str, dir: &Path) -> Command {
        let mut path = self.path("bin").into_os_string();
        path.push(":");
        path.push(std::env::var_os("PATH").unwrap_or_default());
        let mut c = Command::new(program);
        c.current_dir(dir)
            .env("PATH", path)
            .env("HOME", self.path("home"))
            .env_remove("XDG_DATA_HOME")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1");
        for (k, v) in [("NAME", "Robin"), ("EMAIL", "robin@example.invalid")] {
            c.env(format!("GIT_AUTHOR_{k}"), v).env(format!("GIT_COMMITTER_{k}"), v);
        }
        c
    }

    pub fn ok(&self, program: &str, dir: &Path, args: &[&str]) -> String {
        let out = self.command(program, dir).args(args).output().unwrap();
        assert!(out.status.success(), "{program} {args:?}: {}", both(&out));
        String::from_utf8(out.stdout).unwrap()
    }

    pub fn lb(&self, dir: &Path, args: &[&str]) -> String {
        self.ok(env!("CARGO_BIN_EXE_lb"), dir, args)
    }

    pub fn json(&self, dir: &Path, args: &[&str]) -> Value {
        let mut a = args.to_vec();
        a.push("--json");
        serde_json::from_str(&self.lb(dir, &a)).unwrap()
    }

    /// A git repository with an empty memory.
    pub fn project(&self, name: &str) -> PathBuf {
        let p = self.path(name);
        std::fs::create_dir_all(&p).unwrap();
        self.ok("git", &p, &["init", "-q", "-b", "main"]);
        self.lb(&p, &["init"]);
        p
    }

    /// Adds a record (a decision unless it says another kind) through the library: a process of
    /// lb for each of many records would take most of the time of a test.
    pub fn add(&self, dir: &Path, area: &str, title: &str, text: &str, more: New) {
        let cfg = Config::parse(&std::fs::read_to_string(dir.join("lorebook.toml")).unwrap()).unwrap();
        let mut s = Store::open(&dir.join(".git/lorebook/store.db"), &cfg).unwrap();
        s.sync(&cfg, &dir.join(&cfg.root)).unwrap();
        let kind = if more.kind.is_empty() { "decision" } else { &more.kind };
        let new = New {
            kind: kind.into(),
            area: Some(area.into()),
            title: title.into(),
            body: text.into(),
            author: "agent".into(),
            at: "2026-10-05".into(),
            ..more
        };
        let done = s.add(&cfg, new).unwrap();
        let files = s.export_keys(&cfg, &done.touched).unwrap();
        s.write_export(&dir.join(&cfg.root), &files).unwrap();
    }

    pub fn commit(&self, dir: &Path, subject: &str) {
        self.ok("git", dir, &["add", "-A"]);
        self.ok("git", dir, &["commit", "-qm", subject]);
    }

    /// What the opener was given.
    pub fn opened(&self) -> String {
        std::fs::read_to_string(self.path("home/opened")).unwrap_or_default()
    }

    pub fn view(&self, dir: &Path, args: &[&str]) -> Viewer {
        let mut c = self.command(env!("CARGO_BIN_EXE_lb"), dir);
        c.arg("view").args(args);
        Viewer::start(c)
    }
}

pub fn both(out: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

/// Waits until `f` gives something.
pub fn until<T>(what: &str, mut f: impl FnMut() -> Option<T>) -> T {
    let end = Instant::now() + SOON;
    loop {
        if let Some(x) = f() {
            return x;
        }
        assert!(Instant::now() < end, "{what} did not happen in {SOON:?}");
        std::thread::sleep(Duration::from_millis(15));
    }
}

/// A running `lb view`. It is killed when the test drops it.
pub struct Viewer {
    pub child: Child,
    /// The first line it printed.
    pub first: String,
    pub url: String,
    pub port: u16,
    pub key: String,
    more: mpsc::Receiver<String>,
}

impl Viewer {
    /// Starts it and waits for the line with its address.
    pub fn start(mut c: Command) -> Viewer {
        c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = c.spawn().unwrap();
        let (tell, more) = mpsc::channel();
        let (out, err) = (child.stdout.take().unwrap(), child.stderr.take().unwrap());
        let tell_err = tell.clone();
        std::thread::spawn(move || {
            for l in BufReader::new(out).lines().map_while(Result::ok) {
                let _ = tell.send(l);
            }
        });
        std::thread::spawn(move || {
            for l in BufReader::new(err).lines().map_while(Result::ok) {
                let _ = tell_err.send(format!("stderr: {l}"));
            }
        });
        let first = loop {
            let l = more.recv_timeout(SOON).expect("lb view prints its address");
            if !l.starts_with("stderr: ") {
                break l;
            }
        };
        let url = match serde_json::from_str::<Value>(&first) {
            Ok(v) => v["url"].as_str().unwrap().to_string(),
            Err(_) => first.clone(),
        };
        let rest = url
            .strip_prefix("http://127.0.0.1:")
            .expect("an address of this computer");
        let (port, key) = rest.split_once("/#key=").expect("a key in the fragment");
        Viewer {
            port: port.parse().unwrap(),
            key: key.to_string(),
            first,
            url,
            child,
            more,
        }
    }

    /// The next line on stdout or (with `stderr: ` before it) on stderr.
    pub fn line(&self) -> String {
        self.more.recv_timeout(SOON).expect("one more line")
    }

    pub fn silent(&self) -> bool {
        self.more.try_recv().is_err()
    }

    pub fn host(&self) -> String {
        format!("127.0.0.1:{}", self.port)
    }

    /// Ctrl+C, and how the program ended.
    pub fn interrupt(&mut self) -> ExitStatus {
        let pid = self.child.id().to_string();
        assert!(Command::new("kill").args(["-INT", &pid]).status().unwrap().success());
        until("the end of lb view", || self.child.try_wait().unwrap())
    }

    pub fn send(&self, method: &str, target: &str, headers: &[(&str, &str)]) -> Reply {
        let head: String = headers.iter().map(|(k, v)| format!("{k}: {v}\r\n")).collect();
        self.raw(&format!("{method} {target} HTTP/1.1\r\n{head}\r\n"))
    }

    pub fn raw(&self, request: &str) -> Reply {
        let mut s = TcpStream::connect(("127.0.0.1", self.port)).unwrap();
        s.set_read_timeout(Some(SOON)).unwrap();
        s.write_all(request.as_bytes()).unwrap();
        let mut all = Vec::new();
        s.read_to_end(&mut all).unwrap();
        let all = String::from_utf8(all).unwrap();
        let (head, body) = all.split_once("\r\n\r\n").expect("a whole answer");
        Reply {
            status: head.split(' ').nth(1).unwrap().parse().unwrap(),
            head: head.to_ascii_lowercase(),
            body: body.to_string(),
        }
    }

    /// As the page asks: `what` with its parameters, each written for the address here.
    pub fn api(&self, what: &str, ask: &[(&str, &str)]) -> (u16, Value) {
        let query: Vec<String> = ask.iter().map(|(k, v)| format!("{k}={}", escape(v))).collect();
        let r = self.send(
            "GET",
            &format!("/api/{what}?{}", query.join("&")),
            &[("Host", &self.host()), ("X-Lorebook-Key", &self.key)],
        );
        (r.status, serde_json::from_str(&r.body).unwrap())
    }

    pub fn read(&self, what: &str, ask: &[(&str, &str)]) -> Value {
        let (status, v) = self.api(what, ask);
        assert_eq!(status, 200, "{what} {ask:?}: {v}");
        v
    }
}

impl Drop for Viewer {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub struct Reply {
    pub status: u16,
    /// The status line and the headers, in lower case.
    pub head: String,
    pub body: String,
}

fn escape(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' => (b as char).to_string(),
            b => format!("%{b:02X}"),
        })
        .collect()
}

/// Every file under a folder with its bytes, without git's own folder.
pub fn files(dir: &Path) -> std::collections::BTreeMap<PathBuf, Vec<u8>> {
    let mut out = std::collections::BTreeMap::new();
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            if !p.ends_with(".git") {
                out.extend(files(&p));
            }
        } else {
            out.insert(p.clone(), std::fs::read(&p).unwrap());
        }
    }
    out
}

/// The ferry company the viewer is tested with: two memories with equal keys, two areas,
/// links, a chain of three, commits, a record git does not have and one that stays local.
pub fn ferry(p: &Place) -> PathBuf {
    let code = |dir: &Path, files: &[&str]| {
        for f in files {
            std::fs::create_dir_all(dir.join(f).parent().unwrap()).unwrap();
            std::fs::write(dir.join(f), format!("{f}\n")).unwrap();
        }
    };
    let area = |dir: &Path, key: &str, title: &str, about: &str, path: &str| {
        p.lb(
            dir,
            &["area", "add", key, "--title", title, "--about", about, "--path", path],
        );
    };
    let list = |items: &[&str]| items.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let refs = |items: &[&str]| New {
        refs: list(items),
        ..New::default()
    };

    let port = p.project("port");
    area(
        &port,
        "booking",
        "Berth booking",
        "Which ferry has which berth.",
        "berths/**",
    );
    p.add(
        &port,
        "booking",
        "A berth is held for one hour",
        "A ferry that is late keeps its berth for one hour.\n\n## Why\n\nThe tide turns after that.",
        refs(&["berths/hold.toml"]),
    );
    code(&port, &["berths/hold.toml"]);
    p.commit(&port, "Port: hold a berth");

    let ferry = p.project("ferry");
    let toml = std::fs::read_to_string(ferry.join("lorebook.toml")).unwrap();
    std::fs::write(
        ferry.join("lorebook.toml"),
        format!(
            "{toml}\n[kinds.note]\nfolder = \"notes\"\nkey = \"note-{{slug}}\"\nexport = false\n\n\
             [[include]]\nname = \"port\"\npath = \"../port\"\n"
        ),
    )
    .unwrap();
    let held = "How a seat is held, paid for and released.";
    area(&ferry, "booking", "Seat booking", held, "src/booking/**");
    let told = "Sailings, delays and what passengers are told.";
    area(&ferry, "timetable", "Timetable", told, "src/timetable/**");
    p.add(
        &ferry,
        "booking",
        "A seat is held for ten minutes",
        "A seat is held for ten minutes while a passenger pays.\n\n## Why\n\nMost cards answer within a minute.",
        refs(&["src/booking/hold.rs"]),
    );
    code(&ferry, &["src/booking/hold.rs", "src/booking/release.rs"]);
    code(&ferry, &["src/timetable/delay.rs", "src/timetable/cancel.rs"]);
    p.commit(&ferry, "Hold a seat while it is paid");
    p.add(
        &ferry,
        "timetable",
        "A delay is told as soon as the bridge reports it",
        "Passengers get a message when the bridge reports a delay of five minutes or more.\n\n## Why\n\n\
         People wait outside in winter. A message that comes late is of no use to them.",
        refs(&["src/timetable/delay.rs"]),
    );
    p.add(
        &ferry,
        "booking",
        "A seat is held for fifteen minutes",
        "A seat is held for fifteen minutes while a passenger pays.\n\n## Why\n\nSome banks ask for a second \
         confirmation. It took up to twelve minutes, and people lost their seat while they paid.",
        New {
            replaces: list(&["d-0001"]),
            ..refs(&["src/booking/hold.rs"])
        },
    );
    p.commit(&ferry, "Hold a seat longer");
    p.add(
        &ferry,
        "booking",
        "A held seat is released when the sailing is cancelled",
        "Every held seat is released at once when a sailing is cancelled, and nobody is charged.\n\n## Why\n\n\
         A passenger who pays for a cancelled sailing has to be paid back by hand.\n\n## How\n\n\
         - The timetable tells the booking that a sailing is cancelled.\n\
         - The booking releases the seats and closes the open payments.\n\n\
         ```\ncancel(sailing) -> release(seats)\n```",
        New {
            why: list(&["d-0003", "d-0002"]),
            ..refs(&["src/booking/release.rs", "src/timetable/**"])
        },
    );
    p.add(
        &ferry,
        "booking",
        "A seat is held for twenty minutes",
        "A seat is held for twenty minutes while a passenger pays.\n\n## Why\n\nThe slowest bank needs eighteen.",
        New {
            replaces: list(&["d-0003"]),
            ..New::default()
        },
    );
    p.add(
        &ferry,
        "booking",
        "Seat booking: how it works",
        "- A seat is held for twenty minutes while a passenger pays. (decision 5)\n\
         - A cancelled sailing releases its seats. (decision 4)",
        New {
            kind: "spec".into(),
            ..New::default()
        },
    );
    p.commit(&ferry, "Release the seats of a cancelled sailing");
    let shown = p.json(&ferry, &["show", "d-0004"]);
    let version = shown["record"]["version"].as_str().unwrap();
    let refs = ["--ref", "src/booking/release.rs", "--ref", "src/timetable/cancel.rs"];
    let mut edit = vec!["edit", "d-0004", "--base", version];
    edit.extend(refs);
    p.lb(&ferry, &edit);
    p.commit(&ferry, "Name the file that cancels a sailing");
    p.add(
        &ferry,
        "timetable",
        "The last sailing waits for the last train",
        "The last sailing of a day waits up to ten minutes for the last train.",
        New::default(),
    );
    p.add(
        &ferry,
        "timetable",
        "Harbour master's phone rota",
        "Ask the harbour office before nine.",
        New {
            kind: "note".into(),
            slug: Some("rota".into()),
            ..New::default()
        },
    );
    ferry
}
