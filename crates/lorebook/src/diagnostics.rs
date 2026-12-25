//! How lb shows diagnostics: one flat list in JSON for add, edit and check, and lines of
//! text that say first whether the write is saved.

use lorebook_core::{Audit, CueReport, CueStatus, SimilarPair, SimilarRecord, Written};
use serde_json::{Value, json};

fn cue(c: &CueReport) -> Value {
    let warning = c.status == CueStatus::Unreachable;
    json!({
        "kind": "cue", "severity": if warning { "warning" } else { "note" }, "keys": [c.key],
        "status": c.status, "reason": c.reason, "failed": c.failed,
    })
}

fn reason(similarity: u8, matches: &[String]) -> String {
    format!("{similarity} of 100 alike: {}", matches.join(", "))
}

fn similar(keys: [&str; 2], titles: [&str; 2], similarity: u8, matches: &[String], advice: &str) -> Value {
    json!({
        "kind": "similar_record", "severity": "warning", "keys": keys, "titles": titles, "similarity": similarity,
        "matches": matches, "reason": reason(similarity, matches), "advice": advice,
    })
}

/// Adds what a write has to say to its JSON.
pub fn written_json(out: &mut Value, w: &Written) {
    let title = w.change.record.title.as_str();
    let d = &w.diagnostics;
    let mut list: Vec<Value> = d
        .similar
        .iter()
        .map(|s: &SimilarRecord| similar([&w.key, &s.key], [title, &s.title], s.similarity, &s.matches, &s.advice))
        .collect();
    list.extend(d.cue.iter().map(cue));
    out["saved"] = json!(w.saved);
    out["diagnostics"] = json!(list);
    out["new_warnings"] = json!(d.warnings());
    out["cue_status"] = json!(d.cue.as_ref().map(|c| c.status));
}

/// The lines after the first one of a write; empty when there is nothing to say.
pub fn written_text(w: &Written) -> String {
    let d = &w.diagnostics;
    let mut s = String::new();
    if d.warnings() > 0 {
        s += match w.saved {
            true => "\nsaved, with something to look at: do not repeat the command",
            false => "\nnothing to save, with something to look at",
        };
    }
    for x in &d.similar {
        s += &format!(
            "\nwarning: similar to {} «{}»: {}\n  {}",
            x.key,
            x.title,
            reason(x.similarity, &x.matches),
            x.advice
        );
    }
    if let Some(c) = &d.cue {
        s += &match c.status {
            CueStatus::Reachable => String::new(),
            CueStatus::Unreachable => format!("\nwarning: {}", c.reason),
            CueStatus::Unchecked | CueStatus::LegacyText => format!("\nnote: {}", c.reason),
        };
    }
    s
}

pub fn audit_json(a: &Audit) -> Value {
    let mut list: Vec<Value> = a
        .similar
        .iter()
        .map(|p: &SimilarPair| {
            let [a, b] = &p.keys;
            let [x, y] = &p.titles;
            similar([a, b], [x, y], p.similarity, &p.matches, &p.advice)
        })
        .collect();
    list.extend(a.cues.iter().filter(|c| c.status != CueStatus::Reachable).map(cue));
    json!(list)
}

fn with(a: &Audit, status: CueStatus) -> Vec<&str> {
    let of = a.cues.iter().filter(|c| c.status == status);
    of.map(|c| c.key.as_str()).collect()
}

/// How many active lessons have each status.
pub fn cue_counts(a: &Audit) -> Value {
    let mut out = json!({});
    for s in [
        CueStatus::Reachable,
        CueStatus::Unreachable,
        CueStatus::Unchecked,
        CueStatus::LegacyText,
    ] {
        out[s.as_str()] = json!(with(a, s).len());
    }
    out
}

pub fn audit_text(a: &Audit) -> String {
    let mut lines = Vec::new();
    for p in &a.similar {
        lines.push(format!(
            "warning: similar records: {} «{}» and {} «{}»: {}\n  {}",
            p.keys[0],
            p.titles[0],
            p.keys[1],
            p.titles[1],
            reason(p.similarity, &p.matches),
            p.advice
        ));
    }
    for c in a.unreachable() {
        lines.push(format!("warning: {}: {}", c.key, c.reason));
    }
    let unchecked = with(a, CueStatus::Unchecked);
    if !unchecked.is_empty() {
        lines.push(format!(
            "note: cues not checked, give the host's conditions with --cues FILE: {}",
            unchecked.join(", ")
        ));
    }
    let legacy = with(a, CueStatus::LegacyText);
    if !legacy.is_empty() {
        lines.push(format!(
            "note: cues in free text, which cannot be checked: {}",
            legacy.join(", ")
        ));
    }
    lines.join("\n")
}
