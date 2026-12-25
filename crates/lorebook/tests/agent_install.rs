//! `lb agent install` and `lb agent uninstall`: what they change, what they leave alone and
//! what they say. Each test has its own repository and its own home, which has to stay empty.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::{Value, json};

struct Project {
    dir: tempfile::TempDir,
    home: tempfile::TempDir,
}

impl Project {
    fn new() -> Project {
        let p = Project {
            dir: tempfile::tempdir().unwrap(),
            home: tempfile::tempdir().unwrap(),
        };
        p.git(&["init", "-q"]);
        p.ok(&["init"]);
        p
    }

    fn path(&self) -> &Path {
        self.dir.path()
    }

    fn git(&self, args: &[&str]) {
        let s = Command::new("git").args(args).current_dir(self.path()).status();
        assert!(s.unwrap().success());
    }

    fn lb(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_lb"))
            .args(args)
            .current_dir(self.path())
            .env("HOME", self.home.path())
            .output()
            .unwrap()
    }

    fn ok(&self, args: &[&str]) -> String {
        let out = self.lb(args);
        assert!(
            out.status.success(),
            "lb {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    }

    fn agent(&self, args: &[&str]) -> Value {
        let all: Vec<&str> = ["agent"].iter().chain(args).chain(&["--json"]).copied().collect();
        serde_json::from_str(&self.ok(&all)).unwrap()
    }

    fn write(&self, name: &str, text: impl AsRef<[u8]>) {
        let p = self.path().join(name);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }

    fn read(&self, name: &str) -> String {
        std::fs::read_to_string(self.path().join(name)).unwrap_or_else(|e| panic!("{name}: {e}"))
    }

    fn settings(&self, name: &str) -> Value {
        serde_json::from_str(&self.read(name)).unwrap()
    }

    /// Everything of the project but git and the memory, folders too.
    fn all(&self) -> BTreeMap<PathBuf, Vec<u8>> {
        fn walk(base: &Path, dir: &Path, out: &mut BTreeMap<PathBuf, Vec<u8>>) {
            for e in std::fs::read_dir(dir).unwrap() {
                let p = e.unwrap().path();
                let name = p.strip_prefix(base).unwrap().to_path_buf();
                if [".git", ".lorebook", "lorebook.toml"]
                    .iter()
                    .any(|n| name == Path::new(n))
                {
                    continue;
                }
                if p.is_dir() {
                    out.insert(name, Vec::new());
                    walk(base, &p, out);
                } else {
                    out.insert(name, std::fs::read(&p).unwrap());
                }
            }
        }
        let mut out = BTreeMap::new();
        walk(self.path(), self.path(), &mut out);
        out
    }

    fn notes(&self) -> Value {
        let text = std::fs::read_to_string(self.path().join(".git/lorebook/agents.json"));
        text.map_or(json!({}), |t| serde_json::from_str(&t).unwrap())
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            let left = std::fs::read_dir(self.home.path()).unwrap().count();
            assert_eq!(left, 0, "nothing is written to the home of a person");
        }
    }
}

fn names(v: &Value) -> Vec<&str> {
    v.as_array().unwrap().iter().map(|x| x.as_str().unwrap()).collect()
}

const CLAUDE: [&str; 3] = ["CLAUDE.md", ".claude/skills/lorebook/SKILL.md", ".claude/settings.json"];
const CODEX: [&str; 2] = [".codex/hooks.json", ".codex/config.toml"];
const CURSOR: [&str; 2] = [".cursor/hooks.json", ".cursor/mcp.json"];
const GEMINI: [&str; 2] = ["GEMINI.md", ".gemini/settings.json"];

#[test]
fn one_agent_gets_its_files_and_the_person_hears_what_works() {
    one_agent("claude", &CLAUDE, true, false);
    one_agent("codex", &CODEX, true, true);
    one_agent("cursor", &CURSOR, false, true);
    one_agent("gemini", &GEMINI, true, false);
}

fn one_agent(agent: &str, files: &[&str], before_edit: bool, mcp: bool) {
    let p = Project::new();
    let clean = p.all();
    let dry = p.agent(&["install", "--agent", agent, "--dry-run"]);
    assert_eq!(p.all(), clean);
    let said = p.ok(&["agent", "install", "--agent", agent, "--dry-run"]);
    let done = p.agent(&["install", "--agent", agent]);
    let expected: Vec<&str> = ["AGENTS.md"].iter().chain(files).chain(&[".ignore"]).copied().collect();
    assert_eq!(names(&done["changed"]), expected);
    assert_eq!((&dry["changed"], &dry["dry_run"]), (&done["changed"], &json!(true)));
    assert_eq!((&done["deleted"], &done["conflicts"]), (&json!([]), &json!([])));

    let [a] = done["agents"].as_array().unwrap().as_slice() else {
        panic!("{done}")
    };
    assert_eq!(a["agent"], agent);
    assert_eq!(a["session_start"], true);
    assert_eq!((&a["before_edit"], &a["mcp"]), (&json!(before_edit), &json!(mcp)));
    let mode = a["mode"].as_str().unwrap();
    assert_eq!(mode.contains("before the first edit"), before_edit, "{mode}");
    assert_eq!(mode.contains("MCP"), mcp, "{mode}");
    // The same in both outputs.
    assert!(
        said.starts_with("would change:\n  AGENTS.md\n") && said.contains(mode),
        "{said}"
    );
    let limits = names(&a["limitations"]);
    assert!(!limits.is_empty() && limits.iter().all(|l| said.contains(l)), "{said}");
    assert_eq!(limits.iter().any(|l| l.contains("the agent has to call them")), mcp);
    assert_eq!(
        limits.iter().any(|l| l.contains("Nothing comes before an edit")),
        !before_edit
    );

    // Taking it back by its name leaves what all agents share.
    let gone = p.agent(&["uninstall", "--agent", agent]);
    assert_eq!(gone["changed"], gone["deleted"]);
    let mut left: Vec<PathBuf> = p.all().into_keys().collect();
    left.sort();
    assert_eq!(left, [Path::new(".ignore"), Path::new("AGENTS.md")]);
}

#[test]
fn the_entries_are_what_each_agent_reads() {
    let p = Project::new();
    p.write("GEMINI.md", "");
    p.agent(&["install"]);
    let run = |client: &str, timeout: u64| json!({ "type": "command", "command": format!("lb agent hook {client} 2>/dev/null || true"), "timeout": timeout });
    assert_eq!(
        p.settings(".claude/settings.json"),
        json!({ "hooks": {
            "SessionStart": [{ "hooks": [run("claude", 5)] }],
            "PreToolUse": [{ "matcher": "Write|Edit|MultiEdit|NotebookEdit", "hooks": [run("claude", 5)] }],
        } })
    );
    assert_eq!(
        p.settings(".codex/hooks.json"),
        json!({ "hooks": {
            "SessionStart": [{ "hooks": [run("codex", 5)] }],
            "PreToolUse": [{ "matcher": "apply_patch", "hooks": [run("codex", 5)] }],
        } })
    );
    assert_eq!(
        p.settings(".gemini/settings.json"),
        json!({ "hooks": {
            "SessionStart": [{ "hooks": [run("gemini", 5000)] }],
            "BeforeTool": [{ "matcher": "write_file|replace", "hooks": [run("gemini", 5000)] }],
        } })
    );
    assert_eq!(
        p.settings(".cursor/hooks.json"),
        json!({ "version": 1, "hooks": { "sessionStart": [
            { "command": "lb agent hook cursor 2>/dev/null || true", "timeout": 5 }
        ] } })
    );
    assert_eq!(
        p.settings(".cursor/mcp.json"),
        json!({ "mcpServers": { "lorebook": { "command": "lb", "args": ["-C", "${workspaceFolder}", "mcp"] } } })
    );
    let codex: toml::Table = p.read(".codex/config.toml").parse().unwrap();
    assert_eq!(codex["mcp_servers"]["lorebook"]["args"][0].as_str(), Some("mcp"));
}

#[test]
fn install_twice_is_install_once_and_uninstall_leaves_nothing() {
    let p = Project::new();
    p.write("notes.txt", "mine\n");
    let clean = p.all();
    p.agent(&[
        "install", "--agent", "claude", "--agent", "codex", "--agent", "cursor", "--agent", "gemini",
    ]);
    let set = p.all();
    let again = p.agent(&["install"]);
    assert_eq!(again["changed"], json!([]));
    assert_eq!(
        names(&json!(
            again["agents"]
                .as_array()
                .unwrap()
                .iter()
                .map(|a| a["agent"].clone())
                .collect::<Vec<_>>()
        )),
        ["claude", "codex", "cursor", "gemini"]
    );
    assert_eq!(p.all(), set);
    assert!(p.ok(&["agent", "install"]).starts_with("agents are set up already\n"));

    let dry = p.agent(&["uninstall", "--dry-run"]);
    assert_eq!(p.all(), set);
    let gone = p.agent(&["uninstall"]);
    assert_eq!((&gone["changed"], &gone["deleted"]), (&dry["changed"], &dry["changed"]));
    assert_eq!(p.all(), clean, "files, and the folders made for them");
    assert_eq!(p.notes(), json!({}));
    assert_eq!(p.agent(&["uninstall"])["changed"], json!([]));
    assert_eq!(p.ok(&["agent", "uninstall"]), "nothing of lb to take back\n");
}

const FOREIGN: [(&str, &str); 9] = [
    ("AGENTS.md", "# Rules\n\n- Be brief.\n"),
    ("CLAUDE.md", "# For Claude\n\nSpeak softly.\n"),
    ("GEMINI.md", "# For Gemini\n"),
    (".ignore", "dist/\n# keep\n*.log"),
    (
        ".claude/settings.json",
        r#"{
  // The team agreed on this model.
  "model": "opus",
  "permissions": { "allow": ["Bash(make:*)"] },
  "hooks": {
    "PreToolUse": [
      {
        "matcher": "Bash", // slow, but we want it
        "hooks": [{ "type": "command", "command": "./check.sh" }]
      }
    ],
    "Stop": [
      { "hooks": [{ "type": "command", "command": "say done" }] }
    ]
  }
}
"#,
    ),
    (
        ".codex/hooks.json",
        "{\n    \"hooks\": {\n        \"SessionStart\": [\n            { \"hooks\": [{ \"type\": \"command\", \"command\": \"./hello\" }] }\n        ]\n    }\n}\n",
    ),
    (
        ".codex/config.toml",
        "model = \"gpt\" # ours\n\n[mcp_servers.tides]\ncommand = \"tides\"\n",
    ),
    (
        ".cursor/hooks.json",
        "{\n\t\"version\": 1,\n\t\"hooks\": {\n\t\t\"stop\": [\n\t\t\t{ \"command\": \"./bye\" }\n\t\t]\n\t}\n}\n",
    ),
    (
        ".cursor/mcp.json",
        "{\n  \"mcpServers\": {\n    \"tides\": { \"command\": \"tides\" } /* ours */\n  }\n}\n",
    ),
];

#[test]
fn what_is_not_of_lb_stays_as_it_was() {
    let p = Project::new();
    for (name, text) in FOREIGN {
        p.write(name, text);
    }
    p.write(".claude/skills/other/SKILL.md", "---\nname: other\n---\n");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let own = std::fs::Permissions::from_mode(0o600);
        std::fs::set_permissions(p.path().join(".cursor/mcp.json"), own).unwrap();
    }
    let clean = p.all();
    let done = p.agent(&["install"]);
    assert_eq!(done["conflicts"], json!([]));
    assert_eq!(done["agents"].as_array().unwrap().len(), 4, "there is a GEMINI.md");
    for (name, text) in FOREIGN {
        // Every line is there, in its order; only a comma may be new in it.
        let plain = |l: &str| l.replace(',', "");
        let now = p.read(name);
        let mut lines = now.lines();
        for l in text.lines() {
            let found = lines.any(|n| plain(n) == plain(l));
            assert!(found, "{name}: {l:?} in\n{now}");
        }
        assert!(now.contains("lorebook") || now.contains("lb agent hook"), "{name}");
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let m = std::fs::metadata(p.path().join(".cursor/mcp.json")).unwrap();
        assert_eq!(m.permissions().mode() & 0o777, 0o600);
    }
    assert_eq!(p.agent(&["install"])["changed"], json!([]));

    let gone = p.agent(&["uninstall"]);
    assert_eq!(
        names(&gone["deleted"]),
        [".claude/skills/lorebook/SKILL.md", ".gemini/settings.json"]
    );
    let now = p.all();
    for (name, text) in &clean {
        let after = String::from_utf8_lossy(&now[name]).into_owned();
        assert_eq!(
            after.trim_end(),
            String::from_utf8_lossy(text).trim_end(),
            "{}",
            name.display()
        );
    }
    assert_eq!(now.len(), clean.len());
}

#[test]
fn a_file_that_cannot_be_read_stops_everything() {
    const LIST: &str = r#"{ "hooks": { "sessionStart": {} } }"#;
    for (name, text, why) in [
        (".claude/settings.json", &b"{ \"hooks\": "[..], "not valid JSON"),
        (".claude/settings.json", b"[]", "it is not a JSON object"),
        (".codex/hooks.json", b"{ \"hooks\": [] }", "hooks is not an object"),
        (
            ".cursor/hooks.json",
            LIST.as_bytes(),
            "hooks.sessionStart is not a list",
        ),
        (".cursor/mcp.json", b"{ 'mcpServers': {} }", "not valid JSON"),
        (".codex/config.toml", b"model = ", "not valid TOML"),
        (".ignore", &[0xff, 0xfe, 0x20], "it is not a UTF-8 text"),
    ] {
        unreadable(name, text, why);
    }
}

fn unreadable(name: &str, text: &[u8], why: &str) {
    let p = Project::new();
    p.write(name, text);
    let before = p.all();
    for what in ["install", "uninstall"] {
        let out = p.lb(&["agent", what]);
        let said = String::from_utf8_lossy(&out.stderr).into_owned();
        assert_eq!(out.status.code(), Some(6), "{what}: {said}");
        assert!(
            said.contains(name) && said.contains(why) && said.contains("nothing was changed"),
            "{said}"
        );
        let out = p.lb(&["agent", what, "--json"]);
        let e: Value = serde_json::from_slice(&out.stderr)
            .or_else(|_| serde_json::from_slice(&out.stdout))
            .unwrap();
        assert_eq!(e["exit"], 6, "{e}");
        assert_eq!(p.all(), before);
        assert_eq!(p.notes(), json!({}));
    }
}

#[test]
fn a_changed_entry_is_reported_and_left_alone() {
    let p = Project::new();
    p.agent(&["install"]);
    let change = |name: &str, from: &str, to: &str| {
        let text = p.read(name);
        assert!(text.contains(from), "{name}: {text}");
        p.write(name, text.replacen(from, to, 1));
    };
    change(".claude/settings.json", "\"timeout\": 5", "\"timeout\": 60");
    change(
        ".claude/skills/lorebook/SKILL.md",
        "---\nname: lorebook\n",
        "---\nname: lorebook\nmine: yes\n",
    );
    change(".codex/config.toml", "command = \"lb\"", "command = \"/opt/lb\"");
    change(".cursor/mcp.json", "\"command\": \"lb\"", "\"command\": \"/opt/lb\"");
    change("AGENTS.md", "<!-- lorebook:end -->", "");
    let mine = p.all();

    let entries = |v: &Value| -> Vec<(String, String)> {
        let all = v["conflicts"].as_array().unwrap().iter();
        all.map(|c| (c["path"].as_str().unwrap().into(), c["entry"].as_str().unwrap().into()))
            .collect()
    };
    let again = p.agent(&["install"]);
    assert_eq!(again["changed"], json!([]));
    let kept = entries(&again);
    let expected = [
        ("AGENTS.md", "block"),
        (".claude/skills/lorebook/SKILL.md", "skill"),
        (".claude/settings.json", "hooks.SessionStart"),
        (".codex/config.toml", "mcp_servers.lorebook"),
        (".cursor/mcp.json", "mcpServers.lorebook"),
    ];
    let expected: Vec<(String, String)> = expected.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
    assert_eq!(kept, expected);
    assert_eq!(p.all(), mine);
    let said = p.ok(&["agent", "install"]);
    assert!(said.contains("left as it is:\n  AGENTS.md (block): "), "{said}");

    let gone = p.agent(&["uninstall"]);
    let mut kept = entries(&gone);
    kept.sort();
    let mut expected = expected;
    expected.sort();
    assert_eq!(kept, expected);
    let settings = p.settings(".claude/settings.json");
    assert_eq!(settings["hooks"]["SessionStart"][0]["hooks"][0]["timeout"], 60);
    assert!(
        settings["hooks"].get("PreToolUse").is_none(),
        "what is lb's goes: {settings}"
    );
    for name in [
        "AGENTS.md",
        ".claude/skills/lorebook/SKILL.md",
        ".codex/config.toml",
        ".cursor/mcp.json",
    ] {
        assert_eq!(p.read(name).into_bytes(), mine[Path::new(name)], "{name}");
    }
}

#[test]
fn names_and_lines_of_others_are_not_taken() {
    let p = Project::new();
    p.write(
        ".cursor/mcp.json",
        "{ \"mcpServers\": { \"lorebook\": { \"url\": \"http://localhost:1\" } } }\n",
    );
    p.write(".codex/config.toml", "[mcp_servers.lorebook]\ncommand = \"other\"\n");
    p.write(".claude/skills/lorebook/SKILL.md", "my own notes\n");
    p.write(".ignore", ".lorebook/\n");
    p.write("CLAUDE.md", "@AGENTS.md\n");
    let before = p.all();
    let done = p.agent(&["install"]);
    assert_eq!(done["conflicts"].as_array().unwrap().len(), 3, "{done}");
    let gone = p.agent(&["uninstall"]);
    let kept: Vec<&str> = gone["conflicts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["path"].as_str().unwrap())
        .collect();
    assert!(kept.contains(&".ignore") && kept.contains(&"CLAUDE.md"), "{gone}");
    assert_eq!(p.all(), before);
}

#[test]
fn an_older_install_is_brought_up_to_date() {
    let p = Project::new();
    p.agent(&["install"]);
    let new = p.all();
    // As an older lb left it: another block, another skill, other entries, and its notes.
    let old_skill = "---\nname: lorebook\n---\nThe words of an older version.\n";
    p.write(".claude/skills/lorebook/SKILL.md", old_skill);
    let block = p
        .read("AGENTS.md")
        .replace("## Project memory", "## Memory of long ago");
    p.write("AGENTS.md", format!("# Rules\n\n{block}\n- After it.\n"));
    for name in [
        ".claude/settings.json",
        ".cursor/mcp.json",
        ".codex/config.toml",
        ".cursor/hooks.json",
    ] {
        let old = p.read(name).replace("5", "9").replace("\"mcp\"", "\"mcp\", \"--old\"");
        p.write(name, old);
    }
    let notes = p.path().join(".git/lorebook/agents.json");
    let text = std::fs::read_to_string(&notes).unwrap();
    let mut book: Value = serde_json::from_str(&text).unwrap();
    let own = &mut book[""];
    let sha = {
        use sha2::{Digest as _, Sha256};
        hex::encode(Sha256::digest(old_skill.as_bytes()))
    };
    own["texts"][".claude/skills/lorebook/SKILL.md"] = sha.into();
    for (_, e) in own["entries"].as_object_mut().unwrap() {
        let old = e.to_string().replace("5", "9").replace("\"mcp\"", "\"mcp\",\"--old\"");
        *e = serde_json::from_str(&old.replace("\\\"mcp\\\"", "\\\"mcp\\\", \\\"--old\\\"")).unwrap();
    }
    std::fs::write(&notes, book.to_string()).unwrap();

    let done = p.agent(&["install"]);
    assert_eq!(done["conflicts"], json!([]), "{done}");
    let mut now = p.all();
    let agents = String::from_utf8(now.remove(Path::new("AGENTS.md")).unwrap()).unwrap();
    assert!(
        agents.starts_with("# Rules\n\n<!-- lorebook:begin -->") && agents.ends_with("\n- After it.\n"),
        "{agents}"
    );
    assert!(agents.contains("## Project memory") && !agents.contains("long ago"));
    for (name, text) in &now {
        let (is, was) = (String::from_utf8_lossy(text), String::from_utf8_lossy(&new[name]));
        assert_eq!(is, was, "{}", name.display());
    }
    p.agent(&["uninstall"]);
    assert_eq!(p.all().into_keys().collect::<Vec<_>>(), [Path::new("AGENTS.md")]);
    assert_eq!(p.read("AGENTS.md"), "# Rules\n\n- After it.\n");
}

#[test]
fn another_clone_can_take_it_back_too() {
    let p = Project::new();
    p.agent(&["install"]);
    // The notes are not committed.
    std::fs::remove_file(p.path().join(".git/lorebook/agents.json")).unwrap();
    let gone = p.agent(&["uninstall"]);
    let left: Vec<PathBuf> = p.all().into_keys().collect();
    // Both could be somebody's own words.
    assert_eq!(left, [Path::new(".ignore"), Path::new("CLAUDE.md")]);
    assert_eq!(gone["conflicts"].as_array().unwrap().len(), 2, "{gone}");
}

#[cfg(unix)]
#[test]
fn a_failure_in_the_middle_puts_everything_back() {
    use std::os::unix::fs::PermissionsExt as _;
    let p = Project::new();
    p.write("AGENTS.md", "# Rules\n");
    p.write(".cursor/mcp.json", "{}\n");
    let cursor = p.path().join(".cursor");
    let rights = |mode| std::fs::set_permissions(&cursor, std::fs::Permissions::from_mode(mode)).unwrap();
    rights(0o555);
    if std::fs::write(cursor.join("probe"), "").is_ok() {
        // The administrator can write everywhere: nothing fails here.
        rights(0o755);
        return;
    }
    let before = p.all();
    let out = p.lb(&["agent", "install"]);
    let said = String::from_utf8_lossy(&out.stderr).into_owned();
    assert_eq!(out.status.code(), Some(1), "{said}");
    assert!(
        said.contains(".cursor/") && said.contains("nothing was changed"),
        "{said}"
    );
    assert_eq!((p.all(), p.notes()), (before, json!({})));
    rights(0o755);
    p.agent(&["install"]);
    let set = p.all();
    rights(0o555);
    assert_eq!(p.lb(&["agent", "uninstall"]).status.code(), Some(1));
    assert_eq!(p.all(), set);
    rights(0o755);
}

#[cfg(unix)]
#[test]
fn links_are_followed_inside_the_project_only() {
    let p = Project::new();
    p.write("AGENTS.md", "# Rules\n");
    for name in ["CLAUDE.md", "GEMINI.md"] {
        std::os::unix::fs::symlink("AGENTS.md", p.path().join(name)).unwrap();
    }
    p.agent(&["install"]);
    assert_eq!(p.read("AGENTS.md").matches("lorebook:begin").count(), 1);
    assert!(p.path().join("CLAUDE.md").is_symlink());
    assert_eq!(p.agent(&["install"])["changed"], json!([]));
    p.agent(&["uninstall"]);
    assert_eq!(p.read("CLAUDE.md"), "# Rules\n");

    let other = tempfile::tempdir().unwrap();
    for (link, to) in [
        (".claude", other.path().to_path_buf()),
        (".codex", other.path().join("not-there")),
    ] {
        std::os::unix::fs::symlink(&to, p.path().join(link)).unwrap();
        let out = p.lb(&["agent", "install"]);
        let said = String::from_utf8_lossy(&out.stderr).into_owned();
        assert_eq!(out.status.code(), Some(6), "{said}");
        assert_eq!(std::fs::read_dir(other.path()).unwrap().count(), 0);
        std::fs::remove_file(p.path().join(link)).unwrap();
    }
    assert_eq!(p.read("AGENTS.md"), "# Rules\n");
}

#[test]
fn an_unknown_agent_and_a_memory_of_cm() {
    let p = Project::new();
    for what in ["install", "uninstall"] {
        let out = p.lb(&["agent", what, "--agent", "abacus"]);
        assert_eq!(out.status.code(), Some(2));
        let said = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(said.contains("claude, codex, cursor, gemini"), "{said}");
    }
    let toml = p.read("lorebook.toml");
    p.write("lorebook.toml", format!("owner = \"cm\"\n{toml}"));
    let done = p.agent(&["install"]);
    for a in done["agents"].as_array().unwrap() {
        assert!(
            names(&a["limitations"])[0].contains("the hooks stay silent here"),
            "{a}"
        );
    }
}
