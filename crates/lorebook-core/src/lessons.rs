//! Lessons (plan-cm, part 3), as cm writes them: a numbered record whose cue says when it
//! applies (areas, stacks, role, kind of failure), whose short part is what to do and whose
//! body is `Cue:`, `Lesson:` and `Evidence:` lines. The cue lives in the head as the
//! fields cue_areas, cue_stacks, cue_role, cue_failure and cue_text, so cm's export reads
//! as it is. A lesson is written active at once; it is retired, rewritten on its current
//! version, or an earlier version is brought back.
//!
//! Which roles exist and what counts as evidence is the host's business: lb only asks that
//! the evidence is there.

use serde::Serialize;
use toml::Value;

use crate::config::Config;
use crate::document_import::is_provenance;
use crate::model::{Record, State};
use crate::store::{Edit, New, Store};
use crate::{Error, Result};

/// The kind lessons are written as.
pub const LESSON: &str = "lesson";

/// When a lesson applies. A lesson written before the fields keeps its free text in `text`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Cue {
    pub areas: Vec<String>,
    pub stacks: Vec<String>,
    pub role: Option<String>,
    pub failure: String,
    pub text: String,
}

fn clean_list(list: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for item in list.iter().map(|s| s.trim()).filter(|s| !s.is_empty()) {
        if !out.iter().any(|o| o == item) {
            out.push(item.to_string());
        }
    }
    out
}

fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn norm(s: &str) -> String {
    s.trim().to_lowercase()
}

impl Cue {
    /// Items trimmed, empty items and repeats taken out.
    pub fn cleaned(&self) -> Cue {
        Cue {
            areas: clean_list(&self.areas),
            stacks: clean_list(&self.stacks),
            role: self.role.as_deref().map(one_line).filter(|r| !r.is_empty()),
            failure: one_line(&self.failure),
            text: one_line(&self.text),
        }
    }

    /// Whether every field is empty (the free text is not a field).
    pub fn is_empty(&self) -> bool {
        self.areas.is_empty() && self.stacks.is_empty() && self.role.is_none() && self.failure.is_empty()
    }

    /// The cue as one line, as cm writes it into the title.
    pub fn line(&self) -> String {
        let mut parts = Vec::new();
        if !self.areas.is_empty() {
            parts.push(format!("area: {}", self.areas.join(", ")));
        }
        if !self.stacks.is_empty() {
            parts.push(format!("stack: {}", self.stacks.join(", ")));
        }
        if let Some(r) = &self.role {
            parts.push(format!("role: {r}"));
        }
        if !self.failure.is_empty() {
            parts.push(format!("failure: {}", self.failure));
        }
        if !self.text.is_empty() {
            parts.push(self.text.clone());
        }
        parts.join("; ")
    }

    /// The head fields of the cue.
    pub fn to_extra(&self) -> toml::Table {
        let mut t = toml::Table::new();
        let list = |v: &[String]| Value::Array(v.iter().cloned().map(Value::String).collect());
        if !self.areas.is_empty() {
            t.insert("cue_areas".into(), list(&self.areas));
        }
        if !self.stacks.is_empty() {
            t.insert("cue_stacks".into(), list(&self.stacks));
        }
        if let Some(r) = &self.role {
            t.insert("cue_role".into(), Value::String(r.clone()));
        }
        if !self.failure.is_empty() {
            t.insert("cue_failure".into(), Value::String(self.failure.clone()));
        }
        if !self.text.is_empty() {
            t.insert("cue_text".into(), Value::String(self.text.clone()));
        }
        t
    }

    /// The cue of a record: its head fields, else (a lesson written before the fields) its
    /// title as the free text.
    pub fn of(r: &Record) -> Cue {
        let list = |k: &str| -> Vec<String> {
            r.extra
                .get(k)
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect())
                .unwrap_or_default()
        };
        let text = |k: &str| r.extra.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
        let cue = Cue {
            areas: list("cue_areas"),
            stacks: list("cue_stacks"),
            role: r.extra.get("cue_role").and_then(Value::as_str).map(String::from),
            failure: text("cue_failure"),
            text: text("cue_text"),
        };
        if cue.is_empty() && cue.text.is_empty() {
            Cue {
                text: one_line(&r.title),
                ..Cue::default()
            }
        } else {
            cue
        }
    }
}

/// A lesson to write.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NewLesson {
    pub cue: Cue,
    /// What to do.
    pub lesson: String,
    /// What showed it (cm: the Runs and Tickets).
    pub evidence: String,
    pub author: String,
    pub human: bool,
    /// YYYY-MM-DD.
    pub at: String,
}

impl NewLesson {
    pub fn body(&self) -> String {
        format!(
            "Cue: {}\nLesson: {}\nEvidence: {}",
            self.cue.line(),
            self.lesson.trim(),
            self.evidence.trim()
        )
    }

    /// The lesson a record was written from, to change a part of it; its author and date are
    /// for the new version. `None` when the body has not the form lb and cm write, so
    /// nothing written by hand gets lost.
    pub fn of(r: &Record) -> Option<NewLesson> {
        let cue = Cue::of(r);
        let lesson = r.short.trim();
        let head = format!("Cue: {}\nLesson: {lesson}\nEvidence:", cue.line());
        let evidence = r.body.strip_prefix(&head)?;
        (r.kind == LESSON && !lesson.is_empty()).then(|| NewLesson {
            lesson: lesson.into(),
            evidence: evidence.trim().into(),
            cue,
            ..NewLesson::default()
        })
    }

    /// The record of this lesson, whose cue is cleaned.
    pub(crate) fn record(&self) -> New {
        New {
            kind: LESSON.into(),
            area: self.cue.areas.first().cloned(),
            title: self.cue.line(),
            short: self.lesson.trim().to_string(),
            body: self.body(),
            author: self.author.clone(),
            human: self.human,
            at: self.at.clone(),
            extra: self.cue.to_extra(),
            ..New::default()
        }
    }
}

/// What a lesson tells to do, without its cue and its evidence; `None` when the record is
/// not a lesson. A lesson written by hand has its text anywhere in the short part or the body.
pub(crate) fn instruction(r: &Record) -> Option<String> {
    if r.kind != LESSON {
        return None;
    }
    if let Some(l) = NewLesson::of(r) {
        return Some(l.lesson);
    }
    let told: Vec<&str> = r
        .body
        .lines()
        .filter(|l| !l.starts_with("Cue:") && !l.starts_with("Evidence:"))
        .map(|l| l.strip_prefix("Lesson:").unwrap_or(l))
        .collect();
    let body = told.join("\n").trim().to_string();
    Some(match r.short.trim() {
        "" => body,
        short if body.is_empty() || body.contains(short) || short.contains(&body) => short.to_string(),
        short => format!("{short}\n{body}"),
    })
}

/// A lesson as it is read back.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Lesson {
    pub key: String,
    pub version: String,
    pub state: State,
    pub cue: Cue,
    pub lesson: String,
    pub evidence: String,
    pub author: String,
    pub human: bool,
    pub at: String,
}

impl Lesson {
    pub fn of(r: &Record) -> Lesson {
        let evidence = r
            .body
            .lines()
            .rev()
            .find_map(|l| l.strip_prefix("Evidence:"))
            .unwrap_or_default()
            .trim()
            .to_string();
        Lesson {
            key: r.key.clone(),
            version: r.version.clone(),
            state: r.state,
            cue: Cue::of(r),
            lesson: r.short_text(),
            evidence,
            author: r.author.clone(),
            human: r.human,
            at: r.at.clone(),
        }
    }
}

/// The work a lesson may fit.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Work {
    pub role: Option<String>,
    pub areas: Vec<String>,
    pub stacks: Vec<String>,
    pub failure: Option<String>,
}

/// How many cue fields matched the work; `None` when a set field did not. A cue with no
/// field set names no work and fits none.
pub fn score(cue: &Cue, work: &Work) -> Option<usize> {
    if cue.is_empty() {
        return None;
    }
    let mut matched = 0;
    if let Some(r) = &cue.role {
        if Some(norm(r)) != work.role.as_deref().map(norm) {
            return None;
        }
        matched += 1;
    }
    if !cue.failure.is_empty() {
        if Some(norm(&cue.failure)) != work.failure.as_deref().map(norm) {
            return None;
        }
        matched += 1;
    }
    for (list, have) in [(&cue.areas, &work.areas), (&cue.stacks, &work.stacks)] {
        if list.is_empty() {
            continue;
        }
        let have: Vec<String> = have.iter().map(|h| norm(h)).collect();
        if !list.iter().any(|x| have.contains(&norm(x))) {
            return None;
        }
        matched += 1;
    }
    Some(matched)
}

impl Store {
    fn checked(&self, l: &NewLesson) -> Result<NewLesson> {
        let l = NewLesson {
            cue: l.cue.cleaned(),
            ..l.clone()
        };
        if l.cue.is_empty() {
            return Err(Error::Rule(
                "a lesson needs a cue: set at least one of area, stack, role or failure".into(),
            ));
        }
        if l.lesson.trim().is_empty() {
            return Err(Error::Rule("a lesson needs its text: what to do".into()));
        }
        if l.evidence.trim().is_empty() {
            return Err(Error::Rule("a lesson needs evidence: what showed it".into()));
        }
        for a in &l.cue.areas {
            self.area(a)?;
        }
        Ok(l)
    }

    /// The record of a lesson, checked: for a caller that adds what a lesson has not, such as
    /// the lesson it replaces, before [`Store::add`].
    pub fn lesson_record(&self, l: &NewLesson) -> Result<New> {
        Ok(self.checked(l)?.record())
    }

    /// The change that makes a record this lesson, checked: for [`Store::edit`].
    pub fn lesson_edit(&self, key: &str, l: &NewLesson) -> Result<Edit> {
        let l = self.checked(l)?;
        let mut extra = l.cue.to_extra();
        // A new text does not change where an imported lesson came from.
        let cur = self.record(key)?;
        extra.extend(cur.extra.into_iter().filter(|(k, _)| is_provenance(k)));
        Ok(Edit {
            extra: Some(extra),
            title: Some(l.cue.line()),
            short: Some(l.lesson.trim().to_string()),
            body: Some(l.body()),
            area: Some(l.cue.areas.first().cloned().unwrap_or_default()),
            author: l.author.clone(),
            human: l.human,
            at: l.at.clone(),
            ..Edit::default()
        })
    }

    /// Writes a lesson, active at once, with the next lesson number (above the floor).
    pub fn write_lesson(&mut self, cfg: &Config, l: &NewLesson) -> Result<Record> {
        cfg.kind(LESSON)?;
        let n = self.lesson_record(l)?;
        Ok(self.add(cfg, n)?.record)
    }

    /// A new version of a lesson, only while its current version is `base`.
    pub fn rewrite_lesson(&mut self, cfg: &Config, key: &str, base: &str, l: &NewLesson) -> Result<Record> {
        let e = self.lesson_edit(key, l)?;
        Ok(self.edit(cfg, key, base, e)?.record)
    }

    /// Brings an earlier version of a lesson back as its new current version (cm's Undo),
    /// and the lesson back from retirement. The text is copied as it was.
    pub fn bring_back_version(&mut self, cfg: &Config, key: &str, version: &str, at: &str) -> Result<Record> {
        let old = self
            .versions(key)?
            .into_iter()
            .find(|v| v.version == version)
            .ok_or_else(|| Error::NotFound(format!("{key} {version}")))?;
        self.bring_back(key)?;
        let cur = self.record(key)?;
        let ch = self.edit(
            cfg,
            key,
            &cur.version,
            Edit {
                extra: Some(old.extra.clone()),
                title: Some(old.title.clone()),
                short: Some(old.short.clone()),
                body: Some(old.body.clone()),
                area: Some(old.area.clone().unwrap_or_default()),
                author: old.author.clone(),
                human: old.human,
                at: at.into(),
                ..Edit::default()
            },
        )?;
        Ok(ch.record)
    }

    /// The active lessons, newest first.
    pub fn lessons(&self) -> Result<Vec<Lesson>> {
        Ok(self
            .journal(Some(LESSON), 0)?
            .iter()
            .filter(|r| r.state == State::Active)
            .map(Lesson::of)
            .collect())
    }

    /// The lessons that fit a piece of work (cm's rule): every set cue field matched; more
    /// matched fields first, then newer, then by key; at most `limit` (0 means 5).
    pub fn fitting_lessons(&self, work: &Work, limit: usize) -> Result<Vec<Lesson>> {
        let limit = if limit == 0 { 5 } else { limit };
        let mut found: Vec<(usize, usize, Lesson)> = self
            .lessons()?
            .into_iter()
            .enumerate()
            .filter_map(|(newest, l)| score(&l.cue, work).map(|s| (s, newest, l)))
            .collect();
        found.sort_by(|a, b| {
            b.0.cmp(&a.0)
                .then(b.2.at.cmp(&a.2.at))
                .then(a.1.cmp(&b.1))
                .then(a.2.key.cmp(&b.2.key))
        });
        Ok(found.into_iter().take(limit).map(|(_, _, l)| l).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cue_cleans_and_makes_one_line() {
        let cue = Cue {
            areas: vec![" code ".into(), "memory".into(), "code".into(), " ".into()],
            stacks: vec!["rust".into()],
            role: Some("fix".into()),
            failure: "test  failed".into(),
            text: String::new(),
        }
        .cleaned();
        assert_eq!(
            cue.line(),
            "area: code, memory; stack: rust; role: fix; failure: test failed"
        );
    }

    #[test]
    fn every_set_field_must_match() {
        let cue = Cue {
            stacks: vec!["rust".into()],
            failure: "ticket.red".into(),
            ..Cue::default()
        };
        let work = |stacks: &[&str], failure: Option<&str>| Work {
            stacks: stacks.iter().map(|s| s.to_string()).collect(),
            failure: failure.map(String::from),
            role: Some("fix".into()),
            ..Work::default()
        };
        assert_eq!(score(&cue, &work(&["Rust", "swift"], Some("ticket.red"))), Some(2));
        assert_eq!(score(&cue, &work(&["swift"], Some("ticket.red"))), None);
        assert_eq!(score(&cue, &work(&["rust"], None)), None);
        assert_eq!(
            score(
                &Cue {
                    text: "old".into(),
                    ..Cue::default()
                },
                &work(&["rust"], None)
            ),
            None
        );
    }
}
