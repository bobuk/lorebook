//! The rules of a whole memory. A fatal problem makes a write or a load refused; the
//! others are findings of `lb check`.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;

use crate::config::{Config, Var};
use crate::conflict::{CONFLICT, conflicts_in, is_link, malformed, sides_of};
use crate::export::exported;
use crate::model::{Area, Record, State};
use crate::tokens::count;

/// One broken rule.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Problem {
    pub key: String,
    /// A short name of the rule, such as `missing_link`.
    pub rule: &'static str,
    pub message: String,
    pub fatal: bool,
}

fn p(key: &str, rule: &'static str, fatal: bool, message: String) -> Problem {
    Problem {
        key: key.into(),
        rule,
        message,
        fatal,
    }
}

/// Every problem of a memory.
pub fn validate(cfg: &Config, areas: &[Area], records: &[Record]) -> Vec<Problem> {
    let mut out = Vec::new();
    let area_keys: BTreeSet<&str> = areas.iter().map(|a| a.key.as_str()).collect();
    for a in areas {
        if let Some(parent) = &a.parent
            && !area_keys.contains(parent.as_str())
        {
            out.push(p(
                &a.key,
                "missing_area",
                true,
                format!("area {}: the parent area {parent} does not exist", a.key),
            ));
        }
    }
    let mut keys = BTreeMap::new();
    let mut numbers = BTreeMap::new();
    for r in records {
        if keys.insert(r.key.as_str(), r).is_some() {
            out.push(p(&r.key, "duplicate_key", true, format!("{} is there twice", r.key)));
        }
    }
    for r in records {
        let k = &r.key;
        let Some(def) = cfg.kinds.get(&r.kind) else {
            out.push(p(
                k,
                "unknown_kind",
                true,
                format!("{k}: the kind {} is not in lorebook.toml", r.kind),
            ));
            continue;
        };
        let t = def.key_template();
        match (t.value_of(k), t.var) {
            (None, _) => out.push(p(
                k,
                "bad_key",
                true,
                format!("{k}: a {} key looks like {}", r.kind, def.key),
            )),
            (Some(v), Var::Number { .. }) => match (v.parse::<i64>(), r.number) {
                (Ok(n), Some(m)) if n == m => {
                    if let Some(other) = numbers.insert((r.kind.as_str(), n), k) {
                        out.push(p(
                            k,
                            "duplicate_number",
                            true,
                            format!("{k} and {other} have the number {n}"),
                        ));
                    }
                }
                _ => out.push(p(
                    k,
                    "bad_number",
                    true,
                    format!("{k}: the number does not match the key"),
                )),
            },
            (Some(v), Var::Area) => {
                if r.area.as_deref() != Some(v) {
                    out.push(p(k, "bad_key", true, format!("{k}: a {} is keyed by its area", r.kind)));
                }
            }
            (Some(_), Var::Slug) => {}
        }
        if let Some(a) = &r.area
            && !area_keys.contains(a.as_str())
        {
            out.push(p(k, "missing_area", true, format!("{k}: the area {a} does not exist")));
        }
        if r.kind == CONFLICT && (is_link(r) || cfg.conflict_kind().is_ok()) {
            conflict_problems(cfg, r, &keys, &mut out);
        }
        for to in r.replaces.iter().chain(&r.why) {
            if keys.get(to.as_str()).is_some_and(|t| is_link(t)) {
                out.push(p(
                    k,
                    "link_to_conflict",
                    true,
                    format!("{k} links to {to}, which is a conflict: a conflict cannot be replaced or be a why"),
                ));
            }
            if !keys.contains_key(to.as_str()) {
                out.push(p(
                    k,
                    "missing_link",
                    true,
                    format!("{k} links to {to}, which does not exist"),
                ));
            }
        }
        match (&r.state, &r.replaced_by) {
            (State::Replaced, Some(by)) => match keys.get(by.as_str()) {
                None => out.push(p(
                    k,
                    "missing_link",
                    true,
                    format!("{k} is replaced by {by}, which does not exist"),
                )),
                Some(n) if !n.replaces.contains(k) => out.push(p(
                    k,
                    "one_sided_replace",
                    false,
                    format!("{k} says {by} replaces it, but {by} does not list it in replaces"),
                )),
                _ => {}
            },
            (State::Active, Some(by)) => out.push(p(
                k,
                "one_sided_replace",
                false,
                format!("{k} is active but has replaced_by = {by}"),
            )),
            _ => {}
        }
        for old in &r.replaces {
            if let Some(o) = keys.get(old.as_str())
                && o.replaced_by.as_deref() != Some(k.as_str())
            {
                out.push(p(
                    k,
                    "one_sided_replace",
                    false,
                    format!("{k} replaces {old}, but {old} is not marked replaced by it"),
                ));
            }
        }
        if let Some(limit) = def.short_limit {
            let n = count(&r.short_text());
            if n > limit {
                out.push(p(
                    k,
                    "over_limit",
                    false,
                    format!("{k}: the short part has {n} tokens, over {limit}"),
                ));
            }
        }
        if let Some(limit) = def.body_limit {
            let n = count(&r.body);
            if n > limit {
                out.push(p(
                    k,
                    "over_limit",
                    false,
                    format!("{k}: the body has {n} tokens, over {limit}"),
                ));
            }
        }
    }
    // Two links of one pair, from two branches: each keeps its reason until somebody decides.
    let mut open: BTreeMap<[String; 2], Vec<String>> = BTreeMap::new();
    for c in conflicts_in(records).into_iter().filter(|c| c.is_open()) {
        open.entry(c.sides.map(|s| s.key)).or_default().push(c.id);
    }
    for ([a, b], ids) in open.into_iter().filter(|(_, ids)| ids.len() > 1) {
        out.push(p(
            &ids[0],
            "ambiguous_conflict",
            false,
            format!(
                "{a} and {b} are linked by {}, each with its own reason: resolve all but one",
                ids.join(" and ")
            ),
        ));
    }
    for cycle in cycles(&keys) {
        out.push(p(
            &cycle[0],
            "cycle",
            true,
            format!("links make a cycle: {}", cycle.join(" → ")),
        ));
    }
    out
}

/// The problems of one conflict link.
fn conflict_problems(cfg: &Config, r: &Record, keys: &BTreeMap<&str, &Record>, out: &mut Vec<Problem>) {
    let k = &r.key;
    if let Some(what) = malformed(r) {
        out.push(p(k, "bad_conflict", is_link(r), format!("{k}: {what}")));
    }
    // A link with a record that is never exported stays in the store while branches come and
    // go: its other side may be on another branch.
    let sides = sides_of(r).into_iter().flatten();
    let local = sides
        .clone()
        .any(|s| keys.get(s.as_str()).is_some_and(|x| !exported(cfg, &x.kind)));
    for side in sides {
        match keys.get(side.as_str()) {
            Some(x) if is_link(x) => out.push(p(
                k,
                "bad_conflict",
                true,
                format!("{k}: its side {side} is a conflict itself"),
            )),
            Some(_) => {}
            None if local => out.push(p(
                k,
                "missing_side",
                false,
                format!("{k} is about {side}, which is not in this checkout"),
            )),
            None => out.push(p(
                k,
                "missing_link",
                true,
                format!("{k} links to {side}, which does not exist"),
            )),
        }
    }
}

/// The cycles of replaces and why links, each once.
fn cycles(keys: &BTreeMap<&str, &Record>) -> Vec<Vec<String>> {
    #[derive(Clone, Copy, PartialEq)]
    enum Mark {
        New,
        Open,
        Done,
    }
    fn visit<'a>(
        k: &'a str,
        keys: &BTreeMap<&'a str, &'a Record>,
        mark: &mut BTreeMap<&'a str, Mark>,
        path: &mut Vec<&'a str>,
        out: &mut Vec<Vec<String>>,
    ) {
        mark.insert(k, Mark::Open);
        path.push(k);
        if let Some(r) = keys.get(k) {
            for to in r.replaces.iter().chain(&r.why) {
                let Some((to, _)) = keys.get_key_value(to.as_str()) else {
                    continue;
                };
                match mark.get(to).copied().unwrap_or(Mark::New) {
                    Mark::New => visit(to, keys, mark, path, out),
                    Mark::Open => {
                        let start = path.iter().position(|x| x == to).unwrap_or(0);
                        let mut c: Vec<String> = path[start..].iter().map(|s| s.to_string()).collect();
                        c.push(to.to_string());
                        out.push(c);
                    }
                    Mark::Done => {}
                }
            }
        }
        path.pop();
        mark.insert(k, Mark::Done);
    }
    let mut mark = BTreeMap::new();
    let mut out = Vec::new();
    for k in keys.keys() {
        if mark.get(k).copied().unwrap_or(Mark::New) == Mark::New {
            visit(k, keys, &mut mark, &mut Vec::new(), &mut out);
        }
    }
    out
}
