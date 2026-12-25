//! Links between memory and code. A record's refs and an area's paths are the only place a
//! link is written; everything here is made from them and from git, and can be made again.
//!
//! - The index: one row per ref and area path, kept in the same transaction as the record
//!   or area; the files of the checkout and where linked files went, read again when the
//!   checkout moved ([`Store::refresh_links`]). Reading never changes a ref or a path.
//! - Two questions with one answer: what is linked to a path ([`Store::refs_for`]) and what
//!   files a record or an area has ([`Store::refs_files`]).
//! - Suggestions for records without links ([`Store::suggest_refs`]) and their application
//!   as a chosen list ([`Store::apply_refs`]).

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::document_import::area_text;
use crate::git::{Changes, Checkout, Commit};
use crate::history::{Kept, LinkState, Member, NOTHING, Origin, RenameStep, Stale, World, short, stale_in, within};
use crate::model::{Area, LinkExpr, Record, State, holds};
use crate::store::{Filter, Store};
use crate::{Error, Result};

/// The version of the link rows and of what is kept about the checkout; another one is
/// made again.
const VERSION: &str = "2";
const AREA: &str = "area:";

// ---- the index of what is written ----

/// Writes the link rows of one owner (a record key or `area:KEY`), unresolved.
pub(crate) fn index_links(tx: &Connection, owner: &str, links: &[String]) -> Result<()> {
    tx.prepare_cached("DELETE FROM ref_links WHERE owner = ?1")?
        .execute([owner])?;
    for (pos, source) in links.iter().enumerate() {
        let (mask, folder) = match LinkExpr::parse(source) {
            Ok(e) => (i64::from(e.is_mask), e.folder().to_string()),
            Err(_) => (2, source.clone()),
        };
        tx.prepare_cached("INSERT INTO ref_links (owner, pos, expr, mask, folder) VALUES (?1, ?2, ?3, ?4, ?5)")?
            .execute(params![owner, pos as i64, source, mask, folder])?;
    }
    Ok(())
}

fn meta(conn: &Connection, key: &str) -> Result<Option<String>> {
    Ok(conn
        .prepare_cached("SELECT value FROM meta WHERE key = ?1")?
        .query_row([key], |r| r.get(0))
        .optional()?)
}

fn set_meta(conn: &Connection, key: &str, value: &str) -> Result<()> {
    conn.execute(
        "INSERT OR REPLACE INTO meta (key, value) VALUES (?1, ?2)",
        params![key, value],
    )?;
    Ok(())
}

fn digest(parts: &[&str]) -> String {
    let mut h = Sha256::new();
    for p in parts {
        h.update(p.as_bytes());
        h.update([0]);
    }
    hex::encode(&h.finalize()[..6])
}

// ---- answers ----

/// Whether a link is written on the target itself or on its area.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Via {
    Direct,
    Inherited,
}

/// One target linked to one path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Link {
    /// A record key, or `area:KEY`.
    pub target: String,
    /// The kind of the record, or `area`.
    pub kind: String,
    pub title: String,
    /// The state of the record; `active` for an area.
    pub target_state: State,
    pub via: Via,
    /// The area an inherited link comes from, as `area:KEY`.
    pub from: Option<String>,
    /// The ref or area path as written.
    pub expression: String,
    /// The path now; `None` when there is none.
    pub path: Option<String>,
    /// The name the file had when the expression matched it.
    pub was: Option<String>,
    pub state: LinkState,
    /// The renames that lead from `was` to `path`.
    pub evidence: Vec<RenameStep>,
    /// The commit that removed the file or made it unclear.
    pub commit: Option<Commit>,
    /// The files it could be, when it is unclear.
    pub candidates: Vec<String>,
    pub reason: Option<String>,
}

/// An answer about links.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Links {
    /// The path or the target that was asked about.
    pub of: String,
    pub links: Vec<Link>,
    /// What git could not tell.
    pub limitations: Vec<String>,
}

/// A row of `ref_links`.
#[derive(Debug, Clone)]
struct Row {
    id: i64,
    owner: String,
    pos: i64,
    expr: String,
    mask: i64,
    folder: String,
    state: Option<LinkState>,
    moved: bool,
    reason: Option<String>,
}

/// A row with one thing it leads to.
#[derive(Debug, Clone)]
struct Found {
    row: Row,
    path: Option<String>,
    state: LinkState,
    member: Option<Member>,
}

/// A record or area as an answer names it.
#[derive(Debug, Clone)]
struct Target {
    key: String,
    kind: String,
    title: String,
    state: State,
}

/// The conditions of the questions to the index; each is served by an index of its own
/// ([`Store::link_plans`] shows it).
const OWNED: &str = "owner = ?1";
const NAMED: &str = "mask IN (0, 1) AND folder = ?1";
const INSIDE: &str = "mask IN (0, 1) AND folder > ?1 AND folder < ?2";
const UNREAD: &str = "mask = 2 AND folder = ?1";
const OF_LINK: &str = "m.link = ?1";
const NOW_AT: &str = "m.path = ?1";
const NOW_IN: &str = "m.path >= ?1 AND m.path < ?2";
const ONCE_AT: &str = "m.was = ?1";
const ONCE_IN: &str = "m.was >= ?1 AND m.was < ?2";
const FILES: &str = "SELECT path FROM ref_paths WHERE path >= ?1 AND path < ?2 ORDER BY path";
const MEMBER: &str = "SELECT l.id, l.owner, l.pos, l.expr, l.mask, l.folder, l.state, l.moved, l.reason, m.detail \
    FROM ref_members m JOIN ref_links l ON l.id = m.link";
const ROW: &str = "SELECT id, owner, pos, expr, mask, folder, state, moved, reason FROM ref_links";
const TARGET: &str = "SELECT r.key, r.kind, r.state, v.title FROM records r JOIN versions v ON v.record_id = r.id \
    AND v.seq = (SELECT MAX(seq) FROM versions WHERE record_id = r.id AND carrier IS NULL)";

fn state_text(s: LinkState) -> String {
    serde_json::to_string(&s).unwrap_or_default().trim_matches('"').into()
}

fn state_of(s: &str) -> Option<LinkState> {
    serde_json::from_value(serde_json::Value::String(s.into())).ok()
}

fn read_row(r: &rusqlite::Row) -> rusqlite::Result<Row> {
    let state: Option<String> = r.get(6)?;
    Ok(Row {
        id: r.get(0)?,
        owner: r.get(1)?,
        pos: r.get(2)?,
        expr: r.get(3)?,
        mask: r.get(4)?,
        folder: r.get(5)?,
        state: state.as_deref().and_then(state_of),
        moved: r.get(7)?,
        reason: r.get(8)?,
    })
}

fn read_target(r: &rusqlite::Row) -> rusqlite::Result<Target> {
    let state: String = r.get(2)?;
    Ok(Target {
        key: r.get(0)?,
        kind: r.get(1)?,
        state: State::parse(&state).unwrap_or(State::Active),
        title: r.get(3)?,
    })
}

/// A path and every folder around it, the project (empty) last.
fn around(path: &str) -> impl Iterator<Item = &str> {
    let mut next = Some(path);
    std::iter::from_fn(move || {
        let p = next?;
        next = match p.rsplit_once('/') {
            Some((up, _)) => Some(up),
            None if p.is_empty() => None,
            None => Some(""),
        };
        Some(p)
    })
}

/// How a link stands at this moment. Git does not list an ignored file or an empty folder, so
/// one that came or went does not make the index old: a name is looked up on the disk.
fn stands(co: &Checkout, row: &Row, e: &LinkExpr) -> LinkState {
    let state = row.state.unwrap_or(LinkState::Linked);
    if row.moved || !matches!(state, LinkState::Linked | LinkState::Unmatched) {
        return state;
    }
    if on_disk(co, e).is_some() {
        LinkState::Linked
    } else if e.is_mask || e.path.is_empty() {
        state
    } else {
        LinkState::Unmatched
    }
}

/// The name of an expression that is on the disk.
fn on_disk<'a>(co: &Checkout, e: &'a LinkExpr) -> Option<&'a str> {
    e.as_names().filter(|n| !n.is_empty() && co.exists(n)).last()
}

/// The first text after everything under a folder ('0' follows '/').
fn under(folder: &str) -> (String, String) {
    if folder.is_empty() {
        (String::new(), "\u{10ffff}".into())
    } else {
        (format!("{folder}/"), format!("{folder}0"))
    }
}

/// Parsed expressions of one answer: many records share one.
#[derive(Default)]
struct Parsed(HashMap<String, Option<LinkExpr>>);

impl Parsed {
    fn get(&mut self, source: &str) -> Option<&LinkExpr> {
        if !self.0.contains_key(source) {
            self.0.insert(source.into(), LinkExpr::parse(source).ok());
        }
        self.0[source].as_ref()
    }
}

/// A path as an answer names it: relative, with no `./`, doubled or closing slash.
fn plain(path: &str) -> Result<String> {
    if path.starts_with('/') || path.split('/').any(|p| p == "..") {
        return Err(Error::Rule(format!(
            "«{path}» is not inside the folder of lorebook.toml"
        )));
    }
    let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty() && *p != ".").collect();
    Ok(parts.join("/"))
}

impl Store {
    /// Makes the link rows again from the records and areas when this version did not make
    /// them (a store of an older lorebook).
    pub(crate) fn index_all_links(&mut self) -> Result<()> {
        if meta(&self.conn, "refs")?.as_deref() == Some(VERSION) {
            return Ok(());
        }
        self.forget_links()
    }

    /// Drops everything made for links, what git said included, and makes the rows of refs
    /// and area paths again. The next question reads the checkout again.
    pub fn forget_links(&mut self) -> Result<()> {
        let tx = self.write()?;
        tx.execute_batch(
            "DELETE FROM ref_members; DELETE FROM ref_links; DELETE FROM ref_paths; DELETE FROM ref_commits; \
             DELETE FROM ref_blobs; DELETE FROM meta WHERE key IN ('refs_at', 'refs_gap', 'refs_export');",
        )?;
        let mut owners: BTreeMap<String, Vec<String>> = BTreeMap::new();
        {
            let mut st = tx.prepare("SELECT from_key, to_key FROM links WHERE kind = 'refs' ORDER BY from_key, pos")?;
            let mut rows = st.query([])?;
            while let Some(r) = rows.next()? {
                owners.entry(r.get(0)?).or_default().push(r.get(1)?);
            }
        }
        for a in self.areas()? {
            owners.insert(format!("{AREA}{}", a.key), a.paths);
        }
        for (owner, links) in &owners {
            index_links(&tx, owner, links)?;
        }
        set_meta(&tx, "refs", VERSION)?;
        tx.commit()?;
        Ok(())
    }

    // ---- the checkout ----

    /// Brings the links up to the checkout: nothing when neither it nor a link changed (one
    /// git call), else a fixed number of git calls, however many records there are. Refs,
    /// paths and the export stay as they are.
    pub fn refresh_links(&self, co: &Checkout) -> Result<()> {
        if co.as_seen {
            return Ok(());
        }
        self.refresh_links_from(co, &co.changes()?)
    }

    /// [`Store::refresh_links`] for somebody who has the changes of the checkout already.
    pub fn refresh_links_from(&self, co: &Checkout, changes: &Changes) -> Result<()> {
        if self.fresh(changes)? {
            return Ok(());
        }
        // Git is read before the write lock is taken: the first time can be long.
        let world = World::read(co, changes, &self.kept(co)?)?;
        let tx = self.write()?;
        Self::settle(&tx, &world, changes)?;
        tx.commit()?;
        Ok(())
    }

    fn fresh(&self, changes: &Changes) -> Result<bool> {
        if meta(&self.conn, "refs_at")?.as_deref() != Some(digest(&[&changes.mark]).as_str()) {
            return Ok(false);
        }
        let new: bool =
            self.conn
                .query_row("SELECT EXISTS (SELECT 1 FROM ref_links WHERE state IS NULL)", [], |r| {
                    r.get(0)
                })?;
        Ok(!new)
    }

    /// What an earlier look at git said; nothing when the export was elsewhere then.
    pub(crate) fn kept(&self, co: &Checkout) -> Result<Kept> {
        let mut kept = Kept::default();
        if meta(&self.conn, "refs_export")?.as_deref() != Some(co.export.as_deref().unwrap_or("")) {
            return Ok(kept);
        }
        for (sql, map) in [
            ("SELECT id, events FROM ref_commits", &mut kept.commits),
            ("SELECT id, links FROM ref_blobs", &mut kept.blobs),
        ] {
            let mut st = self.conn.prepare(sql)?;
            let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
            *map = rows.collect::<rusqlite::Result<_>>()?;
        }
        Ok(kept)
    }

    /// Writes how every link stands in a checkout.
    fn settle(tx: &Transaction, w: &World, changes: &Changes) -> Result<()> {
        let export = w.co.export.as_deref().unwrap_or("");
        let mark = digest(&[&changes.mark]);
        let same = meta(tx, "refs_at")?.as_deref() == Some(mark.as_str());
        if meta(tx, "refs_export")?.as_deref() != Some(export) {
            tx.execute_batch("DELETE FROM ref_commits; DELETE FROM ref_blobs;")?;
        }
        for (sql, new) in [
            (
                "INSERT OR REPLACE INTO ref_commits (id, events) VALUES (?1, ?2)",
                &w.history.new_commits,
            ),
            (
                "INSERT OR REPLACE INTO ref_blobs (id, links) VALUES (?1, ?2)",
                &w.history.new_blobs,
            ),
        ] {
            let mut st = tx.prepare(sql)?;
            for (id, text) in new {
                st.execute(params![id, text])?;
            }
        }
        if !same {
            tx.execute_batch("DELETE FROM ref_paths; UPDATE ref_links SET state = NULL;")?;
            let mut st = tx.prepare("INSERT INTO ref_paths (path) VALUES (?1)")?;
            for p in &w.files.present {
                st.execute([p])?;
            }
        }
        let rows: Vec<(i64, String, Option<String>, String)> = {
            let mut st = tx.prepare(
                "SELECT l.id, l.owner, r.kind, l.expr FROM ref_links l LEFT JOIN records r ON r.key = l.owner \
                 WHERE l.state IS NULL",
            )?;
            st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
                .collect::<rusqlite::Result<_>>()?
        };
        let mut known: HashMap<(String, Origin), crate::history::Resolved> = HashMap::new();
        let mut clear = tx.prepare("DELETE FROM ref_members WHERE link = ?1")?;
        let mut update = tx.prepare("UPDATE ref_links SET state = ?2, moved = ?3, reason = ?4 WHERE id = ?1")?;
        let mut insert = tx.prepare("INSERT INTO ref_members (link, path, was, detail) VALUES (?1, ?2, ?3, ?4)")?;
        for (id, owner, kind, source) in rows {
            clear.execute([id])?;
            let e = match LinkExpr::parse(&source) {
                Ok(e) => e,
                Err(e) => {
                    update.execute(params![id, state_text(LinkState::Invalid), false, e.to_string()])?;
                    continue;
                }
            };
            let file = match owner.strip_prefix(AREA) {
                Some(a) if kind.is_none() => w.co.file_of_area(a),
                _ => kind.and_then(|k| w.co.file_of(&k, &owner)),
            };
            let origin = file.map_or(Origin::Uncommitted, |f| w.history.origin(&f, &source));
            let r = known
                .entry((source, origin))
                .or_insert_with(|| w.resolve_from(&e, origin));
            update.execute(params![id, state_text(r.state), r.moved, r.reason])?;
            for m in &r.members {
                let detail = serde_json::to_string(m).unwrap_or_default();
                insert.execute(params![id, m.path, m.was, detail])?;
            }
        }
        set_meta(tx, "refs_at", &mark)?;
        set_meta(tx, "refs_export", export)?;
        set_meta(tx, "refs_gap", w.history.gap.as_deref().unwrap_or(""))
    }

    fn limitations(&self, co: &Checkout) -> Result<Vec<String>> {
        let mut out: Vec<String> = Vec::new();
        out.extend(meta(&self.conn, "refs_gap")?.filter(|g| !g.is_empty()));
        if !co.in_git() {
            out.push("not in a git checkout: renames are not followed".into());
        } else if co.export.is_none() {
            out.push("the export is outside this checkout: renames are not followed".into());
        } else if !co.shallow.is_empty() {
            out.push("this clone is shallow: renames before its first commit are not known".into());
        }
        Ok(out)
    }

    // ---- reading the index ----

    fn link_rows(&self, filter: &str, args: impl rusqlite::Params) -> Result<Vec<Row>> {
        let mut st = self.conn.prepare_cached(&format!("{ROW} WHERE {filter}"))?;
        let rows = st.query_map(args, read_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    fn link_members(&self, filter: &str, args: impl rusqlite::Params) -> Result<Vec<Found>> {
        let mut st = self.conn.prepare_cached(&format!("{MEMBER} WHERE {filter}"))?;
        let rows = st.query_map(args, |r| Ok((read_row(r)?, r.get::<_, String>(9)?)))?;
        let mut out = Vec::new();
        for row in rows {
            let (row, detail) = row?;
            if let Ok(m) = serde_json::from_str::<Member>(&detail) {
                out.push(Found {
                    row,
                    path: m.path.clone(),
                    state: m.state,
                    member: Some(m),
                });
            }
        }
        Ok(out)
    }

    fn paths_under(&self, folder: &str) -> Result<Vec<String>> {
        let (from, to) = under(folder);
        let mut st = self.conn.prepare_cached(FILES)?;
        let rows = st.query_map([from, to], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    fn is_file_now(&self, path: &str) -> Result<bool> {
        Ok(self
            .conn
            .prepare_cached("SELECT 1 FROM ref_paths WHERE path = ?1")?
            .exists([path])?)
    }

    /// The links that match a path by what is written, with no look at the checkout. `above`:
    /// also every mask that starts in a folder around it, which may match files inside it.
    fn written_for(&self, path: &str, above: bool, parsed: &mut Parsed) -> Result<Vec<Row>> {
        let mut out = Vec::new();
        for folder in around(path) {
            out.extend(self.link_rows(NAMED, [folder])?);
        }
        let (from, to) = under(path);
        out.extend(self.link_rows(INSIDE, [&from, &to])?);
        out.retain(|r| parsed.get(&r.expr).is_some_and(|e| above || e.touches(path)));
        out.extend(self.link_rows(UNREAD, [path])?);
        Ok(out)
    }

    /// The links of a path in the checkout.
    fn found_for(&self, co: &Checkout, path: &str, parsed: &mut Parsed) -> Result<Vec<Found>> {
        let mut out = Vec::new();
        let there = co.exists(path);
        let folder = there && co.dir.join(path).is_dir() && !self.is_file_now(path)?;
        let listed = !there || folder || self.is_file_now(path)?;
        let files = if folder { self.paths_under(path)? } else { Vec::new() };
        // Many links share a mask, and a folder can have many files.
        let mut in_folder: HashMap<(String, bool), bool> = HashMap::new();
        for row in self.written_for(path, folder, parsed)? {
            let Some(e) = parsed.get(&row.expr) else {
                out.push(Found {
                    path: there.then(|| path.to_string()),
                    state: if there { LinkState::Linked } else { LinkState::Invalid },
                    row,
                    member: None,
                });
                continue;
            };
            let named = e.names(path);
            let stands = stands(co, &row, e);
            let (path, state) = if named && (row.moved || !there) {
                // The file of this name went away; where to is in the members, when it is known.
                if there {
                    continue;
                }
                match stands {
                    LinkState::Linked => (Some(path.to_string()), LinkState::Absent),
                    _ => (None, stands),
                }
            } else if !there && !e.matches(path) {
                // A folder that is not there, and the link is to something in it.
                (None, stands)
            } else if !there || (!listed && !named) {
                (Some(path.to_string()), LinkState::Absent)
            } else if !folder || (named && !e.is_mask) {
                (Some(path.to_string()), LinkState::Linked)
            } else if holds(path, &row.folder) {
                // Everything the link can match is in the asked folder.
                match stands {
                    LinkState::Linked if row.mask == 0 => (Some(row.folder.clone()), stands),
                    LinkState::Linked => (Some(path.to_string()), stands),
                    LinkState::Unmatched | LinkState::Lost | LinkState::Unresolved => (None, stands),
                    _ => continue,
                }
            } else if *in_folder
                .entry((row.expr.clone(), row.moved))
                .or_insert_with(|| files.iter().any(|f| e.matches(f) && !(row.moved && e.names(f))))
            {
                (Some(path.to_string()), LinkState::Linked)
            } else {
                continue;
            };
            out.push(Found {
                row,
                path,
                state,
                member: None,
            });
        }
        let (from, to) = under(path);
        // What the asked name or folder had and has no more, with the reason. In a folder that
        // is still there a loss counts only when the whole link leads nowhere.
        let gone = if folder {
            out.extend(self.link_members(NOW_IN, [&from, &to])?);
            let mut gone = self.link_members(ONCE_IN, [&from, &to])?;
            let whole = |f: &Found| matches!(f.row.state, Some(LinkState::Lost | LinkState::Unresolved));
            gone.retain(|f| f.path.is_none() && whole(f));
            gone
        } else {
            out.extend(self.link_members(NOW_AT, [path])?);
            if there {
                Vec::new()
            } else {
                let mut gone = self.link_members(ONCE_AT, [path])?;
                gone.extend(self.link_members(ONCE_IN, [&from, &to])?);
                gone
            }
        };
        let ids: HashSet<i64> = gone.iter().map(|f| f.row.id).collect();
        out.retain(|f| f.member.is_some() || !ids.contains(&f.row.id));
        out.extend(gone);
        Ok(out)
    }

    /// Everything one link leads to.
    fn found_of(&self, co: &Checkout, row: &Row, parsed: &mut Parsed) -> Result<Vec<Found>> {
        let mut out = Vec::new();
        let found = |path: Option<String>, state| Found {
            row: row.clone(),
            path,
            state,
            member: None,
        };
        let mut now = row.state.unwrap_or(LinkState::Linked);
        if let Some(e) = parsed.get(&row.expr) {
            now = stands(co, row, e);
            let folder = e.folder().to_string();
            let mut files = self.paths_under(&folder)?;
            for n in e.as_names() {
                if !n.is_empty() && self.is_file_now(n)? && !files.iter().any(|f| f == n) {
                    files.push(n.to_string());
                }
            }
            files.retain(|p| e.matches(p) && !(row.moved && e.names(p)));
            if files.is_empty() && now == LinkState::Linked {
                // There, and not among the files git lists: ignored, or an empty folder.
                files.extend(on_disk(co, e).map(String::from));
            }
            out.extend(files.into_iter().map(|p| found(Some(p), LinkState::Linked)));
        }
        out.extend(self.link_members(OF_LINK, [row.id])?);
        if out.is_empty() {
            out.push(found(None, now));
        }
        Ok(out)
    }

    fn target(&self, key: &str) -> Result<Option<Target>> {
        if let Some(a) = key.strip_prefix(AREA) {
            let title: Option<String> = self
                .conn
                .prepare_cached("SELECT title FROM areas WHERE key = ?1")?
                .query_row([a], |r| r.get(0))
                .optional()?;
            return Ok(title.map(|title| Target {
                key: key.into(),
                kind: "area".into(),
                title,
                state: State::Active,
            }));
        }
        Ok(self
            .conn
            .prepare_cached(&format!("{TARGET} WHERE r.key = ?1"))?
            .query_row([key], read_target)
            .optional()?)
    }

    fn targets_in(&self, area: &str) -> Result<Vec<Target>> {
        let mut st = self
            .conn
            .prepare_cached(&format!("{TARGET} WHERE r.area = ?1 ORDER BY r.key"))?;
        let rows = st.query_map([area], read_target)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// What is linked to a path (relative to the folder of lorebook.toml): the records and
    /// areas that name it, a folder around it or a mask over it, wherever the file came
    /// from, and the records of those areas. A folder answers for what is in it. Active
    /// records; `all` adds replaced ones.
    pub fn refs_for(&self, co: &Checkout, path: &str, all: bool) -> Result<Links> {
        self.refresh_links(co)?;
        let mut path = plain(path)?;
        if !co.exists(&path)
            && let Ok(e) = LinkExpr::parse(&path)
            && !e.is_mask
        {
            path = e.path;
        }
        let mut parsed = Parsed::default();
        let mut areas: HashMap<String, Vec<Target>> = HashMap::new();
        let mut links = Vec::new();
        for f in self.found_for(co, &path, &mut parsed)? {
            let Some(t) = self.target(&f.row.owner)? else { continue };
            links.push(link(&t, Via::Direct, &f));
            if let Some(a) = f.row.owner.strip_prefix(AREA).filter(|_| t.kind == "area") {
                if !areas.contains_key(a) {
                    areas.insert(a.to_string(), self.targets_in(a)?);
                }
                links.extend(areas[a].iter().map(|t| link(t, Via::Inherited, &f)));
            }
        }
        links.retain(|(_, l)| all || l.target_state == State::Active);
        Ok(Links {
            of: path,
            links: once(links),
            limitations: self.limitations(co)?,
        })
    }

    /// The files of a record or an area (`area:KEY`): its own links and, for a record, the
    /// links of its area. Links that lead nowhere are there too, with the reason.
    pub fn refs_files(&self, co: &Checkout, target: &str) -> Result<Links> {
        self.refresh_links(co)?;
        let t = self.target(target)?.ok_or_else(|| Error::NotFound(target.into()))?;
        let mut parsed = Parsed::default();
        let mut links = Vec::new();
        for row in self.link_rows(OWNED, [target])? {
            for f in self.found_of(co, &row, &mut parsed)? {
                links.push(link(&t, Via::Direct, &f));
            }
        }
        if t.kind != "area" {
            let area: Option<String> =
                self.conn
                    .query_row("SELECT area FROM records WHERE key = ?1", [target], |r| r.get(0))?;
            if let Some(a) = area {
                for row in self.link_rows(OWNED, [format!("{AREA}{a}")])? {
                    for f in self.found_of(co, &row, &mut parsed)? {
                        links.push(link(&t, Via::Inherited, &f));
                    }
                }
            }
        }
        Ok(Links {
            of: target.into(),
            links: once(links),
            limitations: self.limitations(co)?,
        })
    }

    /// How SQLite runs each question to the link index: the query and its plan. For tests and
    /// for finding out why a question is slow.
    pub fn link_plans(&self) -> Result<Vec<(String, String)>> {
        let mut queries: Vec<String> = [OWNED, NAMED, INSIDE, UNREAD]
            .iter()
            .map(|f| format!("{ROW} WHERE {f}"))
            .collect();
        queries.extend(
            [OF_LINK, NOW_AT, NOW_IN, ONCE_AT, ONCE_IN]
                .iter()
                .map(|f| format!("{MEMBER} WHERE {f}")),
        );
        queries.push(FILES.into());
        queries.push(format!("{TARGET} WHERE r.key = ?1"));
        queries.push(format!("{TARGET} WHERE r.area = ?1"));
        let mut out = Vec::new();
        for q in queries {
            let mut st = self.conn.prepare(&format!("EXPLAIN QUERY PLAN {q}"))?;
            // A parameter left out is NULL: the plan is the same.
            let lines: Vec<String> = st.raw_query().mapped(|r| r.get(3)).collect::<rusqlite::Result<_>>()?;
            out.push((q, lines.join("; ")));
        }
        Ok(out)
    }

    /// The owners (record keys and `area:KEY`) of the links a path has. With a checkout
    /// renamed files count; without one only what is written.
    pub(crate) fn owners_of(&self, co: Option<&Checkout>, path: &str) -> Result<Vec<String>> {
        let mut parsed = Parsed::default();
        let path = path.trim_end_matches('/');
        let mut owners: Vec<String> = match co {
            Some(co) => self
                .found_for(co, path, &mut parsed)?
                .into_iter()
                .map(|f| f.row.owner)
                .collect(),
            None => self
                .written_for(path, false, &mut parsed)?
                .into_iter()
                .map(|r| r.owner)
                .collect(),
        };
        let mut seen = HashSet::new();
        owners.retain(|o| seen.insert(o.clone()));
        Ok(owners)
    }

    /// Active records whose linked files, by their own refs or their area's paths, changed,
    /// moved or went away in commits after the record's last one. Outside git nothing is.
    pub fn stale(&self, co: &Checkout) -> Result<Vec<Stale>> {
        self.refresh_links(co)?;
        let world = World::read(co, &co.changes()?, &self.kept(co)?)?;
        if let Some(gap) = &world.history.gap {
            return Err(Error::Rule(gap.clone()));
        }
        let records: Vec<(Record, String)> = self
            .records(&Filter::default())?
            .into_iter()
            .filter_map(|r| {
                let file = co.file_of(&r.kind, &r.key)?;
                Some((r, file))
            })
            .collect();
        Ok(stale_in(&world, &self.areas()?, &records))
    }
}

/// A link with its order among links of the same target and path.
fn link(t: &Target, via: Via, f: &Found) -> (i64, Link) {
    let m = f.member.as_ref();
    let l = Link {
        target: t.key.clone(),
        kind: t.kind.clone(),
        title: t.title.clone(),
        target_state: t.state,
        via,
        from: (via == Via::Inherited).then(|| f.row.owner.clone()),
        expression: f.row.expr.clone(),
        path: f.path.clone(),
        was: m.map(|m| m.was.clone()),
        state: f.state,
        evidence: m.map(|m| m.steps.clone()).unwrap_or_default(),
        commit: m.and_then(|m| m.commit.clone()),
        candidates: m.map(|m| m.candidates.clone()).unwrap_or_default(),
        reason: match (m, f.state) {
            (Some(m), _) => m.reason.clone(),
            (None, LinkState::Linked) => None,
            (None, LinkState::Absent) => {
                Some("not among the files of the checkout; the expression would match it".into())
            }
            (None, LinkState::Unmatched) => f.row.reason.clone().or_else(|| Some(NOTHING.into())),
            (None, _) => f.row.reason.clone(),
        },
    };
    (f.row.pos, l)
}

/// One link per target and path: the target's own before its area's, then as written. The
/// same choice from both sides, so both questions agree.
fn once(mut links: Vec<(i64, Link)>) -> Vec<Link> {
    links.sort_by(|(a, x), (b, y)| (x.via, &x.target, a, &x.path, &x.was).cmp(&(y.via, &y.target, b, &y.path, &y.was)));
    let mut seen = HashSet::new();
    links
        .into_iter()
        .map(|(_, l)| l)
        .filter(|l| {
            let place = match (&l.path, &l.was) {
                (Some(p), _) => (0, p.clone()),
                (None, Some(w)) => (1, w.clone()),
                (None, None) => (2, l.expression.clone()),
            };
            seen.insert((l.target.clone(), place))
        })
        .collect()
}

// ---- suggestions ----

/// How sure a suggestion is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Confidence {
    /// The text names this very path, it is there, and nothing else has the name.
    Confident,
    /// Anything less: a change in the same commit, a part of a path, a renamed file.
    Doubtful,
}

/// What a suggestion comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    /// The text of a record or an area names the path.
    Text,
    /// The commit where the target first appeared changed the path.
    History,
}

/// One reason for a suggestion.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Evidence {
    pub source: Source,
    /// Text: whose text it is (a record key or `area:KEY`), and the words there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub record: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub named: Option<String>,
    /// History: the commit, and the name the file had there when it has another one now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub was: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// A link a target could get. A saved list of these is what [`Store::apply_refs`] takes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Suggestion {
    /// The same for the same target and expression, every time.
    pub id: String,
    /// A record key, or `area:KEY`.
    pub target: String,
    pub title: String,
    /// The version of the record, or the revision of the area, it was made for.
    pub base: String,
    pub path: String,
    /// What goes into the refs or the paths.
    pub expression: String,
    pub confidence: Confidence,
    pub evidence: Vec<Evidence>,
    /// A hash of the confidence and the evidence: it changes when they do.
    pub proof: String,
    /// Chosen to be applied. Never set by lorebook.
    #[serde(default)]
    pub selected: bool,
}

/// Something that could not be looked at.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Limitation {
    /// The target it is about; `None` for all of them.
    pub target: Option<String>,
    pub reason: String,
}

/// The suggestions for some targets, confident ones first.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Suggestions {
    pub suggestions: Vec<Suggestion>,
    #[serde(default)]
    pub limitations: Vec<Limitation>,
}

/// Who applies suggestions, and when.
#[derive(Debug, Clone, Default)]
pub struct By {
    pub author: String,
    pub human: bool,
    /// YYYY-MM-DD, or a UTC time.
    pub at: String,
}

/// What an application did, or would do.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Applied {
    pub changes: Vec<AppliedTo>,
    /// The keys whose export files changed (`area:KEY` for an area); empty when every link
    /// was there already.
    pub touched: Vec<String>,
}

/// The change of one target.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AppliedTo {
    pub target: String,
    pub base: String,
    /// The new version of a record or revision of an area.
    pub version: String,
    pub added: Vec<String>,
    /// The whole list after the change.
    pub links: Vec<String>,
}

/// A commit that changed more files than this says nothing about any of them.
const MANY: usize = 50;
/// A part of a path that fits more files than this names none.
const PARTS: usize = 5;

/// The id of a suggestion.
fn suggestion_id(target: &str, expression: &str) -> String {
    format!("s-{}", digest(&[target, expression]))
}

/// A word of a text that may name a path.
struct Word<'a> {
    text: &'a str,
    quoted: bool,
}

/// The words of a text: what stands in backticks or quotes as a whole (a path may have
/// spaces), and every other word without the punctuation around it.
fn words(text: &str) -> Vec<Word<'_>> {
    let mut out = Vec::new();
    for line in text.lines() {
        for (open, close) in [('`', '`'), ('"', '"'), ('«', '»')] {
            let mut rest = line;
            while let Some((_, after)) = rest.split_once(open) {
                let Some((inside, next)) = after.split_once(close) else {
                    break;
                };
                if !inside.trim().is_empty() {
                    out.push(Word {
                        text: inside.trim(),
                        quoted: true,
                    });
                }
                rest = next;
            }
        }
        let splits = |c: char| c.is_whitespace() || "()[]<>{}\"'`«»,;|".contains(c);
        for w in line.split(splits) {
            let end = ['.', ':', '!', '?', '…'];
            let w = w.trim_end_matches(end);
            let w = w.trim_start_matches("**").trim_end_matches("**").trim_end_matches(end);
            if !w.is_empty() {
                out.push(Word { text: w, quoted: false });
            }
        }
    }
    out
}

/// The suggestions of one target while they are collected.
#[derive(Default)]
struct Draft {
    /// Expression → path, confidence, evidence.
    found: BTreeMap<String, (String, Confidence, Vec<Evidence>)>,
    notes: Vec<String>,
}

impl Draft {
    fn add(&mut self, path: &str, expression: String, c: Confidence, e: Evidence) {
        let (_, best, evidence) = self
            .found
            .entry(expression)
            .or_insert_with(|| (path.to_string(), c, Vec::new()));
        *best = c.min(*best);
        if !evidence.contains(&e) {
            evidence.push(e);
        }
    }

    fn path(&mut self, path: &str, c: Confidence, e: Evidence) {
        self.add(path, LinkExpr::exactly(path), c, e);
    }

    fn note(&mut self, n: String) {
        if !self.notes.contains(&n) {
            self.notes.push(n);
        }
    }
}

struct Suggester<'a> {
    w: &'a World<'a>,
    /// File name → the files that have it.
    names: HashMap<&'a str, Vec<&'a str>>,
}

impl<'a> Suggester<'a> {
    fn new(w: &'a World<'a>) -> Suggester<'a> {
        let mut names: HashMap<&str, Vec<&str>> = HashMap::new();
        for p in &w.files.present {
            names.entry(p.rsplit('/').next().unwrap_or(p)).or_default().push(p);
        }
        Suggester { w, names }
    }

    /// What one word names.
    fn word(&self, d: &mut Draft, word: &Word, whose: &str, origin: Origin) {
        let evidence = |note: Option<String>, was: Option<String>| Evidence {
            source: Source::Text,
            record: Some(whose.to_string()),
            named: Some(word.text.to_string()),
            commit: None,
            was,
            note,
        };
        let text = word.text;
        if text.contains("://") || text.starts_with(['/', '~', '-', '$', '@']) || text.len() < 2 {
            return;
        }
        let Ok(e) = LinkExpr::parse(text) else { return };
        let is_path = text.contains('/');
        if e.path.is_empty() || self.w.co.in_export(&e.path) {
            return;
        }
        let whole_name = self.w.files.present.contains(&e.path);
        if e.is_mask && !whole_name {
            if is_path && word.quoted && self.w.matched(&e).next().is_some() {
                let note = Some("a mask, not one path".into());
                d.add(&e.path, e.path.clone(), Confidence::Doubtful, evidence(note, None));
            }
            return;
        }
        let name = e.path.as_str();
        // `e.g.` has a dot too: only a name with an ending of a file is a name of one.
        let dotted = name
            .rsplit_once('.')
            .is_some_and(|(_, x)| !x.is_empty() && x.len() < 12 && x.chars().all(|c| c.is_ascii_alphanumeric()));
        // The file of this name then may be another one now.
        let now = match origin {
            Origin::At(o) => self.w.now(name, o, true),
            _ => None,
        };
        if let Some(m) = &now {
            let note = Some("the file that had this name moved".to_string());
            let at = m.path.iter().chain(&m.candidates);
            for p in at.filter(|p| self.w.files.present.contains(*p) && p.as_str() != name) {
                d.path(p, Confidence::Doubtful, evidence(note.clone(), Some(name.into())));
            }
        }
        if whole_name {
            let same: Vec<&str> = self.names.get(name).cloned().unwrap_or_default();
            let (c, note) = if now.is_some() {
                (Confidence::Doubtful, Some("another file has this name now".to_string()))
            } else if !is_path && same.len() > 1 {
                (
                    Confidence::Doubtful,
                    Some(format!("{} files have this name", same.len())),
                )
            } else if !is_path && !dotted && !word.quoted {
                (Confidence::Doubtful, Some("it may be a plain word".to_string()))
            } else {
                (Confidence::Confident, None)
            };
            d.path(name, c, evidence(note, None));
            return;
        }
        let inside = format!("{name}/");
        if (is_path || word.quoted) && within(&self.w.files.present, &inside).next().is_some() {
            let (c, note) = if is_path {
                (Confidence::Confident, None)
            } else {
                (Confidence::Doubtful, Some("it may be a plain word".to_string()))
            };
            d.path(name, c, evidence(note, None));
            return;
        }
        if now.is_some() || !(is_path || dotted) {
            return;
        }
        let last = name.rsplit('/').next().unwrap_or(name);
        let tail = format!("/{name}");
        let parts: Vec<&str> = self
            .names
            .get(last)
            .into_iter()
            .flatten()
            .filter(|p| p.ends_with(&tail))
            .copied()
            .collect();
        if parts.len() > PARTS {
            d.note(format!(
                "«{name}» is a part of {} paths: none is suggested",
                parts.len()
            ));
            return;
        }
        for p in parts {
            let note = Some("a part of the path".to_string());
            d.path(p, Confidence::Doubtful, evidence(note, None));
        }
    }

    /// The files the target's first commit changed, where they are now.
    fn commit(&self, d: &mut Draft, origin: Origin) {
        let Origin::At(o) = origin else {
            d.note(match (origin, &self.w.history.gap) {
                (_, Some(gap)) => gap.clone(),
                (Origin::Uncommitted, _) => "not committed yet: only its text was read".into(),
                _ => "the commit where it first appeared is not in this history: only its text was read".into(),
            });
            return;
        };
        let at = short(self.w.history.commit(o));
        if self.w.at_the_end(o) {
            d.note(format!(
                "the history of this clone starts at {at}: the commit where it first appeared is not known"
            ));
            return;
        }
        let Some(paths) = self.w.history.paths_of(o) else {
            d.note(format!("it first appeared in the merge {at}: only its text was read"));
            return;
        };
        let paths: Vec<&str> = paths.into_iter().filter(|p| !self.w.co.in_export(p)).collect();
        if paths.len() > MANY {
            d.note(format!(
                "{at}, where it first appeared, changed {} files: none is suggested for that",
                paths.len()
            ));
            return;
        }
        let evidence = |was: Option<&str>, note: Option<String>| Evidence {
            source: Source::History,
            record: None,
            named: None,
            commit: Some(self.w.history.commit(o).id.clone()),
            was: was.map(String::from),
            note,
        };
        for p in paths {
            match self.w.now(p, o, false) {
                None if self.w.files.present.contains(p) => {
                    d.path(p, Confidence::Doubtful, evidence(None, None));
                }
                None => {}
                Some(m) => {
                    let unclear = m.path.is_none().then(|| "more than one file could be it".to_string());
                    for q in m.path.iter().chain(&m.candidates) {
                        if self.w.files.present.contains(q) {
                            d.path(q, Confidence::Doubtful, evidence(Some(p), unclear.clone()));
                        }
                    }
                }
            }
        }
    }
}

/// A target with what its suggestions are made from.
struct Subject {
    key: String,
    title: String,
    base: String,
    links: Vec<String>,
    file: Option<String>,
    /// Whose text, and the text.
    texts: Vec<(String, String)>,
}

fn record_text(r: &Record) -> (String, String) {
    (r.key.clone(), format!("{}\n{}\n{}", r.title, r.short, r.body))
}

impl Store {
    fn area_subject(&self, co: &Checkout, a: Area) -> Result<Subject> {
        let key = format!("{AREA}{}", a.key);
        let mut texts = vec![(key.clone(), format!("{}\n{}", a.title, area_text(&a.about)))];
        let specs = self.records(&Filter {
            kind: Some("spec".into()),
            area: Some(a.key.clone()),
            all: false,
        })?;
        texts.extend(specs.iter().map(record_text));
        Ok(Subject {
            key,
            base: a.revision(),
            file: co.file_of_area(&a.key),
            title: a.title,
            links: a.paths,
            texts,
        })
    }

    fn record_subject(&self, co: &Checkout, r: Record) -> Subject {
        Subject {
            texts: vec![record_text(&r)],
            file: co.file_of(&r.kind, &r.key),
            key: r.key,
            title: r.title,
            base: r.version,
            links: r.refs,
        }
    }

    fn subject(&self, co: &Checkout, target: &str) -> Result<Subject> {
        match target.strip_prefix(AREA) {
            Some(a) => {
                let a = self.area(a).map_err(|_| Error::NotFound(target.into()))?;
                self.area_subject(co, a)
            }
            None => Ok(self.record_subject(co, self.record(target)?)),
        }
    }

    /// Files a target could be linked to: what its text names and what changed in the commit
    /// where it first appeared. Nothing is written. No targets: every active decision and
    /// every area. Links a target has are not suggested again.
    pub fn suggest_refs(&self, co: &Checkout, targets: &[String]) -> Result<Suggestions> {
        self.refresh_links(co)?;
        let world = World::read(co, &co.changes()?, &self.kept(co)?)?;
        let mut subjects = Vec::new();
        if targets.is_empty() {
            for a in self.areas()? {
                subjects.push(self.area_subject(co, a)?);
            }
            let decisions = self.records(&Filter {
                kind: Some("decision".into()),
                ..Filter::default()
            })?;
            subjects.extend(decisions.into_iter().map(|r| self.record_subject(co, r)));
        }
        let mut seen = BTreeSet::new();
        for t in targets.iter().filter(|t| seen.insert(t.as_str())) {
            subjects.push(self.subject(co, t)?);
        }
        Ok(suggest(&world, &subjects))
    }

    /// Adds chosen suggestions to the refs of their records and the paths of their areas, all
    /// of them or none. Under the write lock every target must still be at its `base` and
    /// every suggestion must still come out the same; a stale one refuses the whole list. A
    /// list whose links are all there already changes nothing. `dry` only says what would
    /// change. The caller writes the export files of `touched`.
    pub fn apply_refs(&mut self, co: &Checkout, chosen: &[Suggestion], by: &By, dry: bool) -> Result<Applied> {
        if chosen.is_empty() {
            return Err(Error::Rule("no suggestion is chosen".into()));
        }
        let mut ids = BTreeSet::new();
        let mut by_target: BTreeMap<&str, Vec<&Suggestion>> = BTreeMap::new();
        for s in chosen {
            let e = LinkExpr::parse(&s.expression)?;
            if s.id != suggestion_id(&s.target, &s.expression) || !(e.names(&s.path) || e.path == s.path) {
                return Err(Error::Rule(format!(
                    "{} is not a suggestion lorebook made: it was changed by hand",
                    s.id
                )));
            }
            if !ids.insert(&s.id) {
                return Err(Error::Rule(format!("{} is in the list twice", s.id)));
            }
            by_target.entry(&s.target).or_default().push(s);
        }
        // What git says is read and kept first, so the lock is short.
        self.refresh_links(co)?;
        let tx = self.write()?;
        let mut subjects = Vec::new();
        for t in by_target.keys() {
            subjects.push(self.subject(co, t)?);
        }
        let there = |s: &Subject| {
            by_target[s.key.as_str()]
                .iter()
                .all(|x| s.links.contains(&x.expression))
        };
        if subjects.iter().all(there) {
            return Ok(Applied::default());
        }
        for s in &subjects {
            if let Some(x) = by_target[s.key.as_str()].iter().find(|x| x.base != s.base) {
                return Err(Error::Stale {
                    key: s.key.clone(),
                    base: x.base.clone(),
                    current: s.base.clone(),
                });
            }
        }
        let world = World::read(co, &co.changes()?, &self.kept(co)?)?;
        let now: HashMap<String, Suggestion> = suggest(&world, &subjects)
            .suggestions
            .into_iter()
            .map(|s| (s.id.clone(), s))
            .collect();
        for s in chosen {
            let current = now.get(&s.id);
            let same =
                current.is_some_and(|n| (&n.proof, n.confidence, &n.evidence) == (&s.proof, s.confidence, &s.evidence));
            if !same {
                return Err(Error::Stale {
                    key: format!("the evidence of {} for {}", s.id, s.target),
                    base: s.proof.clone(),
                    current: current.map_or("nothing".into(), |n| n.proof.clone()),
                });
            }
        }
        let mut out = Applied::default();
        let ix = self.ix.clone();
        for s in &subjects {
            let added: Vec<String> = by_target[s.key.as_str()]
                .iter()
                .map(|x| x.expression.clone())
                .filter(|x| !s.links.contains(x))
                .collect();
            if added.is_empty() {
                continue;
            }
            let mut links = s.links.clone();
            links.extend(added.iter().cloned());
            let version = match s.key.strip_prefix(AREA) {
                Some(a) => {
                    let mut a = self.area(a)?;
                    a.paths = links.clone();
                    Store::insert_area(&tx, &a)?;
                    a.revision()
                }
                None => {
                    let mut r = self.record(&s.key)?;
                    r.refs = links.clone();
                    r.base = Some(std::mem::take(&mut r.version));
                    r.version = r.content_version();
                    r.seq += 1;
                    r.author = by.author.clone();
                    r.human = by.human;
                    r.at = by.at.clone();
                    Store::insert_version(&tx, &ix, &r, None)?;
                    r.version
                }
            };
            out.changes.push(AppliedTo {
                target: s.key.clone(),
                base: s.base.clone(),
                version,
                added,
                links,
            });
            out.touched.push(s.key.clone());
        }
        if dry {
            tx.rollback()?;
        } else {
            tx.commit()?;
        }
        Ok(out)
    }
}

fn suggest(w: &World, subjects: &[Subject]) -> Suggestions {
    let s = Suggester::new(w);
    let mut out = Suggestions::default();
    if !w.co.in_git() || w.co.export.is_none() {
        out.limitations.push(Limitation {
            target: None,
            reason: "no git history of this memory here: only texts were read".into(),
        });
    }
    for t in subjects {
        let mut d = Draft::default();
        let origin = t.file.as_deref().map_or(Origin::Uncommitted, |f| w.history.first(f));
        for (whose, text) in &t.texts {
            for word in words(text) {
                s.word(&mut d, &word, whose, origin);
            }
        }
        if w.co.in_git() && w.co.export.is_some() {
            s.commit(&mut d, origin);
        }
        let links: Vec<LinkExpr> = t.links.iter().filter_map(|l| LinkExpr::parse(l).ok()).collect();
        for (expression, (path, confidence, evidence)) in d.found {
            if t.links.contains(&expression) || links.iter().any(|l| l.matches(&path)) {
                continue;
            }
            let text = serde_json::to_string(&(confidence, &evidence)).unwrap_or_default();
            out.suggestions.push(Suggestion {
                id: suggestion_id(&t.key, &expression),
                target: t.key.clone(),
                title: t.title.clone(),
                base: t.base.clone(),
                path,
                expression,
                confidence,
                evidence,
                proof: format!("e-{}", digest(&[&text])),
                selected: false,
            });
        }
        out.limitations.extend(d.notes.into_iter().map(|reason| Limitation {
            target: Some(t.key.clone()),
            reason,
        }));
    }
    out.suggestions
        .sort_by(|a, b| (a.confidence, &a.target, &a.path).cmp(&(b.confidence, &b.target, &b.path)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_around_a_path() {
        assert_eq!(around("a/b/c").collect::<Vec<_>>(), ["a/b/c", "a/b", "a", ""]);
        assert_eq!(around("").collect::<Vec<_>>(), [""]);
    }

    #[test]
    fn words_lose_punctuation_and_quotes_keep_spaces() {
        let w = words("See src/a.rs, (docs/b.md) and `docs/my notes.md`: **src/c.rs**.");
        let has = |t: &str, q: bool| w.iter().any(|w| w.text == t && w.quoted == q);
        assert!(has("src/a.rs", false) && has("docs/b.md", false) && has("src/c.rs", false));
        assert!(has("docs/my notes.md", true));
    }
}
