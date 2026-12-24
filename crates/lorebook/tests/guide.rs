//! The guide and the quick start of the README, typed as a reader types them: every `sh` block
//! runs with the built lb in a new folder, and a `text` block after it is what must be printed.

mod viewer;

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use serde_json::Value;
use viewer::{Place, both};

fn doc(name: &str) -> String {
    let f = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(name);
    std::fs::read_to_string(&f).unwrap_or_else(|e| panic!("{name}: {e}"))
}

#[derive(Debug, PartialEq)]
struct Block {
    line: usize,
    commands: String,
    /// The `text` block that follows it, with nothing but empty lines between.
    says: Option<String>,
}

/// The `sh` blocks of a Markdown text; a text without one, or with an open one, is refused.
fn blocks(text: &str) -> Result<Vec<Block>, String> {
    let mut out: Vec<Block> = Vec::new();
    let mut open: Option<(usize, String, String)> = None;
    let mut near = false;
    for (n, l) in text.lines().enumerate() {
        match (&mut open, l.strip_prefix("```")) {
            (None, Some(lang)) => open = Some((n + 1, lang.trim().into(), String::new())),
            (Some(_), Some("")) => {
                let (line, lang, inside) = open.take().unwrap();
                match lang.as_str() {
                    "sh" if inside.trim().is_empty() => return Err(format!("line {line}: an empty block")),
                    "sh" => out.push(Block {
                        line,
                        commands: inside,
                        says: None,
                    }),
                    "text" if near => out.last_mut().unwrap().says = Some(inside),
                    "text" => return Err(format!("line {line}: an output without commands before it")),
                    _ => {}
                }
                near = lang == "sh";
            }
            (Some((_, _, inside)), _) => *inside += &format!("{l}\n"),
            (None, None) => near &= l.trim().is_empty(),
        }
    }
    match open {
        Some((line, ..)) => Err(format!("line {line}: a block without an end")),
        None if out.is_empty() => Err("no sh block".into()),
        None => Ok(out),
    }
}

/// The `## ` headings of a Markdown text and where they start; lines inside code are none.
fn headings(text: &str) -> Vec<(usize, &str)> {
    let (mut out, mut code, mut at) = (Vec::new(), false, 0);
    for l in text.split_inclusive('\n') {
        code ^= l.starts_with("```");
        if let Some(h) = l.strip_prefix("## ").filter(|_| !code) {
            out.push((at, h.trim_end()));
        }
        at += l.len();
    }
    out
}

/// The text of a section, up to the next heading.
fn section<'a>(text: &'a str, heading: &str) -> &'a str {
    let all = headings(text);
    let n = all.iter().position(|(_, h)| *h == heading);
    let n = n.unwrap_or_else(|| panic!("no «{heading}»"));
    &text[all[n].0..all.get(n + 1).map_or(text.len(), |(at, _)| *at)]
}

/// Whether a line is as told; `…` stands for any part of it.
fn line_fits(told: &str, line: &str) -> bool {
    let mut parts = told.split('…');
    let Some(mut rest) = line.strip_prefix(parts.next().unwrap()) else {
        return false;
    };
    let parts: Vec<&str> = parts.collect();
    let Some((last, middle)) = parts.split_last() else {
        return rest.is_empty();
    };
    for p in middle {
        match rest.find(p) {
            Some(i) => rest = &rest[i + p.len()..],
            None => return false,
        }
    }
    rest.ends_with(last)
}

/// Whether an output is as told; a line of `…` alone stands for any lines.
fn fits(told: &[&str], lines: &[&str]) -> bool {
    match told.split_first() {
        None => lines.is_empty(),
        Some((&"…", rest)) => (0..=lines.len()).any(|n| fits(rest, &lines[n..])),
        Some((t, rest)) => lines
            .split_first()
            .is_some_and(|(l, more)| line_fits(t, l) && fits(rest, more)),
    }
}

/// Somebody at a terminal: commands run in the folder where the last ones ended.
struct Reader<'a> {
    place: &'a Place,
    at: PathBuf,
    views: usize,
}

impl Reader<'_> {
    fn new(place: &Place, at: PathBuf) -> Reader<'_> {
        Reader { place, at, views: 0 }
    }

    /// Runs shell commands and gives what they print; the first one that fails ends it.
    fn shell(&mut self, commands: &str) -> Result<String, String> {
        let end = self.place.path("home/at");
        let text = format!("exec 2>&1\nset -eu\n{commands}\npwd > '{}'\n", end.display());
        let mut c = self.place.command("sh", &self.at);
        let out = c.arg("-c").arg(&text).stdin(Stdio::null()).output().unwrap();
        if !out.status.success() {
            return Err(format!("{}\n{commands}\n{}", out.status, both(&out)));
        }
        self.at = std::fs::read_to_string(&end).unwrap().trim_end().into();
        Ok(String::from_utf8(out.stdout).unwrap())
    }

    /// `lb view` as a reader uses it: wait for the address, open the page, press Ctrl+C.
    fn view(&mut self) -> String {
        let mut v = self.place.view(&self.at, &[]);
        let said = format!("{}\n{}\n", v.first, v.line());
        let page = v.send("GET", "/", &[("Host", &v.host())]);
        assert!(page.status == 200 && page.body.contains("lorebook viewer"));
        let records = v.read("records", &[])["records"].clone();
        assert_eq!(records, self.records(), "the page has the records of lb list");
        v.interrupt();
        assert!(std::net::TcpStream::connect(("127.0.0.1", v.port)).is_err());
        self.views += 1;
        said
    }

    /// What `lb list` has, as the viewer writes it.
    fn records(&self) -> Value {
        let list = self.place.json(&self.at, &["list"]);
        let rows = list.as_array().unwrap().iter().map(|r| {
            let shown = self.place.json(&self.at, &["show", r["key"].as_str().unwrap()]);
            let r = &shown["record"];
            serde_json::json!({
                "memory": null, "id": r["key"], "kind": r["kind"], "area": r["area"], "state": r["state"],
                "replaced_by": r["replaced_by"], "title": r["title"], "at": r["at"],
            })
        });
        rows.collect()
    }

    fn follow(&mut self, b: &Block) -> Result<(), String> {
        let mut said = String::new();
        let mut part = String::new();
        for l in b.commands.lines() {
            if l.trim() == "lb view" {
                said += &self.shell(&std::mem::take(&mut part))?;
                said += &self.view();
            } else {
                part += &format!("{l}\n");
            }
        }
        said += &self.shell(&part)?;
        let Some(told) = &b.says else { return Ok(()) };
        let (told, lines): (Vec<&str>, Vec<&str>) = (told.lines().collect(), said.trim_end().lines().collect());
        if fits(&told, &lines) {
            return Ok(());
        }
        Err(format!(
            "line {}: it says\n{}\nand the text promises\n{}",
            b.line,
            lines.join("\n"),
            told.join("\n")
        ))
    }
}

#[test]
fn the_quick_start_takes_less_than_five_minutes() {
    let readme = doc("README.md");
    let quick = blocks(section(&readme, "Start")).unwrap();
    assert_eq!(quick.len(), 1, "one block to copy");
    let commands = &quick[0].commands;
    let steps = ["lb init", "lb area add ", "lb add ", "lb view"];
    let at: Vec<usize> = steps
        .iter()
        .map(|s| commands.find(s).unwrap_or_else(|| panic!("no {s}")))
        .collect();
    assert!(at.is_sorted(), "from nothing to the browser: {steps:?}");
    assert!(quick[0].says.is_some(), "it tells what to expect");

    let p = Place::new();
    let dir = p.path("project");
    std::fs::create_dir(&dir).unwrap();
    p.ok("git", &dir, &["init", "-q", "-b", "main"]);
    let start = Instant::now();
    let mut r = Reader::new(&p, dir.clone());
    r.follow(&quick[0]).unwrap_or_else(|e| panic!("README.md: {e}"));
    let took = start.elapsed();
    println!("the quick start took {took:?}");
    assert!(took < Duration::from_secs(5 * 60), "{took:?}");
    assert_eq!(r.views, 1);
    let shown = p.json(&dir, &["show", "d-0001"]);
    assert_eq!(shown["record"]["title"], "A seat is held for ten minutes");
    assert_eq!(shown["chunks"][1]["heading"], "Why");
    assert_eq!(p.lb(&dir, &["check"]).trim(), "memory ok");
}

#[test]
fn the_guide_works_as_written() {
    let guide = doc("docs/guide.md");
    let all = blocks(&guide).unwrap();
    assert!(all.len() >= 12, "{} blocks", all.len());
    let p = Place::new();
    let mut r = Reader::new(&p, p.path("home"));
    for b in &all {
        r.follow(b).unwrap_or_else(|e| panic!("docs/guide.md: {e}"));
    }
    assert_eq!(r.views, 1);

    // Where the reader is now: on main, both decisions of the two branches are there, whole.
    let dir = r.at.clone();
    assert!(dir.ends_with("ferry"));
    assert_eq!(p.ok("git", &dir, &["branch", "--show-current"]).trim(), "main");
    let show = |key: &str| p.json(&dir, &["show", key])["record"].clone();
    let (refund, quiet) = (show("d-0004"), show("d-0005"));
    assert_eq!(refund["title"], "A cancelled sailing is refunded the same day");
    assert!(refund["body"].as_str().unwrap().contains("it took a week"));
    assert_eq!(quiet["title"], "No message is sent at night");
    assert!(quiet["body"].as_str().unwrap().contains("phones woke people up"));
    assert_eq!(quiet["number"], 5);
    let old = show("d-0001");
    assert_eq!(
        (&old["state"], &old["replaced_by"]),
        (&"replaced".into(), &"d-0003".into())
    );
    assert_eq!(p.lb(&dir, &["check"]).trim(), "memory ok");

    // The export is committed and the store is not.
    assert_eq!(p.ok("git", &dir, &["status", "--porcelain"]), "");
    let tracked = p.ok("git", &dir, &["ls-files"]);
    assert!(tracked.contains(".lorebook/decisions/d-0005.md"));
    assert!(tracked.contains(".claude/skills/lorebook/SKILL.md") && !tracked.contains("store.db"));
    assert!(dir.join(".git/lorebook/store.db").is_file());
}

#[test]
fn a_wrong_text_does_not_pass() {
    assert_eq!(blocks("no code").unwrap_err(), "no sh block");
    assert!(blocks("```sh\n\n```\n").is_err());
    assert!(blocks("```sh\nlb init\n").is_err());
    assert!(blocks("```sh\nx\n```\nwords\n```text\ny\n```\n").is_err());
    let b = blocks("a\n```sh\nx\n```\n\n```text\ny\n```\n```toml\nz\n```\n").unwrap();
    assert_eq!((b.len(), b[0].line, b[0].says.as_deref()), (1, 2, Some("y\n")));

    assert!(line_fits("d-0001 A (v-…)", "d-0001 A (v-12)") && !line_fits("d-0001 A (v-…)", "d-0002 A (v-12)"));
    assert!(line_fits("a", "a") && !line_fits("a", "ab") && !line_fits("…a…b", "xbya"));
    assert!(fits(&["a", "…", "c"], &["a", "b", "b", "c"]) && fits(&["a", "…"], &["a"]));
    assert!(!fits(&["a"], &["a", "b"]) && !fits(&["a", "b"], &["a"]));

    let p = Place::new();
    let mut r = Reader::new(&p, p.project("x"));
    let block = |commands: &str, says: Option<&str>| Block {
        line: 1,
        commands: commands.into(),
        says: says.map(Into::into),
    };
    r.follow(&block("lb check", Some("memory ok"))).unwrap();
    assert!(r.follow(&block("lb check", Some("memory bad"))).is_err());
    assert!(
        r.follow(&block("lb show d-0009\nlb check", None)).is_err(),
        "a command in the middle fails"
    );
}

#[test]
fn the_documents_say_what_they_have_to() {
    let (readme, guide) = (doc("README.md"), doc("docs/guide.md"));
    let link = readme.find("(docs/guide.md)").expect("a link to the guide");
    assert!(link < readme.find("## Install").unwrap(), "near the start");

    let lower = guide.to_lowercase();
    for topic in [
        "lb init",
        "lb area add",
        "lb view",
        "lb agent install",
        "lb context",
        "lb search",
        "--replaces",
        "lb check",
        "lb status",
        "lb renumber",
        "git merge",
        "store.db",
        ".lorebook/",
        "**pending**",
        "the reason",
        "intention",
        "pull request",
        "public repository",
        "every\nold version",
    ] {
        let flat = lower.replace('\n', " ");
        assert!(
            flat.contains(&topic.replace('\n', " ")),
            "the guide says nothing about {topic}"
        );
    }
    // Every link inside the guide leads to one of its headings.
    let anchors: Vec<String> = headings(&guide)
        .into_iter()
        .map(|(_, h)| {
            let kept = h.to_lowercase().replace(' ', "-");
            kept.chars().filter(|c| c.is_alphanumeric() || *c == '-').collect()
        })
        .collect();
    let links: Vec<&str> = guide
        .split("](#")
        .skip(1)
        .map(|l| l.split(')').next().unwrap())
        .collect();
    assert_eq!(links, anchors, "the list of contents");
    assert!(readme.contains("docs/guide.md#the-viewer"));

    let security = doc("SECURITY.md");
    let promise = security.split("## `lb view`").next().unwrap().replace('\n', " ");
    assert!(promise.contains("opens no network connection") && promise.contains("one exception"));
    for s in ["127.0.0.1", "xdg-open", "Ctrl+C", "only reads"] {
        assert!(section(&security, "`lb view`").contains(s), "{s}");
    }
    let problems = section(&security, "What counts as a security problem").replace('\n', " ");
    assert!(problems.contains("network connection") && problems.contains("except for `lb view`"));

    let log = doc("CHANGELOG.md");
    assert!(log.contains("`lb view`") && log.contains("docs/guide.md"));
    // This work sets no version: the newest numbered section is the version of the crates.
    let newest = log
        .lines()
        .filter_map(|l| l.strip_prefix("## "))
        .find(|v| *v != "Unreleased");
    assert_eq!(newest, Some(env!("CARGO_PKG_VERSION")));
    assert!(doc("crates/lorebook/src/agent/skill.md").contains("`lb view`"));

    // Invented examples only.
    for (name, text) in [("README.md", &readme), ("docs/guide.md", &guide)] {
        for private in ["/home/", "/Users/", "@gmail", "@icloud", "claude.ai"] {
            assert!(!text.contains(private), "{name}: {private}");
        }
    }
    assert!(
        !guide.contains("cm ") && !guide.contains("CM"),
        "the guide needs no other program"
    );
    let russian = |c: char| ('а'..='я').contains(&c) || ('А'..='Я').contains(&c);
    for l in guide.lines().filter(|l| l.contains(russian)) {
        assert!(l.starts_with("lb search "), "{l}");
    }
}
