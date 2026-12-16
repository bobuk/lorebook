//! The export as a host's main has it (plan-cm). A host such as cm keeps the store outside
//! git and writes the export into main only when it lands. Some changes have no carrier: a
//! lesson is active at once, a retire or an area change goes straight to the store. The
//! store keeps the export files main has after the host's last landing, so a landing
//! returns every file that differs from them, and [`Store::waiting`] says that a landing
//! with no carrier is due. Discards are export files the host removes at its next landing
//! (foreign files of main that the person did not take into the store).
//!
//! Tracking starts with [`Store::set_landed`]; a store that never had it (lb's own) lands
//! against the export as it was before the landing, as before.

use std::collections::BTreeMap;

use rusqlite::{OptionalExtension, params};

use crate::Result;
use crate::config::Config;
use crate::store::Store;

const TRACKED: &str = "landed";

impl Store {
    /// The export files main has, by path inside the export: after a load from main's
    /// export, or after the host wrote a landing. Starts the tracking.
    pub fn set_landed(&mut self, files: &BTreeMap<String, String>) -> Result<()> {
        let tx = self.write()?;
        tx.execute("DELETE FROM landed", [])?;
        for (path, text) in files {
            tx.execute("INSERT INTO landed (path, text) VALUES (?1, ?2)", params![path, text])?;
        }
        tx.execute("INSERT OR REPLACE INTO meta (key, value) VALUES (?1, '1')", [TRACKED])?;
        tx.commit()?;
        Ok(())
    }

    /// Whether the store tracks the export main has ([`Store::set_landed`] was called).
    pub fn tracks_landed(&self) -> Result<bool> {
        Ok(self
            .conn
            .query_row("SELECT value FROM meta WHERE key = ?1", [TRACKED], |r| {
                r.get::<_, String>(0)
            })
            .optional()?
            .is_some())
    }

    /// The export files main has, as the store last landed or was told.
    pub fn landed(&self) -> Result<BTreeMap<String, String>> {
        let mut st = self.conn.prepare("SELECT path, text FROM landed ORDER BY path")?;
        let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The export files that differ from what main has: `Some` to write, `None` to
    /// remove (gone from the export, or discarded). Empty when the store does not track.
    pub fn unlanded(&self, cfg: &Config) -> Result<BTreeMap<String, Option<String>>> {
        if !self.tracks_landed()? {
            return Ok(BTreeMap::new());
        }
        let before = self.landed()?;
        let after: BTreeMap<String, String> = self.export(cfg)?.into_iter().map(|f| (f.path, f.text)).collect();
        let mut out = diff(&before, &after);
        for path in self.discards()? {
            out.insert(path, None);
        }
        Ok(out)
    }

    /// Whether a landing is due with no carrier: the export differs from what main has.
    pub fn waiting(&self, cfg: &Config) -> Result<bool> {
        Ok(!self.unlanded(cfg)?.is_empty())
    }

    /// Marks export files of main for removal by the next landing.
    pub fn discard(&mut self, paths: &[String]) -> Result<()> {
        let tx = self.write()?;
        for p in paths {
            tx.execute("INSERT OR IGNORE INTO discards (path) VALUES (?1)", [p])?;
        }
        tx.commit()?;
        Ok(())
    }

    /// The export files waiting for removal, sorted.
    pub fn discards(&self) -> Result<Vec<String>> {
        let mut st = self.conn.prepare("SELECT path FROM discards ORDER BY path")?;
        let rows = st.query_map([], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// After a landing of a tracking store: main has `after`, the discards are done.
    pub(crate) fn landed_now(&mut self, after: &BTreeMap<String, String>) -> Result<()> {
        self.set_landed(after)?;
        self.conn.execute("DELETE FROM discards", [])?;
        Ok(())
    }
}

/// The files to write and remove to go from `before` to `after`.
pub(crate) fn diff(
    before: &BTreeMap<String, String>,
    after: &BTreeMap<String, String>,
) -> BTreeMap<String, Option<String>> {
    let mut out = BTreeMap::new();
    for (path, text) in after {
        if before.get(path) != Some(text) {
            out.insert(path.clone(), Some(text.clone()));
        }
    }
    for path in before.keys().filter(|p| !after.contains_key(*p)) {
        out.insert(path.clone(), None);
    }
    out
}
