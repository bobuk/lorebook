//! What the text of a document could become in memory. The reading is by plain rules of
//! English and of the usual ADR forms; what they do not settle is left to a person or an
//! agent with the reason, never guessed.

use std::collections::BTreeMap;
use std::ops::Range;

use super::text::{self, BlockKind, Item, Names, Page, Section, split_lead};
use super::{Document, DocumentKind};

/// The name of the fragment that is the whole document.
pub const DOCUMENT: &str = "document";

/// A piece of a document that may become one record or area.
#[derive(Debug, Clone)]
pub(super) struct Unit {
    pub label: String,
    /// Lines from 0.
    pub range: Range<usize>,
    pub text: String,
    /// The headings and opening lines around it.
    pub around: Vec<String>,
    pub read: Read,
}

/// What a piece says.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Read {
    /// The description of the project, or of the folder of the document.
    About {
        title: Option<String>,
        text: String,
    },
    /// What a folder is for: its name as written and the description.
    Folder {
        path: String,
        text: String,
        /// What it says when the project has no such folder.
        or: Box<Read>,
    },
    Decision {
        title: String,
        text: String,
        adr: bool,
        notes: Vec<String>,
    },
    Lesson {
        when: String,
        text: String,
    },
    /// Nothing that can be proposed: a short code and the reason.
    Nothing {
        rule: &'static str,
        reason: String,
    },
}

fn nothing(rule: &'static str, reason: impl Into<String>) -> Read {
    Read::Nothing {
        rule,
        reason: reason.into(),
    }
}

/// The units of a document in its order.
pub(super) fn units(doc: &Document, page: &Page) -> Vec<Unit> {
    let mut names = Names::default();
    names.take(DOCUMENT);
    for s in page.sections.iter().filter(|s| !s.label.is_empty()) {
        names.take(&s.label);
    }
    if doc.kind() == DocumentKind::Decisions {
        return adr_units(page);
    }
    let described = doc.kind() == DocumentKind::Instructions;
    let mut out: Vec<Unit> = Vec::new();
    let mut about: Option<usize> = None;
    for s in &page.sections {
        let mut here: Option<usize> = None;
        for i in text::items(page, s, &binds) {
            let read = read_item(&i);
            let plain = matches!(
                read,
                Read::Nothing {
                    rule: "no_reason" | "no_choice" | "describes",
                    ..
                }
            );
            if described && i.kind == BlockKind::Para && plain && describes(s) {
                if about_the_file(&i.text) {
                    let read = nothing("about_the_file", "it is about this file, not about the project");
                    out.push(unit(&mut names, i, read));
                } else if let Some(u) = here {
                    // Every paragraph of a description is one unit.
                    out[u].text += &format!("\n\n{}", i.text);
                    out[u].range.end = i.range.end;
                } else if about.is_none() {
                    here = Some(out.len());
                    about = here;
                    out.push(Unit {
                        label: names.take(&text::join(&s.label, "about")),
                        range: i.range,
                        text: i.text,
                        around: i.around,
                        read: nothing("", ""),
                    });
                } else {
                    let read = nothing(
                        "describes",
                        "a second description of the project: only the first one makes an area",
                    );
                    out.push(unit(&mut names, i, read));
                }
                continue;
            }
            out.push(unit(&mut names, i, read));
        }
    }
    if let Some(u) = about {
        let title = page.sections.iter().find(|s| s.level == 1).map(|s| s.title.clone());
        out[u].read = Read::About {
            title: title.filter(|t| !is_generic(t)),
            text: out[u].text.clone(),
        };
    }
    out
}

fn unit(names: &mut Names, i: Item, read: Read) -> Unit {
    Unit {
        label: names.take(&text::join(&i.section, &text::anchor(&i.text))),
        range: i.range,
        text: i.text,
        around: i.around,
        read,
    }
}

/// Whether paragraphs of this section describe the project: the text before the first
/// second-level heading, or a section that says so.
fn describes(s: &Section) -> bool {
    #[rustfmt::skip]
    const NAMES: [&str; 11] = [
        "overview", "about", "introduction", "description", "purpose", "background", "project", "architecture",
        "what is", "what it is", "summary",
    ];
    let t = s.title.to_lowercase();
    s.level < 2
        || NAMES
            .iter()
            .any(|n| t == *n || t.starts_with(&format!("{n} ")) || t.ends_with(&format!(" {n}")))
}

/// `# AGENTS.md`, `# Repository Guidelines`: a title that names no project.
fn is_generic(title: &str) -> bool {
    #[rustfmt::skip]
    const WORDS: [&str; 17] = [
        "agents", "agent", "claude", "md", "code", "instructions", "guide", "guidelines", "rules", "readme",
        "repository", "project", "for", "the", "coding", "ai", "notes",
    ];
    title
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .all(|w| WORDS.contains(&w.to_lowercase().as_str()))
}

fn about_the_file(text: &str) -> bool {
    let t = text.to_lowercase();
    t.contains("this file")
        && ["guidance", "instructions", "agents", "claude"]
            .iter()
            .any(|w| t.contains(w))
}

// ---- items of instruction files ----

#[rustfmt::skip]
const CONDITIONS: [&str; 13] = [
    "when ", "whenever ", "if ", "before ", "after ", "while ", "unless ", "once ", "until ", "in case ",
    "every time ", "each time ", "any time ",
];
#[rustfmt::skip]
const REASONS: [&str; 17] = [
    " because ", " because: ", " since ", " so that ", ", so ", "; so ", " in order to ", " to avoid ",
    " to prevent ", " due to ", " otherwise ", " that way ", "reason: ", "why: ", "rationale: ", " as this ",
    " because of ",
];
#[rustfmt::skip]
const CHOICES: [&str; 15] = [
    " instead of ", " rather than ", " must ", " should ", " only ", " never ", " always ", " chose ", " chosen ",
    " decided ", " prefer ", " prefers ", " do not ", " don't ", " not allowed ",
];
const ORDERS: [&str; 6] = [" must ", " should ", " do not ", " don't ", " have to ", " need to "];
#[rustfmt::skip]
const VERBS: &[&str] = &[
    "add", "allow", "always", "apply", "ask", "avoid", "be", "build", "bump", "call", "change", "check", "choose",
    "clean", "close", "commit", "compile", "configure", "confirm", "consider", "convert", "copy", "cover", "create",
    "declare", "define", "delete", "deploy", "describe", "disable", "do", "document", "don't", "download", "drop", "edit",
    "enable", "ensure", "escape", "execute", "explain", "export", "expose", "extend", "extract", "favor", "fetch",
    "fix", "follow", "format", "generate", "get", "give", "go", "group", "handle", "hide", "ignore", "implement",
    "import", "include", "inspect", "install", "investigate", "invoke", "keep", "leave", "limit", "link", "lint",
    "list", "load", "log", "look", "make", "mark", "measure", "mention", "merge", "migrate", "mock", "move", "name",
    "never", "notify", "only", "open", "pass", "pin", "place", "prefer", "preserve", "print", "publish",
    "pull", "push", "put", "raise", "read", "rebase", "rebuild", "record", "refactor", "regenerate", "register",
    "reject", "release", "remove", "rename", "replace", "report", "reproduce", "request", "rerun", "reset",
    "restart", "restore", "return", "reuse", "revert", "review", "rewrite", "rotate", "run", "save", "search",
    "send", "set", "show", "skip", "sort", "split", "start", "stop", "store", "submit", "sync", "tag", "take",
    "tell", "test", "treat", "try", "update", "upgrade", "use", "validate", "verify", "wait", "wrap", "write",
];

/// The text in one line with emphasis taken out, and the same text to look words up in: lower
/// case, code and brackets blanked. Both have the same length.
struct Plain {
    text: String,
    look: String,
}

impl Plain {
    fn new(lead: &str) -> Plain {
        let text = lead.replace("**", "").replace("__", "");
        let mut look = String::with_capacity(text.len());
        let (mut code, mut depth) = (false, 0usize);
        for c in text.chars() {
            match c {
                '`' => code = !code,
                '(' if !code => depth += 1,
                ')' if !code => depth = depth.saturating_sub(1),
                _ if !code && depth == 0 => {
                    look.push(c.to_ascii_lowercase());
                    continue;
                }
                _ => {}
            }
            look.extend(std::iter::repeat_n('_', c.len_utf8()));
        }
        // An unclosed quote or bracket hides nothing.
        if code || depth > 0 {
            look = text.to_ascii_lowercase();
        }
        Plain { text, look }
    }

    /// The end of the first sentence.
    fn sentence(&self, from: usize) -> usize {
        let l = &self.look[from..];
        let end = [". ", "! ", "? "].iter().filter_map(|m| l.find(m)).min();
        from + end.unwrap_or(l.len())
    }

    /// Where the text starts after a label such as `Tests:` or `Formatting.`
    fn after_label(&self) -> usize {
        let end = [": ", ". ", " - ", " — ", " – "]
            .iter()
            .filter_map(|m| self.look.find(m).map(|i| i + m.len()))
            .min();
        end.filter(|e| self.look[..*e].split_whitespace().count() <= 5)
            .unwrap_or(0)
    }

    fn first_word(&self, from: usize) -> &str {
        self.start_words(from).next().unwrap_or("")
    }

    fn start_words(&self, from: usize) -> impl Iterator<Item = &str> {
        let words = self.look[from..].split([' ', ',', ':', '.', ';']);
        words.filter(|w| !w.is_empty())
    }

    /// Whether the text tells somebody to do something: `run …`, `first run …`.
    fn orders(&self, from: usize) -> bool {
        let before = ["first", "also", "just", "simply", "please"];
        let mut words = self.start_words(from).skip_while(|w| before.contains(w));
        words.next().is_some_and(|w| VERBS.contains(&w))
    }

    fn finds(&self, words: &[&str], from: usize) -> Option<(usize, usize)> {
        let found = words
            .iter()
            .filter_map(|w| self.look[from..].find(w).map(|i| (from + i, w.len())));
        found.min()
    }

    fn reason(&self) -> Option<usize> {
        let mut from = 0;
        while let Some((at, len)) = self.finds(&REASONS, from) {
            // `since 2020` is a time.
            let time = self.look[at..].starts_with(" since ")
                && self.look[at + len..].starts_with(|c: char| c.is_ascii_digit());
            if !time {
                return Some(at);
            }
            from = at + len;
        }
        None
    }
}

/// Whether a line that opens a list says too little without it.
fn binds(line: &str) -> bool {
    let p = Plain::new(&split_lead(line).0);
    CONDITIONS.iter().any(|c| p.look.starts_with(c)) || p.reason().is_some() || p.look.ends_with(" because:")
}

fn is_unsettled(p: &Plain, around: &[String]) -> bool {
    #[rustfmt::skip]
    const HEADS: [&str; 14] = [
        "proposed", "proposal", "proposals", "rejected", "ideas", "idea", "open questions", "todo", "future",
        "deprecated", "superseded", "undecided", "drafts", "considered",
    ];
    #[rustfmt::skip]
    const STARTS: [&str; 11] = [
        "proposed", "proposal", "rejected", "todo", "tbd", "draft", "idea", "maybe", "deprecated", "superseded",
        "undecided",
    ];
    #[rustfmt::skip]
    const INSIDE: [&str; 11] = [
        "under discussion", "not decided", "undecided", "we might", "open question", "we are considering",
        "to be decided", "not yet accepted", "[proposed]", "[rejected]", "[draft]",
    ];
    let head = around.iter().any(|h| {
        let h = h.to_lowercase();
        HEADS.iter().any(|x| h == *x || h.starts_with(&format!("{x} ")))
    });
    let marked = p.text.to_lowercase();
    head || STARTS.contains(&p.first_word(0))
        || INSIDE.iter().any(|x| p.look.contains(x))
        || ["(proposed)", "(rejected)", "(draft)", "(deprecated)"]
            .iter()
            .any(|x| marked.contains(x))
}

fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
}

/// Where the advice after a condition starts: the end of the condition and the start of the
/// advice. A comma inside the condition ("a, b or c") is not taken for its end.
fn advice(p: &Plain, from: usize) -> Option<(usize, usize)> {
    let end = p.sentence(from);
    let mut at = from;
    while let Some(i) = p.look[at..end].find([',', ':']) {
        let cut = at + i;
        let after = cut + 1;
        let rest = &p.look[after..end];
        let start = after + (rest.len() - rest.trim_start().len());
        let start = if p.look[start..end].starts_with("then ") {
            start + 5
        } else {
            start
        };
        let clause = format!(" {} ", &p.look[start..end]);
        let ordered = ORDERS
            .iter()
            .chain(&[" never ", " always "])
            .filter_map(|o| clause.find(o))
            .min()
            .is_some_and(|o| !clause[..o].contains(','));
        if p.orders(start) || ordered {
            return Some((cut, start));
        }
        at = after;
    }
    None
}

fn read_item(i: &Item) -> Read {
    let (lead, rest) = split_lead(&i.text);
    let read = read_prose(i, &lead, &rest);
    // A line about a folder is still a decision or a lesson when it reads as one.
    let plain = matches!(read, Read::Nothing { rule, .. } if rule != "not_accepted");
    match folder_line(&lead).filter(|_| plain && i.kind == BlockKind::Bullet) {
        Some((path, text)) => Read::Folder {
            path,
            text: [text.as_str(), rest.as_str()].join("\n\n").trim().to_string(),
            or: Box::new(read),
        },
        None => read,
    }
}

fn read_prose(i: &Item, lead: &str, rest: &str) -> Read {
    match i.kind {
        BlockKind::Code => return nothing("not_prose", "a code block: what it is for is not said"),
        BlockKind::Table => return nothing("not_prose", "a table: what it decides is not said"),
        _ => {}
    }
    let p = Plain::new(lead);
    if is_unsettled(&p, &i.around) {
        return nothing("not_accepted", "it reads as proposed, rejected or open, not as decided");
    }
    let label = p.after_label();
    for from in [0, label] {
        if !CONDITIONS.iter().any(|c| p.look[from..].starts_with(c)) {
            continue;
        }
        // The list after "When you change the parser:" is the advice.
        if lead.ends_with(':') && !rest.is_empty() && !p.look[from..p.look.len() - 1].contains([',', ':']) {
            return Read::Lesson {
                when: p.text[from..p.text.len() - 1].trim().to_string(),
                text: rest.to_string(),
            };
        }
        return match advice(&p, from) {
            Some((cut, start)) => Read::Lesson {
                when: p.text[from..cut].trim().to_string(),
                text: [capital(&p.text[start..]).as_str(), rest]
                    .join("\n\n")
                    .trim()
                    .to_string(),
            },
            None => nothing(
                "ambiguous",
                "it starts with a condition, but it is not clear what to do then",
            ),
        };
    }
    let ordered = p.orders(0) || p.orders(label);
    let chosen = ordered || p.look.starts_with("we ") || p.finds(&CHOICES, 0).is_some();
    if let Some(at) = p.reason() {
        let title = title_of(&p, at);
        return match title {
            Some(title) if chosen => Read::Decision {
                title,
                text: i.text.clone(),
                adr: false,
                notes: Vec::new(),
            },
            Some(_) => nothing("no_choice", "it explains something, but it names no choice"),
            None => nothing("ambiguous", "a reason without the choice it is for"),
        };
    }
    if ordered {
        let end = p.sentence(label.min(p.look.len()));
        let inside: Vec<String> = CONDITIONS.iter().map(|c| format!(" {c}")).collect();
        let inside: Vec<&str> = inside.iter().map(String::as_str).collect();
        if let Some((at, _)) = p.finds(&inside, 0).filter(|(at, _)| *at < end) {
            let stop = p.look[at..end].find([',', ';']).map_or(end, |x| at + x);
            return Read::Lesson {
                when: p.text[at..stop].trim().trim_end_matches(['.', ':']).to_string(),
                text: [p.text.as_str(), rest].join("\n\n").trim().to_string(),
            };
        }
        return nothing(
            "no_reason",
            "a rule without its reason or the condition when it applies",
        );
    }
    if p.finds(&CHOICES, 0).is_some() || p.look.starts_with("we ") {
        return nothing("no_reason", "it may be a choice, but the reason is not said");
    }
    nothing("describes", "it describes something: no choice, no condition")
}

/// The choice before its reason, short enough for a title.
fn title_of(p: &Plain, reason: usize) -> Option<String> {
    let end = p.sentence(p.after_label()).min(reason);
    let t = p.text[..end]
        .trim()
        .trim_end_matches([',', ';', ':', '.', '-', '—', '–'])
        .trim();
    let t = t.strip_prefix(['>', '#']).unwrap_or(t).trim();
    if t.split_whitespace().count() < 2 {
        return None;
    }
    Some(short_line(t))
}

/// At most about a hundred characters, cut between words.
fn short_line(t: &str) -> String {
    if t.chars().count() <= 100 {
        return t.to_string();
    }
    let mut out = String::new();
    for w in t.split_whitespace() {
        if out.chars().count() + w.chars().count() > 98 {
            break;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(w);
    }
    if out.is_empty() {
        out = t.chars().take(98).collect();
    }
    out + "…"
}

/// "`crates/parser/`: reads the input": a path and what is there.
fn folder_line(lead: &str) -> Option<(String, String)> {
    let t = lead.strip_prefix("**").unwrap_or(lead);
    let (path, rest) = if let Some(r) = t.strip_prefix('`') {
        r.split_once('`')?
    } else {
        let end = t.find(|c: char| c.is_whitespace() || matches!(c, ':' | '*'))?;
        (&t[..end], &t[end..])
    };
    let path = path
        .trim_end_matches("/**")
        .trim_end_matches("/*")
        .trim_end_matches('/');
    let path = path.strip_prefix("./").unwrap_or(path);
    let quoted = t.starts_with('`');
    if path.is_empty()
        || !(quoted || path.contains('/'))
        || path.contains(|c: char| c.is_whitespace() || matches!(c, '*' | '{' | '$' | '@'))
    {
        return None;
    }
    let rest = rest.trim_start_matches("**").trim_start();
    let text = rest
        .strip_prefix([':', '—', '–', '-', '='])?
        .trim_start_matches(['*', '>'])
        .trim();
    (!text.is_empty()).then(|| (path.to_string(), capital(text)))
}

/// The folder and file names a text speaks about: words with a slash and names in code.
pub(super) fn named_paths(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let quoted = text.split('`').skip(1).step_by(2);
    let bare = text.split(|c: char| c.is_whitespace() || matches!(c, '`' | '(' | ')' | '[' | ']'));
    for w in quoted.chain(bare.filter(|w| w.contains('/'))) {
        let w = w
            .trim_matches(['*', '"', '\'', ',', ';', ':', '.'])
            .trim_end_matches('/');
        let w = w.strip_prefix("./").unwrap_or(w);
        if !w.is_empty() && !w.contains("://") && !out.iter().any(|x| x == w) {
            out.push(w.to_string());
        }
    }
    out
}

// ---- decision records ----

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Role {
    Status,
    Context,
    Decision,
    Consequences,
}

fn role(title: &str) -> Option<Role> {
    let words: Vec<String> = title
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty() && !w.chars().all(|c| c.is_ascii_digit()))
        .map(str::to_lowercase)
        .collect();
    match words.join(" ").as_str() {
        "status" | "decision status" => Some(Role::Status),
        "context"
        | "context and problem statement"
        | "problem"
        | "problem statement"
        | "background"
        | "motivation"
        | "issue"
        | "context and problem" => Some(Role::Context),
        "decision" | "decision outcome" | "the decision" | "our decision" | "outcome" | "solution" | "resolution" => {
            Some(Role::Decision)
        }
        "consequences"
        | "positive consequences"
        | "negative consequences"
        | "impact"
        | "implications"
        | "results"
        | "trade offs"
        | "tradeoffs" => Some(Role::Consequences),
        _ => None,
    }
}

/// The value of a line `Status: accepted`, `* **Status**: accepted`.
fn field<'a>(line: &'a str, name: &str) -> Option<&'a str> {
    let t = line.trim_start_matches(|c: char| c.is_whitespace() || matches!(c, '-' | '*' | '+' | '_' | '>'));
    let rest = t
        .get(name.len()..)
        .filter(|_| t[..name.len()].eq_ignore_ascii_case(name))?;
    let rest = rest.trim_start_matches(['*', '_', ' ']).strip_prefix(':')?;
    Some(rest.trim_matches(|c: char| c.is_whitespace() || matches!(c, '*' | '_')))
}

#[derive(Debug, PartialEq)]
enum Status {
    Accepted,
    /// Said to be something else: the word.
    Not(String),
    Unclear(String),
    Missing,
}

/// What the lines about the status say together. Only a plain "accepted" is one.
fn status(lines: &[String]) -> Status {
    const YES: [&str; 6] = ["accepted", "approved", "adopted", "agreed", "decided", "implemented"];
    #[rustfmt::skip]
    const NO: [&str; 11] = [
        "superseded", "superceded", "deprecated", "rejected", "declined", "withdrawn", "obsolete", "cancelled",
        "abandoned", "retired", "replaced",
    ];
    const WAITS: [&str; 7] = ["proposed", "draft", "pending", "wip", "rfc", "undecided", "considering"];
    const DOUBT: [&str; 6] = ["not", "if", "partially", "partly", "unless", "never"];
    let said: Vec<&String> = lines.iter().filter(|l| !l.trim().is_empty()).collect();
    if said.is_empty() {
        return Status::Missing;
    }
    let quote = || said.iter().map(|l| l.trim()).collect::<Vec<_>>().join(" ");
    let (mut yes, mut no, mut waits, mut doubt) = (false, None, None, false);
    for l in &said {
        let words: Vec<String> = l
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .map(str::to_lowercase)
            .collect();
        // "Supersedes ADR 3" is about the other one.
        if matches!(
            words.first().map(String::as_str),
            Some("supersedes" | "supercedes" | "amends" | "replaces")
        ) {
            continue;
        }
        for w in &words {
            let w = w.as_str();
            yes |= YES.contains(&w);
            doubt |= DOUBT.contains(&w);
            if NO.contains(&w) {
                no.get_or_insert(w.to_string());
            }
            if WAITS.contains(&w) {
                waits.get_or_insert(w.to_string());
            }
        }
    }
    match (yes, no, waits, doubt) {
        (true, None, None, false) => Status::Accepted,
        (_, Some(w), None, false) => Status::Not(w),
        (false, None, Some(w), false) => Status::Not(w),
        _ => Status::Unclear(quote()),
    }
}

/// The parts of one decision record.
#[derive(Debug, Default)]
struct Parts {
    status: Vec<String>,
    text: BTreeMap<Role, String>,
    /// Titles of the sections that have no place in a decision.
    left: Vec<String>,
    /// The text before the first section, without its fields.
    preface: bool,
}

fn parts(page: &Page, own: &Section, inside: &[&Section]) -> Parts {
    let mut out = Parts::default();
    let mut head: Vec<&Section> = vec![own];
    if own.level == 0 {
        head.extend(inside.iter().copied().filter(|s| s.level == 1).take(1));
    }
    for s in &head {
        for l in &page.lines[s.own.clone()] {
            if let Some(v) = field(l, "status") {
                out.status.push(v.to_string());
            } else if !l.trim().is_empty() && !is_field(l) {
                out.preface = true;
            }
        }
    }
    let mut open: Vec<(usize, Option<Role>)> = Vec::new();
    for s in inside.iter().filter(|s| !head.iter().any(|h| h.all == s.all)) {
        while open.last().is_some_and(|o| o.0 >= s.level) {
            open.pop();
        }
        let over = open.last().and_then(|o| o.1);
        let mine = role(&s.title);
        let text = page.text(s.own.clone());
        let now = mine.or(over);
        open.push((s.level, now));
        match now {
            Some(Role::Status) => out.status.extend(text.lines().map(String::from)),
            Some(r) => {
                let text = if mine.is_some() {
                    text
                } else {
                    format!("{} {}\n\n{text}", "#".repeat(s.level), s.title)
                        .trim_end()
                        .to_string()
                };
                let all = out.text.entry(r).or_default();
                if !all.is_empty() && !text.is_empty() {
                    all.push_str("\n\n");
                }
                all.push_str(&text);
            }
            None => out.left.push(s.title.clone()),
        }
    }
    out
}

/// `Date: 2026-01-02`, `* Deciders: …`: a short name, a colon, a value.
fn is_field(line: &str) -> bool {
    line.split_once(':')
        .is_some_and(|(k, v)| k.split_whitespace().count() <= 3 && k.chars().count() < 30 && !v.trim().is_empty())
}

/// Text that only holds the place of a text.
fn is_blank(t: &str) -> bool {
    let t = t.trim();
    let bare = t.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase();
    bare.is_empty()
        || ["todo", "tbd", "n/a", "none", "to be decided", "to be done"].contains(&bare.as_str())
        || (t.starts_with('{') && t.ends_with('}'))
        || (t.starts_with('[') && t.ends_with(']') && !t.contains("]("))
        || (t.starts_with('<') && t.ends_with('>'))
}

/// The title without its number: `ADR-0007: Use X`, `7. Use X`.
fn clean_title(t: &str) -> String {
    let t = t.trim();
    let low = t.to_lowercase();
    let mut rest = t;
    let mut named = false;
    for p in ["adr", "decision"] {
        if low.starts_with(p)
            && low[p.len()..]
                .trim_start_matches([' ', '-', '#'])
                .starts_with(|c: char| c.is_ascii_digit())
        {
            rest = t[p.len()..].trim_start_matches([' ', '-', '#']);
            named = true;
        } else if low.starts_with(&format!("{p}: ")) {
            return t[p.len() + 1..].trim().to_string();
        }
    }
    let digits = rest.chars().take_while(char::is_ascii_digit).count();
    let after = &rest[digits..];
    let cut = after.trim_start_matches([' ', '.', ':', '-', '—', '–', ')']);
    // `3 replicas for every shard` keeps its number.
    if digits > 0 && (named || digits >= 3 || after.starts_with(['.', ':', ')']) || after.starts_with(" -")) {
        cut.trim().to_string()
    } else {
        t.to_string()
    }
}

fn read_adr(page: &Page, own: &Section, inside: &[&Section], whole: bool) -> Read {
    let mut p = parts(page, own, inside);
    let first = inside.iter().find(|s| s.level == 1).map(|s| s.title.as_str());
    let title = if whole {
        page.front.get("title").map(String::as_str).or(first).unwrap_or("")
    } else {
        &own.title
    };
    let title = clean_title(title);
    if whole {
        p.status.extend(page.front.get("status").cloned());
    }
    let decision = p.text.get(&Role::Decision).cloned().unwrap_or_default();
    let said = status(&p.status);
    if said == Status::Missing && decision.is_empty() {
        return nothing(
            "incomplete",
            "it has no status and no decision section: it may be no decision record",
        );
    }
    match said {
        Status::Accepted => {}
        Status::Missing => {
            return nothing(
                "incomplete",
                "it has no status: whether the decision is accepted is not said",
            );
        }
        Status::Not(w) => return nothing("not_accepted", format!("its status is «{w}», not accepted")),
        Status::Unclear(t) => {
            return nothing("ambiguous", format!("its status is not clear: «{}»", short_line(&t)));
        }
    }
    if is_blank(&decision) {
        return nothing(
            "incomplete",
            "it is accepted, but its decision section is missing or empty",
        );
    }
    if is_blank(&title) {
        return nothing("incomplete", "it has no title");
    }
    let mut notes = Vec::new();
    let mut text = decision;
    for (r, name) in [(Role::Context, "Context"), (Role::Consequences, "Consequences")] {
        match p.text.get(&r).filter(|t| !is_blank(t)) {
            Some(t) => text += &format!("\n\n# {name}\n\n{t}"),
            None => notes.push(format!("the source has no {} section", name.to_lowercase())),
        }
    }
    if p.preface {
        notes.push("not taken: the text before the first section".into());
    }
    if !p.left.is_empty() {
        notes.push(format!("not taken: {}", p.left.join(", ")));
    }
    Read::Decision {
        title,
        text,
        adr: true,
        notes,
    }
}

/// One unit for a file with one decision, one per section for a log of decisions.
fn adr_units(page: &Page) -> Vec<Unit> {
    let all: Vec<&Section> = page.sections.iter().collect();
    let within = |s: &Section| -> Vec<&Section> {
        let inner = |x: &&Section| x.all.start >= s.all.start && x.all.end <= s.all.end && x.level > s.level;
        all.iter().copied().filter(inner).collect()
    };
    let has = |s: &Section, r: Role| {
        let line = |l: &String| field(l, "status").is_some();
        within(s).iter().any(|x| role(&x.title) == Some(r))
            || (r == Role::Status && page.lines[s.own.clone()].iter().any(line))
    };
    let top = all.iter().filter(|s| s.level < 2);
    let one = page.front.contains_key("status")
        || all.iter().any(|s| s.level == 2 && role(&s.title) == Some(Role::Status))
        || top
            .clone()
            .any(|s| page.lines[s.own.clone()].iter().any(|l| field(l, "status").is_some()));
    let level = (1..=5).find(|n| all.iter().filter(|s| s.level == *n && has(s, Role::Status)).count() > 1);
    let logged = level.filter(|_| !one);
    if let Some(level) = logged {
        return all
            .iter()
            .filter(|s| s.level == level && (has(s, Role::Status) || has(s, Role::Decision)))
            .map(|s| {
                let range = page.trimmed(s.all.clone());
                Unit {
                    label: s.label.clone(),
                    text: page.text(range.clone()),
                    range,
                    around: s.path[..s.path.len().saturating_sub(1)].to_vec(),
                    read: read_adr(page, s, &within(s), false),
                }
            })
            .collect();
    }
    let range = page.trimmed(0..page.lines.len());
    let text = page.text(range.clone());
    if text.is_empty() && page.front.is_empty() {
        return Vec::new();
    }
    // The status may be in the front matter, which is no text: it belongs to the fingerprint.
    let front: String = ["status", "title"]
        .iter()
        .filter_map(|k| page.front.get(*k).map(|v| format!("{k}: {v}\n")))
        .collect();
    vec![Unit {
        label: DOCUMENT.into(),
        text: format!("{front}{text}"),
        range,
        around: Vec::new(),
        read: read_adr(page, all[0], &all[1..], true),
    }]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> Read {
        let kind = BlockKind::Bullet;
        read_item(&Item {
            around: Vec::new(),
            section: String::new(),
            kind,
            range: 0..1,
            text: text.into(),
        })
    }

    fn rule(r: &Read) -> &str {
        match r {
            Read::Nothing { rule, .. } => rule,
            Read::Decision { .. } => "decision",
            Read::Lesson { .. } => "lesson",
            Read::Folder { .. } => "folder",
            Read::About { .. } => "about",
        }
    }

    #[test]
    fn the_kind_follows_the_text() {
        for (text, want) in [
            ("Use SQLite because it needs no server.", "decision"),
            ("We keep one binary, so the install stays simple.", "decision"),
            (
                "**Storage**: files are never rewritten, to avoid lost edits.",
                "decision",
            ),
            ("When a test fails, read its log first.", "lesson"),
            ("Tests: if one is slow, you should mark it `slow`.", "lesson"),
            ("Run the formatter before a commit.", "lesson"),
            (
                "When you change the parser:\n\n- run the fuzz tests\n- update the grammar",
                "lesson",
            ),
            ("`src/api/`: the HTTP handlers", "folder"),
            ("Use four spaces.", "no_reason"),
            ("We use Rust.", "no_reason"),
            ("The build is slow because of the linker.", "no_choice"),
            ("When a request comes in, the router picks a handler.", "ambiguous"),
            ("The router has two tables.", "describes"),
            ("Proposed: use Redis because it is fast.", "not_accepted"),
            ("Use Redis because it is fast (rejected).", "not_accepted"),
            ("The API is stable since 2020.", "describes"),
            ("Call `run if x because y` often.", "no_reason"),
        ] {
            assert_eq!(rule(&read(text)), want, "{text}");
        }
    }

    #[test]
    fn a_condition_keeps_its_commas() {
        let Read::Lesson { when, text } = read("If you change a, b, or c, run the full suite. It takes a minute.")
        else {
            panic!()
        };
        assert_eq!(when, "If you change a, b, or c");
        assert_eq!(text, "Run the full suite. It takes a minute.");
        let Read::Lesson { when, text } = read("Never push when CI is red.") else {
            panic!()
        };
        assert_eq!(
            (when.as_str(), text.as_str()),
            ("when CI is red", "Never push when CI is red.")
        );
    }

    #[test]
    fn a_status_is_accepted_only_when_it_says_so() {
        let s = |t: &str| status(&t.lines().map(String::from).collect::<Vec<_>>());
        for t in [
            "Accepted",
            "✅ accepted on 2026-01-02",
            "Accepted\n\nSupersedes ADR 3",
            "Approved by the team",
        ] {
            assert_eq!(s(t), Status::Accepted, "{t}");
        }
        assert_eq!(s("Accepted, superseded by ADR 7"), Status::Not("superseded".into()));
        assert_eq!(s("Proposed"), Status::Not("proposed".into()));
        assert_eq!(s("\n"), Status::Missing);
        for t in [
            "Not accepted",
            "proposed | accepted | rejected",
            "Fine",
            "Accepted if the test passes",
        ] {
            assert!(matches!(s(t), Status::Unclear(_)), "{t}");
        }
    }

    #[test]
    fn titles_lose_their_numbers() {
        for (t, want) in [
            ("ADR-0007: Use X", "Use X"),
            ("ADR 7 - Use X", "Use X"),
            ("7. Use X", "Use X"),
            ("0007 Use X", "Use X"),
            ("Decision 2: Use X", "Use X"),
            ("3 replicas per shard", "3 replicas per shard"),
            ("Adrenaline", "Adrenaline"),
        ] {
            assert_eq!(clean_title(t), want);
        }
    }
}
