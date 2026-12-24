//! The fragments of the documents against the memory: which record came from which text, what
//! changed since, and which area a new record belongs to.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use super::propose::{self, Read, Unit};
use super::text::{self, Page};
use super::{
    AREA, Candidate, Document, DocumentKind, Fragment, FragmentRef, Gone, ImportCue, ImportPreview, ImportProposal,
    ImportStatus, Memory, Owner, Previous, Provenance, Resolve, Sources, Unresolved, all_fragments, owners,
    proposal_id,
};
use crate::config::Config;
use crate::conflict::is_link;
use crate::lessons::{Cue, LESSON};
use crate::model::{Area, LinkExpr, Record, State};
use crate::stems::stems;

/// What is known about the fragment of a proposal.
#[derive(Clone)]
pub(super) struct Standing<'a> {
    pub status: ImportStatus,
    pub target: Option<Owner<'a>>,
    pub candidates: Vec<Owner<'a>>,
    pub options: Vec<Resolve>,
    pub notes: Vec<String>,
}

impl<'a> Standing<'a> {
    fn new(status: ImportStatus, target: Option<Owner<'a>>) -> Standing<'a> {
        Standing {
            status,
            target,
            candidates: Vec::new(),
            options: Vec::new(),
            notes: Vec::new(),
        }
    }

    fn disputed(candidates: Vec<Owner<'a>>, options: &[Resolve], note: String) -> Standing<'a> {
        Standing {
            target: candidates
                .first()
                .copied()
                .filter(|c| candidates.len() == 1 && c.active()),
            candidates,
            options: options.to_vec(),
            notes: vec![note],
            ..Standing::new(ImportStatus::Disputed, None)
        }
    }
}

/// The owners of a fragment that were imported from it.
#[derive(Clone)]
pub(super) enum Match<'a> {
    None,
    One(Owner<'a>),
    Many(Vec<Owner<'a>>),
}

const UPDATE_KEEP: [Resolve; 2] = [Resolve::Update, Resolve::Keep];
const ANY: [Resolve; 3] = [Resolve::Update, Resolve::Keep, Resolve::New];

/// How a fragment with this hash stands to what was imported from it.
pub(super) fn standing<'a>(found: &Match<'a>, path: &str, hash: &str) -> Option<Standing<'a>> {
    let o = match found {
        Match::None => return None,
        Match::One(o) => *o,
        Match::Many(all) => {
            let keys: Vec<String> = all.iter().map(|o| o.key()).collect();
            let note = format!(
                "it could be the new text of {}: name one as the target",
                keys.join(" or ")
            );
            return Some(Standing::disputed(all.clone(), &ANY, note));
        }
    };
    let from = o.source()?;
    let same = from.source == hash;
    if !o.active() {
        if same {
            let mut s = Standing::new(ImportStatus::Unchanged, Some(o));
            s.notes.push(format!("{}: nothing to import", o.state()));
            return Some(s);
        }
        let note = format!("the source changed, and {}", o.state());
        return Some(Standing::disputed(vec![o], &[Resolve::New, Resolve::Keep], note));
    }
    if o.print() != from.content {
        let source = if same { "is the same" } else { "changed too" };
        let note = format!("{} was edited after its import; the source {source}", o.key());
        return Some(Standing::disputed(vec![o], &UPDATE_KEEP, note));
    }
    if !same {
        return Some(Standing::new(ImportStatus::Changed, Some(o)));
    }
    if from.path != path {
        let mut s = Standing::new(ImportStatus::Changed, Some(o));
        s.notes.push(format!("the text moved here from {}", from.path));
        return Some(s);
    }
    Some(Standing::new(ImportStatus::Unchanged, Some(o)))
}

fn words(text: &str) -> BTreeSet<String> {
    stems(text)
        .split(' ')
        .filter(|w| w.len() > 1)
        .map(String::from)
        .collect()
}

/// How alike two texts are, from 0 to 1.
fn likeness(a: &BTreeSet<String>, b: &BTreeSet<String>) -> f64 {
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    2.0 * a.intersection(b).count() as f64 / (a.len() + b.len()) as f64
}

fn owner_words(o: Owner) -> BTreeSet<String> {
    let s = o.says();
    let when = s.cue.map(|c| c.when).unwrap_or_default();
    words(&format!("{} {} {when}", s.title, s.content))
}

/// Finds the record of each unit of one document: by the same text, then by the name of the
/// fragment, then by likeness. What fits more than one is left open. Returns the owners
/// that no unit took.
fn pair<'a>(units: &[Unit], hashes: &[String], mut left: Vec<Owner<'a>>) -> (Vec<Match<'a>>, Vec<Owner<'a>>) {
    const ALIKE: f64 = 0.5;
    const CLEARLY: f64 = 0.15;
    let mut out: Vec<Match> = vec![Match::None; units.len()];
    // An active record goes before a replaced one of the same fragment.
    left.sort_by_key(|o| !o.active());
    let from = |o: &Owner| o.source().map(|p| (p.fragment, p.source)).unwrap_or_default();
    for by_name in [true, false] {
        for (i, u) in units.iter().enumerate() {
            if !matches!(out[i], Match::None) {
                continue;
            }
            let fits = |o: &Owner| from(o).1 == hashes[i] && (!by_name || from(o).0 == u.label);
            let mut found: Vec<Owner> = left.iter().copied().filter(|o| fits(o)).collect();
            if !by_name {
                found.truncate(1);
            }
            let Some(first) = found.first().copied() else { continue };
            left.retain(|o| !found.iter().any(|f| f.key() == o.key()));
            found.retain(|o| o.active() == first.active());
            out[i] = if found.len() > 1 && first.active() {
                Match::Many(found)
            } else {
                Match::One(first)
            };
        }
    }
    for active in [true, false] {
        let mut names: Vec<&str> = units.iter().map(|u| text::base_name(&u.label)).collect();
        names.sort();
        names.dedup();
        for name in names {
            let here: Vec<usize> = (0..units.len())
                .filter(|i| matches!(out[*i], Match::None) && text::base_name(&units[*i].label) == name)
                .collect();
            let fits = |o: &Owner| o.active() == active && text::base_name(&from(o).0) == name;
            let found: Vec<Owner> = left.iter().copied().filter(|o| fits(o)).collect();
            if here.is_empty() || found.is_empty() {
                continue;
            }
            left.retain(|o| !fits(o));
            for i in &here {
                out[*i] = if here.len() == 1 && found.len() == 1 {
                    Match::One(found[0])
                } else {
                    Match::Many(found.clone())
                };
            }
        }
    }
    // A text whose first words changed: the best pair on both sides, and clearly the best.
    let free: Vec<usize> = (0..units.len()).filter(|i| matches!(out[*i], Match::None)).collect();
    if free.is_empty() || left.is_empty() {
        return (out, left);
    }
    let texts: Vec<BTreeSet<String>> = free.iter().map(|i| words(&units[*i].text)).collect();
    let owned: Vec<BTreeSet<String>> = left.iter().map(|o| owner_words(*o)).collect();
    let score = |u: usize, o: usize| likeness(&texts[u], &owned[o]);
    let mut taken: BTreeSet<usize> = BTreeSet::new();
    for (u, i) in free.iter().enumerate() {
        let mut close: Vec<(f64, usize)> = (0..left.len())
            .map(|o| (score(u, o), o))
            .filter(|x| x.0 >= ALIKE)
            .collect();
        close.sort_by(|a, b| b.0.total_cmp(&a.0));
        let Some((best, o)) = close.first().copied() else {
            continue;
        };
        let rival = close.get(1).map_or(0.0, |x| x.0);
        let other = (0..free.len())
            .filter(|x| *x != u)
            .map(|x| score(x, o))
            .fold(0.0, f64::max);
        out[*i] = if best - rival >= CLEARLY && best - other >= CLEARLY {
            Match::One(left[o])
        } else {
            Match::Many(close.iter().map(|x| left[x.1]).collect())
        };
        taken.extend(close.iter().map(|x| x.1));
    }
    let mut n = 0;
    left.retain(|_| {
        n += 1;
        !taken.contains(&(n - 1))
    });
    (out, left)
}

/// One document as it is compared.
pub(super) struct Compared<'a> {
    pub doc: &'a Document,
    pub units: Vec<Unit>,
    pub hashes: Vec<String>,
    pub found: Vec<Match<'a>>,
    /// Imported from a section, a whole document or a part of a fragment, by an agent.
    pub cited: Vec<Owner<'a>>,
    pub fragments: Vec<Fragment>,
}

/// An area that a description proposes.
struct NewArea {
    key: String,
    folder: String,
    id: String,
    root: bool,
}

/// Every fragment with its standing.
pub(super) struct Scan<'a> {
    pub memory: &'a Memory,
    pub docs: Vec<Compared<'a>>,
    pub gone: Vec<Gone>,
}

/// A text as it is compared: spaces, case and a full stop at the end do not count.
fn plain(s: &str) -> String {
    let w: Vec<String> = s.split_whitespace().map(str::to_lowercase).collect();
    w.join(" ").trim_end_matches('.').to_string()
}

pub(super) fn is_same(a: &str, b: &str) -> bool {
    plain(a) == plain(b)
}

impl<'a> Scan<'a> {
    pub fn new(memory: &'a Memory, sources: &'a Sources) -> Scan<'a> {
        let mut by_path: BTreeMap<String, Vec<Owner>> = BTreeMap::new();
        for o in owners(memory) {
            if let Some(p) = o.source() {
                by_path.entry(p.path).or_default().push(o);
            }
        }
        let mut order: Vec<&Document> = sources.documents.iter().collect();
        order.sort_by(|a, b| a.path.cmp(&b.path));
        order.dedup_by(|a, b| a.path == b.path);
        let mut docs = Vec::new();
        let mut gone = Vec::new();
        let lost = |o: Owner, reason: &str| {
            let p = o.source().filter(|_| o.active())?;
            Some(Gone {
                key: o.key(),
                title: o.title().to_string(),
                path: p.path,
                fragment: p.fragment,
                reason: reason.into(),
            })
        };
        for doc in order {
            let here = by_path.remove(&doc.path).unwrap_or_default();
            if doc.kind() == DocumentKind::Other && here.is_empty() {
                continue;
            }
            let page = Page::read(&doc.text);
            let units = propose::units(doc, &page);
            let fragments = all_fragments(&page, &units);
            let hashes: Vec<String> = units.iter().map(|u| text::source_hash(&u.text)).collect();
            let of_unit = |o: &Owner| {
                let f = o.source().map(|p| p.fragment).unwrap_or_default();
                !f.contains('+') && (units.iter().any(|u| u.label == f) || !fragments.iter().any(|x| x.name == f))
            };
            let (mine, cited): (Vec<Owner>, Vec<Owner>) = here.into_iter().partition(|o| of_unit(o));
            let (found, left) = pair(&units, &hashes, mine);
            let (cited, lost_parts): (Vec<Owner>, Vec<Owner>) = cited.into_iter().partition(|o| {
                let f = o.source().map(|p| p.fragment).unwrap_or_default();
                let base = f.split('+').next().unwrap_or("");
                fragments.iter().any(|x| x.name == base)
            });
            let away = left.into_iter().chain(lost_parts);
            gone.extend(away.filter_map(|o| lost(o, "the document has no such text any more")));
            docs.push(Compared {
                doc,
                units,
                hashes,
                found,
                cited,
                fragments,
            });
        }
        // A file with another name now: the same text in a document whose record lost its own.
        for o in by_path.into_values().flatten() {
            let p = o.source().map(|p| p.source).unwrap_or_default();
            let mut places: Vec<&mut Match> = Vec::new();
            for d in &mut docs {
                let same = d.hashes.iter().zip(&mut d.found);
                places.extend(
                    same.filter(|(h, f)| **h == p && matches!(f, Match::None))
                        .map(|(_, f)| f),
                );
            }
            match places.as_mut_slice() {
                [one] if o.active() => **one = Match::One(o),
                _ => gone.extend(lost(o, "the document is not in the project any more")),
            }
        }
        Scan { memory, docs, gone }
    }

    /// Records that name a document in their refs and nothing about the import: written by
    /// hand or by an older import.
    fn legacy(&self, path: &str) -> Vec<Owner<'a>> {
        let names = |r: &&Record| r.refs.iter().any(|e| LinkExpr::parse(e).is_ok_and(|e| e.names(path)));
        self.memory
            .records
            .iter()
            .filter(|r| r.state == State::Active && !is_link(r) && r.kind != "spec")
            .filter(|r| Provenance::of_record(r).is_none())
            .filter(names)
            .map(Owner::Record)
            .collect()
    }

    /// How a proposal for a fragment nothing was imported from stands to the memory.
    pub fn fresh(&self, p: &ImportProposal) -> Standing<'a> {
        if p.kind == AREA {
            let key = p.area.as_deref().unwrap_or("");
            return match self.memory.areas.iter().find(|a| a.key == key) {
                Some(a) => {
                    let note = format!("the area {key} is there, and it was not imported from this text");
                    Standing::disputed(vec![Owner::Area(a)], &UPDATE_KEEP, note)
                }
                None => Standing::new(ImportStatus::New, None),
            };
        }
        let same: Vec<Owner> = self.twins(p);
        if !same.is_empty() {
            let keys: Vec<String> = same.iter().map(|o| o.key()).collect();
            let note = format!("the memory has the same {} already: {}", p.kind, keys.join(", "));
            // One that came from another text stays with that text.
            let own = same.iter().all(|o| o.source().is_none());
            let mut s = Standing::disputed(same, if own { &ANY } else { &[Resolve::New] }, note);
            s.target = s.target.filter(|_| own);
            return s;
        }
        let mut old = self.legacy(&p.source.path);
        if old.is_empty() {
            return Standing::new(ImportStatus::New, None);
        }
        let mine = words(&format!("{} {}", p.title, p.content));
        old.sort_by(|a, b| {
            let of = |o: &Owner| likeness(&mine, &owner_words(*o));
            of(b).total_cmp(&of(a)).then(a.key().cmp(&b.key()))
        });
        let keys: Vec<String> = old.iter().map(|o| o.key()).collect();
        let note = format!(
            "{} refer(s) to {} without saying which text it is from: is this one of them?",
            keys.join(", "),
            p.source.path
        );
        Standing::disputed(old, &ANY, note)
    }

    /// Active records of the kind that say the same.
    fn twins(&self, p: &ImportProposal) -> Vec<Owner<'a>> {
        let when = p.cue.as_ref().map(|c| c.when.as_str()).unwrap_or("");
        let all = self
            .memory
            .records
            .iter()
            .filter(|r| r.state == State::Active && r.kind == p.kind);
        let same = |r: &&Record| {
            if p.kind == LESSON {
                is_same(&r.short_text(), &p.content) && is_same(&Cue::of(r).text, when)
            } else {
                is_same(&r.title, &p.title)
            }
        };
        all.filter(same).map(Owner::Record).collect()
    }
}

/// The areas whose files hold a path most closely.
fn holders<'b>(areas: impl Iterator<Item = (&'b str, Vec<LinkExpr>)>, path: &str) -> Vec<&'b str> {
    let mut best: Vec<(&str, usize)> = Vec::new();
    for (key, links) in areas {
        let fit = links
            .iter()
            .filter(|l| l.matches(path) || l.folder() == path && !path.is_empty());
        if let Some(n) = fit.map(|l| l.folder().len()).max() {
            best.push((key, n));
        }
    }
    let top = best.iter().map(|b| b.1).max();
    best.into_iter().filter(|b| Some(b.1) == top).map(|b| b.0).collect()
}

/// Chooses areas for records and names the new ones.
struct Areas<'a> {
    known: &'a [Area],
    links: Vec<Vec<LinkExpr>>,
    new: Vec<NewArea>,
    files: &'a [String],
}

impl<'a> Areas<'a> {
    fn folder_exists(&self, path: &str) -> bool {
        let inside = format!("{path}/");
        self.files.iter().any(|f| f.starts_with(&inside))
    }

    fn known_holders(&self, path: &str) -> Vec<&'a str> {
        let all = self.known.iter().zip(&self.links);
        holders(all.map(|(a, l)| (a.key.as_str(), l.clone())), path)
    }

    /// The area that has exactly this folder.
    fn known_at(&self, folder: &str) -> Option<&'a Area> {
        let all = self.known.iter().zip(&self.links);
        let mut found = all.filter(|(_, l)| l.iter().any(|e| e.suffix.is_empty() && e.folder() == folder));
        found.next().map(|(a, _)| a).filter(|_| !folder.is_empty())
    }

    fn of_path(&self, path: &str) -> Vec<String> {
        let known = self.known_holders(path);
        if !known.is_empty() {
            return known.into_iter().map(String::from).collect();
        }
        let mut new: Vec<&NewArea> = self
            .new
            .iter()
            .filter(|a| !a.root && crate::model::holds(&a.folder, path))
            .collect();
        new.sort_by_key(|a| std::cmp::Reverse(a.folder.len()));
        new.first().map(|a| a.key.clone()).into_iter().collect()
    }

    /// The area of a text: by the files it names, the folder of its document, the headings
    /// around it, then the area of the whole project. What is known goes before what is new.
    fn choose(&self, doc: &Document, u: &Unit) -> std::result::Result<String, Option<String>> {
        let mut found: BTreeSet<String> = BTreeSet::new();
        for p in propose::named_paths(&u.text) {
            if self.files.contains(&p) || self.folder_exists(&p) {
                found.extend(self.of_path(&p));
            }
        }
        if found.is_empty() && !doc.folder().is_empty() && doc.kind() == DocumentKind::Instructions {
            found.extend(self.of_path(doc.folder()));
        }
        for h in u.around.iter().rev() {
            if !found.is_empty() {
                break;
            }
            let head = words(h);
            let fits = |key: &str, title: &str| {
                let (k, t) = (words(key), words(title));
                (!k.is_empty() && k.is_subset(&head)) || (!t.is_empty() && t == head)
            };
            found.extend(
                self.known
                    .iter()
                    .filter(|a| fits(&a.key, &a.title))
                    .map(|a| a.key.clone()),
            );
            if found.is_empty() {
                found.extend(self.new.iter().filter(|a| fits(&a.key, "")).map(|a| a.key.clone()));
            }
        }
        if found.is_empty() {
            // A project described in its root document, or one that has a single area.
            let whole = self.known.iter().find(|a| {
                Provenance::of_area(a).is_some_and(|p| !p.path.contains('/') && p.fragment.ends_with("about"))
            });
            let root = self.new.iter().find(|a| a.root).map(|a| a.key.clone());
            let single = Some(self.known).filter(|k| k.len() == 1).map(|k| k[0].key.clone());
            found.extend(whole.map(|a| a.key.clone()).or(root).or(single));
        }
        match found.len() {
            1 => Ok(found.pop_first().unwrap_or_default()),
            0 => Err(None),
            _ => {
                let keys: Vec<String> = found.into_iter().collect();
                Err(Some(format!("more than one area fits: {}", keys.join(", "))))
            }
        }
    }

    fn key_for(&self, folder: &str) -> Option<String> {
        let ascii = |s: &str| {
            let name: Vec<String> = s
                .split(|c: char| !c.is_ascii_alphanumeric())
                .filter(|w| !w.is_empty())
                .map(str::to_ascii_lowercase)
                .collect();
            name.join("-")
        };
        let parts: Vec<&str> = folder.split('/').collect();
        (1..=parts.len())
            .map(|n| ascii(&parts[parts.len() - n..].join("-")))
            .find(|k| !k.is_empty() && !self.new.iter().any(|a| &a.key == k && a.folder != folder))
    }
}

fn human(name: &str) -> String {
    let name = name.replace(['-', '_'], " ");
    let mut c = name.chars();
    c.next().map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
}

/// The first sentences that fit the limit of a short part, when the first paragraph does
/// not; empty when it does.
pub(super) fn short_for(cfg: &Config, kind: &str, title: &str, content: &str) -> String {
    let lead = crate::chunk::lead(content).1;
    let Some(limit) = cfg.kinds.get(kind).and_then(|d| d.short_limit) else {
        return String::new();
    };
    if crate::tokens::count(&lead) <= limit {
        return String::new();
    }
    let line: Vec<&str> = lead.split_whitespace().collect();
    let line = line.join(" ");
    let mut end = 0;
    for (i, _) in line.match_indices(". ") {
        if crate::tokens::count(&line[..=i]) > limit {
            break;
        }
        end = i + 1;
    }
    if end == 0 {
        title.to_string()
    } else {
        line[..end].to_string()
    }
}

/// Reads the documents and compares what they say with the memory. The proposals are in the
/// order of the documents; the same input gives the same list.
pub fn preview_import(cfg: &Config, memory: &Memory, sources: &Sources) -> ImportPreview {
    preview(cfg, &Scan::new(memory, sources), sources)
}

fn preview(cfg: &Config, scan: &Scan, sources: &Sources) -> ImportPreview {
    let mut areas = Areas {
        known: &scan.memory.areas,
        links: scan
            .memory
            .areas
            .iter()
            .map(|a| a.paths.iter().filter_map(|p| LinkExpr::parse(p).ok()).collect())
            .collect(),
        new: Vec::new(),
        files: &sources.files,
    };
    let mut out = ImportPreview {
        format: 1,
        sources: scan
            .docs
            .iter()
            .filter(|d| d.doc.kind() != DocumentKind::Other)
            .map(|d| d.doc.path.clone())
            .collect(),
        proposals: Vec::new(),
        unresolved: Vec::new(),
        gone: scan.gone.clone(),
    };
    // Areas first: the records of every document may belong to them.
    let mut drafts: HashMap<(usize, usize), AreaDraft> = HashMap::new();
    for (d, r) in scan.docs.iter().enumerate() {
        for (n, u) in r.units.iter().enumerate() {
            let known = match &r.found[n] {
                Match::One(Owner::Area(a)) => Some(*a),
                _ => None,
            };
            if let Some(draft) = area_draft(&areas, r.doc, u, known) {
                if let Ok(a) = &draft {
                    areas.new.push(NewArea {
                        key: a.area.clone().unwrap_or_default(),
                        folder: area_folder(r.doc, u, &areas).unwrap_or_default(),
                        id: proposal_id(&r.doc.path, &u.label),
                        root: a.paths.is_empty(),
                    });
                }
                drafts.insert((d, n), draft);
            }
        }
    }
    for (d, r) in scan.docs.iter().enumerate() {
        // The records an agent made from sections and whole documents, by their lines.
        let mut rows: Vec<(usize, Row)> = Vec::new();
        for (n, u) in r.units.iter().enumerate() {
            let row = unit_row(cfg, scan, &areas, r, n, drafts.remove(&(d, n)));
            // Nothing is asked about an ordinary document.
            if r.doc.kind() != DocumentKind::Other || !matches!(r.found[n], Match::None) {
                rows.push((u.range.start, row));
            }
        }
        for o in &r.cited {
            rows.extend(cited_row(r, *o));
        }
        rows.sort_by_key(|x| x.0);
        for (_, row) in rows {
            match row {
                Row::Proposal(p) => out.proposals.push(*p),
                Row::Unresolved(u) => out.unresolved.push(*u),
            }
        }
    }
    repeated(&mut out);
    let new: HashMap<&str, &str> = areas.new.iter().map(|a| (a.key.as_str(), a.id.as_str())).collect();
    let known = |k: &str| scan.memory.areas.iter().any(|a| a.key == k);
    for p in out.proposals.iter_mut().filter(|p| p.kind != AREA) {
        if let Some(id) = p.area.as_deref().filter(|a| !known(a)).and_then(|a| new.get(a)) {
            p.needs = vec![id.to_string()];
        }
    }
    out
}

/// The area a unit makes, or the rule and the reason why it makes none.
type AreaDraft = std::result::Result<Previous, (&'static str, String)>;

enum Row {
    Proposal(Box<ImportProposal>),
    Unresolved(Box<Unresolved>),
}

/// The folder a unit describes, as it is in the project.
fn area_folder(doc: &Document, u: &Unit, areas: &Areas) -> Option<String> {
    match &u.read {
        Read::About { .. } => Some(doc.folder().to_string()),
        Read::Folder { path, .. } => {
            let near = text::join(doc.folder(), path);
            [near, path.clone()].into_iter().find(|p| areas.folder_exists(p))
        }
        _ => None,
    }
}

/// The area a unit describes, or why it makes none. `None`: the unit is about something else.
fn area_draft(areas: &Areas, doc: &Document, u: &Unit, known: Option<&Area>) -> Option<AreaDraft> {
    let (title, body) = match &u.read {
        Read::About { title, text } => (title.clone(), text),
        Read::Folder { text, .. } => (None, text),
        _ => return None,
    };
    let folder = area_folder(doc, u, areas)?;
    let last = folder.rsplit('/').next().unwrap_or("");
    let paths = if folder.is_empty() {
        Vec::new()
    } else {
        vec![format!("{}/**", LinkExpr::exactly(&folder))]
    };
    let key = if let Some(a) = known {
        a.key.clone()
    } else if let Some(a) = areas.known_at(&folder) {
        a.key.clone()
    } else if folder.is_empty() {
        "project".into()
    } else {
        let over = areas.known_holders(&folder);
        if let Some(a) = over.first() {
            return Some(Err(("has_area", format!("the area {a} has {folder} already"))));
        }
        match areas.key_for(&folder) {
            Some(k) => k,
            None => {
                return Some(Err((
                    "ambiguous",
                    format!("no key can be made from the name of {folder}"),
                )));
            }
        }
    };
    if let Some(a) = areas.new.iter().find(|a| a.key == key) {
        return Some(Err(("same_text", format!("{} describes the area {key} already", a.id))));
    }
    let known = known.or_else(|| areas.known.iter().find(|a| a.key == key));
    let title = title
        .filter(|_| matches!(u.read, Read::About { .. }))
        .or_else(|| known.map(|a| a.title.clone()))
        .unwrap_or_else(|| if last.is_empty() { "Project".into() } else { human(last) });
    Some(Ok(Previous {
        kind: AREA.into(),
        title,
        area: Some(key),
        short: String::new(),
        content: body.clone(),
        cue: None,
        paths,
    }))
}

fn proposal(says: Previous, source: FragmentRef) -> ImportProposal {
    ImportProposal {
        id: proposal_id(&source.path, &source.fragment),
        status: None,
        kind: says.kind,
        title: says.title,
        area: says.area,
        short: says.short,
        content: says.content,
        cue: says.cue,
        paths: says.paths,
        adr: false,
        source,
        target: None,
        previous: None,
        candidates: Vec::new(),
        options: Vec::new(),
        resolve: None,
        needs: Vec::new(),
        notes: Vec::new(),
    }
}

/// A proposal with its standing written into it.
fn stand(mut p: ImportProposal, s: Standing) -> ImportProposal {
    p.status = Some(s.status);
    p.target = s.target.map(Owner::target);
    p.previous = s
        .target
        .filter(|_| s.status != ImportStatus::Unchanged)
        .map(Owner::says);
    p.candidates = s
        .candidates
        .iter()
        .map(|o| {
            let t = o.target();
            Candidate {
                key: t.key,
                version: t.version,
                title: o.title().to_string(),
            }
        })
        .collect();
    p.options = s.options;
    p.notes.extend(s.notes);
    p
}

fn unit_row(cfg: &Config, scan: &Scan, areas: &Areas, r: &Compared, n: usize, area: Option<AreaDraft>) -> Row {
    let u = &r.units[n];
    let source = FragmentRef {
        path: r.doc.path.clone(),
        fragment: u.label.clone(),
        hash: r.hashes[n].clone(),
        lines: Some([u.range.start + 1, u.range.end]),
    };
    let before = standing(&r.found[n], &r.doc.path, &r.hashes[n]);
    let owner = before.as_ref().and_then(|s| s.target);
    if let (Some(s), Some(o)) = (&before, owner)
        && s.status == ImportStatus::Unchanged
    {
        return Row::Proposal(Box::new(stand(proposal(o.says(), source), s.clone())));
    }
    let chosen = areas.choose(r.doc, u);
    let unresolved = |rule: &str, reason: String, source: FragmentRef| {
        let was = match &r.found[n] {
            Match::One(o) => Some(o.target()),
            _ => None,
        };
        let more = was
            .as_ref()
            .map(|t| format!("; {} was imported from this place", t.key));
        Row::Unresolved(Box::new(Unresolved {
            id: proposal_id(&source.path, &source.fragment),
            rule: rule.into(),
            reason: reason + &more.unwrap_or_default(),
            area: chosen.clone().ok(),
            text: u.text.clone(),
            source,
            target: was,
        }))
    };
    // A record that has an area keeps it: somebody may have moved it there.
    let place = match owner {
        Some(Owner::Record(o)) => o.area.clone().ok_or(None),
        _ => chosen.clone(),
    };
    let mut adr = false;
    let mut notes = Vec::new();
    let read = match &u.read {
        Read::Folder { or, .. } => or,
        r => r,
    };
    let says = match (read, area) {
        (_, Some(Ok(a))) => a,
        (_, Some(Err((rule, why)))) => return unresolved(rule, why, source),
        (
            Read::Decision {
                title,
                text,
                adr: is_adr,
                notes: said,
            },
            _,
        ) => {
            adr = *is_adr;
            notes.extend(said.clone());
            if let Err(why) = &place
                && owner.is_none()
            {
                notes.push(why.clone().unwrap_or_else(|| "no area fits".into()) + ": set one, or leave it without");
            }
            Previous {
                kind: "decision".into(),
                title: title.clone(),
                area: place.ok(),
                short: short_for(cfg, "decision", title, text),
                content: text.clone(),
                cue: None,
                paths: Vec::new(),
            }
        }
        (Read::Lesson { when, text }, _) => {
            let mut cue = match owner {
                Some(Owner::Record(o)) => ImportCue::of(&Cue::of(o)),
                _ => ImportCue::default(),
            };
            cue.when = when.clone();
            let area = match place {
                Ok(a) => Some(a),
                Err(_) if !cue.cue(None).is_empty() => None,
                Err(why) => {
                    let why = why.unwrap_or_else(|| "no area fits".into());
                    let why = format!("it reads as a lesson, but a lesson needs an area: {why}");
                    return unresolved("no_area", why, source);
                }
            };
            Previous {
                kind: LESSON.into(),
                title: cue.cue(area.as_deref()).line(),
                area,
                short: String::new(),
                content: text.clone(),
                cue: Some(cue),
                paths: Vec::new(),
            }
        }
        (Read::Nothing { rule, reason }, _) => {
            // An edited record whose source is the same: its own text is all there is.
            if let (Some(s), Some(o)) = (&before, owner)
                && s.status == ImportStatus::Disputed
                && o.source().is_some_and(|p| p.source == r.hashes[n])
            {
                return Row::Proposal(Box::new(stand(proposal(o.says(), source), s.clone())));
            }
            return unresolved(rule, reason.clone(), source);
        }
        (Read::About { .. } | Read::Folder { .. }, None) => {
            return unresolved("describes", "it describes something".into(), source);
        }
    };
    if let Some(o) = owner.filter(|o| o.kind() != says.kind) {
        let why = format!("it reads as a {} now, but {} is a {}", says.kind, o.key(), o.kind());
        return unresolved("source_changed", why, source);
    }
    let mut p = proposal(says, source);
    p.adr = adr;
    p.notes = notes;
    if before.is_none()
        && let Some(o) = scan.twins(&p).into_iter().find(|o| o.says().content == p.content)
    {
        let source = p.source;
        return unresolved("same_text", format!("{} says the same already", o.key()), source);
    }
    let s = before.unwrap_or_else(|| scan.fresh(&p));
    Row::Proposal(Box::new(stand(p, s)))
}

/// A record that an agent made from a section, a whole document or a part of a fragment:
/// lorebook has no text to propose, it only says whether the source changed.
fn cited_row(r: &Compared, o: Owner) -> Option<(usize, Row)> {
    let from = o.source()?;
    let base = from.fragment.split('+').next().unwrap_or("");
    let f = r.fragments.iter().find(|f| f.name == base)?;
    let source = FragmentRef {
        path: r.doc.path.clone(),
        fragment: from.fragment.clone(),
        hash: f.hash.clone(),
        lines: Some(f.lines),
    };
    let s = standing(&Match::One(o), &r.doc.path, &f.hash)?;
    let row = if from.source == f.hash {
        Row::Proposal(Box::new(stand(proposal(o.says(), source), s)))
    } else if o.active() {
        Row::Unresolved(Box::new(Unresolved {
            id: proposal_id(&source.path, &source.fragment),
            rule: "source_changed".into(),
            reason: format!("the text {} was made from changed: read both", o.key()),
            area: o.says().area,
            text: f.text.clone(),
            source,
            target: Some(o.target()),
        }))
    } else {
        return None;
    };
    Some((f.lines[0] - 1, row))
}

/// What a second text says again makes no second proposal: the list as it is can be applied.
fn repeated(out: &mut ImportPreview) {
    let mut first: HashMap<(String, String, String), (String, String)> = HashMap::new();
    let mut keep = Vec::new();
    for p in std::mem::take(&mut out.proposals) {
        // Lessons for one condition have one title.
        let more = if p.kind == LESSON {
            plain(&p.content)
        } else {
            String::new()
        };
        let key = (p.kind.clone(), plain(&p.title), more);
        if p.status == Some(ImportStatus::New)
            && let Some((id, content)) = first.get(&key)
        {
            let same = if plain(content) == plain(&p.content) {
                "text"
            } else {
                "title"
            };
            out.unresolved.push(Unresolved {
                id: p.id,
                rule: "same_text".into(),
                reason: format!("{id} has the same {same}"),
                area: p.area,
                text: p.content,
                source: p.source,
                target: None,
            });
            continue;
        }
        first.entry(key).or_insert((p.id.clone(), p.content.clone()));
        keep.push(p);
    }
    out.proposals = keep;
    out.unresolved.sort_by(|a, b| {
        let at = |u: &Unresolved| (u.source.path.clone(), u.source.lines);
        at(a).cmp(&at(b))
    });
}
