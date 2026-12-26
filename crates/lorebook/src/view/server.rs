//! The HTTP side of `lb view`: a few GET addresses on 127.0.0.1 and nothing else. A request
//! passes only when it names this very host, does not come from another site and, for the
//! memory itself, carries the key of the session in a header (which another site cannot set
//! without asking first, and is always refused). No path is ever read from the disk.

use std::collections::BTreeSet;
use std::io::{Read as _, Write as _};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use anyhow::Result;
use lorebook_core::{Error, Memories, Page, Reader, Selection, States, split_key};
use serde_json::{Value, json};

/// The header that carries the key.
const KEY_HEADER: &str = "x-lorebook-key";
/// The longest request head taken.
const HEAD_LIMIT: usize = 16 * 1024;
/// How long a browser may take to send a request.
const PATIENCE: Duration = Duration::from_secs(10);
/// Chunks of one search. The page says when there may be more.
const HITS: usize = 50;
/// Commits of one record, as `lb history` shows by default.
const COMMITS: usize = 20;

const PAGE: &str = include_str!("index.html");
const STYLE: &str = include_str!("style.css");
const SCRIPT: &str = include_str!("app.js");

/// Only the page's own files and requests to this address; no frame, no form, no base.
const POLICY: &str = "default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self'; \
    img-src data:; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

struct Session {
    reader: Mutex<Reader>,
    /// The folder of the project, for the title.
    name: String,
    /// Included memories that are not on this computer.
    missing: Vec<String>,
    key: String,
    /// What the opened browser has instead of the key, until it was exchanged for it.
    ticket: Mutex<Option<String>>,
    host: String,
}

/// Serves until the process ends.
pub fn serve(
    listener: TcpListener,
    reader: Reader,
    name: String,
    missing: Vec<String>,
    key: String,
    ticket: String,
) -> Result<()> {
    let session = Arc::new(Session {
        reader: Mutex::new(reader),
        name,
        missing,
        key,
        ticket: Mutex::new(Some(ticket)),
        host: listener.local_addr()?.to_string(),
    });
    loop {
        let stream = match listener.accept() {
            Ok((s, _)) => s,
            // One broken connection, or no file handle left for a moment.
            Err(_) => {
                std::thread::sleep(Duration::from_millis(20));
                continue;
            }
        };
        let session = Arc::clone(&session);
        // A browser keeps connections open that it has no use for yet, so each has a thread.
        let _ = std::thread::Builder::new().spawn(move || {
            let _ = talk(stream, &session);
        });
    }
}

struct Answer {
    status: u16,
    mime: &'static str,
    body: String,
}

impl Answer {
    fn file(mime: &'static str, body: &str) -> Answer {
        Answer {
            status: 200,
            mime,
            body: body.to_string(),
        }
    }

    fn json(status: u16, v: &Value) -> Answer {
        Answer {
            status,
            mime: "application/json",
            body: v.to_string(),
        }
    }

    fn no(status: u16, why: &str) -> Answer {
        Answer::json(status, &json!({ "error": why }))
    }
}

/// One request and its answer; the connection closes after it.
fn talk(mut stream: TcpStream, session: &Session) -> std::io::Result<()> {
    let a = match read_head(&mut stream)? {
        Some(head) => match Request::parse(&head) {
            Some(r) => session.answer(&r),
            None => Answer::no(400, "this request cannot be read"),
        },
        None => return Ok(()),
    };
    let reason = match a.status {
        200 => "OK",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        _ => "Internal Server Error",
    };
    let allow = if a.status == 405 { "Allow: GET\r\n" } else { "" };
    write!(
        stream,
        "HTTP/1.1 {} {reason}\r\nContent-Type: {}; charset=utf-8\r\nContent-Length: {}\r\n{allow}\
         Cache-Control: no-store\r\nContent-Security-Policy: {POLICY}\r\nX-Content-Type-Options: nosniff\r\n\
         X-Frame-Options: DENY\r\nReferrer-Policy: no-referrer\r\nX-DNS-Prefetch-Control: off\r\nCross-Origin-Resource-Policy: same-origin\r\n\
         Cross-Origin-Opener-Policy: same-origin\r\nConnection: close\r\n\r\n",
        a.status,
        a.mime,
        a.body.len()
    )?;
    stream.write_all(a.body.as_bytes())?;
    stream.shutdown(Shutdown::Write)?;
    // What is left of a refused request: closing over it would cut the answer off.
    stream.set_read_timeout(Some(Duration::from_millis(500)))?;
    let mut rest = [0u8; 4096];
    for _ in 0..64 {
        if !matches!(stream.read(&mut rest), Ok(n) if n > 0) {
            break;
        }
    }
    Ok(())
}

/// The request line and the headers; `None` when the other side sent no whole head.
fn read_head(stream: &mut TcpStream) -> std::io::Result<Option<Vec<u8>>> {
    let until = Instant::now() + PATIENCE;
    let mut head = Vec::new();
    let mut part = [0u8; 2048];
    loop {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Ok(None);
        }
        stream.set_read_timeout(Some(left))?;
        let n = stream.read(&mut part)?;
        if n == 0 {
            return Ok(None);
        }
        head.extend_from_slice(&part[..n]);
        if let Some(end) = head.windows(4).position(|w| w == b"\r\n\r\n") {
            head.truncate(end);
            return Ok(Some(head));
        }
        if head.len() > HEAD_LIMIT {
            // Not a head: the parser refuses it.
            return Ok(Some(Vec::new()));
        }
    }
}

struct Request {
    method: String,
    path: String,
    query: Vec<(String, String)>,
    /// Names in lower case.
    headers: Vec<(String, String)>,
}

impl Request {
    fn parse(head: &[u8]) -> Option<Request> {
        let text = std::str::from_utf8(head).ok()?;
        let mut lines = text.split("\r\n");
        let mut first = lines.next()?.split(' ');
        let (method, target, version) = (first.next()?, first.next()?, first.next()?);
        if first.next().is_some() || !version.starts_with("HTTP/1.") || !target.starts_with('/') {
            return None;
        }
        let mut headers = Vec::new();
        for l in lines {
            let (name, value) = l.split_once(':')?;
            headers.push((name.to_ascii_lowercase(), value.trim().to_string()));
        }
        let (path, query) = target.split_once('?').unwrap_or((target, ""));
        let mut pairs = Vec::new();
        for p in query.split('&').filter(|p| !p.is_empty()) {
            let (k, v) = p.split_once('=').unwrap_or((p, ""));
            pairs.push((unescape(k)?, unescape(v)?));
        }
        Some(Request {
            method: method.to_string(),
            path: path.to_string(),
            query: pairs,
            headers,
        })
    }

    /// A header that is there at most once; `Err` when it is repeated.
    fn header(&self, name: &str) -> Result<Option<&str>, ()> {
        let mut of = self.headers.iter().filter(|(n, _)| n == name);
        let first = of.next().map(|(_, v)| v.as_str());
        if of.next().is_some() { Err(()) } else { Ok(first) }
    }

    /// A parameter of the query; an empty one counts as missing.
    fn get(&self, name: &str) -> Option<&str> {
        let found = self.query.iter().find(|(n, _)| n == name);
        found.map(|(_, v)| v.as_str()).filter(|v| !v.is_empty())
    }
}

/// `%41` and `+` of a query as text.
fn unescape(s: &str) -> Option<String> {
    let mut out = Vec::with_capacity(s.len());
    let mut bytes = s.bytes();
    while let Some(b) = bytes.next() {
        out.push(match b {
            b'+' => b' ',
            b'%' => {
                let digit = |b: Option<u8>| (b? as char).to_digit(16);
                (digit(bytes.next())? * 16 + digit(bytes.next())?) as u8
            }
            b => b,
        });
    }
    String::from_utf8(out).ok()
}

/// Compares every byte, so the time says nothing about how much of the key was right.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0, |d, (x, y)| d | (x ^ y)) == 0
}

/// Why a request was not answered: a status and a sentence.
type Refused = (u16, String);

impl Session {
    fn reader(&self) -> MutexGuard<'_, Reader> {
        self.reader.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether this is the ticket; it is gone then.
    fn take_ticket(&self, given: &str) -> bool {
        let mut t = self.ticket.lock().unwrap_or_else(PoisonError::into_inner);
        t.take_if(|t| same(given, t)).is_some()
    }

    fn answer(&self, r: &Request) -> Answer {
        // A name that leads here (DNS rebinding) is not this address.
        if r.header("host") != Ok(Some(&self.host)) {
            return Answer::no(403, "this address answers only as itself");
        }
        let own = format!("http://{}", self.host);
        let from_here = r.header("origin").is_ok_and(|o| o.is_none_or(|o| o == own));
        // "none" is an address the person opened; browsers say it for no other request.
        let site = r.header("sec-fetch-site");
        if !from_here || !site.is_ok_and(|s| matches!(s, None | Some("same-origin" | "none"))) {
            return Answer::no(403, "requests of other sites are refused");
        }
        if r.method != "GET" {
            return Answer::no(405, "this memory is open for reading only");
        }
        match r.path.as_str() {
            "/" => Answer::file("text/html", PAGE),
            "/style.css" => Answer::file("text/css", STYLE),
            "/app.js" => Answer::file("text/javascript", SCRIPT),
            p => match p.strip_prefix("/api/") {
                Some(what) => {
                    let given = r.header(KEY_HEADER).ok().flatten().unwrap_or_default();
                    if what == "session" && self.take_ticket(given) {
                        return Answer::json(200, &json!({ "key": self.key }));
                    }
                    if !same(given, &self.key) {
                        return Answer::no(403, "the key of this session is missing or wrong");
                    }
                    self.api(what, r)
                        .map_or_else(|(status, why)| Answer::no(status, &why), |v| Answer::json(200, &v))
                }
                None => Answer::no(404, "nothing is at this address"),
            },
        }
    }

    fn api(&self, what: &str, r: &Request) -> Result<Value, Refused> {
        let memory = r.get("memory");
        let id = || r.get("id").ok_or((400, "say which record: id".to_string()));
        match what {
            "memory" => self.memory(),
            "records" => {
                let found = self.reader().list(&selection(r)?).map_err(refused)?;
                let rows: Vec<Value> = found
                    .iter()
                    .map(|l| {
                        let r = &l.record;
                        json!({
                            "memory": l.memory, "id": r.key, "kind": r.kind, "area": r.area, "state": r.state,
                            "replaced_by": r.replaced_by, "title": r.title, "at": r.at,
                        })
                    })
                    .collect();
                Ok(json!({ "records": rows }))
            }
            "search" => {
                let text = r.get("q").ok_or((400, "say what to search for: q".to_string()))?;
                let hits = self.reader().search(text, &selection(r)?, HITS).map_err(refused)?;
                Ok(json!({ "hits": hits, "limit": HITS }))
            }
            "record" => {
                let reader = self.reader();
                let page = reader.page(memory, id()?).map_err(refused)?;
                let mut answer = json!(page);
                answer["targets"] = json!(targets(&reader, &page).map_err(refused)?);
                Ok(answer)
            }
            "history" => {
                // git may take its time: the memory is free for other requests meanwhile.
                let trail = self.reader().trail(memory, id()?).map_err(refused)?;
                Ok(json!(trail.read(COMMITS)))
            }
            _ => Err((404, "nothing is at this address".into())),
        }
    }

    /// What the page needs first: the memories, their kinds and their areas.
    fn memory(&self) -> Result<Value, Refused> {
        let reader = self.reader();
        let every = Selection {
            states: States::Every,
            ..Selection::default()
        };
        let all = reader.list(&every).map_err(refused)?;
        let mut memories = Vec::new();
        for v in reader.volumes() {
            let of: Vec<_> = all.iter().filter(|l| l.memory == v.name).collect();
            let active = of.iter().filter(|l| States::Active.has(l.record.state)).count();
            memories.push(json!({ "name": v.name, "records": of.len(), "active": active }));
        }
        let kinds: BTreeSet<&str> = all.iter().map(|l| l.record.kind.as_str()).collect();
        Ok(json!({
            "project": self.name,
            "memories": memories,
            "missing": self.missing,
            "kinds": kinds,
            "areas": reader.areas().map_err(refused)?,
        }))
    }
}

/// The records that the short part and the text of a record name by key, as they are written there:
/// `KEY` is of the memory of the record, `name:KEY` of the memory that one includes as `name`. A
/// key that leads to no record is not in the list, so the page has nothing to open for it.
fn targets(reader: &Reader, page: &Page) -> lorebook_core::Result<Vec<Value>> {
    let volume = |name: Option<&str>| reader.volumes().iter().find(|v| v.name.as_deref() == name);
    let Some(own) = volume(page.memory.as_deref()) else {
        return Ok(Vec::new());
    };
    let folder = |dir: &Path| dir.canonicalize().ok();
    // An included memory may call the same memory by another name than this project does.
    let included = |name: &str| {
        let to = own.cfg.include.iter().find(|i| i.name == name)?;
        let to = folder(&own.dir.join(&to.path))?;
        reader.volumes().iter().find(|v| folder(&v.dir).as_ref() == Some(&to))
    };
    let r = &page.shown.record;
    let words: BTreeSet<&str> = [&r.short, &r.body]
        .into_iter()
        .flat_map(|t| t.split(|c: char| !c.is_alphanumeric() && !matches!(c, '-' | '_' | ':')))
        .map(|w| w.trim_matches(['-', '_', ':']))
        .collect();
    let mut out = Vec::new();
    for text in words {
        let (name, id) = split_key(text);
        let Some(v) = name.map_or(Some(own), included) else {
            continue;
        };
        if !v.cfg.kinds.values().any(|k| k.key_template().value_of(id).is_some()) {
            continue;
        }
        match v.store.record(id) {
            Ok(r) => out.push(json!({ "text": text, "memory": v.name, "id": id, "title": r.title })),
            Err(Error::NotFound(_)) => {}
            Err(e) => return Err(e),
        }
    }
    Ok(out)
}

fn refused(e: Error) -> Refused {
    let status = if matches!(e, Error::NotFound(_)) { 404 } else { 500 };
    (status, e.to_string())
}

/// What a list or a search is asked for. `in` missing is every memory, `this` the one without
/// a name, `include:NAME` an included one.
fn selection(r: &Request) -> Result<Selection, Refused> {
    let memories = match r.get("in") {
        None => Memories::Every,
        Some("this") => Memories::This,
        Some(n) => match n.strip_prefix("include:") {
            Some(n) => Memories::Named(n.to_string()),
            None => return Err((400, format!("«{n}» is no memory: this or include:NAME"))),
        },
    };
    let states = match r.get("state") {
        None | Some("active") => States::Active,
        Some("replaced") => States::Replaced,
        Some("all") => States::Every,
        Some(s) => return Err((400, format!("«{s}» is no state: active, replaced or all"))),
    };
    Ok(Selection {
        memories,
        kind: r.get("kind").map(String::from),
        areas: r.get("area").map(String::from).into_iter().collect(),
        states,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_is_read_strictly() {
        let read = |s: &str| Request::parse(s.as_bytes());
        let r = read("GET /api/search?q=%D0%B4%D0%B0+a%26b&kind= HTTP/1.1\r\nHost: x\r\nX-A:  b ").unwrap();
        assert_eq!(
            (r.path.as_str(), r.get("q"), r.get("kind")),
            ("/api/search", Some("да a&b"), None)
        );
        assert_eq!(r.header("x-a"), Ok(Some("b")));
        assert_eq!(r.header("x-b"), Ok(None));
        for bad in [
            "",
            "GET /",
            "GET http://127.0.0.1/ HTTP/1.1",
            "GET / HTTP/2",
            "GET / x HTTP/1.1",
            "GET /?q=%zz HTTP/1.1",
            "GET /?q=%ff HTTP/1.1",
            "GET / HTTP/1.1\r\nno colon",
        ] {
            assert!(read(bad).is_none(), "{bad}");
        }
        let twice = read("GET / HTTP/1.1\r\nHost: a\r\nhost: b").unwrap();
        assert_eq!(twice.header("host"), Err(()));
    }
}
