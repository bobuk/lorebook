//! Links between memory and code: the library alone, each test with its own repositories
//! and invented files.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use lorebook_core::*;

fn cfg() -> Config {
    Config::parse("[kinds.scratch]\nfolder = \"scratch\"\nkey = \"x-{slug}\"\nexport = false\n").unwrap()
}

/// A repository with a memory in it.
struct Repo {
    dir: tempfile::TempDir,
    store: Store,
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"])
        .args(["-c", "commit.gpgsign=false", "-c", "protocol.file.allow=always"])
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap().trim().to_string()
}

/// A text of its own for a file: 40 lines nobody else has.
fn text(seed: &str) -> String {
    (0..40).map(|i| format!("{seed} line {i} {}\n", i * 7)).collect()
}

fn new(area: &str, title: &str, body: &str, refs: &[&str]) -> New {
    New {
        kind: "decision".into(),
        area: (!area.is_empty()).then(|| area.into()),
        title: title.into(),
        body: body.into(),
        refs: refs.iter().map(|r| r.to_string()).collect(),
        author: "agent".into(),
        at: "2026-12-24".into(),
        ..New::default()
    }
}

fn area(key: &str, paths: &[&str]) -> Area {
    Area {
        key: key.into(),
        title: key.to_uppercase(),
        position: 1,
        parent: None,
        paths: paths.iter().map(|p| p.to_string()).collect(),
        about: String::new(),
    }
}

fn refs(list: &[&str]) -> Edit {
    Edit {
        refs: Some(list.iter().map(|r| r.to_string()).collect()),
        author: "agent".into(),
        at: "2026-12-24".into(),
        ..Edit::default()
    }
}

impl Repo {
    fn new() -> Repo {
        let dir = tempfile::tempdir().unwrap();
        git(dir.path(), &["init", "-q", "-b", "main"]);
        let store = Store::in_memory(&cfg()).unwrap();
        Repo { dir, store }
    }
    fn path(&self) -> &Path {
        self.dir.path()
    }
    fn root(&self) -> PathBuf {
        self.path().join(".lorebook")
    }
    fn git(&self, args: &[&str]) -> String {
        git(self.path(), args)
    }
    fn write(&self, path: &str, text: &str) {
        let p = self.path().join(path);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }
    fn files(&self, paths: &[&str]) {
        for p in paths {
            self.write(p, &text(p));
        }
    }
    fn mv(&self, from: &str, to: &str) {
        std::fs::create_dir_all(self.path().join(to).parent().unwrap()).unwrap();
        self.git(&["mv", from, to]);
    }
    /// Writes the export and commits everything.
    fn commit(&mut self, msg: &str) -> String {
        let files = self.store.export(&cfg()).unwrap();
        self.store.write_export(&self.root(), &files).unwrap();
        self.git(&["add", "-A"]);
        self.git(&["commit", "-q", "--allow-empty", "-m", msg]);
        self.git(&["rev-parse", "HEAD"])
    }
    fn add(&mut self, n: New) -> Record {
        self.store.add(&cfg(), n).unwrap().record
    }
    fn co(&self) -> Checkout {
        Checkout::open(self.path(), &cfg())
    }
    fn of(&self, target: &str) -> Vec<Link> {
        self.store.refs_files(&self.co(), target).unwrap().links
    }
    fn on(&self, path: &str) -> Vec<Link> {
        self.store.refs_for(&self.co(), path, false).unwrap().links
    }
    /// The only link of a target.
    fn one(&self, target: &str) -> Link {
        let l = self.of(target);
        assert_eq!(l.len(), 1, "{target}: {l:#?}");
        l.into_iter().next().unwrap()
    }
}

fn targets(l: &[Link]) -> Vec<&str> {
    l.iter().map(|l| l.target.as_str()).collect()
}

fn paths(l: &[Link]) -> Vec<&str> {
    l.iter().filter_map(|l| l.path.as_deref()).collect()
}

/// Asks from both sides about every file and target: the answers must be the same pairs,
/// each once.
fn both_ways(r: &Repo, files: &[&str]) {
    let mut forward = BTreeSet::new();
    let mut backward = BTreeSet::new();
    for f in files {
        for l in r.store.refs_for(&r.co(), f, true).unwrap().links {
            assert_eq!(l.path.as_deref(), Some(*f));
            let new = forward.insert((l.target.clone(), f.to_string(), l.expression.clone(), l.via));
            assert!(new, "{} comes twice for {f}", l.target);
        }
    }
    let areas = r.store.areas().unwrap().into_iter().map(|a| format!("area:{}", a.key));
    let all = Filter {
        all: true,
        ..Filter::default()
    };
    let records = r.store.records(&all).unwrap().into_iter().map(|r| r.key);
    for t in areas.chain(records) {
        for l in r.of(&t) {
            if let Some(p) = l.path.filter(|p| files.contains(&p.as_str())) {
                assert!(
                    backward.insert((t.clone(), p, l.expression, l.via)),
                    "{t} has a file twice"
                );
            }
        }
    }
    assert_eq!(forward, backward);
}

#[test]
fn matching_and_queries() {
    let mut r = Repo::new();
    let files = [
        "src/store/mod.rs",
        "src/store/deep/page.rs",
        "src/storage.rs",
        "src/main.rs",
        "docs/my notes.md",
        "docs/a#b.md",
        "app/[id]/page.tsx",
        "top.txt",
    ];
    r.files(&files);
    // (expression, the files it has)
    let cases: [(&str, &[&str]); 11] = [
        ("src/store", &["src/store/deep/page.rs", "src/store/mod.rs"]),
        ("./src/store/", &["src/store/deep/page.rs", "src/store/mod.rs"]),
        (
            "src/st*.rs",
            &["src/storage.rs", "src/store/deep/page.rs", "src/store/mod.rs"],
        ),
        ("src/{main,storage}.rs", &["src/main.rs", "src/storage.rs"]),
        ("src/main.rs:12-20", &["src/main.rs"]),
        ("docs/my notes.md#why", &["docs/my notes.md"]),
        ("docs/my notes.md:3:4", &["docs/my notes.md"]),
        ("docs/a[#]b.md", &["docs/a#b.md"]),
        ("app/[id]/page.tsx", &["app/[id]/page.tsx"]),
        ("**/*.md:7", &["docs/a#b.md", "docs/my notes.md"]),
        ("top.txt", &["top.txt"]),
    ];
    for (e, want) in cases {
        let d = r.add(new("", e, "x", &[e]));
        let got = r.of(&d.key);
        assert_eq!(paths(&got), want, "{e}");
        assert!(got.iter().all(|l| l.expression == e && l.state == LinkState::Linked));
        assert_eq!(r.store.record(&d.key).unwrap().refs, [e], "the ref stays as written");
        assert!(want.iter().all(|f| targets(&r.on(f)).contains(&d.key.as_str())));
    }
    for bad in ["src/[a", "src/{a,b", "/etc/hosts", "../other/x", "", "#only"] {
        assert!(
            matches!(r.store.add(&cfg(), new("", "Bad", "x", &[bad])), Err(Error::Rule(_))),
            "{bad}"
        );
        assert!(
            matches!(r.store.add_area(area("bad", &[bad])), Err(Error::Rule(_))),
            "{bad}"
        );
    }

    // Areas, lists that are replaced and cleared, and links on the target and its area.
    r.store
        .add_area(area("store", &["src/store/**", "src/storage.rs"]))
        .unwrap();
    let old = r.add(new("store", "Old way", "x", &["src/store/mod.rs"]));
    let mut n = new("store", "New way", "x", &["src/store/mod.rs", "src/store", "gone/x.rs"]);
    n.replaces = vec![old.key.clone()];
    let d = r.add(n);
    let of = r.of(&d.key);
    let row = |p: &str| of.iter().find(|l| l.path.as_deref() == Some(p)).unwrap();
    assert_eq!(
        (row("src/store/mod.rs").via, row("src/store/mod.rs").expression.as_str()),
        (Via::Direct, "src/store/mod.rs")
    );
    assert_eq!(
        (row("src/storage.rs").via, row("src/storage.rs").from.as_deref()),
        (Via::Inherited, Some("area:store"))
    );
    let nowhere = of.iter().find(|l| l.path.is_none()).unwrap();
    assert_eq!(
        (nowhere.state, nowhere.expression.as_str()),
        (LinkState::Unmatched, "gone/x.rs")
    );
    assert!(nowhere.reason.is_some());
    let on = r.on("src/store/mod.rs");
    assert!(targets(&on).contains(&"area:store") && !targets(&on).contains(&old.key.as_str()));
    let all = r.store.refs_for(&r.co(), "src/store/mod.rs:8", true).unwrap();
    assert_eq!(all.of, "src/store/mod.rs", "a line does not take part");
    assert!(
        targets(&all.links).contains(&old.key.as_str()),
        "--all has replaced ones"
    );
    both_ways(&r, &files);

    // A folder answers for what is in it; a path to come for what would match it.
    assert!(targets(&r.on("src/store")).contains(&d.key.as_str()));
    let to_come = r.on("src/store/new.rs");
    assert!(
        to_come
            .iter()
            .any(|l| l.target == d.key && l.state == LinkState::Absent)
    );
    assert!(r.on("nothing/here.rs").iter().all(|l| l.target != d.key));
    assert!(matches!(r.store.refs_files(&r.co(), "d-9999"), Err(Error::NotFound(_))));
    assert!(matches!(
        r.store.refs_files(&r.co(), "area:none"),
        Err(Error::NotFound(_))
    ));

    let e = r
        .store
        .edit(&cfg(), &d.key, &d.version, refs(&["src/main.rs"]))
        .unwrap()
        .record;
    assert!(
        r.of(&d.key)
            .iter()
            .filter(|l| l.via == Via::Direct)
            .all(|l| l.path.as_deref() == Some("src/main.rs"))
    );
    r.store.edit(&cfg(), &d.key, &e.version, refs(&[])).unwrap();
    assert!(r.of(&d.key).iter().all(|l| l.via == Via::Inherited));
    r.store.put_area(area("store", &[])).unwrap();
    assert!(r.of(&d.key).is_empty() && r.of("area:store").is_empty());
}

#[test]
fn suggestions_and_atomic_apply() {
    let mut r = Repo::new();
    r.files(&[
        "lib/a.rs",
        "lib/util.rs",
        "other/util.rs",
        "lib/named.rs",
        "doc/guide.md",
        "lib/late.rs",
    ]);
    r.commit("code");
    r.store.add_area(area("lib", &[])).unwrap();
    let body = "Read `lib/named.rs`, util.rs, lib/moved.rs, doc/guide.md:4 and `lib/late.rs`. See also missing/x.rs.";
    let d = r.add(new("lib", "Pages are cached", body, &["doc/guide.md"]));
    let mut spec = new("lib", "lib spec", "# Lib\n\n- The code is in lib/ (decision 1)", &[]);
    spec.kind = "spec".into();
    r.add(spec);
    r.files(&["lib/moved.rs", "lib/split.rs"]);
    r.write("lib/a.rs", "changed\n");
    let origin = r.commit("the decision");
    // Later: one named file moves, one splits in two, one name goes to another file.
    r.mv("lib/moved.rs", "lib/inner/moved.rs");
    r.write("lib/split1.rs", &text("lib/split.rs"));
    r.write("lib/split2.rs", &text("lib/split.rs"));
    r.git(&["rm", "-q", "--cached", "lib/split.rs"]);
    std::fs::remove_file(r.path().join("lib/split.rs")).unwrap();
    r.mv("lib/late.rs", "lib/early.rs");
    r.commit("moves");
    r.write("lib/late.rs", &text("somebody else"));
    r.commit("reuse");

    let before: Vec<File> = r.store.export(&cfg()).unwrap();
    let got = r
        .store
        .suggest_refs(&r.co(), &[d.key.clone(), "area:lib".into()])
        .unwrap();
    assert_eq!(
        got,
        r.store
            .suggest_refs(&r.co(), &[d.key.clone(), "area:lib".into()])
            .unwrap(),
        "ids are stable"
    );
    assert_eq!(r.store.export(&cfg()).unwrap(), before, "a suggestion writes nothing");
    let find = |t: &str, p: &str| got.suggestions.iter().find(|s| s.target == t && s.path == p);
    let sure: Vec<&str> = got
        .suggestions
        .iter()
        .filter(|s| s.target == d.key && s.confidence == Confidence::Confident)
        .map(|s| s.path.as_str())
        .collect();
    assert_eq!(sure, ["lib/named.rs"]);
    for (p, source) in [
        ("lib/util.rs", Source::Text),
        ("other/util.rs", Source::Text),
        ("lib/inner/moved.rs", Source::Text),
        ("lib/late.rs", Source::Text),
        ("lib/early.rs", Source::Text),
        ("lib/a.rs", Source::History),
        ("lib/split1.rs", Source::History),
        ("lib/split2.rs", Source::History),
    ] {
        let s = find(&d.key, p).unwrap_or_else(|| panic!("{p} is suggested: {got:#?}"));
        assert_eq!(s.confidence, Confidence::Doubtful, "{p}");
        assert!(s.evidence.iter().any(|e| e.source == source), "{p}: {:?}", s.evidence);
    }
    let of_commit = &find(&d.key, "lib/a.rs").unwrap().evidence[0];
    assert_eq!(of_commit.commit.as_deref(), Some(origin.as_str()));
    assert!(find(&d.key, "doc/guide.md").is_none(), "a link it has is not suggested");
    assert!(got.suggestions.iter().all(|s| !s.path.starts_with(".lorebook")));
    let area_s = find("area:lib", "lib").expect("from its spec");
    assert_eq!(
        (area_s.confidence, area_s.evidence[0].record.as_deref()),
        (Confidence::Confident, Some("spec-lib"))
    );

    // No commit to look at: said, and the text is still read.
    let fresh = r.add(new("", "Not committed", "About lib/a.rs.", &[]));
    let s = r.store.suggest_refs(&r.co(), std::slice::from_ref(&fresh.key)).unwrap();
    assert_eq!(s.suggestions[0].path, "lib/a.rs");
    assert!(s.limitations[0].reason.contains("not committed"));

    let by = By {
        author: "agent".into(),
        human: false,
        at: "2026-12-25".into(),
    };
    let list = vec![find(&d.key, "lib/named.rs").unwrap().clone(), area_s.clone()];
    let state = |s: &Store| (s.export(&cfg()).unwrap(), s.versions(&d.key).unwrap().len());
    let was = state(&r.store);
    let co = r.co();
    let dry = r.store.apply_refs(&co, &list, &by, true).unwrap();
    assert_eq!(dry.touched, ["area:lib", d.key.as_str()]);
    assert_eq!(state(&r.store), was, "a preview writes nothing");

    // Every kind of a wrong list leaves everything as it was, a good item before it too.
    let mut by_hand = list.clone();
    by_hand[0].path = "lib/other.rs".into();
    by_hand[0].expression = "lib/other.rs".into();
    let mut evidence = list.clone();
    evidence[0].evidence[0].note = Some("more".into());
    let mut base = list.clone();
    base[1].base = "a-old".into();
    let mut gone = list.clone();
    gone.push(got.suggestions[0].clone());
    for (bad, stale) in [
        (by_hand, false),
        (evidence, true),
        (base, true),
        (gone, false),
        (Vec::new(), false),
    ] {
        let e = r.store.apply_refs(&co, &bad, &by, false).unwrap_err();
        assert_eq!(matches!(e, Error::Stale { .. }), stale, "{e}");
        assert_eq!(state(&r.store), was);
    }
    // The history changed: the commit of the evidence is another one now.
    let from_history = vec![list[1].clone(), find(&d.key, "lib/a.rs").unwrap().clone()];
    let main = r.git(&["rev-parse", "HEAD"]);
    r.git(&["reset", "-q", "--soft", "HEAD~3"]);
    r.git(&["commit", "-q", "-m", "all in one"]);
    let co = r.co();
    let e = r.store.apply_refs(&co, &from_history, &by, false).unwrap_err();
    assert!(e.to_string().contains("evidence"), "{e}");
    r.git(&["reset", "-q", "--soft", &main]);

    // A writer in another process changes one target between the list and its use.
    let shared = r.path().join("shared.db");
    let mut a = Store::open(&shared, &cfg()).unwrap();
    let load = Filter {
        all: true,
        ..Filter::default()
    };
    a.load(&cfg(), &r.store.areas().unwrap(), &r.store.records(&load).unwrap())
        .unwrap();
    let mut b = Store::open(&shared, &cfg()).unwrap();
    let title = Edit {
        title: Some("Pages are cached twice".into()),
        author: "other".into(),
        at: "2026-12-25".into(),
        ..Edit::default()
    };
    b.edit(&cfg(), &d.key, &d.version, title).unwrap();
    assert!(matches!(
        a.apply_refs(&r.co(), &list, &by, false),
        Err(Error::Stale { .. })
    ));
    assert!(a.area("lib").unwrap().paths.is_empty(), "no part of the list went in");

    let done = r.store.apply_refs(&r.co(), &list, &by, false).unwrap();
    assert_eq!(done.changes.len(), 2);
    assert_eq!(r.store.record(&d.key).unwrap().refs, ["doc/guide.md", "lib/named.rs"]);
    assert_eq!(r.store.record(&d.key).unwrap().seq, 2);
    assert_eq!(r.store.area("lib").unwrap().paths, ["lib"]);
    assert_eq!(r.store.area("lib").unwrap().revision(), done.changes[0].version);
    let again = r.store.apply_refs(&r.co(), &list, &by, false).unwrap();
    assert_eq!(again, Applied::default(), "a second time changes nothing");
    assert_eq!(r.store.record(&d.key).unwrap().seq, 2);
    assert!(targets(&r.on("lib/named.rs")).contains(&d.key.as_str()));
}

#[test]
fn rename_identity_and_invalidation() {
    let mut r = Repo::new();
    r.files(&[
        "src/a.rs",
        "src/b.rs",
        "src/c.rs",
        "src/d.rs",
        "pkg/one.rs",
        "pkg/two.rs",
        "pkg/three.rs",
    ]);
    r.write("src/twin1.rs", &text("twin"));
    r.write("src/twin2.rs", &text("twin"));
    for (t, e) in [
        ("a", "src/a.rs:4"),
        ("b", "src/b.rs"),
        ("c", "src/c.rs"),
        ("d", "src/d.rs"),
        ("folder", "pkg"),
        ("mask", "pkg/*.rs"),
        ("twin", "src/twin1.rs"),
        ("none", "src/never.rs"),
    ] {
        r.add(new("", t, "x", &[e]));
    }
    let start = r.commit("start");
    let (a, b, c, d, folder, mask, twin, none) = (
        "d-0001", "d-0002", "d-0003", "d-0004", "d-0005", "d-0006", "d-0007", "d-0008",
    );
    assert!(["d-0001", "d-0007"].iter().all(|t| r.one(t).state == LinkState::Linked));

    // Two renames in a row, the second with an edit.
    r.mv("src/a.rs", "src/a2.rs");
    // A copy: the link stays with the file.
    r.write("src/b-copy.rs", &text("src/b.rs"));
    // Out of the folder, inside it, and deleted.
    r.mv("pkg/one.rs", "lib/one.rs");
    r.mv("pkg/two.rs", "pkg/two2.rs");
    let first = r.commit("first");
    r.mv("src/a2.rs", "core/a3.rs");
    r.write("core/a3.rs", &text("src/a.rs").replace("line 3 ", "line three "));
    r.git(&["rm", "-q", "src/c.rs", "pkg/three.rs"]);
    // One file becomes two alike; two files alike move at once.
    r.write("src/d1.rs", &text("src/d.rs"));
    r.write("src/d2.rs", &text("src/d.rs"));
    r.git(&["rm", "-q", "src/d.rs"]);
    r.mv("src/twin1.rs", "src/t1.rs");
    r.mv("src/twin2.rs", "src/t2.rs");
    let second = r.commit("second");
    r.files(&["pkg/new.rs"]);
    r.write("src/a.rs", &text("another a"));
    r.commit("a new file under the old name");

    let l = r.one(a);
    assert_eq!(
        (l.state, l.path.as_deref(), l.was.as_deref()),
        (LinkState::Renamed, Some("core/a3.rs"), Some("src/a.rs"))
    );
    assert_eq!(l.expression, "src/a.rs:4", "the ref stays as written");
    let steps: Vec<_> = l
        .evidence
        .iter()
        .map(|s| (s.to.as_str(), s.commit.id.as_str()))
        .collect();
    assert_eq!(steps, [("src/a2.rs", first.as_str()), ("core/a3.rs", second.as_str())]);
    assert!(l.evidence[1].score < 100);
    assert!(r.on("src/a.rs").is_empty(), "the new file is not the old one");
    assert_eq!(targets(&r.on("core/a3.rs")), [a]);
    assert_eq!(r.one(b).path.as_deref(), Some("src/b.rs"));
    assert!(r.on("src/b-copy.rs").is_empty());
    let l = r.one(c);
    assert_eq!((l.state, l.commit.unwrap().id), (LinkState::Lost, second.clone()));
    assert_eq!(
        targets(&r.on("src/c.rs")),
        [c],
        "asked by its old name it is still a lost link"
    );
    let l = r.one(d);
    assert_eq!((l.state, l.path), (LinkState::Unresolved, None));
    assert_eq!(l.candidates, ["src/d1.rs", "src/d2.rs"]);
    assert_eq!(
        r.one(twin).state,
        LinkState::Unresolved,
        "two files of one content cannot be told apart"
    );
    assert_eq!(r.one(none).state, LinkState::Unmatched);
    for t in [folder, mask] {
        let l = r.of(t);
        assert_eq!(paths(&l), ["lib/one.rs", "pkg/new.rs", "pkg/two2.rs"], "{t}");
        assert_eq!(
            l.iter()
                .find(|l| l.path.as_deref() == Some("lib/one.rs"))
                .unwrap()
                .state,
            LinkState::Renamed
        );
        let lost: Vec<_> = l.iter().filter(|l| l.state == LinkState::Lost).collect();
        assert_eq!((lost.len(), lost[0].was.as_deref()), (1, Some("pkg/three.rs")), "{t}");
    }
    both_ways(
        &r,
        &[
            "src/a.rs",
            "core/a3.rs",
            "src/b.rs",
            "lib/one.rs",
            "pkg/new.rs",
            "pkg/two2.rs",
            "src/d1.rs",
        ],
    );

    // The index follows the checkout: another branch, a new file, a move not committed.
    let main = r.git(&["rev-parse", "HEAD"]);
    r.git(&["checkout", "-q", "-b", "old", &start]);
    r.store.sync(&cfg(), &r.root()).unwrap();
    assert_eq!(r.one(a).path.as_deref(), Some("src/a.rs"));
    assert_eq!(r.one(d).state, LinkState::Linked);
    r.files(&["pkg/untracked.rs"]);
    assert!(paths(&r.of(folder)).contains(&"pkg/untracked.rs"));
    std::fs::remove_file(r.path().join("pkg/untracked.rs")).unwrap();
    r.mv("src/b.rs", "src/moved.rs");
    let l = r.one(b);
    assert_eq!(
        (l.state, l.path),
        (LinkState::Lost, None),
        "nothing is guessed before the commit"
    );
    assert!(l.reason.unwrap().contains("not committed"));
    r.commit("now it is a rename");
    assert_eq!(r.one(b).path.as_deref(), Some("src/moved.rs"));
    // Two branches meet: both renames hold. Then they name one file apart: unclear.
    r.git(&["merge", "-q", "main", "-m", "meet"]);
    r.store.sync(&cfg(), &r.root()).unwrap();
    assert_eq!(r.one(a).path.as_deref(), Some("core/a3.rs"));
    assert_eq!(r.one(b).path.as_deref(), Some("src/moved.rs"));

    // The history is written anew: the same end in one commit, with other commit ids.
    r.git(&["checkout", "-q", "-f", "-B", "flat", &start]);
    r.git(&["read-tree", "-u", "--reset", &main]);
    let flat = r.commit("flat");
    let l = r.one(a);
    // One commit now writes another text into src/a.rs and its old text into core/a3.rs: for
    // git that is a copy, and a copy moves no link.
    assert_eq!((l.state, l.path.as_deref()), (LinkState::Linked, Some("src/a.rs")));
    assert_eq!(l.evidence, []);
    assert_eq!(r.one(c).commit.unwrap().id, flat);

    // A shallow clone does not know; it says so.
    r.git(&["checkout", "-q", "-f", "main"]);
    let shallow = tempfile::tempdir().unwrap();
    let url = format!("file://{}", r.path().display());
    git(
        shallow.path(),
        &["clone", "-q", "--depth", "1", "--branch", "main", &url, "x"],
    );
    let dir = shallow.path().join("x");
    let mut s = Store::in_memory(&cfg()).unwrap();
    s.sync(&cfg(), &dir.join(".lorebook")).unwrap();
    let ans = s.refs_files(&Checkout::open(&dir, &cfg()), c).unwrap();
    assert_eq!(
        (ans.links[0].state, ans.links[0].was.as_deref()),
        (LinkState::Unresolved, None)
    );
    assert!(ans.limitations[0].contains("shallow") && ans.links[0].expression == "src/c.rs");
    git(&dir, &["fetch", "-q", "--unshallow"]);
    let full = s.refs_files(&Checkout::open(&dir, &cfg()), c).unwrap();
    assert_eq!(full.links[0].state, LinkState::Lost, "the rest of the history came");
}

#[test]
fn consumers_share_link_semantics() {
    let mut r = Repo::new();
    r.files(&["src/a.rs", "src/b.rs", "src/c.rs", "ui/x.ts", "ui/y.ts", "lone/z.rs"]);
    r.store.add_area(area("ui", &["ui/*.ts"])).unwrap();
    let direct = r.add(new("", "Direct only", "Linked with no area.", &["lone/z.rs:3"]));
    let renamed = r.add(new("", "Renamed", "x", &["src/a.rs"]));
    let masked = r.add(new("", "Masked", "x", &["src/*.rs#top"]));
    let lost = r.add(new("", "Lost", "x", &["src/c.rs"]));
    let inherited = r.add(new("ui", "Inherited", "x", &[]));
    r.commit("start");
    let c = cfg();
    let check_now = |r: &Repo| check_in(&c, &r.root(), &r.co(), Some(&r.store)).unwrap();
    assert!(check_now(&r).is_empty(), "suffixes and masks are whole links");
    assert!(r.store.stale(&r.co()).unwrap().is_empty());

    r.mv("src/a.rs", "lib/a.rs");
    r.write("src/b.rs", "changed\n");
    r.git(&["rm", "-q", "src/c.rs"]);
    r.write("ui/x.ts", "changed\n");
    let after = r.commit("work");
    let stale = r.store.stale(&r.co()).unwrap();
    let of = |k: &str| {
        stale
            .iter()
            .find(|s| s.key == k)
            .unwrap_or_else(|| panic!("{k}: {stale:#?}"))
    };
    let drifts = |k: &str| {
        let l = &of(k).links;
        l.iter()
            .map(|l| (l.drift, l.path.clone().or(l.was.clone()).unwrap()))
            .collect::<Vec<_>>()
    };
    assert_eq!(drifts(&renamed.key), [(Drift::Renamed, "lib/a.rs".to_string())]);
    assert_eq!(
        drifts(&masked.key),
        [
            (Drift::Changed, "src/b.rs".to_string()),
            (Drift::Renamed, "lib/a.rs".to_string()),
            (Drift::Lost, "src/c.rs".to_string()),
        ]
    );
    assert_eq!(of(&masked.key).changed[0].1.id, after);
    assert_eq!(
        (drifts(&lost.key), of(&lost.key).missing.clone()),
        (
            vec![(Drift::Lost, "src/c.rs".to_string())],
            vec!["src/c.rs".to_string()]
        )
    );
    assert_eq!(of(&inherited.key).links[0].from.as_deref(), Some("area:ui"));
    assert!(!stale.iter().any(|s| s.key == direct.key));
    // Without a store, for a host that has only records: the same refs, no areas.
    let old: Vec<(Record, String)> = [&renamed, &lost, &direct]
        .iter()
        .map(|d| ((*d).clone(), format!(".lorebook/{}", record_path(&c, d).unwrap())))
        .collect();
    let plain = lorebook_core::stale(&Git::open(r.path()).unwrap(), r.path(), &old).unwrap();
    assert_eq!(stale_keys(&plain), [renamed.key.as_str(), lost.key.as_str()]);

    // check says what is lost, and only that; the public wrapper says the same.
    let found = check_now(&r);
    assert_eq!(
        found
            .iter()
            .map(|f| (f.key.as_deref().unwrap(), f.rule.as_str()))
            .collect::<Vec<_>>(),
        [(lost.key.as_str(), "missing_ref")]
    );
    assert_eq!(found, check(&c, &r.root(), r.path()).unwrap());

    // The record's own last commit is the baseline; an area link added later counts from it.
    let rec = r.store.record(&inherited.key).unwrap();
    let edit = Edit {
        body: Some("Read again.".into()),
        author: "agent".into(),
        at: "2026-12-25".into(),
        ..Edit::default()
    };
    r.store.edit(&c, &rec.key, &rec.version, edit).unwrap();
    r.commit("the record is read again");
    let has = |r: &Repo, k: &str| r.store.stale(&r.co()).unwrap().into_iter().find(|s| s.key == k);
    assert!(
        has(&r, &inherited.key).is_none(),
        "changes before the baseline are not new"
    );
    r.write("lone/z.rs", "changed\n");
    r.commit("lone changes");
    r.store.put_area(area("ui", &["ui/*.ts", "lone"])).unwrap();
    r.commit("the area gets a folder");
    assert_eq!(has(&r, &inherited.key).unwrap().changed[0].0, "lone/z.rs");

    // An area that lost everything is a lost link; one for code to come is not.
    r.store.add_area(area("later", &["later/**"])).unwrap();
    r.git(&["rm", "-q", "-r", "ui"]);
    r.commit("ui goes");
    let rules: Vec<_> = check_now(&r).into_iter().map(|f| (f.key.unwrap(), f.rule)).collect();
    assert_eq!(
        rules,
        [
            ("ui".to_string(), "missing_ref".to_string()),
            (lost.key.clone(), "missing_ref".to_string())
        ]
    );

    // context: a direct link is enough, a renamed file finds its decision, the budget holds.
    let ask = |p: &str, budget: usize| Ask {
        paths: vec![p.into()],
        budget,
        ..Ask::default()
    };
    r.store.put_area(area("ui", &["ui/*.ts"])).unwrap();
    let got = r.store.context_in(&ask("lone/z.rs", 0), &[], Some(&r.co())).unwrap();
    assert_eq!((got.areas.len(), got.pieces[0].key.as_str()), (0, direct.key.as_str()));
    assert!(got.render().contains("Direct only"));
    let got = r.store.context_in(&ask("lib/a.rs", 0), &[], Some(&r.co())).unwrap();
    let keys: Vec<_> = got.pieces.iter().map(|p| p.key.as_str()).collect();
    assert_eq!(keys, [masked.key.as_str(), renamed.key.as_str()], "the newest first");
    assert!(
        r.store.context(&ask("lib/a.rs", 0)).is_err(),
        "without a checkout only what is written counts"
    );
    assert!(r.store.context_in(&ask("none/x", 0), &[], Some(&r.co())).is_err());

    let mut spec = new("big", "big spec", "", &[]);
    spec.kind = "spec".into();
    spec.body = (0..60)
        .map(|i| format!("- Rule {i} of the big area holds.\n"))
        .collect();
    r.files(&["big/x.rs"]);
    r.store.add_area(area("big", &["big"])).unwrap();
    r.add(spec);
    r.add(new("big", "Of the area", "The area says so.", &[]));
    r.add(new("", "Of the file", "The file says so.", &["big/x.rs"]));
    let got = r.store.context_in(&ask("big/x.rs", 400), &[], Some(&r.co())).unwrap();
    assert!(got.tokens <= 400 && count(&got.render()) <= 400);
    let spec = got.pieces.iter().filter(|p| p.reason == Reason::Spec).count();
    assert!(
        spec > 0 && !got.omissions.is_empty(),
        "a part of the spec, and what is left out"
    );
    let decisions: Vec<_> = got
        .pieces
        .iter()
        .filter(|p| p.reason == Reason::Decision)
        .map(|p| p.title.as_str())
        .collect();
    assert_eq!(decisions, ["Of the file", "Of the area"], "direct links first");
}

/// A file under the linked name is not proof of a whole link: check reads the same history
/// as `refs files`.
#[test]
fn check_sees_through_a_reused_name() {
    let mut r = Repo::new();
    let names = [
        "src/lost.rs",
        "src/unclear.rs",
        "src/moved.rs",
        "src/again.rs",
        "doc/area.md",
    ];
    r.files(&names);
    r.store.add_area(area("doc", &["doc/area.md"])).unwrap();
    let keys: Vec<String> = names[..4].iter().map(|n| r.add(new("", n, "x", &[n])).key).collect();
    r.commit("start");
    for n in ["lost.rs", "unclear.rs", "moved.rs"] {
        r.mv(&format!("src/{n}"), &format!("lib/{n}"));
    }
    r.mv("doc/area.md", "lib/area.md");
    r.git(&["rm", "-q", "src/again.rs"]);
    r.commit("moves and a deletion");
    r.git(&["rm", "-q", "lib/lost.rs", "lib/area.md"]);
    for to in ["one/unclear.rs", "two/unclear.rs"] {
        r.write(to, &text("src/unclear.rs"));
    }
    r.git(&["rm", "-q", "lib/unclear.rs"]);
    r.commit("lost and unclear");
    for n in names {
        r.write(n, &text(&format!("another {n}")));
    }
    r.commit("new files under the old names");

    let states: Vec<_> = keys.iter().map(|k| r.one(k).state).collect();
    assert_eq!(
        states,
        [
            LinkState::Lost,
            LinkState::Unresolved,
            LinkState::Renamed,
            LinkState::Linked
        ]
    );
    assert_eq!(r.one("area:doc").state, LinkState::Lost);
    let c = cfg();
    let found = check_in(&c, &r.root(), &r.co(), Some(&r.store)).unwrap();
    let mut rules: Vec<_> = found
        .iter()
        .map(|f| (f.key.as_deref().unwrap(), f.rule.as_str()))
        .collect();
    rules.sort();
    assert_eq!(
        rules,
        [
            (keys[0].as_str(), "missing_ref"),
            (keys[1].as_str(), "unresolved_ref"),
            ("doc", "missing_ref"),
        ]
    );
    assert_eq!(
        found,
        check(&c, &r.root(), r.path()).unwrap(),
        "no store, the same answer"
    );
}

fn stale_keys(s: &[Stale]) -> Vec<&str> {
    s.iter().map(|s| s.key.as_str()).collect()
}

/// What the store keeps about links, without the numbers of rows.
fn index_of(db: &Path) -> Vec<String> {
    let c = rusqlite::Connection::open(db).unwrap();
    let mut out = Vec::new();
    for sql in [
        "SELECT owner || '|' || pos || '|' || expr || '|' || state || '|' || moved FROM ref_links",
        "SELECT l.owner || '|' || m.was || '|' || m.detail FROM ref_members m JOIN ref_links l ON l.id = m.link",
        "SELECT path FROM ref_paths",
        "SELECT id || events FROM ref_commits",
        "SELECT id || links FROM ref_blobs",
    ] {
        let mut st = c.prepare(sql).unwrap();
        let mut rows: Vec<String> = st.query_map([], |r| r.get(0)).unwrap().map(|r| r.unwrap()).collect();
        rows.sort();
        out.push(rows.len().to_string());
        out.extend(rows);
    }
    out
}

#[test]
fn migration_mutations_and_public_api() {
    let mut r = Repo::new();
    let c = cfg();
    let db = r.path().join(".git/lorebook.db");
    r.store = Store::open(&db, &c).unwrap();
    r.files(&["src/a.rs", "src/b.rs"]);

    // An old export: fields lb does not know, refs the rules of today refuse.
    let head = |n: u32, refs: &str| {
        format!(
            "```toml\nkey = \"d-000{n}\"\nkind = \"decision\"\nnumber = {n}\narea = \"core\"\nstate = \"active\"\nversion = \"VERSION\"\nseq = 3\nauthor = \"agent\"\nhuman = false\nadr = false\ntitle = \"Old {n}\"\nrefs = [{refs}]\nzone = \"north\"\nat = 2026-01-02\n```\n\nBody {n}.\n"
        )
    };
    let sealed = |t: String| {
        let v = read_record("x", &t).unwrap().content_version();
        t.replace("VERSION", &v)
    };
    let mut old: BTreeMap<String, String> = BTreeMap::new();
    old.insert("areas/core.md".into(), "```toml\nkey = \"core\"\ntitle = \"Core\"\nposition = 4\npaths = [\"src/**\", \"./src//b.rs\"]\n```\n\nThe core.\n".into());
    old.insert(
        "decisions/d-0001.md".into(),
        sealed(head(1, "\"./src/a.rs:3\", \"src/[bad\", \"src/a.rs\"")),
    );
    old.insert(
        "decisions/d-0002.md".into(),
        sealed(head(2, "")).replace("refs = []\n", ""),
    );
    // Without refs the seal is another one.
    let two = old["decisions/d-0002.md"].clone();
    let v = read_record("x", &two).unwrap();
    old.insert(
        "decisions/d-0002.md".into(),
        two.replace(&v.version, &v.content_version()),
    );
    for (p, t) in &old {
        r.write(&format!(".lorebook/{p}"), t);
    }
    r.git(&["add", "-A"]);
    r.git(&["commit", "-q", "-m", "old memory"]);
    let bytes = |s: &Store| -> BTreeMap<String, String> {
        s.export(&c).unwrap().into_iter().map(|f| (f.path, f.text)).collect()
    };
    assert!(r.store.sync(&c, &r.root()).unwrap());
    let ask = |r: &Repo| {
        let _ = r.on("src/a.rs");
        let _ = r.store.suggest_refs(&r.co(), &[]).unwrap();
        let _ = r.store.stale(&r.co()).unwrap();
        (r.of("d-0001"), r.of("d-0002"), r.of("area:core"))
    };
    let answers = ask(&r);
    assert_eq!(bytes(&r.store), old, "reading changes no byte of the export");
    assert_eq!(
        answers.0.iter().find(|l| l.expression == "src/[bad").unwrap().state,
        LinkState::Invalid
    );
    let rec = r.store.record("d-0001").unwrap();
    assert_eq!((rec.seq, rec.extra["zone"].as_str()), (3, Some("north")));

    // A store as version 0.1.2 left it: no link tables. It opens with everything in place.
    drop(std::mem::replace(&mut r.store, Store::in_memory(&c).unwrap()));
    {
        let conn = rusqlite::Connection::open(&db).unwrap();
        conn.execute_batch(
            "DROP TABLE ref_members; DROP TABLE ref_links; DROP TABLE ref_paths; DROP TABLE ref_commits; \
             DROP TABLE ref_blobs; DROP INDEX records_area; DELETE FROM meta WHERE key LIKE 'refs%'; \
             DROP TABLE usage; DROP TABLE usage_runs; PRAGMA user_version = 6;",
        )
        .unwrap();
    }
    r.store = Store::open(&db, &c).unwrap();
    assert_eq!(bytes(&r.store), old);
    assert_eq!(ask(&r), answers);
    assert!(
        !r.store.sync(&c, &r.root()).unwrap(),
        "the export is as the store knows it"
    );
    // Everything made can go and comes back the same.
    let made = index_of(&db);
    r.store.forget_links().unwrap();
    assert_eq!(ask(&r), answers);
    assert_eq!(index_of(&db), made);

    // An old ref stays while other fields change; a new one has to be readable.
    let edit = |title: &str| Edit {
        title: Some(title.into()),
        author: "agent".into(),
        at: "2026-12-24".into(),
        ..Edit::default()
    };
    let rec = r.store.edit(&c, "d-0001", &rec.version, edit("Edited")).unwrap().record;
    assert!(
        r.store
            .edit(&c, "d-0001", &rec.version, refs(&["src/[bad", "src/[new"]))
            .is_err()
    );

    // Records that are not exported and drafts: linked when current, waiting when not.
    let mut x = new("core", "Private", "x", &["src/a.rs"]);
    x.kind = "scratch".into();
    let x = r.add(x);
    let draft = |subject, refs: &[&str]| Proposal {
        subject,
        carrier: "ticket:1".into(),
        author: "worker".into(),
        human: false,
        adr: false,
        title: "Draft".into(),
        short: String::new(),
        body: "x".into(),
        base: None,
        replaces: Vec::new(),
        why: Vec::new(),
        refs: refs.iter().map(|r| r.to_string()).collect(),
        extra: toml::Table::new(),
        at: "2026-12-24".into(),
    };
    let fresh = Subject::New {
        kind: "decision".into(),
        area: Some("core".into()),
        slug: "draft".into(),
    };
    assert!(r.store.propose(&c, &draft(fresh.clone(), &["src/[bad"])).is_err());
    r.store.propose(&c, &draft(fresh, &["src/b.rs"])).unwrap();
    let numbered = Subject::Numbered {
        kind: "decision".into(),
        area: Some("core".into()),
        number: Some(9),
    };
    r.store.propose(&c, &draft(numbered, &["src/b.rs"])).unwrap();
    r.store
        .propose(&c, &draft(Subject::Existing("d-0002".into()), &["src/b.rs"]))
        .unwrap();
    let on_b = |r: &Repo| -> Vec<String> {
        let l = r.store.refs_for(&r.co(), "src/b.rs", true).unwrap().links;
        l.iter()
            .filter(|l| l.via == Via::Direct)
            .map(|l| l.target.clone())
            .collect()
    };
    let everyone = |r: &Repo| -> Vec<String> { r.on("src/b.rs").into_iter().map(|l| l.target).collect() };
    assert_eq!(on_b(&r), ["area:core"], "a draft is no link");
    assert!(everyone(&r).iter().all(|t| t != "d-0009" && !t.starts_with("new-")));
    // A load from the export keeps both.
    let (areas, records) = (
        r.store.areas().unwrap(),
        r.store
            .records(&Filter {
                all: true,
                ..Filter::default()
            })
            .unwrap(),
    );
    let exported: Vec<Record> = records.into_iter().filter(|r| r.kind != "scratch").collect();
    r.store.load(&c, &areas, &exported).unwrap();
    assert_eq!(on_b(&r), ["area:core"]);
    assert!(
        r.on("src/a.rs")
            .iter()
            .any(|l| l.target == x.key && l.via == Via::Direct)
    );
    assert_eq!(r.store.drafts("ticket:1").unwrap().len(), 3);
    let landed = r.store.land(&c, &["ticket:1".into()]).unwrap();
    assert_eq!(landed.keys, [("new-draft".to_string(), "d-0010".to_string())]);
    assert_eq!(on_b(&r), ["area:core", "d-0002", "d-0009", "d-0010"]);

    // The other ways a link changes.
    let v = r.store.record("d-0009").unwrap().version;
    r.store.retire("d-0009", &v).unwrap();
    assert!(!everyone(&r).contains(&"d-0009".to_string()) && on_b(&r).contains(&"d-0009".to_string()));
    r.store.bring_back("d-0009").unwrap();
    assert!(everyone(&r).contains(&"d-0009".to_string()));
    let mut taken = r.store.record("d-0010").unwrap();
    taken.refs = vec!["src/a.rs".into()];
    taken.version = taken.content_version();
    r.store.take(&c, &taken).unwrap();
    assert!(!on_b(&r).contains(&"d-0010".to_string()));
    r.store.put_area(area("core", &["src/a.rs"])).unwrap();
    assert_eq!(on_b(&r), ["d-0002", "d-0009"]);

    let cm = r.path().join("cm");
    r.write(
        "cm/areas/other.md",
        "```toml\nkey = \"other\"\ntitle = \"Other\"\nposition = 1\npaths = [\"src/b.rs\"]\n```\n",
    );
    r.write(
        "cm/decisions/d-0050.md",
        &head(5, "\"src/b.rs#x\"")
            .replace("d-0005", "d-0050")
            .replace("number = 5", "number = 50")
            .replace("\"core\"", "\"other\""),
    );
    import_cm(&c, &mut r.store, &cm).unwrap();
    assert_eq!(on_b(&r), ["area:other", "d-0002", "d-0009", "d-0050"]);

    // The export goes round through another store, and the links are the same there.
    r.commit("all of it");
    let mut other = Store::in_memory(&c).unwrap();
    other.sync(&c, &r.root()).unwrap();
    let mut here = bytes(&r.store);
    here.retain(|p, _| !p.starts_with("scratch"));
    assert_eq!(bytes(&other), here);
    for t in ["d-0001", "d-0002", "d-0050", "area:other"] {
        assert_eq!(
            other.refs_files(&r.co(), t).unwrap(),
            r.store.refs_files(&r.co(), t).unwrap(),
            "{t}"
        );
    }
    assert!(!r.root().join("scratch").exists(), "a private record stays private");

    // Outside git the links work; what needs history says so.
    let plain = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(plain.path().join("src")).unwrap();
    std::fs::write(plain.path().join("src/b.rs"), "x").unwrap();
    let co = Checkout::open(plain.path(), &c);
    let l = other.refs_for(&co, "src/b.rs", false).unwrap();
    assert!(!l.links.is_empty() && l.limitations[0].contains("not in a git"));
}

/// Asks about files and folders and compares with what the records and areas say of their files:
/// a folder has the targets of everything in it, and nobody else.
fn folders_agree(r: &Repo, places: &[&str]) {
    let areas = r.store.areas().unwrap().into_iter().map(|a| format!("area:{}", a.key));
    let records = r.store.records(&Filter::default()).unwrap().into_iter().map(|r| r.key);
    let of: Vec<(String, Vec<Link>)> = areas.chain(records).map(|t| (t.clone(), r.of(&t))).collect();
    for place in places {
        let inside =
            |p: &str| place.is_empty() || p == *place || p.strip_prefix(place).is_some_and(|x| x.starts_with('/'));
        let want: BTreeSet<&str> = of
            .iter()
            .filter(|(_, l)| paths(l).into_iter().any(inside))
            .map(|(t, _)| t.as_str())
            .collect();
        let on = r.on(place);
        let got: BTreeSet<&str> = on
            .iter()
            // Absent: the expression would match a path git does not list.
            .filter(|l| l.path.is_some() && l.state != LinkState::Absent)
            .map(|l| l.target.as_str())
            .collect();
        assert_eq!(got, want, "«{place}»: {on:#?}");
        let once: BTreeSet<_> = on.iter().map(|l| (&l.target, &l.path, &l.was, &l.expression)).collect();
        assert_eq!(once.len(), on.len(), "each once: {on:#?}");
    }
}

/// A mask that starts above the asked folder is a link of it when it matches a file in it.
#[test]
fn a_folder_has_the_masks_that_start_above_it() {
    let mut r = Repo::new();
    r.files(&[
        "src/main.rs",
        "src/train/land.rs",
        "src/train/deep/queue.rs",
        "src/train/deep/notes.md",
        "src/other/x.ts",
        "docs/plan.md",
    ]);
    r.write(".gitignore", "*.gen\n");
    r.store.add_area(area("rust", &["src/**/*.rs"])).unwrap();
    r.store.add_area(area("words", &["**/*.md"])).unwrap();
    let mut of = BTreeMap::new();
    for (i, e) in [
        "src/**/*.rs",
        "**/*.md",
        "**/deep/*",
        "s*/train/**",
        "src/{train,none}/land.rs:3",
        "src/train/*.rs",
        "src/train",
        "src/train/deep/queue.rs",
        "src/*.ts",
        "**/*.py",
        "src/train/none/*.rs",
        "src/train/out.gen",
        "src/train/empty",
        ".",
    ]
    .into_iter()
    .enumerate()
    {
        // Half of them in an area, so that inherited links take part.
        let of_area = if i % 2 == 0 { "rust" } else { "" };
        of.insert(e, r.add(new(of_area, e, "x", &[e])).key);
    }
    r.commit("start");
    let places = [
        "",
        "src",
        "src/train",
        "src/train/deep",
        "src/other",
        "docs",
        "src/train/land.rs",
        "src/train/deep/notes.md",
        "src/other/x.ts",
        "src/train/out.gen",
        "src/train/empty",
        "lib",
        "lib/land.rs",
    ];
    folders_agree(&r, &places);
    let on = r.on("src/train");
    for t in [
        "area:rust",
        "area:words",
        of["src/**/*.rs"].as_str(),
        of["**/*.md"].as_str(),
    ] {
        let l = on.iter().find(|l| l.target == t && l.via == Via::Direct).expect(t);
        assert_eq!(
            (l.state, l.path.as_deref()),
            (LinkState::Linked, Some("src/train")),
            "{t}"
        );
    }
    let on = r.on("src/other");
    assert!(!targets(&on).contains(&"area:rust") && !targets(&on).contains(&"area:words"));
    assert!(targets(&on).contains(&of["src/*.ts"].as_str()));

    // context reads the same answer.
    let ask = |r: &Repo, p: &str| {
        let ask = Ask {
            paths: vec![p.into()],
            decisions: 20,
            budget: 4000,
            ..Ask::default()
        };
        r.store.context_in(&ask, &[], Some(&r.co())).unwrap()
    };
    let got = ask(&r, "src/train/deep/");
    assert_eq!(got.areas, ["rust", "words"]);
    assert!(got.pieces.iter().any(|p| p.key == of["**/*.md"]));
    assert_eq!(ask(&r, "docs").areas, ["words"]);

    // What git does not list comes and goes, and the index is not made again for it.
    r.write("src/train/out.gen", "made\n");
    std::fs::create_dir(r.path().join("src/train/empty")).unwrap();
    for e in ["src/train/out.gen", "src/train/empty"] {
        let direct = r.of(&of[e]).into_iter().find(|l| l.via == Via::Direct).unwrap();
        assert_eq!((direct.state, direct.path.as_deref()), (LinkState::Linked, Some(e)));
    }
    folders_agree(&r, &places);
    std::fs::remove_file(r.path().join("src/train/out.gen")).unwrap();
    std::fs::remove_dir(r.path().join("src/train/empty")).unwrap();
    let direct = r.of(&of["src/train/out.gen"]);
    let direct = direct.iter().find(|l| l.expression == "src/train/out.gen").unwrap();
    assert_eq!((direct.state, direct.reason.is_some()), (LinkState::Unmatched, true));
    folders_agree(&r, &places);

    // Files leave the folder, one goes for good.
    r.mv("src/train/land.rs", "lib/land.rs");
    r.git(&["rm", "-q", "src/train/deep/queue.rs"]);
    r.commit("work");
    // Asked by a name that is gone, a link answers with where its file is now.
    let still: Vec<&str> = places.into_iter().filter(|p| *p != "src/train/land.rs").collect();
    folders_agree(&r, &still);
    let queue = of["src/train/deep/queue.rs"].as_str();
    let on = r.on("src/train/deep");
    let l = on.iter().find(|l| l.target == queue && l.via == Via::Direct).unwrap();
    assert_eq!(
        (l.state, l.was.as_deref(), l.path.as_deref()),
        (LinkState::Lost, Some("src/train/deep/queue.rs"), None),
        "a link that lost everything in the folder is said with its reason"
    );
    assert!(l.commit.is_some() && l.reason.is_some());

    // The whole folder moves: its old name still says where its files are.
    r.mv("src/train", "lib/train");
    r.commit("the folder moves");
    folders_agree(
        &r,
        &["", "src", "src/other", "docs", "lib", "lib/train", "lib/train/deep"],
    );
    let on = r.on("src/train");
    let of_folder = on
        .iter()
        .filter(|l| l.target == of["src/train"] && l.via == Via::Direct);
    let moved: Vec<_> = of_folder.filter(|l| l.state == LinkState::Renamed).collect();
    assert_eq!(moved.len(), 2, "{on:#?}");
    assert_eq!(moved[1].path.as_deref(), Some("lib/train/deep/notes.md"));
    assert!(moved.iter().all(|l| !l.evidence.is_empty()));
}

/// A mask can be a file's own name; when that file moved, a new one of the name is not it for
/// the folder either.
#[test]
fn a_reused_name_is_no_link_of_its_folder() {
    let mut r = Repo::new();
    r.files(&["app/[id]/page.tsx"]);
    let d = r.add(new("", "Page", "x", &["app/[id]/page.tsx"])).key;
    r.commit("start");
    assert_eq!(targets(&r.on("app/[id]")), [d.as_str()]);
    r.mv("app/[id]/page.tsx", "lib/page.tsx");
    r.commit("move");
    r.write("app/[id]/page.tsx", &text("another page"));
    r.commit("reuse");
    assert_eq!(r.one(&d).path.as_deref(), Some("lib/page.tsx"));
    assert!(r.on("app/[id]").is_empty());
    assert!(r.on("app").is_empty());
    assert_eq!(targets(&r.on("lib")), [d.as_str()]);
}

/// The commit where a shallow clone ends has other events once its parents are there.
#[test]
fn the_end_of_a_shallow_clone_is_read_again() {
    let mut r = Repo::new();
    r.files(&["src/a.rs", "src/b.rs", "src/c.rs", "src/d.rs"]);
    r.store.add_area(area("all", &["src/*.rs"])).unwrap();
    for f in ["a", "b", "c", "d"] {
        r.add(new("", f, "x", &[&format!("src/{f}.rs")]));
    }
    r.commit("start");
    r.mv("src/d.rs", "lib/d.rs");
    r.commit("before the end");
    r.mv("src/a.rs", "lib/a.rs");
    r.git(&["rm", "-q", "src/b.rs"]);
    r.commit("the end of the clone");
    r.write("src/c.rs", "changed\n");
    r.commit("after it");

    let c = cfg();
    let tmp = tempfile::tempdir().unwrap();
    let url = format!("file://{}", r.path().display());
    let branch = ["clone", "-q", "--depth", "2", "--branch", "main", &url, "x"];
    git(tmp.path(), &branch);
    let dir = tmp.path().join("x");
    let root = dir.join(".lorebook");
    let db = tmp.path().join("x.db");
    let all = |s: &Store| {
        let co = Checkout::open(&dir, &c);
        let mut links = Vec::new();
        for t in ["area:all", "d-0001", "d-0002", "d-0003", "d-0004"] {
            links.push(s.refs_files(&co, t).unwrap());
        }
        for p in ["src/a.rs", "lib/a.rs", "src/b.rs", "lib", "src", "lib/d.rs"] {
            links.push(s.refs_for(&co, p, true).unwrap());
        }
        let stale = serde_json::to_value(s.stale(&co).unwrap()).unwrap();
        (links, stale, check_in(&c, &root, &co, Some(s)).unwrap())
    };
    // The same store through every depth says what a new one says.
    let same_as_new = |s: &Store| {
        let mut new = Store::in_memory(&c).unwrap();
        new.sync(&c, &root).unwrap();
        let answers = all(&new);
        assert_eq!(all(s), answers);
        answers
    };
    let mut s = Store::open(&db, &c).unwrap();
    s.sync(&c, &root).unwrap();
    let (short, ..) = same_as_new(&s);
    assert_eq!(short[1].links[0].state, LinkState::Unresolved);
    git(&dir, &["fetch", "-q", "--deepen", "1"]);
    same_as_new(&s);
    git(&dir, &["fetch", "-q", "--unshallow"]);
    let (full, _, found) = same_as_new(&s);
    let state = |i: usize| (full[i].links[0].state, full[i].links[0].path.as_deref());
    assert_eq!(state(1), (LinkState::Renamed, Some("lib/a.rs")));
    assert_eq!(state(2), (LinkState::Lost, None));
    assert_eq!(state(4), (LinkState::Renamed, Some("lib/d.rs")));
    let rules: Vec<_> = found
        .iter()
        .map(|f| (f.key.as_deref().unwrap(), f.rule.as_str()))
        .collect();
    assert_eq!(rules, [("d-0002", "missing_ref")]);
    // And back: a whole clone can be cut.
    git(&dir, &["fetch", "-q", "--depth", "2"]);
    let (cut, ..) = same_as_new(&s);
    assert_eq!(cut[1].links[0].state, LinkState::Unresolved);
    git(&dir, &["fetch", "-q", "--unshallow"]);
    assert_eq!(all(&s).0, full);

    // A store of the version that kept the wrong events is mended when it is opened.
    drop(s);
    {
        let conn = rusqlite::Connection::open(&db).unwrap();
        conn.execute_batch(
            "UPDATE ref_links SET state = 'unmatched'; DELETE FROM ref_members; UPDATE ref_commits SET events = '[[]]'; \
             UPDATE meta SET value = '1' WHERE key = 'refs';",
        )
        .unwrap();
    }
    let s = Store::open(&db, &c).unwrap();
    assert_eq!(all(&s).0, full);
}

/// A repository of `n` decisions: exact links, folders, masks and links of an area only.
fn big(n: usize) -> (Repo, Duration) {
    let mut r = Repo::new();
    let folders = 40;
    for i in 0..n / 5 {
        r.write(&format!("src/m{}/f{i}.rs", i % folders), &format!("file {i}\n"));
    }
    let areas: Vec<Area> = (0..folders)
        .map(|i| area(&format!("m{i}"), &[&format!("src/m{i}/**")]))
        .collect();
    let mut rec = r.add(new("", "One", "x", &[]));
    let mut records = Vec::new();
    for i in 0..n {
        let f = i % (n / 5);
        let m = f % folders;
        rec.key = format!("d-{:04}", i + 1);
        rec.number = Some(i as i64 + 1);
        rec.area = Some(format!("m{m}"));
        rec.title = format!("Decision {i}");
        rec.refs = match i % 4 {
            0 => vec![format!("src/m{m}/f{f}.rs:7")],
            1 => vec![format!("src/m{m}")],
            2 => vec![format!("src/m{m}/f{f}*.rs")],
            _ => Vec::new(),
        };
        rec.version = rec.content_version();
        records.push(rec.clone());
    }
    r.store.load(&cfg(), &areas, &records).unwrap();
    r.commit("all");
    let t = Instant::now();
    r.store.refresh_links(&r.co()).unwrap();
    let built = t.elapsed();
    (r, built)
}

fn scale(n: usize) -> String {
    let (mut r, built) = big(n);
    let files = n / 5;
    // One file: everything that should be linked to it, once, by the written rule alone.
    let (f, m) = (81, 1);
    let path = format!("src/m{m}/f{f}.rs");
    let want: BTreeSet<String> = std::iter::once(format!("area:m{m}"))
        .chain(
            (0..n)
                .filter(|i| (i % files) % 40 == m)
                .map(|i| format!("d-{:04}", i + 1)),
        )
        .collect();
    let co = r.co();
    let calls = co.git_calls();
    let mut times = Vec::new();
    let mut warm = |ask: &dyn Fn()| {
        let mut l: Vec<Duration> = (0..9)
            .map(|_| {
                let t = Instant::now();
                ask();
                t.elapsed()
            })
            .collect();
        l.sort();
        times.push(l[4]);
    };
    let got = r.store.refs_for(&co, &path, false).unwrap().links;
    assert_eq!(co.git_calls() - calls, 1, "a warm question asks git once");
    assert_eq!(got.len(), want.len(), "each once");
    assert_eq!(got.iter().map(|l| l.target.clone()).collect::<BTreeSet<_>>(), want);
    let direct = got.iter().filter(|l| l.via == Via::Direct && l.kind != "area").count();
    let written = (0..n)
        .filter(|i| match i % 4 {
            0 => i % files == f,
            1 => (i % files) % 40 == m,
            // `f8*.rs` has f81 too.
            2 => (i % files) % 40 == m && path.starts_with(&format!("src/m{m}/f{}", i % files)),
            _ => false,
        })
        .count();
    assert_eq!(direct, written);
    // Back: a folder, an exact link, a mask and an inherited one have the same files.
    let in_folder: BTreeSet<String> = (0..files)
        .filter(|i| i % 40 == m)
        .map(|i| format!("src/m{m}/f{i}.rs"))
        .collect();
    let sample: Vec<&Link> = got.iter().filter(|l| l.kind != "area").step_by(got.len() / 8).collect();
    for l in sample {
        let back = r.store.refs_files(&co, &l.target).unwrap().links;
        assert_eq!(back.len(), in_folder.len(), "each file once");
        assert_eq!(
            back.iter().filter_map(|l| l.path.clone()).collect::<BTreeSet<_>>(),
            in_folder
        );
        let same = back.iter().find(|b| b.path.as_deref() == Some(path.as_str())).unwrap();
        assert_eq!((same.via, &same.expression), (l.via, &l.expression));
    }
    warm(&|| drop(r.store.refs_for(&co, &path, false).unwrap()));
    warm(&|| drop(r.store.refs_files(&co, "d-0002").unwrap()));
    let ask = Ask {
        paths: vec![path.clone()],
        ..Ask::default()
    };
    warm(&|| drop(r.store.context_in(&ask, &[], Some(&co)).unwrap()));

    // No question reads every record, and none reads a body.
    for (sql, plan) in r.store.link_plans().unwrap() {
        assert!(plan.contains("SEARCH") && !plan.contains("SCAN"), "{sql}\n{plan}");
        assert!(!sql.contains("body"), "{sql}");
    }
    // A new commit costs the same few git calls for every size.
    r.mv(&path, "src/moved.rs");
    r.commit("move");
    let co = r.co();
    let calls = co.git_calls();
    let t = Instant::now();
    let moved = r.store.refs_for(&co, "src/moved.rs", false).unwrap().links;
    let again = t.elapsed();
    let calls = co.git_calls() - calls;
    assert_eq!(moved.len(), want.len());
    assert!(calls <= 12, "{calls} git calls");
    if !cfg!(debug_assertions) && n <= 1000 {
        assert!(times.iter().all(|t| *t < Duration::from_millis(50)), "{times:?}");
    }
    format!(
        "{n} decisions, {files} files: index {built:.1?}, after a commit {again:.1?} ({calls} git calls); \
         warm, median of 9: for {:.1?}, files {:.1?}, context {:.1?}",
        times[0], times[1], times[2]
    )
}

#[test]
fn index_scale_and_query_cost() {
    let lines: Vec<String> = std::thread::scope(|s| {
        let runs = [1_000, 10_000].map(|n| s.spawn(move || scale(n)));
        runs.into_iter().map(|t| t.join().unwrap()).collect()
    });
    let build = if cfg!(debug_assertions) { "debug" } else { "release" };
    let cores = std::thread::available_parallelism().map_or(0, |n| n.get());
    println!(
        "{build} build, {} {}, {cores} threads",
        std::env::consts::OS,
        std::env::consts::ARCH
    );
    for l in lines {
        println!("{l}");
    }
}

#[test]
fn links_as_seen_need_no_git_and_do_not_follow_a_new_move() {
    let mut r = Repo::new();
    r.files(&["a.txt", "b.txt", "src/c.txt"]);
    r.add(new("", "One", "One is kept.", &["a.txt"]));
    r.commit("one");
    r.mv("a.txt", "a2.txt");
    r.commit("moved");
    let of = |r: &Repo, co: &Checkout, path: &str| -> Vec<String> {
        let ask = Ask {
            paths: vec![path.into()],
            ..Ask::default()
        };
        // Nothing linked is an error there.
        let c = r.store.context_from(&ask, &[], Some(co), "");
        c.map_or_else(|_| Vec::new(), |c| c.pieces.into_iter().map(|p| p.key).collect())
    };
    let seen = r.co().as_seen();
    let calls = seen.git_calls();
    // Nobody looked yet: a link has the name that is written.
    assert!(of(&r, &seen, "a2.txt").is_empty());
    assert_eq!(of(&r, &r.co(), "a2.txt"), ["d-0001"]);
    assert_eq!(of(&r, &seen, "a2.txt"), ["d-0001"]);
    r.add(new("", "Two", "Two is kept.", &["b.txt"]));
    assert_eq!(of(&r, &seen, "b.txt"), ["d-0002"]);
    assert_eq!(seen.git_calls(), calls);

    // One look gives the changed files and is enough for the links.
    r.commit("two");
    r.write("src/c.txt", "changed\n");
    r.write("src/new file.txt", "new\n");
    r.mv("b.txt", "b2.txt");
    let co = r.co();
    let now = co.changes().unwrap();
    assert_eq!(now.touched, ["b.txt", "b2.txt", "src/c.txt", "src/new file.txt"]);
    r.store.refresh_links_from(&co, &now).unwrap();
    assert_eq!(of(&r, &seen, "a2.txt"), ["d-0001"]);
}
