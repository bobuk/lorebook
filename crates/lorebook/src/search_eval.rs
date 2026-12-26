//! `lb search-eval`: search measured on the bundled corpus, in a temporary folder of its own.
//! The scoring is lorebook-core's; this file makes the folders, starts the processes and
//! prints. It never looks for the memory of the folder it was started in.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

use anyhow::{Context as _, Result, bail};
use lorebook_core::search_eval::{
    Corpus, Count, EVALUATOR_VERSION, FIRST_ANSWER_BUDGET_MS, FLOORS, GOAL_HIT_AT_5, Lang, Quality, SHOWN_FLOORS,
    Score, Timing, age_search_index, below_floors, evaluate, rank,
};
use lorebook_core::{Config, INIT_TEXT, Query, Store, search_many};
use serde_json::{Value, json};

use crate::ctx::CONFIG;
use crate::fail::Fail;
use crate::out::Out;

/// Fresh copies of the prepared memory, one first answer each.
const FIRST: usize = 12;
/// How often a first answer over the budget is asked in all, each time on a new copy. A machine
/// that pauses only adds time, and not every time; a slow lb is slow in every try.
const TRIES: usize = 3;
/// Preparations of the index, and first openings of a store with an old index.
const PREPARED: usize = 3;

fn ms(from: Instant) -> f64 {
    from.elapsed().as_secs_f64() * 1000.0
}

/// A temporary project that holds the corpus.
struct Project {
    home: PathBuf,
    dir: PathBuf,
}

impl Project {
    fn store(&self) -> PathBuf {
        self.dir.join(".git/lorebook/store.db")
    }

    /// A child that sees only the temporary folders, whatever git and home this process has.
    fn child(&self, program: &Path) -> Command {
        let mut c = Command::new(program);
        c.current_dir(&self.dir)
            .env("HOME", &self.home)
            .env("XDG_DATA_HOME", self.home.join("data"))
            .env("GIT_CONFIG_GLOBAL", self.home.join("gitconfig"))
            .env("GIT_CONFIG_NOSYSTEM", "1");
        for v in [
            "GIT_DIR",
            "GIT_WORK_TREE",
            "GIT_INDEX_FILE",
            "GIT_COMMON_DIR",
            "GIT_PREFIX",
        ] {
            c.env_remove(v);
        }
        c
    }

    fn run(&self, program: &Path, args: &[&str]) -> Result<Vec<u8>> {
        let out = self
            .child(program)
            .args(args)
            .output()
            .with_context(|| format!("cannot start {}", program.display()))?;
        if !out.status.success() {
            bail!("{args:?} failed: {}", String::from_utf8_lossy(&out.stderr).trim());
        }
        Ok(out.stdout)
    }

    /// The time and the keys, in shown order, of one `lb search` in a fresh process: from its
    /// launch until its whole answer is read.
    fn search(&self, lb: &Path, text: &str) -> Result<(f64, Vec<String>)> {
        let start = Instant::now();
        let out = self.run(lb, &["search", "--json", "--", text])?;
        let time = ms(start);
        let v: Value = serde_json::from_slice(&out)?;
        let hits = v["hits"].as_array().context("lb search gave no hits list")?;
        Ok((
            time,
            hits.iter().filter_map(|h| h["key"].as_str().map(Into::into)).collect(),
        ))
    }

    /// A copy with the same modification times, so its store is as prepared as this one.
    fn copy(&self, to: &Path) -> Result<Project> {
        copy_tree(&self.dir, to)?;
        Ok(Project {
            home: self.home.clone(),
            dir: to.to_path_buf(),
        })
    }
}

fn copy_tree(from: &Path, to: &Path) -> Result<()> {
    std::fs::create_dir_all(to)?;
    for e in std::fs::read_dir(from)? {
        let e = e?;
        let target = to.join(e.file_name());
        if e.file_type()?.is_dir() {
            copy_tree(&e.path(), &target)?;
        } else {
            std::fs::copy(e.path(), &target)?;
            let time = e.metadata()?.modified()?;
            std::fs::File::options().write(true).open(&target)?.set_modified(time)?;
        }
    }
    Ok(())
}

/// The corpus as a project on disk, with its export and no store yet.
fn project(tmp: &Path, corpus: &Corpus, cfg: &Config) -> Result<Project> {
    let p = Project {
        home: tmp.join("home"),
        dir: tmp.join("memory"),
    };
    std::fs::create_dir_all(&p.home)?;
    std::fs::create_dir_all(&p.dir)?;
    p.run(Path::new("git"), &["init", "-q"])?;
    std::fs::write(p.dir.join(CONFIG), INIT_TEXT)?;
    let mut s = Store::in_memory(cfg)?;
    s.load(cfg, &corpus.areas, &corpus.records)?;
    let files = s.export(cfg)?;
    s.write_export(&p.dir.join(&cfg.root), &files)?;
    Ok(p)
}

fn ask(text: &str) -> Query {
    Query {
        text: text.into(),
        ..Query::default()
    }
}

/// What fresh processes gave.
struct Measured {
    times: Value,
    /// The quality of the answers that were timed.
    shown: Quality,
    first: Timing,
    /// Whether every first answer is the one the same question gets later.
    steady: bool,
}

fn measure(tmp: &Path, p: &Project, corpus: &Corpus, cfg: &Config, lb: &Path, budget_ms: f64) -> Result<Measured> {
    let mut prepare = Vec::new();
    for i in 0..PREPARED {
        let fresh = p.copy(&tmp.join(format!("prepare-{i}")))?;
        let start = Instant::now();
        fresh.run(lb, &["sync"])?;
        prepare.push(ms(start));
    }
    p.run(lb, &["sync"])?;

    let mut first = Vec::new();
    let mut first_keys = Vec::new();
    let mut slow_tries = Vec::new();
    for (i, q) in corpus.questions.iter().take(FIRST).enumerate() {
        let mut best = f64::INFINITY;
        for t in 0..TRIES {
            let fresh = p.copy(&tmp.join(format!("first-{i}-{t}")))?;
            let (time, keys) = fresh.search(lb, &q.ru)?;
            first_keys.push((i, keys));
            best = best.min(time);
            if time <= budget_ms {
                break;
            }
            slow_tries.push((time * 1000.0).round() / 1000.0);
        }
        first.push(best);
    }
    let mut old = Vec::new();
    for (i, q) in corpus.questions.iter().take(PREPARED).enumerate() {
        let aged = p.copy(&tmp.join(format!("old-{i}")))?;
        age_search_index(&aged.store())?;
        old.push(aged.search(lb, &q.ru)?.0);
    }
    let (mut ru, mut en) = (Vec::new(), Vec::new());
    let mut answers = Vec::new();
    for q in &corpus.questions {
        for lang in [Lang::Ru, Lang::En] {
            let (time, keys) = p.search(lb, q.text(lang))?;
            match lang {
                Lang::Ru => ru.push(time),
                Lang::En => en.push(time),
            }
            answers.push(keys);
        }
    }
    // Answers alternate: Russian, English.
    let steady = first_keys.iter().all(|(i, keys)| *keys == answers[2 * i]);
    let first_hits = corpus.questions[..first.len()]
        .iter()
        .zip(answers.iter().step_by(2))
        .filter(|(q, k)| rank(k, &q.expect, Count::Places).is_some_and(|r| r <= 5))
        .count();
    let mut answers = answers.into_iter();
    let shown = evaluate(&corpus.questions, Count::Places, |_, _| {
        Ok(answers.next().unwrap_or_default())
    })?;

    let start = Instant::now();
    let store = Store::open(&p.store(), cfg)?;
    let open = ms(start);
    let mut library = [Vec::new(), Vec::new()];
    for q in &corpus.questions {
        for (lang, times) in [Lang::Ru, Lang::En].into_iter().zip(&mut library) {
            let start = Instant::now();
            store.search(&ask(q.text(lang)))?;
            times.push(ms(start));
        }
    }
    let first = Timing::of(&first);
    let times = json!({
        "first_russian_answer": first,
        "first_russian_answers_hit_at_5": first_hits,
        "first_russian_answers_slow_tries_ms": slow_tries,
        "repeated_russian_answers": Timing::of(&ru),
        "repeated_english_answers": Timing::of(&en),
        "library_open_ms": (open * 1000.0).round() / 1000.0,
        "library_first_russian_call_ms": (library[0][0] * 1000.0).round() / 1000.0,
        "library_russian_calls": Timing::of(&library[0]),
        "library_english_calls": Timing::of(&library[1]),
        "index_preparation": Timing::of(&prepare),
        "first_answer_of_an_old_store": Timing::of(&old),
    });
    Ok(Measured {
        times,
        shown,
        first,
        steady,
    })
}

fn line(name: &str, s: &Score) -> String {
    let mut out = format!(
        "  {name:<12} Hit@1 {}/{} ({:.0}%)  Hit@5 {}/{} ({:.0}%)\n",
        s.hits_at_1,
        s.questions,
        s.hit_at_1 * 100.0,
        s.hits_at_5,
        s.questions,
        s.hit_at_5 * 100.0
    );
    if name != "combined" {
        for m in &s.missed {
            out += &format!("    missed {} «{}» → {}\n", m.id, m.question, m.expect.join(", "));
        }
    }
    out
}

fn quality_text(title: &str, q: &Quality) -> String {
    let mut s = format!("{title}\n");
    for (name, x) in [("Russian", &q.ru), ("English", &q.en)] {
        s += &format!(" {name}\n");
        s += &line("development", &x.development);
        s += &line("held out", &x.held_out);
        s += &line("combined", &x.combined);
    }
    s
}

pub fn run(o: &Out, timings: bool, check: bool, budget_ms: f64, revision: Option<String>) -> Result<()> {
    if !(budget_ms > 0.0 && budget_ms <= FIRST_ANSWER_BUDGET_MS) {
        bail!(Fail::new(
            2,
            format!("--budget-ms is above 0 and at most {FIRST_ANSWER_BUDGET_MS}")
        ));
    }
    let corpus = Corpus::bundled()?;
    let cfg = Config::parse(INIT_TEXT)?;
    let tmp = tempfile::tempdir()?;
    let mut problems = Vec::new();

    let mut store = Store::in_memory(&cfg)?;
    store.load(&cfg, &corpus.areas, &corpus.records)?;
    let records = evaluate(&corpus.questions, Count::Records, |lang, q| {
        let hits = store.search_records(&ask(q.text(lang)))?;
        Ok(hits.into_iter().map(|h| h.key).collect())
    })?;
    let mut shown = evaluate(&corpus.questions, Count::Places, |lang, q| {
        let hits = search_many(&[(None, &store)], &ask(q.text(lang)))?;
        Ok(hits.into_iter().map(|(_, h)| h.key).collect())
    })?;

    let mut times = Value::Null;
    if timings {
        let p = project(tmp.path(), &corpus, &cfg)?;
        let lb = std::env::current_exe()?;
        let m = measure(tmp.path(), &p, &corpus, &cfg, &lb, budget_ms)?;
        if m.shown != shown {
            problems.push("lb search answered otherwise than the library".to_string());
        }
        if !m.steady {
            problems.push("a first answer differs from a later one".to_string());
        }
        shown = m.shown;
        problems.extend(m.first.over(budget_ms));
        times = m.times;
    }
    for (what, q, floors) in [("records", &records, FLOORS), ("shown places", &shown, SHOWN_FLOORS)] {
        problems.extend(below_floors(q, floors).into_iter().map(|p| format!("{what}: {p}")));
    }
    let goal_met = records.goal_met() && shown.goal_met();

    let mut text = format!(
        "corpus {} ({}): {} records, {} question pairs\n",
        corpus.version,
        corpus.digest,
        corpus.records.len(),
        corpus.questions.len()
    );
    text += &quality_text("Records, each once", &records);
    text += &quality_text("Places as lb search shows them", &shown);
    text += &format!(
        "goal: Hit@5 of at least {:.0}% everywhere: {}\n",
        GOAL_HIT_AT_5 * 100.0,
        if goal_met { "met" } else { "not met" }
    );
    if let Some(t) = times.as_object() {
        text += "Times, ms\n";
        for (k, v) in t {
            let name = k.replace('_', " ");
            text += &match v.as_object() {
                Some(v) => format!(
                    "  {name}: p50 {} · p95 {} · max {} ({} samples)\n",
                    v["p50_ms"], v["p95_ms"], v["max_ms"], v["samples"]
                ),
                None => format!("  {name}: {v}\n"),
            };
        }
    }
    for p in &problems {
        text += &format!("problem: {p}\n");
    }
    o.print(
        &json!({
            "schema": 1,
            "evaluator_version": EVALUATOR_VERSION,
            "revision": revision,
            "lb_version": env!("CARGO_PKG_VERSION"),
            "corpus": {
                "version": corpus.version,
                "digest": corpus.digest,
                "records": corpus.records.len(),
                "question_pairs": corpus.questions.len(),
            },
            "search": { "limit": 8, "per_record": 2, "language": cfg.search.language },
            "build": if cfg!(debug_assertions) { "debug" } else { "release" },
            "machine": {
                "os": std::env::consts::OS,
                "arch": std::env::consts::ARCH,
                "threads": std::thread::available_parallelism().map(usize::from).unwrap_or(0),
            },
            "goal_hit_at_5": GOAL_HIT_AT_5,
            "goal_met": goal_met,
            "records": records,
            "shown": shown,
            "budget_ms": budget_ms,
            "times": times,
            "problems": problems,
        }),
        &text,
    );
    if check && !problems.is_empty() {
        drop(tmp); // exit runs no destructors
        std::process::exit(4);
    }
    Ok(())
}
