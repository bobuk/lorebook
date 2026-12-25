//! lb and agents: install, the import and cleaning tasks, each test in its own git folder.

use std::path::Path;
use std::process::{Command, Output};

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

fn json(dir: &Path, args: &[&str]) -> serde_json::Value {
    let mut a = args.to_vec();
    a.push("--json");
    serde_json::from_str(&ok(dir, &a)).unwrap()
}

fn project() -> tempfile::TempDir {
    let d = tempfile::tempdir().unwrap();
    assert!(
        Command::new("git")
            .args(["init", "-q"])
            .current_dir(d.path())
            .status()
            .unwrap()
            .success()
    );
    ok(d.path(), &["init"]);
    ok(
        d.path(),
        &[
            "area",
            "add",
            "core",
            "--title",
            "Core",
            "--about",
            "The core.",
            "--path",
            "src/**",
        ],
    );
    d
}

#[test]
fn install_sets_up_agents_and_runs_again_safely() {
    let d = project();
    let p = d.path();
    std::fs::write(p.join("AGENTS.md"), "# Rules\n\n- Be brief.\n").unwrap();
    let first = json(p, &["agent", "install"]);
    let changed: Vec<&str> = first["changed"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    assert_eq!(
        changed,
        vec![
            "AGENTS.md",
            "CLAUDE.md",
            ".claude/skills/lorebook/SKILL.md",
            ".claude/settings.json",
            ".codex/hooks.json",
            ".codex/config.toml",
            ".cursor/hooks.json",
            ".cursor/mcp.json",
            ".ignore"
        ]
    );
    let agents = std::fs::read_to_string(p.join("AGENTS.md")).unwrap();
    assert!(agents.starts_with("# Rules\n\n- Be brief.\n\n<!-- lorebook:begin -->"));
    assert_eq!(std::fs::read_to_string(p.join("CLAUDE.md")).unwrap(), "@AGENTS.md\n");
    assert_eq!(std::fs::read_to_string(p.join(".ignore")).unwrap(), ".lorebook/\n");
    assert!(
        std::fs::read_to_string(p.join(".claude/skills/lorebook/SKILL.md"))
            .unwrap()
            .starts_with("---\nname: lorebook\n")
    );
    assert_eq!(json(p, &["agent", "install"])["changed"].as_array().unwrap().len(), 0);
    let gem = json(p, &["agent", "install", "--agent", "gemini", "--dry-run"]);
    assert_eq!(gem["changed"][0], "GEMINI.md");
    assert!(!p.join("GEMINI.md").exists());
}

#[test]
fn texts_of_an_older_lb_are_renewed_unless_git_tracks_them_or_somebody_changed_them() {
    let d = project();
    let p = d.path();
    ok(p, &["agent", "install", "--agent", "claude"]);
    let skill = p.join(".claude/skills/lorebook/SKILL.md");
    let agents = p.join("AGENTS.md");
    let read = |f: &Path| std::fs::read_to_string(f).unwrap();
    let new = (read(&skill), read(&agents));
    let block = include_str!("fixtures/agent/block-old.md").trim_end();
    let old = (
        include_str!("fixtures/agent/skill-old.md").to_string(),
        format!("<!-- lorebook:begin -->\n{block}\n<!-- lorebook:end -->\n"),
    );
    let put = |t: &(String, String)| {
        std::fs::write(&skill, &t.0).unwrap();
        std::fs::write(&agents, &t.1).unwrap();
    };
    let says = |args: &[&str]| String::from_utf8(lb(p, args).stderr).unwrap().contains("older lb");
    put(&old);
    assert!(!says(&["status"]));
    assert_eq!((read(&skill), read(&agents)), new);
    // The person's own words around the block stay, and their words in lb's texts win.
    let around = format!("# Rules\n\n{}\nmore\n", old.1);
    let mine = (format!("{}mine\n", old.0), around);
    put(&mine);
    ok(p, &["context", "src/a.rs"]);
    assert_eq!(read(&skill), mine.0);
    assert_eq!(read(&agents), format!("# Rules\n\n{}\nmore\n", new.1));
    // What git tracks is the project's to commit.
    put(&old);
    let add = Command::new("git")
        .args(["add", "AGENTS.md", ".claude"])
        .current_dir(p)
        .status();
    assert!(add.unwrap().success());
    assert!(says(&["check"]) && says(&["status"]));
    assert!(!says(&["check", "--json"]) && !says(&["context", "src/a.rs"]));
    assert_eq!((read(&skill), read(&agents)), old);
}

#[cfg(unix)]
#[test]
fn old_texts_are_renewed_through_links_inside_the_project_only() {
    use std::os::unix::fs::symlink;
    let block = include_str!("fixtures/agent/block-old.md").trim_end();
    let block = format!("<!-- lorebook:begin -->\n{block}\n<!-- lorebook:end -->\n");
    let skill = include_str!("fixtures/agent/skill-old.md");
    let read = |f: &Path| std::fs::read_to_string(f).unwrap();
    let all: [&[&str]; 3] = [&["context", "src/a.rs"], &["status"], &["check"]];

    let other = tempfile::tempdir().unwrap();
    let o = other.path();
    let theirs = o.join("skills/lorebook/SKILL.md");
    std::fs::create_dir_all(theirs.parent().unwrap()).unwrap();
    std::fs::write(&theirs, skill).unwrap();
    let texts = ["AGENTS.md", "CLAUDE.md", "GEMINI.md"];
    for name in texts {
        std::fs::write(o.join(name), &block).unwrap();
    }
    // The skill by a link of its folder, then by one of its own.
    for own in [false, true] {
        let d = project();
        let p = d.path();
        for name in texts {
            symlink(o.join(name), p.join(name)).unwrap();
        }
        if own {
            std::fs::create_dir_all(p.join(".claude/skills/lorebook")).unwrap();
            symlink(&theirs, p.join(".claude/skills/lorebook/SKILL.md")).unwrap();
        } else {
            symlink(o, p.join(".claude")).unwrap();
        }
        for args in all {
            let said = String::from_utf8(lb(p, args).stderr).unwrap();
            assert!(!said.contains("older lb"), "{args:?}: {said}");
            assert_eq!(read(&theirs), skill, "{args:?}");
            for name in texts {
                assert_eq!(read(&o.join(name)), block, "{args:?} {name}");
            }
        }
    }

    // A link inside the project is followed and stays a link, also when the project itself
    // is reached through one.
    let d = project();
    let p = d.path();
    std::fs::write(p.join("AGENTS.md"), &block).unwrap();
    symlink("AGENTS.md", p.join("CLAUDE.md")).unwrap();
    let way = o.join("way");
    symlink(p, &way).unwrap();
    ok(o, &["-C", way.to_str().unwrap(), "status"]);
    assert_ne!(read(&p.join("AGENTS.md")), block);
    assert!(p.join("CLAUDE.md").is_symlink());
}

#[test]
fn the_import_task_lists_documents_and_what_memory_has() {
    let d = project();
    let p = d.path();
    std::fs::create_dir_all(p.join("docs")).unwrap();
    std::fs::write(p.join("docs/deploy.md"), "# Deploy\n\nWe deploy from main only.\n").unwrap();
    std::fs::write(p.join("docs/ui.md"), "# UI\n\nDark theme.\n").unwrap();
    std::fs::write(p.join("AGENTS.md"), "rules\n").unwrap();
    ok(
        p,
        &[
            "add",
            "--area",
            "core",
            "--title",
            "Deploy from main",
            "--text",
            "Only main.",
            "--ref",
            "docs/deploy.md",
        ],
    );
    let task = ok(p, &["import", "--prompt"]);
    assert!(
        task.contains("- docs/deploy.md · ") && task.contains("[in memory]"),
        "{task}"
    );
    assert!(
        task.contains("- docs/ui.md · ") && !task.contains("AGENTS.md ·"),
        "{task}"
    );
    for destructive in ["delete", "stub", "replace it", "lb add", "lb edit", "lb area add"] {
        assert!(!task.contains(destructive), "{destructive}: {task}");
    }
    assert!(task.contains("do not change, move or remove any document"));
    assert!(task.contains("lb import --apply <file> --yes") && task.contains("Only when they agree"));
    assert_eq!(lb(p, &["import", "--prompt", "--area", "nope"]).status.code(), Some(3));

    // One area: its own documents and those no area has.
    std::fs::create_dir_all(p.join("src")).unwrap();
    std::fs::write(p.join("src/notes.md"), "# Notes\n\nThe core.\n").unwrap();
    std::fs::write(p.join("web.md"), "# Web\n").unwrap();
    ok(
        p,
        &[
            "area", "add", "web", "--title", "Web", "--about", "Pages.", "--path", "web.md",
        ],
    );
    let core = json(p, &["import", "--prompt", "--area", "core"]);
    let text = core["prompt"].as_str().unwrap();
    assert!(text.contains("### core\n\n- src/notes.md · ") && text.contains("- docs/ui.md · "));
    assert!(!text.contains("web.md ·") && text.contains("This task is area `core`."));
    assert_eq!(core["documents"]["core"][0][0], "src/notes.md");
    assert!(core["documents"].get("web").is_none());
    assert_eq!(
        core["documents"]["(no area)"][0][2], true,
        "docs/deploy.md is in memory"
    );
    let web = ok(p, &["import", "--prompt", "--area", "web"]);
    assert!(web.contains("- web.md · ") && !web.contains("src/notes.md ·"));
}

#[test]
fn cleaning_hints_reach_check_and_the_task() {
    let d = project();
    let p = d.path();
    ok(
        p,
        &[
            "add",
            "--area",
            "core",
            "--title",
            "Deploy only from main",
            "--text",
            "Main only.",
        ],
    );
    // Saved, and like the first one: exit 8.
    let again = lb(
        p,
        &[
            "add",
            "--area",
            "core",
            "--title",
            "Deploy only from the main branch",
            "--text",
            "Again.",
        ],
    );
    assert_eq!(again.status.code(), Some(8));
    ok(
        p,
        &[
            "add",
            "--area",
            "core",
            "--title",
            "Keep logs",
            "--text",
            "Keep them.",
            "--replaces",
            "d-0001",
        ],
    );
    ok(
        p,
        &[
            "add",
            "--kind",
            "spec",
            "--area",
            "core",
            "--title",
            "core spec",
            "--text",
            "- Deploy from main. (decision 1)",
        ],
    );
    let check = ok(p, &["check"]);
    assert!(
        check.starts_with("memory ok\nmemory could be cleaner: 1 hint(s)"),
        "{check}"
    );
    let hints = json(p, &["defrag"]);
    let rules: Vec<&str> = hints["hints"]
        .as_array()
        .unwrap()
        .iter()
        .map(|h| h["rule"].as_str().unwrap())
        .collect();
    assert_eq!(rules, vec!["cites_replaced"]);
    ok(
        p,
        &[
            "add",
            "--area",
            "core",
            "--title",
            "Keep logs for a week",
            "--text",
            "Seven days.",
        ],
    );
    let task = ok(p, &["defrag", "--prompt"]);
    assert!(
        task.contains("[maybe_duplicate] d-0003 «Keep logs» and d-0004 «Keep logs for a week»"),
        "{task}"
    );
    assert!(task.contains("Work on a branch of your own"));
}
