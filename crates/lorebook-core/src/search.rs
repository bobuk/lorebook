//! Search over chunks (decision 17): FTS5 ranked by BM25. Every query word must match the
//! title or the chunk by typed prefix, or by English stem; when no chunk has every word,
//! a chunk with any of them counts. A hit is a chunk, never a whole record (decision 15).

use std::collections::BTreeMap;

use rusqlite::params;
use serde::Serialize;

use crate::chunk::ChunkKind;
use crate::model::State;
use crate::stems::{stems_in, words};
use crate::{Result, Store};

/// One search.
#[derive(Debug, Clone, Default)]
pub struct Query {
    pub text: String,
    pub kind: Option<String>,
    /// Only these areas, when not empty.
    pub areas: Vec<String>,
    /// Replaced records too.
    pub all: bool,
    /// At most this many hits; 0 means 8.
    pub limit: usize,
    /// At most this many chunks of one record; 0 means 2.
    pub per_record: usize,
    /// Other texts that may match instead of `text` (cm adds the English of a query in
    /// the person's language).
    pub also: Vec<String>,
}

/// One record found: its best chunk's score, its number and its short part.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RecordHit {
    pub key: String,
    pub kind: String,
    pub area: Option<String>,
    pub number: Option<i64>,
    pub state: State,
    pub title: String,
    pub short: String,
    pub score: f64,
}

/// One chunk found.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Hit {
    pub key: String,
    pub n: usize,
    pub kind: String,
    pub area: Option<String>,
    pub state: State,
    pub title: String,
    pub chunk: ChunkKind,
    pub heading: Option<String>,
    pub text: String,
    pub tokens: usize,
    /// BM25: lower is better.
    pub score: f64,
}

/// The FTS5 expression of a query: every word (`all`) or any word.
fn expression(text: &str, all: bool, lang: Option<&str>) -> Option<String> {
    let parts: Vec<String> = words(text)
        .map(|w| {
            let lower = w.to_lowercase();
            format!(
                "({{title surface}} : \"{lower}\"* OR stems : \"{}\")",
                stems_in(w, lang)
            )
        })
        .collect();
    if parts.is_empty() {
        return None;
    }
    Some(parts.join(if all { " AND " } else { " OR " }))
}

const HITS: &str = "SELECT f.key, f.n, r.kind, r.area, r.state, v.title, c.kind, c.heading, c.text, c.tokens, \
    bm25(chunks_fts, 0.0, 0.0, 3.0, 1.0, 1.0) AS score \
    FROM chunks_fts f \
    JOIN records r ON r.key = f.key \
    JOIN versions v ON v.record_id = r.id AND v.seq = (SELECT MAX(seq) FROM versions WHERE record_id = r.id AND carrier IS NULL) \
    JOIN chunks c ON c.version_id = v.id AND c.n = f.n \
    WHERE chunks_fts MATCH ?1 AND (?2 IS NULL OR r.kind = ?2) AND (?3 OR r.state = 'active') \
    AND (?5 IS NULL OR instr(?5, ',' || r.area || ',') > 0) \
    ORDER BY score LIMIT ?4";

impl Store {
    /// The chunks that match a query, best first.
    pub fn search(&self, q: &Query) -> Result<Vec<Hit>> {
        let limit = if q.limit == 0 { 8 } else { q.limit };
        let per = if q.per_record == 0 { 2 } else { q.per_record };
        // Chunks with every word first; when they are fewer than the limit, chunks with
        // any word fill the rest.
        let mut per_key: BTreeMap<String, usize> = BTreeMap::new();
        let mut seen = std::collections::BTreeSet::new();
        let mut out = Vec::new();
        for all in [true, false] {
            let lang = self.ix.lang.as_deref();
            let exprs: Vec<String> = std::iter::once(&q.text)
                .chain(&q.also)
                .filter_map(|t| expression(t, all, lang))
                .map(|e| format!("({e})"))
                .collect();
            if exprs.is_empty() {
                return Ok(Vec::new());
            }
            let expr = exprs.join(" OR ");
            let areas = (!q.areas.is_empty()).then(|| format!(",{},", q.areas.join(",")));
            let mut st = self.conn.prepare_cached(HITS)?;
            let rows = st.query_map(params![expr, q.kind, q.all, (limit * per * 4) as i64, areas], |r| {
                let state: String = r.get(4)?;
                let chunk: String = r.get(6)?;
                let n: i64 = r.get(1)?;
                let tokens: i64 = r.get(9)?;
                Ok(Hit {
                    key: r.get(0)?,
                    n: n as usize,
                    kind: r.get(2)?,
                    area: r.get(3)?,
                    state: State::parse(&state).unwrap_or(State::Active),
                    title: r.get(5)?,
                    chunk: ChunkKind::parse(&chunk).unwrap_or(ChunkKind::Section),
                    heading: r.get(7)?,
                    text: r.get(8)?,
                    tokens: tokens as usize,
                    score: r.get(10)?,
                })
            })?;
            for h in rows {
                if out.len() >= limit {
                    break;
                }
                let h = h?;
                if !seen.insert((h.key.clone(), h.n)) {
                    continue;
                }
                let n = per_key.entry(h.key.clone()).or_default();
                if *n >= per {
                    continue;
                }
                *n += 1;
                out.push(h);
            }
            let one_word = q.also.is_empty() && words(&q.text).nth(1).is_none();
            if out.len() >= limit || one_word {
                break;
            }
        }
        Ok(out)
    }

    /// The records that match a query, best first: one hit per record.
    pub fn search_records(&self, q: &Query) -> Result<Vec<RecordHit>> {
        let limit = if q.limit == 0 { 8 } else { q.limit };
        let mut chunks = q.clone();
        chunks.per_record = 1;
        let mut out = Vec::new();
        for h in self.search(&chunks)? {
            let r = self.record(&h.key)?;
            out.push(RecordHit {
                short: r.short_text(),
                key: r.key,
                kind: r.kind,
                area: r.area,
                number: r.number,
                state: r.state,
                title: r.title,
                score: h.score,
            });
            if out.len() >= limit {
                break;
            }
        }
        Ok(out)
    }
}

/// Searches several stores (this memory and included ones, decision 27) and merges the
/// hits by score. Keys of a named store come back as `name:KEY`; each hit carries the name.
pub fn search_many<'a>(stores: &[(Option<&'a str>, &Store)], q: &Query) -> Result<Vec<(Option<&'a str>, Hit)>> {
    let limit = if q.limit == 0 { 8 } else { q.limit };
    let mut all = Vec::new();
    for (name, s) in stores {
        // Area filters name this memory's areas: an included memory is skipped then.
        if name.is_some() && !q.areas.is_empty() {
            continue;
        }
        for mut h in s.search(q)? {
            if let Some(n) = name {
                h.key = format!("{n}:{}", h.key);
            }
            all.push((*name, h));
        }
    }
    all.sort_by(|a, b| a.1.score.total_cmp(&b.1.score));
    all.truncate(limit);
    Ok(all)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_query_becomes_an_expression() {
        assert_eq!(
            expression("Deploys!", true, None).unwrap(),
            "({title surface} : \"deploys\"* OR stems : \"deploy\")"
        );
        assert!(expression("a b", false, None).unwrap().contains(" OR ({title"));
        assert_eq!(expression(" -- ", true, None), None);
    }
}
