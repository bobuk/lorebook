//! The reviewed import of documents through the public API, each test in its own temp folder.
//! Every document here is made up.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use lorebook_core::*;
use proptest::prelude::*;

const TOML: &str = "format = 1\nroot = \".lorebook\"\n";

/// A project folder with its memory; the store is outside the export, as lb has it.
struct Project {
    dir: tempfile::TempDir,
}

fn by() -> By {
    By {
        author: "import".into(),
        human: false,
        at: "2026-12-20".into(),
    }
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        out.push(p.clone());
        if p.is_dir() {
            walk(&p, out);
        }
    }
}

impl Project {
    fn new(files: &[(&str, &str)]) -> Project {
        let p = Project {
            dir: tempfile::tempdir().unwrap(),
        };
        p.write("lorebook.toml", TOML);
        for (path, text) in files {
            p.write(path, text);
        }
        p
    }

    fn path(&self, p: &str) -> PathBuf {
        self.dir.path().join(p)
    }

    fn write(&self, path: &str, text: &str) {
        let p = self.path(path);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }

    fn read(&self, path: &str) -> String {
        std::fs::read_to_string(self.path(path)).unwrap()
    }

    fn place(&self) -> ImportPlace {
        ImportPlace {
            project: self.dir.path().to_path_buf(),
            config: self.path("lorebook.toml"),
            export: self.path(".lorebook"),
            store: self.path(".cache/store.db"),
        }
    }

    fn cfg(&self) -> Config {
        Config::parse(&self.read("lorebook.toml")).unwrap()
    }

    fn sources(&self) -> Sources {
        let mut all = Vec::new();
        walk(self.dir.path(), &mut all);
        let mut s = Sources::default();
        for p in all.iter().filter(|p| p.is_file()) {
            let rel = p.strip_prefix(self.dir.path()).unwrap().to_str().unwrap().to_string();
            if rel.starts_with('.') || rel == "lorebook.toml" {
                continue;
            }
            if rel.ends_with(".md") {
                s.documents
                    .push(Document::new(rel.as_str(), &std::fs::read_to_string(p).unwrap()));
            }
            s.files.push(rel);
        }
        s
    }

    fn memory(&self) -> Memory {
        let at = self.place();
        Memory::read(&self.cfg(), &at.export, Some(&at.store)).unwrap()
    }

    fn preview(&self) -> ImportPreview {
        preview_import(&self.cfg(), &self.memory(), &self.sources())
    }

    fn check(&self, list: &[ImportProposal]) -> ImportOutcome {
        let config = self.read("lorebook.toml");
        check_import(&config, &self.memory(), &self.sources(), &listed(list), &by()).unwrap()
    }

    fn try_apply(&self, list: &[ImportProposal]) -> Result<ImportOutcome> {
        apply_import(&self.place(), &self.sources(), &listed(list), &by())
    }

    /// Applies a list that must be good, and checks the memory after it.
    fn apply(&self, list: &[ImportProposal]) -> ImportOutcome {
        let dry = self.check(list);
        let out = self.try_apply(list).unwrap();
        assert_eq!(out.problems, []);
        assert_eq!(dry.actions, out.actions, "a dry run says what is written");
        let found = check(&self.cfg(), &self.path(".lorebook"), self.dir.path()).unwrap();
        assert_eq!(found, []);
        out
    }

    /// Imports everything the preview proposes.
    fn import(&self) -> ImportOutcome {
        self.apply(&self.preview().proposals)
    }

    fn store(&self) -> Store {
        let at = self.place();
        let mut s = Store::open(&at.store, &self.cfg()).unwrap();
        s.sync(&self.cfg(), &at.export).unwrap();
        s
    }

    /// Writes a memory by hand, as lb add and lb edit do.
    fn by_hand(&self, f: impl FnOnce(&mut Store, &Config) -> Vec<String>) {
        let cfg = self.cfg();
        let mut s = self.store();
        let keys = f(&mut s, &cfg);
        let files = s.export_keys(&cfg, &keys).unwrap();
        s.write_export(&self.path(".lorebook"), &files).unwrap();
    }

    /// Every file and folder with its bytes.
    fn state(&self) -> BTreeMap<PathBuf, Option<Vec<u8>>> {
        let mut all = Vec::new();
        walk(self.dir.path(), &mut all);
        all.into_iter().map(|p| (p.clone(), std::fs::read(&p).ok())).collect()
    }
}

fn listed(list: &[ImportProposal]) -> ImportList {
    ImportList {
        format: 1,
        proposals: list.to_vec(),
    }
}

/// The proposal whose content has these words.
fn with<'a>(p: &'a ImportPreview, words: &str) -> &'a ImportProposal {
    let found: Vec<&ImportProposal> = p.proposals.iter().filter(|x| x.content.contains(words)).collect();
    assert_eq!(found.len(), 1, "{words}: {:#?}", p.proposals);
    found[0]
}

fn status(p: &ImportPreview, words: &str) -> ImportStatus {
    with(p, words).status.unwrap()
}

fn rules(o: &ImportOutcome) -> Vec<&str> {
    o.problems.iter().map(|p| p.rule.as_str()).collect()
}

fn decision(title: &str, body: &str, refs: &[&str]) -> New {
    New {
        kind: "decision".into(),
        title: title.into(),
        body: body.into(),
        refs: refs.iter().map(|r| r.to_string()).collect(),
        author: "agent".into(),
        at: "2026-12-01".into(),
        ..New::default()
    }
}

const GUIDE: &str = "\
# Lantern

Lantern draws star maps from a catalog file.

## Storage

- Keep the catalog in one file because copies went out of step.
- Never cache a rendered map, to avoid old stars on it.

## Tests

- When a drawing test fails, look at the picture before you change the test.
";

const ADR: &str = "\
# 1. Render in one pass

## Status

Accepted

## Context

Two passes were slow.

## Decision

We render every layer in one pass.

## Consequences

Layers cannot be mixed later.
";

fn lantern() -> Project {
    Project::new(&[("AGENTS.md", GUIDE), ("docs/adr/0001-one-pass.md", ADR)])
}

#[test]
fn a_repeated_import_finds_nothing_to_do() {
    let p = lantern();
    let first = p.preview();
    assert_eq!(first.proposals.len(), 5);
    assert!(first.proposals.iter().all(|x| x.status == Some(ImportStatus::New)));
    assert_eq!(p.preview(), first, "the same input gives the same list");
    let done = p.import();
    assert_eq!(done.kinds_added, ["lesson"]);
    let second = p.preview();
    let ids = |v: &ImportPreview| v.proposals.iter().map(|x| x.id.clone()).collect::<Vec<_>>();
    assert_eq!(ids(&second), ids(&first), "the ids are stable");
    assert!(
        second
            .proposals
            .iter()
            .all(|x| x.status == Some(ImportStatus::Unchanged))
    );
    let before = p.state();
    for list in [&second.proposals, &first.proposals[..1].to_vec()] {
        // The first list still says `new`; the memory has it by now.
        let out = p.try_apply(list).unwrap();
        assert!(out.problems.is_empty() && out.written.is_empty(), "{out:#?}");
        assert!(out.actions.iter().all(|a| a.action == ImportVerb::Unchanged));
    }
    assert_eq!(p.state(), before);
}

#[test]
fn records_say_where_they_came_from() {
    let p = lantern();
    p.import();
    let s = p.store();
    let all = s.records(&Filter::default()).unwrap();
    assert_eq!(all.len(), 4);
    for r in &all {
        let from = Provenance::of_record(r).unwrap();
        assert_eq!(r.refs, std::slice::from_ref(&from.path), "a relative path and no line");
        let text = p.read(&format!(".lorebook/{}", record_path(&p.cfg(), r).unwrap()));
        assert!(text.contains(&format!("import_fragment = \"{}\"", from.fragment)));
    }
    let of_guide: std::collections::BTreeSet<String> = all
        .iter()
        .filter_map(Provenance::of_record)
        .filter(|f| f.path == "AGENTS.md")
        .map(|f| f.fragment)
        .collect();
    assert_eq!(of_guide.len(), 3, "each fragment of one file has its name");
    let adr = all.iter().find(|r| r.adr).unwrap();
    assert_eq!(adr.title, "Render in one pass");
    assert!(
        adr.body
            .starts_with("We render every layer in one pass.\n\n# Context\n\nTwo passes were slow.")
    );
    let area = s.area("project").unwrap();
    assert_eq!(area_text(&area.about), "Lantern draws star maps from a catalog file.");
    assert!(area.about.contains("\n\nSource: AGENTS.md#about (lb import"));
    // An older lorebook reads the area: it refuses fields it does not know.
    let file = p.read(".lorebook/areas/project.md");
    let head = file.split("```").nth(1).unwrap();
    let known = ["key", "title", "position", "parent", "paths"];
    let fields = head.lines().skip(1).filter_map(|l| l.split_once(" = "));
    assert!(fields.clone().count() > 2 && fields.into_iter().all(|(k, _)| known.contains(&k)));
    let hits = s
        .search(&Query {
            text: Provenance::of_record(adr).unwrap().source.replace("s-", ""),
            ..Query::default()
        })
        .unwrap();
    assert!(hits.is_empty(), "fingerprints are not searched");
}

#[test]
fn the_export_alone_brings_everything_back() {
    let p = lantern();
    p.import();
    std::fs::remove_dir_all(p.path(".cache")).unwrap();
    let again = p.preview();
    assert!(
        again
            .proposals
            .iter()
            .all(|x| x.status == Some(ImportStatus::Unchanged))
    );
    assert!(!p.path(".cache").exists(), "a preview makes no store");
    let s = p.store();
    let files: BTreeMap<String, String> = s
        .export(&p.cfg())
        .unwrap()
        .into_iter()
        .map(|f| (f.path, f.text))
        .collect();
    assert_eq!(files, read_files(&p.path(".lorebook")).unwrap());
    p.write("AGENTS.md", &GUIDE.replace("copies went", "two copies went"));
    let changed = p.preview();
    let out = p.apply(&[with(&changed, "two copies").clone()]);
    assert_eq!(out.actions[0].action, ImportVerb::Update);
}

#[test]
fn text_added_around_a_fragment_changes_nothing() {
    let p = lantern();
    p.import();
    let more = GUIDE
        .replace("# Lantern\n", "<!-- a note -->\n\n# Lantern\n")
        .replace(
            "- Keep",
            "- Name files in lower case because some disks mix them up.\n- Keep",
        )
        .replace("## Tests", "## Colors\n\nBlue is far.\n\n## Tests");
    p.write("AGENTS.md", &more.replace('\n', "\r\n"));
    let now = p.preview();
    let new: Vec<&str> = now
        .proposals
        .iter()
        .filter(|x| x.status != Some(ImportStatus::Unchanged))
        .map(|x| x.title.as_str())
        .collect();
    assert_eq!(new, ["Name files in lower case"]);
    assert!(now.gone.is_empty());
    // A new item before one with the same first words takes its name, not its record.
    let twin = "- Keep the catalog in one file because copies went out of step.";
    let near = "- Keep the catalog in one file on each server, because the network is slow.";
    p.write("AGENTS.md", &GUIDE.replace(twin, &format!("{near}\n{twin}")));
    let now = p.preview();
    assert_eq!(status(&now, "network is slow"), ImportStatus::New);
    assert_eq!(status(&now, "out of step"), ImportStatus::Unchanged);
}

#[test]
fn one_changed_fragment_updates_its_record_with_history() {
    let p = lantern();
    p.import();
    let before = p.preview();
    let key = with(&before, "out of step").target.clone().unwrap();
    let files = read_files(&p.path(".lorebook")).unwrap();
    p.write(
        "AGENTS.md",
        &GUIDE.replace("copies went out of step", "copies drifted apart"),
    );
    let now = p.preview();
    let changed: Vec<&ImportProposal> = now
        .proposals
        .iter()
        .filter(|x| x.status != Some(ImportStatus::Unchanged))
        .collect();
    let [one] = changed.as_slice() else {
        panic!("{changed:#?}")
    };
    assert_eq!(one.status, Some(ImportStatus::Changed));
    assert_eq!(one.target.as_ref(), Some(&key));
    assert!(one.previous.as_ref().unwrap().content.contains("out of step"));
    assert!(one.content.contains("drifted apart"));
    let out = p.apply(&[(*one).clone()]);
    assert_eq!(out.written, [format!("decisions/{}.md", key.key)]);
    let s = p.store();
    let r = s.record(&key.key).unwrap();
    assert_eq!((r.seq, r.base.as_deref()), (2, Some(key.version.as_str())));
    assert_eq!(s.versions(&key.key).unwrap().len(), 2);
    let after = read_files(&p.path(".lorebook")).unwrap();
    let touched: Vec<&String> = after.keys().filter(|k| files.get(*k) != after.get(*k)).collect();
    assert_eq!(touched, [&out.written[0]], "every other file is the same to the byte");
    assert!(p.check(&[(*one).clone()]).problems.iter().all(|p| p.is_stale()));
}

#[test]
fn a_reworded_start_still_finds_its_record() {
    let p = lantern();
    p.import();
    let text = GUIDE.replace(
        "- When a drawing test fails, look",
        "- If any drawing test fails, first look",
    );
    p.write("AGENTS.md", &text);
    let now = p.preview();
    let one = now
        .proposals
        .iter()
        .find(|x| x.status == Some(ImportStatus::Changed))
        .unwrap();
    assert_eq!(one.target.as_ref().unwrap().key, "lesson-1");
    p.apply(std::slice::from_ref(one));
    let l = Lesson::of(&p.store().record("lesson-1").unwrap());
    assert_eq!(l.cue.text, "If any drawing test fails");
    assert_eq!(l.cue.areas, ["project"]);
}

#[test]
fn an_edited_record_needs_an_answer() {
    let edit = |p: &Project| {
        p.by_hand(|s, cfg| {
            let r = s.record("d-0001").unwrap();
            let e = Edit {
                body: Some("One catalog file, checked in.".into()),
                author: "agent".into(),
                at: "2026-12-21".into(),
                ..Edit::default()
            };
            s.edit(cfg, "d-0001", &r.version, e).unwrap().touched
        })
    };
    for changed in [false, true] {
        let p = lantern();
        p.import();
        edit(&p);
        if changed {
            p.write("AGENTS.md", &GUIDE.replace("copies went", "many copies went"));
        }
        let now = p.preview();
        let one = with(&now, "went out of step").clone();
        assert_eq!(one.status, Some(ImportStatus::Disputed));
        assert_eq!(one.options, [Resolve::Update, Resolve::Keep]);
        assert_eq!(one.previous.as_ref().unwrap().content, "One catalog file, checked in.");
        assert_eq!(rules(&p.check(std::slice::from_ref(&one))), ["disputed"]);
        let mut wrong = one.clone();
        wrong.resolve = Some(Resolve::New);
        assert_eq!(rules(&p.check(&[wrong])), ["disputed"]);
        let mut keep = one;
        keep.resolve = Some(Resolve::Keep);
        let out = p.apply(&[keep]);
        assert_eq!(out.actions[0].action, ImportVerb::Keep);
        let r = p.store().record("d-0001").unwrap();
        assert_eq!(r.body, "One catalog file, checked in.");
        let now = p.preview();
        assert_eq!(status(&now, "One catalog file"), ImportStatus::Unchanged);
    }
    let p = lantern();
    p.import();
    edit(&p);
    let mut update = with(&p.preview(), "out of step").clone();
    update.resolve = Some(Resolve::Update);
    p.apply(&[update]);
    assert!(p.store().record("d-0001").unwrap().body.contains("out of step"));
}

#[test]
fn a_text_that_fits_two_records_is_left_open() {
    let rule = |n: &str| format!("- Send the nightly report by mail to {n} because nobody opens the dashboard.\n");
    let p = Project::new(&[("AGENTS.md", &(rule("Ann") + &rule("Bob")))]);
    let first = p.preview();
    assert_eq!(first.proposals.len(), 2);
    let list: Vec<ImportProposal> = first
        .proposals
        .iter()
        .zip(["Report to Ann", "Report to Bob"])
        .map(|(x, title)| ImportProposal {
            title: title.into(),
            ..x.clone()
        })
        .collect();
    p.apply(&list);
    p.write("AGENTS.md", &rule("Cid"));
    let now = p.preview();
    let one = with(&now, "Cid").clone();
    assert_eq!(one.status, Some(ImportStatus::Disputed));
    assert_eq!(one.candidates.len(), 2);
    assert!(one.target.is_none(), "lorebook does not choose");
    let mut answer = one;
    answer.resolve = Some(Resolve::Update);
    assert_eq!(rules(&p.check(std::slice::from_ref(&answer))), ["disputed"]);
    let c = &answer.candidates[1];
    answer.target = Some(Target {
        key: c.key.clone(),
        version: c.version.clone(),
    });
    let key = c.key.clone();
    p.apply(&[answer]);
    assert!(p.store().record(&key).unwrap().body.contains("Cid"));
    assert_eq!(status(&p.preview(), "Cid"), ImportStatus::Unchanged);
    assert_eq!(p.preview().gone.len(), 1);
}

#[test]
fn a_ref_that_names_only_the_file_needs_an_answer() {
    let p = lantern();
    p.by_hand(|s, cfg| {
        let n = decision(
            "One pass",
            "Every layer is rendered in one pass.",
            &["docs/adr/0001-one-pass.md#decision"],
        );
        s.add(cfg, n).unwrap().touched
    });
    let old = p.read(".lorebook/decisions/d-0001.md");
    let now = p.preview();
    let one = now.proposals.iter().find(|x| x.adr).unwrap().clone();
    assert_eq!(one.status, Some(ImportStatus::Disputed));
    assert_eq!(one.target.as_ref().unwrap().key, "d-0001");
    assert_eq!(status(&now, "out of step"), ImportStatus::New, "another file");
    let area = now.proposals.iter().find(|x| x.kind == "area").unwrap().clone();
    let answered = |r: Resolve| ImportProposal {
        resolve: Some(r),
        ..one.clone()
    };
    let mut stale = answered(Resolve::Update);
    stale.target.as_mut().unwrap().version = "v-0".into();
    assert_eq!(rules(&p.check(&[area.clone(), stale])), ["target_changed"]);
    let out = p.check(&[area.clone(), answered(Resolve::New)]);
    assert_eq!(out.actions[1].key, "d-0002");
    assert_eq!(p.read(".lorebook/decisions/d-0001.md"), old);
    p.apply(&[area, answered(Resolve::Update)]);
    let r = p.store().record("d-0001").unwrap();
    assert_eq!(r.refs.len(), 1, "the ref is there already: {:?}", r.refs);
    assert!(Provenance::of_record(&r).is_some());
    let done = p.preview();
    assert_eq!(status(&done, "one pass."), ImportStatus::Unchanged);
}

#[test]
fn memory_outlives_its_source() {
    let p = lantern();
    p.import();
    std::fs::remove_file(p.path("docs/adr/0001-one-pass.md")).unwrap();
    let item = "- Never cache a rendered map, to avoid old stars on it.\n";
    p.write("AGENTS.md", &GUIDE.replace(item, ""));
    let before = p.state();
    let now = p.preview();
    let gone: Vec<&str> = now.gone.iter().map(|g| g.key.as_str()).collect();
    assert_eq!(gone, ["d-0002", "d-0003"]);
    p.apply_quietly(&now.proposals);
    assert_eq!(p.state(), before);
    for k in gone {
        assert_eq!(p.store().record(k).unwrap().state, State::Active);
    }
}

impl Project {
    /// Applies a list whose sources lost a file, which `lb check` reports by itself.
    fn apply_quietly(&self, list: &[ImportProposal]) {
        assert_eq!(self.try_apply(list).unwrap().problems, []);
    }
}

#[test]
fn a_renamed_document_keeps_its_records() {
    let p = lantern();
    p.import();
    std::fs::rename(p.path("docs/adr/0001-one-pass.md"), p.path("docs/adr/one.md")).unwrap();
    let now = p.preview();
    let one = with(&now, "one pass.").clone();
    assert_eq!(one.status, Some(ImportStatus::Changed));
    assert!(now.gone.is_empty() && one.notes[0].contains("moved here from"));
    p.apply(&[one]);
    let r = p.store().record("d-0003").unwrap();
    assert_eq!((r.seq, r.refs), (2, vec!["docs/adr/one.md".to_string()]));
}

#[test]
fn a_retired_record_does_not_come_back_by_itself() {
    let p = lantern();
    p.import();
    p.by_hand(|s, _| {
        let v = s.record("d-0001").unwrap().version;
        s.retire("d-0001", &v).unwrap();
        vec!["d-0001".into()]
    });
    let now = p.preview();
    let one = with(&now, "out of step");
    assert_eq!(one.status, Some(ImportStatus::Unchanged));
    assert!(one.notes[0].contains("d-0001 is retired"));
    p.write("AGENTS.md", &GUIDE.replace("copies went", "many copies went"));
    let one = with(&p.preview(), "many copies").clone();
    assert_eq!(one.options, [Resolve::New, Resolve::Keep]);
    p.apply(&[ImportProposal {
        resolve: Some(Resolve::New),
        ..one
    }]);
    assert_eq!(p.store().record("d-0001").unwrap().state, State::Replaced);
    assert_eq!(status(&p.preview(), "many copies"), ImportStatus::Unchanged);
}

#[test]
fn an_adr_that_is_no_longer_accepted_is_shown_with_its_record() {
    let p = lantern();
    p.import();
    p.write(
        "docs/adr/0001-one-pass.md",
        &ADR.replace("Accepted", "Superseded by ADR 2"),
    );
    let now = p.preview();
    let u = now.unresolved.iter().find(|u| u.target.is_some()).unwrap();
    assert_eq!(
        (u.rule.as_str(), u.target.as_ref().unwrap().key.as_str()),
        ("not_accepted", "d-0003")
    );
    assert!(u.reason.contains("superseded") && u.reason.contains("d-0003"));
}

#[test]
fn an_agent_adds_proposals_from_any_document() {
    let p = lantern();
    p.write(
        "docs/ui.md",
        "# UI\n\n## Zoom\n\nThe wheel zooms. It stops at 8x.\n\n## Print\n\nBlack on white.\n",
    );
    let area = p.preview().proposals[0].clone();
    let doc = p
        .sources()
        .documents
        .into_iter()
        .find(|d| d.path == "docs/ui.md")
        .unwrap();
    let zoom = fragments(&doc).into_iter().find(|f| f.name == "zoom").unwrap();
    assert_eq!(zoom.lines, [3, 5]);
    // As an agent writes it: only what is needed, two records of one fragment.
    let text = serde_json::json!({ "proposals": [
        serde_json::to_value(&area).unwrap(),
        { "kind": "decision", "title": "Zoom stops at 8x", "area": "project",
          "content": "The zoom stops at 8x.", "source": { "path": "docs/ui.md", "fragment": "zoom+limit", "hash": zoom.hash } },
        { "kind": "logic", "title": "Zoom with the wheel", "area": "project",
          "content": "The wheel zooms.", "source": { "path": "docs/ui.md", "fragment": "zoom+wheel", "hash": doc.hash() } },
    ]});
    let list = parse_list(&text.to_string()).unwrap();
    let out = p.apply(&list.proposals);
    let keys: Vec<&str> = out.actions.iter().map(|a| a.key.as_str()).collect();
    assert_eq!(keys, ["area:project", "d-0001", "logic-zoom-with-the-wheel"]);
    assert_eq!(status(&p.preview(), "stops at 8x"), ImportStatus::Unchanged);
    let again = p.check(&list.proposals);
    assert!(again.problems.is_empty() && again.actions.iter().all(|a| a.action == ImportVerb::Unchanged));

    let now = p.read("docs/ui.md");
    p.write("docs/ui.md", &now.replace("Black on white", "White on black"));
    assert!(
        p.preview().unresolved.iter().all(|u| u.target.is_none()),
        "another section"
    );
    p.write("docs/ui.md", &now.replace("8x", "16x"));
    let changed = p.preview();
    let open: Vec<_> = changed.unresolved.iter().filter(|u| u.target.is_some()).collect();
    assert_eq!(open.len(), 2);
    assert!(
        open.iter()
            .all(|u| u.rule == "source_changed" && u.text.contains("16x"))
    );
    let mut next = list.proposals[1].clone();
    (next.title, next.content) = ("Zoom stops at 16x".into(), "The zoom stops at 16x.".into());
    next.source.hash = open[0].source.hash.clone();
    assert_eq!(
        rules(&p.check(std::slice::from_ref(&next))),
        ["target_changed"],
        "it has a record"
    );
    next.target = open[0].target.clone();
    let out = p.apply(&[next]);
    assert_eq!(
        (out.actions[0].key.as_str(), out.actions[0].action),
        ("d-0001", ImportVerb::Update)
    );
}

#[test]
fn a_list_is_refused_with_every_reason() {
    let p = lantern();
    let all = p.preview().proposals;
    let before = p.state();
    let refused = |list: &[ImportProposal], want: &[&str]| {
        assert_eq!(rules(&p.check(list)), want);
        let out = p.try_apply(list).unwrap();
        assert_eq!(rules(&out), want);
        assert!(out.actions.is_empty() && out.written.is_empty());
        assert_eq!(p.state(), before, "{want:?}");
    };
    let set = |f: &dyn Fn(&mut ImportProposal)| {
        let mut x = with(&p.preview(), "out of step").clone();
        x.area = None;
        f(&mut x);
        vec![x]
    };
    refused(&[], &["empty"]);
    refused(&all[1..2], &["missing_area"]);
    refused(&set(&|x| x.id = "p-0000".into()), &["identity"]);
    refused(&set(&|x| x.source.path = "../secret.md".into()), &["identity"]);
    refused(
        &set(&|x| {
            x.source.path = "../secret.md".into();
            x.id.clear();
        }),
        &["bad_source"],
    );
    refused(&set(&|x| x.source.hash = "s-0".into()), &["source_changed"]);
    refused(&set(&|x| x.content = " \n".into()), &["bad_text"]);
    refused(&set(&|x| x.kind = "spec".into()), &["bad_kind"]);
    refused(&set(&|x| x.kind = "wish".into()), &["bad_kind"]);
    refused(&set(&|x| x.content = "<<<<<<< a\nx\n>>>>>>> b".into()), &["rule"]);
    refused(&set(&|x| x.resolve = Some(Resolve::Update)), &["disputed"]);
    let twice = [set(&|_| ()), set(&|_| ())].concat();
    refused(&twice, &["duplicate"]);
    let mut same = set(&|_| ());
    let mut other = with(&p.preview(), "rendered map").clone();
    (other.area, other.title) = (None, same[0].title.to_uppercase());
    same.push(other);
    refused(&same, &["conflict"]);
    let both = [all[1..2].to_vec(), set(&|x| x.source.hash = "s-0".into())].concat();
    refused(&both, &["duplicate", "missing_area"]);
}

#[test]
fn a_source_or_a_record_that_moved_on_stops_the_list() {
    let p = lantern();
    let first = p.preview().proposals;
    p.write("AGENTS.md", &GUIDE.replace("copies went", "many copies went"));
    let out = p.check(&first);
    assert_eq!(rules(&out), ["source_changed"]);
    assert!(out.problems[0].is_stale());
    // Sources that were read before the file changed.
    let old = p.sources();
    let list = p.preview().proposals;
    p.write("AGENTS.md", GUIDE);
    let before = p.state();
    let out = apply_import(&p.place(), &old, &listed(&list), &by()).unwrap();
    assert!(rules(&out).contains(&"source_changed"));
    assert_eq!(p.state(), before);

    p.import();
    p.write("AGENTS.md", &GUIDE.replace("copies went", "many copies went"));
    let list = vec![with(&p.preview(), "many copies").clone()];
    p.by_hand(|s, cfg| {
        let v = s.record("d-0001").unwrap().version;
        let e = Edit {
            title: Some("One catalog".into()),
            at: "2026-12-21".into(),
            ..Edit::default()
        };
        s.edit(cfg, "d-0001", &v, e).unwrap().touched
    });
    let before = p.state();
    let out = p.try_apply(&list).unwrap();
    assert_eq!(rules(&out), ["disputed"]);
    assert_eq!(p.state(), before);
}

#[test]
fn a_failed_write_leaves_everything_as_it_was() {
    // The folder of a kind is a file; the place of a file is a folder.
    for (block, first) in [(".lorebook/lessons", true), (".lorebook/decisions/d-0002.md/x", false)] {
        for known in [false, true] {
            let p = lantern();
            if known {
                p.by_hand(|s, cfg| s.add(cfg, decision("Before", "It was here.", &[])).unwrap().touched);
            }
            let block = if known {
                block.replace("d-0002", "d-0003")
            } else {
                block.to_string()
            };
            p.write(&block, "in the way");
            let list = p.preview().proposals;
            let before = p.state();
            let e = p.try_apply(&list).unwrap_err().to_string();
            assert!(e.contains(if first { "lessons" } else { "decisions" }), "{e}");
            assert_eq!(p.read("lorebook.toml"), TOML);
            let after = p.state();
            let names = |s: &BTreeMap<PathBuf, Option<Vec<u8>>>| s.keys().cloned().collect::<Vec<_>>();
            assert_eq!(names(&after), names(&before), "{block}");
            let same = |k: &&PathBuf| !k.ends_with("store.db") && before[*k] != after[*k];
            assert_eq!(after.keys().find(same), None);
            assert_eq!(p.store().records(&Filter::default()).unwrap().len(), usize::from(known));
            if first {
                std::fs::remove_file(p.path(&block)).unwrap();
            } else {
                std::fs::remove_dir_all(p.path(&block).parent().unwrap()).unwrap();
            }
            assert_eq!(p.try_apply(&list).unwrap().problems, []);
        }
    }
}

#[test]
fn an_old_store_and_its_local_records_stay() {
    let p = lantern();
    let toml = format!("{TOML}\n[kinds.note]\nfolder = \"notes\"\nkey = \"note-{{slug}}\"\nexport = false\n");
    p.write("lorebook.toml", &toml);
    let note = New {
        kind: "note".into(),
        title: "Local note".into(),
        body: "Only here.".into(),
        refs: vec!["AGENTS.md".into()],
        at: "2026-12-01".into(),
        ..New::default()
    };
    p.by_hand(|s, cfg| s.add(cfg, note).unwrap().touched);
    // As an lb without the links to code left it.
    let db = p.path(".cache/store.db");
    let conn = rusqlite::Connection::open(&db).unwrap();
    conn.execute_batch(
        "DROP TABLE ref_links; DROP TABLE ref_members; DROP TABLE ref_paths; DROP TABLE ref_commits; \
         DROP TABLE ref_blobs; DROP INDEX records_area; DROP TABLE usage; DROP TABLE usage_runs; PRAGMA user_version = 6;",
    )
    .unwrap();
    drop(conn);
    let before = p.state();
    let now = p.preview();
    assert_eq!(p.state(), before, "a preview does not bring the store up to date");
    let one = with(&now, "out of step");
    assert_eq!(one.status, Some(ImportStatus::Disputed));
    assert_eq!(one.candidates[0].key, "note-local-note");
    let list: Vec<ImportProposal> = now
        .proposals
        .iter()
        .filter(|x| x.status == Some(ImportStatus::New))
        .cloned()
        .collect();
    p.apply(&list);
    assert_eq!(p.store().record("note-local-note").unwrap().body, "Only here.");
    assert!(!p.path(".lorebook/notes").exists());
}

#[test]
fn records_written_before_stay_the_same_to_the_byte() {
    let p = lantern();
    let old = [
        (
            ".lorebook/areas/sky.md",
            "```toml\nkey = \"sky\"\ntitle = \"Sky\"\nposition = 1\npaths = [\"src/sky/**\"]\n```\n\nStars.\nSource: a book\n",
        ),
        (
            ".lorebook/decisions/d-0001.md",
            "```toml\nkey = \"d-0001\"\nkind = \"decision\"\nnumber = 1\narea = \"sky\"\nstate = \"active\"\nversion = \"VERSION\"\nseq = 3\nbase = \"v-1\"\nauthor = \"agent\"\nhuman = true\nadr = false\ntitle = \"Z\"\nrefs = [\"b\", \"a\"]\nzeta = \"1\"\nalpha = [\"x\"]\nat = 2026-01-02T03:04:05Z\n```\n\nOld.\n",
        ),
    ];
    for (path, text) in old {
        let text = if text.contains("VERSION") {
            let r = read_record(path, text).unwrap();
            // lb writes unknown fields in the order of their names.
            write_record(&Record {
                version: r.content_version(),
                ..r
            })
        } else {
            text.to_string()
        };
        p.write(path, &text);
    }
    let before = read_files(&p.path(".lorebook")).unwrap();
    let list = p.preview().proposals;
    assert_eq!(p.try_apply(&list).unwrap().problems, []);
    let after = read_files(&p.path(".lorebook")).unwrap();
    assert!(before.iter().all(|(k, v)| after.get(k) == Some(v)));
    let paths: Vec<String> = p
        .store()
        .export(&p.cfg())
        .unwrap()
        .into_iter()
        .map(|f| f.path)
        .collect();
    let again: Vec<String> = p
        .store()
        .export(&p.cfg())
        .unwrap()
        .into_iter()
        .map(|f| f.path)
        .collect();
    assert_eq!(paths, again);
    assert_eq!(paths[0], "areas/sky.md", "the old area keeps its place");
}

#[test]
fn a_lesson_kind_of_the_project_is_used_as_it_is() {
    let own = format!("{TOML}\n[kinds.lesson]\nfolder = \"learned\"\nkey = \"learned-{{slug}}\"\n");
    let p = lantern();
    p.write("lorebook.toml", &own);
    let list = p.preview().proposals;
    let lesson = list.iter().find(|x| x.kind == LESSON).unwrap();
    let mut second = lesson.clone();
    second.id.clear();
    second.source.fragment += "+more";
    second.content = "Ask for the picture too.".into();
    let out = p.apply(&[list[0].clone(), lesson.clone(), second]);
    assert!(out.kinds_added.is_empty());
    assert_eq!(p.read("lorebook.toml"), own);
    assert!(out.actions[1].key.starts_with("learned-area-project") && out.actions[2].key.ends_with("-2"));

    let p = lantern();
    let taken = format!("{TOML}\n[kinds.course]\nfolder = \"lessons\"\nkey = \"course-{{slug}}\"\n");
    p.write("lorebook.toml", &taken);
    let before = p.state();
    let out = p.try_apply(&p.preview().proposals).unwrap();
    assert!(out.problems[0].message.contains("share the folder lessons"), "{out:?}");
    assert_eq!(p.state(), before);
}

#[test]
fn an_edit_of_a_lesson_keeps_its_source() {
    let p = lantern();
    p.import();
    p.by_hand(|s, cfg| {
        let r = s.record("lesson-1").unwrap();
        let l = NewLesson {
            cue: Cue::of(&r),
            lesson: "Look at the picture.".into(),
            evidence: "a red build".into(),
            at: "2026-12-21".into(),
            ..NewLesson::default()
        };
        s.rewrite_lesson(cfg, "lesson-1", &r.version, &l).unwrap();
        vec!["lesson-1".into()]
    });
    let r = p.store().record("lesson-1").unwrap();
    assert_eq!(Provenance::of_record(&r).unwrap().path, "AGENTS.md");
    let now = p.preview();
    let one = now.proposals.iter().find(|x| x.kind == LESSON).unwrap();
    assert_eq!(one.status, Some(ImportStatus::Disputed));
}

#[test]
fn areas_that_are_there_are_used_first() {
    let p = Project::new(&[
        (
            "AGENTS.md",
            "## Layout\n\n- `src/sky/`: the stars\n- `src/ink/`: the printer\n\n## Ink\n\n- Print in black because color ink dries out.\n- In `src/sky/map.rs` never sort twice, to avoid slow maps.\n",
        ),
        ("src/sky/map.rs", ""),
        ("src/sky/CLAUDE.md", "- Before you add a star, check the catalog.\n"),
        ("src/ink/lib.rs", ""),
    ]);
    p.by_hand(|s, _| {
        s.add_area(Area {
            key: "heaven".into(),
            title: "Heaven".into(),
            position: 1,
            parent: None,
            paths: vec!["src/sky/**".into()],
            about: "By hand.".into(),
        })
        .unwrap();
        vec!["area:heaven".into()]
    });
    let now = p.preview();
    let area = |w: &str| with(&now, w).area.clone().unwrap();
    assert_eq!(area("color ink"), "ink");
    assert_eq!(with(&now, "color ink").needs, [with(&now, "The printer").id.clone()]);
    assert_eq!(area("sort twice"), "heaven");
    assert_eq!(area("Check the catalog"), "heaven");
    let sky = with(&now, "The stars").clone();
    assert_eq!(
        (sky.status, sky.area.as_deref()),
        (Some(ImportStatus::Disputed), Some("heaven"))
    );
    p.apply(&[ImportProposal {
        resolve: Some(Resolve::Keep),
        ..sky
    }]);
    let a = p.store().area("heaven").unwrap();
    assert_eq!((area_text(&a.about), a.title.as_str()), ("By hand.", "Heaven"));
    let now = p.preview();
    assert_eq!(status(&now, "By hand."), ImportStatus::Unchanged);
}

#[test]
fn a_log_of_decisions_is_cut_into_its_records() {
    let log = "# Decisions\n\n## 1. Use tiles\n\nStatus: accepted\n\n### Decision\n\nThe map is cut into tiles.\n\n## 2. Use vectors\n\nStatus: rejected\n\n### Decision\n\nVectors.\n";
    let p = Project::new(&[("Docs/Decisions/log.md", log)]);
    let now = p.preview();
    let [one] = now.proposals.as_slice() else {
        panic!("{now:#?}")
    };
    assert_eq!(
        (one.title.as_str(), one.source.fragment.as_str()),
        ("Use tiles", "1-use-tiles")
    );
    assert_eq!(now.unresolved[0].rule, "not_accepted");
    p.write(
        "Docs/Decisions/log.md",
        &log.replace("cut into tiles", "cut into square tiles"),
    );
    p.import();
    assert_eq!(p.store().record("d-0001").unwrap().area, None);
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 64, failure_persistence: None, ..ProptestConfig::default() })]

    /// Any text is read without a panic, its fragments have names of their own, and text
    /// added before it moves only their lines.
    #[test]
    fn any_text_is_cut_the_same_way(
        lines in proptest::collection::vec(
            prop_oneof![
                "[-*#>|`~ ]{0,4}[a-c ,:.]{0,12}",
                Just("```".to_string()),
                Just("- Use a because b.".to_string()),
                Just("When a, use b.".to_string()),
                Just("## Status".to_string()),
                Just("<!-- x".to_string()),
                Just("---".to_string()),
            ],
            0..20,
        ),
        adr in any::<bool>(),
    ) {
        let text = lines.join("\n");
        let path = if adr { "adr/a.md" } else { "AGENTS.md" };
        let of = |t: &str| fragments(&Document::new(path, t));
        let all = of(&text);
        let mut names: Vec<&str> = all.iter().map(|f| f.name.as_str()).collect();
        names.sort();
        names.dedup();
        prop_assert_eq!(names.len(), all.len());
        let count = text.lines().count().max(1);
        prop_assert!(all.iter().all(|f| f.lines[0] >= 1 && f.lines[0] <= f.lines[1] && f.lines[1] <= count));
        let sources = Sources { documents: vec![Document::new(path, &text)], files: vec![path.into()] };
        let cfg = Config::default();
        let list = preview_import(&cfg, &Memory::default(), &sources);
        prop_assert_eq!(&list, &preview_import(&cfg, &Memory::default(), &sources));
        let out = check_import(TOML, &Memory::default(), &sources, &listed(&list.proposals), &by()).unwrap();
        prop_assert!(list.proposals.is_empty() || out.problems.is_empty(), "{:?}", out.problems);
    }
}

fn repo_file(path: &str) -> String {
    std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(path)).unwrap()
}

#[test]
fn the_documents_of_lorebook_say_how_to_import() {
    let readme = repo_file("README.md");
    let skill = repo_file("crates/lorebook/src/agent/skill.md");
    for text in [&readme, &skill] {
        for words in [
            "lb import --json",
            "lb import --apply",
            "--yes",
            "lb import --prompt",
            "disputed",
            "\"resolve\"",
            "never changes",
        ] {
            assert!(text.contains(words), "{words}");
        }
    }
    let log = repo_file("CHANGELOG.md");
    let mut parts = log.split("\n## ").skip(1);
    let newest = parts.next().unwrap();
    let import = log.split("\n## ").find(|p| p.contains("`lb import --apply")).unwrap();
    assert!(import.contains("lb import --prompt"));
    // While the changes wait for a release, the version is the last released one.
    let version = env!("CARGO_PKG_VERSION");
    let released = if newest.starts_with("Unreleased") {
        assert_eq!(import, newest);
        parts.next().unwrap()
    } else {
        newest
    };
    assert!(released.starts_with(version), "{version}");
}

#[test]
fn examples_and_fixtures_name_nobody() {
    let files = [
        "README.md",
        "crates/lorebook/src/agent/skill.md",
        "crates/lorebook-core/tests/document_import.rs",
        "crates/lorebook/tests/document_import.rs",
        "crates/lorebook-core/src/document_import.rs",
        "crates/lorebook/src/import_cmd.rs",
    ];
    // In two parts, so that this list does not find itself.
    let private = [
        ("/ho", "me/"),
        ("/Use", "rs/"),
        ("@gma", "il"),
        ("C:", "\\\\"),
        (".loc", "al/"),
        ("slots", "/"),
    ];
    for f in files {
        let text = repo_file(f);
        for (a, b) in private {
            assert!(
                !text.contains(&format!("{a}{b}")) || (f == "README.md" && a == ".loc"),
                "{f}: {a}{b}"
            );
        }
        // The guides may show a search in another language; what they say of the import is here.
        let ours = match text.split_once("## Import documents\n") {
            Some((_, rest)) if f.ends_with(".md") => rest.split("\n## ").next().unwrap(),
            _ => &text,
        };
        assert!(
            ours.chars().all(|c| !('\u{400}'..='\u{4ff}').contains(&c)),
            "{f} is in English"
        );
    }
}
