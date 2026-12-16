//! The store end to end: writes, versions, replacing, the export and loading it back.

use std::path::{Path, PathBuf};

use lorebook_core::*;

fn cfg() -> Config {
    Config::parse("").unwrap()
}

fn area(key: &str) -> Area {
    Area {
        key: key.into(),
        title: key.to_uppercase(),
        position: 1,
        parent: None,
        paths: vec![],
        about: format!("All about {key}."),
    }
}

fn decision(title: &str, body: &str) -> New {
    New {
        kind: "decision".into(),
        area: Some("core".into()),
        title: title.into(),
        body: body.into(),
        author: "agent".into(),
        at: "2026-12-15".into(),
        ..New::default()
    }
}

fn store() -> Store {
    let mut s = Store::in_memory(&cfg()).unwrap();
    s.add_area(area("core")).unwrap();
    s
}

#[test]
fn decisions_get_numbers_and_chunks() {
    let mut s = store();
    let a = s
        .add(&cfg(), decision("First", "Short one.\n\n## Why\n\nBecause."))
        .unwrap();
    let b = s.add(&cfg(), decision("Second", "Short two.")).unwrap();
    assert_eq!((a.record.key.as_str(), b.record.key.as_str()), ("d-0001", "d-0002"));
    let chunks = s.chunks("d-0001").unwrap();
    assert_eq!(chunks.len(), 2);
    assert_eq!(chunks[0].text, "Short one.");
    assert_eq!(chunks[1].heading.as_deref(), Some("Why"));
}

#[test]
fn an_edit_needs_the_current_version() {
    let mut s = store();
    let a = s.add(&cfg(), decision("First", "One.")).unwrap().record;
    let edit = || Edit {
        body: Some("Two.".into()),
        author: "person".into(),
        human: true,
        at: "2026-12-16".into(),
        ..Edit::default()
    };
    let b = s.edit(&cfg(), "d-0001", &a.version, edit()).unwrap().record;
    assert_eq!((b.seq, b.base.as_deref(), b.human), (2, Some(a.version.as_str()), true));
    assert!(matches!(
        s.edit(&cfg(), "d-0001", &a.version, edit()),
        Err(Error::Stale { .. })
    ));
    let same = s.edit(&cfg(), "d-0001", &b.version, edit()).unwrap();
    assert!(same.touched.is_empty(), "nothing changed, no new version");
}

#[test]
fn replacing_marks_the_old_record() {
    let mut s = store();
    s.add(&cfg(), decision("Old", "Old way.")).unwrap();
    let mut n = decision("New", "New way.");
    n.replaces = vec!["d-0001".into()];
    let c = s.add(&cfg(), n.clone()).unwrap();
    assert_eq!(c.touched, vec!["d-0002", "d-0001"]);
    let old = s.record("d-0001").unwrap();
    assert_eq!(
        (old.state, old.replaced_by.as_deref()),
        (State::Replaced, Some("d-0002"))
    );
    assert_eq!(
        s.records(&Filter::default()).unwrap().len(),
        1,
        "replaced records are hidden"
    );
    assert!(s.add(&cfg(), n).is_err(), "a replaced record cannot be replaced again");
    assert_eq!(s.backlinks("d-0001").unwrap()[0].from, "d-0002");
}

#[test]
fn broken_links_and_cycles_are_refused() {
    let mut s = store();
    let mut n = decision("Bad", "x");
    n.why = vec!["d-0042".into()];
    assert!(s.add(&cfg(), n).is_err());
    let a = s.add(&cfg(), decision("A", "a")).unwrap().record;
    let mut b = decision("B", "b");
    b.why = vec!["d-0001".into()];
    s.add(&cfg(), b).unwrap();
    let cyc = Edit {
        why: Some(vec!["d-0002".into()]),
        author: "agent".into(),
        at: "2026-12-15".into(),
        ..Edit::default()
    };
    let err = s.edit(&cfg(), "d-0001", &a.version, cyc).unwrap_err().to_string();
    assert!(err.contains("cycle"), "{err}");
}

#[test]
fn the_export_loads_back_byte_for_byte() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join(".lorebook");
    let mut s = store();
    s.add(&cfg(), decision("First", "One.\n\n- a\n- b")).unwrap();
    let mut spec = decision("core spec", "# Core\n\n- rule (decision 1)");
    spec.kind = "spec".into();
    s.add(&cfg(), spec).unwrap();
    let files = s.export(&cfg()).unwrap();
    s.write_export(&root, &files).unwrap();
    assert!(root.join("spec/core.md").exists());
    assert!(check(&cfg(), &root, dir.path()).unwrap().is_empty());

    let mut fresh = Store::in_memory(&cfg()).unwrap();
    assert!(fresh.sync(&cfg(), &root).unwrap(), "a new store loads the export");
    assert!(!fresh.sync(&cfg(), &root).unwrap(), "nothing changed since");
    assert_eq!(fresh.export(&cfg()).unwrap(), files);

    std::fs::write(root.join("decisions/d-0001.md"), files[1].text.replace("One.", "Uno.")).unwrap();
    let findings = check(&cfg(), &root, dir.path()).unwrap();
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].rule, "edited_outside");
    assert!(fresh.sync(&cfg(), &root).unwrap(), "git or a person changed a file");
    assert_eq!(adopt(&root, &[]).unwrap(), vec!["decisions/d-0001.md"]);
    assert!(check(&cfg(), &root, dir.path()).unwrap().is_empty());
}

#[test]
fn a_bad_export_leaves_the_store_as_it_was() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_path_buf();
    let mut s = store();
    s.add(&cfg(), decision("First", "One.")).unwrap();
    let files = s.export(&cfg()).unwrap();
    s.write_export(&root, &files).unwrap();
    std::fs::write(root.join("decisions/d-0002.md"), "no head").unwrap();
    let err = s.sync(&cfg(), &root).unwrap_err().to_string();
    assert!(err.contains("d-0002.md"), "{err}");
    assert_eq!(s.record("d-0001").unwrap().title, "First");
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let target = to.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            copy_dir(&e.path(), &target);
        } else {
            std::fs::copy(e.path(), target).unwrap();
        }
    }
}

/// lorebook's own memory: it loads, and once adopted it passes check and exports unchanged.
#[test]
fn this_repository_memory_round_trips() {
    let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let cfg = Config::parse(&std::fs::read_to_string(repo.join("lorebook.toml")).unwrap()).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join(".lorebook");
    copy_dir(&repo.join(&cfg.root), &root);
    adopt(&root, &[]).unwrap();
    let findings: Vec<_> = check(&cfg, &root, &repo)
        .unwrap()
        .into_iter()
        .filter(|f| f.rule != "missing_ref")
        .collect();
    assert!(findings.is_empty(), "{findings:#?}");
    let mut s = Store::in_memory(&cfg).unwrap();
    s.sync(&cfg, &root).unwrap();
    let files = read_files(&root).unwrap();
    for f in s.export(&cfg).unwrap() {
        assert_eq!(files.get(&f.path), Some(&f.text), "{}", f.path);
    }
    assert_eq!(s.export(&cfg).unwrap().len(), files.len());
}
