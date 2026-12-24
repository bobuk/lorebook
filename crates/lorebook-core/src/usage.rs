//! What agents did with records: which ones they got, opened, named and said they applied.
//!
//! The host notes it for each run of an agent. The rows live in the store only: they are in no
//! export, a rebuild from an export and a change of a record leave them, and they are not part
//! of the versions. The store starts to observe at one moment ([`Store::start_usage`]) and says
//! which; nothing is known of the time before.
//!
//! An opened or applied record is a sign that it helped, not a proof. [`Counts::rank`] turns
//! the signs into a number that [`Store::context_in`] uses between equally close records only.

use std::collections::{BTreeMap, HashMap};

use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::store::Store;
use crate::{Error, Result};

/// A record with fewer deliveries of its current version than this is a new one: a context
/// keeps one place for such a record.
pub const FEW_DELIVERIES: usize = 5;

/// What happened to a record in a run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Signal {
    /// The agent got it in a text that was sent.
    Delivered,
    /// The agent opened it.
    Opened,
    /// The agent named its key.
    Mentioned,
    /// The agent said that it applied the record, and how.
    Applied,
}

impl Signal {
    pub fn as_str(self) -> &'static str {
        match self {
            Signal::Delivered => "delivered",
            Signal::Opened => "opened",
            Signal::Mentioned => "mentioned",
            Signal::Applied => "applied",
        }
    }

    pub fn parse(s: &str) -> Option<Signal> {
        [Signal::Delivered, Signal::Opened, Signal::Mentioned, Signal::Applied]
            .into_iter()
            .find(|x| x.as_str() == s)
    }
}

/// How much of a record was delivered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Form {
    /// Some of its chunks.
    Short,
    /// Every chunk.
    Full,
}

impl Form {
    pub fn as_str(self) -> &'static str {
        match self {
            Form::Short => "short",
            Form::Full => "full",
        }
    }
}

/// One signal of one run about one version of a record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Use {
    /// The run, as the host names it.
    pub run: String,
    pub key: String,
    pub version: String,
    pub signal: Signal,
    /// Unix seconds.
    pub at: i64,
    /// Where it was seen: the kind of message, the command, the report.
    pub source: String,
    /// Of a delivery.
    pub form: Option<Form>,
    /// What shows it: the words of the agent.
    pub note: String,
}

/// A run that the host observed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsageRun {
    pub run: String,
    pub role: String,
    /// False for a run with no agent: it gets no memory.
    pub agent: bool,
    pub at: i64,
}

/// The different runs behind one version of a record.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Counts {
    pub key: String,
    pub version: String,
    pub delivered: usize,
    pub opened: usize,
    pub mentioned: usize,
    pub applied: usize,
    /// The runs that got it and opened it or said they applied it: at most one for each run.
    /// A mention alone adds nothing.
    pub useful: usize,
    /// The last delivery.
    pub last_delivery: Option<i64>,
    /// The last opening, mention or applied record.
    pub last_signal: Option<i64>,
}

impl Counts {
    /// (useful + 1) / (delivered + 2), in millionths.
    pub fn rank(&self) -> i64 {
        ((self.useful as i64 + 1) * 1_000_000) / (self.delivered as i64 + 2)
    }
}

impl Store {
    /// Starts to observe at `at`, once: a later call changes nothing. Gives the start.
    pub fn start_usage(&mut self, at: i64) -> Result<i64> {
        self.conn.execute(
            "INSERT OR IGNORE INTO meta (key, value) VALUES ('usage_since', ?1)",
            [at.to_string()],
        )?;
        Ok(self.usage_since()?.unwrap_or(at))
    }

    /// When the store started to observe; `None` when it does not.
    pub fn usage_since(&self) -> Result<Option<i64>> {
        let v: Option<String> = self
            .conn
            .query_row("SELECT value FROM meta WHERE key = 'usage_since'", [], |r| r.get(0))
            .optional()?;
        Ok(v.and_then(|v| v.parse().ok()))
    }

    /// Notes a run once; what is known of it stays.
    pub fn note_run(&mut self, run: &UsageRun) -> Result<()> {
        self.conn.execute(
            "INSERT OR IGNORE INTO usage_runs (run, role, agent, at) VALUES (?1, ?2, ?3, ?4)",
            params![run.run, run.role, run.agent, run.at],
        )?;
        Ok(())
    }

    /// What is known of a run; `None` when nobody noted it.
    pub fn usage_run(&self, run: &str) -> Result<Option<UsageRun>> {
        Ok(self
            .conn
            .query_row(
                "SELECT run, role, agent, at FROM usage_runs WHERE run = ?1",
                [run],
                |r| {
                    Ok(UsageRun {
                        run: r.get(0)?,
                        role: r.get(1)?,
                        agent: r.get(2)?,
                        at: r.get(3)?,
                    })
                },
            )
            .optional()?)
    }

    /// Notes signals, all of them or none, and gives how many are new. One run, version and
    /// signal is one row: a repeated one keeps the first time and note, and a delivery in full
    /// after one in part makes it full. A version the store has not published is passed over.
    /// Refused before [`Store::start_usage`].
    pub fn note_uses(&mut self, uses: &[Use]) -> Result<usize> {
        if self.usage_since()?.is_none() {
            return Err(Error::Rule(
                "the use of records is not observed yet: start_usage first".into(),
            ));
        }
        let tx = self.write()?;
        let mut new = 0;
        for u in uses {
            let known: bool = tx
                .prepare_cached(
                    "SELECT EXISTS (SELECT 1 FROM records r JOIN versions v ON v.record_id = r.id \
                     WHERE r.key = ?1 AND v.vkey = ?2 AND v.carrier IS NULL)",
                )?
                .query_row(params![u.key, u.version], |r| r.get(0))?;
            if !known {
                continue;
            }
            new += tx
                .prepare_cached(
                    "INSERT OR IGNORE INTO usage (run, key, version, signal, at, source, form, note) \
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                )?
                .execute(params![
                    u.run,
                    u.key,
                    u.version,
                    u.signal.as_str(),
                    u.at,
                    u.source,
                    u.form.map(Form::as_str),
                    u.note
                ])?;
            if u.form == Some(Form::Full) {
                tx.prepare_cached(
                    "UPDATE usage SET form = 'full' WHERE run = ?1 AND key = ?2 AND version = ?3 AND signal = ?4",
                )?
                .execute(params![u.run, u.key, u.version, u.signal.as_str()])?;
            }
        }
        tx.commit()?;
        Ok(new)
    }

    /// The signals about a record, of every version, the newest first.
    pub fn uses_of(&self, key: &str) -> Result<Vec<Use>> {
        self.uses("key = ?1", key)
    }

    /// The signals of a run, the newest first.
    pub fn uses_in(&self, run: &str) -> Result<Vec<Use>> {
        self.uses("run = ?1", run)
    }

    fn uses(&self, of: &str, value: &str) -> Result<Vec<Use>> {
        let mut st = self.conn.prepare(&format!(
            "SELECT run, key, version, signal, at, source, form, note FROM usage WHERE {of} \
             ORDER BY at DESC, run DESC, key, version, signal"
        ))?;
        let rows = st.query_map([value], |r| {
            let signal: String = r.get(3)?;
            let form: Option<String> = r.get(6)?;
            Ok(Use {
                run: r.get(0)?,
                key: r.get(1)?,
                version: r.get(2)?,
                signal: Signal::parse(&signal).unwrap_or(Signal::Mentioned),
                at: r.get(4)?,
                source: r.get(5)?,
                form: form.map(|f| if f == "full" { Form::Full } else { Form::Short }),
                note: r.get(7)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The counts of every version that has a signal at `from` or later (of all time with
    /// `None`), by key and version.
    pub fn usage_counts(&self, from: Option<i64>) -> Result<Vec<Counts>> {
        let mut st = self.conn.prepare_cached(
            "WITH seen AS (SELECT * FROM usage WHERE ?1 IS NULL OR at >= ?1), \
             by_run AS (SELECT key, version, run, MAX(signal = 'delivered') AS d, MAX(signal = 'opened') AS o, \
               MAX(signal = 'mentioned') AS m, MAX(signal = 'applied') AS a, \
               MAX(CASE WHEN signal = 'delivered' THEN at END) AS got, \
               MAX(CASE WHEN signal <> 'delivered' THEN at END) AS last \
               FROM seen GROUP BY key, version, run) \
             SELECT key, version, SUM(d), SUM(o), SUM(m), SUM(a), SUM(d AND (o OR a)), MAX(got), MAX(last) \
             FROM by_run GROUP BY key, version ORDER BY key, version",
        )?;
        let rows = st.query_map([from], |r| {
            let n = |i| r.get::<_, i64>(i).map(|n| n as usize);
            Ok(Counts {
                key: r.get(0)?,
                version: r.get(1)?,
                delivered: n(2)?,
                opened: n(3)?,
                mentioned: n(4)?,
                applied: n(5)?,
                useful: n(6)?,
                last_delivery: r.get(7)?,
                last_signal: r.get(8)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The counts of the current versions by key, for a ranking; `None` when the store does not
    /// observe.
    pub(crate) fn current_counts(&self) -> Result<Option<HashMap<String, Counts>>> {
        if self.usage_since()?.is_none() {
            return Ok(None);
        }
        let mut st = self.conn.prepare_cached(
            "SELECT r.key, v.vkey FROM records r JOIN versions v ON v.record_id = r.id AND v.seq = \
             (SELECT MAX(seq) FROM versions WHERE record_id = r.id AND carrier IS NULL)",
        )?;
        let now: BTreeMap<String, String> = st
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        let all = self.usage_counts(None)?;
        Ok(Some(
            all.into_iter()
                .filter(|c| now.get(&c.key) == Some(&c.version))
                .map(|c| (c.key.clone(), c))
                .collect(),
        ))
    }
}
