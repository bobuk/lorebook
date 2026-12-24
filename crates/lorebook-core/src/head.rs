//! The file format of the export (decision 18): a fenced TOML head, a blank line, the body,
//! one final newline. Writing is by hand in a fixed key order, so the export is the same to
//! the byte every time. Reading also takes cm's export (decision 20): a Unix-time `at`,
//! a version that is not a hash, lesson cue fields (kept in `extra`).

use crate::Result;
use crate::date::{at_of_unix, is_at};
use crate::error::file_err;
use crate::model::{Area, Record, State};

const OPEN: &str = "```toml\n";

/// A TOML basic string.
fn q(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => out.push_str(&format!("\\u{:04X}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn list(items: &[String]) -> String {
    let items: Vec<String> = items.iter().map(|k| q(k)).collect();
    format!("[{}]", items.join(", "))
}

fn value(v: &toml::Value) -> String {
    match v {
        toml::Value::String(s) => q(s),
        toml::Value::Array(a) => {
            let items: Vec<String> = a.iter().map(value).collect();
            format!("[{}]", items.join(", "))
        }
        other => other.to_string(),
    }
}

fn file(head: &[String], body: &str) -> String {
    let mut out = format!("{OPEN}{}\n```\n", head.join("\n"));
    if !body.is_empty() {
        out.push('\n');
        out.push_str(body);
        out.push('\n');
    }
    out
}

/// The file of a record.
pub fn write_record(r: &Record) -> String {
    let mut h = vec![format!("key = {}", q(&r.key)), format!("kind = {}", q(&r.kind))];
    if let Some(n) = r.number {
        h.push(format!("number = {n}"));
    }
    if let Some(area) = &r.area {
        h.push(format!("area = {}", q(area)));
    }
    h.push(format!("state = {}", q(r.state.as_str())));
    h.push(format!("version = {}", q(&r.version)));
    h.push(format!("seq = {}", r.seq));
    if let Some(base) = &r.base {
        h.push(format!("base = {}", q(base)));
    }
    h.push(format!("author = {}", q(&r.author)));
    h.push(format!("human = {}", r.human));
    h.push(format!("adr = {}", r.adr));
    h.push(format!("title = {}", q(&r.title)));
    if !r.short.is_empty() {
        h.push(format!("short = {}", q(&r.short)));
    }
    if !r.replaces.is_empty() {
        h.push(format!("replaces = {}", list(&r.replaces)));
    }
    if let Some(by) = &r.replaced_by {
        h.push(format!("replaced_by = {}", q(by)));
    }
    for (name, items) in [("why", &r.why), ("refs", &r.refs)] {
        if !items.is_empty() {
            h.push(format!("{name} = {}", list(items)));
        }
    }
    for (k, v) in &r.extra {
        h.push(format!("{k} = {}", value(v)));
    }
    h.push(format!("at = {}", r.at));
    file(&h, &r.body)
}

/// The file of an area.
pub fn write_area(a: &Area) -> String {
    let mut h = vec![
        format!("key = {}", q(&a.key)),
        format!("title = {}", q(&a.title)),
        format!("position = {}", a.position),
    ];
    if let Some(p) = &a.parent {
        h.push(format!("parent = {}", q(p)));
    }
    if !a.paths.is_empty() {
        h.push(format!("paths = {}", list(&a.paths)));
    }
    file(&h, &a.about)
}

/// The head and the body of a file.
fn split<'a>(path: &str, text: &'a str) -> Result<(toml::Table, &'a str)> {
    let rest = text
        .strip_prefix(OPEN)
        .ok_or_else(|| file_err(path, "does not start with a ```toml head"))?;
    let (head, after) = if let Some(i) = rest.find("\n```\n") {
        (&rest[..i], &rest[i + 5..])
    } else if let Some(head) = rest.strip_suffix("\n```") {
        (head, "")
    } else {
        return Err(file_err(path, "the ```toml head is not closed"));
    };
    let table: toml::Table = toml::from_str(head).map_err(|e| file_err(path, format!("head: {e}")))?;
    let body = after.strip_prefix('\n').unwrap_or(after);
    let body = body.strip_suffix('\n').unwrap_or(body);
    Ok((table, body))
}

struct Head<'a> {
    path: &'a str,
    t: toml::Table,
}

impl Head<'_> {
    fn string(&mut self, k: &str) -> Result<Option<String>> {
        match self.t.remove(k) {
            None => Ok(None),
            Some(toml::Value::String(s)) => Ok(Some(s)),
            Some(_) => Err(file_err(self.path, format!("{k} is not a string"))),
        }
    }
    fn need(&mut self, k: &str) -> Result<String> {
        self.string(k)?
            .ok_or_else(|| file_err(self.path, format!("the head has no {k}")))
    }
    fn int(&mut self, k: &str) -> Result<Option<i64>> {
        match self.t.remove(k) {
            None => Ok(None),
            Some(toml::Value::Integer(n)) => Ok(Some(n)),
            Some(_) => Err(file_err(self.path, format!("{k} is not a number"))),
        }
    }
    fn bool(&mut self, k: &str) -> Result<bool> {
        match self.t.remove(k) {
            None => Ok(false),
            Some(toml::Value::Boolean(b)) => Ok(b),
            Some(_) => Err(file_err(self.path, format!("{k} is not true or false"))),
        }
    }
    fn list(&mut self, k: &str) -> Result<Vec<String>> {
        match self.t.remove(k) {
            None => Ok(Vec::new()),
            Some(toml::Value::Array(a)) => a
                .into_iter()
                .map(|v| match v {
                    toml::Value::String(s) => Ok(s),
                    _ => Err(file_err(self.path, format!("{k} is not a list of strings"))),
                })
                .collect(),
            Some(_) => Err(file_err(self.path, format!("{k} is not a list"))),
        }
    }
    fn date(&mut self, k: &str) -> Result<String> {
        let s = match self.t.remove(k) {
            Some(toml::Value::Datetime(d)) => match (d.date, d.time) {
                (Some(date), None) => date.to_string(),
                (Some(date), Some(t)) if matches!(d.offset, Some(toml::value::Offset::Z)) => {
                    format!("{date}T{:02}:{:02}:{:02}Z", t.hour, t.minute, t.second.unwrap_or(0))
                }
                (Some(_), Some(_)) => {
                    return Err(file_err(self.path, format!("{k}: a time must be UTC, with Z")));
                }
                (None, _) => return Err(file_err(self.path, format!("{k} has no date"))),
            },
            // cm's export kept Unix times: the time is kept too.
            Some(toml::Value::Integer(n)) => at_of_unix(n),
            Some(toml::Value::String(s)) => s,
            None => return Err(file_err(self.path, format!("the head has no {k}"))),
            Some(_) => return Err(file_err(self.path, format!("{k} is not a date"))),
        };
        if !is_at(&s) {
            return Err(file_err(
                self.path,
                format!("{k} = {s} is not a YYYY-MM-DD date or a YYYY-MM-DDTHH:MM:SSZ time"),
            ));
        }
        Ok(s)
    }
}

/// Reads the file of a record. A missing version is computed; a missing seq is 1.
pub fn read_record(path: &str, text: &str) -> Result<Record> {
    let (t, body) = split(path, text)?;
    let mut h = Head { path, t };
    let state = h.need("state")?;
    let mut r = Record {
        key: h.need("key")?,
        kind: h.need("kind")?,
        number: h.int("number")?,
        area: h.string("area")?,
        state: State::parse(&state)
            .filter(|s| matches!(s, State::Active | State::Replaced))
            .ok_or_else(|| file_err(path, format!("state «{state}» is not one an export holds")))?,
        version: h.string("version")?.unwrap_or_default(),
        seq: h.int("seq")?.unwrap_or(1),
        base: h.string("base")?,
        author: h.string("author")?.unwrap_or_else(|| "unknown".into()),
        human: h.bool("human")?,
        adr: h.bool("adr")?,
        title: h.need("title")?,
        short: h.string("short")?.unwrap_or_default(),
        replaces: h.list("replaces")?,
        replaced_by: h.string("replaced_by")?,
        why: h.list("why")?,
        refs: h.list("refs")?,
        at: h.date("at")?,
        body: body.to_string(),
        extra: toml::Table::new(),
    };
    r.extra = std::mem::take(&mut h.t);
    if r.version.is_empty() {
        r.version = r.content_version();
    }
    Ok(r)
}

/// Reads the file of an area.
pub fn read_area(path: &str, text: &str) -> Result<Area> {
    let (t, body) = split(path, text)?;
    let mut h = Head { path, t };
    let a = Area {
        key: h.need("key")?,
        title: h.need("title")?,
        position: h.int("position")?.unwrap_or(0),
        parent: h.string("parent")?,
        paths: h.list("paths")?,
        about: body.to_string(),
    };
    if let Some(k) = h.t.keys().next() {
        return Err(file_err(path, format!("unknown head field {k}")));
    }
    Ok(a)
}

/// The refs of a record file or the paths of an area file, as written; empty for a file
/// that cannot be read.
pub(crate) fn written_links(text: &str) -> Vec<String> {
    let Some(rest) = text.strip_prefix(OPEN) else {
        return Vec::new();
    };
    let head = rest.find("\n```").map_or(rest, |i| &rest[..i]);
    let named = |l: &str| l.starts_with("refs") || l.starts_with("paths");
    if !head.lines().any(named) {
        return Vec::new();
    }
    // lb writes a list in one line; another writer may not.
    let of = |t: toml::Table| {
        let list = t.get("refs").or_else(|| t.get("paths"))?.as_array()?;
        Some(list.iter().filter_map(|v| v.as_str().map(String::from)).collect())
    };
    let line = head.lines().find(|l| named(l)).unwrap_or("");
    toml::from_str(line)
        .or_else(|_| toml::from_str(head))
        .ok()
        .and_then(of)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn record() -> Record {
        let mut r = Record {
            key: "d-0001".into(),
            kind: "decision".into(),
            number: Some(1),
            area: Some("product".into()),
            state: State::Active,
            version: String::new(),
            seq: 1,
            base: None,
            author: "agent".into(),
            human: false,
            adr: true,
            title: "A \"quoted\" title".into(),
            short: String::new(),
            replaces: vec![],
            replaced_by: None,
            why: vec![],
            refs: vec!["src/lib.rs".into()],
            at: "2026-12-15".into(),
            body: "First paragraph.\n\n# More\n\nText.".into(),
            extra: toml::Table::new(),
        };
        r.version = r.content_version();
        r
    }

    #[test]
    fn a_record_reads_back_the_same() {
        let r = record();
        let text = write_record(&r);
        assert!(text.starts_with("```toml\nkey = \"d-0001\"\n"));
        assert_eq!(read_record("x", &text).unwrap(), r);
        assert_eq!(r.short_text(), "First paragraph.");
    }

    #[test]
    fn cm_heads_are_read() {
        let text = "```toml\nkey = \"lesson-1\"\nkind = \"lesson\"\narea = \"train\"\nversion = \"l-lesson-1-1\"\nstate = \"replaced\"\nseq = 1\nauthor = \"person\"\nhuman = false\nadr = false\ntitle = \"T\"\ncue_text = \"C\"\nshort = \"S\"\nat = 1795784400\n```\n\nBody.\n";
        let r = read_record("x", text).unwrap();
        assert_eq!(r.at, "2026-11-27T13:00:00Z");
        assert_eq!(r.extra.get("cue_text").and_then(|v| v.as_str()), Some("C"));
        assert_eq!(r.version, "l-lesson-1-1");
    }

    #[test]
    fn an_area_reads_back_the_same() {
        let a = Area {
            key: "format".into(),
            title: "Record format".into(),
            position: 2,
            parent: None,
            paths: vec!["crates/**".into()],
            about: "Files.".into(),
        };
        assert_eq!(read_area("x", &write_area(&a)).unwrap(), a);
    }

    proptest! {
        #[test]
        fn any_record_reads_back_the_same(
            title in "[^\u{0}]{1,40}",
            short in "[^\u{0}]{0,40}",
            body in "[a-z#\\- \n]{0,80}",
            refs in proptest::collection::vec("[a-z/.]{1,12}", 0..3),
        ) {
            let mut r = record();
            r.title = title;
            r.short = short;
            r.body = body.trim_matches('\n').to_string();
            r.refs = refs;
            r.version = r.content_version();
            let text = write_record(&r);
            let back = read_record("x", &text).unwrap();
            prop_assert_eq!(&back, &r);
            prop_assert_eq!(write_record(&back), text);
        }
    }
}
