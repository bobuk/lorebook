//! The part of memory an agent needs before work (decisions 10, 15): the specs of the areas
//! of the files it will touch, then the closest decisions, then chunks found for its query,
//! chunk by chunk while the token budget lasts. The rendered text never goes over it.
//!
//! A record is never shown without its open conflicts: the first piece of a record is
//! charged together with a notice for each of them, and stays out when they do not fit
//! together. The short parts of the other sides come last, in what is left of the budget;
//! they bring no notices of their own, so links are followed one step only.

use std::collections::{BTreeMap, BTreeSet};

use rusqlite::params;
use serde::Serialize;

use crate::chunk::Chunk;
use crate::conflict::Conflict;
use crate::git::Checkout;
use crate::model::{Area, LinkExpr, Record, State};
use crate::search::Query;
use crate::store::Filter;
use crate::tokens::count;
use crate::{Error, Result, Store};

/// What an agent asks for.
#[derive(Debug, Clone, Default)]
pub struct Ask {
    /// Paths relative to the folder of lorebook.toml.
    pub paths: Vec<String>,
    pub areas: Vec<String>,
    pub query: Option<String>,
    /// Tokens of the rendered text; 0 means 1500.
    pub budget: usize,
    /// At most this many decisions; 0 means 5.
    pub decisions: usize,
}

/// Why a piece is in the context.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    Spec,
    Decision,
    Found,
    /// The short part of the other side of an open conflict.
    Conflict,
}

/// One piece of the context: a chunk of a record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Piece {
    pub reason: Reason,
    pub key: String,
    pub n: usize,
    pub title: String,
    pub heading: Option<String>,
    pub text: String,
    /// Tokens of the piece as rendered.
    pub tokens: usize,
}

/// An open conflict of a record in the context; one per link, for both of its sides.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ConflictNotice {
    pub id: String,
    /// The keys of the two sides; those of an included memory are `name:KEY`.
    pub sides: [String; 2],
    /// The reason, cut to one line of at most 40 tokens.
    pub reason: String,
    /// The commands that show the sides, in the same order.
    pub read: [String; 2],
    /// Tokens of the notice as rendered.
    pub tokens: usize,
}

/// The context: its areas, pieces and what did not fit.
#[derive(Debug, Clone, Serialize)]
pub struct Context {
    pub areas: Vec<String>,
    /// Every open conflict of the selected records; they count toward the budget.
    pub conflicts: Vec<ConflictNotice>,
    pub pieces: Vec<Piece>,
    pub budget: usize,
    pub tokens: usize,
    /// Addresses (KEY#n) that matched but did not fit.
    pub left_out: Vec<String>,
}

/// The areas of some paths: the most specific matching areas first, then their parents.
/// Only what is written counts; [`Store::context_in`] follows renamed files too.
pub fn areas_of(areas: &[Area], paths: &[String]) -> Vec<String> {
    let read: Vec<Vec<LinkExpr>> = areas
        .iter()
        .map(|a| a.paths.iter().filter_map(|p| LinkExpr::parse(p).ok()).collect())
        .collect();
    let found: Vec<Vec<&str>> = paths
        .iter()
        .map(|p| {
            let p = p.trim_end_matches('/');
            areas
                .iter()
                .zip(&read)
                .filter(|(_, links)| links.iter().any(|l| l.touches(p)))
                .map(|(a, _)| a.key.as_str())
                .collect()
        })
        .collect();
    in_order(areas, &found)
}

/// The areas found for each path, deeper ones first, then the parents of them all.
fn in_order(areas: &[Area], found: &[Vec<&str>]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    // Deeper areas have more ancestors.
    let depth = |a: &Area| {
        let mut d = 0;
        let mut cur = a.parent.clone();
        while let Some(k) = cur {
            d += 1;
            cur = areas.iter().find(|x| x.key == k).and_then(|x| x.parent.clone());
            if d > areas.len() {
                break;
            }
        }
        d
    };
    for keys in found {
        let mut of: Vec<&Area> = areas.iter().filter(|a| keys.contains(&a.key.as_str())).collect();
        of.sort_by_key(|a| std::cmp::Reverse(depth(a)));
        for a in of {
            if !out.contains(&a.key) {
                out.push(a.key.clone());
            }
        }
    }
    let mut i = 0;
    while i < out.len() {
        if let Some(parent) = areas.iter().find(|a| a.key == out[i]).and_then(|a| a.parent.clone())
            && !out.contains(&parent)
        {
            out.push(parent);
        }
        i += 1;
    }
    out
}

/// The text of one piece as rendered.
pub fn render_piece(p: &Piece) -> String {
    match p.reason {
        Reason::Spec => p.text.clone(),
        _ => {
            let at = match &p.heading {
                Some(h) => format!("{}#{} {} ({h})", p.key, p.n, p.title),
                None => format!("{}#{} {}", p.key, p.n, p.title),
            };
            format!("{at}: {}", p.text)
        }
    }
}

/// The most tokens of a conflict's reason in a notice.
const REASON_TOKENS: usize = 40;
const CONFLICTS_HEADING: &str = "## Open conflicts";

/// A reason on one line, cut to [`REASON_TOKENS`].
fn short_reason(reason: &str) -> String {
    let line = reason.split_whitespace().collect::<Vec<_>>().join(" ");
    // A token is seldom longer than a word: a long reason is not counted whole.
    let chars: Vec<char> = line.chars().take(REASON_TOKENS * 20).collect();
    let whole = chars.len() == line.chars().count();
    if whole && count(&line) <= REASON_TOKENS {
        return line;
    }
    let cut = |n: usize| {
        let s: String = chars[..n].iter().collect();
        let end = if s.contains(' ') {
            s.rfind(' ').unwrap_or(s.len())
        } else {
            s.len()
        };
        format!("{}…", &s[..end])
    };
    let (mut low, mut high) = (0, chars.len());
    while low < high {
        let mid = (low + high).div_ceil(2);
        if count(&cut(mid)) <= REASON_TOKENS {
            low = mid;
        } else {
            high = mid - 1;
        }
    }
    cut(low)
}

fn notice(c: Conflict) -> ConflictNotice {
    let sides = c.sides.map(|s| s.key);
    let mut n = ConflictNotice {
        id: c.id,
        read: sides.clone().map(|k| format!("lb show {k}")),
        sides,
        reason: short_reason(&c.reason),
        tokens: 0,
    };
    n.tokens = count(&render_notice(&n)) + 1;
    n
}

/// The text of one conflict notice as rendered.
pub fn render_notice(n: &ConflictNotice) -> String {
    format!(
        "- {} contradicts {}: {} (read `{}`, `{}`)",
        n.sides[0], n.sides[1], n.reason, n.read[0], n.read[1]
    )
}

fn heading_of(reason: Reason, key: &str, title: &str) -> String {
    match reason {
        Reason::Spec => format!("## {key} · {title}"),
        Reason::Decision => "## Decisions".into(),
        Reason::Found => "## Found".into(),
        Reason::Conflict => "## Other sides of conflicts".into(),
    }
}

impl Context {
    /// The text an agent reads.
    pub fn render(&self) -> String {
        let mut s = format!("# Memory · areas {}\n", self.areas_line());
        if !self.conflicts.is_empty() {
            s.push_str(&format!("\n{CONFLICTS_HEADING}\n"));
            for n in &self.conflicts {
                s.push_str(&render_notice(n));
                s.push('\n');
            }
        }
        let mut last: Option<String> = None;
        for p in &self.pieces {
            let h = heading_of(p.reason, &p.key, &p.title);
            if last.as_ref() != Some(&h) {
                s.push('\n');
                s.push_str(&h);
                s.push('\n');
                last = Some(h);
            }
            s.push_str(&render_piece(p));
            s.push('\n');
        }
        if !self.left_out.is_empty() {
            s.push_str(&format!("\nDid not fit: {}\n", self.left_out.join(" ")));
        }
        s
    }

    fn areas_line(&self) -> String {
        if self.areas.is_empty() {
            "—".into()
        } else {
            self.areas.join(", ")
        }
    }
}

struct Filler {
    budget: usize,
    used: usize,
    /// The part of `used` that conflict notices take.
    noticed: usize,
    /// The open conflicts of every record that may be offered, by key.
    open: BTreeMap<String, Vec<ConflictNotice>>,
    conflicts: Vec<ConflictNotice>,
    pieces: Vec<Piece>,
    left_out: Vec<String>,
    seen: BTreeSet<(String, usize)>,
    last_heading: Option<String>,
}

impl Filler {
    /// Adds a piece when it fits together with the notices of its record's open conflicts
    /// that are not there yet. Its cost counts a new section heading. `cap` limits the
    /// pieces without their notices, the budget limits everything.
    fn offer(&mut self, mut p: Piece, cap: usize) -> bool {
        if !self.seen.insert((p.key.clone(), p.n)) {
            return true;
        }
        let h = heading_of(p.reason, &p.key, &p.title);
        let head_cost = if self.last_heading.as_ref() == Some(&h) {
            0
        } else {
            count(&h) + 2
        };
        p.tokens = count(&render_piece(&p)) + 1;
        let cost = p.tokens + head_cost;
        let mut notices: Vec<ConflictNotice> = self.open.get(&p.key).cloned().unwrap_or_default();
        notices.retain(|n| !self.conflicts.iter().any(|c| c.id == n.id));
        let mut warn: usize = notices.iter().map(|n| n.tokens).sum();
        if self.conflicts.is_empty() && !notices.is_empty() {
            warn += count(CONFLICTS_HEADING) + 2;
        }
        if self.used + cost + warn > self.budget || self.used - self.noticed + cost > cap {
            self.left_out.push(format!("{}#{}", p.key, p.n));
            return false;
        }
        self.used += cost + warn;
        self.noticed += warn;
        self.conflicts.extend(notices);
        self.last_heading = Some(h);
        self.pieces.push(p);
        true
    }
}

fn piece(reason: Reason, r: &Record, c: &Chunk) -> Piece {
    Piece {
        reason,
        key: r.key.clone(),
        n: c.n,
        title: r.title.clone(),
        heading: c.heading.clone(),
        text: c.text.clone(),
        tokens: c.tokens,
    }
}

impl Store {
    /// The notices of this store's open conflicts by the key of each side; `name` is the
    /// prefix of an included memory.
    fn open_notices(&self, name: Option<&str>, by_key: &mut BTreeMap<String, Vec<ConflictNotice>>) -> Result<()> {
        for c in self.conflicts(false)? {
            let n = notice(match name {
                Some(name) => c.prefixed(name),
                None => c,
            });
            for key in &n.sides {
                by_key.entry(key.clone()).or_default().push(n.clone());
            }
        }
        Ok(())
    }

    /// The context for an ask.
    pub fn context(&self, ask: &Ask) -> Result<Context> {
        self.context_with(ask, &[])
    }

    /// The context with the memories of other repositories included read only (decision
    /// 27): their chunks found for the query compete with this memory's, keyed `name:KEY`.
    pub fn context_with(&self, ask: &Ask, others: &[(&str, &Store)]) -> Result<Context> {
        self.context_in(ask, others, None)
    }

    /// The context for files of a checkout: links to files that commits renamed count where
    /// the files are now. Without one only what refs and area paths say counts.
    pub fn context_in(&self, ask: &Ask, others: &[(&str, &Store)], co: Option<&Checkout>) -> Result<Context> {
        let budget = if ask.budget == 0 { 1500 } else { ask.budget };
        let max_decisions = if ask.decisions == 0 { 5 } else { ask.decisions };
        let all_areas = self.areas()?;
        let mut areas = ask.areas.clone();
        for a in &areas {
            if !all_areas.iter().any(|x| &x.key == a) {
                return Err(Error::NotFound(a.clone()));
            }
        }
        if let Some(co) = co.filter(|_| !ask.paths.is_empty()) {
            self.refresh_links(co)?;
        }
        let mut owners: Vec<Vec<String>> = Vec::new();
        for p in &ask.paths {
            owners.push(self.owners_of(co, p)?);
        }
        let found: Vec<Vec<&str>> = owners
            .iter()
            .map(|l| l.iter().filter_map(|o| o.strip_prefix("area:")).collect())
            .collect();
        for a in in_order(&all_areas, &found) {
            if !areas.contains(&a) {
                areas.push(a);
            }
        }
        // The decisions whose own refs lead to the paths, path by path, the newest first.
        let mut chosen: Vec<Record> = Vec::new();
        for l in &owners {
            let mut of: Vec<Record> = Vec::new();
            for key in l.iter().filter(|o| !o.starts_with("area:")) {
                let r = self.record(key)?;
                if r.kind == "decision" && r.state == State::Active && !chosen.iter().any(|c| c.key == r.key) {
                    of.push(r);
                }
            }
            of.sort_by(|a, b| (b.number, &b.key).cmp(&(a.number, &a.key)));
            chosen.extend(of);
        }
        if areas.is_empty() && chosen.is_empty() && ask.query.is_none() {
            return Err(Error::Rule(
                "no area matches these paths and no decision links to them: give --area or --query (lb area lists the areas)".into(),
            ));
        }
        let header = format!(
            "# Memory · areas {}\n",
            if areas.is_empty() {
                "—".into()
            } else {
                areas.join(", ")
            }
        );
        let mut open = BTreeMap::new();
        self.open_notices(None, &mut open)?;
        if ask.query.is_some() {
            for (name, s) in others {
                s.open_notices(Some(name), &mut open)?;
            }
        }
        let mut f = Filler {
            budget,
            noticed: 0,
            open,
            conflicts: Vec::new(),
            used: count(&header) + 2,
            pieces: Vec::new(),
            left_out: Vec::new(),
            seen: BTreeSet::new(),
            last_heading: None,
        };
        let active = |r: &Record| r.state == State::Active;

        // 1. The specs of the areas, in order, up to 60% of the budget.
        let spec_cap = budget * 6 / 10;
        for a in &areas {
            let Some(spec) = self
                .records(&Filter {
                    kind: Some("spec".into()),
                    area: Some(a.clone()),
                    all: false,
                })?
                .into_iter()
                .next()
            else {
                continue;
            };
            let mut full = false;
            for c in self.chunks(&spec.key)? {
                if full {
                    f.left_out.push(format!("{}#{}", spec.key, c.n));
                } else if !f.offer(piece(Reason::Spec, &spec, &c), spec_cap) {
                    full = true;
                }
            }
        }

        // 2. The closest decisions: those whose refs name the paths, those found for the
        //    query, then the newest of the areas. Their short parts.
        if let Some(q) = &ask.query {
            let hits = self.search(&Query {
                text: q.clone(),
                kind: Some("decision".into()),
                areas: areas.clone(),
                limit: max_decisions,
                per_record: 1,
                ..Query::default()
            })?;
            for h in hits {
                if !chosen.iter().any(|c| c.key == h.key) {
                    chosen.push(self.record(&h.key)?);
                }
            }
        }
        for key in self.newest_decisions(&areas, max_decisions + chosen.len())? {
            if !chosen.iter().any(|c| c.key == key) {
                chosen.push(self.record(&key)?);
            }
        }
        for r in chosen.iter().filter(|r| active(r)).take(max_decisions) {
            if let Some(c) = self.chunks(&r.key)?.into_iter().next() {
                f.offer(piece(Reason::Decision, r, &c), budget);
            }
        }

        // 3. Chunks found for the query, of any kind, while the budget lasts.
        if let Some(q) = &ask.query {
            let q = Query {
                text: q.clone(),
                limit: 12,
                ..Query::default()
            };
            let mut stores: Vec<(Option<&str>, &Store)> = vec![(None, self)];
            stores.extend(others.iter().map(|(n, s)| (Some(*n), *s)));
            for (name, h) in crate::search::search_many(&stores, &q)? {
                let store = stores.iter().find(|(n, _)| *n == name).map(|(_, s)| *s).unwrap_or(self);
                let bare = name.map_or(h.key.as_str(), |n| &h.key[n.len() + 1..]);
                let mut r = store.record(bare)?;
                r.key = h.key.clone();
                let c = Chunk {
                    n: h.n,
                    kind: h.chunk,
                    heading: h.heading.clone(),
                    text: h.text.clone(),
                    tokens: h.tokens,
                };
                f.offer(piece(Reason::Found, &r, &c), budget);
            }
        }

        // Spec pieces first, then decisions, then found ones: render groups them.
        f.pieces.sort_by_key(|p| match p.reason {
            Reason::Spec => 0,
            Reason::Decision => 1,
            Reason::Found => 2,
            Reason::Conflict => 3,
        });
        let mut ctx = Context {
            areas,
            conflicts: f.conflicts,
            pieces: f.pieces,
            budget,
            tokens: 0,
            left_out: f.left_out,
        };
        // To fit, the list of what did not fit is halved, then dropped, then the last pieces go.
        // Every turn shortens something, so the loop ends.
        let left = std::mem::take(&mut ctx.left_out);
        let mut keep = left.len();
        let mut note = true;
        loop {
            ctx.left_out = if note { left[..keep].to_vec() } else { Vec::new() };
            if note && keep < left.len() {
                ctx.left_out.push(format!("+{} more", left.len() - keep));
            }
            if count(&ctx.render()) <= budget {
                break;
            }
            if note && keep > 0 {
                keep /= 2;
            } else if note {
                note = false;
            } else if ctx.pieces.pop().is_none() {
                break;
            } else {
                // A notice goes with the last piece of the record it is about.
                let pieces = &ctx.pieces;
                ctx.conflicts
                    .retain(|n| pieces.iter().any(|p| n.sides.contains(&p.key)));
            }
        }

        // 4. The short parts of the other sides, while they fit: nothing above gives way.
        let selected: BTreeSet<String> = ctx.pieces.iter().map(|p| p.key.clone()).collect();
        for n in ctx.conflicts.clone() {
            for (key, other) in [(&n.sides[1], &n.sides[0]), (&n.sides[0], &n.sides[1])] {
                if !selected.contains(other) || ctx.pieces.iter().any(|p| &p.key == key && p.n == 1) {
                    continue;
                }
                let (store, bare) = key
                    .split_once(':')
                    .and_then(|(name, bare)| Some((others.iter().find(|(n, _)| *n == name)?.1, bare)))
                    .unwrap_or((self, key.as_str()));
                let Some(c) = store.chunks(bare)?.into_iter().next() else {
                    continue;
                };
                let mut r = store.record(bare)?;
                r.key = key.clone();
                let mut p = piece(Reason::Conflict, &r, &c);
                p.tokens = count(&render_piece(&p)) + 1;
                ctx.pieces.push(p);
                if count(&ctx.render()) > budget {
                    ctx.pieces.pop();
                }
            }
        }
        ctx.tokens = count(&ctx.render());
        Ok(ctx)
    }

    /// The keys of the newest active decisions of some areas.
    fn newest_decisions(&self, areas: &[String], limit: usize) -> Result<Vec<String>> {
        let mut st = self.conn.prepare_cached(
            "SELECT key FROM records r WHERE area IN (SELECT value FROM json_each(?1)) AND kind = 'decision' \
             AND state = 'active' AND EXISTS (SELECT 1 FROM versions WHERE record_id = r.id AND carrier IS NULL) \
             ORDER BY number DESC, key DESC LIMIT ?2",
        )?;
        let areas = serde_json::to_string(areas).unwrap_or_default();
        let rows = st.query_map(params![areas, limit as i64], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(key: &str, parent: Option<&str>, paths: &[&str]) -> Area {
        Area {
            key: key.into(),
            title: key.into(),
            position: 0,
            parent: parent.map(Into::into),
            paths: paths.iter().map(|p| p.to_string()).collect(),
            about: String::new(),
        }
    }

    #[test]
    fn paths_find_their_areas_and_parents() {
        let areas = vec![
            area("core", None, &["crates/core/**"]),
            area("store", Some("core"), &["crates/core/src/store.rs"]),
            area("cli", None, &["crates/cli/**"]),
        ];
        assert_eq!(
            areas_of(&areas, &["crates/core/src/store.rs".into()]),
            vec!["store", "core"]
        );
        assert_eq!(areas_of(&areas, &["crates/cli".into()]), vec!["cli"]);
        assert_eq!(areas_of(&areas, &["README.md".into()]), Vec::<String>::new());
    }

    #[test]
    fn a_long_reason_is_cut_to_a_line() {
        assert_eq!(short_reason("One\n  line."), "One line.");
        for long in ["many words here ".repeat(200), "x9".repeat(5000), "дом".repeat(400)] {
            let s = short_reason(&long);
            assert!(s.ends_with('…') && s.chars().count() > 5, "{s}");
            assert!(count(&s) <= REASON_TOKENS, "{s}");
        }
    }
}
