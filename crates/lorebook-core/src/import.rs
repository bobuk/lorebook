//! The import of cm's export (decision 20): mechanical, into an lb memory. Old versions
//! (cm's history/ folder) stay in cm's git history.

use std::collections::BTreeMap;
use std::path::Path;

use serde::Serialize;

use crate::config::Config;
use crate::export::{Finding, parse, read_files};
use crate::store::{Filter, Store};
use crate::{Error, Result};

/// What an import did.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Imported {
    pub areas: usize,
    pub records: usize,
    /// Replaces links added where cm wrote only replaced_by on the older record.
    pub links_completed: usize,
    /// Why links dropped because they closed a cycle with replaces (cm allowed them).
    pub why_dropped: Vec<(String, String)>,
    /// Files that were not read, with why.
    pub skipped: Vec<Finding>,
}

/// Loads cm's export at `src` into the store next to what it holds. `cfg` must know cm's
/// kinds. Versions are sealed again, as lb seals them (decision 34). Refused when a key or
/// an area is already in the store.
pub fn import_cm(cfg: &Config, store: &mut Store, src: &Path) -> Result<Imported> {
    let l = parse(cfg, &cm_files(read_files(src)?));
    let mut areas = store.areas()?;
    let mut records = store.records(&Filter {
        all: true,
        ..Filter::default()
    })?;
    let mut taken: Vec<String> = Vec::new();
    for a in &l.areas {
        if areas.iter().any(|x| x.key == a.key) {
            taken.push(format!("area {}", a.key));
        }
    }
    for r in &l.records {
        if records.iter().any(|x| x.key == r.key) {
            taken.push(r.key.clone());
        }
    }
    if !taken.is_empty() {
        let more = if taken.len() > 10 {
            format!(" and {} more", taken.len() - 10)
        } else {
            String::new()
        };
        taken.truncate(10);
        return Err(Error::Rule(format!(
            "already in this memory: {}{more}; import into a memory without them",
            taken.join(", ")
        )));
    }
    let mut report = Imported {
        areas: l.areas.len(),
        records: l.records.len(),
        links_completed: 0,
        why_dropped: Vec::new(),
        skipped: l.bad.clone(),
    };
    areas.extend(l.areas);
    let mut new = l.records;
    report.links_completed = complete_replaces(&mut new);
    report.why_dropped = break_cycles(&mut new);
    for mut r in new {
        r.version = r.content_version();
        records.push(r);
    }
    // A load keeps the records the export never has by itself.
    records.retain(|r| crate::export::exported(cfg, &r.kind));
    store.load(cfg, &areas, &records)?;
    Ok(report)
}

/// cm's export as lb reads it (a host that moves from cm's export to lb's): the older
/// versions in cm's history/ folder are left out (git keeps them).
pub fn cm_files(mut files: BTreeMap<String, String>) -> BTreeMap<String, String> {
    files.retain(|p, _| !p.starts_with("history/"));
    files
}

/// Adds the missing side of each replace (cm wrote only replaced_by on the older record;
/// lb keeps both, validate: one_sided_replace). Returns how many links it added.
pub fn complete_replaces(records: &mut [crate::model::Record]) -> usize {
    let pairs: Vec<(String, String)> = records
        .iter()
        .filter_map(|r| r.replaced_by.clone().map(|by| (by, r.key.clone())))
        .collect();
    let mut added = 0;
    for (by, old) in pairs {
        // Not when the older record already leads to the newer one (a cycle).
        if reaches(records, &old, &by) {
            continue;
        }
        if let Some(r) = records.iter_mut().find(|r| r.key == by)
            && !r.replaces.contains(&old)
        {
            r.replaces.push(old);
            added += 1;
        }
    }
    added
}

/// Drops the why links that close a cycle (cm allowed an older record to name the one that
/// replaces it as its why; lb refuses cycles). Returns the dropped links, (from, to).
pub fn break_cycles(records: &mut [crate::model::Record]) -> Vec<(String, String)> {
    let mut dropped = Vec::new();
    loop {
        let found = records.iter().enumerate().find_map(|(i, r)| {
            r.why
                .iter()
                .find(|w| reaches(records, w, &r.key))
                .map(|w| (i, w.clone()))
        });
        let Some((i, w)) = found else {
            break;
        };
        records[i].why.retain(|x| *x != w);
        dropped.push((records[i].key.clone(), w));
    }
    dropped
}

/// Whether `from` leads to `to` through replaces and why.
fn reaches(records: &[crate::model::Record], from: &str, to: &str) -> bool {
    let mut seen = std::collections::BTreeSet::new();
    let mut stack = vec![from.to_string()];
    while let Some(k) = stack.pop() {
        if k == to {
            return true;
        }
        if !seen.insert(k.clone()) {
            continue;
        }
        if let Some(r) = records.iter().find(|r| r.key == k) {
            stack.extend(r.replaces.iter().chain(&r.why).cloned());
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Record;

    fn rec(key: &str, replaces: &[&str], why: &[&str]) -> Record {
        Record {
            key: key.into(),
            kind: "decision".into(),
            number: None,
            area: None,
            state: crate::State::Active,
            version: String::new(),
            seq: 1,
            base: None,
            author: "a".into(),
            human: false,
            adr: false,
            title: key.into(),
            short: String::new(),
            replaces: replaces.iter().map(|s| s.to_string()).collect(),
            replaced_by: None,
            why: why.iter().map(|s| s.to_string()).collect(),
            refs: Vec::new(),
            at: "2026-12-16".into(),
            body: String::new(),
            extra: toml::Table::new(),
        }
    }

    #[test]
    fn a_why_link_back_to_the_replacing_record_is_dropped() {
        let mut rs = vec![
            rec("d-0370", &["d-0388"], &[]),
            rec("d-0388", &[], &["d-0370", "d-0001"]),
            rec("d-0001", &[], &[]),
        ];
        let dropped = break_cycles(&mut rs);
        assert_eq!(dropped, vec![("d-0388".to_string(), "d-0370".to_string())]);
        assert_eq!(rs[1].why, vec!["d-0001".to_string()]);
        assert!(break_cycles(&mut rs).is_empty());
    }
}
