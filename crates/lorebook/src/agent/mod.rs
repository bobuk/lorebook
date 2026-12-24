//! lb and coding agents (decisions 28-30): the block in AGENTS.md, the skill, and the
//! tasks lb prints for an agent (import of existing documents, cleaning). lb calls no model.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use anyhow::Result;
use lorebook_core::{Filter, Git, Hint, Store, areas_of, count, hints, stale};
use serde_json::json;

use crate::ctx::{Ctx, open};
use crate::out::Out;

pub const BLOCK: &str = include_str!("block.md");
pub const SKILL: &str = include_str!("skill.md");
const BEGIN: &str = "<!-- lorebook:begin -->";
const END: &str = "<!-- lorebook:end -->";

/// A text with lb's block put in, or put back where it was.
pub fn with_block(text: &str) -> String {
    let block = format!("{BEGIN}\n{}{END}\n", BLOCK.trim_end().to_string() + "\n");
    if let (Some(b), Some(e)) = (text.find(BEGIN), text.find(END))
        && b < e
    {
        let after = text[e + END.len()..]
            .strip_prefix('\n')
            .unwrap_or(&text[e + END.len()..]);
        return format!("{}{block}{after}", &text[..b]);
    }
    if text.trim().is_empty() {
        return block;
    }
    format!("{}\n\n{block}", text.trim_end())
}

/// Writes a file when its text differs; returns whether it did.
fn put(path: &Path, text: &str, dry: bool, changed: &mut Vec<String>, repo: &Path) -> Result<()> {
    if std::fs::read_to_string(path).ok().as_deref() == Some(text) {
        return Ok(());
    }
    if !dry {
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d)?;
        }
        std::fs::write(path, text)?;
    }
    changed.push(path.strip_prefix(repo).unwrap_or(path).display().to_string());
    Ok(())
}

/// `lb agent install`: AGENTS.md always; Claude Code: CLAUDE.md and the skill; Gemini CLI:
/// GEMINI.md; and .ignore, so agents' file search skips the export.
pub fn install(o: &Out, dir: Option<&Path>, agents: &[String], dry: bool) -> Result<()> {
    let c = open(dir)?;
    let repo = c.repo.clone();
    let wants = |a: &str| agents.is_empty() && a != "gemini" || agents.iter().any(|x| x == a);
    let mut changed = Vec::new();

    let agents_md = repo.join("AGENTS.md");
    let text = std::fs::read_to_string(&agents_md).unwrap_or_default();
    put(&agents_md, &with_block(&text), dry, &mut changed, &repo)?;

    if wants("claude") {
        let claude = repo.join("CLAUDE.md");
        match std::fs::read_to_string(&claude) {
            Ok(t) if t.contains("@AGENTS.md") => {}
            Ok(t) => put(&claude, &with_block(&t), dry, &mut changed, &repo)?,
            Err(_) => put(&claude, "@AGENTS.md\n", dry, &mut changed, &repo)?,
        }
        put(
            &repo.join(".claude/skills/lorebook/SKILL.md"),
            SKILL,
            dry,
            &mut changed,
            &repo,
        )?;
    }
    let gemini = repo.join("GEMINI.md");
    if wants("gemini") || (agents.is_empty() && gemini.exists()) {
        let t = std::fs::read_to_string(&gemini).unwrap_or_default();
        put(&gemini, &with_block(&t), dry, &mut changed, &repo)?;
    }

    let line = format!("{}/", c.cfg.root.trim_end_matches('/'));
    let ignore = repo.join(".ignore");
    let t = std::fs::read_to_string(&ignore).unwrap_or_default();
    if !t
        .lines()
        .any(|l| l.trim() == line || l.trim() == line.trim_end_matches('/'))
    {
        let new = if t.is_empty() || t.ends_with('\n') {
            format!("{t}{line}\n")
        } else {
            format!("{t}\n{line}\n")
        };
        put(&ignore, &new, dry, &mut changed, &repo)?;
    }
    let verb = if dry { "would change" } else { "changed" };
    o.done(
        &json!({ "changed": changed, "dry_run": dry }),
        &if changed.is_empty() {
            "agents are set up already".to_string()
        } else {
            format!("{verb}:\n  {}", changed.join("\n  "))
        },
    );
    Ok(())
}

/// Documents an import could take: text files in git (or under the folder), outside the
/// export and the agent files.
fn documents(c: &Ctx) -> Result<Vec<String>> {
    const EXT: [&str; 6] = ["md", "markdown", "txt", "rst", "adoc", "org"];
    let skip_names = ["AGENTS.md", "CLAUDE.md", "GEMINI.md"];
    let root = format!("{}/", c.cfg.root.trim_end_matches('/'));
    let files: Vec<String> = match Git::open(&c.repo) {
        Some(g) => g
            .run(&["ls-files", "-co", "--exclude-standard", "-z"])?
            .split('\0')
            .filter(|s| !s.is_empty())
            .map(String::from)
            .collect(),
        None => {
            let mut out = Vec::new();
            walk(&c.repo, &c.repo, &mut out)?;
            out
        }
    };
    Ok(files
        .into_iter()
        .filter(|f| {
            let name = f.rsplit('/').next().unwrap_or(f);
            let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase());
            ext.is_some_and(|e| EXT.contains(&e.as_str()))
                && !f.starts_with(&root)
                && !f.starts_with(".claude/")
                && !f.starts_with(".agents/")
                && !f.starts_with(".spruce/")
                && !skip_names.contains(&name)
                && !name.to_ascii_uppercase().starts_with("LICENSE")
        })
        .collect())
}

fn walk(base: &Path, dir: &Path, out: &mut Vec<String>) -> Result<()> {
    for e in std::fs::read_dir(dir)? {
        let e = e?;
        let name = e.file_name().to_string_lossy().to_string();
        if name.starts_with('.') || name == "target" || name == "node_modules" {
            continue;
        }
        let p: PathBuf = e.path();
        if e.file_type()?.is_dir() {
            walk(base, &p, out)?;
        } else if let Ok(r) = p.strip_prefix(base) {
            out.push(r.to_string_lossy().replace('\\', "/"));
        }
    }
    Ok(())
}

/// `lb import --prompt`: the task of bringing existing documents into memory (decision 29).
pub fn import_prompt(o: &Out, dir: Option<&Path>, area: Option<&str>) -> Result<()> {
    let c = open(dir)?;
    let areas = c.store.areas()?;
    if let Some(a) = area {
        c.store.area(a)?;
    }
    let records = c.store.records(&Filter {
        all: true,
        ..Filter::default()
    })?;
    let referenced: BTreeSet<&str> = records.iter().flat_map(|r| r.refs.iter().map(String::as_str)).collect();
    let mut by_area: BTreeMap<String, Vec<(String, usize, bool)>> = BTreeMap::new();
    for d in documents(&c)? {
        let tokens = std::fs::read_to_string(c.repo.join(&d)).map(|t| count(&t)).unwrap_or(0);
        let of = areas_of(&areas, std::slice::from_ref(&d));
        let key = of.first().cloned().unwrap_or_else(|| "(no area)".into());
        let done = referenced.contains(d.as_str());
        by_area.entry(key).or_default().push((d, tokens, done));
    }
    let mut s = String::from("# Task: bring this project's documents into its memory (lorebook)\n\n");
    s += "Memory is read and written only with `lb`. Work one area at a time";
    match area {
        Some(a) => s += &format!(": this task is area `{a}`.\n\n"),
        None => s += ". Start with the area the person names, else the first below.\n\n",
    }
    s += "## Areas\n\n";
    for a in &areas {
        let n = records
            .iter()
            .filter(|r| r.area.as_deref() == Some(a.key.as_str()))
            .count();
        s += &format!(
            "- `{}` {}: {} ({} records; paths {})\n",
            a.key,
            a.title,
            a.about,
            n,
            a.paths.join(", ")
        );
    }
    if areas.is_empty() {
        s += "- none yet: read the documents, then make areas with `lb area add <key> --title … --about … --path <glob>`.\n";
    }
    s += "\n## Documents\n\nGrouped by the area whose paths hold them; `[in memory]` means a record already refers to it.\n\n";
    for (a, docs) in &by_area {
        if area.is_some_and(|x| x != a && a != "(no area)") {
            continue;
        }
        s += &format!("### {a}\n\n");
        for (d, t, done) in docs {
            s += &format!("- {d} · {t} tokens{}\n", if *done { " · [in memory]" } else { "" });
        }
        s += "\n";
    }
    s += "## How\n\n\
1. Read one document at a time. Skip what is only for people (how to install, badges, changelogs).\n\
2. For each decision in it (a choice someone could ask \"why?\" about): `lb search <its words>` first; if memory has it, skip it or `lb edit` the record; else `lb add --area <area> --title \"…\" --text \"…\" --ref <document path>`. One decision per record, plain simple English, what first, then why.\n\
3. How a part works: `--kind logic`; where things are: `--kind map`; plans: `--kind plan`; other lasting text: `--kind doc`. Each with `--ref <document path>`, so a repeated import sees it is done.\n\
4. Rules that hold now go into the area spec as bullets, each ending with its decisions: `lb show spec-<area>`, then `lb edit spec-<area> --base <version> --file -`.\n\
5. `lb check` must say \"memory ok\".\n\
6. Then ask the person, for each document you read: delete it, replace it with a short stub that points to `lb`, or keep it (documents for people, such as README). Do what they say.\n";
    o.print(&json!({ "prompt": s, "documents": by_area }), &s);
    Ok(())
}

fn hint_lines(hs: &[Hint]) -> String {
    let mut s = String::new();
    for h in hs {
        s += &format!("- [{}] {}\n", h.rule, h.message);
    }
    s
}

/// `lb defrag --prompt`: the task of cleaning memory (decision 30).
pub fn defrag_prompt(o: &Out, dir: Option<&Path>) -> Result<()> {
    let c = open(dir)?;
    let hs = hints(&c.cfg, &c.store)?;
    let stale_found = match Git::open(&c.repo) {
        Some(g) if !std::path::Path::new(&c.cfg.root).is_absolute() => {
            let mut recs = Vec::new();
            for r in c.store.records(&Filter::default())? {
                let rel = format!(
                    "{}/{}",
                    c.cfg.root.trim_end_matches('/'),
                    lorebook_core::record_path(&c.cfg, &r)?
                );
                recs.push((r, rel));
            }
            stale(&g, &c.repo, &recs)?
        }
        _ => Vec::new(),
    };
    let mut s = String::from("# Task: clean this project's memory (lorebook)\n\n");
    s += "Work on a branch of your own (with spruce: `spruce start \"clean memory\"`). Memory is read and written only with `lb`. Never delete a record: a record that is wrong or merged into another is replaced (`lb add … --replaces KEY`).\n\n";
    s += "## Found\n\n";
    if hs.is_empty() && stale_found.is_empty() {
        s += "Nothing: memory is clean. Tell the person and stop.\n";
    }
    s += &hint_lines(&hs);
    for st in &stale_found {
        let what: Vec<String> = st
            .changed
            .iter()
            .map(|(p, _)| format!("{p} changed"))
            .chain(st.missing.iter().map(|p| format!("{p} is gone")))
            .collect();
        s += &format!("- [stale] {} «{}»: {} since it\n", st.key, st.title, what.join(", "));
    }
    s += "\n## How\n\n\
- over_limit: split the record: the short part stands alone; details go into sections, or into a new record with `--why KEY`.\n\
- cites_replaced: the spec bullet cites a replaced decision: point it at the one that replaced it, or change the bullet to what holds now (`lb edit spec-<area>`).\n\
- maybe_duplicate: `lb show` both; if they say the same, write one record that replaces both (`--replaces A --replaces B`); if not, leave them.\n\
- ambiguous_conflict: two branches linked one pair: `lb conflict resolve` all but one, saying where its reason went.\n\
- one_sided_replace: add the missing key to the newer record's replaces (`lb show`, then `lb edit`), or ask the person.\n\
- stale: read the record and the code; if the record no longer holds, replace it; if it holds, nothing to do (lb stale lists it again until the record changes, so say so in your report).\n\
- At the end `lb check` must say \"memory ok\"; finish the branch for the person to review.\n";
    let stale_json: Vec<_> = stale_found
        .iter()
        .map(|x| json!({ "key": x.key, "title": x.title }))
        .collect();
    o.print(&json!({ "prompt": s, "hints": hs, "stale": stale_json }), &s);
    Ok(())
}

/// The short note lb check adds when memory could be cleaner.
pub fn cleaning_note(store: &Store, cfg: &lorebook_core::Config) -> Option<(usize, String)> {
    let hs = hints(cfg, store).ok()?;
    (!hs.is_empty()).then(|| {
        (
            hs.len(),
            format!(
                "memory could be cleaner: {} hint(s); when the person asks, an agent cleans from `lb defrag --prompt`",
                hs.len()
            ),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_block_goes_in_once_and_comes_back_in_place() {
        let once = with_block("# Rules\n\n- be kind\n");
        assert!(once.starts_with("# Rules\n\n- be kind\n\n<!-- lorebook:begin -->"));
        assert_eq!(with_block(&once), once);
        let edited = once.replace("## Project memory", "## Old memory") + "\n- more\n";
        let again = with_block(&edited);
        assert!(again.contains("## Project memory") && !again.contains("Old memory") && again.ends_with("- more\n"));
    }
}
