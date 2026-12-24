//! What a host program (cm) needs beyond lb's commands (plan-cm, part 1): a number floor,
//! retiring, versions and a journal from the store, and a translation cache.

use rusqlite::{OptionalExtension, params};
use sha2::{Digest, Sha256};

use crate::conflict::refuse_link;
use crate::model::{Record, State};
use crate::store::Store;
use crate::{Error, Result};

impl Store {
    /// New records of a numbered kind get numbers above `floor` too (cm numbers above the
    /// highest number in main). A floor never goes down.
    pub fn set_number_floor(&mut self, kind: &str, floor: i64) -> Result<()> {
        let key = format!("floor:{kind}");
        let now = self.number_floor(kind)?;
        if floor > now {
            self.conn.execute(
                "INSERT OR REPLACE INTO meta (key, value) VALUES (?1, ?2)",
                params![key, floor.to_string()],
            )?;
        }
        Ok(())
    }

    pub fn number_floor(&self, kind: &str) -> Result<i64> {
        let v: Option<String> = self
            .conn
            .query_row(
                "SELECT value FROM meta WHERE key = ?1",
                [format!("floor:{kind}")],
                |r| r.get(0),
            )
            .optional()?;
        Ok(v.and_then(|v| v.parse().ok()).unwrap_or(0))
    }

    /// Retires a record on its current version: replaced, with nothing replacing it (cm
    /// retires lessons this way). A stale base is refused. The open conflicts of the record
    /// close; [`Store::bring_back`] opens them again.
    pub fn retire(&mut self, key: &str, base: &str) -> Result<Record> {
        let tx = self.write()?;
        let r = self.record(key)?;
        refuse_link(&r)?;
        if r.version != base {
            return Err(Error::Stale {
                key: key.into(),
                base: base.into(),
                current: r.version,
            });
        }
        if r.state == State::Replaced {
            return Err(Error::Rule(format!("{key} is replaced already")));
        }
        tx.execute(
            "UPDATE records SET state = 'replaced', replaced_by = NULL WHERE key = ?1",
            [key],
        )?;
        tx.commit()?;
        self.record(key)
    }

    /// Brings a retired record back (cm's Undo of a retire).
    pub fn bring_back(&mut self, key: &str) -> Result<Record> {
        let tx = self.write()?;
        let r = self.record(key)?;
        if r.state == State::Active {
            return Ok(r);
        }
        if let Some(by) = &r.replaced_by {
            return Err(Error::Rule(format!(
                "{key} is replaced by {by}: it cannot come back by itself"
            )));
        }
        tx.execute("UPDATE records SET state = 'active' WHERE key = ?1", [key])?;
        tx.commit()?;
        self.record(key)
    }

    /// Every version of a record the store holds, oldest first (lb history reads git instead).
    pub fn versions(&self, key: &str) -> Result<Vec<Record>> {
        let cur = self.record(key)?;
        let mut st = self.conn.prepare(
            "SELECT v.vkey, v.seq, v.base, v.author, v.human, v.adr, v.title, v.short, v.body, v.at, v.extra \
             FROM versions v JOIN records r ON r.id = v.record_id WHERE r.key = ?1 AND v.carrier IS NULL ORDER BY v.seq",
        )?;
        let rows = st.query_map([key], |row| {
            let extra: String = row.get(10)?;
            let mut r = cur.clone();
            r.version = row.get(0)?;
            r.seq = row.get(1)?;
            r.base = row.get(2)?;
            r.author = row.get(3)?;
            r.human = row.get(4)?;
            r.adr = row.get(5)?;
            r.title = row.get(6)?;
            r.short = row.get(7)?;
            r.body = row.get(8)?;
            r.at = row.get(9)?;
            r.extra = toml::from_str(&extra).unwrap_or_default();
            Ok(r)
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Records newest first, by when their current version was written into the store;
    /// `kind` narrows it, `limit` 0 is all.
    pub fn journal(&self, kind: Option<&str>, limit: usize) -> Result<Vec<Record>> {
        let mut st = self.conn.prepare(
            "SELECT r.key FROM records r JOIN versions v ON v.record_id = r.id \
             AND v.seq = (SELECT MAX(seq) FROM versions WHERE record_id = r.id AND carrier IS NULL) \
             WHERE (?1 IS NULL OR r.kind = ?1) ORDER BY v.id DESC LIMIT ?2",
        )?;
        let lim = if limit == 0 { -1 } else { limit as i64 };
        let keys: Vec<String> = st
            .query_map(params![kind, lim], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        keys.iter().map(|k| self.record(k)).collect()
    }

    /// A cached translation of a text into a language.
    pub fn translation(&self, lang: &str, text: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row(
                "SELECT text FROM translations WHERE lang = ?1 AND hash = ?2",
                params![lang, text_hash(text)],
                |r| r.get(0),
            )
            .optional()?)
    }

    /// Keeps a translation; a cache, so it takes no write lock of the memory.
    pub fn put_translation(&self, lang: &str, text: &str, translated: &str) -> Result<()> {
        self.conn.execute(
            "INSERT OR REPLACE INTO translations (lang, hash, text) VALUES (?1, ?2, ?3)",
            params![lang, text_hash(text), translated],
        )?;
        Ok(())
    }
}

fn text_hash(text: &str) -> String {
    hex::encode(Sha256::digest(text.as_bytes()))
}
