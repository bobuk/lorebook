//! The import of cm's export (decision 20): mechanical, into an lb memory. Old versions
//! (cm's history/ folder) stay in cm's git history.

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
    /// Files that were not read, with why.
    pub skipped: Vec<Finding>,
}

/// Loads cm's export at `src` into the store next to what it holds. `cfg` must know cm's
/// kinds. Versions are sealed again, as lb seals them (decision 34). Refused when a key or
/// an area is already in the store.
pub fn import_cm(cfg: &Config, store: &mut Store, src: &Path) -> Result<Imported> {
    let files = read_files(src)?;
    let l = parse(cfg, &files);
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
        skipped: l.bad.clone(),
    };
    areas.extend(l.areas);
    let mut new = l.records;
    // lb keeps both sides of a replace (validate: one_sided_replace).
    let pairs: Vec<(String, String)> = new
        .iter()
        .filter_map(|r| r.replaced_by.clone().map(|by| (by, r.key.clone())))
        .collect();
    for (by, old) in pairs {
        // Not when the older record already leads to the newer one (a cycle).
        if reaches(&new, &old, &by) {
            continue;
        }
        if let Some(r) = new.iter_mut().find(|r| r.key == by)
            && !r.replaces.contains(&old)
        {
            r.replaces.push(old);
            report.links_completed += 1;
        }
    }
    for mut r in new {
        r.version = r.content_version();
        records.push(r);
    }
    store.load(cfg, &areas, &records)?;
    Ok(report)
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
