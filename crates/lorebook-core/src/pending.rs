//! Pending versions on carriers (plan-cm, part 2). A host whose work lands in steps (cm: a
//! Ticket landed by the Merge train, or a memory change) writes drafts on a carrier;
//! landing the carrier makes them active, gives new records their numbers and returns the
//! export files to write. lb's own carriers are git branches (decision 39) and do not use
//! this.
//!
//! A draft is a version row with a carrier. It has no chunks and no search rows, and its
//! links wait in the row until it lands, so the record's current version is untouched.

use std::collections::BTreeMap;

use rusqlite::{OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};

use crate::config::{Config, Var, slug};
use crate::conflict::{CONFLICT, refuse_link};
use crate::model::{Record, State, check_links};
use crate::renumber::{Numbered, rewrite_drafts};
use crate::store::{Ix, Store};
use crate::{Error, Result};

/// Which record a proposal changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Subject {
    Existing(String),
    /// A new record. A numbered kind gets the key `new-<slug>` (a decision) or
    /// `new-<kind>-<slug>` until it lands and gets its number.
    New {
        kind: String,
        area: Option<String>,
        slug: String,
    },
    /// A new record of a numbered kind that takes its number now, above the floor and
    /// every number of the kind (cm's `memory add` prints the key at once); its draft lands
    /// under that key. An abandoned draft leaves a gap in the numbers. `number` keeps a
    /// number given before (a host moving its drafts over); it must be free.
    Numbered {
        kind: String,
        area: Option<String>,
        number: Option<i64>,
    },
}

/// One draft to write.
#[derive(Debug, Clone)]
pub struct Proposal {
    pub subject: Subject,
    /// An opaque name of what carries the draft, such as "ticket:42" or "change:7".
    pub carrier: String,
    pub author: String,
    pub human: bool,
    pub adr: bool,
    pub title: String,
    pub short: String,
    pub body: String,
    /// The version the change starts from; refused when it is not the current one.
    pub base: Option<String>,
    pub replaces: Vec<String>,
    pub why: Vec<String>,
    pub refs: Vec<String>,
    /// Fields of the kind (a lesson's cue); an edit keeps the current version's when empty.
    pub extra: toml::Table,
    pub at: String,
}

/// A draft, by record and version. The version names the draft on its carrier as it was
/// proposed, also when a landing of another carrier fixed keys in its text or links; the
/// record gets the hash of its final content when it lands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DraftRef {
    pub record: String,
    pub version: String,
    pub seq: i64,
}

/// What a landing changed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Landing {
    /// Export files to write (`Some`) or remove (`None`), by path inside the export.
    pub files: BTreeMap<String, Option<String>>,
    /// New records: the draft key and the key they got.
    pub keys: Vec<(String, String)>,
    /// The records whose drafts landed.
    pub records: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Links {
    replaces: Vec<String>,
    why: Vec<String>,
    refs: Vec<String>,
}

/// A draft row as it is stored, to carry drafts across a load.
pub(crate) struct Row {
    key: String,
    kind: String,
    area: Option<String>,
    vkey: String,
    base: Option<String>,
    author: String,
    human: bool,
    adr: bool,
    title: String,
    short: String,
    body: String,
    at: String,
    extra: String,
    carrier: String,
    links: Option<String>,
    dropped: bool,
    /// The number a draft took before it lands.
    number: Option<i64>,
}

fn new_key(cfg: &Config, kind: &str, area: Option<&str>, s: &str) -> Result<String> {
    let def = cfg.kind(kind)?;
    let t = def.key_template();
    Ok(match t.var {
        Var::Number { .. } if kind == "decision" => format!("new-{s}"),
        Var::Number { .. } => format!("new-{kind}-{s}"),
        Var::Slug => t.render(s),
        Var::Area => t.render(area.ok_or_else(|| Error::Rule(format!("a {kind} needs its area")))?),
    })
}

const ROW: &str = "SELECT r.key, r.kind, r.area, v.vkey, v.base, v.author, v.human, v.adr, v.title, v.short, \
    v.body, v.at, v.extra, v.carrier, v.links, v.dropped, r.number FROM versions v JOIN records r ON r.id = v.record_id";

fn row(r: &rusqlite::Row) -> rusqlite::Result<Row> {
    Ok(Row {
        key: r.get(0)?,
        kind: r.get(1)?,
        area: r.get(2)?,
        vkey: r.get(3)?,
        base: r.get(4)?,
        author: r.get(5)?,
        human: r.get(6)?,
        adr: r.get(7)?,
        title: r.get(8)?,
        short: r.get(9)?,
        body: r.get(10)?,
        at: r.get(11)?,
        extra: r.get(12)?,
        carrier: r.get(13)?,
        links: r.get(14)?,
        dropped: r.get(15)?,
        number: r.get(16)?,
    })
}

impl Row {
    fn record(&self, seq: i64, number: Option<i64>) -> Record {
        let links: Links = self
            .links
            .as_deref()
            .and_then(|l| serde_json::from_str(l).ok())
            .unwrap_or_default();
        Record {
            key: self.key.clone(),
            kind: self.kind.clone(),
            number,
            area: self.area.clone(),
            state: if self.dropped { State::Dropped } else { State::Pending },
            version: self.vkey.clone(),
            seq,
            base: self.base.clone(),
            author: self.author.clone(),
            human: self.human,
            adr: self.adr,
            title: self.title.clone(),
            short: self.short.clone(),
            replaces: links.replaces,
            replaced_by: None,
            why: links.why,
            refs: links.refs,
            at: self.at.clone(),
            body: self.body.clone(),
            extra: toml::from_str(&self.extra).unwrap_or_default(),
        }
    }
}

fn record_id(tx: &Transaction, key: &str) -> Result<Option<i64>> {
    Ok(tx
        .query_row("SELECT id FROM records WHERE key = ?1", [key], |r| r.get(0))
        .optional()?)
}

/// The live drafts of a carrier in the order they were written: version and record ids.
fn live(tx: &Transaction, carrier: &str) -> Result<Vec<(i64, i64)>> {
    let mut st = tx.prepare("SELECT id, record_id FROM versions WHERE carrier = ?1 AND dropped = 0 ORDER BY id")?;
    let rows = st.query_map([carrier], |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Names the records that got their numbers in the text of every live draft, landing now or
/// later. The version of a draft stays: its host knows it by that.
fn name_numbers(tx: &Transaction, numbered: &[Numbered]) -> Result<()> {
    if numbered.is_empty() {
        return Ok(());
    }
    let texts: Vec<(i64, String, String)> = {
        let mut st = tx.prepare("SELECT id, short, body FROM versions WHERE carrier IS NOT NULL AND dropped = 0")?;
        st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<rusqlite::Result<_>>()?
    };
    for (id, short, body) in texts {
        let new = (rewrite_drafts(&short, numbered), rewrite_drafts(&body, numbered));
        if new != (short, body) {
            tx.execute(
                "UPDATE versions SET short = ?2, body = ?3 WHERE id = ?1",
                params![id, new.0, new.1],
            )?;
        }
    }
    Ok(())
}

impl Store {
    /// Writes a draft on its carrier, or replaces that carrier's draft of the same record.
    pub fn propose(&mut self, cfg: &Config, p: &Proposal) -> Result<DraftRef> {
        let tx = self.write()?;
        if p.carrier.is_empty() {
            return Err(Error::Rule("a draft needs a carrier".into()));
        }
        if p.title.trim().is_empty() {
            return Err(Error::Rule("a record needs a title".into()));
        }
        let (key, kind, area, current) = match &p.subject {
            Subject::Existing(key) => {
                let cur = self.record(key).ok();
                let (kind, area) = match &cur {
                    Some(r) => (r.kind.clone(), r.area.clone()),
                    None => {
                        let d = self.drafts_of(key)?;
                        let d = d.first().ok_or_else(|| Error::NotFound(key.clone()))?;
                        (d.kind.clone(), d.area.clone())
                    }
                };
                (key.clone(), kind, area, cur)
            }
            Subject::New { kind, area, slug: s } => {
                let s = if s.is_empty() { slug(&p.title) } else { s.clone() };
                if let Some(a) = area {
                    self.area(a)?;
                }
                let key = new_key(cfg, kind, area.as_deref(), &s)?;
                let cur = self.record(&key).ok();
                (key, kind.clone(), area.clone(), cur)
            }
            Subject::Numbered { kind, area, number } => {
                if let Some(a) = area {
                    self.area(a)?;
                }
                let def = cfg.kind(kind)?;
                if !def.numbered() {
                    return Err(Error::Rule(format!("a {kind} has no number")));
                }
                let max: Option<i64> =
                    tx.query_row("SELECT MAX(number) FROM records WHERE kind = ?1", [kind], |r| r.get(0))?;
                let n = match number {
                    Some(n) => *n,
                    None => max.unwrap_or(0).max(self.number_floor(kind)?) + 1,
                };
                let key = def.key_template().render(&n.to_string());
                if record_id(&tx, &key)?.is_some() {
                    return Err(Error::Rule(format!("{key} is taken")));
                }
                tx.execute(
                    "INSERT INTO records (key, kind, number, area, state) VALUES (?1, ?2, ?3, ?4, 'active')",
                    params![key, kind, n, area],
                )?;
                (key, kind.clone(), area.clone(), None)
            }
        };
        if let Some(cur) = &current {
            refuse_link(cur)?;
        }
        if kind == CONFLICT && cfg.conflict_kind().is_ok() {
            return Err(Error::Rule("a conflict is written at once, not as a draft".into()));
        }
        if let Some(base) = &p.base {
            let now = current.as_ref().map(|r| r.version.clone()).unwrap_or_default();
            if &now != base {
                return Err(Error::Stale {
                    key,
                    base: base.clone(),
                    current: now,
                });
            }
        }
        for target in p.replaces.iter().chain(&p.why) {
            if *target == key {
                return Err(Error::Rule(format!("{key} cannot link to itself")));
            }
            match self.record(target) {
                Ok(t) => refuse_link(&t)?,
                Err(_) if self.drafts_of(target)?.is_empty() => return Err(Error::NotFound(target.clone())),
                Err(_) => {}
            }
        }
        check_links(&p.refs, current.as_ref().map_or(&[], |r| &r.refs))?;
        let extra = if p.extra.is_empty() {
            current.as_ref().map(|r| r.extra.clone()).unwrap_or_default()
        } else {
            p.extra.clone()
        };
        let mut draft = Record {
            key: key.clone(),
            kind: kind.clone(),
            number: None,
            area: area.clone(),
            state: State::Pending,
            version: String::new(),
            seq: 0,
            base: p.base.clone(),
            author: p.author.clone(),
            human: p.human,
            adr: p.adr,
            title: p.title.clone(),
            short: p.short.clone(),
            replaces: p.replaces.clone(),
            replaced_by: None,
            why: p.why.clone(),
            refs: p.refs.clone(),
            at: p.at.clone(),
            body: p.body.clone(),
            extra,
        };
        draft.version = draft.content_version();
        let links = serde_json::to_string(&Links {
            replaces: draft.replaces.clone(),
            why: draft.why.clone(),
            refs: draft.refs.clone(),
        })
        .unwrap_or_default();
        let rid = match record_id(&tx, &key)? {
            Some(id) => id,
            None => {
                tx.execute(
                    "INSERT INTO records (key, kind, area, state) VALUES (?1, ?2, ?3, 'active')",
                    params![key, kind, area],
                )?;
                tx.last_insert_rowid()
            }
        };
        tx.execute(
            "DELETE FROM versions WHERE record_id = ?1 AND carrier = ?2 AND dropped = 0",
            params![rid, p.carrier],
        )?;
        let seq: i64 = tx.query_row(
            "SELECT COALESCE(MAX(seq), 0) + 1 FROM versions WHERE record_id = ?1",
            [rid],
            |r| r.get(0),
        )?;
        tx.execute(
            "INSERT INTO versions (record_id, vkey, seq, base, author, human, adr, title, short, body, at, extra, carrier, links) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
            params![
                rid,
                draft.version,
                seq,
                draft.base,
                draft.author,
                draft.human,
                draft.adr,
                draft.title,
                draft.short,
                draft.body,
                draft.at,
                toml::to_string(&draft.extra).unwrap_or_default(),
                p.carrier,
                links
            ],
        )?;
        tx.commit()?;
        Ok(DraftRef {
            record: key,
            version: draft.version,
            seq,
        })
    }

    fn rows(&self, filter: &str, arg: &str) -> Result<Vec<Row>> {
        let sql = format!("{ROW} WHERE v.carrier IS NOT NULL AND {filter} ORDER BY v.id");
        let mut st = self.conn.prepare(&sql)?;
        let rows = st.query_map([arg], row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The drafts of a record, oldest first, dropped ones included.
    pub fn drafts_of(&self, key: &str) -> Result<Vec<Record>> {
        Ok(self
            .rows("r.key = ?1", key)?
            .into_iter()
            .map(|r| r.record(0, None))
            .collect())
    }

    /// The live drafts of a carrier.
    pub fn drafts(&self, carrier: &str) -> Result<Vec<DraftRef>> {
        let mut st = self.conn.prepare(
            "SELECT r.key, v.vkey, v.seq FROM versions v JOIN records r ON r.id = v.record_id \
             WHERE v.carrier = ?1 AND v.dropped = 0 ORDER BY r.key",
        )?;
        let rows = st.query_map([carrier], |r| {
            Ok(DraftRef {
                record: r.get(0)?,
                version: r.get(1)?,
                seq: r.get(2)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The carriers with live drafts, optionally those whose name starts with a prefix
    /// (cm lands every pending "change:" with the next Batch).
    pub fn carriers(&self, prefix: &str) -> Result<Vec<String>> {
        let mut st = self.conn.prepare(
            "SELECT DISTINCT carrier FROM versions WHERE carrier IS NOT NULL AND dropped = 0 \
             AND substr(carrier, 1, length(?1)) = ?1 ORDER BY carrier",
        )?;
        let rows = st.query_map([prefix], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The record as people see it: its current version, else its newest live draft.
    pub fn show(&self, key: &str) -> Result<Record> {
        match self.record(key) {
            Ok(r) => Ok(r),
            Err(Error::NotFound(_)) => self
                .drafts_of(key)?
                .into_iter()
                .rev()
                .find(|d| d.state == State::Pending)
                .ok_or_else(|| Error::NotFound(key.into())),
            Err(e) => Err(e),
        }
    }

    /// A carrier closed without landing: its drafts are dropped and stay visible.
    pub fn drop_carrier(&mut self, carrier: &str) -> Result<usize> {
        Ok(self.conn.execute(
            "UPDATE versions SET dropped = 1 WHERE carrier = ?1 AND dropped = 0",
            [carrier],
        )?)
    }

    /// Lands carriers in order: their drafts become current versions, new records of
    /// numbered kinds get numbers above the floor and the store's highest (with their keys
    /// fixed in every link and in the links and the text of every live draft), replaced
    /// records are marked. Returns the export files that changed.
    pub fn land(&mut self, cfg: &Config, carriers: &[String]) -> Result<Landing> {
        let tx = self.write()?;
        // A tracking host lands against what main has, so changes with no carrier land too.
        let tracks = self.tracks_landed()?;
        let before = if tracks { self.landed()? } else { self.export_map(cfg)? };
        let discards = if tracks { self.discards()? } else { Vec::new() };
        let ix: Ix = self.ix.clone();
        let mut landing = Landing::default();
        let mut floors = BTreeMap::new();
        for (k, d) in &cfg.kinds {
            if d.numbered() {
                floors.insert(k.clone(), self.number_floor(k)?);
            }
        }
        // Every number first, so that a text can name a record that lands after it.
        let mut numbered = Vec::new();
        for carrier in carriers {
            for (_, rid) in live(&tx, carrier)? {
                let (from, kind, number): (String, String, Option<i64>) =
                    tx.query_row("SELECT key, kind, number FROM records WHERE id = ?1", [rid], |r| {
                        Ok((r.get(0)?, r.get(1)?, r.get(2)?))
                    })?;
                let def = cfg.kind(&kind)?;
                if !def.numbered() || number.is_some() {
                    continue;
                }
                let max: Option<i64> =
                    tx.query_row("SELECT MAX(number) FROM records WHERE kind = ?1", [&kind], |r| r.get(0))?;
                let n = max.unwrap_or(0).max(floors.get(&kind).copied().unwrap_or(0)) + 1;
                let to = def.key_template().render(&n.to_string());
                tx.execute(
                    "UPDATE records SET key = ?1, number = ?2 WHERE id = ?3",
                    params![to, n, rid],
                )?;
                for col in ["from_key", "to_key"] {
                    tx.execute(
                        &format!("UPDATE links SET {col} = ?1 WHERE {col} = ?2"),
                        params![to, from],
                    )?;
                }
                tx.execute("UPDATE ref_links SET owner = ?1 WHERE owner = ?2", params![to, from])?;
                tx.execute("UPDATE chunks_fts SET key = ?1 WHERE key = ?2", params![to, from])?;
                // Other drafts that link to the new record follow its key.
                tx.execute(
                    "UPDATE versions SET links = replace(links, ?1, ?2) WHERE carrier IS NOT NULL AND links IS NOT NULL",
                    params![format!("\"{from}\""), format!("\"{to}\"")],
                )?;
                landing.keys.push((from.clone(), to.clone()));
                numbered.push(Numbered {
                    kind,
                    from,
                    to,
                    number: n,
                });
            }
        }
        name_numbers(&tx, &numbered)?;
        for carrier in carriers {
            for (vid, rid) in live(&tx, carrier)? {
                let d: Row = tx.query_row(&format!("{ROW} WHERE v.id = ?1"), [vid], row)?;
                let seq: i64 = tx.query_row(
                    "SELECT COALESCE(MAX(seq), 0) + 1 FROM versions WHERE record_id = ?1",
                    [rid],
                    |r| r.get(0),
                )?;
                let mut r = d.record(seq, d.number);
                r.state = State::Active;
                // The key, the links and the text may have changed since the draft was written.
                r.version = r.content_version();
                tx.execute("DELETE FROM versions WHERE id = ?1", [vid])?;
                Store::insert_version(&tx, &ix, &r, None)?;
                for target in &r.replaces {
                    tx.execute(
                        "UPDATE records SET state = 'replaced', replaced_by = ?2 WHERE key = ?1",
                        params![target, r.key],
                    )?;
                }
                landing.records.push(r.key);
            }
        }
        tx.commit()?;
        let after = self.export_map(cfg)?;
        landing.files = crate::landed::diff(&before, &after);
        if tracks {
            for path in discards {
                landing.files.insert(path, None);
            }
            self.landed_now(&after)?;
        }
        Ok(landing)
    }

    fn export_map(&self, cfg: &Config) -> Result<BTreeMap<String, String>> {
        Ok(self.export(cfg)?.into_iter().map(|f| (f.path, f.text)).collect())
    }

    /// The draft rows, to carry across a load.
    pub(crate) fn take_drafts(&self) -> Result<Vec<Row>> {
        self.rows("?1 = ?1", "all")
    }

    pub(crate) fn put_drafts(tx: &Transaction, rows: &[Row]) -> Result<()> {
        for d in rows {
            let rid = match record_id(tx, &d.key)? {
                Some(id) => id,
                None => {
                    tx.execute(
                        "INSERT INTO records (key, kind, number, area, state) VALUES (?1, ?2, ?3, ?4, 'active')",
                        params![d.key, d.kind, d.number, d.area],
                    )?;
                    tx.last_insert_rowid()
                }
            };
            let seq: i64 = tx.query_row(
                "SELECT COALESCE(MAX(seq), 0) + 1 FROM versions WHERE record_id = ?1",
                [rid],
                |r| r.get(0),
            )?;
            tx.execute(
                "INSERT INTO versions (record_id, vkey, seq, base, author, human, adr, title, short, body, at, extra, carrier, links, dropped) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
                params![
                    rid, d.vkey, seq, d.base, d.author, d.human, d.adr, d.title, d.short, d.body, d.at, d.extra,
                    d.carrier, d.links, d.dropped
                ],
            )?;
        }
        Ok(())
    }
}
