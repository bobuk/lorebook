//! Measures how well search finds the right record: a frozen corpus of invented records, paired
//! Russian and English questions with fixed expected keys, Hit@1 and Hit@5, and the gate that
//! refuses a result below the committed floors. The caller gives the way to ask (a store, a
//! child process), the paths and the measured times; nothing here reads the environment or
//! prints. The protocol is docs/search-evaluation.md.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::head::write_record;
use crate::model::{Area, Record, State};
use crate::{Error, Result};

/// The version of the metrics and of the way they are measured.
pub const EVALUATOR_VERSION: u32 = 1;
/// The wanted share of questions whose record is among the first five.
pub const GOAL_HIT_AT_5: f64 = 0.9;
/// The most a first Russian answer of `lb search` may take, from launch to result.
pub const FIRST_ANSWER_BUDGET_MS: f64 = 300.0;

const FIXTURE: &str = include_str!("../fixtures/search_eval.json");
const DAY: &str = "2026-12-24";

/// The language a question is asked in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Lang {
    Ru,
    En,
}

/// Which part of the questions: rules may be tuned on the development ones only.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Split {
    Development,
    HeldOut,
}

/// One question in both languages.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Question {
    pub id: String,
    pub split: Split,
    /// What it tries: title, short, paraphrase, inflection, typo, proximity.
    pub tag: String,
    pub ru: String,
    pub en: String,
    /// The keys that answer it, any of them.
    pub expect: Vec<String>,
}

impl Question {
    pub fn text(&self, lang: Lang) -> &str {
        match lang {
            Lang::Ru => &self.ru,
            Lang::En => &self.en,
        }
    }
}

/// The corpus: a whole memory and its questions.
#[derive(Debug, Clone)]
pub struct Corpus {
    pub version: u32,
    /// The hash of every record and question.
    pub digest: String,
    pub areas: Vec<Area>,
    pub records: Vec<Record>,
    pub questions: Vec<Question>,
}

#[derive(Deserialize)]
struct Fixture {
    version: u32,
    records_total: usize,
    seed: u64,
    areas: Vec<FixtureArea>,
    records: Vec<FixtureRecord>,
    filler_rules: Vec<FillerRule>,
    filler_reasons: Vec<String>,
    filler_steps: Vec<String>,
    questions: Vec<Question>,
}

#[derive(Deserialize)]
struct FixtureArea {
    key: String,
    title: String,
    about: String,
    subjects: Vec<String>,
}

#[derive(Deserialize)]
struct FixtureRecord {
    n: i64,
    area: String,
    title: String,
    short: String,
    why: String,
    replaces: Option<i64>,
}

#[derive(Deserialize)]
struct FillerRule {
    rule: String,
    detail: String,
}

/// A small fixed generator (SplitMix64), so the corpus never depends on a library's.
struct Dice(u64);

impl Dice {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ (z >> 31)) % n.max(1) as u64) as usize
    }
}

fn decision(n: i64, area: &str, title: &str, body: String) -> Record {
    Record {
        key: format!("d-{n:04}"),
        kind: "decision".into(),
        number: Some(n),
        area: Some(area.into()),
        state: State::Active,
        version: String::new(),
        seq: 1,
        base: None,
        author: "agent".into(),
        human: false,
        adr: false,
        title: title.into(),
        short: String::new(),
        replaces: Vec::new(),
        replaced_by: None,
        why: Vec::new(),
        refs: Vec::new(),
        at: DAY.into(),
        body,
        extra: toml::Table::new(),
    }
}

impl Corpus {
    /// The corpus that comes with the library.
    pub fn bundled() -> Result<Corpus> {
        Corpus::parse(FIXTURE)
    }

    /// Makes a corpus from the text of a fixture: the written records keep their numbers, and
    /// distractors made from the areas' subjects and the filler rules take the free ones. The
    /// same text gives the same corpus everywhere.
    pub fn parse(text: &str) -> Result<Corpus> {
        let f: Fixture = serde_json::from_str(text).map_err(|e| Error::Config(format!("search corpus: {e}")))?;
        let mut written: BTreeMap<i64, FixtureRecord> = f.records.into_iter().map(|r| (r.n, r)).collect();
        let replaced: BTreeMap<i64, i64> = written
            .values()
            .filter_map(|r| r.replaces.map(|old| (old, r.n)))
            .collect();
        let mut dice = Dice(f.seed);
        let mut used = BTreeSet::new();
        let mut records = Vec::new();
        let mut bullets: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let decisions = f.records_total.saturating_sub(f.areas.len()) as i64;
        for n in 1..=decisions {
            if let Some(w) = written.remove(&n) {
                let mut body = w.short.clone();
                if !w.why.is_empty() {
                    body += &format!("\n\n## Why\n\n{}", w.why);
                }
                let mut r = decision(n, &w.area, &w.title, body);
                r.replaces = w.replaces.iter().map(|o| format!("d-{o:04}")).collect();
                if let Some(by) = replaced.get(&n) {
                    r.state = State::Replaced;
                    r.replaced_by = Some(format!("d-{by:04}"));
                }
                records.push(r);
                continue;
            }
            let (a, s, k) = loop {
                let a = dice.below(f.areas.len());
                let pick = (
                    a,
                    dice.below(f.areas[a].subjects.len()),
                    dice.below(f.filler_rules.len()),
                );
                if used.insert(pick) {
                    break pick;
                }
            };
            let (area, rule) = (&f.areas[a], &f.filler_rules[k]);
            let title = format!("{} {}", area.subjects[s], rule.rule);
            let mut body = format!(
                "{title}. {}\n\n## Why\n\n{}",
                rule.detail,
                f.filler_reasons[dice.below(f.filler_reasons.len())]
            );
            if dice.below(3) == 0 {
                body += &format!("\n\n## How\n\n{}", f.filler_steps[dice.below(f.filler_steps.len())]);
            }
            let list = bullets.entry(area.key.clone()).or_default();
            if list.len() < 12 {
                list.push(format!("- {title}. (decision {n})"));
            }
            records.push(decision(n, &area.key, &title, body));
        }
        for a in &f.areas {
            let list = bullets.remove(&a.key).unwrap_or_default().join("\n");
            let mut r = decision(
                0,
                &a.key,
                &format!("{} spec", a.key),
                format!("# {}\n\n{list}", a.title),
            );
            r.key = format!("spec-{}", a.key);
            r.kind = "spec".into();
            r.number = None;
            records.push(r);
        }
        for r in &mut records {
            r.version = r.content_version();
        }
        let areas = f
            .areas
            .iter()
            .enumerate()
            .map(|(i, a)| Area {
                key: a.key.clone(),
                title: a.title.clone(),
                position: i as i64 + 1,
                parent: None,
                paths: vec![format!("src/{}/**", a.key)],
                about: a.about.clone(),
            })
            .collect();
        let mut h = Sha256::new();
        for r in &records {
            h.update(write_record(r).as_bytes());
        }
        for q in &f.questions {
            h.update(serde_json::to_string(q).unwrap_or_default().as_bytes());
        }
        Ok(Corpus {
            version: f.version,
            digest: hex::encode(&h.finalize()[..12]),
            areas,
            records,
            questions: f.questions,
        })
    }
}

/// How answers are counted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Count {
    /// Every record once, at its first place.
    Records,
    /// The places as they are shown: a second chunk of a record takes a place too.
    Places,
}

/// The place, from 1, of the first expected key in an answer.
pub fn rank(keys: &[String], expect: &[String], count: Count) -> Option<usize> {
    let mut seen = BTreeSet::new();
    keys.iter()
        .filter(|k| seen.insert(k.as_str()) || count == Count::Places)
        .position(|k| expect.contains(k))
        .map(|i| i + 1)
}

/// A question whose record is not among the first five.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Miss {
    pub id: String,
    pub question: String,
    pub expect: Vec<String>,
    /// The first five places of the answer.
    pub got: Vec<String>,
}

/// Hit@1 and Hit@5 of a set of questions.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Score {
    pub questions: usize,
    pub hits_at_1: usize,
    pub hits_at_5: usize,
    pub hit_at_1: f64,
    pub hit_at_5: f64,
    /// Found, but not first: the ids.
    pub not_first: Vec<String>,
    pub missed: Vec<Miss>,
}

impl Score {
    fn add(&mut self, q: &Question, lang: Lang, keys: &[String], count: Count) {
        self.questions += 1;
        match rank(keys, &q.expect, count) {
            Some(1) => {
                self.hits_at_1 += 1;
                self.hits_at_5 += 1;
            }
            Some(n) if n <= 5 => {
                self.hits_at_5 += 1;
                self.not_first.push(q.id.clone());
            }
            _ => self.missed.push(Miss {
                id: q.id.clone(),
                question: q.text(lang).into(),
                expect: q.expect.clone(),
                got: keys.iter().take(5).cloned().collect(),
            }),
        }
        self.hit_at_1 = self.hits_at_1 as f64 / self.questions as f64;
        self.hit_at_5 = self.hits_at_5 as f64 / self.questions as f64;
    }
}

/// The scores of one language.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Splits {
    pub development: Score,
    pub held_out: Score,
    pub combined: Score,
}

/// The scores of both languages.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Quality {
    pub ru: Splits,
    pub en: Splits,
}

impl Quality {
    pub fn of(&self, lang: Lang) -> &Splits {
        match lang {
            Lang::Ru => &self.ru,
            Lang::En => &self.en,
        }
    }

    /// Whether Hit@5 reaches the goal in both languages and in every part of the questions.
    pub fn goal_met(&self) -> bool {
        [&self.ru, &self.en].iter().all(|s| {
            [&s.development, &s.held_out, &s.combined]
                .iter()
                .all(|x| x.questions > 0 && x.hit_at_5 >= GOAL_HIT_AT_5)
        })
    }
}

/// Asks every question in both languages and counts. `ask` gives the keys of an answer, best
/// first; a key of an included memory keeps its `name:`, so it never counts for another one.
pub fn evaluate(
    questions: &[Question],
    count: Count,
    mut ask: impl FnMut(Lang, &Question) -> Result<Vec<String>>,
) -> Result<Quality> {
    let mut out = Quality::default();
    for q in questions {
        for lang in [Lang::Ru, Lang::En] {
            let keys = ask(lang, q)?;
            let s = match lang {
                Lang::Ru => &mut out.ru,
                Lang::En => &mut out.en,
            };
            match q.split {
                Split::Development => s.development.add(q, lang, &keys, count),
                Split::HeldOut => s.held_out.add(q, lang, &keys, count),
            }
            s.combined.add(q, lang, &keys, count);
        }
    }
    Ok(out)
}

/// The fewest hits a part of the questions may have.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Floor {
    pub lang: Lang,
    pub split: Split,
    pub hits_at_1: usize,
    pub hits_at_5: usize,
}

const fn floor(lang: Lang, split: Split, hits_at_1: usize, hits_at_5: usize) -> Floor {
    Floor {
        lang,
        split,
        hits_at_1,
        hits_at_5,
    }
}

/// The committed floors, by hand from docs/search-evaluation/final.json. Nothing writes them:
/// a change that finds less than this is refused.
pub const FLOORS: &[Floor] = &[
    floor(Lang::Ru, Split::Development, 29, 31),
    floor(Lang::Ru, Split::HeldOut, 23, 26),
    floor(Lang::En, Split::Development, 30, 31),
    floor(Lang::En, Split::HeldOut, 21, 26),
];

/// The floors of the places as `lb search` shows them ([`Count::Places`]).
pub const SHOWN_FLOORS: &[Floor] = &[
    floor(Lang::Ru, Split::Development, 29, 30),
    floor(Lang::Ru, Split::HeldOut, 23, 26),
    floor(Lang::En, Split::Development, 30, 31),
    floor(Lang::En, Split::HeldOut, 21, 26),
];

/// What is below the floors; no floors at all is a problem too.
pub fn below_floors(q: &Quality, floors: &[Floor]) -> Vec<String> {
    let mut out = Vec::new();
    if floors.is_empty() {
        out.push("no floors are committed".into());
    }
    for f in floors {
        let s = match f.split {
            Split::Development => &q.of(f.lang).development,
            Split::HeldOut => &q.of(f.lang).held_out,
        };
        for (what, got, floor) in [("Hit@1", s.hits_at_1, f.hits_at_1), ("Hit@5", s.hits_at_5, f.hits_at_5)] {
            if got < floor {
                out.push(format!(
                    "{:?} {:?}: {what} is {got} of {}, the floor is {floor}",
                    f.lang, f.split, s.questions
                ));
            }
        }
    }
    out
}

/// Measured times in milliseconds.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Timing {
    pub samples: usize,
    pub p50_ms: f64,
    pub p95_ms: f64,
    pub max_ms: f64,
}

impl Timing {
    /// The nearest-rank percentiles of samples in milliseconds.
    pub fn of(samples: &[f64]) -> Timing {
        let mut s = samples.to_vec();
        s.sort_by(f64::total_cmp);
        let at = |p: f64| {
            let i = (p * s.len() as f64).ceil() as usize;
            s.get(i.max(1) - 1).map_or(0.0, |x| (x * 1000.0).round() / 1000.0)
        };
        Timing {
            samples: s.len(),
            p50_ms: at(0.5),
            p95_ms: at(0.95),
            max_ms: at(1.0),
        }
    }

    /// The problem when the slowest sample is over a budget, or nothing was measured.
    pub fn over(&self, budget_ms: f64) -> Option<String> {
        if self.samples == 0 {
            return Some("no time was measured".into());
        }
        (self.max_ms > budget_ms).then(|| {
            format!(
                "the slowest first Russian answer took {:.1} ms, the budget is {budget_ms} ms",
                self.max_ms
            )
        })
    }
}

/// Makes the search index of a closed store look like one of an older lb, so its next opening
/// has to index every record again; the records stay as they are.
pub fn age_search_index(store: &Path) -> Result<()> {
    let conn = Connection::open(store)?;
    conn.execute_batch("DELETE FROM chunks_fts; UPDATE meta SET value = '1' WHERE key = 'fts';")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(s: &str) -> Vec<String> {
        s.split_whitespace().map(Into::into).collect()
    }

    fn question(id: &str, split: Split, expect: &str) -> Question {
        Question {
            id: id.into(),
            split,
            tag: "title".into(),
            ru: format!("ru {id}"),
            en: format!("en {id}"),
            expect: keys(expect),
        }
    }

    #[test]
    fn places_and_records_are_counted_apart() {
        let got = keys("a a b b c c d");
        assert_eq!(rank(&got, &keys("c"), Count::Records), Some(3));
        assert_eq!(rank(&got, &keys("c"), Count::Places), Some(5));
        assert_eq!(rank(&got, &keys("d"), Count::Records), Some(4));
        assert_eq!(rank(&got, &keys("d"), Count::Places), Some(7), "copies hide d");
        assert_eq!(
            rank(&got, &keys("x a"), Count::Records),
            Some(1),
            "any expected key counts"
        );
        assert_eq!(rank(&[], &keys("a"), Count::Records), None);
        assert_eq!(
            rank(&keys("main:a a"), &keys("a"), Count::Records),
            Some(2),
            "a key of another memory is another key"
        );
    }

    /// Four questions by hand: first, third, sixth and not found.
    #[test]
    fn scores_are_as_counted_by_hand() {
        let qs = [
            question("q1", Split::Development, "a"),
            question("q2", Split::Development, "c"),
            question("q3", Split::HeldOut, "f"),
            question("q4", Split::HeldOut, "z"),
        ];
        let q = evaluate(&qs, Count::Records, |lang, q| {
            Ok(match (lang, q.id.as_str()) {
                (Lang::En, _) => Vec::new(),
                _ => keys("a b c d e f"),
            })
        })
        .unwrap();
        let s = &q.ru;
        assert_eq!(
            (s.combined.questions, s.combined.hits_at_1, s.combined.hits_at_5),
            (4, 1, 2)
        );
        assert_eq!((s.combined.hit_at_1, s.combined.hit_at_5), (0.25, 0.5));
        assert_eq!((s.development.hit_at_1, s.development.hit_at_5), (0.5, 1.0));
        assert_eq!((s.held_out.hit_at_1, s.held_out.hit_at_5), (0.0, 0.0));
        assert_eq!(s.development.not_first, vec!["q2"]);
        let missed: Vec<&str> = s.combined.missed.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(missed, vec!["q3", "q4"]);
        assert_eq!(s.combined.missed[0].got, keys("a b c d e"));
        assert_eq!(q.en.combined.hits_at_5, 0, "empty answers are misses");
        assert_eq!(q.en.combined.missed.len(), 4);
        assert!(!q.goal_met());
    }

    #[test]
    fn the_goal_needs_both_languages_and_every_part() {
        let qs = [
            question("q1", Split::Development, "a"),
            question("q2", Split::HeldOut, "a"),
        ];
        let all = evaluate(&qs, Count::Records, |_, _| Ok(keys("a"))).unwrap();
        assert!(all.goal_met());
        let one = evaluate(&qs, Count::Records, |l, q| {
            Ok(keys(if l == Lang::Ru && q.id == "q2" { "b" } else { "a" }))
        })
        .unwrap();
        assert!(!one.goal_met());
        assert!(!Quality::default().goal_met(), "no questions reach no goal");
    }

    #[test]
    fn percentiles_are_nearest_rank() {
        let hundred: Vec<f64> = (1..=100).rev().map(f64::from).collect();
        let t = Timing::of(&hundred);
        assert_eq!((t.samples, t.p50_ms, t.p95_ms, t.max_ms), (100, 50.0, 95.0, 100.0));
        let t = Timing::of(&[7.0]);
        assert_eq!((t.p50_ms, t.p95_ms, t.max_ms), (7.0, 7.0, 7.0));
        assert_eq!(Timing::of(&[]).samples, 0);
    }

    #[test]
    fn the_gate_refuses_less_and_slower() {
        let qs = [
            question("q1", Split::Development, "a"),
            question("q2", Split::Development, "b"),
        ];
        let floors = [Floor {
            lang: Lang::Ru,
            split: Split::Development,
            hits_at_1: 1,
            hits_at_5: 2,
        }];
        let good = evaluate(&qs, Count::Records, |_, _| Ok(keys("a b"))).unwrap();
        assert_eq!(below_floors(&good, &floors), Vec::<String>::new());
        let less = evaluate(&qs, Count::Records, |_, _| Ok(keys("a"))).unwrap();
        assert_eq!(below_floors(&less, &floors).len(), 1);
        let none = evaluate(&qs, Count::Records, |_, _| Ok(Vec::new())).unwrap();
        assert_eq!(below_floors(&none, &floors).len(), 2);
        assert!(!below_floors(&good, &[]).is_empty(), "no floors pass nothing");

        assert_eq!(Timing::of(&[10.0, 300.0]).over(300.0), None);
        assert!(
            Timing::of(&[10.0, 300.1]).over(300.0).is_some(),
            "one slow answer is enough"
        );
        assert!(Timing::of(&[]).over(300.0).is_some());
    }

    #[test]
    fn the_corpus_is_the_same_every_time() {
        let a = Corpus::bundled().unwrap();
        let b = Corpus::bundled().unwrap();
        assert_eq!((a.digest.as_str(), &a.records), (b.digest.as_str(), &b.records));
        // A change of the frozen corpus needs a new version and a new baseline.
        assert_eq!((a.version, a.digest.as_str()), (1, "0f617b9cec56731fc12be2fa"));
        assert_eq!(a.records.len(), 1000);
        assert!(a.questions.len() >= 50);
        let state: BTreeMap<&str, State> = a.records.iter().map(|r| (r.key.as_str(), r.state)).collect();
        assert_eq!(state.len(), 1000, "every key is there once");
        for q in &a.questions {
            for k in &q.expect {
                assert_eq!(state.get(k.as_str()), Some(&State::Active), "{} expects {k}", q.id);
            }
            assert!(q.en.is_ascii() && !q.ru.is_ascii(), "{}", q.id);
        }
        for split in [Split::Development, Split::HeldOut] {
            assert!(a.questions.iter().filter(|q| q.split == split).count() >= 25);
        }
        assert!(a.records.iter().any(|r| r.state == State::Replaced));
        let problems = crate::validate(&crate::Config::parse("").unwrap(), &a.areas, &a.records);
        assert_eq!(problems, Vec::new());
    }
}
