//! lorebook.toml: where the export lives and which kinds of records there are (decision 26).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::conflict::CONFLICT;
use crate::{Error, Result};

/// The configuration of one memory.
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Config {
    #[serde(default = "one")]
    pub format: u32,
    /// The export folder, relative to the folder of lorebook.toml.
    #[serde(default = "default_root")]
    pub root: String,
    /// Who writes this memory: none for lb itself, "cm" when cm owns it (decision 22).
    #[serde(default)]
    pub owner: Option<String>,
    #[serde(default)]
    pub tokens: Tokens,
    #[serde(default)]
    pub kinds: BTreeMap<String, KindDef>,
    #[serde(default)]
    pub spruce: Spruce,
    #[serde(default)]
    pub git: GitCfg,
    #[serde(default)]
    pub search: SearchCfg,
    /// The memories of other repositories, read only (decision 27).
    #[serde(default)]
    pub include: Vec<Include>,
}

/// Search options.
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Default)]
#[serde(deny_unknown_fields)]
pub struct SearchCfg {
    /// The language of words that are neither ASCII nor Cyrillic (a name or a code, such as
    /// "de"); their stems are lower-case words when missing. Cyrillic words always take
    /// Russian stems.
    #[serde(default)]
    pub language: Option<String>,
}

/// Another repository's memory, read only.
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Include {
    /// The prefix of its keys here: `name:KEY`.
    pub name: String,
    /// The folder of its lorebook.toml, relative to this one.
    pub path: String,
}

/// How lb finds the main line in git.
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Default)]
#[serde(deny_unknown_fields)]
pub struct GitCfg {
    /// The revision of main, such as "origin/main"; found by itself when missing.
    #[serde(default)]
    pub main: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Tokens {
    #[serde(default = "o200k")]
    pub encoding: String,
    /// The size a section is cut to (decision 24).
    #[serde(default = "chunk_limit")]
    pub chunk: usize,
}

impl Default for Tokens {
    fn default() -> Self {
        Tokens {
            encoding: o200k(),
            chunk: chunk_limit(),
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Spruce {
    #[serde(default = "auto")]
    pub enabled: String,
}

impl Default for Spruce {
    fn default() -> Self {
        Spruce { enabled: auto() }
    }
}

/// One kind of record.
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct KindDef {
    /// The folder of the kind inside the export.
    pub folder: String,
    /// The key template: one of {number}, {number:04}, {slug}, {area} between a prefix and a suffix.
    pub key: String,
    /// The file name template; "{key}.md" when missing.
    #[serde(default)]
    pub file: Option<String>,
    #[serde(default)]
    pub short_limit: Option<usize>,
    #[serde(default)]
    pub body_limit: Option<usize>,
    /// Whether records of this kind go into the export; a host keeps some in the store
    /// only (cm's board history). Sync keeps them.
    #[serde(default = "yes")]
    pub export: bool,
}

fn yes() -> bool {
    true
}

fn one() -> u32 {
    1
}
fn default_root() -> String {
    ".lorebook".into()
}
fn o200k() -> String {
    "o200k_base".into()
}
fn chunk_limit() -> usize {
    300
}
fn auto() -> String {
    "auto".into()
}

fn kind(folder: &str, key: &str, file: Option<&str>, short: Option<usize>, body: Option<usize>) -> KindDef {
    KindDef {
        folder: folder.into(),
        key: key.into(),
        file: file.map(Into::into),
        short_limit: short,
        body_limit: body,
        export: true,
    }
}

/// The kinds every memory has unless lorebook.toml changes them.
pub fn default_kinds() -> BTreeMap<String, KindDef> {
    BTreeMap::from([
        (
            "decision".into(),
            kind("decisions", "d-{number:04}", None, Some(300), None),
        ),
        (
            "spec".into(),
            kind("spec", "spec-{area}", Some("{area}.md"), None, Some(10_000)),
        ),
        ("logic".into(), kind("logic", "logic-{slug}", None, None, None)),
        ("map".into(), kind("map", "map-{slug}", None, None, None)),
        (
            "plan".into(),
            kind("plans", "plan-{slug}", Some("{slug}.md"), None, None),
        ),
        ("doc".into(), kind("docs", "doc-{slug}", Some("{slug}.md"), None, None)),
        (CONFLICT.into(), conflict_def()),
    ])
}

/// The service kind of conflict links; [`crate::Store::add_conflict`] writes its records.
fn conflict_def() -> KindDef {
    kind("conflicts", "conflict-{slug}", None, None, None)
}

impl Default for Config {
    fn default() -> Self {
        Config {
            format: 1,
            root: default_root(),
            owner: None,
            tokens: Tokens::default(),
            kinds: default_kinds(),
            spruce: Spruce::default(),
            git: GitCfg::default(),
            include: Vec::new(),
            search: SearchCfg::default(),
        }
    }
}

/// The kinds cm has beyond lb's defaults (decision 20): lessons.
pub fn cm_kinds() -> BTreeMap<String, KindDef> {
    BTreeMap::from([(
        "lesson".to_string(),
        kind("lessons", "lesson-{number}", None, None, None),
    )])
}

/// The lorebook.toml text of a kind.
pub fn kind_text(name: &str, def: &KindDef) -> String {
    let mut s = format!("\n[kinds.{name}]\nfolder = \"{}\"\nkey = \"{}\"\n", def.folder, def.key);
    if !def.export {
        s += "export = false\n";
    }
    if let Some(f) = &def.file {
        s += &format!("file = \"{f}\"\n");
    }
    s
}

/// The text of lorebook.toml with one more kind at its end, and what it says then. Every
/// byte that was there stays. Refused when the file cannot take the kind: its name or its
/// folder is in use, or the kinds are written in a way that a table cannot follow.
pub fn with_kind(text: &str, name: &str, def: &KindDef) -> Result<(String, Config)> {
    let before = Config::parse(text)?;
    let new = format!("{text}{}", kind_text(name, def));
    let refused = |why: String| Error::Config(format!("the kind {name} cannot be added: {why}"));
    if before.kinds.contains_key(name) {
        return Err(refused("it is there already".into()));
    }
    let after = Config::parse(&new).map_err(|e| refused(e.to_string()))?;
    let mut expected = before;
    expected.kinds.insert(name.to_string(), def.clone());
    if after != expected {
        return Err(refused("another setting would change".into()));
    }
    Ok((new, after))
}

/// The lorebook.toml of a project whose memory cm owns (decision 22): lb reads cm's
/// export where it is and refuses writes.
pub const CM_INIT_TEXT: &str = r#"# lorebook reads the memory of this cm project; cm writes it (`cm memory add`).
format = 1
root = "docs/memory"
owner = "cm"

[kinds.lesson]
folder = "lessons"
key = "lesson-{number}"
"#;

/// The text `lb init` writes.
pub const INIT_TEXT: &str = r#"# lorebook: the memory of this project. Agents read and write it only through `lb`.
format = 1
root = ".lorebook"   # the export: transport through git, never read by agents

# Kinds beyond the defaults (decision, spec, logic, map, plan, doc):
# [kinds.runbook]
# folder = "runbooks"
# key = "runbook-{slug}"
"#;

impl Config {
    /// Reads lorebook.toml; the default kinds are added unless the file names them.
    pub fn parse(text: &str) -> Result<Config> {
        let mut cfg: Config = toml::from_str(text).map_err(|e| Error::Config(e.to_string()))?;
        if cfg.format != 1 {
            return Err(Error::Config(format!(
                "format {} is not known: lb reads format 1",
                cfg.format
            )));
        }
        if cfg.tokens.encoding != "o200k_base" {
            return Err(Error::Config("tokens.encoding: only o200k_base is supported".into()));
        }
        for (name, def) in default_kinds() {
            // A project that had its own kind in this folder before lb had conflicts keeps it.
            if name == CONFLICT && cfg.kinds.values().any(|d| d.folder == def.folder) {
                continue;
            }
            cfg.kinds.entry(name).or_insert(def);
        }
        if let Some(l) = &cfg.search.language {
            let name = crate::stems::language(l)
                .ok_or_else(|| Error::Config(format!("search.language: lb has no stemmer for «{l}»")))?;
            cfg.search.language = Some(name.to_string());
        }
        let mut names = std::collections::BTreeSet::new();
        for i in &cfg.include {
            if i.name.is_empty()
                || !i
                    .name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
            {
                return Err(Error::Config(format!(
                    "include «{}»: a name is ASCII letters, digits, - and _",
                    i.name
                )));
            }
            if !names.insert(i.name.clone()) {
                return Err(Error::Config(format!("include {} is named twice", i.name)));
            }
        }
        let mut folders = BTreeMap::new();
        for (name, def) in &cfg.kinds {
            Template::parse(&def.key).map_err(|e| Error::Config(format!("kinds.{name}.key: {e}")))?;
            if def.folder == "areas" {
                return Err(Error::Config(format!("kinds.{name}: the folder areas is for areas")));
            }
            if let Some(other) = folders.insert(def.folder.clone(), name.clone()) {
                return Err(Error::Config(format!(
                    "kinds {other} and {name} share the folder {}",
                    def.folder
                )));
            }
        }
        Ok(cfg)
    }

    pub fn kind(&self, name: &str) -> Result<&KindDef> {
        self.kinds.get(name).ok_or_else(|| {
            let service = self.conflict_kind().is_ok();
            let known: Vec<&str> = self
                .kinds
                .keys()
                .map(String::as_str)
                .filter(|k| !(service && *k == CONFLICT))
                .collect();
            Error::Rule(format!("unknown kind «{name}»: the kinds are {}", known.join(", ")))
        })
    }

    /// The service kind of conflict links. Refused when lorebook.toml uses its name or its
    /// folder for a kind of the project: those records stay what they are, and this memory
    /// has no conflicts until that kind is renamed.
    pub fn conflict_kind(&self) -> Result<&KindDef> {
        let def = conflict_def();
        self.kinds.get(CONFLICT).filter(|d| **d == def).ok_or_else(|| {
            Error::Config(format!(
                "a kind of this project uses the name «{CONFLICT}» or the folder {}: rename it to record conflicts",
                def.folder
            ))
        })
    }

    /// Whether an export path is one of a conflict link.
    pub fn is_conflict_path(&self, path: &str) -> bool {
        self.conflict_kind()
            .is_ok_and(|d| path.split('/').next() == Some(d.folder.as_str()))
    }

    /// The kind whose folder this is.
    pub fn kind_of_folder(&self, folder: &str) -> Option<&str> {
        self.kinds
            .iter()
            .find(|(_, d)| d.folder == folder)
            .map(|(n, _)| n.as_str())
    }
}

/// The variable of a key template.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Var {
    Number { width: usize },
    Slug,
    Area,
}

/// A key or file template: prefix, one variable, suffix.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Template {
    pub prefix: String,
    pub var: Var,
    pub suffix: String,
}

impl Template {
    pub fn parse(t: &str) -> std::result::Result<Template, String> {
        let open = t.find('{').ok_or("no {number}, {slug} or {area} in it")?;
        let close = t[open..].find('}').ok_or("an unclosed {")? + open;
        let (prefix, inner, suffix) = (&t[..open], &t[open + 1..close], &t[close + 1..]);
        if suffix.contains('{') {
            return Err("more than one variable".into());
        }
        let var = match inner {
            "number" => Var::Number { width: 0 },
            "slug" => Var::Slug,
            "area" => Var::Area,
            n if n.starts_with("number:") => {
                let w = n["number:".len()..].trim_start_matches('0');
                let width = if w.is_empty() {
                    0
                } else {
                    w.parse().map_err(|_| format!("a bad width in {{{n}}}"))?
                };
                Var::Number { width }
            }
            other => return Err(format!("unknown variable {{{other}}}")),
        };
        Ok(Template {
            prefix: prefix.into(),
            var,
            suffix: suffix.into(),
        })
    }

    pub fn render(&self, value: &str) -> String {
        let value = match self.var {
            Var::Number { width } => format!("{:0>width$}", value),
            _ => value.to_string(),
        };
        format!("{}{}{}", self.prefix, value, self.suffix)
    }

    /// The value of the variable in a name made from this template.
    pub fn value_of<'a>(&self, name: &'a str) -> Option<&'a str> {
        let v = name.strip_prefix(&self.prefix)?.strip_suffix(&self.suffix)?;
        (!v.is_empty()).then_some(v)
    }
}

impl KindDef {
    pub fn key_template(&self) -> Template {
        Template::parse(&self.key).expect("checked when the config was read")
    }

    pub fn numbered(&self) -> bool {
        matches!(self.key_template().var, Var::Number { .. })
    }

    /// The file name of a record of this kind.
    pub fn file_name(&self, key: &str) -> String {
        let Some(file) = &self.file else {
            return format!("{key}.md");
        };
        let value = self.key_template().value_of(key).unwrap_or(key).to_string();
        let value = match self.key_template().var {
            Var::Number { .. } => value.trim_start_matches('0').to_string(),
            _ => value,
        };
        match Template::parse(file) {
            Ok(t) => t.render(&value),
            Err(_) => file.replace("{key}", key),
        }
    }
}

/// A slug from a title: lower-case ASCII words joined by hyphens, at most six words.
pub fn slug(title: &str) -> String {
    title
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .take(6)
        .map(str::to_ascii_lowercase)
        .collect::<Vec<_>>()
        .join("-")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_kinds_name_their_files() {
        let cfg = Config::parse("").unwrap();
        assert_eq!(cfg.kind("decision").unwrap().key_template().render("7"), "d-0007");
        assert_eq!(cfg.kind("decision").unwrap().file_name("d-0007"), "d-0007.md");
        assert_eq!(cfg.kind("spec").unwrap().file_name("spec-format"), "format.md");
        assert_eq!(cfg.kind("plan").unwrap().file_name("plan-roadmap"), "roadmap.md");
        assert_eq!(cfg.kind("logic").unwrap().file_name("logic-x"), "logic-x.md");
    }

    #[test]
    fn a_bad_config_is_refused() {
        assert!(Config::parse("rot = 1").is_err());
        assert!(Config::parse("[kinds.x]\nfolder = \"decisions\"\nkey = \"x-{slug}\"").is_err());
        assert!(Config::parse("[kinds.x]\nfolder = \"xs\"\nkey = \"x\"").is_err());
    }

    #[test]
    fn a_kind_is_added_and_nothing_else_changes() {
        let lesson = &cm_kinds()["lesson"];
        let text = "root = \"mem\" # ours\n\n[kinds.runbook]\nfolder = \"runbooks\"\nkey = \"runbook-{slug}\"";
        let (new, cfg) = with_kind(text, "lesson", lesson).unwrap();
        assert!(new.starts_with(text));
        assert_eq!(cfg.kind("lesson").unwrap(), lesson);
        assert_eq!(cfg.kind("runbook").unwrap().folder, "runbooks");
        assert!(with_kind(&new, "lesson", lesson).is_err(), "it is there");
        for taken in [
            "[kinds.course]\nfolder = \"lessons\"\nkey = \"course-{slug}\"\n",
            "kinds = { a = { folder = \"as\", key = \"a-{slug}\" } }\n",
        ] {
            assert!(with_kind(taken, "lesson", lesson).is_err(), "{taken}");
        }
    }

    #[test]
    fn slugs_are_short() {
        assert_eq!(
            slug("rune: Runtime::frame takes the time since the last frame"),
            "rune-runtime-frame-takes-the-time"
        );
    }
}
