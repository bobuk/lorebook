//! What makes memory need cleaning (decision 30): lb only points at it; an agent cleans.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;

use crate::Result;
use crate::config::Config;
use crate::conflict::is_link;
use crate::model::{Record, State};
use crate::stems::stems;
use crate::store::{Filter, Store};
use crate::validate::validate;

/// One thing to clean.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Hint {
    /// over_limit, one_sided_replace, ambiguous_conflict, missing_side, cites_replaced, maybe_duplicate.
    pub rule: String,
    pub keys: Vec<String>,
    pub message: String,
}

/// The numbers cited in prose: "decision 4", "decisions 3, 4 and 7", "decisions 38-41".
pub fn cited_numbers(text: &str, word: &str) -> Vec<u64> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find(word) {
        let ok = rest[..at].chars().next_back().is_none_or(|c| !c.is_alphanumeric());
        rest = &rest[at + word.len()..];
        if !ok {
            continue;
        }
        let mut r = rest.strip_prefix('s').unwrap_or(rest);
        while let Some(sep) = [", ", " and ", ",", " ", "-", "–"]
            .into_iter()
            .find(|s| r.starts_with(s) && r[s.len()..].starts_with(|c: char| c.is_ascii_digit()))
        {
            let digits = r[sep.len()..].chars().take_while(char::is_ascii_digit).count();
            let Ok(n) = r[sep.len()..sep.len() + digits].parse::<u64>() else {
                break;
            };
            if (sep == "-" || sep == "–")
                && let Some(&from) = out.last()
                && n > from
                && n - from < 100
            {
                out.extend(from + 1..=n);
            } else {
                out.push(n);
            }
            r = &r[sep.len() + digits..];
        }
        rest = r;
    }
    out
}

fn title_stems(r: &Record) -> BTreeSet<String> {
    stems(&r.title)
        .split(' ')
        .filter(|w| w.len() > 2)
        .map(String::from)
        .collect()
}

/// The cleaning hints of a memory; cheap enough to run on every lb check.
pub fn hints(cfg: &Config, store: &Store) -> Result<Vec<Hint>> {
    let areas = store.areas()?;
    let all = store.records(&Filter {
        all: true,
        ..Filter::default()
    })?;
    let mut out = Vec::new();
    for p in validate(cfg, &areas, &all) {
        if !p.fatal {
            out.push(Hint {
                rule: p.rule.to_string(),
                keys: vec![p.key.clone()],
                message: p.message,
            });
        }
    }
    let by_key: BTreeMap<&str, &Record> = all.iter().map(|r| (r.key.as_str(), r)).collect();
    // Specs that cite replaced records of numbered kinds.
    for spec in all.iter().filter(|r| r.kind == "spec" && r.state == State::Active) {
        for (kind, def) in cfg.kinds.iter().filter(|(_, d)| d.numbered()) {
            let mut seen = BTreeSet::new();
            for n in cited_numbers(&spec.body, kind) {
                let key = def.key_template().render(&n.to_string());
                if !seen.insert(key.clone()) {
                    continue;
                }
                if let Some(r) = by_key.get(key.as_str())
                    && r.state == State::Replaced
                {
                    out.push(Hint {
                        rule: "cites_replaced".into(),
                        keys: vec![spec.key.clone(), key.clone()],
                        message: format!(
                            "{} cites {kind} {n}, which {} replaced",
                            spec.key,
                            r.replaced_by.as_deref().unwrap_or("another record")
                        ),
                    });
                }
            }
        }
    }
    // Active records of one kind and area whose titles share most of their stems.
    let active: Vec<(&Record, BTreeSet<String>)> = all
        .iter()
        // Titles of lessons are their cues, not what they say.
        .filter(|r| {
            r.state == State::Active
                && r.kind != "spec"
                && !is_link(r)
                && !r.extra.keys().any(|k| k.starts_with("cue_"))
        })
        .map(|r| (r, title_stems(r)))
        .filter(|(_, s)| s.len() >= 2)
        .collect();
    for (i, (a, sa)) in active.iter().enumerate() {
        for (b, sb) in &active[i + 1..] {
            if a.kind != b.kind || a.area != b.area {
                continue;
            }
            let common = sa.intersection(sb).count();
            // Most of the shorter title, and half of the longer one.
            let (short, long) = (sa.len().min(sb.len()), sa.len().max(sb.len()));
            if common >= 2 && common * 10 >= short * 8 && common * 2 >= long {
                out.push(Hint {
                    rule: "maybe_duplicate".into(),
                    keys: vec![a.key.clone(), b.key.clone()],
                    message: format!("{} «{}» and {} «{}» may say the same", a.key, a.title, b.key, b.title),
                });
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::cited_numbers;

    #[test]
    fn citations_are_read() {
        assert_eq!(
            cited_numbers(
                "x (decision 4); (decisions 3, 5 and 7) (decisions 38-40) indecision 9",
                "decision"
            ),
            vec![4, 3, 5, 7, 38, 39, 40]
        );
    }
}
