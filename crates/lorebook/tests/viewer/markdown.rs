//! The text of a record as formatted Markdown: the elements it becomes, what it can never
//! become, where its links lead, and how it looks.

use std::io::{BufRead as _, BufReader, Write as _};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use lorebook_core::New;
use serde_json::json;

use crate::browser::Page;
use crate::viewer::{Place, Viewer, ferry, files, until};
use crate::{TOO_WIDE, at, only_here, tab_to, texts};

/// The blocks of the text of the open record, with nothing but the names of their elements.
const BLOCKS: &str = "(() => { const name = (e) => e.localName; \
    const as = (e) => e.nodeType === 3 ? e.data : `<${name(e)}>${[...e.childNodes].map(as).join('')}</${name(e)}>`; \
    return [...document.querySelectorAll('.text:not(.short) > .part > *')].map(as); })()";
const TEXT: &str = "document.querySelector('.text:not(.short)').textContent";
/// What a record can never put into the page. The page has buttons, fields and one icon itself.
const FORBIDDEN: &str = "[...document.querySelectorAll('#detail *')].filter((e) => \
    /^(script|style|img|picture|svg|math|video|audio|source|track|iframe|frame|object|embed|form|input|textarea|select|link|meta|base|template)$/ \
    .test(e.localName) || [...e.attributes].some((a) => /^(on|src|style|action|formaction|background|poster|ping|download)/.test(a.name))) \
    .map((e) => e.outerHTML)";

/// A server that nothing may ask before a person says so. It writes down the head of every
/// request, and its page tells it whether it can reach the page it was opened from.
struct Trap {
    to: String,
    asked: Arc<Mutex<Vec<String>>>,
}

impl Trap {
    fn new() -> Trap {
        let on = TcpListener::bind("127.0.0.1:0").unwrap();
        let to = format!("http://{}", on.local_addr().unwrap());
        let asked = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&asked);
        std::thread::spawn(move || {
            for s in on.incoming().map_while(Result::ok) {
                let seen = Arc::clone(&seen);
                // A browser opens connections that it says nothing on, so each has a thread.
                std::thread::spawn(move || {
                    let mut lines = BufReader::new(&s).lines().map_while(Result::ok);
                    let head: Vec<String> = lines.by_ref().take_while(|l| !l.is_empty()).collect();
                    if head.is_empty() {
                        return;
                    }
                    seen.lock().unwrap().push(head.join("\n").to_ascii_lowercase());
                    let page = "<!doctype html><script>fetch('/opener-' + (window.opener === null ? 'none' : 'there') \
                                + '-' + (document.referrer || 'nobody'))</script>";
                    let _ = write!(
                        &s,
                        "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{page}",
                        page.len()
                    );
                });
            }
        });
        Trap { to, asked }
    }

    fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }

    /// Nobody came, also not a little later.
    fn untouched(&self) {
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(self.asked(), Vec::<String>::new());
    }
}

fn project(p: &Place) -> PathBuf {
    let dir = p.project("notes");
    p.lb(&dir, &["area", "add", "a", "--title", "Texts", "--about", "Texts."]);
    dir
}

fn open(page: &mut Page, key: &str) {
    page.eval(&format!("document.querySelector('.row[data-key=\"{key}\"]').click()"));
    page.settle();
}

fn meta(page: &mut Page) -> String {
    page.text("document.querySelector('.meta .key').textContent")
}

/// A viewer of one record with this text, open in a page.
fn reading(p: &Place, dir: &Path, text: &str) -> (Viewer, Page) {
    p.add(dir, "a", "A text", text, New::default());
    let v = p.view(dir, &["--json"]);
    let mut page = Page::new(p);
    page.size(1280, 800);
    page.open(&v.url);
    open(&mut page, "d-0001");
    (v, page)
}

#[test]
fn markdown_becomes_elements() {
    let p = Place::new();
    let dir = project(&p);
    // Each text is a block of its own, or blocks, with what it becomes.
    let cases: &[(&str, &[&str])] = &[
        ("# One", &["<h3>One</h3>"]),
        (
            "Plain **bold**, *italic*, __bold__, _italic_ and ***both***.\nThe same line.",
            &[
                "<p>Plain <strong>bold</strong>, <em>italic</em>, <strong>bold</strong>, <em>italic</em> and \
               <em><strong>both</strong></em>.\nThe same line.</p>",
            ],
        ),
        (
            "A snake_case_name, 2 * 3 * 4, **open, \\*not\\* and **a *b* c**.",
            &["<p>A snake_case_name, 2 * 3 * 4, **open, *not* and <strong>a <em>b</em> c</strong>.</p>"],
        ),
        ("One  \ntwo\\\nthree", &["<p>One  <br></br>two<br></br>three</p>"]),
        ("## Two ##", &["<h4>Two</h4>"]),
        (
            "- one\n- two\n  1. deep\n  2. deeper\n- three",
            &["<ul><li>one</li><li>two<ol><li>deep</li><li>deeper</li></ol></li><li>three</li></ul>"],
        ),
        ("3. three\n4. four", &["<ol><li>three</li><li>four</li></ol>"]),
        (
            "* first\n\n  more of it\n\n* second",
            &["<ul><li><p>first</p><p>more of it</p></li><li><p>second</p></li></ul>"],
        ),
        (
            "Use `a **b** <i>` and ``a ` b``, not `open.",
            &["<p>Use <code>a **b** <i></code> and <code>a ` b</code>, not `open.</p>"],
        ),
        (
            "```sh\n# no *heading*\n\n\t- [x](https://a.example) <b> d-0001 [[d-0001]] &amp;\n```",
            &["<pre><code># no *heading*\n\n\t- [x](https://a.example) <b> d-0001 [[d-0001]] &amp;</code></pre>"],
        ),
        ("~~~\n```\n~~~", &["<pre><code>```</code></pre>"]),
        ("    four *spaces*", &["<pre><code>four *spaces*</code></pre>"]),
        (
            "- a\n  ```\n  x\n  ```",
            &["<ul><li>a<pre><code>x</code></pre></li></ul>"],
        ),
        (
            "> said **so**\nand on\n>\n> - twice",
            &["<blockquote><p>said <strong>so</strong>\nand on</p><ul><li>twice</li></ul></blockquote>"],
        ),
        (
            "| Name | Count |\n|:--|--:|\n| `a\\|b` | **1** |\n| c |",
            &[
                "<div><table><thead><tr><th>Name</th><th>Count</th></tr></thead><tbody><tr><td><code>a|b</code></td>\
               <td><strong>1</strong></td></tr><tr><td>c</td></tr></tbody></table></div>",
            ],
        ),
        ("---", &["<hr></hr>"]),
        (
            "See [the **site**](https://a.example/x_(y) \"T\"), <https://b.example>, https://c.example/z. \
             [Write](mailto:a@b.example)",
            &[
                "<p>See <a>the <strong>site</strong></a>, <a>https://b.example</a>, <a>https://c.example/z</a>. \
               <a>Write</a></p>",
            ],
        ),
        ("####### seven\n\n#tag", &["<p>####### seven</p>", "<p>#tag</p>"]),
    ];
    let body: Vec<&str> = cases.iter().map(|c| c.0).collect();
    // A comment between them, so that no block goes on in the next one.
    let (v, mut page) = reading(&p, &dir, &body.join("\n\n<!-- -->\n\n"));
    let blocks: Vec<String> = texts(&page.eval(BLOCKS));
    let blocks: Vec<&str> = blocks
        .iter()
        .map(String::as_str)
        .filter(|b| *b != "<p><!-- --></p>")
        .collect();
    let wanted: Vec<&str> = cases.iter().flat_map(|c| c.1.iter().copied()).collect();
    assert_eq!(blocks, wanted);
    assert_eq!(page.eval("document.querySelector('.text ol[start]').start"), 3);
    assert_eq!(page.text("document.querySelectorAll('.text td')[1].className"), "right");
    let to = page.eval("[...document.querySelectorAll('.text a')].map((a) => a.getAttribute('href'))");
    assert_eq!(
        texts(&to),
        [
            "https://a.example/x_(y)",
            "https://b.example/",
            "https://c.example/z",
            "mailto:a@b.example"
        ]
    );
    page.picture("markdown-elements");
    only_here(&page, &v);
}

/// The short part is formatted as the text is; what is no text of a record stays plain.
#[test]
fn only_the_texts_of_a_record_are_formatted() {
    let p = Place::new();
    let dir = project(&p);
    let more = New {
        short: "A **short** `part`.".into(),
        ..New::default()
    };
    p.add(
        &dir,
        "a",
        "A **title** `x`",
        "The **zebra** text.\n\n## A **why**\n\nThe **okapi**.",
        more,
    );
    let v = p.view(&dir, &["--json"]);
    let mut page = Page::new(&p);
    page.size(1280, 800);
    page.open(&v.url);
    page.key("/");
    page.write("okapi");
    assert_eq!(
        page.text("document.querySelector('.snippet').textContent"),
        "The **okapi**."
    );
    assert_eq!(
        page.eval("document.querySelectorAll('.row :is(strong, code)').length"),
        0
    );
    page.key("Enter");
    page.key("Enter");
    assert_eq!(
        page.text("document.getElementById('record-title').innerHTML"),
        "A **title** `x`"
    );
    assert_eq!(
        page.text("document.querySelector('.short p').innerHTML"),
        "A <strong>short</strong> <code>part</code>."
    );
    // The match is in a section with a formatted heading, and the way to it still goes there.
    assert_eq!(
        page.text("document.getElementById('to-match').textContent"),
        "Go to the match: A **why**"
    );
    tab_to(&mut page, "to-match");
    page.key("Enter");
    assert_eq!(
        page.text("document.activeElement.querySelector('h3').textContent"),
        "A why"
    );
    assert!(page.text("document.activeElement.textContent").contains("okapi"));
    only_here(&page, &v);
}

#[test]
fn html_in_a_record_is_text() {
    let p = Place::new();
    let dir = project(&p);
    let trap = Trap::new();
    let to = &trap.to;
    let hostile = [
        format!("<script>window.hit=1;fetch('{to}/a')</script>"),
        format!("<img src=\"{to}/b.png\" onerror=\"window.hit=2\">"),
        format!("<IMG SRC={to}/c.png>"),
        format!("<svg onload=\"window.hit=3\"><image href=\"{to}/d\"/></svg>"),
        format!("<iframe src=\"{to}/e\" srcdoc=\"<script>window.hit=4</script>\"></iframe>"),
        format!("<video src=\"{to}/f\" autoplay></video><audio src=\"{to}/g\" autoplay></audio>"),
        format!("<object data=\"{to}/h\"></object><embed src=\"{to}/i\">"),
        format!("<form action=\"{to}/j\"><input autofocus onfocus=\"window.hit=5\"><button>Send</button></form>"),
        format!("<link rel=\"stylesheet\" href=\"{to}/k\"><style>@import \"{to}/l\";</style>"),
        format!("<meta http-equiv=\"refresh\" content=\"0;url={to}/m\"><base href=\"{to}/\">"),
        "<a href=\"javascript:window.hit=6\" onclick=\"window.hit=7\">go</a>".to_string(),
        "<details open ontoggle=\"window.hit=8\"><summary>s</summary></details>".to_string(),
        "<!-- <b>one</b> -->".to_string(),
        "<math><mi xlink:href=\"javascript:window.hit=9\">x</mi></math>".to_string(),
        "&lt;img src=x onerror=window.hit=10&gt; &#60;script&#62;".to_string(),
    ];
    let mut body = hostile.join("\n\n");
    // The same inside every other block, and inside a line.
    for h in &hostile {
        body += &format!("\n\n- {h}\n\n> {h}\n\n| {h} |\n|---|\n| {h} |\n\nIn a line **{h}**");
    }
    body += &format!(
        "\n\n![a \"photo\" onerror=window.hit=11]({to}/n.png) ![]({to}/o.png) ![d](data:image/png;base64,AAAA)\n\n\
         ```<script>\nwindow.hit=12</script>\n```"
    );
    let (v, mut page) = reading(&p, &dir, &body);
    page.eval("new Promise((r) => setTimeout(r, 200))");
    assert_eq!(page.eval(FORBIDDEN), json!([]));
    let shown = page.text(TEXT);
    for h in &hostile {
        assert_eq!(
            shown.matches(h.as_str()).count(),
            6,
            "to the character, everywhere: {h}"
        );
    }
    assert_eq!(
        texts(&page.eval("[...document.querySelectorAll('.text .image')].map((e) => e.textContent)")),
        [
            format!("Image: a \"photo\" onerror=window.hit=11 ({to}/n.png)"),
            format!("Image: no description ({to}/o.png)"),
            "Image: d (data:image/png;base64,AAAA)".to_string(),
        ]
    );
    assert_eq!(page.text("typeof window.hit"), "undefined");
    page.picture("markdown-html-as-text");
    trap.untouched();
    only_here(&page, &v);
}

#[test]
fn links_that_are_not_allowed_lead_nowhere() {
    let p = Place::new();
    let dir = project(&p);
    let bad = [
        "javascript:window.hit=1",
        "JaVaScRiPt:window.hit=1",
        "javascript://a.example/%0Awindow.hit=1",
        "<javascript:window.hit = 1>",
        "< javascript:window.hit=1>",
        "<java\tscript:window.hit=1>",
        "<\u{1}javascript:window.hit=1>",
        "java\u{0}script:window.hit=1",
        "java\u{ad}script:window.hit=1",
        "\u{200b}javascript:window.hit=1",
        "javascript&#58;window.hit=1",
        "javascript&colon;window.hit=1",
        "&#106;avascript:window.hit=1",
        "&#x6A;avascript:window.hit=1",
        "javascript%3Awindow.hit=1",
        "%6Aavascript:window.hit=1",
        "java\\script:window.hit=1",
        "data:text/html,<script>window.hit=1</script>",
        "data:text/html;base64,PHNjcmlwdD53aW5kb3cuaGl0PTE8L3NjcmlwdD4=",
        "DATA:text/html,x",
        "vbscript:msgbox(1)",
        "VbScript:msgbox(1)",
        "file:///etc/hosts",
        "ftp://a.example/x",
        "blob:https://a.example/x",
        "view-source:https://a.example",
        "intent://a.example",
        "tel:123",
        "ws://a.example",
        "about:blank",
        "//a.example/x",
        "/api/memory",
        "../decisions/x.md",
        "#place",
        "https&#58;//a.example",
        "https://",
        "",
    ];
    let mut body: Vec<String> = bad.iter().map(|b| format!("[label]({b})")).collect();
    body.push("<javascript:window.hit=1> <data:text/html,x> javascript:window.hit=1".into());
    let (v, mut page) = reading(&p, &dir, &body.join("\n\n"));
    let same = "location.href + ' ' + document.querySelector('.meta .key').textContent + ' ' + history.length";
    let before = page.text(same);
    assert_eq!(page.eval("document.querySelectorAll('#detail a').length"), 0);
    assert_eq!(
        page.eval("document.querySelectorAll('.text button, .text [tabindex=\"0\"]').length"),
        0
    );
    let shown = "document.querySelectorAll('.text p')";
    let count = page.eval(&format!("{shown}.length")).as_u64().unwrap();
    assert_eq!(count as usize, body.len());
    for i in 0..count {
        assert!(
            page.text(&format!("{shown}[{i}].textContent"))
                .contains(if i + 1 == count { "hit" } else { "label" })
        );
        page.click(&format!("({shown}[{i}].querySelector('.unlinked') ?? {shown}[{i}])"));
        page.key("Enter");
    }
    assert_eq!(page.text(same), before, "nothing went anywhere");
    assert_eq!(page.text("typeof window.hit"), "undefined");

    // Between the label and the address of every link it does make there is only an allowed one.
    p.add(
        &dir,
        "a",
        "Allowed",
        "[a](HTTPS://A.example) [b](http://b.example/?q=javascript:x) [c](MailTo:c@d.example)",
        New::default(),
    );
    page.eval("document.getElementById('refresh').focus()");
    page.key("Enter");
    page.wait("!!document.querySelector('.row[data-key=\"d-0002\"]')");
    open(&mut page, "d-0002");
    assert_eq!(
        texts(&page.eval("[...document.querySelectorAll('.text a')].map((a) => a.href)")),
        [
            "https://a.example/",
            "http://b.example/?q=javascript:x",
            "mailto:c@d.example"
        ]
    );
    page.picture("markdown-links");
    only_here(&page, &v);
}

#[test]
fn a_link_outside_waits_for_a_person_and_tells_nothing() {
    let p = Place::new();
    let dir = project(&p);
    let trap = Trap::new();
    let to = &trap.to;
    let body = format!("Read [the page]({to}/one) or {to}/two, [**write**](mailto:a@b.example).");
    let (v, mut page) = reading(&p, &dir, &body);
    let link = "document.querySelectorAll('.text a')";
    assert_eq!(
        page.eval(&format!(
            "[...{link}].map((a) => [a.target, a.rel, a.referrerPolicy, a.title === a.href].join())"
        )),
        json!(vec!["_blank,noopener noreferrer,no-referrer,true"; 3])
    );
    // Drawn, pointed at and focused, it is still not asked for.
    tab_to(&mut page, "out-0");
    page.eval(&format!(
        "for (const t of ['pointerover', 'mouseover', 'mousemove']) {link}[0].dispatchEvent(new MouseEvent(t, {{ bubbles: true }}))"
    ));
    trap.untouched();
    only_here(&page, &v);

    let own = format!("127.0.0.1:{}", v.port);
    let came = |page: &mut Page, path: &str, times: usize| {
        until("the page outside", || {
            let told = trap.asked().iter().filter(|r| r.starts_with("get /opener-")).count();
            (told == times).then_some(())
        });
        assert!(
            trap.asked().iter().any(|r| r.starts_with(&format!("get {path} "))),
            "{path}"
        );
        for r in trap.asked() {
            let from_page = r.starts_with("get /opener-");
            // The page outside asks for its own icon and names itself; the viewer is looked for below.
            let icon = r.starts_with("get /favicon.ico ");
            assert!(from_page || icon || !r.contains("referer:"), "{r}");
            assert!(!r.contains(&own) && !r.contains(&v.key), "{r}");
            assert!(!from_page || r.starts_with("get /opener-none-nobody "), "{r}");
        }
        assert_eq!(meta(page), "d-0001", "the viewer stays where it was");
    };
    page.key("Enter");
    came(&mut page, "/one", 1);
    page.click(&format!("{link}[1]"));
    came(&mut page, "/two", 2);
    assert_eq!(page.trouble(), Vec::<String>::new());
}

#[test]
fn keys_open_the_record_of_the_right_memory() {
    let p = Place::new();
    let dir = ferry(&p);
    let port = p.path("port");
    // Enough text above the links for the way back to have a scroll to return to.
    let long = "A line that takes room.\n\n".repeat(40);
    p.add(
        &dir,
        "booking",
        "Links",
        &format!(
            "{long}Bare d-0001, port:d-0001 and _d-0002_; [[d-0003]], [[port:d-0001]], [[note-rota|the **rota**]] and \
             [[d-0004#2]].\n\nMissing d-0999, port:d-0999, [[d-0999]], [[far:d-0001]], far:d-0001, [[include]].\n\n\
             No link: `d-0001`, src/d-0001.md, d-0001.md, xd-0001, d-00011, https://a.example/d-0001.\n\n\
             [a d-0001 b](https://a.example)\n\n```\nd-0001 [[d-0001]]\n```"
        ),
        New::default(),
    );
    // The included memory has the same keys. Its own names are not the names of this project.
    std::fs::write(
        port.join("lorebook.toml"),
        format!(
            "{}\n[[include]]\nname = \"boats\"\npath = \"../ferry\"\n",
            std::fs::read_to_string(port.join("lorebook.toml")).unwrap()
        ),
    )
    .unwrap();
    p.add(
        &port,
        "booking",
        "Links of the port",
        "Its own d-0001 and [[d-0001]], of the ferry boats:d-0001; port:d-0001 is a name of others, d-0003 is not here.",
        New::default(),
    );
    let v = p.view(&dir, &["--json"]);
    let mut page = Page::new(&p);
    page.size(1280, 800);
    page.open(&v.url);
    open(&mut page, "d-0007");
    let refs = "[...document.querySelectorAll('.text .ref')].map((b) => `${b.textContent} -> ${b.title}`)";
    assert_eq!(
        texts(&page.eval(refs)),
        [
            "d-0001 -> d-0001 · A seat is held for ten minutes",
            "port:d-0001 -> port:d-0001 · A berth is held for one hour",
            "d-0002 -> d-0002 · A delay is told as soon as the bridge reports it",
            "d-0003 -> d-0003 · A seat is held for fifteen minutes",
            "port:d-0001 -> port:d-0001 · A berth is held for one hour",
            "the **rota** -> note-rota · Harbour master's phone rota",
            "d-0004#2 -> d-0004 · A held seat is released when the sailing is cancelled",
        ]
    );
    let shown = page.text(TEXT);
    for kept in [
        "Missing d-0999, port:d-0999, [[d-0999]], [[far:d-0001]], far:d-0001, [[include]].",
        "No link: d-0001, src/d-0001.md, d-0001.md, xd-0001, d-00011, https://a.example/d-0001.",
    ] {
        assert!(shown.contains(kept), "{shown}");
    }

    // The way in by the keyboard and back: the place, its scroll and the focus.
    tab_to(&mut page, "ref-1");
    let top = page.eval("document.getElementById('detail').scrollTop");
    assert!(top.as_f64().unwrap() > 0.0);
    page.key("Enter");
    at(&mut page, "record-title");
    assert_eq!(meta(&mut page), "port:d-0001");
    assert_eq!(page.text("document.getElementById('back').textContent"), "d-0007");
    page.key("Escape");
    at(&mut page, "ref-1");
    assert_eq!(page.eval("document.getElementById('detail').scrollTop"), top);
    page.click("document.getElementById('ref-0')");
    assert_eq!(meta(&mut page), "d-0001");
    assert!(
        page.text("document.querySelector('.note').textContent")
            .contains("d-0003")
    );
    page.click("document.getElementById('back')");
    assert_eq!(page.focus(), "ref-0");
    // A refresh keeps the record.
    page.eval("document.getElementById('refresh').click()");
    page.wait("document.activeElement.id === 'refresh' && !document.querySelector('[aria-busy]')");
    assert_eq!(meta(&mut page), "d-0007");

    // Bare keys of the included record are its own, and its name for this memory leads back here.
    open(&mut page, "port:d-0002");
    assert_eq!(
        texts(&page.eval(refs)),
        [
            "d-0001 -> port:d-0001 · A berth is held for one hour",
            "d-0001 -> port:d-0001 · A berth is held for one hour",
            "boats:d-0001 -> d-0001 · A seat is held for ten minutes",
        ]
    );
    page.click("document.getElementById('ref-0')");
    assert_eq!(meta(&mut page), "port:d-0001");
    page.key("Escape");
    page.click("document.getElementById('ref-2')");
    assert_eq!(meta(&mut page), "d-0001");
    only_here(&page, &v);
}

/// The contrast of the text of an element with what is behind it, by the rule of WCAG.
const CONTRAST: &str = "(e) => { const c = document.createElement('canvas').getContext('2d', { willReadFrequently: true }); \
    const back = []; for (let p = e; p; p = p.parentElement) back.unshift(getComputedStyle(p).backgroundColor); \
    const light = (...all) => { c.clearRect(0, 0, 1, 1); for (const x of all) { c.fillStyle = x; c.fillRect(0, 0, 1, 1); } \
      const [r, g, b] = [...c.getImageData(0, 0, 1, 1).data].map((v) => { v /= 255; \
        return v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4; }); return r * 0.2126 + g * 0.7152 + b * 0.0722; }; \
    const [a, b] = [light(...back), light(...back, getComputedStyle(e).color)].sort((x, y) => y - x); \
    return (a + 0.05) / (b + 0.05); }";

#[test]
fn formatted_text_reads_well_in_both_themes_and_widths() {
    let p = Place::new();
    let dir = project(&p);
    let columns = |f: &dyn Fn(usize) -> String| (0..12).map(f).collect::<Vec<_>>().join(" | ");
    let body = format!(
        "A seat is **held** for *twenty* minutes, see d-0002, [the bank](https://bank.example) and `hold.rs`.\n\n\
         ## Why\n\n> The slowest bank needs eighteen, says d-0002.\n\nBecause `cards` are slow: [[d-0002]].\n\n\
         ## How\n\n### By hand\n\n1. Ask ![a map](https://map.example/m.png).\n2. Wait.\n   - Then [read](../x.md) on.\n\n\
         | {} |\n|{}\n| {} |\n\n```\n{}\n```\n\n| Small | Table |\n|---|---|\n| a | b |\n\n\
         <b>{}</b>\n\nhttps://long.example/{}\n\n{}\n",
        columns(&|n| format!("Column{n}")),
        "---|".repeat(12),
        columns(&|n| format!("`value_{n}`")),
        "release(every_seat_of_the_sailing) ".repeat(12),
        "x".repeat(300),
        "y".repeat(300),
        "z".repeat(300),
    );
    p.add(&dir, "a", "Formatted", &body, New::default());
    p.add(&dir, "a", "Second", "Another record.", New::default());
    let v = p.view(&dir, &["--json"]);
    let mut page = Page::new(&p);
    for width in [360, 1280] {
        for theme in ["light", "dark"] {
            let name = format!("markdown-{theme}-{width}");
            page.size(width, 900);
            page.open(&v.url);
            page.eval(&format!(
                "{{ const t = document.getElementById('theme'); t.value = '{theme}'; t.dispatchEvent(new Event('change')); }}"
            ));
            open(&mut page, "d-0001");
            assert_eq!(page.eval(TOO_WIDE), json!([]), "{name}");
            // Only what scrolls by itself is wider than its box.
            let out = "[...document.querySelectorAll('.text *')].filter((e) => !e.closest('.wide') \
                       && e.getBoundingClientRect().right > document.querySelector('.text').getBoundingClientRect().right + 1) \
                       .map((e) => e.outerHTML)";
            assert_eq!(page.eval(out), json!([]), "{name}");

            let pale = page.eval(&format!(
                "[...document.querySelectorAll('.text *')].filter((e) => [...e.childNodes].some((n) => n.nodeType === 3)) \
                 .map((e) => [e.localName, ({CONTRAST})(e)]).filter(([, c]) => !(c >= 4.5))"
            ));
            assert_eq!(pale, json!([]), "{name}: the contrast of a text");

            page.picture(&name);
            page.eval("document.getElementById('wide-0').scrollIntoView({ block: 'center' })");
            page.picture(&format!("{name}-wide"));

            // Every link and every box that scrolls is reached by Tab, and seen; a small table is no stop.
            let stops = "[...document.querySelectorAll('.text :is(a, button, [tabindex=\"0\"])')].map((e) => e.id)";
            let stops = texts(&page.eval(stops));
            assert_eq!(
                stops,
                ["ref-0", "out-1", "ref-2", "ref-3", "wide-0", "wide-1", "out-4"],
                "{name}"
            );
            for id in &stops {
                tab_to(&mut page, id);
                let ring = page.eval(&format!(
                    "(() => {{ const e = document.activeElement; const s = getComputedStyle(e); \
                     const c = document.createElement('i'); c.style.color = s.outlineColor; e.parentElement.append(c); \
                     const n = ({CONTRAST})(c); c.remove(); return parseFloat(s.outlineWidth) >= 2 && n >= 3; }})()"
                ));
                assert_eq!(ring, true, "{name}: the ring of {id}");
                if id.starts_with("wide") {
                    page.picture(&format!("{name}-{id}-focus"));
                    page.key("ArrowRight");
                    page.wait("document.activeElement.scrollLeft > 0");
                    let end = "(() => { const e = document.activeElement; e.scrollLeft = 1e6; \
                               const last = e.querySelector('tr > :last-child') ?? e.firstChild; \
                               return last.getBoundingClientRect().right <= e.getBoundingClientRect().right + 1; })()";
                    assert_eq!(page.eval(end), true, "{name}: the end of {id} can be seen");
                    page.eval("document.activeElement.scrollLeft = 0");
                }
            }
        }
    }
    only_here(&page, &v);
}

/// A text that is made to be hard to read, longer than a call may have arguments, is shown too.
#[test]
fn a_hostile_long_text_is_still_shown() {
    let p = Place::new();
    let dir = project(&p);
    let body = format!(
        "{}\n\n{}\n\n{}\n\nhttps://a.example/{}\n\nThe end.",
        "[".repeat(70_000),
        "*a* ".repeat(35_000),
        "> ".repeat(2_000),
        ")".repeat(30_000)
    );
    let (v, mut page) = reading(&p, &dir, &body);
    assert_eq!(meta(&mut page), "d-0001");
    assert!(page.text(TEXT).ends_with("The end."));
    assert_eq!(page.eval("document.querySelectorAll('.text em').length"), 35_000);
    assert_eq!(page.eval(TOO_WIDE), json!([]));
    only_here(&page, &v);
}

#[test]
fn viewing_leaves_the_export_and_lb_show_as_they_were() {
    let p = Place::new();
    let dir = ferry(&p);
    let body = "Some **bold** text  \nwith a [link](https://a.example), d-0002 and <b>HTML</b>.\n\n\
                | a | b |\n|---|---|\n| 1 | 2 |\n\n## Why\n\n- [[port:d-0001]]\n\n```\n\tcode\n```";
    p.add(&dir, "booking", "Formatted", body, New::default());
    p.commit(&dir, "A formatted record");
    let keys = ["d-0004", "d-0007", "spec-booking", "note-rota", "port:d-0001"];
    let state = || {
        let shown: Vec<String> = keys
            .iter()
            .flat_map(|k| [p.lb(&dir, &["show", k, "--full"]), p.lb(&dir, &["show", k, "--json"])])
            .collect();
        (
            files(&dir),
            files(&p.path("port")),
            shown,
            p.ok("git", &dir, &["status", "--porcelain"]),
        )
    };
    let before = state();
    assert!(before.0.keys().any(|f| f.ends_with(".lorebook/decisions/d-0007.md")));
    assert!(before.2.iter().any(|s| s.contains("Some **bold** text")));

    let mut v = p.view(&dir, &["--json"]);
    let mut page = Page::new(&p);
    page.size(1280, 800);
    page.open(&v.url);
    for key in keys {
        open(&mut page, key);
        assert_eq!(meta(&mut page), key);
    }
    open(&mut page, "d-0007");
    assert_eq!(
        page.eval("document.querySelectorAll('.text :is(strong, table, a, .ref, pre)').length"),
        6
    );
    page.click("document.querySelector('.text .ref')");
    only_here(&page, &v);
    v.interrupt();
    let after = state();
    assert!(before.0 == after.0 && before.1 == after.1, "every byte of the export");
    assert_eq!(before.2, after.2, "what lb show says");
    assert_eq!(before.3, after.3);
}
