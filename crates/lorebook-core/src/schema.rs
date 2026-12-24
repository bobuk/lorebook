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

/// The links of records and areas to code, ready to be asked both ways (see `refs`). All of
/// it is made from the records, the areas and git, and can be made again: `ref_links` has
/// one row per ref or area path, `ref_members` the linked files that moved or went away,
/// `ref_paths` the files of the checkout, `ref_commits` and `ref_blobs` what git said about
/// commits and export files, which never changes.
const V7: &str = "
CREATE TABLE ref_links (
    id INTEGER PRIMARY KEY,
    owner TEXT NOT NULL,
    pos INTEGER NOT NULL,
    expr TEXT NOT NULL,
    mask INTEGER NOT NULL,
    folder TEXT NOT NULL,
    state TEXT,
    moved INTEGER NOT NULL DEFAULT 0,
    reason TEXT,
    UNIQUE (owner, pos)
);
CREATE INDEX ref_links_folder ON ref_links(mask, folder);
CREATE INDEX ref_links_new ON ref_links(id) WHERE state IS NULL;
CREATE TABLE ref_members (
    link INTEGER NOT NULL REFERENCES ref_links(id) ON DELETE CASCADE,
    path TEXT,
    was TEXT NOT NULL,
    detail TEXT NOT NULL
);
CREATE INDEX ref_members_link ON ref_members(link);
CREATE INDEX ref_members_path ON ref_members(path) WHERE path IS NOT NULL;
CREATE INDEX ref_members_was ON ref_members(was);
CREATE TABLE ref_paths (path TEXT PRIMARY KEY) WITHOUT ROWID;
CREATE TABLE ref_commits (id TEXT PRIMARY KEY, events TEXT NOT NULL);
CREATE TABLE ref_blobs (id TEXT PRIMARY KEY, links TEXT NOT NULL);
CREATE INDEX records_area ON records(area);
";

/// What agents did with records (see `usage`). No row belongs to a record by a foreign key: a
/// rebuild from the export deletes and makes the records anew, and the observations stay.
const V8: &str = "
CREATE TABLE usage (
    run TEXT NOT NULL,
    key TEXT NOT NULL,
    version TEXT NOT NULL,
    signal TEXT NOT NULL,
    at INTEGER NOT NULL,
    source TEXT NOT NULL,
    form TEXT,
    note TEXT NOT NULL,
    PRIMARY KEY (run, key, version, signal)
) WITHOUT ROWID;
CREATE INDEX usage_key ON usage(key, version);
CREATE TABLE usage_runs (
    run TEXT PRIMARY KEY,
    role TEXT NOT NULL,
    agent INTEGER NOT NULL,
    at INTEGER NOT NULL
) WITHOUT ROWID;
";

/// The migrations of a store, oldest first.
pub(crate) fn migrations() -> Migrations<'static> {
    Migrations::new(vec![
        M::up(V1),
        M::up(V2),
        M::up(V3),
        M::up(V4),
        M::up(V5),
        M::up(V6),
        M::up(V7),
        M::up(V8),
    ])
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_migrations_are_valid() {
        super::migrations().validate().unwrap();
    }
}
