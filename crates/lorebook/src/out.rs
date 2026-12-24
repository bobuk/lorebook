//! The output of lb: short text for agents, or JSON with --json.

use lorebook_core::{
    Area, Backlink, Chunk, Closure, Conflict, ConflictView, Finding, Hit, Provenance, Record, Severity, State,
};
use serde_json::Value;

pub struct Out {
    pub json: bool,
}

impl Out {
    pub fn print(&self, json: &Value, text: &str) {
        if self.json {
            println!("{json}");
        } else if !text.is_empty() {
            println!("{}", text.trim_end());
        }
    }

    /// A text that is printed as it is: its tokens are counted to the last line end.
    pub fn whole(&self, json: &Value, text: &str) {
        if self.json {
            println!("{json}");
        } else {
            print!("{text}");
        }
    }

    /// The result of a write.
    pub fn done(&self, json: &Value, text: &str) {
        self.print(json, text)
    }
}

fn or_dash(items: &[String]) -> String {
    if items.is_empty() {
        "—".into()
    } else {
        items.join(", ")
    }
}

fn chunk_head(c: &Chunk) -> String {
    match &c.heading {
        Some(h) => format!("#{} {} · {} · {}t", c.n, c.kind.as_str(), h, c.tokens),
        None => format!("#{} {} · {}t", c.n, c.kind.as_str(), c.tokens),
    }
}

/// One chunk, with the open conflicts of its record.
pub fn chunk_one(key: &str, c: &Chunk, conflicts: &[ConflictView]) -> String {
    let mut s = format!("{key}{}\n{}\n", chunk_head(c), c.text);
    let open = conflicts.iter().filter(|c| c.closed_by.is_empty());
    s.extend(open.map(conflict_view));
    s
}

/// A text on one line.
fn line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Why a conflict is closed.
fn closures(c: &[Closure]) -> String {
    let all: Vec<String> = c
        .iter()
        .map(|c| match c {
            Closure::Compatible { explanation } => format!("compatible: {}", line(explanation)),
            Closure::Replaced { key, by } => format!("{key} is replaced by {by}"),
            Closure::Retired { key } => format!("{key} is retired"),
            Closure::Missing { key } => format!("{key} is not in this checkout"),
        })
        .collect();
    all.join("; ")
}

fn conflict_view(c: &ConflictView) -> String {
    let mut s = format!(
        "conflict {} · {} · with {} {} · {}\n  reason: {}\n",
        c.id,
        c.state.as_str(),
        c.other,
        c.other_title,
        c.version,
        line(&c.reason)
    );
    if !c.closed_by.is_empty() {
        s += &format!("  closed: {}\n", closures(&c.closed_by));
    }
    s
}

pub fn conflict_one(c: &Conflict) -> String {
    let mut s = format!(
        "{} · {} · {} · {} · {}\n",
        c.id,
        c.state.as_str(),
        c.version,
        c.at,
        c.author
    );
    for side in &c.sides {
        s += &format!(
            "  {} {} ({})\n",
            side.key,
            side.title,
            side.state.map_or("missing", State::as_str)
        );
    }
    s += &format!("  reason: {}\n", line(&c.reason));
    if !c.closed_by.is_empty() {
        s += &format!("  closed: {}\n", closures(&c.closed_by));
    }
    s
}

pub fn conflict_list(all: &[Conflict], closed_too: bool) -> String {
    if all.is_empty() {
        return if closed_too {
            "no conflicts"
        } else {
            "no open conflicts"
        }
        .into();
    }
    all.iter().map(conflict_one).collect::<Vec<_>>().join("\n")
}

pub fn record_show(r: &Record, chunks: &[Chunk], back: &[Backlink], conflicts: &[ConflictView], full: bool) -> String {
    let mut s = format!(
        "{} · {} · {} · {} · {} · seq {} · {} · {}{}\n{}\n",
        r.key,
        r.kind,
        r.area.as_deref().unwrap_or("—"),
        r.state.as_str(),
        r.version,
        r.seq,
        r.at,
        r.author,
        if r.adr { " · ADR" } else { "" },
        r.title
    );
    s += &format!(
        "replaces {} · why {} · refs {}\n",
        or_dash(&r.replaces),
        or_dash(&r.why),
        or_dash(&r.refs)
    );
    if let Some(p) = Provenance::of_record(r) {
        s += &format!("imported from {}#{}\n", p.path, p.fragment);
    }
    if r.state == State::Replaced {
        s += &match &r.replaced_by {
            Some(by) => format!("REPLACED by {by}\n"),
            None => "RETIRED: nothing replaces it\n".into(),
        };
    }
    s.extend(conflicts.iter().map(conflict_view));
    if !back.is_empty() {
        let b: Vec<String> = back.iter().map(|b| format!("{} ({})", b.from, b.kind)).collect();
        s += &format!("linked from {}\n", b.join(", "));
    }
    if full {
        for c in chunks {
            s += &format!("\n{}\n{}\n", chunk_head(c), c.text);
        }
    } else {
        s += &format!("\n{}\n", r.short_text());
        let rest: Vec<String> = chunks
            .iter()
            .filter(|c| c.n > 1 || c.kind != lorebook_core::ChunkKind::Short)
            .map(|c| match &c.heading {
                Some(h) => format!("#{} {} ({h}) {}t", c.n, c.kind.as_str(), c.tokens),
                None => format!("#{} {} {}t", c.n, c.kind.as_str(), c.tokens),
            })
            .collect();
        if !rest.is_empty() {
            s += &format!("\nmore: {}  (lb show {}#N, or --full)\n", rest.join(" · "), r.key);
        }
    }
    s
}

pub fn record_list(recs: &[Record], tokens: &std::collections::BTreeMap<String, usize>) -> String {
    let mut s = String::new();
    for r in recs {
        let mark = if r.state == State::Replaced { " (replaced)" } else { "" };
        s += &format!(
            "{}  {}  {}{}  [{}t]\n",
            r.key,
            r.area.as_deref().unwrap_or("—"),
            r.title,
            mark,
            tokens.get(&r.key).copied().unwrap_or(0)
        );
    }
    if recs.is_empty() {
        s += "no records\n";
    }
    s
}

pub fn area_list(areas: &[Area], counts: &[usize]) -> String {
    let mut s = String::new();
    for (a, n) in areas.iter().zip(counts) {
        let parent = a.parent.as_deref().map(|p| format!(" (in {p})")).unwrap_or_default();
        s += &format!("{}  {}{}  · {} records\n", a.key, a.title, parent, n);
    }
    if areas.is_empty() {
        s += "no areas: lb area add <key> --title … --about …\n";
    }
    s
}

pub fn area_show(a: &Area, spec: &[Chunk], recs: &[Record]) -> String {
    let mut s = format!("{} · {}\n{}\n", a.key, a.title, a.about);
    if let Some(p) = &a.parent {
        s += &format!("parent {p}\n");
    }
    if !a.paths.is_empty() {
        s += &format!("paths {}\n", a.paths.join(", "));
    }
    if !spec.is_empty() {
        let total: usize = spec.iter().map(|c| c.tokens).sum();
        s += &format!(
            "\nspec-{} · {} chunks · {}t (lb show spec-{} --full)\n",
            a.key,
            spec.len(),
            total,
            a.key
        );
    }
    let others: Vec<&Record> = recs.iter().filter(|r| r.kind != "spec").collect();
    if !others.is_empty() {
        s += "\n";
        for r in others {
            s += &format!("{}  {}\n", r.key, r.title);
        }
    }
    s
}

pub fn findings(f: &[Finding]) -> String {
    let mut s = String::new();
    for x in f {
        let place = x.path.as_deref().or(x.key.as_deref()).unwrap_or("-");
        s += &match x.severity {
            Severity::Error => format!("{place}: {}: {}\n", x.rule, x.message),
            Severity::Warning => format!("warning: {place}: {}: {}\n", x.rule, line(&x.message)),
        };
    }
    let errors = f.iter().filter(|x| x.severity == Severity::Error).count();
    s += &match errors {
        0 => "memory ok".to_string(),
        n => format!("{n} problems"),
    };
    match f.len() - errors {
        0 => {}
        1 => s += ", 1 warning",
        n => s += &format!(", {n} warnings"),
    }
    s
}

pub fn hit_list(hits: &[Hit]) -> String {
    if hits.is_empty() {
        return "nothing found".into();
    }
    let mut s = String::new();
    for h in hits {
        let mark = if h.state == State::Replaced { " (replaced)" } else { "" };
        let under = h.heading.as_deref().map(|x| format!(" · {x}")).unwrap_or_default();
        s += &format!(
            "{}#{} {}{}{} · {}t\n{}\n\n",
            h.key, h.n, h.title, mark, under, h.tokens, h.text
        );
    }
    s
}
