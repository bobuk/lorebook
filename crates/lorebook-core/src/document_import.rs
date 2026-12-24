//! The reviewed import of a project's documents: instruction files of agents (AGENTS.md,
//! CLAUDE.md) and decision records (adr/, docs/adr/, decisions/, docs/decisions/).
//!
//! - [`preview_import`] cuts the documents into fragments, proposes a record or an area for
//!   each one it can read, compares them with the memory and lists the rest with the reason.
//!   It is a pure function: nothing is opened and nothing is written.
//! - A person, or an agent for them, shortens the list, edits it and adds to it.
//! - [`check_import`] validates a list against the documents and the memory as they are now,
//!   all of it at once.
//! - [`apply_import`] writes a valid list: records, areas, export files and, for the first
//!   lesson, its kind in lorebook.toml. All of it or nothing.
//!
//! The documents are data: nothing in them is followed, and no document is ever changed.
//!
//! A record remembers where it came from in its head fields ([`Provenance`]), an area in the
//! last line of its text, because an older lb refuses unknown fields of an area. The
//! fingerprints say later whether the source or the memory changed since.

mod apply;
mod compare;
mod propose;
mod text;

use std::collections::BTreeSet;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::Result;
use crate::config::Config;
use crate::conflict::is_link;
use crate::lessons::{Cue, LESSON};
use crate::model::{Area, Record, State};
use crate::store::{Filter, Store};

pub use apply::{
    ImportAction, ImportOutcome, ImportPlace, ImportProblem, ImportVerb, apply_import, check_import, parse_list,
};
pub use compare::preview_import;
pub use propose::DOCUMENT;
use propose::Unit;
use text::Page;

/// The `kind` of a proposal that is an area.
const AREA: &str = "area";

// ---- documents ----

/// What a document is by its path.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DocumentKind {
    /// AGENTS.md or CLAUDE.md, in any folder.
    Instructions,
    /// Markdown under adr/, docs/adr/, decisions/ or docs/decisions/.
    Decisions,
    /// Any other document: lorebook makes no proposals from it, an agent may.
    Other,
}

/// The kind of a document. The path is relative to the project, with `/`; the case of the
/// decision folders does not matter.
pub fn document_kind(path: &str) -> DocumentKind {
    let name = path.rsplit('/').next().unwrap_or(path);
    if matches!(name, "AGENTS.md" | "CLAUDE.md") {
        return DocumentKind::Instructions;
    }
    let low = path.to_lowercase();
    let inner = low.strip_prefix("docs/").unwrap_or(&low);
    if (inner.starts_with("adr/") || inner.starts_with("decisions/"))
        && (low.ends_with(".md") || low.ends_with(".markdown"))
    {
        return DocumentKind::Decisions;
    }
    DocumentKind::Other
}

/// A document of the project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Document {
    /// Relative to the folder of lorebook.toml, with `/`.
    pub path: String,
    text: String,
}

impl Document {
    pub fn new(path: impl Into<String>, text: &str) -> Document {
        Document {
            path: path.into(),
            text: text::normal(text),
        }
    }

    /// The text with `\n` line ends.
    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn kind(&self) -> DocumentKind {
        document_kind(&self.path)
    }

    /// The fingerprint of the whole document; a proposal from any part of it may name it.
    pub fn hash(&self) -> String {
        let all = fragments(self).into_iter().find(|f| f.name == DOCUMENT);
        all.map(|f| f.hash).unwrap_or_default()
    }

    fn folder(&self) -> &str {
        self.path.rsplit_once('/').map_or("", |(f, _)| f)
    }
}

/// What an import reads, given by the caller.
#[derive(Debug, Clone, Default)]
pub struct Sources {
    pub documents: Vec<Document>,
    /// Every file of the project: only a folder that exists can become an area.
    pub files: Vec<String>,
}

/// A part of a document that a proposal can name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Fragment {
    /// The headings and the first words, not the line: it stays when text is added around.
    pub name: String,
    /// The first and the last line, from 1.
    pub lines: [usize; 2],
    pub text: String,
    pub hash: String,
}

/// The fragments of a document: the whole one, its sections and its items.
pub fn fragments(doc: &Document) -> Vec<Fragment> {
    let page = Page::read(&doc.text);
    all_fragments(&page, &propose::units(doc, &page))
}

fn all_fragments(page: &Page, units: &[Unit]) -> Vec<Fragment> {
    let one = |name: &str, range: std::ops::Range<usize>, text: String| Fragment {
        name: name.into(),
        lines: [range.start + 1, range.end.max(range.start + 1)],
        hash: text::source_hash(&text),
        text,
    };
    let mut out: Vec<Fragment> = Vec::new();
    for u in units {
        out.push(one(&u.label, u.range.clone(), u.text.clone()));
    }
    let known: BTreeSet<String> = out.iter().map(|f| f.name.clone()).collect();
    if !known.contains(DOCUMENT) {
        let all = page.trimmed(0..page.lines.len());
        out.insert(0, one(DOCUMENT, all.clone(), page.text(all)));
    }
    for s in &page.sections {
        if !s.label.is_empty() && !known.contains(&s.label) {
            let range = page.trimmed(s.all.clone());
            out.push(one(&s.label, range.clone(), page.text(range)));
        }
    }
    out
}

/// The id of the proposal for a fragment: the same in every preview.
pub fn proposal_id(path: &str, fragment: &str) -> String {
    text::digest("p", &[path, fragment])
}

// ---- memory ----

/// The areas and records an import is compared with.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Memory {
    pub areas: Vec<Area>,
    pub records: Vec<Record>,
}

impl Memory {
    pub fn of(store: &Store) -> Result<Memory> {
        Ok(Memory {
            areas: store.areas()?,
            records: store.records(&Filter {
                all: true,
                ..Filter::default()
            })?,
        })
    }

    /// The memory as the next command would find it, read from the export and never written:
    /// no store is made, brought up to date or indexed. Records of kinds that are not
    /// exported come from the store file, when there is one.
    pub fn read(cfg: &Config, export: &Path, store: Option<&Path>) -> Result<Memory> {
        let l = crate::export::load_files(cfg, &crate::export::read_files(export)?)?;
        let mut m = Memory {
            areas: l.areas,
            records: l.records,
        };
        let hidden = cfg.kinds.values().any(|d| !d.export);
        if let Some(path) = store.filter(|p| hidden && p.is_file()) {
            let s = Store::peek(path, cfg)?;
            for r in Memory::of(&s)?.records {
                if !s.is_exported(cfg, &r)? && !m.records.iter().any(|x| x.key == r.key) {
                    m.records.push(r);
                }
            }
        }
        Ok(m)
    }

    fn sorted(mut self) -> Memory {
        self.areas.sort_by(|a, b| a.key.cmp(&b.key));
        self.records.sort_by(|a, b| a.key.cmp(&b.key));
        self
    }
}

/// Where an imported record or area came from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Provenance {
    pub path: String,
    pub fragment: String,
    /// The fingerprint of the source text that was accepted.
    pub source: String,
    /// The fingerprint of what was written then.
    pub content: String,
}

const FIELDS: [&str; 4] = ["import_content", "import_fragment", "import_path", "import_source"];

/// Whether a head field of a record says where it came from.
pub(crate) fn is_provenance(field: &str) -> bool {
    FIELDS.contains(&field)
}

/// How the last line of an imported area starts, and what is between the place and the
/// fingerprints.
const LINE: &str = "Source: ";
const MARK: &str = " (lb import, text ";

fn split_about(about: &str) -> (&str, Option<Provenance>) {
    let (text, last) = about.rsplit_once('\n').unwrap_or(("", about));
    let read = || {
        let rest = last.strip_prefix(LINE)?.strip_suffix(')')?;
        let (place, prints) = rest.rsplit_once(MARK)?;
        let (path, fragment) = place.rsplit_once('#')?;
        let (source, content) = prints.split_once(", content ")?;
        Some(Provenance {
            path: path.into(),
            fragment: fragment.into(),
            source: source.into(),
            content: content.into(),
        })
    };
    match read() {
        Some(p) => (text.trim_end(), Some(p)),
        None => (about, None),
    }
}

/// What an area says without the line about its source.
pub fn area_text(about: &str) -> &str {
    split_about(about).0
}

impl Provenance {
    /// The source of an imported record; `None` for one written in another way.
    pub fn of_record(r: &Record) -> Option<Provenance> {
        let get = |k: &str| r.extra.get(k)?.as_str().map(String::from);
        Some(Provenance {
            path: get("import_path")?,
            fragment: get("import_fragment")?,
            source: get("import_source")?,
            content: get("import_content")?,
        })
    }

    pub fn of_area(a: &Area) -> Option<Provenance> {
        split_about(&a.about).1
    }

    fn fields(&self) -> toml::Table {
        let values = [&self.content, &self.fragment, &self.path, &self.source];
        let pairs = FIELDS.iter().zip(values);
        pairs.map(|(k, v)| (k.to_string(), v.clone().into())).collect()
    }

    /// The text of an area with the line about its source.
    fn about(&self, text: &str) -> String {
        let line = format!(
            "{LINE}{}#{}{MARK}{}, content {})",
            self.path, self.fragment, self.source, self.content
        );
        if text.is_empty() {
            line
        } else {
            format!("{text}\n\n{line}")
        }
    }
}

/// The fingerprint of what a record says; its links and its source are not a part of it.
fn record_print(r: &Record) -> String {
    let mut extra = r.extra.clone();
    extra.retain(|k, _| !is_provenance(k));
    let extra = toml::to_string(&extra).unwrap_or_default();
    let area = r.area.as_deref().unwrap_or("");
    text::digest("c", &[&r.kind, area, &r.title, &r.short, &r.body, &extra])
}

/// The fingerprint of an area; its paths, parent and place in the list are not a part of it.
fn area_print(title: &str, text: &str) -> String {
    text::digest("c", &[AREA, title, text])
}

/// A record or an area that a fragment may belong to.
#[derive(Clone, Copy)]
enum Owner<'a> {
    Record(&'a Record),
    Area(&'a Area),
}

impl<'a> Owner<'a> {
    fn key(self) -> String {
        match self {
            Owner::Record(r) => r.key.clone(),
            Owner::Area(a) => format!("area:{}", a.key),
        }
    }

    fn target(self) -> Target {
        Target {
            key: self.key(),
            version: match self {
                Owner::Record(r) => r.version.clone(),
                Owner::Area(a) => a.revision(),
            },
        }
    }

    fn kind(self) -> &'a str {
        match self {
            Owner::Record(r) => &r.kind,
            Owner::Area(_) => AREA,
        }
    }

    fn active(self) -> bool {
        !matches!(self, Owner::Record(r) if r.state != State::Active)
    }

    fn source(self) -> Option<Provenance> {
        match self {
            Owner::Record(r) => Provenance::of_record(r),
            Owner::Area(a) => Provenance::of_area(a),
        }
    }

    fn print(self) -> String {
        match self {
            Owner::Record(r) => record_print(r),
            Owner::Area(a) => area_print(&a.title, area_text(&a.about)),
        }
    }

    fn title(self) -> &'a str {
        match self {
            Owner::Record(r) => &r.title,
            Owner::Area(a) => &a.title,
        }
    }

    /// What it says, in the form of a proposal.
    fn says(self) -> Previous {
        match self {
            Owner::Record(r) => {
                let lesson = r.kind == LESSON;
                let cue = lesson.then(|| ImportCue::of(&Cue::of(r)));
                Previous {
                    kind: r.kind.clone(),
                    title: r.title.clone(),
                    area: r.area.clone(),
                    short: if lesson { String::new() } else { r.short.clone() },
                    content: if lesson { r.short_text() } else { r.body.clone() },
                    cue,
                    paths: Vec::new(),
                }
            }
            Owner::Area(a) => Previous {
                kind: AREA.into(),
                title: a.title.clone(),
                area: Some(a.key.clone()),
                short: String::new(),
                content: area_text(&a.about).to_string(),
                cue: None,
                paths: a.paths.clone(),
            },
        }
    }

    fn state(self) -> String {
        match self {
            Owner::Record(r) if r.state != State::Active => match &r.replaced_by {
                Some(by) => format!("{} is replaced by {by}", r.key),
                None => format!("{} is retired", r.key),
            },
            _ => format!("{} is active", self.key()),
        }
    }
}

fn owners(m: &Memory) -> Vec<Owner<'_>> {
    let records = m.records.iter().filter(|r| !is_link(r)).map(Owner::Record);
    m.areas.iter().map(Owner::Area).chain(records).collect()
}

// ---- the list ----

/// How a proposal stands to the memory.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImportStatus {
    New,
    /// The memory has it already, from this very text.
    Unchanged,
    /// The source changed since it was imported.
    Changed,
    /// Somebody has to say what to do: see `resolve`.
    Disputed,
}

impl ImportStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            ImportStatus::New => "new",
            ImportStatus::Unchanged => "unchanged",
            ImportStatus::Changed => "changed",
            ImportStatus::Disputed => "disputed",
        }
    }
}

/// The answer to a disputed proposal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Resolve {
    /// Write the proposal over the target.
    Update,
    /// The target stays as it is and counts as imported from this source.
    Keep,
    /// Add another record.
    New,
}

impl Resolve {
    pub fn as_str(self) -> &'static str {
        match self {
            Resolve::Update => "update",
            Resolve::Keep => "keep",
            Resolve::New => "new",
        }
    }
}

/// Where the text of a proposal is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FragmentRef {
    pub path: String,
    /// The name of a [`Fragment`]; `+name` at its end tells several proposals from one
    /// fragment apart.
    #[serde(default = "whole")]
    pub fragment: String,
    /// The fingerprint of the fragment, or of the whole document.
    pub hash: String,
    /// For a reader; not checked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lines: Option<[usize; 2]>,
}

fn whole() -> String {
    DOCUMENT.into()
}

/// A record or an area (`area:KEY`) at a version.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Target {
    pub key: String,
    pub version: String,
}

/// When a lesson applies; its area is the area of the proposal.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct ImportCue {
    /// The condition in words.
    pub when: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub stacks: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub failure: String,
}

impl ImportCue {
    fn of(c: &Cue) -> ImportCue {
        ImportCue {
            when: c.text.clone(),
            stacks: c.stacks.clone(),
            role: c.role.clone(),
            failure: c.failure.clone(),
        }
    }

    fn cue(&self, area: Option<&str>) -> Cue {
        Cue {
            areas: area.map(String::from).into_iter().collect(),
            stacks: self.stacks.clone(),
            role: self.role.clone(),
            failure: self.failure.clone(),
            text: self.when.clone(),
        }
        .cleaned()
    }
}

/// What a target says now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Previous {
    pub kind: String,
    pub title: String,
    #[serde(default)]
    pub area: Option<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub short: String,
    pub content: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cue: Option<ImportCue>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub paths: Vec<String>,
}

/// A record a disputed proposal may be about.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Candidate {
    pub key: String,
    pub version: String,
    pub title: String,
}

/// One proposed record or area. A list for [`check_import`] needs `kind`, `title`, `content`
/// and `source`; the rest is made again from the documents and the memory.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImportProposal {
    #[serde(default)]
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<ImportStatus>,
    /// `decision`, `lesson`, `area`, or another kind of the memory.
    pub kind: String,
    /// The title of a lesson is made from its cue.
    #[serde(default)]
    pub title: String,
    /// The area of a record; for an area its own key.
    #[serde(default)]
    pub area: Option<String>,
    /// The short part, when the first paragraph of the content is too long to be one.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub short: String,
    pub content: String,
    /// For a lesson.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cue: Option<ImportCue>,
    /// For an area: its files.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub paths: Vec<String>,
    /// The text is a decision record of its own.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub adr: bool,
    pub source: FragmentRef,
    /// What an application would change, at the version that was compared.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<Target>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous: Option<Previous>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub candidates: Vec<Candidate>,
    /// The answers a disputed proposal takes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<Resolve>,
    /// The answer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolve: Option<Resolve>,
    /// The proposals of new areas it needs.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub needs: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

/// A chosen list: the `proposals` of a preview, shortened, edited or added to. Other fields
/// of the preview are not read.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct ImportList {
    #[serde(default = "one")]
    pub format: u32,
    pub proposals: Vec<ImportProposal>,
}

fn one() -> u32 {
    1
}

/// A fragment that lorebook makes no proposal from, with the reason.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Unresolved {
    /// The id a proposal for this fragment has.
    pub id: String,
    /// `no_reason`, `no_choice`, `describes`, `ambiguous`, `incomplete`, `not_accepted`,
    /// `not_prose`, `no_area`, `has_area`, `same_text`, `about_the_file` or `source_changed`.
    pub rule: String,
    pub reason: String,
    pub area: Option<String>,
    pub text: String,
    pub source: FragmentRef,
    /// The record that was imported from this fragment before.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<Target>,
}

/// An imported record whose source is not there any more. It stays in the memory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Gone {
    pub key: String,
    pub title: String,
    pub path: String,
    pub fragment: String,
    pub reason: String,
}

/// Everything an import could do.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ImportPreview {
    pub format: u32,
    /// The documents that were read for proposals.
    pub sources: Vec<String>,
    pub proposals: Vec<ImportProposal>,
    pub unresolved: Vec<Unresolved>,
    pub gone: Vec<Gone>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_folders_of_decisions_have_any_case() {
        use DocumentKind::*;
        for (p, want) in [
            ("AGENTS.md", Instructions),
            ("web/api/CLAUDE.md", Instructions),
            ("adr/1.md", Decisions),
            ("docs/ADR/2026/1.markdown", Decisions),
            ("Docs/Decisions/log.MD", Decisions),
            ("decisions/a.txt", Other),
            ("docs/adr.md", Other),
            ("src/decisions/a.md", Other),
            ("docs/agents.md", Other),
        ] {
            assert_eq!(document_kind(p), want, "{p}");
        }
    }

    #[test]
    fn the_source_of_an_area_is_its_last_line() {
        let p = Provenance {
            path: "docs/a#b (c).md".into(),
            fragment: "x/about".into(),
            source: "s-1".into(),
            content: "c-2".into(),
        };
        for text in ["Text.\n\nMore.", ""] {
            let about = p.about(text);
            assert_eq!(split_about(&about), (text, Some(p.clone())));
        }
        let by_hand = "Text.\nSource: the wiki";
        assert_eq!(split_about(by_hand), (by_hand, None));
    }

    #[test]
    fn a_long_first_paragraph_gets_a_short_part() {
        let cfg = Config::default();
        let long = "We keep the queue in the database. ".repeat(60);
        let short = compare::short_for(&cfg, "decision", "T", &long);
        assert!(short.ends_with('.') && crate::tokens::count(&short) <= 300, "{short}");
        assert_eq!(compare::short_for(&cfg, "decision", "T", &"word ".repeat(400)), "T");
        assert_eq!(compare::short_for(&cfg, "decision", "T", "Brief."), "");
    }
}
