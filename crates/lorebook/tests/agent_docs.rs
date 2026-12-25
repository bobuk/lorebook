//! What the README, the block and the skill say about hooks, MCP and install, against the
//! program itself.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

const BLOCK: &str = include_str!("../src/agent/block.md");
const SKILL: &str = include_str!("../src/agent/skill.md");
const HOOKS: &str = include_str!("../src/agent/hooks.rs");

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn readme() -> String {
    std::fs::read_to_string(root().join("README.md")).unwrap()
}

/// The part of the README from a heading to the next one of its level.
fn section<'a>(text: &'a str, heading: &str) -> &'a str {
    let level = heading.split(' ').next().unwrap();
    let begin = text
        .find(&format!("\n{heading}\n"))
        .unwrap_or_else(|| panic!("no {heading}"))
        + 1;
    let rest = &text[begin + heading.len()..];
    &rest[..rest.find(&format!("\n{level} ")).unwrap_or(rest.len())]
}

/// Words as they are read: line breaks of a paragraph do not count.
fn flat(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn lb(dir: &Path, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_lb"))
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap()
}

fn project() -> tempfile::TempDir {
    let d = tempfile::tempdir().unwrap();
    let git = Command::new("git").args(["init", "-q"]).current_dir(d.path()).status();
    assert!(git.unwrap().success());
    assert!(lb(d.path(), &["init"]).status.success());
    d
}

fn json(dir: &Path, args: &[&str]) -> Value {
    let out = lb(dir, &[args, &["--json"]].concat());
    assert!(
        out.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}

/// A number of the program: `const NAME: type = 2000;`.
fn constant(name: &str) -> usize {
    let line = HOOKS.lines().find(|l| l.contains(&format!("const {name}: "))).unwrap();
    line.rsplit(' ').next().unwrap().trim_end_matches(';').parse().unwrap()
}

#[test]
fn the_table_of_clients_is_what_install_does() {
    let d = project();
    std::fs::write(d.path().join("GEMINI.md"), "").unwrap();
    let done = json(d.path(), &["agent", "install"]);
    let text = readme();
    let rows: Vec<Vec<&str>> = section(&text, "## Memory that comes by itself")
        .lines()
        .filter(|l| l.starts_with("| ") && !l.contains("version tried"))
        .map(|l| l.trim_matches('|').split('|').map(str::trim).collect())
        .collect();
    let agents = done["agents"].as_array().unwrap();
    assert_eq!((rows.len(), agents.len()), (4, 4));
    for (row, a) in rows.iter().zip(agents) {
        let [client, start, edit, mcp, how] = row[..] else {
            panic!("{row:?}")
        };
        let (key, name, settings) = match a["agent"].as_str().unwrap() {
            "claude" => ("claude", "Claude Code", ".claude/settings.json"),
            "codex" => ("codex", "Codex", ".codex/hooks.json"),
            "cursor" => ("cursor", "Cursor", ".cursor/hooks.json"),
            "gemini" => ("gemini", "Gemini CLI", ".gemini/settings.json"),
            other => panic!("{other}"),
        };
        assert_eq!(client, format!("{name} {}", a["tried"].as_str().unwrap()));
        let text = std::fs::read_to_string(d.path().join(settings)).unwrap();
        let hooks: Value = serde_json::from_str(&text).unwrap();
        let mut events: Vec<String> = hooks["hooks"]
            .as_object()
            .unwrap()
            .keys()
            .map(|k| format!("`{k}`"))
            .collect();
        events.sort();
        let mut said: Vec<&str> = [start, edit].into_iter().filter(|e| *e != "no").collect();
        said.sort();
        assert_eq!(said, events, "{key}");
        assert_eq!(
            (start != "no", edit != "no"),
            (a["session_start"] == true, a["before_edit"] == true)
        );
        assert_eq!(mcp == "yes", a["mcp"] == true, "{key}");
        // Only a client that ran says so.
        assert_eq!(how == "the client with a mock model", key != "cursor", "{how}");
        for l in a["limitations"].as_array().unwrap() {
            assert!(l.as_str().unwrap().ends_with('.'), "{l}");
        }
    }
    // The words for what does not work are in both.
    let words = flat(section(&text, "## Memory that comes by itself"));
    for (readme, limit) in [
        ("refused once", "refused once"),
        ("Files that a shell command writes", "Files that a shell command writes"),
        ("in `/hooks`", "/hooks"),
        ("in a trusted folder", "in a trusted folder"),
        ("the agent has to call a tool", "the agent has to call them"),
    ] {
        assert!(words.contains(readme), "{readme}");
        assert!(done["agents"].to_string().contains(limit), "{limit}");
    }
}

#[test]
fn the_files_are_those_install_writes() {
    let d = project();
    let all = [
        "agent", "install", "--agent", "claude", "--agent", "codex", "--agent", "cursor", "--agent", "gemini",
    ];
    let done = json(d.path(), &all);
    let text = readme();
    let words = flat(section(&text, "### What install changes"));
    for f in done["changed"].as_array().unwrap() {
        assert!(words.contains(&format!("`{}`", f.as_str().unwrap())), "{f}");
    }
    assert!(words.contains("exit 6") && words.contains("\"left as it is\"") && words.contains("`conflicts`"));
}

#[test]
fn the_commands_run_as_they_are_written() {
    let d = project();
    let text = readme();
    let part = section(&text, "## Memory that comes by itself");
    let mut ran = 0;
    for line in part.lines().filter(|l| l.starts_with("lb ")) {
        let args: Vec<&str> = line.split('#').next().unwrap().split_whitespace().skip(1).collect();
        let out = lb(d.path(), &args);
        assert!(out.status.success(), "{line}: {}", String::from_utf8_lossy(&out.stderr));
        ran += 1;
    }
    assert_eq!(ran, 4);
    for agent in ["claude, codex, cursor, gemini", "--agent and --dry-run too"] {
        assert!(part.contains(agent), "{agent}");
    }
    // The commands of other programs start this one.
    assert_eq!(
        part.matches("lorebook -- lb mcp\n").count() + part.matches("lorebook lb mcp\n").count(),
        2
    );
    let help = |args: &[&str]| String::from_utf8(lb(d.path(), args).stdout).unwrap();
    let agent = help(&["agent", "--help"]);
    assert!(agent.contains("install") && agent.contains("uninstall"), "{agent}");
    assert!(help(&["--help"]).contains("mcp"));
}

#[test]
fn the_numbers_and_the_promises_are_those_of_the_program() {
    let (budget, deadline) = (constant("HOOK_BUDGET"), constant("DEADLINE_MS"));
    assert_eq!((budget, deadline), (2000, 200));
    let changelog = std::fs::read_to_string(root().join("CHANGELOG.md")).unwrap();
    let text = readme();
    let part = flat(section(&text, "## Memory that comes by itself"));
    for (name, t) in [
        ("README", part.as_str()),
        ("skill", SKILL),
        ("changelog", &flat(&changelog)),
    ] {
        assert!(t.contains(&format!("at most {budget} tokens")), "{name}");
        assert!(t.contains(&format!("{deadline} ms")), "{name}");
        // Once in a session, the fallback, cm, and MCP that pushes nothing.
        assert!(
            t.contains("once in a session") || t.contains("does not get the same text again"),
            "{name}"
        );
        assert!(t.contains("says nothing"), "{name}");
        assert!(t.contains("cm"), "{name}");
    }
    assert!(part.contains("MCP sends nothing by itself") && SKILL.contains("They send nothing by themselves"));
    assert!(part.contains("the hooks stay silent") && SKILL.contains("in a project of cm"));
    for (name, t) in [("README", part.as_str()), ("block", BLOCK), ("skill", SKILL)] {
        assert!(t.contains("`lb context"), "{name}: the way when nothing comes");
    }
    // The words an agent sees are the ones the instructions explain.
    let words = "this edit was NOT made yet";
    assert!(HOOKS.contains(words) && BLOCK.contains(words) && SKILL.contains(words));
    for tool in ["context", "search", "show", "add", "edit"] {
        assert!(
            part.contains(&format!("`{tool}`")) && SKILL.contains(&format!("`{tool}`")),
            "{tool}"
        );
    }
}

#[test]
fn this_repository_has_the_instructions_of_this_version() {
    let read = |name: &str| std::fs::read_to_string(root().join(name)).unwrap();
    assert!(read("AGENTS.md").contains(&format!(
        "<!-- lorebook:begin -->\n{}\n<!-- lorebook:end -->",
        BLOCK.trim_end()
    )));
    assert_eq!(read(".claude/skills/lorebook/SKILL.md"), SKILL);
}
