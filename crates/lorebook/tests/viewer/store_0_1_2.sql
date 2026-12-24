-- The store of lorebook 0.1.2: the SQL that version ran, word for word (see lorebook-core/tests/search_compat.rs).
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
-- The memory: what the export has too, and a note that only the store has (export = false).
INSERT INTO areas VALUES ('train', 'Merge train', 1, NULL, '["src/train/**"]', 'How work lands.');
INSERT INTO records VALUES (1, 'd-0001', 'decision', 1, 'train', 'active', NULL);
INSERT INTO records VALUES (2, 'note-keys', 'note', NULL, 'train', 'active', NULL);
INSERT INTO versions (id, record_id, vkey, seq, base, author, human, adr, title, short, body, at, extra) VALUES
    (1, 1, 'v-a', 1, NULL, 'agent', 0, 0, 'Deploy by hand', '', 'A person deploys by hand.', '2026-10-01', ''),
    (2, 2, 'v-b', 1, NULL, 'agent', 0, 0, 'Spare keys', '', 'The spare keys are in the drawer.', '2026-10-02', '');
INSERT INTO chunks VALUES (1, 1, 'short', NULL, 'A person deploys by hand.', 6);
INSERT INTO chunks VALUES (2, 1, 'short', NULL, 'The spare keys are in the drawer.', 8);
INSERT INTO meta VALUES ('fts', '2');
PRAGMA user_version = 6;
