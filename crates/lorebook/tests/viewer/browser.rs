//! A real headless browser, driven over its debugging pipe (`--remote-debugging-pipe`: JSON
//! with a zero byte after each message, on file 3 in and 4 out). No package is needed for it.

use std::io::{BufRead as _, BufReader, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex, mpsc};

use serde_json::{Value, json};

use crate::viewer::{Place, SOON, until};

const SETUP: &str = "\
no browser for the viewer tests. They need Chrome or Chromium, and do not pass without one:
  Debian, Ubuntu   sudo apt install chromium      macOS   brew install --cask google-chrome
  or anywhere      npx playwright install --with-deps chromium-headless-shell
Another place: LB_TEST_BROWSER=/path/to/chrome cargo test -p lorebook --test view_browser";

/// The browser of this computer: LB_TEST_BROWSER, one on PATH, an application of macOS, or
/// one that Playwright downloaded.
fn find() -> PathBuf {
    if let Some(p) = std::env::var_os("LB_TEST_BROWSER") {
        let p = PathBuf::from(p);
        assert!(p.is_file(), "LB_TEST_BROWSER is not a file: {}\n{SETUP}", p.display());
        return p;
    }
    let path = std::env::var_os("PATH").unwrap_or_default();
    let mut all: Vec<PathBuf> = [
        "google-chrome",
        "google-chrome-stable",
        "chromium",
        "chromium-browser",
        "chrome-headless-shell",
    ]
    .iter()
    .flat_map(|n| std::env::split_paths(&path).map(move |d| d.join(n)))
    .collect();
    for app in ["Google Chrome", "Chromium"] {
        all.push(format!("/Applications/{app}.app/Contents/MacOS/{app}").into());
    }
    let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
    for cache in [".cache/ms-playwright", "Library/Caches/ms-playwright"] {
        // ms-playwright/chromium_headless_shell-1234/chrome-headless-shell-linux64/chrome-headless-shell
        let under = |d: &Path| -> Vec<PathBuf> {
            let of = std::fs::read_dir(d).into_iter().flatten().flatten();
            let mut of: Vec<PathBuf> = of.map(|e| e.path()).collect();
            of.sort();
            of.reverse();
            of
        };
        for dir in under(&home.join(cache)) {
            if dir
                .file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with("chromium"))
            {
                let of = under(&dir);
                all.extend(of.iter().map(|d| d.join("chrome-headless-shell")));
                all.extend(of.iter().map(|d| d.join("chrome")));
            }
        }
    }
    all.into_iter()
        .find(|p| p.is_file())
        .unwrap_or_else(|| panic!("{SETUP}"))
}

/// One page of a browser with an empty profile.
pub struct Page {
    child: Child,
    to: ChildStdin,
    answers: mpsc::Receiver<Value>,
    events: Arc<Mutex<Vec<Value>>>,
    session: String,
    next: u64,
}

impl Page {
    pub fn new(p: &Place) -> Page {
        let program = find();
        let profile = p.path("profile");
        // The shell only moves the two pipes to the files 3 and 4 and becomes the browser.
        let mut child = Command::new("sh")
            .args(["-c", "exec \"$@\" 3<&0 4>&1 </dev/null >/dev/null 2>&1", "sh"])
            .arg(&program)
            .arg(format!("--user-data-dir={}", profile.display()))
            .args([
                "--headless",
                "--remote-debugging-pipe",
                "--no-sandbox",
                "--disable-gpu",
                "--disable-dev-shm-usage",
                "--no-first-run",
                "--no-default-browser-check",
                "--disable-background-networking",
                "--disable-component-update",
                "--disable-default-apps",
                "--disable-extensions",
                "--disable-sync",
                "--hide-scrollbars",
                // With a HOME of its own Chrome on macOS would wait for a keychain that is not there.
                "--use-mock-keychain",
                "--password-store=basic",
                "--force-device-scale-factor=1",
                "about:blank",
            ])
            .env("HOME", p.path("home"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let to = child.stdin.take().unwrap();
        let mut from = BufReader::new(child.stdout.take().unwrap());
        let events = Arc::new(Mutex::new(Vec::new()));
        let (tell, answers) = mpsc::channel();
        let seen = Arc::clone(&events);
        std::thread::spawn(move || {
            let mut m = Vec::new();
            while matches!(from.read_until(0, &mut m), Ok(n) if n > 0) {
                m.pop();
                if let Ok(v) = serde_json::from_slice::<Value>(&m) {
                    if v["id"].is_null() {
                        seen.lock().unwrap().push(v);
                    } else {
                        let _ = tell.send(v);
                    }
                }
                m.clear();
            }
        });
        let mut page = Page {
            child,
            to,
            answers,
            events,
            session: String::new(),
            next: 1,
        };
        let target = page.call("Target.createTarget", json!({ "url": "about:blank" }));
        let at = json!({ "targetId": target["targetId"], "flatten": true });
        page.session = page.call("Target.attachToTarget", at)["sessionId"]
            .as_str()
            .unwrap()
            .into();
        for domain in ["Page", "Runtime", "Network", "Log"] {
            page.call(&format!("{domain}.enable"), json!({}));
        }
        page
    }

    fn call(&mut self, method: &str, params: Value) -> Value {
        self.ask(method, params).unwrap_or_else(|e| panic!("{method}: {e}"))
    }

    /// What the browser answers, or the error it gives.
    fn ask(&mut self, method: &str, params: Value) -> Result<Value, Value> {
        let id = self.next;
        self.next += 1;
        let mut m = json!({ "id": id, "method": method, "params": params });
        if !self.session.is_empty() {
            m["sessionId"] = json!(self.session);
        }
        let sent = write!(self.to, "{m}\0").and_then(|()| self.to.flush());
        assert!(sent.is_ok(), "the browser {} ended at once\n{SETUP}", find().display());
        loop {
            let Ok(a) = self.answers.recv_timeout(SOON) else {
                panic!("the browser {} does not answer {method}\n{SETUP}", find().display());
            };
            if a["id"] == id {
                return if a["error"].is_null() {
                    Ok(a["result"].clone())
                } else {
                    Err(a["error"].clone())
                };
            }
        }
    }

    /// The value of an expression; a promise is waited for.
    pub fn eval(&mut self, js: &str) -> Value {
        self.value(js).unwrap_or_else(|e| panic!("{js}: {e}"))
    }

    fn value(&mut self, js: &str) -> Result<Value, Value> {
        let ask = json!({ "expression": js, "awaitPromise": true, "returnByValue": true });
        let r = self.ask("Runtime.evaluate", ask)?;
        assert!(r["exceptionDetails"].is_null(), "{js}: {r}");
        Ok(r["result"]["value"].clone())
    }

    pub fn text(&mut self, js: &str) -> String {
        self.eval(js).as_str().unwrap_or_default().to_string()
    }

    /// Waits until an expression is true. A page that goes away in the middle of the question gives
    /// an error of the browser (-32000): the page that comes answers the next one.
    pub fn wait(&mut self, js: &str) {
        until(js, || match self.value(js) {
            Ok(v) => (v == true).then_some(()),
            Err(e) if e["code"] == -32000 => None,
            Err(e) => panic!("{js}: {e}"),
        });
    }

    pub fn open(&mut self, url: &str) {
        self.call("Page.navigate", json!({ "url": "about:blank" }));
        self.call("Page.navigate", json!({ "url": url }));
        self.wait("document.readyState === 'complete' && location.protocol === 'http:'");
        self.settle();
    }

    /// Loads the page again, as F5 does.
    pub fn reload(&mut self) {
        self.renew("Page.reload", json!({}));
    }

    /// Puts another address into the same tab.
    pub fn paste(&mut self, url: &str) {
        self.renew("Page.navigate", json!({ "url": url }));
    }

    /// Does what brings a new page into the tab, and waits for that page.
    fn renew(&mut self, method: &str, params: Value) {
        // The old page still answers for a moment. Only it has this mark.
        self.eval("window.old = true");
        self.call(method, params);
        self.wait("!window.old && document.readyState === 'complete'");
        self.settle();
    }

    /// Waits until the page has nothing more to read.
    pub fn settle(&mut self) {
        self.wait(
            "!!document.body && !document.querySelector('[aria-busy]') && !/Reading git/.test(document.body.innerText) \
             && (!!document.getElementById('ended') || !!document.querySelector('#results-body > *'))",
        );
    }

    pub fn size(&mut self, width: u32, height: u32) {
        let m = json!({ "width": width, "height": height, "deviceScaleFactor": 1, "mobile": false });
        self.call("Emulation.setDeviceMetricsOverride", m);
    }

    /// What the system of the person prefers: `light` or `dark`.
    pub fn prefer(&mut self, scheme: &str) {
        let f = json!({ "features": [{ "name": "prefers-color-scheme", "value": scheme }] });
        self.call("Emulation.setEmulatedMedia", f);
    }

    /// Presses a key as a person does and lets the page do what follows from it.
    pub fn key(&mut self, name: &str) {
        let (code, number, text) = match name {
            "Enter" => ("Enter", 13, "\r"),
            "Escape" => ("Escape", 27, ""),
            "Tab" | "Shift+Tab" => ("Tab", 9, ""),
            "ArrowUp" => ("ArrowUp", 38, ""),
            "ArrowDown" => ("ArrowDown", 40, ""),
            "ArrowRight" => ("ArrowRight", 39, ""),
            "Home" => ("Home", 36, ""),
            "End" => ("End", 35, ""),
            c => (c, c.to_uppercase().bytes().next().unwrap().into(), c),
        };
        let mut k = json!({
            "type": if text.is_empty() { "rawKeyDown" } else { "keyDown" }, "key": code, "code": code,
            "windowsVirtualKeyCode": number, "modifiers": if name.starts_with("Shift+") { 8 } else { 0 },
        });
        if !text.is_empty() {
            k["text"] = json!(text);
        }
        self.call("Input.dispatchKeyEvent", k.clone());
        k["type"] = json!("keyUp");
        self.call("Input.dispatchKeyEvent", k);
        self.eval("new Promise((r) => setTimeout(r, 30))");
        self.settle();
    }

    /// Clicks with the mouse in the middle of an element, as a person does.
    pub fn click(&mut self, js: &str) {
        let at = self.eval(&format!(
            "(() => {{ const e = {js}; e.scrollIntoView({{ block: 'center' }}); const r = e.getClientRects()[0]; \
             return [r.x + r.width / 2, r.y + r.height / 2]; }})()"
        ));
        for kind in ["mouseMoved", "mousePressed", "mouseReleased"] {
            let m = json!({ "type": kind, "x": at[0], "y": at[1], "button": "left", "clickCount": 1 });
            self.call("Input.dispatchMouseEvent", m);
        }
        self.eval("new Promise((r) => setTimeout(r, 30))");
        self.settle();
    }

    /// Types into what has the focus and waits until the page has searched.
    pub fn write(&mut self, text: &str) {
        self.call("Input.insertText", json!({ "text": text }));
        self.eval("new Promise((r) => setTimeout(r, 320))");
        self.settle();
    }

    /// The id of the element with the focus.
    pub fn focus(&mut self) -> String {
        self.text("document.activeElement.id")
    }

    /// Saves a picture of the page and says where.
    pub fn picture(&mut self, name: &str) -> PathBuf {
        let shot = self.call("Page.captureScreenshot", json!({ "format": "png" }));
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("view_browser");
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join(format!("{name}.png"));
        std::fs::write(&file, base64_decode(shot["data"].as_str().unwrap())).unwrap();
        file
    }

    /// The addresses the browser asked for since the start.
    pub fn requests(&self) -> Vec<String> {
        let events = self.events.lock().unwrap();
        let of = events.iter().filter(|e| e["method"] == "Network.requestWillBeSent");
        of.map(|e| e["params"]["request"]["url"].as_str().unwrap().to_string())
            .collect()
    }

    /// Errors and dialogs since the start: exceptions, broken rules of the page's policy.
    pub fn trouble(&self) -> Vec<String> {
        let events = self.events.lock().unwrap();
        let of = events.iter().filter(|e| {
            let m = e["method"].as_str().unwrap_or_default();
            m == "Runtime.exceptionThrown"
                || m == "Page.javascriptDialogOpening"
                || (m == "Log.entryAdded" && e["params"]["entry"]["source"] != "network")
        });
        of.map(Value::to_string).collect()
    }
}

impl Drop for Page {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn base64_decode(s: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len() / 4 * 3);
    let (mut bits, mut n) = (0u32, 0);
    for b in s.bytes().filter(|b| *b != b'=') {
        let v = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            _ => 63,
        };
        bits = bits << 6 | u32::from(v);
        n += 6;
        if n >= 8 {
            n -= 8;
            out.push((bits >> n) as u8);
        }
    }
    out
}
