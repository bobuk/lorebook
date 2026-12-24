//! Stores and exports made by older versions. The old stores are made here from the SQL those
//! versions ran, word for word, so a change of the schema in the library cannot change them.

use std::collections::BTreeMap;
use std::path::Path;

use lorebook_core::*;
use rusqlite::Connection;

/// A store of lorebook 0.1.0 before search: schema 1, no index at all.
const SCHEMA_1: &str = "
CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE areas (key TEXT PRIMARY KEY, title TEXT NOT NULL, position INTEGER NOT NULL, parent TEXT,
    paths TEXT NOT NULL, about TEXT NOT NULL);
CREATE TABLE records (id INTEGER PRIMARY KEY, key TEXT NOT NULL UNIQUE, kind TEXT NOT NULL, number INTEGER,
    area TEXT, state TEXT NOT NULL, replaced_by TEXT);
CREATE UNIQUE INDEX records_number ON records(kind, number) WHERE number IS NOT NULL;
CREATE TABLE versions (id INTEGER PRIMARY KEY, record_id INTEGER NOT NULL REFERENCES records(id) ON DELETE CASCADE,
    vkey TEXT NOT NULL, seq INTEGER NOT NULL, base TEXT, author TEXT NOT NULL, human INTEGER NOT NULL,
    adr INTEGER NOT NULL, title TEXT NOT NULL, short TEXT NOT NULL, body TEXT NOT NULL, at TEXT NOT NULL,
    extra TEXT NOT NULL, carrier TEXT, UNIQUE (record_id, seq));
CREATE TABLE links (kind TEXT NOT NULL, from_key TEXT NOT NULL, pos INTEGER NOT NULL, to_key TEXT NOT NULL,
    PRIMARY KEY (kind, from_key, pos));
CREATE INDEX links_to ON links(to_key);
CREATE TABLE chunks (version_id INTEGER NOT NULL REFERENCES versions(id) ON DELETE CASCADE, n INTEGER NOT NULL,
    kind TEXT NOT NULL, heading TEXT, text TEXT NOT NULL, tokens INTEGER NOT NULL, PRIMARY KEY (version_id, n));
CREATE TABLE files (path TEXT PRIMARY KEY, hash TEXT NOT NULL);
";

/// What 0.1.2 had on top of it: schema 6, with the search index of version 2.
const SCHEMA_2_TO_6: &str = "
CREATE VIRTUAL TABLE chunks_fts USING fts5(key UNINDEXED, n UNINDEXED, title, surface, stems,
    tokenize = 'unicode61 remove_diacritics 2');
ALTER TABLE files ADD COLUMN size INTEGER NOT NULL DEFAULT -1;
ALTER TABLE files ADD COLUMN mtime INTEGER NOT NULL DEFAULT -1;
CREATE TABLE translations (lang TEXT NOT NULL, hash TEXT NOT NULL, text TEXT NOT NULL, PRIMARY KEY (lang, hash));
ALTER TABLE versions ADD COLUMN links TEXT;
ALTER TABLE versions ADD COLUMN dropped INTEGER NOT NULL DEFAULT 0;
CREATE INDEX versions_carrier ON versions(carrier) WHERE carrier IS NOT NULL;
CREATE TABLE landed (path TEXT PRIMARY KEY, text TEXT NOT NULL);
CREATE TABLE discards (path TEXT PRIMARY KEY);
";

const ROWS: &str = "
INSERT INTO areas VALUES ('train', 'Merge train', 2, NULL, '[\"src/train/**\"]', 'How work lands.');
INSERT INTO areas VALUES ('ui', 'Interface', 1, NULL, '[]', 'Screens.');
INSERT INTO records VALUES (1, 'd-0001', 'decision', 1, 'train', 'replaced', 'd-0002');
INSERT INTO records VALUES (2, 'd-0002', 'decision', 2, 'train', 'active', NULL);
INSERT INTO records VALUES (3, 'd-0010', 'decision', 10, 'ui', 'active', NULL);
INSERT INTO records VALUES (4, 'spec-train', 'spec', NULL, 'train', 'active', NULL);
INSERT INTO versions (id, record_id, vkey, seq, base, author, human, adr, title, short, body, at, extra) VALUES
    (1, 1, 'v-a', 1, NULL, 'agent', 0, 0, 'Deploy by hand', '', 'A person deploys by hand.', '2026-10-01', ''),
    (2, 2, 'v-b', 1, NULL, 'agent', 0, 0, 'The train deploys', '', 'First text.', '2026-10-02', ''),
    (3, 2, 'v-c', 2, 'v-b', 'person', 1, 1, 'The train deploys', '',
        'The train deploys what landed.' || char(10, 10) || '## Why' || char(10, 10) || 'Hands were kept busy.',
        '2026-10-03', ''),
    (4, 3, 'v-d', 1, NULL, 'agent', 0, 0, 'Dark theme', 'The app starts dark.', 'More about it.',
        '2026-10-04T10:00:00Z', 'mood = \"calm\"' || char(10)),
    (5, 4, 'v-e', 1, NULL, 'agent', 0, 0, 'train spec', '',
        '# Train' || char(10, 10) || '- Work lands through the train. (decision 2)', '2026-10-05', '');
INSERT INTO links VALUES ('replaces', 'd-0002', 0, 'd-0001');
INSERT INTO links VALUES ('why', 'd-0010', 0, 'd-0002');
INSERT INTO links VALUES ('refs', 'd-0002', 0, 'src/train/land.rs');
INSERT INTO chunks VALUES (1, 1, 'short', NULL, 'A person deploys by hand.', 6);
INSERT INTO chunks VALUES (2, 1, 'short', NULL, 'First text.', 3);
INSERT INTO chunks VALUES (3, 1, 'short', NULL, 'The train deploys what landed.', 7);
INSERT INTO chunks VALUES (3, 2, 'section', 'Why', 'Hands were kept busy.', 5);
INSERT INTO chunks VALUES (4, 1, 'short', NULL, 'The app starts dark.', 5);
INSERT INTO chunks VALUES (4, 2, 'section', NULL, 'More about it.', 4);
INSERT INTO chunks VALUES (5, 1, 'bullet', 'Train', '- Work lands through the train. (decision 2)', 11);
";

/// The search rows of index version 2: one is enough to see that they are made again.
const INDEX_2: &str = "
INSERT INTO meta VALUES ('fts', '2');
INSERT INTO chunks_fts (key, n, title, surface, stems) VALUES
    ('d-0010', 1, 'Dark theme', 'The app starts dark.', 'dark theme the app start dark');
";

/// The export of those rows, in its order and to the byte.
const EXPORT: [(&str, &str); 6] = [
    (
        "areas/ui.md",
        "```toml\nkey = \"ui\"\ntitle = \"Interface\"\nposition = 1\n```\n\nScreens.\n",
    ),
    (
        "areas/train.md",
        "```toml\nkey = \"train\"\ntitle = \"Merge train\"\nposition = 2\npaths = [\"src/train/**\"]\n```\n\nHow work lands.\n",
    ),
    (
        "decisions/d-0001.md",
        "```toml\nkey = \"d-0001\"\nkind = \"decision\"\nnumber = 1\narea = \"train\"\nstate = \"replaced\"\nversion = \"v-a\"\nseq = 1\nauthor = \"agent\"\nhuman = false\nadr = false\ntitle = \"Deploy by hand\"\nreplaced_by = \"d-0002\"\nat = 2026-10-01\n```\n\nA person deploys by hand.\n",
    ),
    (
        "decisions/d-0002.md",
        "```toml\nkey = \"d-0002\"\nkind = \"decision\"\nnumber = 2\narea = \"train\"\nstate = \"active\"\nversion = \"v-c\"\nseq = 2\nbase = \"v-b\"\nauthor = \"person\"\nhuman = true\nadr = true\ntitle = \"The train deploys\"\nreplaces = [\"d-0001\"]\nrefs = [\"src/train/land.rs\"]\nat = 2026-10-03\n```\n\nThe train deploys what landed.\n\n## Why\n\nHands were kept busy.\n",
    ),
    (
        "decisions/d-0010.md",
        "```toml\nkey = \"d-0010\"\nkind = \"decision\"\nnumber = 10\narea = \"ui\"\nstate = \"active\"\nversion = \"v-d\"\nseq = 1\nauthor = \"agent\"\nhuman = false\nadr = false\ntitle = \"Dark theme\"\nshort = \"The app starts dark.\"\nwhy = [\"d-0002\"]\nmood = \"calm\"\nat = 2026-10-04T10:00:00Z\n```\n\nMore about it.\n",
    ),
    (
        "spec/train.md",
        "```toml\nkey = \"spec-train\"\nkind = \"spec\"\narea = \"train\"\nstate = \"active\"\nversion = \"v-e\"\nseq = 1\nauthor = \"agent\"\nhuman = false\nadr = false\ntitle = \"train spec\"\nat = 2026-10-05\n```\n\n# Train\n\n- Work lands through the train. (decision 2)\n",
    ),
];

fn cfg() -> Config {
    Config::parse("").unwrap()
}

fn old_store(path: &Path, schema: u32) {
    let c = Connection::open(path).unwrap();
    c.execute_batch(SCHEMA_1).unwrap();
    if schema == 6 {
        c.execute_batch(SCHEMA_2_TO_6).unwrap();
    }
    c.execute_batch(ROWS).unwrap();
    if schema == 6 {
        c.execute_batch(INDEX_2).unwrap();
    }
    c.pragma_update(None, "user_version", schema).unwrap();
}

/// Every row of the tables that hold the memory itself.
fn rows(path: &Path) -> Vec<String> {
    let c = Connection::open(path).unwrap();
    let mut out = Vec::new();
    for sql in [
        "SELECT id || '|' || key || '|' || kind || '|' || ifnull(number, '-') || '|' || area || '|' || state || '|' || ifnull(replaced_by, '-') FROM records ORDER BY id",
        "SELECT id || '|' || record_id || '|' || vkey || '|' || seq || '|' || ifnull(base, '-') || '|' || author || human || adr || '|' || title || '|' || short || '|' || body || '|' || at || '|' || extra FROM versions ORDER BY id",
        "SELECT kind || '|' || from_key || '|' || pos || '|' || to_key FROM links ORDER BY kind, from_key, pos",
        "SELECT version_id || '|' || n || '|' || kind || '|' || ifnull(heading, '-') || '|' || text || '|' || tokens FROM chunks ORDER BY version_id, n",
        "SELECT key || '|' || title || '|' || position || '|' || paths || '|' || about FROM areas ORDER BY key",
    ] {
        let mut st = c.prepare(sql).unwrap();
        let found = st.query_map([], |r| r.get::<_, String>(0)).unwrap();
        out.extend(found.map(|r| r.unwrap()));
    }
    out
}

fn first(s: &Store, text: &str) -> Option<String> {
    let q = Query {
        text: text.into(),
        ..Query::default()
    };
    s.search(&q).unwrap().first().map(|h| format!("{}#{}", h.key, h.n))
}

fn exported(s: &Store) -> Vec<(String, String)> {
    s.export(&cfg())
        .unwrap()
        .into_iter()
        .map(|f| (f.path, f.text))
        .collect()
}

fn expected() -> Vec<(String, String)> {
    EXPORT.iter().map(|(p, t)| (p.to_string(), t.to_string())).collect()
}

/// The context of an old memory: its spec and decision, once, and the same export after it.
fn the_context_reads(s: &Store) {
    let ask = Ask {
        paths: vec!["src/train/land.rs".into()],
        query: Some("hands busy".into()),
        ..Ask::default()
    };
    let c = s.context(&ask).unwrap();
    let there: Vec<String> = c.pieces.iter().map(|p| format!("{}#{}", p.key, p.n)).collect();
    assert_eq!(there, ["spec-train#1", "d-0002#1", "d-0002#2"]);
    assert_eq!((c.tokens, c.omissions.len()), (count(&c.render()), 0));
    assert_eq!(exported(s), expected());
}

fn an_old_store_opens(schema: u32) {
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("store.db");
    old_store(&path, schema);
    let before = rows(&path);
    let s = Store::open(&path, &cfg()).unwrap();
    assert_eq!(rows(&path), before, "opening changes no record, version, link or chunk");
    assert_eq!(exported(&s), expected());
    let seqs: Vec<(i64, String)> = s
        .versions("d-0002")
        .unwrap()
        .into_iter()
        .map(|v| (v.seq, v.version))
        .collect();
    assert_eq!(seqs, [(1, "v-b".to_string()), (2, "v-c".to_string())]);

    // The index was made again: rows the old one did not have, and what only the new one knows.
    assert_eq!(first(&s, "train deploys").as_deref(), Some("d-0002#1"));
    assert_eq!(first(&s, "keeping hands").as_deref(), Some("d-0002#2"));
    assert_eq!(first(&s, "тёмная тема").as_deref(), Some("d-0010#1"));
    assert_eq!(first(&s, "first text"), None, "an earlier version is not searched");
    the_context_reads(&s);
    drop(s);
    assert_eq!(rows(&path), before, "a context writes nothing into the memory");

    // The second opening finds it ready and gives the same.
    let s = Store::open(&path, &cfg()).unwrap();
    assert_eq!(rows(&path), before);
    assert_eq!(first(&s, "тёмная тема").as_deref(), Some("d-0010#1"));
}

#[test]
fn a_store_from_before_search_opens_and_is_indexed() {
    an_old_store_opens(1);
}

#[test]
fn a_store_with_the_old_index_opens_and_is_indexed_again() {
    an_old_store_opens(6);
}

#[test]
fn an_old_export_loads_and_is_written_back_to_the_byte() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("memory");
    for (p, t) in EXPORT {
        std::fs::create_dir_all(root.join(p).parent().unwrap()).unwrap();
        std::fs::write(root.join(p), t).unwrap();
    }
    let mut s = Store::open(&d.path().join("store.db"), &cfg()).unwrap();
    assert!(s.sync(&cfg(), &root).unwrap());
    assert_eq!(exported(&s), expected());
    let files = s.export(&cfg()).unwrap();
    assert_eq!(
        s.write_export(&root, &files).unwrap(),
        Vec::<String>::new(),
        "no file changes"
    );
    the_context_reads(&s);
    assert!(!s.sync(&cfg(), &root).unwrap(), "nothing to load again");
    assert_eq!(first(&s, "тёмная тема").as_deref(), Some("d-0010#1"));
    let on_disk: BTreeMap<String, String> = read_files(&root).unwrap();
    assert_eq!(on_disk, expected().into_iter().collect());
}

#[test]
fn what_is_written_is_found_at_once() {
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("store.db");
    old_store(&path, 6);
    let c = cfg();
    let mut s = Store::open(&path, &c).unwrap();
    let new = |title: &str, body: &str, replaces: &[&str]| New {
        kind: "decision".into(),
        area: Some("ui".into()),
        title: title.into(),
        body: body.into(),
        replaces: replaces.iter().map(|k| k.to_string()).collect(),
        author: "agent".into(),
        at: "2026-12-24".into(),
        ..New::default()
    };
    assert_eq!(first(&s, "звонок"), None);
    let a = s.add(&c, new("A bell icon", "The bell rings.", &[])).unwrap().record;
    assert_eq!(first(&s, "bell").as_deref(), Some("d-0011#1"));
    assert_eq!(first(&s, "звонок").as_deref(), Some("d-0011#1"));

    let e = Edit {
        title: Some("A lamp icon".into()),
        body: Some("The lamp shines.".into()),
        author: "agent".into(),
        at: "2026-12-24".into(),
        ..Edit::default()
    };
    s.edit(&c, &a.key, &a.version, e).unwrap();
    assert_eq!(first(&s, "bell"), None, "the text before the edit is gone from search");
    assert_eq!(first(&s, "лампа").as_deref(), Some("d-0011#1"));

    s.add(&c, new("No icon", "A word stands there.", &["d-0011"])).unwrap();
    assert_eq!(first(&s, "lamp"), None, "a replaced record is not found");
    let all = Query {
        text: "lamp".into(),
        all: true,
        ..Query::default()
    };
    assert_eq!(s.search(&all).unwrap()[0].state, State::Replaced);
    assert_eq!(first(&s, "word stands").as_deref(), Some("d-0012#1"));
}
