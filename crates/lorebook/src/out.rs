//! The output of lb: short text for agents, or JSON with --json.

use lorebook_core::{Area, Backlink, Chunk, Finding, Hit, Record, State};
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

pub fn chunk_one(key: &str, c: &Chunk) -> String {
    format!("{key}{}\n{}", chunk_head(c), c.text)
}

pub fn record_show(r: &Record, chunks: &[Chunk], back: &[Backlink], full: bool) -> String {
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
    if r.state == State::Replaced {
        s += &format!("REPLACED by {}\n", r.replaced_by.as_deref().unwrap_or("?"));
    }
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
    if f.is_empty() {
        return "memory ok".into();
    }
    let mut s = String::new();
    for x in f {
        s += &format!(
            "{}: {}: {}\n",
            x.path.as_deref().or(x.key.as_deref()).unwrap_or("-"),
            x.rule,
            x.message
        );
    }
    s += &format!("{} problems\n", f.len());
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
