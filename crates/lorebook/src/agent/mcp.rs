//! `lb mcp`: this memory as MCP tools over stdin and stdout, one JSON-RPC message a line. The
//! client starts it and closes stdin at the end of the session; then it ends. It listens
//! nowhere, and only the protocol goes to stdout.
//!
//! Every call opens the memory anew, as a command does, so it sees what git or another
//! process changed. The answers are those of the commands: text to read, and the JSON of
//! `--json` as `structuredContent`. A tool that is refused says so in its result (`isError`)
//! with the exit code of the command; an unknown method or tool is an error of the protocol.

use std::io::{BufRead as _, Write as _};
use std::path::Path;

use anyhow::{Result, bail};
use lorebook_core::{
    Ask, Checkout, Config, DEFAULT_BUDGET, DEFAULT_DECISIONS, Edit, New, Selection, States, Store, Volume,
};
use serde_json::{Map, Value, json};

use crate::cmd;
use crate::ctx::{Ctx, included, locate, missing_notes, open, repo_relative, start, with_includes};
use crate::fail::{self, Fail};
use crate::out::hit_list;

/// The versions of the protocol this server speaks, the newest first.
const PROTOCOLS: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

const INSTRUCTIONS: &str = "The memory of this project: decisions with their reasons, specs of its areas, plans. \
Nothing comes by itself: call `context` with the files you will change before you change them, and `search` before you \
change behaviour. Record a choice somebody could later ask \"why?\" about with `add`; change a record with `edit` on \
the version `show` gave you.";

const PARSE: i64 = -32700;
const INVALID: i64 = -32600;
const NO_METHOD: i64 = -32601;
const BAD_PARAMS: i64 = -32602;

type Answer = std::result::Result<Value, (i64, String)>;

pub fn run(dir: Option<&Path>) -> Result<()> {
    let mut input = std::io::stdin().lock();
    let mut line = Vec::new();
    loop {
        line.clear();
        if input.read_until(b'\n', &mut line)? == 0 {
            return Ok(());
        }
        if line.iter().all(u8::is_ascii_whitespace) {
            continue;
        }
        let answer = match serde_json::from_slice::<Value>(&line) {
            Err(e) => Some(failure(Value::Null, PARSE, format!("not JSON: {e}"))),
            Ok(Value::Array(all)) if !all.is_empty() => {
                let answers: Vec<Value> = all.iter().filter_map(|m| message(dir, m)).collect();
                (!answers.is_empty()).then_some(Value::Array(answers))
            }
            Ok(m) => message(dir, &m),
        };
        if let Some(a) = answer {
            // The client may be gone: that is the end of the session, not a failure.
            let mut out = std::io::stdout().lock();
            if writeln!(out, "{a}").and_then(|()| out.flush()).is_err() {
                return Ok(());
            }
        }
    }
}

fn failure(id: Value, code: i64, message: String) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

/// Answers one message; a notification and an answer of the client have none.
fn message(dir: Option<&Path>, m: &Value) -> Option<Value> {
    let id = m.get("id").cloned();
    let known_id = matches!(id, None | Some(Value::String(_) | Value::Number(_)));
    let method = m.get("method").and_then(Value::as_str);
    if m.get("jsonrpc").and_then(Value::as_str) != Some("2.0") || !known_id {
        return Some(failure(Value::Null, INVALID, "not a JSON-RPC 2.0 message".into()));
    }
    let Some(method) = method else {
        if m.get("result").is_some() || m.get("error").is_some() {
            return None;
        }
        return Some(failure(
            id.unwrap_or_default(),
            INVALID,
            "a message without a method".into(),
        ));
    };
    let id = id?;
    let none = json!({});
    let params = m.get("params").unwrap_or(&none);
    Some(match request(dir, method, params) {
        Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
        Err((code, message)) => failure(id, code, message),
    })
}

fn request(dir: Option<&Path>, method: &str, params: &Value) -> Answer {
    match method {
        "initialize" => {
            let asked = params.get("protocolVersion").and_then(Value::as_str);
            let version = PROTOCOLS
                .into_iter()
                .find(|p| Some(*p) == asked)
                .unwrap_or(PROTOCOLS[0]);
            Ok(json!({
                "protocolVersion": version,
                "capabilities": { "tools": {} },
                "serverInfo": { "name": "lorebook", "version": env!("CARGO_PKG_VERSION") },
                "instructions": INSTRUCTIONS,
            }))
        }
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({ "tools": tools() })),
        "tools/call" => {
            let name = params.get("name").and_then(Value::as_str);
            let name = name.ok_or((BAD_PARAMS, "tools/call needs the name of a tool".to_string()))?;
            let all = tools();
            let tool = all.iter().find(|t| t["name"] == name);
            let tool = tool.ok_or((BAD_PARAMS, format!("no tool named {name}")))?;
            let args = match params.get("arguments") {
                None | Some(Value::Null) => Map::new(),
                Some(Value::Object(o)) => o.clone(),
                Some(_) => return Err((BAD_PARAMS, "arguments must be an object".into())),
            };
            let mut notes = Vec::new();
            let (mut json, mut text, failed) = match call(dir, name, tool, Args(args), &mut notes) {
                Ok((json, text)) => (json, text, false),
                Err(e) => (fail::json(&e), format!("{e:#}"), true),
            };
            // A command says these to stderr, which no model reads.
            if !notes.is_empty() {
                for n in &notes {
                    text = format!("{}\nnote: {n}", text.trim_end());
                }
                json["notes"] = json!(notes);
            }
            Ok(json!({
                "content": [{ "type": "text", "text": text }], "structuredContent": json, "isError": failed,
            }))
        }
        _ => Err((NO_METHOD, format!("no method {method}"))),
    }
}

fn tools() -> Vec<Value> {
    let text = |d: &str| json!({ "type": "string", "description": d });
    let list = |d: &str| json!({ "type": "array", "items": { "type": "string" }, "description": d });
    let number = |d: &str| json!({ "type": "integer", "minimum": 0, "description": d });
    let flag = |d: &str| json!({ "type": "boolean", "description": d });
    let tool = |name: &str, about: &str, reads: bool, required: &[&str], properties: Value| {
        json!({
            "name": name,
            "description": about,
            "inputSchema": {
                "type": "object", "properties": properties, "required": required, "additionalProperties": false,
            },
            "annotations": { "readOnlyHint": reads, "destructiveHint": false, "openWorldHint": false },
        })
    };
    vec![
        tool(
            "context",
            "What to know before you change files: the mandatory rules of their areas, then the closest parts of specs, \
             decisions and what the query finds, inside a token budget. Call it before the first edit.",
            true,
            &[],
            json!({
                "paths": list("the files or folders you will change, relative to the folder of the project or absolute"),
                "query": text("the topic of the work"),
                "areas": list("keys of areas"),
                "budget": number(&format!("tokens of the whole text, {DEFAULT_BUDGET} by default")),
                "decisions": number(&format!("at most this many decisions, {DEFAULT_DECISIONS} by default")),
            }),
        ),
        tool(
            "search",
            "Search the memory by words, in English or in Russian. Gives parts of records with their addresses (KEY#n).",
            true,
            &["query"],
            json!({
                "query": text("the words to look for"),
                "kind": text("only this kind: decision, spec, logic, map, plan, doc"),
                "areas": list("only these areas"),
                "all": flag("replaced records too"),
                "limit": number("at most this many parts, 8 by default"),
            }),
        ),
        tool(
            "show",
            "Read one record (d-0001, spec-core) with its version and links, or one part of it (d-0001#2).",
            true,
            &["target"],
            json!({ "target": text("KEY or KEY#n; name:KEY in an included memory"), "full": flag("the whole text of the record") }),
        ),
        tool(
            "add",
            "Record a decision or another record. The first paragraph has to stand alone: say what was decided, then why.",
            false,
            &["title", "text"],
            json!({
                "title": text("what was decided"),
                "text": text("the body, as Markdown"),
                "area": text("the key of its area"),
                "kind": text("decision by default; spec, logic, map, plan, doc"),
                "short": text("the short part, when the first paragraph cannot stand alone"),
                "slug": text("the name in the key, for kinds without numbers"),
                "replaces": list("keys of the records this one replaces"),
                "why": list("keys of the records that are the reason"),
                "refs": list("files, folders or masks of the code it is about"),
            }),
        ),
        tool(
            "edit",
            "Change a record on the version you read. A version that is no longer the current one is refused: show it again.",
            false,
            &["key", "base"],
            json!({
                "key": text("the key of the record"),
                "base": text("the version show gave you"),
                "title": text("a new title"),
                "text": text("the whole new body"),
                "short": text("a new short part"),
                "area": text("another area"),
                "why": list("the whole new list of reasons"),
                "refs": list("the whole new list of files"),
            }),
        ),
    ]
}

/// The arguments of a call, checked as they are taken.
struct Args(Map<String, Value>);

impl Args {
    /// Whether every argument is one of the tool and none is missing.
    fn check(&self, schema: &Value) -> Result<()> {
        if let Some(k) = self.0.keys().find(|k| schema["properties"].get(k.as_str()).is_none()) {
            bail!(Fail::new(2, format!("no argument named {k}")));
        }
        let required = schema["required"].as_array().into_iter().flatten();
        for k in required.filter_map(Value::as_str) {
            if self.0.get(k).is_none_or(Value::is_null) {
                bail!(Fail::new(2, format!("the argument {k} is missing")));
            }
        }
        Ok(())
    }

    /// Takes an argument; null is one that is not given.
    fn take<T>(&mut self, key: &str, what: &str, read: impl Fn(&Value) -> Option<T>) -> Result<Option<T>> {
        match self.0.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(v) => match read(v) {
                Some(x) => Ok(Some(x)),
                None => bail!(Fail::new(2, format!("the argument {key} must be {what}"))),
            },
        }
    }

    fn text(&mut self, key: &str) -> Result<Option<String>> {
        self.take(key, "a text", |v| v.as_str().map(String::from))
    }

    fn body(&mut self) -> Result<Option<String>> {
        // As the command reads a body.
        Ok(self.text("text")?.map(|t| t.trim_matches('\n').trim_end().to_string()))
    }

    fn list(&mut self, key: &str) -> Result<Option<Vec<String>>> {
        self.take(key, "a list of texts", |v| {
            v.as_array()?.iter().map(|x| x.as_str().map(String::from)).collect()
        })
    }

    fn number(&mut self, key: &str) -> Result<usize> {
        let n = self.take(key, "a whole number", |v| usize::try_from(v.as_u64()?).ok())?;
        Ok(n.unwrap_or(0))
    }

    fn flag(&mut self, key: &str) -> Result<bool> {
        Ok(self.take(key, "true or false", Value::as_bool)?.unwrap_or(false))
    }
}

/// Refuses keys of an included memory: they are written where they live.
fn own<'a>(keys: impl IntoIterator<Item = &'a String>) -> Result<()> {
    if let Some(k) = keys.into_iter().find(|k| k.contains(':')) {
        bail!(Fail::new(
            6,
            format!("{k} belongs to another repository: write it with lb -C <its folder>")
        ));
    }
    Ok(())
}

/// The included memories; those that are skipped are named in the notes.
fn others(c: &Ctx, notes: &mut Vec<String>) -> Result<Vec<Volume>> {
    let (found, missing) = included(&c.repo, &c.cfg)?;
    notes.extend(missing_notes(&c.repo, &c.cfg, &missing));
    Ok(found)
}

fn call(dir: Option<&Path>, name: &str, tool: &Value, mut a: Args, notes: &mut Vec<String>) -> Result<(Value, String)> {
    a.check(&tool["inputSchema"])?;
    match name {
        "context" => {
            let (paths, areas) = (
                a.list("paths")?.unwrap_or_default(),
                a.list("areas")?.unwrap_or_default(),
            );
            let c = open(dir)?;
            let cwd = start(dir)?;
            let outside = |p: &String| Fail::new(2, format!("{p} is outside {}", c.repo.display()));
            let paths = paths
                .iter()
                .map(|p| repo_relative(&c.repo, &cwd, Path::new(p)).ok_or_else(|| outside(p)))
                .collect::<std::result::Result<_, _>>()?;
            let ask = Ask {
                paths,
                areas,
                query: a.text("query")?,
                budget: a.number("budget")?,
                decisions: a.number("decisions")?,
                ..Ask::default()
            };
            let volumes = others(&c, notes)?;
            let others: Vec<(&str, &Store)> = volumes
                .iter()
                .filter_map(|v| Some((v.name.as_deref()?, &v.store)))
                .collect();
            let folder = repo_relative(&c.repo, &cwd, Path::new(".")).unwrap_or_default();
            let co = Checkout::open(&c.repo, &c.cfg);
            let ctx = c.store.context_from(&ask, &others, Some(&co), &folder)?;
            Ok((json!(ctx), ctx.render()))
        }
        "search" => {
            let query = a.text("query")?.unwrap_or_default();
            let s = Selection {
                kind: a.text("kind")?,
                areas: a.list("areas")?.unwrap_or_default(),
                states: if a.flag("all")? { States::Every } else { States::Active },
                ..Selection::default()
            };
            let limit = a.number("limit")?;
            let c = open(dir)?;
            let volumes = others(&c, notes)?;
            let found = with_includes(c, volumes).search(&query, &s, limit)?;
            let hits: Vec<_> = found.into_iter().map(|f| f.hit).collect();
            Ok((json!({ "hits": hits }), hit_list(&hits)))
        }
        "show" => {
            let (target, full) = (a.text("target")?.unwrap_or_default(), a.flag("full")?);
            let c = open(dir)?;
            let volumes = others(&c, notes)?;
            cmd::show(&with_includes(c, volumes), &target, full)
        }
        "add" => {
            let new = New {
                kind: a.text("kind")?.unwrap_or_else(|| "decision".into()),
                area: a.text("area")?,
                title: a.text("title")?.unwrap_or_default(),
                short: a.text("short")?.unwrap_or_default(),
                body: a.body()?.unwrap_or_default(),
                slug: a.text("slug")?,
                replaces: a.list("replaces")?.unwrap_or_default(),
                why: a.list("why")?.unwrap_or_default(),
                refs: a.list("refs")?.unwrap_or_default(),
                author: "agent".into(),
                at: cmd::today(),
                ..New::default()
            };
            cmd::writable_cfg(&config(dir)?)?;
            own(new.replaces.iter().chain(&new.why))?;
            written(cmd::save_new(dir, &mut open(dir)?, new, None)?)
        }
        "edit" => {
            let (key, base) = (a.text("key")?.unwrap_or_default(), a.text("base")?.unwrap_or_default());
            let edit = Edit {
                title: a.text("title")?,
                short: a.text("short")?,
                body: a.body()?,
                area: a.text("area")?,
                why: a.list("why")?,
                refs: a.list("refs")?,
                author: "agent".into(),
                at: cmd::today(),
                ..Edit::default()
            };
            cmd::writable_cfg(&config(dir)?)?;
            own([&key].into_iter().chain(edit.why.iter().flatten()))?;
            written(cmd::save_edit(&mut open(dir)?, &key, &base, edit, None)?)
        }
        _ => bail!(Fail::new(2, format!("no tool named {name}"))),
    }
}

/// Who may write is asked before the store is opened.
fn config(dir: Option<&Path>) -> Result<Config> {
    Ok(locate(dir)?.cfg)
}

fn written(d: cmd::Done) -> Result<(Value, String)> {
    let notes: String = d.notes.iter().map(|n| format!("\nnote: {n}")).collect();
    Ok((d.json, d.text + &notes))
}
