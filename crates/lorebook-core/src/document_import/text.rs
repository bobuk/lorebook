//! Documents cut into sections and items, with names that survive edits around them. Only the
//! structure is read here; what an item means is for [`super::propose`].

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use sha2::{Digest, Sha256};

/// The first line of the block `lb agent install` writes, and the last one.
const BEGIN: &str = "<!-- lorebook:begin -->";
const END: &str = "<!-- lorebook:end -->";

/// How deep lists in lists are read; deeper ones are the text of their item.
const DEEP: usize = 8;

/// The text with `\n` line ends and no byte order mark.
pub(super) fn normal(text: &str) -> String {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    text.replace("\r\n", "\n").replace('\r', "\n")
}

pub(super) fn digest(prefix: &str, parts: &[&str]) -> String {
    let mut h = Sha256::new();
    for p in parts {
        h.update(p.as_bytes());
        h.update([0]);
    }
    format!("{prefix}-{}", &hex::encode(h.finalize())[..16])
}

/// The fingerprint of a source text; spaces at line ends do not count.
pub(super) fn source_hash(text: &str) -> String {
    let lines: Vec<&str> = text.trim().lines().map(str::trim_end).collect();
    digest("s", &[&lines.join("\n")])
}

/// A short name of a text: its first six words, lower-case, joined by hyphens.
pub(super) fn anchor(text: &str) -> String {
    let words: Vec<String> = text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .take(6)
        .map(str::to_lowercase)
        .collect();
    let name: String = words.join("-").chars().take(60).collect();
    if name.is_empty() { "item".into() } else { name }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum BlockKind {
    Para,
    Bullet,
    Code,
    Table,
}

/// A paragraph, a list item with everything in it, a code fence or a table.
#[derive(Debug, Clone)]
pub(super) struct Block {
    pub kind: BlockKind,
    /// Lines, from 0.
    pub range: Range<usize>,
    /// As written, without the indent around it.
    pub raw: String,
    /// Without the marker of the list item.
    pub text: String,
    /// The blocks inside a list item.
    pub inner: Vec<Block>,
}

/// A heading and what is under it. The first section of a page has no heading.
#[derive(Debug, Clone)]
pub(super) struct Section {
    pub level: usize,
    pub title: String,
    /// The name of the section; empty for the start of the page and its only first-level heading.
    pub label: String,
    /// The titles of the headings around it and its own.
    pub path: Vec<String>,
    /// From the heading to the next one of the same or a higher level.
    pub all: Range<usize>,
    /// The lines under the heading, up to the next heading of any level.
    pub own: Range<usize>,
}

/// One document as it is read.
#[derive(Debug)]
pub(super) struct Page {
    pub lines: Vec<String>,
    /// `key: value` lines of the front matter, keys in lower case.
    pub front: BTreeMap<String, String>,
    pub sections: Vec<Section>,
}

/// An opening code fence: its character and length.
fn fence(line: &str) -> Option<(char, usize)> {
    let t = line.trim_start();
    let c = t.chars().next().filter(|c| matches!(c, '`' | '~'))?;
    let n = t.chars().take_while(|x| *x == c).count();
    (n >= 3 && !(c == '`' && t[n..].contains('`'))).then_some((c, n))
}

fn closes(line: &str, open: (char, usize)) -> bool {
    let t = line.trim();
    t.chars().count() >= open.1 && t.chars().all(|c| c == open.0)
}

/// The end of the fence that opens at `at`: the line after its closing one, or the end.
fn fence_end<S: AsRef<str>>(lines: &[S], at: usize, open: (char, usize)) -> usize {
    let close = lines[at + 1..].iter().position(|l| closes(l.as_ref(), open));
    close.map_or(lines.len(), |i| at + i + 2)
}

fn indent(line: &str) -> usize {
    line.len() - line.trim_start_matches([' ', '\t']).len()
}

/// The width of a list marker with the spaces after it.
fn marker(line: &str) -> Option<usize> {
    let t = line.trim_start_matches([' ', '\t']);
    let sign = if t.starts_with(['-', '*', '+']) {
        1
    } else {
        let digits = t.chars().take_while(char::is_ascii_digit).count();
        if !(1..10).contains(&digits) || !t[digits..].starts_with(['.', ')']) {
            return None;
        }
        digits + 1
    };
    let after = &t[sign..];
    if after.is_empty() {
        return Some(sign);
    }
    let spaces = after.len() - after.trim_start_matches([' ', '\t']).len();
    (spaces > 0).then_some(sign + spaces.min(4))
}

fn is_rule(line: &str) -> bool {
    let t: String = line.chars().filter(|c| !c.is_whitespace()).collect();
    t.len() >= 3 && ['-', '*', '_'].iter().any(|c| t.chars().all(|x| x == *c))
}

/// The level and the title of a `#` heading.
fn heading(line: &str) -> Option<(usize, String)> {
    let t = line.trim_start();
    let level = t.chars().take_while(|c| *c == '#').count();
    if indent(line) > 3 || !(1..=6).contains(&level) || !(t[level..].is_empty() || t[level..].starts_with([' ', '\t']))
    {
        return None;
    }
    let title = t[level..].trim();
    // A closing run of # is not a part of the title: `## Title ##`, but not `# C#`.
    let bare = title.trim_end_matches('#');
    let title = if bare.is_empty() || bare.ends_with(' ') {
        bare.trim()
    } else {
        title
    };
    Some((level, title.to_string()))
}

/// Whether a line only sends the reader to AGENTS.md: `@AGENTS.md`, `See @../AGENTS.md first.`
fn is_reference(line: &str) -> bool {
    #[rustfmt::skip]
    const PLAIN: [&str; 26] = [
        "see", "read", "follow", "use", "and", "also", "the", "first", "for", "shared", "project", "rules",
        "instructions", "guidelines", "all", "in", "please", "to", "from", "are", "here", "of", "this",
        "repository", "include", "imports",
    ];
    let mut found = false;
    for word in line.split_whitespace() {
        let w = word.trim_matches(|c: char| !(c.is_alphanumeric() || matches!(c, '@' | '/')));
        if w.starts_with('@') && w.rsplit(['/', '@']).next() == Some("AGENTS.md") {
            found = true;
        } else if !(w.is_empty() || PLAIN.contains(&w.to_lowercase().as_str())) {
            return false;
        }
    }
    found
}

impl Page {
    /// Reads a document whose text is [`normal`]. What is not its own text becomes empty
    /// lines: the front matter, comments, the block of lorebook, references to AGENTS.md.
    pub fn read(text: &str) -> Page {
        let mut lines: Vec<String> = text.lines().map(String::from).collect();
        let mut front = BTreeMap::new();
        let mut at = 0;
        if lines.first().is_some_and(|l| l.trim_end() == "---")
            && let Some(end) = lines[1..].iter().position(|l| matches!(l.trim_end(), "---" | "..."))
        {
            for l in &lines[1..=end] {
                if let Some((k, v)) = l.split_once(':')
                    && indent(l) == 0
                {
                    front.insert(k.trim().to_lowercase(), v.trim().trim_matches(['"', '\'']).to_string());
                }
            }
            at = end + 2;
            lines[..at].iter_mut().for_each(String::clear);
        }
        while at < lines.len() {
            if let Some(open) = fence(&lines[at]) {
                at = fence_end(&lines, at, open);
                continue;
            }
            let t = lines[at].trim();
            let ends = |mark: &str| lines[at..].iter().position(|l| l.contains(mark));
            let own = Some(BEGIN).filter(|b| t.starts_with(b)).and_then(|_| ends(END));
            let close = own.or_else(|| t.starts_with("<!--").then_some("-->").and_then(ends));
            if let Some(n) = close {
                let tail = lines[at + n].rsplit_once("-->").map(|(_, x)| x.trim().to_string());
                lines[at..=at + n].iter_mut().for_each(String::clear);
                lines[at + n] = tail.unwrap_or_default();
                at += n + 1;
                continue;
            }
            if is_reference(t) {
                lines[at].clear();
            }
            at += 1;
        }
        let sections = sections(&lines);
        Page { lines, front, sections }
    }

    pub fn text(&self, range: Range<usize>) -> String {
        self.lines[range].join("\n").trim_matches('\n').trim_end().to_string()
    }

    pub fn blocks(&self, range: Range<usize>) -> Vec<Block> {
        let lines: Vec<(usize, &str)> = range.map(|i| (i, self.lines[i].as_str())).collect();
        blocks(&lines, 0)
    }

    /// The range without its empty lines at both ends.
    pub fn trimmed(&self, range: Range<usize>) -> Range<usize> {
        let full = |i: &usize| !self.lines[*i].trim().is_empty();
        let start = range.clone().find(full).unwrap_or(range.start);
        let end = range.rev().find(full).map_or(start, |i| i + 1);
        start..end
    }
}

fn sections(lines: &[String]) -> Vec<Section> {
    // (level, title, first line, first line after the heading)
    let mut heads: Vec<(usize, String, usize, usize)> = vec![(0, String::new(), 0, 0)];
    let mut at = 0;
    while at < lines.len() {
        if let Some(open) = fence(&lines[at]) {
            at = fence_end(lines, at, open);
            continue;
        }
        if let Some((level, title)) = heading(&lines[at]) {
            heads.push((level, title, at, at + 1));
        } else if let Some(under) = lines.get(at + 1).map(|l| l.trim_end())
            && under.len() >= 2
            && (under.chars().all(|c| c == '=') || under.chars().all(|c| c == '-'))
            && !lines[at].trim().is_empty()
            && indent(&lines[at]) < 4
            && (at == 0 || lines[at - 1].trim().is_empty())
            && marker(&lines[at]).is_none()
            && !lines[at].trim_start().starts_with(['|', '>'])
            && !is_rule(&lines[at])
        {
            let level = if under.starts_with('=') { 1 } else { 2 };
            heads.push((level, lines[at].trim().to_string(), at, at + 2));
            at += 1;
        }
        at += 1;
    }
    let single = heads.iter().filter(|h| h.0 == 1).count() == 1;
    let mut names = Names::default();
    let mut out: Vec<Section> = Vec::new();
    let mut open: Vec<usize> = Vec::new();
    for (i, (level, title, start, body)) in heads.iter().enumerate() {
        while open.last().is_some_and(|o| out[*o].level >= *level) {
            open.pop();
        }
        let up = open.last().map(|o| &out[*o]);
        let mut path = up.map(|s| s.path.clone()).unwrap_or_default();
        let over = up.map(|s| s.label.clone()).unwrap_or_default();
        let label = if *level == 0 || (*level == 1 && single) {
            String::new()
        } else {
            names.take(&join(&over, &anchor(title)))
        };
        if *level > 0 {
            path.push(title.clone());
        }
        let next = |deep: bool| {
            heads[i + 1..]
                .iter()
                .find(|h| deep || h.0 <= *level)
                .map_or(lines.len(), |h| h.2)
        };
        out.push(Section {
            level: *level,
            title: title.clone(),
            label,
            path,
            all: *start..if *level == 0 { lines.len() } else { next(false) },
            own: *body..next(true).max(*body),
        });
        open.push(i);
    }
    out
}

pub(super) fn join(over: &str, name: &str) -> String {
    if over.is_empty() {
        name.into()
    } else {
        format!("{over}/{name}")
    }
}

/// The names given in one document; a second use gets `~2`.
#[derive(Debug, Default)]
pub(super) struct Names(BTreeSet<String>);

impl Names {
    pub fn take(&mut self, name: &str) -> String {
        let mut n = 1;
        let mut out = name.to_string();
        while !self.0.insert(out.clone()) {
            n += 1;
            out = format!("{name}~{n}");
        }
        out
    }
}

/// A name without its `~2`.
pub(super) fn base_name(label: &str) -> &str {
    match label.rsplit_once('~') {
        Some((b, n)) if !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()) => b,
        _ => label,
    }
}

fn dedent(line: &str, by: usize) -> &str {
    &line[indent(line).min(by)..]
}

fn blocks(lines: &[(usize, &str)], depth: usize) -> Vec<Block> {
    let mut out: Vec<Block> = Vec::new();
    let texts: Vec<&str> = lines.iter().map(|l| l.1).collect();
    let put = |out: &mut Vec<Block>, kind, from: usize, to: usize, inner: Vec<Block>, text: Option<String>| {
        let by = indent(texts[from]);
        let raw: Vec<&str> = texts[from..to].iter().map(|l| dedent(l, by).trim_end()).collect();
        let raw = raw.join("\n").trim_end().to_string();
        out.push(Block {
            kind,
            range: lines[from].0..lines[to - 1].0 + 1,
            text: text.unwrap_or_else(|| raw.clone()),
            raw,
            inner,
        });
    };
    let mut at = 0;
    while at < texts.len() {
        let line = texts[at];
        if line.trim().is_empty() || is_rule(line) {
            at += 1;
        } else if let Some(open) = fence(line) {
            let end = fence_end(&texts, at, open);
            put(&mut out, BlockKind::Code, at, end, Vec::new(), None);
            at = end;
        } else if line.trim_start().starts_with('|') {
            let end = at
                + texts[at..]
                    .iter()
                    .take_while(|l| l.trim_start().starts_with('|'))
                    .count();
            put(&mut out, BlockKind::Table, at, end, Vec::new(), None);
            at = end;
        } else if let Some(width) = marker(line).filter(|_| depth < DEEP) {
            let offset = indent(line) + width;
            let end = item_end(&texts, at, indent(line));
            let mut sub: Vec<(usize, &str)> = vec![(lines[at].0, line.get(offset..).unwrap_or(""))];
            sub.extend(lines[at + 1..end].iter().map(|(n, l)| (*n, dedent(l, offset))));
            let text: Vec<&str> = sub.iter().map(|l| l.1.trim_end()).collect();
            let text = text.join("\n").trim().to_string();
            let inner = blocks(&sub, depth + 1);
            put(&mut out, BlockKind::Bullet, at, end, inner, Some(text));
            at = end;
        } else {
            let mut end = at + 1;
            while end < texts.len() {
                let l = texts[end];
                if l.trim().is_empty()
                    || fence(l).is_some()
                    || l.trim_start().starts_with('|')
                    || (marker(l).is_some() && depth < DEEP)
                {
                    break;
                }
                end += 1;
            }
            put(&mut out, BlockKind::Para, at, end, Vec::new(), None);
            at = end;
        }
    }
    out
}

/// The line after a list item that starts at `at`: it goes on through deeper lines and the
/// lines that follow its text at once.
fn item_end(texts: &[&str], at: usize, own: usize) -> usize {
    let mut end = at + 1;
    let mut last = end;
    if let Some(open) = marker(texts[at]).and_then(|w| fence(texts[at].get(own + w..)?)) {
        end = fence_end(texts, at, open);
        last = end;
    }
    let mut gap = false;
    while end < texts.len() {
        let l = texts[end];
        if l.trim().is_empty() {
            gap = true;
            end += 1;
            continue;
        }
        let deeper = indent(l) > own;
        if !deeper && (gap || marker(l).is_some() || fence(l).is_some() || is_rule(l)) {
            break;
        }
        end = match fence(l) {
            Some(open) => fence_end(texts, end, open),
            None => end + 1,
        };
        last = end;
        gap = false;
    }
    last
}

/// One piece of a document that can be read by itself.
#[derive(Debug, Clone)]
pub(super) struct Item {
    /// The headings around it, then the lines that open its list.
    pub around: Vec<String>,
    /// The name of its section.
    pub section: String,
    pub kind: BlockKind,
    pub range: Range<usize>,
    pub text: String,
}

/// The items of a section. A list belongs to the line that opens it when `binds` says that
/// the line does not stand alone; else the line is only what the items are about.
pub(super) fn items(page: &Page, s: &Section, binds: &dyn Fn(&str) -> bool) -> Vec<Item> {
    let mut out = Vec::new();
    collect(&page.blocks(s.own.clone()), &s.path, &s.label, binds, &mut out);
    out
}

fn collect(blocks: &[Block], around: &[String], section: &str, binds: &dyn Fn(&str) -> bool, out: &mut Vec<Item>) {
    let item = |kind, range, text| Item {
        around: around.to_vec(),
        section: section.to_string(),
        kind,
        range,
        text,
    };
    let with = |line: &str| {
        let mut a = around.to_vec();
        a.push(line.trim_end_matches(':').to_string());
        a
    };
    let mut at = 0;
    while at < blocks.len() {
        let b = &blocks[at];
        at += 1;
        let opens = b.text.ends_with(':');
        match b.kind {
            BlockKind::Para if opens => {
                let same = |x: &&Block| x.kind == blocks[at].kind;
                let n = match blocks.get(at).map(|x| x.kind) {
                    Some(BlockKind::Bullet) => blocks[at..].iter().take_while(same).count(),
                    Some(BlockKind::Code | BlockKind::Table) => 1,
                    _ => 0,
                };
                let list = &blocks[at..at + n];
                if n == 0 {
                    out.push(item(b.kind, b.range.clone(), b.text.clone()));
                } else if list[0].kind != BlockKind::Bullet || binds(&b.text) {
                    let rest: Vec<&str> = list.iter().map(|x| x.raw.as_str()).collect();
                    let range = b.range.start..list[n - 1].range.end;
                    out.push(item(b.kind, range, format!("{}\n\n{}", b.text, rest.join("\n"))));
                } else {
                    collect(list, &with(&b.text), section, binds, out);
                }
                at += n;
            }
            BlockKind::Bullet => {
                let lead = b.inner.first().filter(|x| x.kind == BlockKind::Para);
                let lists = b.inner.len() > 1 && b.inner[1..].iter().all(|x| x.kind == BlockKind::Bullet);
                match lead {
                    Some(l) if lists && (l.text.ends_with(':') || is_label(&l.text)) && !binds(&l.text) => {
                        collect(&b.inner[1..], &with(&l.text), section, binds, out);
                    }
                    _ => out.push(item(b.kind, b.range.clone(), b.text.clone())),
                }
            }
            _ => out.push(item(b.kind, b.range.clone(), b.text.clone())),
        }
    }
}

/// `**Testing**`: a name for the list under it.
fn is_label(line: &str) -> bool {
    let inner = line.strip_prefix("**").and_then(|l| l.strip_suffix("**"));
    inner.is_some_and(|l| !l.contains('*'))
}

/// The first paragraph of an item in one line, and all that follows it as written.
pub(super) fn split_lead(text: &str) -> (String, String) {
    let lines: Vec<&str> = text.lines().collect();
    let end = lines
        .iter()
        .enumerate()
        .position(|(i, l)| {
            l.trim().is_empty()
                || (i > 0 && (marker(l).is_some() || fence(l).is_some() || l.trim_start().starts_with('|')))
        })
        .unwrap_or(lines.len());
    let lead: Vec<&str> = lines[..end].iter().flat_map(|l| l.split_whitespace()).collect();
    (lead.join(" "), lines[end..].join("\n").trim_matches('\n').to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(text: &str) -> Vec<(String, String)> {
        let p = Page::read(text);
        let mut out = Vec::new();
        for s in &p.sections {
            for i in items(&p, s, &|l| l.starts_with("When")) {
                out.push((i.section.clone(), i.text));
            }
        }
        out
    }

    #[test]
    fn a_page_is_cut_into_items() {
        let text = "# T\n\nIntro\nline.\n\n## A\n\n- one\n  more\n\n  - deep\n- two\n\n```sh\n# not a heading\n```\n\nWhen x:\n\n1. y\n2. z\n\n### B ##\n\nRules:\n- r1\n- G:\n  - r2\n";
        let got = all(text);
        let want = [
            ("", "Intro\nline."),
            ("a", "one\nmore\n\n- deep"),
            ("a", "two"),
            ("a", "```sh\n# not a heading\n```"),
            ("a", "When x:\n\n1. y\n2. z"),
            ("a/b", "r1"),
            ("a/b", "r2"),
        ];
        let got: Vec<(&str, &str)> = got.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
        assert_eq!(got, want);
    }

    #[test]
    fn only_the_own_text_of_a_document_is_read() {
        let text = "---\nstatus: accepted\n---\n@AGENTS.md\nSee @../AGENTS.md for shared rules.\n<!-- a\nnote -->\n<!-- lorebook:begin -->\n## Memory\n- x\n<!-- lorebook:end -->\n- Keep @AGENTS.md short.\n";
        let p = Page::read(text);
        assert_eq!(p.front["status"], "accepted");
        assert_eq!(p.sections.len(), 1);
        assert_eq!(all(text), [(String::new(), "Keep @AGENTS.md short.".to_string())]);
        let open = "<!-- lorebook:begin -->\n- mine\n";
        assert_eq!(all(open).len(), 1, "a block that does not end hides nothing");
    }

    #[test]
    fn sections_have_names_and_ranges() {
        let p = Page::read("Title\n=====\n\n## Run it\n\na\n\n## Run it\n\nPart\n----\nb\n");
        let got: Vec<(usize, &str)> = p.sections.iter().map(|s| (s.level, s.label.as_str())).collect();
        assert_eq!(got, [(0, ""), (1, ""), (2, "run-it"), (2, "run-it~2"), (2, "part")]);
        assert_eq!(p.text(p.sections[2].all.clone()), "## Run it\n\na");
        assert_eq!(base_name("run-it~2"), "run-it");
        assert_eq!(anchor("Не трогай `x`!"), "не-трогай-x");
    }

    #[test]
    fn odd_text_does_not_break_the_reader() {
        for text in [
            "",
            "#",
            "-",
            "- ",
            "```",
            "- ```",
            "---",
            "|",
            "1.",
            "\u{a0}- x",
            "-\té\n\tü",
            "é\n--",
        ] {
            all(text);
        }
        all(&"- ".repeat(5000));
        all(&"> ".repeat(5000));
    }
}
