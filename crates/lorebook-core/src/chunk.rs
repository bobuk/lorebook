//! Records cut into chunks (decisions 15, 24): the short part first, then the body by its
//! structure. Every bullet is a chunk; the paragraphs of a section make one chunk while they
//! fit the limit, else they are grouped by paragraphs up to the limit. A code fence stays
//! whole. Chunks are numbered from 1 and the address of a chunk is `KEY#n`.

use serde::Serialize;

use crate::model::Record;
use crate::tokens::count;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ChunkKind {
    Short,
    Section,
    Bullet,
}

impl ChunkKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ChunkKind::Short => "short",
            ChunkKind::Section => "section",
            ChunkKind::Bullet => "bullet",
        }
    }

    pub fn parse(s: &str) -> Option<ChunkKind> {
        match s {
            "short" => Some(ChunkKind::Short),
            "section" => Some(ChunkKind::Section),
            "bullet" => Some(ChunkKind::Bullet),
            _ => None,
        }
    }
}

/// One chunk of a record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Chunk {
    pub n: usize,
    pub kind: ChunkKind,
    /// The heading the chunk is under.
    pub heading: Option<String>,
    pub text: String,
    pub tokens: usize,
}

/// A block of the body: a paragraph, a bullet with its continuation lines, or a fence.
#[derive(Debug, PartialEq)]
enum Block {
    Heading(String),
    Para(String),
    Bullet(String),
}

fn is_bullet(line: &str) -> bool {
    let t = line.trim_start();
    if line.len() != t.len() {
        return false;
    }
    if t.starts_with("- ") || t.starts_with("* ") || t.starts_with("+ ") {
        return true;
    }
    let digits = t.chars().take_while(char::is_ascii_digit).count();
    digits > 0 && (t[digits..].starts_with(". ") || t[digits..].starts_with(") "))
}

fn blocks(body: &str) -> Vec<Block> {
    let mut out = Vec::new();
    let mut cur: Vec<&str> = Vec::new();
    let mut cur_bullet = false;
    let mut fence = false;
    let flush = |cur: &mut Vec<&str>, bullet: bool, out: &mut Vec<Block>| {
        if !cur.is_empty() {
            let text = cur.join("\n");
            out.push(if bullet { Block::Bullet(text) } else { Block::Para(text) });
            cur.clear();
        }
    };
    for line in body.lines() {
        let t = line.trim_start();
        if fence {
            cur.push(line);
            if t.starts_with("```") {
                fence = false;
            }
            continue;
        }
        if t.starts_with("```") {
            if cur.is_empty() {
                cur_bullet = false;
            }
            cur.push(line);
            fence = true;
            continue;
        }
        if line.trim().is_empty() {
            flush(&mut cur, cur_bullet, &mut out);
            continue;
        }
        if t.starts_with('#') && line.len() == t.len() {
            flush(&mut cur, cur_bullet, &mut out);
            out.push(Block::Heading(t.trim_start_matches('#').trim().to_string()));
            continue;
        }
        if is_bullet(line) {
            flush(&mut cur, cur_bullet, &mut out);
            cur_bullet = true;
            cur.push(line);
            continue;
        }
        if cur.is_empty() {
            cur_bullet = false;
        }
        cur.push(line);
    }
    flush(&mut cur, cur_bullet, &mut out);
    out
}

/// The lead paragraph of a body: the first paragraph that is not a code fence, when no
/// bullet comes before it. It is the short part of a record that has none written.
pub(crate) fn lead(body: &str) -> (Option<usize>, String) {
    let blocks = blocks(body);
    for (i, b) in blocks.iter().enumerate() {
        match b {
            Block::Bullet(_) => break,
            Block::Para(p) if !p.trim_start().starts_with("```") => return (Some(i), p.clone()),
            _ => {}
        }
    }
    (None, String::new())
}

/// The heading the lead paragraph is under. The short part has no heading of its own, so a
/// section that begins the text of a record would lose its first paragraph without this.
pub(crate) fn lead_heading(body: &str) -> Option<String> {
    let at = lead(body).0?;
    let before = blocks(body).into_iter().take(at);
    let mut headings = before.filter_map(|b| match b {
        Block::Heading(h) => Some(h),
        _ => None,
    });
    headings.next_back()
}

/// Cuts a record into chunks; `limit` is the size a section is cut to.
pub fn cut(r: &Record, limit: usize) -> Vec<Chunk> {
    let mut out: Vec<Chunk> = Vec::new();
    let mut push = |kind: ChunkKind, heading: &Option<String>, text: String| {
        let tokens = count(&text);
        out.push(Chunk {
            n: out.len() + 1,
            kind,
            heading: heading.clone(),
            text,
            tokens,
        });
    };
    let (lead_at, lead_text) = lead(&r.body);
    let mut blocks = blocks(&r.body);
    let short = if r.short.is_empty() {
        // The lead paragraph is the short part: it is not repeated as a section.
        if let Some(i) = lead_at {
            blocks.remove(i);
        }
        lead_text
    } else {
        r.short.clone()
    };
    if !short.is_empty() {
        push(ChunkKind::Short, &None, short);
    }
    let mut heading: Option<String> = None;
    let mut paras: Vec<String> = Vec::new();
    let flush = |paras: &mut Vec<String>,
                 heading: &Option<String>,
                 push: &mut dyn FnMut(ChunkKind, &Option<String>, String)| {
        if paras.is_empty() {
            return;
        }
        let mut group: Vec<String> = Vec::new();
        let mut size = 0;
        for p in paras.drain(..) {
            let t = count(&p);
            if !group.is_empty() && size + t > limit {
                push(ChunkKind::Section, heading, group.join("\n\n"));
                group.clear();
                size = 0;
            }
            size += t;
            group.push(p);
        }
        push(ChunkKind::Section, heading, group.join("\n\n"));
    };
    for b in blocks {
        match b {
            Block::Heading(h) => {
                flush(&mut paras, &heading, &mut push);
                heading = Some(h);
            }
            Block::Para(p) => paras.push(p),
            Block::Bullet(text) => {
                flush(&mut paras, &heading, &mut push);
                push(ChunkKind::Bullet, &heading, text);
            }
        }
    }
    flush(&mut paras, &heading, &mut push);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::State;

    fn rec(short: &str, body: &str) -> Record {
        Record {
            key: "k".into(),
            kind: "spec".into(),
            number: None,
            area: None,
            state: State::Active,
            version: "v".into(),
            seq: 1,
            base: None,
            author: "a".into(),
            human: false,
            adr: false,
            title: "t".into(),
            short: short.into(),
            replaces: vec![],
            replaced_by: None,
            why: vec![],
            refs: vec![],
            at: "2026-12-15".into(),
            body: body.into(),
            extra: toml::Table::new(),
        }
    }

    fn shape(chunks: &[Chunk]) -> Vec<(usize, &str, Option<&str>, &str)> {
        chunks
            .iter()
            .map(|c| (c.n, c.kind.as_str(), c.heading.as_deref(), c.text.as_str()))
            .collect()
    }

    #[test]
    fn a_spec_is_cut_into_bullets() {
        let r = rec(
            "",
            "# Format\n\n- one (decision 1)\n- two\n  more of two\n\nAfter.\n\n```\n# not a heading\n\n- not a bullet\n```",
        );
        assert_eq!(
            shape(&cut(&r, 300)),
            vec![
                (1, "bullet", Some("Format"), "- one (decision 1)"),
                (2, "bullet", Some("Format"), "- two\n  more of two"),
                (
                    3,
                    "section",
                    Some("Format"),
                    "After.\n\n```\n# not a heading\n\n- not a bullet\n```"
                ),
            ]
        );
    }

    #[test]
    fn the_first_paragraph_is_the_short_part() {
        let r = rec("", "Short part.\n\nSecond.\n\n## Why\n\nThird.");
        assert_eq!(
            shape(&cut(&r, 300)),
            vec![
                (1, "short", None, "Short part."),
                (2, "section", None, "Second."),
                (3, "section", Some("Why"), "Third."),
            ]
        );
        let r = rec("Given.", "Short part.");
        assert_eq!(
            shape(&cut(&r, 300)),
            vec![(1, "short", None, "Given."), (2, "section", None, "Short part.")]
        );
    }

    #[test]
    fn a_long_section_is_cut_by_paragraphs() {
        let para = "word ".repeat(100);
        let body = format!("Lead.\n\n{para}\n\n{para}\n\n{para}");
        let chunks = cut(&rec("", &body), 250);
        assert_eq!(chunks.len(), 3, "two paragraphs fit 250 tokens, the third does not");
        assert!(chunks[1..].iter().all(|c| c.tokens <= 250));
        assert_eq!(cut(&rec("", &body), 150).len(), 4);
    }
}
