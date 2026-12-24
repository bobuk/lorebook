//! Records and areas as the store keeps and the export writes them.

use globset::{Glob, GlobMatcher};
use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::{Error, Result};

/// The state of a published record (decision 4). Pending is not a state of the export:
/// a version only on a branch is pending (decision 16).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Active,
    Replaced,
    /// A draft on a carrier (plan-cm, part 2); never exported.
    Pending,
    /// A draft whose carrier closed without landing.
    Dropped,
}

impl State {
    pub fn as_str(self) -> &'static str {
        match self {
            State::Active => "active",
            State::Replaced => "replaced",
            State::Pending => "pending",
            State::Dropped => "dropped",
        }
    }

    pub fn parse(s: &str) -> Option<State> {
        match s {
            "active" => Some(State::Active),
            "replaced" => Some(State::Replaced),
            "pending" => Some(State::Pending),
            "dropped" => Some(State::Dropped),
            _ => None,
        }
    }
}

/// The current version of one record.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Record {
    pub key: String,
    pub kind: String,
    pub number: Option<i64>,
    pub area: Option<String>,
    pub state: State,
    /// The hash of the content (see [`Record::content_version`]).
    pub version: String,
    pub seq: i64,
    /// The version this one was made from.
    pub base: Option<String>,
    pub author: String,
    pub human: bool,
    pub adr: bool,
    pub title: String,
    /// The short part as written; empty when the first paragraph of the body is the short part.
    pub short: String,
    pub replaces: Vec<String>,
    pub replaced_by: Option<String>,
    pub why: Vec<String>,
    /// The code the record is about: files, folders and masks (see [`LinkExpr`]).
    pub refs: Vec<String>,
    /// YYYY-MM-DD, or a UTC time YYYY-MM-DDTHH:MM:SSZ.
    pub at: String,
    pub body: String,
    /// Head fields of the kind that lb does not know, kept as they are.
    pub extra: toml::Table,
}

impl Record {
    /// The short part: as written, else the first paragraph of the body.
    pub fn short_text(&self) -> String {
        if !self.short.is_empty() {
            return self.short.clone();
        }
        crate::chunk::lead(&self.body).1
    }

    /// The version id of the content: a hash of everything but the life-cycle fields
    /// (state, replaced_by, version, seq, base, author, human, at).
    pub fn content_version(&self) -> String {
        let mut h = Sha256::new();
        let extra = toml::to_string(&self.extra).unwrap_or_default();
        let parts: [&str; 7] = [
            &self.kind,
            &self.key,
            self.area.as_deref().unwrap_or(""),
            &self.title,
            &self.short,
            &self.body,
            &extra,
        ];
        for p in parts {
            h.update(p.as_bytes());
            h.update([0]);
        }
        h.update([u8::from(self.adr)]);
        for list in [&self.replaces, &self.why, &self.refs] {
            for item in list {
                h.update(item.as_bytes());
                h.update([1]);
            }
            h.update([0]);
        }
        format!("v-{}", &hex::encode(h.finalize())[..16])
    }
}

/// One area of the memory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Area {
    pub key: String,
    pub title: String,
    pub position: i64,
    pub parent: Option<String>,
    /// The code that belongs to the area: files, folders and masks (see [`LinkExpr`]).
    pub paths: Vec<String>,
    pub about: String,
}

impl Area {
    /// The revision of an area: a hash of everything it says. Areas have no version in the
    /// export, so a change prepared for an area names this instead.
    pub fn revision(&self) -> String {
        let mut h = Sha256::new();
        let position = self.position.to_string();
        for p in [
            self.key.as_str(),
            &self.title,
            &position,
            self.parent.as_deref().unwrap_or(""),
            &self.about,
        ] {
            h.update(p.as_bytes());
            h.update([0]);
        }
        for p in &self.paths {
            h.update(p.as_bytes());
            h.update([1]);
        }
        format!("a-{}", &hex::encode(h.finalize())[..16])
    }
}

const MASK: [char; 4] = ['*', '?', '[', '{'];

/// What a record's ref or an area's path says, read by one rule everywhere: a file, a folder
/// (it holds everything under it) or a globset mask, relative to the folder of lorebook.toml.
/// `:12`, `:12-20` and `#anchor` at the end point into a file and do not take part in
/// matching. As in globset, `*` also crosses folders. A character that would be read as a
/// part of a mask or a suffix is written in brackets: `a[#]b.md` ([`LinkExpr::exactly`]).
#[derive(Debug, Clone)]
pub struct LinkExpr {
    /// The expression as written.
    pub source: String,
    /// The path or mask with no suffix, `./`, doubled or closing slash; empty is the whole project.
    pub path: String,
    /// The part that points into the file: `:12`, `#why`, or empty.
    pub suffix: String,
    pub is_mask: bool,
    /// For a mask that stands for one name (`a[#]b.md`): that name.
    exact: Option<String>,
    glob: Option<GlobMatcher>,
}

/// Whether a folder (empty: the project) is a path or holds it.
pub(crate) fn holds(folder: &str, path: &str) -> bool {
    folder.is_empty()
        || path
            .strip_prefix(folder)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// Splits `:12`, `:12-20`, `:12:5` or `#anchor` off the end of an expression.
fn split_suffix(s: &str) -> (&str, &str) {
    let mut depth = false;
    let mut end = s.len();
    for (i, c) in s.char_indices() {
        match c {
            '[' => depth = true,
            ']' => depth = false,
            '#' if !depth => {
                end = i;
                break;
            }
            _ => {}
        }
    }
    while let Some((p, l)) = s[..end].rsplit_once(':') {
        if p.is_empty() || !l.chars().all(|c| c.is_ascii_digit() || c == '-') {
            break;
        }
        end = p.len();
    }
    s.split_at(end)
}

/// The one name a mask of single-character classes stands for.
fn single_name(path: &str) -> Option<String> {
    let mut out = String::new();
    let mut chars = path.chars();
    while let Some(c) = chars.next() {
        match c {
            '[' => {
                out.push(chars.next().filter(|c| !matches!(c, '!' | '^'))?);
                chars.next().filter(|c| *c == ']')?;
            }
            '*' | '?' | '{' | '\\' => return None,
            c => out.push(c),
        }
    }
    Some(out)
}

impl LinkExpr {
    /// Reads an expression. Refused: one that names nothing, leaves the project, or is a
    /// mask globset cannot read.
    pub fn parse(source: &str) -> Result<LinkExpr> {
        let bad = |why: &str| {
            Error::Rule(format!(
                "«{source}» is not a file, folder or mask of this project: {why}"
            ))
        };
        let (raw, suffix) = split_suffix(source);
        if raw.trim().is_empty() {
            return Err(bad("it names no path"));
        }
        if raw.starts_with('/') {
            return Err(bad("write it relative to the folder of lorebook.toml"));
        }
        let mut parts: Vec<&str> = Vec::new();
        for part in raw.split('/') {
            match part {
                "" | "." => {}
                ".." => match parts.pop() {
                    Some(p) if !p.contains(MASK) => {}
                    _ => return Err(bad("it leaves the folder of lorebook.toml")),
                },
                p => parts.push(p),
            }
        }
        let path = parts.join("/");
        let is_mask = path.contains(MASK);
        let glob = if is_mask {
            let g = Glob::new(&path).map_err(|e| bad(&e.kind().to_string()))?;
            Some(g.compile_matcher())
        } else {
            None
        };
        Ok(LinkExpr {
            source: source.to_string(),
            exact: if is_mask { single_name(&path) } else { None },
            path,
            suffix: suffix.to_string(),
            is_mask,
            glob,
        })
    }

    /// The expression that names exactly one path, whatever characters it has.
    pub fn exactly(path: &str) -> String {
        if !path.contains(MASK) && split_suffix(path).1.is_empty() {
            return path.to_string();
        }
        let mut out = String::new();
        for c in path.chars() {
            match c {
                '*' | '?' | '[' | ']' | '{' | '}' | '#' | ':' | '\\' => {
                    out.push('[');
                    out.push(c);
                    out.push(']');
                }
                c => out.push(c),
            }
        }
        out
    }

    /// Whether the expression names a path or a folder around it, or its mask matches. A
    /// mask also stands for itself as a name, so `app/[id]/page.tsx` finds that very file.
    pub fn matches(&self, path: &str) -> bool {
        holds(&self.path, path) || self.glob.as_ref().is_some_and(|g| g.is_match(path))
    }

    /// Whether a path is the one name this expression stands for.
    pub(crate) fn names(&self, path: &str) -> bool {
        self.path == path || self.exact.as_deref() == Some(path)
    }

    /// The names the expression stands for when it is not read as a mask of many.
    pub(crate) fn as_names(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.path.as_str()).chain(self.exact.as_deref())
    }

    /// The folder every match is in: the path itself, or a mask's part before its first
    /// special character, up to a slash.
    pub fn folder(&self) -> &str {
        if !self.is_mask {
            return &self.path;
        }
        let end = self.path.find(['*', '?', '[', '{', '\\']).unwrap_or(self.path.len());
        self.path[..end].rsplit_once('/').map_or("", |(f, _)| f)
    }

    /// Whether the expression has to do with a path nobody has listed: it matches it, or it
    /// is inside it when the path is a folder.
    pub fn touches(&self, path: &str) -> bool {
        self.matches(path) || holds(path, self.folder())
    }
}

/// Refuses expressions that cannot be read, except those the target had before: an old
/// memory stays editable.
pub(crate) fn check_links(new: &[String], old: &[String]) -> Result<()> {
    for e in new.iter().filter(|e| !old.contains(e)) {
        LinkExpr::parse(e)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn matches(e: &str, p: &str) -> bool {
        LinkExpr::parse(e).unwrap().matches(p)
    }

    #[test]
    fn suffixes_go_and_the_source_stays() {
        for (source, path, suffix) in [
            ("src/a.rs:12-20", "src/a.rs", ":12-20"),
            ("src/a.rs:12:5", "src/a.rs", ":12:5"),
            ("docs/x.md#why", "docs/x.md", "#why"),
            ("./src//store/", "src/store", ""),
            ("src/../docs/my notes.md", "docs/my notes.md", ""),
            ("src/*.rs:3", "src/*.rs", ":3"),
            ("a[#]b.md#x", "a[#]b.md", "#x"),
            (".", "", ""),
        ] {
            let e = LinkExpr::parse(source).unwrap();
            assert_eq!(
                (e.source.as_str(), e.path.as_str(), e.suffix.as_str()),
                (source, path, suffix)
            );
        }
    }

    #[test]
    fn every_name_has_an_exact_expression() {
        for p in [
            "a#b.md",
            "app/[id]/p.tsx",
            "n:12",
            "{x}*?.rs",
            "back\\sl[ash",
            "plain.rs",
            "a]b[c",
        ] {
            let text = LinkExpr::exactly(p);
            let e = LinkExpr::parse(&text).unwrap();
            assert!(e.matches(p) && e.names(p) && e.suffix.is_empty(), "{p} as {text}");
        }
        assert!(
            matches("app/[id]/page.tsx", "app/[id]/page.tsx"),
            "a mask is also a name"
        );
    }

    #[test]
    fn a_folder_ends_at_a_slash() {
        assert!(matches("src/store", "src/store/deep/mod.rs"));
        assert!(!matches("src/store", "src/storage.rs"));
        assert!(matches("src/**", "src/a/b.rs") && !matches("src/**", "srcs/a.rs"));
        assert_eq!(LinkExpr::parse("src/st*.rs").unwrap().folder(), "src");
        assert!(LinkExpr::parse("src/store/**").unwrap().touches("src"));
        for bad in ["", "#x", "/etc/x", "../x", "src/[a", "src/{a,b", "src/*/../../../x"] {
            assert!(LinkExpr::parse(bad).is_err(), "{bad}");
        }
    }
}
