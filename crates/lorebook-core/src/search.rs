//! Search over chunks (decision 17). FTS5 finds the chunks that have any word of the query;
//! this file ranks them. A query word is met by its typed prefix, its stem, for a Russian word
//! by its English (`lexicon`), and, when the memory has none of these, by the nearest spelling.
//! Chunks with every word come first. Several memories are ranked as one: the rarity of a word
//! is counted over all of them, so a score means the same in each. A hit is a chunk, never a
//! whole record (decision 15).

use std::collections::{BTreeMap, BTreeSet, HashMap};

use rusqlite::params;
use serde::Serialize;

use crate::chunk::ChunkKind;
use crate::lexicon::{is_stop, kin, russian, slips, sound, translate, translate_near};
use crate::model::State;
use crate::stems::{Stems, edits, is_cyrillic, plain, unmarked, words};
use crate::{Result, Store};

/// One search.
#[derive(Debug, Clone, Default)]
pub struct Query {
    pub text: String,
    pub kind: Option<String>,
    /// Only these areas, when not empty.
    pub areas: Vec<String>,
    /// Replaced records too, after every active one.
    pub all: bool,
    /// At most this many hits; 0 means 8.
    pub limit: usize,
    /// At most this many chunks of one record; 0 means 2.
    pub per_record: usize,
    /// Other texts that may match instead of `text` (a translation the caller has). A Russian
    /// text finds English records without one.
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
    /// Lower is better, from 0 to -2; below -1 the chunk has every word of the query. Scores
    /// of one search compare across its memories, not with those of another search.
    pub score: f64,
}

// What a match weighs, by where it is.
const TITLE: f64 = 3.0;
const SHORT: f64 = 1.6;
const TEXT: f64 = 1.0;
/// The short part of the record, for its other chunks.
const CONTEXT: f64 = 0.5;
/// How fast more matches of a word stop to matter.
const SATURATION: f64 = 2.0;
/// The part of a score that comes from words standing close.
const CLOSENESS: f64 = 0.15;

// What a match weighs, by how it was made.
const EXACT: f64 = 1.0;
const STEM: f64 = 0.95;
const PREFIX: f64 = 0.8;
const TRANSLATED: f64 = 0.9;
const TRANSLATED_STEP: f64 = 0.04;
const SLIP: f64 = 0.2;
const SOUND: f64 = 0.7;
const KIN: f64 = 0.3;
/// How many translations of a Russian word bring their near meanings.
const KIN_OF: usize = 1;
/// From this weight a word counts as found when a chunk is asked for every word.
const COUNTS: f64 = 0.5;

/// Chunks taken from the index to be ranked, at least.
const CANDIDATES: usize = 600;
/// Nearest spellings taken for one misspelled word.
const NEAREST: usize = 3;

/// One word of the query and everything that meets it.
struct Word {
    plain: String,
    /// The word as written words are compared.
    written: String,
    /// Stems (one, or several for a phrase) and the weight of meeting them.
    ways: Vec<(Vec<String>, f64)>,
    /// How rare the word is, over all memories searched.
    rarity: f64,
    /// The same with its near meanings: what a chunk with one of those is worth.
    wide_rarity: f64,
}

impl Word {
    fn add(&mut self, stems: String, weight: f64) {
        let way: Vec<String> = stems.split(' ').filter(|s| !s.is_empty()).map(Into::into).collect();
        if !way.is_empty() && !self.ways.iter().any(|(w, _)| *w == way) {
            self.ways.push((way, weight));
        }
    }

    /// The FTS5 expression that finds the word by the ways of at least this weight.
    fn expression(&self, least: f64) -> String {
        let mut parts = vec![format!("{{title surface}} : \"{}\"*", self.plain)];
        let ways = self.ways.iter().filter(|(_, weight)| *weight >= least);
        parts.extend(ways.map(|(w, _)| format!("stems : \"{}\"", w.join(" "))));
        format!("({})", parts.join(" OR "))
    }
}

/// What a word means beyond its own stem, as stems with their weights: a Russian word its
/// English, any word its near meanings. The flag says whether the word lists translate it;
/// `near` lets a misspelled Russian word take the nearest listed one.
pub(crate) fn meanings(stems: &Stems, plain: &str, stem: &str, near: bool) -> (Vec<(String, f64)>, bool) {
    let mut out = Vec::new();
    if !is_cyrillic(plain) {
        out.extend(kin(stem).into_iter().map(|k| (k.to_string(), KIN)));
        return (out, false);
    }
    let mut slip = 0;
    let mut english = translate(plain, stem);
    if english.is_empty()
        && near
        && let Some((words, d)) = translate_near(stem)
    {
        (english, slip) = (words, d);
    }
    for (i, e) in english.iter().enumerate() {
        let weight = TRANSLATED - TRANSLATED_STEP * i.min(5) as f64 - SLIP * slip as f64;
        out.push((stems.text(e), weight.max(COUNTS)));
    }
    for k in english.iter().take(KIN_OF).flat_map(|e| kin(&stems.text(e))) {
        out.push((k.to_string(), KIN));
    }
    (out, !english.is_empty())
}

/// One text of a query, made ready for a set of memories.
struct Plan {
    words: Vec<Word>,
    total: f64,
}

/// Where and how well each word of a plan is met in one text.
#[derive(Default)]
struct Met {
    weight: Vec<f64>,
    places: Vec<Vec<usize>>,
}

impl Plan {
    fn new(stores: &[&Store], text: &str) -> Result<Plan> {
        let mut asked: Vec<String> = Vec::new();
        for w in words(text).map(plain) {
            if !asked.contains(&w) {
                asked.push(w);
            }
        }
        if asked.iter().any(|w| !is_stop(w)) {
            asked.retain(|w| !is_stop(w));
        }
        let stemmers: Vec<Stems> = stores.iter().map(|s| Stems::new(s.ix.lang.as_deref())).collect();
        let mut chunks = 0;
        for s in stores {
            chunks += s.count("SELECT count(*) FROM chunks_fts", None)?;
        }
        let mut vocabulary: Option<Vec<(String, String)>> = None;
        let mut out: Vec<Word> = Vec::new();
        for plain_word in asked {
            let mut w = Word {
                written: unmarked(plain_word.clone()),
                plain: plain_word,
                ways: Vec::new(),
                rarity: 0.0,
                wide_rarity: 0.0,
            };
            for s in &stemmers {
                w.add(s.of(&w.plain), STEM);
            }
            // Two forms of one word are one word.
            if out.iter().any(|o| o.ways[0].0 == w.ways[0].0) {
                continue;
            }
            let en = &stemmers[0];
            let stem = w.ways[0].0.join(" ");
            let found = Self::found(stores, &w, COUNTS)? > 0;
            let (more, translated) = meanings(en, &w.plain, &stem, !found);
            for (way, weight) in more {
                w.add(way, weight);
            }
            let met = found || translated;
            // A number or a name with digits is never a slip of another one.
            if !met && !w.plain.contains(|c: char| c.is_ascii_digit()) {
                if vocabulary.is_none() {
                    vocabulary = Some(Self::vocabulary(stores, en)?);
                }
                let all = vocabulary.as_deref().unwrap_or_default();
                for (near, weight) in nearest(&w.plain, &stem, all) {
                    w.add(near.to_string(), weight);
                }
            }
            let rarity = |having: i64| (1.0 + (chunks as f64 - having as f64 + 0.5) / (having as f64 + 0.5)).ln();
            w.rarity = rarity(Self::found(stores, &w, COUNTS)?);
            w.wide_rarity = rarity(Self::found(stores, &w, 0.0)?);
            out.push(w);
        }
        Ok(Plan {
            total: out.iter().map(|w| w.rarity).sum(),
            words: out,
        })
    }

    /// The chunks of all memories that have a word.
    fn found(stores: &[&Store], w: &Word, least: f64) -> Result<i64> {
        let e = w.expression(least);
        let mut n = 0;
        for s in stores {
            n += s.count("SELECT count(*) FROM chunks_fts WHERE chunks_fts MATCH ?1", Some(&e))?;
        }
        Ok(n)
    }

    /// Every word written in the memories, in order, with its stem.
    fn vocabulary(stores: &[&Store], stems: &Stems) -> Result<Vec<(String, String)>> {
        let mut out = BTreeSet::new();
        for s in stores {
            s.conn.execute_batch(
                "CREATE VIRTUAL TABLE IF NOT EXISTS temp.chunks_words USING fts5vocab('main', 'chunks_fts', 'col');",
            )?;
            let mut st = s
                .conn
                .prepare_cached("SELECT DISTINCT term FROM temp.chunks_words WHERE col IN ('title', 'surface')")?;
            for w in st.query_map([], |r| r.get::<_, String>(0))? {
                out.insert(w?);
            }
        }
        Ok(out
            .into_iter()
            .map(|w| {
                let stem = stems.of(&w);
                (w, stem)
            })
            .collect())
    }

    /// Meets the words of the plan in a text, given word by word and stem by stem.
    fn meet(&self, surface: &[String], stems: &[&str], ways: &HashMap<&str, Vec<(usize, usize)>>) -> Met {
        let mut met = Met {
            weight: vec![0.0; self.words.len()],
            places: vec![Vec::new(); self.words.len()],
        };
        for (at, stem) in stems.iter().enumerate() {
            let written = surface.get(at).map(String::as_str).unwrap_or("");
            for (i, w) in self.words.iter().enumerate() {
                if written == w.written {
                    met.note(i, at, EXACT);
                } else if written.starts_with(&w.written) {
                    met.note(i, at, PREFIX);
                }
            }
            for (i, way) in ways.get(stem).into_iter().flatten() {
                let (phrase, weight) = &self.words[*i].ways[*way];
                if phrase
                    .iter()
                    .enumerate()
                    .all(|(k, p)| stems.get(at + k) == Some(&p.as_str()))
                {
                    met.note(*i, at, *weight);
                }
            }
        }
        met
    }

    /// The first stem of every way to meet a word, to the word and the way.
    fn ways(&self) -> HashMap<&str, Vec<(usize, usize)>> {
        let mut out: HashMap<&str, Vec<(usize, usize)>> = HashMap::new();
        for (i, w) in self.words.iter().enumerate() {
            for (k, (way, _)) in w.ways.iter().enumerate() {
                out.entry(way[0].as_str()).or_default().push((i, k));
            }
        }
        out
    }

    /// The score of a chunk by its title, its own text and the short part of its record.
    /// `None` when no word is met.
    fn score(&self, title: &Met, text: &Met, own: f64, context: Option<&Met>) -> Option<f64> {
        let mut sum = 0.0;
        let mut every = true;
        for (i, w) in self.words.iter().enumerate() {
            let around = context.map_or(0.0, |c| c.weight[i]);
            let more = 1.0 + 0.2 * (text.places[i].len().clamp(1, 4) - 1) as f64;
            let x = TITLE * title.weight[i] + own * text.weight[i] * more + CONTEXT * around;
            let itself = title.weight[i].max(text.weight[i]).max(around) >= COUNTS;
            let rarity = if itself { w.rarity } else { w.wide_rarity };
            sum += rarity * x / (x + SATURATION);
            every &= itself;
        }
        if sum <= 0.0 {
            return None;
        }
        let near = title.closeness().max(text.closeness());
        let score = (1.0 - CLOSENESS) * sum / self.total + CLOSENESS * near;
        Some(-(score + f64::from(u8::from(every))))
    }
}

impl Met {
    fn note(&mut self, word: usize, at: usize, weight: f64) {
        self.weight[word] = self.weight[word].max(weight);
        if self.places[word].last() != Some(&at) {
            self.places[word].push(at);
        }
    }

    /// How close neighbours of the query stand in the text: 1 when each pair is side by side.
    fn closeness(&self) -> f64 {
        let pairs = self.places.len().saturating_sub(1);
        if pairs == 0 {
            return 0.0;
        }
        let near = |a: &[usize], b: &[usize]| {
            a.iter()
                .flat_map(|x| b.iter().map(move |y| x.abs_diff(*y)))
                .filter(|d| *d > 0)
                .min()
                .map_or(0.0, |d| 1.0 / d as f64)
        };
        self.places.windows(2).map(|w| near(&w[0], &w[1])).sum::<f64>() / pairs as f64
    }
}

/// The stems of the written words nearest to one the memory does not have, with their
/// weights: by letters (of the word or of its stem, so a slip and an ending are not counted
/// together), or by sound for a Russian spelling of a name.
fn nearest<'a>(word: &str, stem: &str, vocabulary: &'a [(String, String)]) -> Vec<(&'a str, f64)> {
    let letters = |s: &str| s.chars().collect::<Vec<char>>();
    let (mine, my_stem) = (letters(word), letters(stem));
    let mut near: Vec<(usize, &str)> = Vec::new();
    let most = slips(mine.len());
    if most > 0 {
        for (v, s) in vocabulary.iter().filter(|(v, _)| v.starts_with(mine[0])) {
            let by_word = edits(&mine, &letters(v), most);
            let by_stem = edits(&my_stem, &letters(s), slips(my_stem.len()));
            if let Some(d) = by_word.into_iter().chain(by_stem).min() {
                near.push((d, s));
            }
        }
    }
    let mut weight: fn(usize) -> f64 = |d| STEM - SLIP * d as f64;
    if near.is_empty() && is_cyrillic(word) && mine.len() > 3 {
        let heard = letters(&sound(word));
        near = vocabulary
            .iter()
            .filter(|(v, _)| v.is_ascii())
            .filter_map(|(v, s)| {
                let theirs = letters(&sound(v));
                (theirs.first() == heard.first()).then_some(())?;
                edits(&heard, &theirs, 1).map(|d| (d, s.as_str()))
            })
            .collect();
        weight = |_| SOUND;
    }
    near.sort();
    near.dedup();
    let least = near.first().map(|n| n.0);
    near.into_iter()
        .filter(|n| Some(n.0) == least)
        .take(NEAREST)
        .map(|(d, s)| (s, weight(d)))
        .collect()
}

const HITS: &str = "SELECT f.key, f.n, r.kind, r.area, r.state, v.title, c.kind, c.heading, c.text, c.tokens, \
    f.title, f.surface, f.stems, \
    (SELECT s.text FROM chunks s WHERE s.version_id = v.id AND s.n = 1 AND s.kind = 'short' AND c.n <> 1) \
    FROM chunks_fts f \
    JOIN records r ON r.key = f.key \
    JOIN versions v ON v.record_id = r.id AND v.seq = (SELECT MAX(seq) FROM versions WHERE record_id = r.id AND carrier IS NULL) \
    JOIN chunks c ON c.version_id = v.id AND c.n = f.n \
    WHERE chunks_fts MATCH ?1 AND (?2 IS NULL OR r.kind = ?2) AND (r.state = 'active') = ?3 \
    AND (?4 IS NULL OR instr(?4, ',' || r.area || ',') > 0) \
    ORDER BY bm25(chunks_fts, 0.0, 0.0, 3.0, 1.0, 1.0), f.key, f.n LIMIT ?5";

/// The words of a text as [`Word::written`] compares them.
fn written_words(text: &str) -> Vec<String> {
    words(text).map(|w| unmarked(plain(w))).collect()
}

impl Store {
    fn count(&self, sql: &str, expression: Option<&str>) -> Result<i64> {
        let mut st = self.conn.prepare_cached(sql)?;
        Ok(match expression {
            Some(e) => st.query_row([e], |r| r.get(0))?,
            None => st.query_row([], |r| r.get(0))?,
        })
    }

    /// The chunks in one state that any plan meets, each with its best score.
    fn ranked(&self, plans: &[Plan], q: &Query, active: bool, take: usize) -> Result<Vec<Hit>> {
        let areas = (!q.areas.is_empty()).then(|| format!(",{},", q.areas.join(",")));
        let stems = Stems::new(self.ix.lang.as_deref());
        let mut shorts: HashMap<String, (Vec<String>, String)> = HashMap::new();
        let mut best: BTreeMap<(String, usize), Hit> = BTreeMap::new();
        for plan in plans {
            let ways = plan.ways();
            let parts: Vec<String> = plan.words.iter().map(|w| w.expression(0.0)).collect();
            // Chunks with every word are asked for apart, so many chunks with one of the
            // words cannot crowd them out.
            let mut asks = vec![parts.join(" OR ")];
            if parts.len() > 1 {
                let whole: Vec<String> = plan.words.iter().map(|w| w.expression(COUNTS)).collect();
                asks.push(whole.join(" AND "));
            }
            let mut seen = BTreeSet::new();
            for ask in asks {
                let mut st = self.conn.prepare_cached(HITS)?;
                let mut rows = st.query(params![ask, q.kind, active, areas, take as i64])?;
                while let Some(r) = rows.next()? {
                    let key: String = r.get(0)?;
                    let n = r.get::<_, i64>(1)? as usize;
                    if !seen.insert((key.clone(), n)) {
                        continue;
                    }
                    let chunk = ChunkKind::parse(&r.get::<_, String>(6)?).unwrap_or(ChunkKind::Section);
                    let title = written_words(&r.get::<_, String>(10)?);
                    let surface = written_words(&r.get::<_, String>(11)?);
                    let stemmed: String = r.get(12)?;
                    let stemmed: Vec<&str> = stemmed.split(' ').filter(|s| !s.is_empty()).collect();
                    let (of_title, of_text) = stemmed.split_at(title.len().min(stemmed.len()));
                    let context = match r.get::<_, Option<String>>(13)? {
                        Some(s) => {
                            let (w, s) = shorts
                                .entry(key.clone())
                                .or_insert_with(|| (written_words(&s), stems.text(&s)));
                            Some(plan.meet(w, &s.split(' ').collect::<Vec<_>>(), &ways))
                        }
                        None => None,
                    };
                    let own = if chunk == ChunkKind::Short { SHORT } else { TEXT };
                    let Some(score) = plan.score(
                        &plan.meet(&title, of_title, &ways),
                        &plan.meet(&surface, of_text, &ways),
                        own,
                        context.as_ref(),
                    ) else {
                        continue;
                    };
                    let at = (key, n);
                    if best.get(&at).is_some_and(|h| h.score <= score) {
                        continue;
                    }
                    let hit = Hit {
                        key: at.0.clone(),
                        n,
                        kind: r.get(2)?,
                        area: r.get(3)?,
                        state: State::parse(&r.get::<_, String>(4)?).unwrap_or(State::Active),
                        title: r.get(5)?,
                        chunk,
                        heading: r.get(7)?,
                        text: r.get(8)?,
                        tokens: r.get::<_, i64>(9)? as usize,
                        score,
                    };
                    best.insert(at, hit);
                }
            }
        }
        Ok(best.into_values().collect())
    }

    /// The chunks that match a query, best first: active records before replaced ones, then by
    /// score, then by key and chunk number.
    pub fn search(&self, q: &Query) -> Result<Vec<Hit>> {
        Ok(search_many(&[(None, self)], q)?.into_iter().map(|(_, h)| h).collect())
    }

    /// The keys of every active record that has a word of a text, by [`Store::search`] with no
    /// limit. A question in English does not look for Russian words, so here the Russian of the
    /// text goes along, when the memory has some (`in_russian`).
    pub(crate) fn records_sharing(&self, text: &str, in_russian: bool) -> Result<Vec<String>> {
        let stems = Stems::new(self.ix.lang.as_deref());
        let mut asked = BTreeSet::new();
        let mut also = Vec::new();
        let asked_words = words(text).map(plain).filter(|w| in_russian && !is_stop(w));
        for stem in asked_words.map(|w| stems.of(&w)) {
            for ru in russian(&stem) {
                let ru = stems.of(&plain(ru));
                // Only words the memory has: search looks for the nearest spelling of others.
                if asked.insert(ru.clone())
                    && self.count(
                        "SELECT EXISTS (SELECT 1 FROM chunks_fts WHERE chunks_fts MATCH ?1)",
                        Some(&format!("stems : \"{ru}\"")),
                    )? > 0
                {
                    also.push(ru);
                }
            }
        }
        let hits = self.search(&Query {
            text: text.into(),
            also: if also.is_empty() { also } else { vec![also.join(" ")] },
            limit: usize::MAX,
            per_record: 1,
            ..Query::default()
        })?;
        Ok(hits.into_iter().map(|h| h.key).collect())
    }

    /// The records that match a query, best first: one hit per record.
    pub fn search_records(&self, q: &Query) -> Result<Vec<RecordHit>> {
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
        }
        Ok(out)
    }
}

/// Searches several stores (this memory and included ones, decision 27) as one memory: active
/// records first, then by score, then by the order of the stores, the key and the chunk
/// number. Keys of a named store come back as `name:KEY`; each hit carries the name.
pub fn search_many<'a>(stores: &[(Option<&'a str>, &Store)], q: &Query) -> Result<Vec<(Option<&'a str>, Hit)>> {
    let limit = if q.limit == 0 { 8 } else { q.limit };
    let per = if q.per_record == 0 { 2 } else { q.per_record };
    // Area filters name this memory's areas: an included memory is skipped then.
    let stores: Vec<(Option<&'a str>, &Store)> = stores
        .iter()
        .filter(|(name, _)| name.is_none() || q.areas.is_empty())
        .copied()
        .collect();
    let bare: Vec<&Store> = stores.iter().map(|(_, s)| *s).collect();
    let mut plans = Vec::new();
    if !bare.is_empty() {
        for text in std::iter::once(&q.text).chain(&q.also) {
            let p = Plan::new(&bare, text)?;
            if !p.words.is_empty() {
                plans.push(p);
            }
        }
    }
    let mut out = Vec::new();
    if plans.is_empty() {
        return Ok(out);
    }
    let take = limit
        .saturating_mul(per)
        .saturating_mul(4)
        .clamp(CANDIDATES, i64::MAX as usize);
    for active in [true, false] {
        if (!active && !q.all) || out.len() >= limit {
            break;
        }
        let mut found: Vec<(usize, Hit)> = Vec::new();
        for (i, s) in bare.iter().enumerate() {
            found.extend(s.ranked(&plans, q, active, take)?.into_iter().map(|h| (i, h)));
        }
        found.sort_by(|(i, a), (k, b)| {
            a.score
                .total_cmp(&b.score)
                .then_with(|| (i, &a.key, a.n).cmp(&(k, &b.key, b.n)))
        });
        let mut shown: HashMap<(usize, String), usize> = HashMap::new();
        for (i, mut h) in found {
            if out.len() >= limit {
                break;
            }
            let n = shown.entry((i, h.key.clone())).or_default();
            if *n >= per {
                continue;
            }
            *n += 1;
            let name = stores[i].0;
            if let Some(name) = name {
                h.key = format!("{name}:{}", h.key);
            }
            out.push((name, h));
        }
    }
    Ok(out)
}
