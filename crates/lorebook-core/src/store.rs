//! The store (decision 14): one SQLite file, the truth of the memory. Each record has its
//! versions; the current one is cut into chunks. Links are kept for the current version.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OpenFlags, OptionalExtension, Transaction, TransactionBehavior, params};
use serde::Serialize;

use crate::chunk::{Chunk, ChunkKind, cut};
use crate::config::{Config, slug};
use crate::conflict::{CONFLICT, is_link, refuse_link};
use crate::document_import::is_provenance;
use crate::model::{Area, Record, State, check_links};
use crate::stems::Stems;
use crate::validate::validate;
use crate::{Error, Result};

/// An export file as the store saw it: its hash, size and modification time (ns).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileState {
    pub hash: String,
    pub size: i64,
    pub mtime: i64,
}

/// One memory store.
pub struct Store {
    pub(crate) conn: Connection,
    pub(crate) ix: Ix,
    /// The file of [`Store::lock`]; a store in memory or one that is only read has none.
    pub(crate) lock: Option<PathBuf>,
}

/// How versions are indexed: the chunk size and the language of non-ASCII words.
#[derive(Debug, Clone)]
pub(crate) struct Ix {
    pub(crate) limit: usize,
    pub(crate) lang: Option<String>,
}

/// Which records to list.
#[derive(Debug, Clone, Default)]
pub struct Filter {
    pub kind: Option<String>,
    pub area: Option<String>,
    /// Replaced records too.
    pub all: bool,
}

/// A new record.
#[derive(Debug, Clone, Default)]
pub struct New {
    /// Fields of the kind (a lesson's cue).
    pub extra: toml::Table,
    pub kind: String,
    pub area: Option<String>,
    pub title: String,
    pub short: String,
    pub body: String,
    /// For kinds keyed by slug; from the title when missing.
    pub slug: Option<String>,
    pub replaces: Vec<String>,
    pub why: Vec<String>,
    pub refs: Vec<String>,
    pub adr: bool,
    pub author: String,
    pub human: bool,
    /// YYYY-MM-DD.
    pub at: String,
}

/// A change of a record; a field left `None` stays as it is.
#[derive(Debug, Clone, Default)]
pub struct Edit {
    /// Fields of the kind (a lesson's cue), all of them.
    pub extra: Option<toml::Table>,
    pub title: Option<String>,
    pub short: Option<String>,
    pub body: Option<String>,
    pub area: Option<String>,
    pub why: Option<Vec<String>>,
    pub refs: Option<Vec<String>>,
    pub adr: Option<bool>,
    pub author: String,
    pub human: bool,
    pub at: String,
}

/// What a write did: the record and the keys whose export files changed.
#[derive(Debug, Clone, Serialize)]
pub struct Change {
    pub record: Record,
    pub touched: Vec<String>,
}

/// A record that links to another one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Backlink {
    pub kind: String,
    pub from: String,
}

/// The version of the search rows; a store with another one is indexed again when opened.
/// 3: Cyrillic words take Russian stems without a setting, ё counts as е.
const FTS_VERSION: &str = "3";

/// The searchable title of a record: its title and the text of the fields of its kind
/// (a lesson's cue, for one).
pub(crate) fn search_title(r: &Record) -> String {
    fn text(v: &toml::Value, out: &mut Vec<String>) {
        match v {
            toml::Value::String(s) => out.push(s.clone()),
            toml::Value::Array(a) => a.iter().for_each(|x| text(x, out)),
            _ => {}
        }
    }
    let mut parts = vec![r.title.clone()];
    // Where an imported record came from is not what it is about.
    for (_, v) in r.extra.iter().filter(|(k, _)| !is_provenance(k)) {
        text(v, &mut parts);
    }
    parts.join(" · ")
}

const CURRENT: &str = "SELECT r.key, r.kind, r.number, r.area, r.state, r.replaced_by, v.id, v.vkey, v.seq, \
    v.base, v.author, v.human, v.adr, v.title, v.short, v.body, v.at, v.extra \
    FROM records r JOIN versions v ON v.record_id = r.id \
    AND v.seq = (SELECT MAX(seq) FROM versions WHERE record_id = r.id AND carrier IS NULL)";

fn row_record(row: &rusqlite::Row) -> rusqlite::Result<(Record, i64)> {
    let state: String = row.get(4)?;
    let extra: String = row.get(17)?;
    Ok((
        Record {
            key: row.get(0)?,
            kind: row.get(1)?,
            number: row.get(2)?,
            area: row.get(3)?,
            state: State::parse(&state).unwrap_or(State::Active),
            replaced_by: row.get(5)?,
            version: row.get(7)?,
            seq: row.get(8)?,
            base: row.get(9)?,
            author: row.get(10)?,
            human: row.get(11)?,
            adr: row.get(12)?,
            title: row.get(13)?,
            short: row.get(14)?,
            body: row.get(15)?,
            at: row.get(16)?,
            extra: toml::from_str(&extra).unwrap_or_default(),
            replaces: Vec::new(),
            why: Vec::new(),
            refs: Vec::new(),
        },
        row.get(6)?,
    ))
}

impl Store {
    /// Opens (or makes) the store at a path.
    pub fn open(path: &Path, cfg: &Config) -> Result<Store> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let lock = path.with_extension("lock");
        let conn = Connection::open(path)?;
        // Only one process makes a new store or brings an older one up to date.
        let _held = match crate::schema::migrations().pending_migrations(&conn)? {
            0 => None,
            _ => Some(crate::lock::hold(Some(&lock))?),
        };
        conn.pragma_update(None, "journal_mode", "WAL")?;
        let mut s = Self::init(conn, cfg)?;
        s.lock = Some(lock);
        Ok(s)
    }

    /// The records of a store file, read without changing the file or anything next to it: no
    /// migration, no index, no new `-wal` file. The records are as the store last had them;
    /// the export may be newer.
    pub fn peek(path: &Path, cfg: &Config) -> Result<Store> {
        let mut name = path.as_os_str().to_os_string();
        name.push("-wal");
        // Without a log nobody writes now and SQLite can take the file as it is; with one it
        // has to read the log too, and its index file is there already.
        let still = std::fs::metadata(Path::new(&name)).map_or(true, |m| m.len() == 0);
        let mut uri = String::from("file:");
        for &b in path.as_os_str().as_encoded_bytes() {
            match b {
                b'?' | b'#' | b'%' | 0x80.. => uri.push_str(&format!("%{b:02X}")),
                _ => uri.push(b as char),
            }
        }
        uri.push_str(if still { "?immutable=1" } else { "?mode=ro" });
        let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let conn = Connection::open_with_flags(uri, flags)?;
        conn.busy_timeout(std::time::Duration::from_secs(10))?;
        Ok(Store {
            lock: None,
            conn,
            ix: Ix {
                limit: cfg.tokens.chunk,
                lang: cfg.search.language.clone(),
            },
        })
    }

    /// A store in memory, for tests and checks.
    pub fn in_memory(cfg: &Config) -> Result<Store> {
        Self::init(Connection::open_in_memory()?, cfg)
    }

    /// A write transaction that takes the store's write lock at once (IMMEDIATE), before
    /// anything is read: a writer that reads, checks and then writes (the next number, a base
    /// version) sees no other writer's change in between, and a second process waits for the
    /// lock (the busy timeout) instead of failing on its own stale snapshot.
    pub(crate) fn write(&self) -> Result<Transaction<'_>> {
        Ok(Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?)
    }

    fn init(mut conn: Connection, cfg: &Config) -> Result<Store> {
        conn.busy_timeout(std::time::Duration::from_secs(10))?;
        conn.pragma_update(None, "foreign_keys", true)?;
        crate::schema::migrations().to_latest(&mut conn)?;
        let mut s = Store {
            lock: None,
            conn,
            ix: Ix {
                limit: cfg.tokens.chunk,
                lang: cfg.search.language.clone(),
            },
        };
        let indexed: Option<String> = s
            .conn
            .query_row("SELECT value FROM meta WHERE key = 'fts'", [], |r| r.get(0))
            .optional()?;
        if indexed.as_deref() != Some(s.fts_mark().as_str()) {
            s.reindex()?;
        }
        s.index_all_links()?;
        Ok(s)
    }

    /// Fills the search rows from the chunks of every current version.
    /// What the search rows were made with: the index version and the language.
    fn fts_mark(&self) -> String {
        match &self.ix.lang {
            Some(l) => format!("{FTS_VERSION}:{l}"),
            None => FTS_VERSION.to_string(),
        }
    }

    fn reindex(&mut self) -> Result<()> {
        let recs = self.records(&Filter {
            all: true,
            ..Filter::default()
        })?;
        let mut rows = Vec::new();
        for r in recs {
            let chunks = self.chunks(&r.key)?;
            rows.push((r.key.clone(), search_title(&r), chunks));
        }
        let stems = Stems::new(self.ix.lang.as_deref());
        let mark = self.fts_mark();
        let tx = self.write()?;
        tx.execute("DELETE FROM chunks_fts", [])?;
        for (key, title, chunks) in &rows {
            Self::index(&tx, key, title, chunks, &stems)?;
        }
        tx.execute("INSERT OR REPLACE INTO meta (key, value) VALUES ('fts', ?1)", [mark])?;
        tx.commit()?;
        Ok(())
    }

    // ---- reading ----

    pub fn areas(&self) -> Result<Vec<Area>> {
        let mut st = self
            .conn
            .prepare("SELECT key, title, position, parent, paths, about FROM areas ORDER BY position, key")?;
        let rows = st.query_map([], |r| {
            let paths: String = r.get(4)?;
            Ok(Area {
                key: r.get(0)?,
                title: r.get(1)?,
                position: r.get(2)?,
                parent: r.get(3)?,
                paths: serde_json::from_str(&paths).unwrap_or_default(),
                about: r.get(5)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn area(&self, key: &str) -> Result<Area> {
        self.areas()?
            .into_iter()
            .find(|a| a.key == key)
            .ok_or_else(|| Error::NotFound(key.into()))
    }

    fn links_of(&self, key: &str, kind: &str) -> Result<Vec<String>> {
        let mut st = self
            .conn
            .prepare_cached("SELECT to_key FROM links WHERE from_key = ?1 AND kind = ?2 ORDER BY pos")?;
        let rows = st.query_map(params![key, kind], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    fn fill(&self, mut r: Record) -> Result<Record> {
        r.replaces = self.links_of(&r.key, "replaces")?;
        r.why = self.links_of(&r.key, "why")?;
        r.refs = self.links_of(&r.key, "refs")?;
        Ok(r)
    }

    /// The current versions of the records, in key order.
    pub fn records(&self, f: &Filter) -> Result<Vec<Record>> {
        let sql = format!(
            "{CURRENT} WHERE (?1 IS NULL OR r.kind = ?1) AND (?2 IS NULL OR r.area = ?2) \
             AND (?3 OR r.state = 'active') ORDER BY r.kind, r.number, r.key"
        );
        let mut st = self.conn.prepare(&sql)?;
        let rows = st.query_map(params![f.kind, f.area, f.all], row_record)?;
        let recs: Vec<(Record, i64)> = rows.collect::<rusqlite::Result<_>>()?;
        recs.into_iter().map(|(r, _)| self.fill(r)).collect()
    }

    pub(crate) fn current(&self, key: &str) -> Result<Option<(Record, i64)>> {
        let sql = format!("{CURRENT} WHERE r.key = ?1");
        Ok(self.conn.query_row(&sql, [key], row_record).optional()?)
    }

    /// The current version of one record.
    pub fn record(&self, key: &str) -> Result<Record> {
        match self.current(key)? {
            Some((r, _)) => self.fill(r),
            None => Err(Error::NotFound(key.into())),
        }
    }

    /// The chunks of the current version of a record.
    pub fn chunks(&self, key: &str) -> Result<Vec<Chunk>> {
        let (_, vid) = self.current(key)?.ok_or_else(|| Error::NotFound(key.into()))?;
        let mut st = self
            .conn
            .prepare_cached("SELECT n, kind, heading, text, tokens FROM chunks WHERE version_id = ?1 ORDER BY n")?;
        let rows = st.query_map([vid], |r| {
            let kind: String = r.get(1)?;
            let n: i64 = r.get(0)?;
            let tokens: i64 = r.get(4)?;
            Ok(Chunk {
                n: n as usize,
                kind: ChunkKind::parse(&kind).unwrap_or(ChunkKind::Section),
                heading: r.get(2)?,
                text: r.get(3)?,
                tokens: tokens as usize,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The records that link to a key.
    pub fn backlinks(&self, key: &str) -> Result<Vec<Backlink>> {
        let mut st = self.conn.prepare_cached(
            "SELECT kind, from_key FROM links WHERE to_key = ?1 AND kind != 'refs' ORDER BY from_key, kind",
        )?;
        let rows = st.query_map([key], |r| {
            Ok(Backlink {
                kind: r.get(0)?,
                from: r.get(1)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    fn next_number(&self, kind: &str) -> Result<i64> {
        let max: Option<i64> = self
            .conn
            .query_row("SELECT MAX(number) FROM records WHERE kind = ?1", [kind], |r| r.get(0))?;
        Ok(max.unwrap_or(0).max(self.number_floor(kind)?) + 1)
    }

    // ---- writing ----

    pub(crate) fn insert_version(tx: &Transaction, ix: &Ix, r: &Record, carrier: Option<&str>) -> Result<()> {
        let rid: Option<i64> = tx
            .query_row("SELECT id FROM records WHERE key = ?1", [&r.key], |row| row.get(0))
            .optional()?;
        let known = rid.is_some();
        let rid = match rid {
            Some(id) => {
                tx.execute(
                    "UPDATE records SET kind = ?2, number = ?3, area = ?4, state = ?5, replaced_by = ?6 WHERE id = ?1",
                    params![id, r.kind, r.number, r.area, r.state.as_str(), r.replaced_by],
                )?;
                id
            }
            None => {
                tx.execute(
                    "INSERT INTO records (key, kind, number, area, state, replaced_by) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![r.key, r.kind, r.number, r.area, r.state.as_str(), r.replaced_by],
                )?;
                tx.last_insert_rowid()
            }
        };
        let extra = toml::to_string(&r.extra).unwrap_or_default();
        tx.execute(
            "INSERT INTO versions (record_id, vkey, seq, base, author, human, adr, title, short, body, at, extra, carrier) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
            params![
                rid, r.version, r.seq, r.base, r.author, r.human, r.adr, r.title, r.short, r.body, r.at, extra, carrier
            ],
        )?;
        let vid = tx.last_insert_rowid();
        tx.execute("DELETE FROM links WHERE from_key = ?1", [&r.key])?;
        for (kind, items) in [("replaces", &r.replaces), ("why", &r.why), ("refs", &r.refs)] {
            for (pos, to) in items.iter().enumerate() {
                tx.execute(
                    "INSERT INTO links (kind, from_key, pos, to_key) VALUES (?1, ?2, ?3, ?4)",
                    params![kind, r.key, pos as i64, to],
                )?;
            }
        }
        crate::refs::index_links(tx, &r.key, &r.refs)?;
        // A conflict is shown next to its sides, never found by itself.
        let chunks = if is_link(r) { Vec::new() } else { cut(r, ix.limit) };
        for c in &chunks {
            tx.execute(
                "INSERT INTO chunks (version_id, n, kind, heading, text, tokens) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![vid, c.n as i64, c.kind.as_str(), c.heading, c.text, c.tokens as i64],
            )?;
        }
        // Finding the rows of a key reads the whole search table: a new record has none.
        if known {
            tx.execute("DELETE FROM chunks_fts WHERE key = ?1", [&r.key])?;
        }
        Self::index(tx, &r.key, &search_title(r), &chunks, &Stems::new(ix.lang.as_deref()))?;
        Ok(())
    }

    /// Adds the search rows of a record: one per chunk of its current version. Its old rows
    /// are gone already.
    fn index(tx: &Transaction, key: &str, title: &str, chunks: &[Chunk], stems: &Stems) -> Result<()> {
        // The stems column holds the title's stems, then the chunk's, one for each word: search
        // tells the two apart by the number of words of the title.
        let title_stems = stems.text(title);
        for c in chunks {
            let text = match &c.heading {
                Some(h) => format!("{h}\n{}", c.text),
                None => c.text.clone(),
            };
            tx.execute(
                "INSERT INTO chunks_fts (key, n, title, surface, stems) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![
                    key,
                    c.n as i64,
                    title,
                    text,
                    format!("{title_stems} {}", stems.text(&text))
                ],
            )?;
        }
        Ok(())
    }

    pub(crate) fn insert_area(tx: &Transaction, a: &Area) -> Result<()> {
        tx.execute(
            "INSERT OR REPLACE INTO areas (key, title, position, parent, paths, about) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                a.key,
                a.title,
                a.position,
                a.parent,
                serde_json::to_string(&a.paths).unwrap_or_default(),
                a.about
            ],
        )?;
        crate::refs::index_links(tx, &format!("area:{}", a.key), &a.paths)
    }

    /// Checks a whole memory as it would be after a write; the write is refused on a fatal problem.
    pub(crate) fn check_after(&self, cfg: &Config, areas: &[Area], records: &[Record]) -> Result<()> {
        let fatal: Vec<String> = validate(cfg, areas, records)
            .into_iter()
            .filter(|p| p.fatal)
            .map(|p| p.message)
            .collect();
        if fatal.is_empty() {
            Ok(())
        } else if fatal.len() > 5 {
            Err(Error::Rule(format!(
                "{}; and {} more problems (lb check lists them)",
                fatal[..5].join("; "),
                fatal.len() - 5
            )))
        } else {
            Err(Error::Rule(fatal.join("; ")))
        }
    }

    /// Adds an area; the key must be new.
    pub fn add_area(&mut self, a: Area) -> Result<()> {
        if self.area(&a.key).is_ok() {
            return Err(Error::Rule(format!(
                "the area {} exists: change it with lb area set",
                a.key
            )));
        }
        self.put_area(a)
    }

    /// Writes an area, new or changed.
    pub fn put_area(&mut self, a: Area) -> Result<()> {
        let tx = self.write()?;
        self.put_area_in(&tx, &a)?;
        tx.commit()?;
        Ok(())
    }

    /// [`Store::put_area`] inside a write transaction of the caller.
    pub(crate) fn put_area_in(&self, tx: &Transaction, a: &Area) -> Result<()> {
        if a.key.is_empty() || !a.key.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
            return Err(Error::Rule(format!(
                "«{}» is not an area key: use letters, digits, - and _",
                a.key
            )));
        }
        if let Some(p) = &a.parent
            && (p == &a.key || self.area(p).is_err())
        {
            return Err(Error::Rule(format!("the parent area {p} does not exist")));
        }
        let old = self.area(&a.key).map(|a| a.paths).unwrap_or_default();
        check_links(&a.paths, &old)?;
        Self::insert_area(tx, a)
    }

    /// Adds a record (decisions 4, 16): a decision gets the next number at once; the records
    /// it replaces become replaced.
    pub fn add(&mut self, cfg: &Config, n: New) -> Result<Change> {
        let tx = self.write()?;
        let ch = self.add_in(&tx, cfg, n)?;
        tx.commit()?;
        Ok(ch)
    }

    /// [`Store::add`] inside a write transaction of the caller.
    pub(crate) fn add_in(&self, tx: &Transaction, cfg: &Config, n: New) -> Result<Change> {
        let def = cfg.kind(&n.kind)?;
        if n.kind == CONFLICT && cfg.conflict_kind().is_ok() {
            return Err(Error::Rule(
                "link two records with lb conflict add A B --reason …".into(),
            ));
        }
        let template = def.key_template();
        let (key, number) = match template.var {
            crate::config::Var::Number { .. } => {
                let num = self.next_number(&n.kind)?;
                (template.render(&num.to_string()), Some(num))
            }
            crate::config::Var::Slug => {
                let s = n.slug.clone().unwrap_or_else(|| slug(&n.title));
                if s.is_empty() || s != slug(&s.replace('-', " ")) {
                    return Err(Error::Rule(format!(
                        "«{s}» is not a slug: use lower-case words and hyphens"
                    )));
                }
                (template.render(&s), None)
            }
            crate::config::Var::Area => {
                let area = n
                    .area
                    .clone()
                    .ok_or_else(|| Error::Rule(format!("a {} needs --area", n.kind)))?;
                (template.render(&area), None)
            }
        };
        if self.current(&key)?.is_some() {
            return Err(Error::Rule(format!("{key} exists: change it with lb edit {key}")));
        }
        if n.title.trim().is_empty() {
            return Err(Error::Rule("a record needs a title".into()));
        }
        check_links(&n.refs, &[])?;
        let mut r = Record {
            key: key.clone(),
            kind: n.kind,
            number,
            area: n.area,
            state: State::Active,
            version: String::new(),
            seq: 1,
            base: None,
            author: n.author,
            human: n.human,
            adr: n.adr,
            title: n.title,
            short: n.short,
            replaces: n.replaces,
            replaced_by: None,
            why: n.why,
            refs: n.refs,
            at: n.at,
            body: n.body,
            extra: n.extra,
        };
        r.version = r.content_version();
        let mut touched = vec![key.clone()];
        let mut replaced = Vec::new();
        for old in &r.replaces {
            let mut o = self.record(old)?;
            if o.state == State::Replaced {
                return Err(Error::Rule(format!(
                    "{old} is already replaced by {}",
                    o.replaced_by.as_deref().unwrap_or("another record")
                )));
            }
            o.state = State::Replaced;
            o.replaced_by = Some(key.clone());
            touched.push(old.clone());
            replaced.push(o);
        }
        let mut all = self.records(&Filter {
            all: true,
            ..Filter::default()
        })?;
        all.retain(|x| !r.replaces.contains(&x.key));
        all.extend(replaced.iter().cloned());
        all.push(r.clone());
        self.check_after(cfg, &self.areas()?, &all)?;
        let ix = self.ix.clone();
        for o in &replaced {
            tx.execute(
                "UPDATE records SET state = 'replaced', replaced_by = ?2 WHERE key = ?1",
                params![o.key, key],
            )?;
        }
        Self::insert_version(tx, &ix, &r, None)?;
        Ok(Change { record: r, touched })
    }

    /// Changes a record on its current version `base` (decision 18): a new version, or the
    /// same one when nothing changed.
    pub fn edit(&mut self, cfg: &Config, key: &str, base: &str, e: Edit) -> Result<Change> {
        let tx = self.write()?;
        let ch = self.edit_in(&tx, cfg, key, base, e)?;
        tx.commit()?;
        Ok(ch)
    }

    /// [`Store::edit`] inside a write transaction of the caller.
    pub(crate) fn edit_in(&self, tx: &Transaction, cfg: &Config, key: &str, base: &str, e: Edit) -> Result<Change> {
        let cur = self.record(key)?;
        refuse_link(&cur)?;
        if cur.version != base {
            return Err(Error::Stale {
                key: key.into(),
                base: base.into(),
                current: cur.version,
            });
        }
        let mut r = cur.clone();
        if let Some(t) = e.title {
            r.title = t;
        }
        if let Some(s) = e.short {
            r.short = s;
        }
        if let Some(b) = e.body {
            r.body = b;
        }
        if let Some(a) = e.area {
            if r.kind == "spec" {
                return Err(Error::Rule(
                    "the area of a spec is its key: add a new spec instead".into(),
                ));
            }
            r.area = (!a.is_empty()).then_some(a);
        }
        if let Some(w) = e.why {
            r.why = w;
        }
        if let Some(x) = e.refs {
            check_links(&x, &r.refs)?;
            r.refs = x;
        }
        if let Some(adr) = e.adr {
            r.adr = adr;
        }
        if let Some(x) = e.extra {
            r.extra = x;
        }
        r.version = r.content_version();
        if r.version == cur.version {
            return Ok(Change {
                record: cur,
                touched: vec![],
            });
        }
        r.seq = cur.seq + 1;
        r.base = Some(cur.version.clone());
        r.author = e.author;
        r.human = e.human;
        r.at = e.at;
        let mut all = self.records(&Filter {
            all: true,
            ..Filter::default()
        })?;
        all.retain(|x| x.key != key);
        all.push(r.clone());
        self.check_after(cfg, &self.areas()?, &all)?;
        let ix = self.ix.clone();
        Self::insert_version(tx, &ix, &r, None)?;
        Ok(Change {
            record: r,
            touched: vec![key.into()],
        })
    }

    /// Makes the store anew from a whole memory (decision 14): everything is checked first,
    /// then swapped in one transaction; on a fatal problem the store stays as it was.
    pub fn load(&mut self, cfg: &Config, areas: &[Area], records: &[Record]) -> Result<()> {
        let tx = self.write()?;
        self.load_in(&tx, cfg, areas, records)?;
        tx.commit()?;
        Ok(())
    }

    /// [`Store::load`] inside a write transaction of the caller.
    pub(crate) fn load_in(&self, tx: &Transaction, cfg: &Config, areas: &[Area], records: &[Record]) -> Result<()> {
        // Records of kinds that are never exported stay, and so do the conflicts with them:
        // the export does not carry them.
        let mut kept: Vec<Record> = Vec::new();
        let mut kept_links: Vec<String> = Vec::new();
        for r in self.records(&Filter {
            all: true,
            ..Filter::default()
        })? {
            if is_link(&r) {
                if self.is_exported(cfg, &r)? || records.iter().any(|x| x.key == r.key) {
                    continue;
                }
                kept_links.push(r.key.clone());
            } else if crate::export::exported(cfg, &r.kind) {
                continue;
            }
            kept.push(r);
        }
        let mut all = records.to_vec();
        all.extend(kept.iter().cloned());
        self.check_after(cfg, areas, &all)?;
        let ix = self.ix.clone();
        let unexported: Vec<String> = cfg
            .kinds
            .iter()
            .filter(|(_, d)| !d.export)
            .map(|(k, _)| k.clone())
            .collect();
        // Drafts on carriers are not in the export either: they are put back.
        let drafts = self.take_drafts()?;
        let list = format!(",{},", unexported.join(","));
        tx.execute(
            "DELETE FROM records WHERE instr(?1, ',' || kind || ',') = 0 \
             AND key NOT IN (SELECT value FROM json_each(?2))",
            params![list, serde_json::json!(kept_links).to_string()],
        )?;
        tx.execute("DELETE FROM versions WHERE carrier IS NOT NULL", [])?;
        tx.execute_batch(
            "DELETE FROM links WHERE from_key NOT IN (SELECT key FROM records); \
             DELETE FROM chunks_fts WHERE key NOT IN (SELECT key FROM records); \
             DELETE FROM areas; \
             DELETE FROM ref_links WHERE owner NOT IN (SELECT key FROM records);",
        )?;
        for a in areas {
            Self::insert_area(tx, a)?;
        }
        for r in records {
            Self::insert_version(tx, &ix, r, None)?;
        }
        Self::put_drafts(tx, &drafts)
    }

    /// Takes one record as a file says it (cm's adopt of a file of main): its version,
    /// state and links become the record's current version, on top of its earlier ones.
    /// Refused when the memory would not be valid with it.
    pub fn take(&mut self, cfg: &Config, r: &Record) -> Result<()> {
        let tx = self.write()?;
        let areas = self.areas()?;
        let mut all: Vec<Record> = self
            .records(&Filter {
                all: true,
                ..Filter::default()
            })?
            .into_iter()
            .filter(|x| x.key != r.key)
            .collect();
        all.push(r.clone());
        self.check_after(cfg, &areas, &all)?;
        let next: i64 = tx.query_row(
            "SELECT COALESCE(MAX(v.seq), 0) + 1 FROM versions v JOIN records x ON x.id = v.record_id \
             WHERE x.key = ?1 AND v.carrier IS NULL",
            [&r.key],
            |x| x.get(0),
        )?;
        let mut r = r.clone();
        r.seq = r.seq.max(next);
        let ix = self.ix.clone();
        Self::insert_version(&tx, &ix, &r, None)?;
        tx.commit()?;
        Ok(())
    }

    /// A store in memory that only searches: records go in as they are, without checks and
    /// without numbers (records of other branches may share keys' numbers with this one).
    pub fn scratch(cfg: &Config, areas: &[Area], records: &[Record]) -> Result<Store> {
        let mut s = Store::in_memory(cfg)?;
        let ix = s.ix.clone();
        let tx = s.conn.transaction()?;
        for a in areas {
            Self::insert_area(&tx, a)?;
        }
        for r in records {
            let mut r = r.clone();
            r.number = None;
            Self::insert_version(&tx, &ix, &r, None)?;
        }
        tx.commit()?;
        Ok(s)
    }

    /// The tokens of each record's current version: the sum of its chunks.
    pub fn token_totals(&self) -> Result<BTreeMap<String, usize>> {
        let mut st = self.conn.prepare(
            "SELECT r.key, SUM(c.tokens) FROM records r \
             JOIN versions v ON v.record_id = r.id AND v.seq = (SELECT MAX(seq) FROM versions WHERE record_id = r.id AND carrier IS NULL) \
             JOIN chunks c ON c.version_id = v.id GROUP BY r.key",
        )?;
        let rows = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? as usize)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The export files as the store last wrote or read them.
    pub fn file_states(&self) -> Result<BTreeMap<String, FileState>> {
        let mut st = self.conn.prepare("SELECT path, hash, size, mtime FROM files")?;
        let rows = st.query_map([], |r| {
            Ok((
                r.get(0)?,
                FileState {
                    hash: r.get(1)?,
                    size: r.get(2)?,
                    mtime: r.get(3)?,
                },
            ))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Remembers export files; `replace` forgets every other file.
    pub fn remember_files(&mut self, files: &BTreeMap<String, FileState>, replace: bool) -> Result<()> {
        let tx = self.write()?;
        Self::remember_in(&tx, files, replace)?;
        tx.commit()?;
        Ok(())
    }

    /// [`Store::remember_files`] inside a write transaction of the caller.
    pub(crate) fn remember_in(tx: &Transaction, files: &BTreeMap<String, FileState>, replace: bool) -> Result<()> {
        if replace {
            tx.execute("DELETE FROM files", [])?;
        }
        for (p, f) in files {
            tx.execute(
                "INSERT OR REPLACE INTO files (path, hash, size, mtime) VALUES (?1, ?2, ?3, ?4)",
                params![p, f.hash, f.size, f.mtime],
            )?;
        }
        Ok(())
    }
}
