//! The schema of a store and its migrations (`PRAGMA user_version`).

use rusqlite_migration::{M, Migrations};

const V1: &str = "
CREATE TABLE meta (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
CREATE TABLE areas (
    key TEXT PRIMARY KEY,
    title TEXT NOT NULL,
    position INTEGER NOT NULL,
    parent TEXT,
    paths TEXT NOT NULL,
    about TEXT NOT NULL
);
CREATE TABLE records (
    id INTEGER PRIMARY KEY,
    key TEXT NOT NULL UNIQUE,
    kind TEXT NOT NULL,
    number INTEGER,
    area TEXT,
    state TEXT NOT NULL,
    replaced_by TEXT
);
CREATE UNIQUE INDEX records_number ON records(kind, number) WHERE number IS NOT NULL;
CREATE TABLE versions (
    id INTEGER PRIMARY KEY,
    record_id INTEGER NOT NULL REFERENCES records(id) ON DELETE CASCADE,
    vkey TEXT NOT NULL,
    seq INTEGER NOT NULL,
    base TEXT,
    author TEXT NOT NULL,
    human INTEGER NOT NULL,
    adr INTEGER NOT NULL,
    title TEXT NOT NULL,
    short TEXT NOT NULL,
    body TEXT NOT NULL,
    at TEXT NOT NULL,
    extra TEXT NOT NULL,
    carrier TEXT,
    UNIQUE (record_id, seq)
);
CREATE TABLE links (
    kind TEXT NOT NULL,
    from_key TEXT NOT NULL,
    pos INTEGER NOT NULL,
    to_key TEXT NOT NULL,
    PRIMARY KEY (kind, from_key, pos)
);
CREATE INDEX links_to ON links(to_key);
CREATE TABLE chunks (
    version_id INTEGER NOT NULL REFERENCES versions(id) ON DELETE CASCADE,
    n INTEGER NOT NULL,
    kind TEXT NOT NULL,
    heading TEXT,
    text TEXT NOT NULL,
    tokens INTEGER NOT NULL,
    PRIMARY KEY (version_id, n)
);
CREATE TABLE files (
    path TEXT PRIMARY KEY,
    hash TEXT NOT NULL
);
";

/// Search over the chunks of current versions (decision 17): the record's title, the
/// chunk's words (typed prefixes) and their English stems. Filled by the store, never by
/// hand: a store made before it is indexed when it is opened.
const V2: &str = "
CREATE VIRTUAL TABLE chunks_fts USING fts5(
    key UNINDEXED,
    n UNINDEXED,
    title,
    surface,
    stems,
    tokenize = 'unicode61 remove_diacritics 2'
);
";

/// The size and modification time of each export file as the store last saw it, so a
/// sync reads only files that changed.
const V3: &str = "
ALTER TABLE files ADD COLUMN size INTEGER NOT NULL DEFAULT -1;
ALTER TABLE files ADD COLUMN mtime INTEGER NOT NULL DEFAULT -1;
";

/// Translations a host keeps for its people (cm): language and text hash to text.
const V4: &str = "
CREATE TABLE translations (
    lang TEXT NOT NULL,
    hash TEXT NOT NULL,
    text TEXT NOT NULL,
    PRIMARY KEY (lang, hash)
);
";

/// Pending versions on carriers (plan-cm, part 2): a version with a carrier is a draft;
/// its links wait in the version row until it lands; a dropped draft stays visible.
const V5: &str = "
ALTER TABLE versions ADD COLUMN links TEXT;
ALTER TABLE versions ADD COLUMN dropped INTEGER NOT NULL DEFAULT 0;
CREATE INDEX versions_carrier ON versions(carrier) WHERE carrier IS NOT NULL;
";

/// The export as a host's main has it (plan-cm): what the host last wrote to main, so a
/// landing returns every file that differs from it, also files changed with no carrier (a
/// lesson, a retire, an area); and export files the host discards at its next landing.
const V6: &str = "
CREATE TABLE landed (
    path TEXT PRIMARY KEY,
    text TEXT NOT NULL
);
CREATE TABLE discards (
    path TEXT PRIMARY KEY
);
";

/// The migrations of a store, oldest first.
pub(crate) fn migrations() -> Migrations<'static> {
    Migrations::new(vec![M::up(V1), M::up(V2), M::up(V3), M::up(V4), M::up(V5), M::up(V6)])
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_migrations_are_valid() {
        super::migrations().validate().unwrap();
    }
}
