//! Context that comes by itself (`lb agent hook`): the choice of [`Store::context_from`] with
//! the weak matches and everything the session has already left out.
//!
//! [`Deliveries`] is a file of its own, next to the store and never in it: it says nothing
//! about the project, is not exported, and can be deleted at any time.
//!
//! A delivery is claimed before it is given and confirmed after it. So two events at once do
//! not bring the same text, and a claim that nobody confirmed ends by itself: the text comes
//! again with the next event.

use std::collections::HashSet;
use std::path::Path;
use std::time::{Duration, Instant};

use rusqlite::{Connection, ErrorCode, OptionalExtension, Params, Transaction, TransactionBehavior, params};
use serde::Serialize;

use super::{Ask, Context, DEFAULT_BUDGET, Fresh, Piece};
use crate::export::hash;
use crate::git::Checkout;
use crate::tokens::count;
use crate::{Error, Result, Store};

const VERSION: i64 = 1;
const SCHEMA: &str = "
DROP TABLE IF EXISTS items;
DROP TABLE IF EXISTS areas;
DROP TABLE IF EXISTS claims;
CREATE TABLE claims (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    project TEXT NOT NULL,
    worktree TEXT NOT NULL,
    session TEXT NOT NULL,
    at INTEGER NOT NULL,
    expires INTEGER
);
CREATE INDEX claims_scope ON claims(session, worktree, project);
CREATE TABLE items (
    claim INTEGER NOT NULL REFERENCES claims(id) ON DELETE CASCADE,
    source TEXT NOT NULL,
    record TEXT NOT NULL,
    chunk INTEGER NOT NULL,
    version TEXT NOT NULL,
    digest TEXT NOT NULL,
    shown INTEGER NOT NULL
);
CREATE INDEX items_claim ON items(claim);
CREATE TABLE areas (
    claim INTEGER NOT NULL REFERENCES claims(id) ON DELETE CASCADE,
    area TEXT NOT NULL
);
CREATE INDEX areas_claim ON areas(claim);
";

/// Whose delivery it is. Two scopes that differ in any field know nothing of each other.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scope {
    pub project: String,
    pub worktree: String,
    pub session: String,
}

/// One moment to give context to a session.
#[derive(Debug, Clone)]
pub struct Occasion<'a> {
    pub scope: &'a Scope,
    /// The budget is that of the whole text, with `lead`.
    pub ask: &'a Ask,
    /// The words before the context; an empty context has none.
    pub lead: &'a str,
    /// The most bytes of the whole text; 0 is no limit.
    pub max_bytes: usize,
    /// Unix time in milliseconds.
    pub now: i64,
    /// How long the claim holds when nobody confirms it, in milliseconds.
    pub hold: i64,
}

/// A chunk a session was given.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DeliveredItem {
    /// The name of the included memory; `None` is this one.
    pub source: Option<String>,
    pub record: String,
    pub chunk: usize,
    /// The version of the record then.
    pub version: String,
}

/// A text to give, claimed for its session until [`Deliveries::confirm`].
#[derive(Debug, Clone)]
pub struct Delivery {
    /// The lead and the context.
    pub text: String,
    /// Tokens of the text.
    pub tokens: usize,
    pub context: Context,
    pub items: Vec<DeliveredItem>,
    claim: i64,
}

/// What sessions were given: a small SQLite file.
pub struct Deliveries {
    conn: Connection,
    /// How long to wait for another process that writes.
    wait: Duration,
}

/// A chunk as a session remembers it. The digest is that of what the agent reads: the text,
/// its headings and the open conflicts of the record. So a new version of a record brings
/// only the chunks that changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Item {
    /// Empty for this memory.
    pub source: String,
    pub record: String,
    chunk: usize,
    version: String,
    digest: String,
}

impl Item {
    pub fn new(source: &str, record: &str, version: String, p: &Piece, mut notices: Vec<String>) -> Item {
        notices.sort();
        let heading = p.heading.as_deref().unwrap_or("");
        let parts = [p.title.as_str(), heading, p.text.as_str(), &notices.join("\n")];
        Item {
            source: source.into(),
            record: record.into(),
            chunk: p.n,
            version,
            digest: hash(&parts.join("\0")),
        }
    }

    fn id(&self) -> (String, String, String) {
        (self.source.clone(), self.record.clone(), self.digest.clone())
    }
}

/// What a session has: confirmed deliveries, and claims that still hold.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Seen {
    shown: HashSet<(String, String, String)>,
    /// Chunks that were left out of a delivery.
    offered: HashSet<(String, String, String)>,
    records: HashSet<(String, String)>,
    areas: HashSet<String>,
}

impl Seen {
    pub fn has_shown(&self, i: &Item) -> bool {
        self.shown.contains(&i.id())
    }

    pub fn covers(&self, area: &str) -> bool {
        self.areas.contains(area)
    }

    /// Whether the session was given or told of a record of this memory.
    pub fn has_met(&self, record: &str) -> bool {
        self.records.contains(&(String::new(), record.into()))
    }

    /// A text of a known record that was not there when the session met the record.
    pub fn is_changed(&self, i: &Item) -> bool {
        self.records.contains(&(i.source.clone(), i.record.clone())) && !self.offered.contains(&i.id())
    }
}

/// Does something again while another process has the file, up to `wait`: a failed try changed
/// nothing. A write takes a millisecond or two, and macOS puts off the timers of a process with
/// a low priority by up to 150 ms, those of SQLite's own wait too. So the first tries only let
/// others run, and the sleep is for a file that somebody really holds.
fn patiently<T>(wait: Duration, mut f: impl FnMut() -> Result<T>) -> Result<T> {
    const AWAKE: Duration = Duration::from_millis(20);
    let begin = Instant::now();
    loop {
        match f() {
            Err(Error::Sql(e)) if is_busy(&e) && begin.elapsed() < wait => {}
            done => return done,
        }
        if begin.elapsed() < AWAKE {
            std::thread::yield_now();
        } else {
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

fn is_busy(e: &rusqlite::Error) -> bool {
    e.sqlite_error_code() == Some(ErrorCode::DatabaseBusy)
}

fn is_broken(e: &rusqlite::Error) -> bool {
    matches!(
        e.sqlite_error_code(),
        Some(ErrorCode::NotADatabase | ErrorCode::DatabaseCorrupt)
    )
}

impl Deliveries {
    /// Opens or makes the file. `wait` is how long to wait for another process that writes. A
    /// file that is damaged is made anew: it only remembers what was said.
    pub fn open(path: &Path, wait: Duration) -> Result<Deliveries> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        match patiently(wait, || Self::connect(path, wait)) {
            Err(Error::Sql(e)) if is_broken(&e) => {
                for end in ["", "-wal", "-shm"] {
                    let mut name = path.as_os_str().to_os_string();
                    name.push(end);
                    std::fs::remove_file(Path::new(&name)).ok();
                }
                patiently(wait, || Self::connect(path, wait))
            }
            other => other,
        }
    }

    /// One in memory, for a host that keeps sessions itself and for tests.
    pub fn in_memory() -> Result<Deliveries> {
        Self::prepare(Connection::open_in_memory()?, Duration::ZERO)
    }

    fn connect(path: &Path, wait: Duration) -> Result<Deliveries> {
        let conn = Connection::open(path)?;
        // The waiting is done here, by `patiently`.
        conn.busy_timeout(Duration::ZERO)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        // A delivery that a power cut forgets comes again.
        conn.pragma_update(None, "synchronous", "OFF")?;
        Self::prepare(conn, wait)
    }

    fn prepare(conn: Connection, wait: Duration) -> Result<Deliveries> {
        conn.pragma_update(None, "foreign_keys", true)?;
        let version = |c: &Connection| c.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0));
        if version(&conn)? != VERSION {
            let tx = Transaction::new_unchecked(&conn, TransactionBehavior::Immediate)?;
            if version(&tx)? != VERSION {
                tx.execute_batch(SCHEMA)?;
                tx.pragma_update(None, "user_version", VERSION)?;
            }
            tx.commit()?;
        }
        Ok(Deliveries { conn, wait })
    }

    fn seen(conn: &Connection, s: &Scope, now: i64) -> Result<Seen> {
        let mut seen = Seen::default();
        let mut st = conn.prepare_cached(
            "SELECT i.source, i.record, i.digest, i.shown FROM claims c JOIN items i ON i.claim = c.id \
             WHERE c.session = ?1 AND c.worktree = ?2 AND c.project = ?3 AND (c.expires IS NULL OR c.expires > ?4)",
        )?;
        let mut rows = st.query(params![s.session, s.worktree, s.project, now])?;
        while let Some(r) = rows.next()? {
            let id: (String, String, String) = (r.get(0)?, r.get(1)?, r.get(2)?);
            seen.records.insert((id.0.clone(), id.1.clone()));
            let list = if r.get(3)? { &mut seen.shown } else { &mut seen.offered };
            list.insert(id);
        }
        let mut st = conn.prepare_cached(
            "SELECT a.area FROM claims c JOIN areas a ON a.claim = c.id \
             WHERE c.session = ?1 AND c.worktree = ?2 AND c.project = ?3 AND (c.expires IS NULL OR c.expires > ?4)",
        )?;
        let rows = st.query_map(params![s.session, s.worktree, s.project, now], |r| r.get(0))?;
        seen.areas = rows.collect::<rusqlite::Result<_>>()?;
        Ok(seen)
    }

    /// Claims a choice that was made with `seen`; `None` when the session got something since.
    fn claim(&mut self, o: &Occasion, f: &Fresh, seen: &Seen) -> Result<Option<i64>> {
        patiently(self.wait, || self.try_claim(o, f, seen))
    }

    fn try_claim(&self, o: &Occasion, f: &Fresh, seen: &Seen) -> Result<Option<i64>> {
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        if Self::seen(&tx, o.scope, o.now)? != *seen {
            return Ok(None);
        }
        tx.execute(
            "INSERT INTO claims (project, worktree, session, at, expires) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                o.scope.project,
                o.scope.worktree,
                o.scope.session,
                o.now,
                o.now + o.hold
            ],
        )?;
        let id = tx.last_insert_rowid();
        {
            let mut st = tx.prepare_cached(
                "INSERT INTO items (claim, source, record, chunk, version, digest, shown) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            )?;
            let all = f.shown.iter().map(|i| (i, true));
            for (i, shown) in all.chain(f.offered.iter().map(|i| (i, false))) {
                st.execute(params![
                    id,
                    i.source,
                    i.record,
                    i.chunk as i64,
                    i.version,
                    i.digest,
                    shown
                ])?;
            }
            let mut st = tx.prepare_cached("INSERT INTO areas (claim, area) VALUES (?1, ?2)")?;
            for a in &f.covered {
                st.execute(params![id, a])?;
            }
        }
        tx.commit()?;
        Ok(Some(id))
    }

    /// One statement, a transaction of its own.
    fn change(&self, sql: &str, params: impl Params + Clone) -> Result<()> {
        patiently(self.wait, || {
            self.conn.execute(sql, params.clone())?;
            Ok(())
        })
    }

    /// The text reached the session: it does not come again there.
    pub fn confirm(&mut self, d: &Delivery) -> Result<()> {
        self.change("UPDATE claims SET expires = NULL WHERE id = ?1", [d.claim])
    }

    /// The text did not reach the session: the next event may bring it.
    pub fn release(&mut self, d: &Delivery) -> Result<()> {
        self.change("DELETE FROM claims WHERE id = ?1", [d.claim])
    }

    /// The session lost what it was given, as after a clear or a compaction.
    pub fn forget(&mut self, s: &Scope) -> Result<()> {
        self.change(
            "DELETE FROM claims WHERE session = ?1 AND worktree = ?2 AND project = ?3",
            [&s.session, &s.worktree, &s.project],
        )
    }

    /// Drops what was given before a time, in Unix milliseconds.
    pub fn prune(&mut self, before: i64) -> Result<()> {
        let old = "SELECT 1 FROM claims WHERE at < ?1 LIMIT 1";
        if self.conn.query_row(old, [before], |_| Ok(())).optional()?.is_some() {
            self.change("DELETE FROM claims WHERE at < ?1", [before])?;
        }
        Ok(())
    }

    /// The confirmed deliveries of a session, in their order.
    pub fn delivered(&self, s: &Scope) -> Result<Vec<DeliveredItem>> {
        let mut st = self.conn.prepare_cached(
            "SELECT i.source, i.record, i.chunk, i.version FROM claims c JOIN items i ON i.claim = c.id \
             WHERE c.session = ?1 AND c.worktree = ?2 AND c.project = ?3 AND c.expires IS NULL AND i.shown \
             ORDER BY i.rowid",
        )?;
        let rows = st.query_map(params![s.session, s.worktree, s.project], |r| {
            Ok(DeliveredItem {
                source: Some(r.get(0)?).filter(|s: &String| !s.is_empty()),
                record: r.get(1)?,
                chunk: r.get::<_, i64>(2)? as usize,
                version: r.get(3)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}

/// How often a choice is made again because another event of the session came first.
const TRIES: usize = 4;

impl Store {
    /// The context a session does not have yet, for somebody who did not ask for it: the
    /// choice of [`Store::context_from`] without weak matches and without what `state` says
    /// the session was given. After the first delivery of an area only decisions that link to
    /// the paths themselves and changed records come from it.
    ///
    /// `None` when there is nothing to say. Give the text, then call [`Deliveries::confirm`];
    /// when it cannot be given, [`Deliveries::release`].
    pub fn deliver(
        &self,
        state: &mut Deliveries,
        o: &Occasion,
        others: &[(&str, &Store)],
        co: Option<&Checkout>,
        folder: &str,
    ) -> Result<Option<Delivery>> {
        for _ in 0..TRIES {
            let seen = patiently(state.wait, || Deliveries::seen(&state.conn, o.scope, o.now))?;
            let Some((fresh, text, tokens)) = self.within(o, others, co, folder, &seen)? else {
                return Ok(None);
            };
            if let Some(claim) = state.claim(o, &fresh, &seen)? {
                let items = fresh.shown.iter().map(|i| DeliveredItem {
                    source: Some(i.source.clone()).filter(|s| !s.is_empty()),
                    record: i.record.clone(),
                    chunk: i.chunk,
                    version: i.version.clone(),
                });
                return Ok(Some(Delivery {
                    items: items.collect(),
                    text,
                    tokens,
                    context: fresh.context,
                    claim,
                }));
            }
        }
        Ok(None)
    }

    /// A choice whose whole text, with the lead, is inside the budget and the bytes.
    fn within(
        &self,
        o: &Occasion,
        others: &[(&str, &Store)],
        co: Option<&Checkout>,
        folder: &str,
        seen: &Seen,
    ) -> Result<Option<(Fresh, String, usize)>> {
        let budget = if o.ask.budget == 0 {
            DEFAULT_BUDGET
        } else {
            o.ask.budget
        };
        let mut ask = o.ask.clone();
        ask.budget = budget;
        // Counted only when there is something to say: the first count loads the tokenizer.
        let mut lead = None;
        loop {
            let fresh = match self.choose(&ask, others, co, folder, Some(seen)) {
                Err(Error::Budget { minimum, .. }) => {
                    let minimum = minimum + lead.unwrap_or_else(|| count(o.lead));
                    return Err(Error::Budget { budget, minimum });
                }
                other => other?,
            };
            // Names of chunks alone are no reason to speak.
            let Some(fresh) = fresh.filter(|f| !f.context.pieces.is_empty()) else {
                return Ok(None);
            };
            let text = format!("{}{}", o.lead, fresh.context.render());
            let tokens = count(&text);
            let long = o.max_bytes > 0 && text.len() > o.max_bytes;
            if tokens <= budget && !long {
                return Ok(Some((fresh, text, tokens)));
            }
            let lead = *lead.get_or_insert_with(|| count(o.lead));
            let used = fresh.context.tokens;
            let room = if long {
                let share = o.max_bytes.saturating_sub(o.lead.len()) as f64 / fresh.context.render().len() as f64;
                (used as f64 * share.min(0.98)) as usize
            } else {
                ask.budget.min(used).saturating_sub((tokens - budget).max(1))
            };
            ask.budget = room.min(budget.saturating_sub(lead)).min(ask.budget - 1).max(1);
        }
    }
}
