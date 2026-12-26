//! The page of `lb view` in a real headless browser: what it shows against what lb prints, the
//! way of a person with a keyboard, themes and widths, the states that are not a record, and
//! texts that try to be markup. Pictures go to `tmp/view_browser` in the target folder.

#[path = "viewer/browser.rs"]
mod browser;
#[path = "viewer/markdown.rs"]
mod markdown;
mod viewer;

use std::net::TcpListener;
use std::path::Path;

use browser::Page;
use lorebook_core::New;
use serde_json::Value;
use viewer::{Place, Viewer, ferry};

const ROWS: &str = "[...document.querySelectorAll('.row')].map((r) => r.querySelector('.key').textContent)";
/// The controls that are too low for a finger.
const TOO_LOW: &str = "[...document.querySelectorAll('button, select, input')] \
    .filter((e) => e.clientHeight > 0 && e.getBoundingClientRect().height < 44).map((e) => e.id || e.textContent)";
/// What sticks out of the window or of its pane.
const TOO_WIDE: &str = "[document.documentElement, ...document.querySelectorAll('.pane')] \
    .filter((e) => e.scrollWidth > e.clientWidth + 1).map((e) => e.id || e.tagName)";

fn texts(v: &Value) -> Vec<String> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|x| x.as_str().unwrap().into())
        .collect()
}

fn listed(p: &Place, dir: &Path, args: &[&str]) -> Vec<String> {
    let mut a = vec!["list"];
    a.extend(args);
    let rows = p.json(dir, &a);
    rows.as_array()
        .unwrap()
        .iter()
        .map(|r| r["key"].as_str().unwrap().into())
        .collect()
}

fn found(p: &Place, dir: &Path, args: &[&str]) -> Vec<String> {
    let mut a = vec!["search", "--limit", "50"];
    a.extend(args);
    let hits = p.json(dir, &a)["hits"].clone();
    hits.as_array()
        .unwrap()
        .iter()
        .map(|h| format!("{}#{}", h["key"].as_str().unwrap(), h["n"]))
        .collect()
}

/// The focus is on this element and can be seen.
fn at(page: &mut Page, id: &str) {
    assert_eq!(page.focus(), id);
    let line = page.eval("getComputedStyle(document.activeElement).outlineStyle");
    assert_eq!(line, "solid", "the focus on {id} is seen");
}

/// Goes on with Tab until an element has the focus.
fn tab_to(page: &mut Page, id: &str) {
    for _ in 0..40 {
        page.key("Tab");
        if page.focus() == id {
            return at(page, id);
        }
    }
    panic!("Tab does not come to {id}");
}

/// The next choice of a select that has the focus. The arrow opens a menu of the system on
/// macOS, which a headless browser does not have.
fn next_choice(page: &mut Page) {
    if cfg!(target_os = "macos") {
        page.eval("{ const s = document.activeElement; s.selectedIndex += 1; s.dispatchEvent(new Event('change')); }");
        page.settle();
    } else {
        page.key("ArrowDown");
    }
}

fn only_here(page: &Page, v: &Viewer) {
    let own = format!("http://{}/", v.host());
    for r in page.requests() {
        assert!(
            r.starts_with(&own) || r.starts_with("data:") || r == "about:blank",
            "{r}"
        );
    }
    assert_eq!(page.trouble(), Vec::<String>::new());
}

#[test]
fn a_person_with_a_keyboard_finds_a_reason_and_comes_back() {
    let p = Place::new();
    let dir = ferry(&p);
    // Enough records for lists that scroll.
    for i in 0..30 {
        let title = format!("Buoy {i} is painted in spring");
        p.add(&dir, "timetable", &title, "The paint holds a year.", New::default());
    }
    let v = p.view(&dir, &["--json"]);
    let mut page = Page::new(&p);
    page.size(1280, 800);
    page.open(&v.url);

    // The key and the memory stay out of what a browser remembers.
    assert_eq!(page.text("location.href"), format!("http://{}/", v.host()));
    assert_eq!(page.text("document.title"), "lorebook viewer");
    let mut all = listed(&p, &dir, &[]);
    all.push("port:d-0001".into());
    assert_eq!(texts(&page.eval(ROWS)), all);

    // Search by typing, in both languages, as lb finds.
    page.key("/");
    at(&mut page, "q");
    page.write("почему место держат");
    assert_eq!(texts(&page.eval(ROWS)), found(&p, &dir, &["почему место держат"]));
    page.eval("document.getElementById('q').select()");
    page.write("held seat");
    let hits = found(&p, &dir, &["held seat"]);
    assert_eq!(texts(&page.eval(ROWS)), hits);
    let snippets = p.json(&dir, &["search", "held seat", "--limit", "50"]);
    let shown = page.eval("[...document.querySelectorAll('.snippet')].map((s) => s.textContent)");
    let said: Vec<&Value> = snippets["hits"]
        .as_array()
        .unwrap()
        .iter()
        .map(|h| &h["text"])
        .collect();
    assert_eq!(
        texts(&shown),
        said.iter().map(|t| t.as_str().unwrap()).collect::<Vec<_>>()
    );

    // Enter goes to the first hit, the arrows through the list, Enter opens.
    page.key("Enter");
    at(&mut page, "row-0");
    page.key("ArrowDown");
    at(&mut page, "row-1");
    page.key("End");
    assert_eq!(page.focus(), format!("row-{}", hits.len() - 1));
    page.key("Home");
    page.key("ArrowDown");
    page.key("Enter");
    at(&mut page, "record-title");
    let four = p.json(&dir, &["show", "d-0004"]);
    assert_eq!(
        page.text("document.getElementById('record-title').textContent"),
        four["record"]["title"]
    );
    assert_eq!(
        page.text(
            "[...document.querySelectorAll('.text:not(.short) :is(h3, p, li, pre)')].map((e) => e.textContent).join('|')"
        ),
        "Every held seat is released at once when a sailing is cancelled, and nobody is charged.|Why|\
         A passenger who pays for a cancelled sailing has to be paid back by hand.|How|\
         The timetable tells the booking that a sailing is cancelled.|\
         The booking releases the seats and closes the open payments.|cancel(sailing) -> release(seats)",
        "the whole text without its signs"
    );
    assert_eq!(page.eval("document.querySelectorAll('.text .reason').length"), 1);
    assert_eq!(page.text("document.querySelector('.row[aria-current]').id"), "row-0");
    page.picture("wide-1-found");

    // The reason: a replaced decision, then what replaced it, then back step by step.
    tab_to(&mut page, "link-0");
    assert!(page.text("document.activeElement.textContent").contains("d-0003"));
    page.eval("document.getElementById('detail').scrollTop = 40");
    let top = page.eval("document.getElementById('detail').scrollTop");
    page.key("Enter");
    at(&mut page, "record-title");
    assert!(
        page.text("document.querySelector('.note').textContent")
            .contains("A seat is held for twenty minutes")
    );
    let chain = "[...document.querySelectorAll('[aria-labelledby=s-chain] .key')].map((k) => k.textContent)";
    assert_eq!(texts(&page.eval(chain)), ["d-0001", "d-0003", "d-0005"]);
    let from = page.text("document.querySelector('[aria-labelledby=s-from]').textContent");
    assert!(from.contains("d-0004"), "{from}");
    assert_eq!(page.text("document.getElementById('back').textContent"), "d-0004");
    page.picture("wide-2-reason");
    tab_to(&mut page, "link-0");
    page.key("Enter");
    assert!(
        page.text("document.querySelector('.meta').textContent")
            .starts_with("d-0005")
    );
    assert_eq!(texts(&page.eval(ROWS)), hits, "the results stay beside the record");
    page.key("Escape");
    at(&mut page, "link-0");
    page.key("Escape");
    at(&mut page, "link-0");
    assert_eq!(page.eval("document.getElementById('detail').scrollTop"), top);
    assert!(
        page.text("document.querySelector('.meta').textContent")
            .starts_with("d-0004")
    );
    page.key("Escape");
    at(&mut page, "row-1");
    assert_eq!(page.eval("document.getElementById('q').value"), "held seat");
    page.key("Escape");
    assert_eq!(page.focus(), "row-1", "there is nothing before the results");

    // Two steps in, the way straight back to the results.
    page.key("Enter");
    tab_to(&mut page, "link-0");
    page.key("Enter");
    tab_to(&mut page, "to-results");
    page.key("Enter");
    at(&mut page, "row-1");

    // Commits as lb history gives them.
    page.key("Enter");
    let steps = p.json(&dir, &["history", "d-0004"])["steps"].clone();
    let shown = page.eval("[...document.querySelectorAll('.steps li > div:first-child')].map((d) => d.textContent)");
    let subjects: Vec<&str> = steps
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["commit"]["subject"].as_str().unwrap())
        .collect();
    assert_eq!(texts(&shown), subjects);
    page.key("Escape");

    // Filters: the area by arrows, the kind and the state, and all of it kept on the way back.
    page.eval("{ const q = document.getElementById('q'); q.focus(); q.select(); }");
    page.key("Escape");
    page.eval("{ const q = document.getElementById('q'); q.value = ''; q.dispatchEvent(new Event('input')); }");
    page.eval("new Promise((r) => setTimeout(r, 320))");
    page.settle();
    page.eval("document.querySelector('.place[tabindex=\"0\"]').focus()");
    at(&mut page, "place-0");
    page.key("ArrowDown");
    page.key("ArrowDown");
    page.key("ArrowDown");
    page.key("Enter");
    at(&mut page, "place-3");
    assert_eq!(
        page.text("document.getElementById('results-title').textContent"),
        "Timetable"
    );
    assert_eq!(texts(&page.eval(ROWS)), listed(&p, &dir, &["--area", "timetable"]));
    tab_to(&mut page, "kind");
    next_choice(&mut page);
    assert_eq!(page.text("document.getElementById('kind').value"), "decision");
    let some = listed(&p, &dir, &["--area", "timetable", "--kind", "decision"]);
    assert_eq!(texts(&page.eval(ROWS)), some);
    page.eval("document.querySelector('.row').focus()");
    for _ in 0..25 {
        page.key("ArrowDown");
    }
    let top = page.eval("document.getElementById('results').scrollTop");
    assert!(top.as_f64().unwrap() > 0.0, "the list follows the arrows");
    page.key("Enter");
    page.key("Escape");
    at(&mut page, "row-25");
    assert_eq!(page.eval("document.getElementById('results').scrollTop"), top);
    assert_eq!(page.text("document.getElementById('kind').value"), "decision");
    assert_eq!(texts(&page.eval(ROWS)), some);

    // Themes from the keyboard; a reload keeps the place and the theme.
    page.eval("document.getElementById('theme').focus()");
    next_choice(&mut page);
    assert_eq!(page.text("document.documentElement.dataset.theme"), "light");
    next_choice(&mut page);
    assert_eq!(page.text("document.documentElement.dataset.theme"), "dark");
    page.reload();
    assert_eq!(page.text("document.documentElement.dataset.theme"), "dark");
    assert_eq!(texts(&page.eval(ROWS)), some);

    // An area spec, and a record of the included memory with a key that is here too.
    page.eval("document.getElementById('place-2').click()");
    page.settle();
    page.eval("document.getElementById('open-spec').click()");
    page.settle();
    assert!(
        page.text("document.querySelector('.meta').textContent")
            .starts_with("spec-booking")
    );
    page.eval("document.querySelector('#nav li:last-child .place, #nav ul:last-of-type .place').click()");
    page.settle();
    page.eval("[...document.querySelectorAll('.place')].at(-1).click()");
    page.settle();
    assert_eq!(texts(&page.eval(ROWS)), ["port:d-0001"]);
    page.eval("document.querySelector('.row').click()");
    page.settle();
    assert_eq!(
        page.text("document.getElementById('record-title').textContent"),
        "A berth is held for one hour"
    );
    assert_eq!(
        page.text("document.querySelector('.steps li > div').textContent"),
        "Port: hold a berth"
    );
    only_here(&page, &v);
}

#[test]
fn it_reads_well_in_both_themes_and_widths() {
    let p = Place::new();
    let dir = ferry(&p);
    let deep = format!(
        "src/{}/seat.rs",
        "a_folder_with_quite_a_long_name/".repeat(6).trim_end_matches('/')
    );
    std::fs::create_dir_all(dir.join(&deep).parent().unwrap()).unwrap();
    std::fs::write(dir.join(&deep), "").unwrap();
    let slug = "averylongslug-thathasnoroom-onanarrowscreen-whateverthereader-doeswithit-forever";
    p.lb(
        &dir,
        &[
            "add",
            "--kind",
            "map",
            "--area",
            "booking",
            "--slug",
            slug,
            "--title",
            "Donaudampfschifffahrtselektrizitätenhauptbetriebswerkbauunterbeamtengesellschaft",
            "--text",
            &format!("See {deep} first."),
            "--ref",
            &deep,
        ],
    );
    p.lb(
        &dir,
        &[
            "area",
            "add",
            "long",
            "--title",
            &"Ferrylanding".repeat(6),
            "--about",
            &deep,
            "--path",
            &deep,
        ],
    );
    let v = p.view(&dir, &["--json"]);
    let mut page = Page::new(&p);
    let show = |page: &mut Page, n: usize| {
        page.eval(&format!("document.querySelectorAll('.row')[{n}].click()"));
        page.settle();
    };
    for width in [360, 1280] {
        for (name, system, theme) in [
            ("system-light", "light", "system"),
            ("system-dark", "dark", "system"),
            ("light", "dark", "light"),
            ("dark", "light", "dark"),
        ] {
            page.size(width, 800);
            page.prefer(system);
            page.open(&v.url);
            page.eval(&format!(
                "{{ const t = document.getElementById('theme'); t.value = '{theme}'; t.dispatchEvent(new Event('change')); }}"
            ));
            let dark = name.ends_with("dark");
            // The luminance of the page and of its text.
            let light = |page: &mut Page, what: &str| {
                let js = format!(
                    "(() => {{ const c = document.createElement('canvas').getContext('2d'); \
                     c.fillStyle = getComputedStyle(document.getElementById('detail')).{what}; c.fillRect(0, 0, 1, 1); \
                     const [r, g, b] = c.getImageData(0, 0, 1, 1).data; return (r * 2 + g * 7 + b) / 2550; }})()"
                );
                page.eval(&js).as_f64().unwrap()
            };
            let (back, ink) = (light(&mut page, "backgroundColor"), light(&mut page, "color"));
            assert_eq!((back < 0.3, ink > 0.7), (dark, dark), "{name}: {back} {ink}");

            assert_eq!(
                page.eval(TOO_WIDE),
                serde_json::json!([]),
                "{name} {width}: the results"
            );
            page.picture(&format!("{name}-{width}-results"));
            let shown = "['nav', 'results', 'detail'].filter((p) => document.getElementById(p).clientHeight > 0)";
            let now = page.eval(shown).as_array().unwrap().len();
            assert_eq!(now, if width == 360 { 1 } else { 3 }, "one pane or all of them");
            show(&mut page, 1);
            assert!(
                page.text("document.querySelector('.meta').textContent")
                    .starts_with("d-0004")
            );
            assert_eq!(page.eval(TOO_WIDE), serde_json::json!([]), "{name} {width}: a record");
            page.picture(&format!("{name}-{width}-record"));
            if width == 360 {
                assert_eq!(page.eval(TOO_LOW), serde_json::json!([]), "{name}: a record");
                page.eval("document.getElementById('back').click()");
                page.wait("document.body.dataset.pane === 'results'");
                page.settle();
                assert_eq!(page.focus(), "row-1");
                // After a finger or a mouse no ring is drawn: the row itself shows the place.
                let look = |n| format!("getComputedStyle(document.getElementById('row-{n}')).backgroundColor");
                assert_ne!(
                    page.text(&look(1)),
                    page.text(&look(0)),
                    "{name}: the row one came from"
                );
                assert_eq!(page.eval(TOO_LOW), serde_json::json!([]), "{name}: the results");
                page.eval("document.getElementById('open-nav').click()");
                page.settle();
                assert_eq!(page.eval(TOO_WIDE), serde_json::json!([]), "{name}: the areas");
                assert_eq!(page.eval(TOO_LOW), serde_json::json!([]), "{name}: the areas");
                page.picture(&format!("{name}-{width}-areas"));
                page.key("Escape");
                page.wait("document.body.dataset.pane === 'results'");
            }
            let long = page.eval(&format!(
                "[...document.querySelectorAll('.row')].findIndex((r) => r.dataset.key.includes('{slug}'))"
            ));
            show(&mut page, long.as_u64().unwrap() as usize);
            assert!(
                page.text("document.getElementById('detail').textContent")
                    .contains(&deep)
            );
            assert_eq!(page.eval(TOO_WIDE), serde_json::json!([]), "{name} {width}: long names");
        }
    }
    page.picture("long-names-1280");
    // Halfway between: the window of a person who has the editor beside it.
    for width in [320, 600, 959, 960] {
        page.size(width, 700);
        page.open(&v.url);
        assert_eq!(page.eval(TOO_WIDE), serde_json::json!([]), "{width}");
    }
    only_here(&page, &v);
}

#[test]
fn every_state_says_what_it_is() {
    let p = Place::new();
    let empty = p.project("empty");
    let v = p.view(&empty, &["--json"]);
    let mut page = Page::new(&p);
    page.size(1280, 800);
    let results = "document.getElementById('results').innerText";
    let detail = "document.getElementById('detail').innerText";
    let has = |page: &mut Page, js: &str, text: &str| {
        let all = page.text(js);
        assert!(all.contains(text), "«{text}» in {all}");
    };
    page.open(&v.url);
    has(&mut page, results, "This memory is empty");
    page.picture("state-empty");

    let dir = ferry(&p);
    let mut v = p.view(&dir, &["--json"]);
    page.open(&v.url);
    page.key("/");
    page.write("zzzz");
    has(&mut page, results, "Nothing matches");
    page.picture("state-no-match");
    page.eval("{ const k = document.getElementById('kind'); k.value = 'note'; k.dispatchEvent(new Event('change')); }");
    page.settle();
    has(&mut page, results, "No record that passes the filters has these words.");
    page.eval("document.getElementById('clear').click()");
    page.settle();
    assert_eq!(page.text("document.getElementById('kind').value"), "");
    page.eval("{ const q = document.getElementById('q'); q.value = ''; q.dispatchEvent(new Event('input')); }");
    page.eval("new Promise((r) => setTimeout(r, 320))");
    page.settle();
    page.eval("{ const k = document.getElementById('kind'); k.value = 'spec'; k.dispatchEvent(new Event('change')); }");
    page.settle();
    page.eval(
        "{ const s = document.getElementById('state'); s.value = 'replaced'; s.dispatchEvent(new Event('change')); }",
    );
    page.settle();
    has(&mut page, results, "none passes these filters");
    page.eval("document.getElementById('clear').click()");
    page.settle();

    let open = |page: &mut Page, key: &str| {
        page.eval(&format!("document.querySelector('.row[data-key=\"{key}\"]').click()"));
        page.settle();
    };
    open(&mut page, "d-0006");
    has(&mut page, detail, "Not committed yet");
    open(&mut page, "note-rota");
    has(&mut page, detail, "stay on this computer");
    has(&mut page, detail, "on this computer only");

    // A store that loses a record and then a table under the viewer.
    let store = rusqlite::Connection::open(dir.join(".git/lorebook/store.db")).unwrap();
    store
        .execute_batch("PRAGMA foreign_keys = OFF; UPDATE records SET key = 'd-0902' WHERE key = 'd-0002'")
        .unwrap();
    open(&mut page, "d-0004");
    has(&mut page, detail, "is not in this memory");
    assert_eq!(page.eval("document.querySelectorAll('.dead').length"), 1);
    assert_eq!(
        page.eval("document.querySelectorAll('.dead button, button.dead').length"),
        0,
        "it leads nowhere"
    );
    open(&mut page, "d-0002");
    has(&mut page, detail, "d-0002 is not in this memory");
    assert_eq!(page.focus(), "record-title");
    page.picture("state-gone-record");
    store
        .execute_batch("UPDATE records SET key = 'd-0002' WHERE key = 'd-0902'; ALTER TABLE chunks RENAME TO away")
        .unwrap();
    open(&mut page, "d-0004");
    has(&mut page, detail, "This record could not be read");
    has(&mut page, detail, "no such table");
    page.picture("state-read-error");
    store.execute_batch("ALTER TABLE away RENAME TO chunks").unwrap();
    page.eval("document.getElementById('again').click()");
    page.wait("!document.getElementById('again')");
    page.settle();
    has(&mut page, detail, "nobody is charged");

    // Git goes away; the record stays readable.
    std::fs::rename(dir.join(".git/HEAD"), dir.join(".git/HEAD.away")).unwrap();
    open(&mut page, "d-0005");
    has(&mut page, detail, "Git is not available");
    has(&mut page, detail, "The slowest bank needs eighteen.");
    page.picture("state-no-git");
    std::fs::rename(dir.join(".git/HEAD.away"), dir.join(".git/HEAD")).unwrap();

    // The end: nothing of the memory is left on the page or can be read again.
    v.interrupt();
    page.eval("document.querySelector('.row[data-key=\"d-0004\"]').click()");
    page.wait("!!document.getElementById('ended')");
    has(&mut page, "document.body.innerText", "This session has ended");
    assert_eq!(page.focus(), "ended");
    assert!(!page.text("document.body.textContent").contains("seat"));
    page.picture("state-ended");

    // The address the program gives to the browser: good once, and a reload goes on.
    let v = p.view(&dir, &[]);
    let opened = viewer::until("the opener", || p.opened().strip_suffix('\n').map(String::from));
    for again in [false, true] {
        page.open(&opened);
        let wrong = page
            .text("document.body.innerText")
            .contains("This address has no valid key");
        assert_eq!(wrong, again);
        if !again {
            page.reload();
            assert!(page.eval("!!document.querySelector('.row')") == true);
        }
    }
    drop(v);

    // An address of another session.
    let v = p.view(&dir, &["--json"]);
    page.open(&format!("http://{}/#key={}", v.host(), "0".repeat(64)));
    has(&mut page, "document.body.innerText", "This address has no valid key");
    // The right one, pasted into the same tab.
    page.paste(&v.url);
    assert!(page.eval("!!document.querySelector('.row')") == true);
    assert_eq!(page.trouble(), Vec::<String>::new());
}

/// An agent writes while a person reads, and parts of the memory are slow, away or broken.
#[test]
fn it_keeps_up_and_says_what_is_missing() {
    let p = Place::new();
    let dir = ferry(&p);
    std::fs::rename(p.path("port"), p.path("away")).unwrap();
    let v = p.view(&dir, &["--json"]);
    let mut page = Page::new(&p);
    page.size(1280, 800);
    page.open(&v.url);
    let results = "document.getElementById('results').innerText";
    let detail = "document.getElementById('detail').innerText";
    let has = |page: &mut Page, js: &str, text: &str| {
        let all = page.text(js);
        assert!(all.contains(text), "«{text}» in {all}");
    };
    let count = "document.getElementById('place-0').querySelector('.n').textContent";

    // Partial: what is not there, beside what is; not where nothing is missing.
    has(&mut page, results, "Not on this computer, so not listed here: port.");
    page.picture("state-partial");
    page.eval("document.getElementById('place-1').click()");
    page.settle();
    assert_eq!(page.text("document.getElementById('partial').innerText"), "");
    page.eval("document.getElementById('place-0').click()");
    page.settle();

    // Stale: the age is said, and a refresh brings the new record and keeps the place.
    assert!(page.eval("/^Read at .*\\d/.test(document.getElementById('read-at').textContent)") == true);
    page.key("/");
    page.write("held seat");
    page.key("Enter");
    page.key("ArrowDown");
    page.key("Enter");
    page.eval("document.getElementById('detail').scrollTop = 60");
    let top = page.eval("document.getElementById('detail').scrollTop");
    assert!(top.as_f64().unwrap() > 0.0);
    let (hits, before) = (texts(&page.eval(ROWS)), page.text(count));
    p.add(
        &dir,
        "booking",
        "A held seat has a number",
        "The held seat is printed.",
        New::default(),
    );
    assert_eq!(texts(&page.eval(ROWS)), hits);
    page.eval("document.getElementById('refresh').focus()");
    page.key("Enter");
    at(&mut page, "refresh");
    assert_eq!(texts(&page.eval(ROWS)), found(&p, &dir, &["held seat"]));
    assert!(texts(&page.eval(ROWS)).contains(&"d-0007#1".to_string()));
    assert_eq!(
        page.text(count).parse::<u32>().unwrap(),
        before.parse::<u32>().unwrap() + 1
    );
    assert_eq!(page.eval("document.getElementById('q').value"), "held seat");
    assert_eq!(page.eval("document.getElementById('detail').scrollTop"), top);
    assert!(
        page.text("document.querySelector('.meta').textContent")
            .starts_with("d-0004")
    );

    // Slow: it says what it reads, the way back is there, and the focus does not get lost.
    page.eval(
        "{ window.real = window.fetch; window.fetch = async (what, how) => { \
         if (what.startsWith('/api/record?')) await new Promise((r) => { window.go = r; }); \
         return window.real(what, how); }; document.getElementById('link-0').focus(); \
         document.getElementById('link-0').click(); }",
    );
    page.wait("document.getElementById('detail').innerText.includes('Reading the record')");
    assert_eq!(page.focus(), "record-title");
    assert_eq!(page.text("document.getElementById('back').textContent"), "d-0004");
    page.picture("state-loading");
    page.eval("{ window.fetch = window.real; window.go(); }");
    page.settle();
    at(&mut page, "record-title");
    has(&mut page, detail, "A seat is held for fifteen minutes");

    // The commits fail alone: the record stays, and they can be asked for again.
    page.eval(
        "window.fetch = async (what, how) => what.startsWith('/api/history?') \
         ? new Response('{\"error\":\"git is busy\"}', { status: 500 }) : window.real(what, how)",
    );
    page.key("Escape");
    has(
        &mut page,
        detail,
        "The commits could not be read: git is busy. The record itself is complete.",
    );
    has(&mut page, detail, "nobody is charged");
    page.eval("document.getElementById('again-history').scrollIntoView()");
    page.picture("state-no-commits");
    page.eval("{ window.fetch = window.real; document.getElementById('again-history').focus(); }");
    page.key("Enter");
    assert_eq!(page.focus(), "history");
    assert!(page.eval("document.querySelectorAll('.steps li').length").as_u64() > Some(0));

    // A refresh that fails says why and keeps the question.
    page.eval("window.fetch = async () => new Response('{\"error\":\"the disk is full\"}', { status: 500 })");
    page.eval("document.getElementById('refresh').click()");
    page.wait("!!document.getElementById('again')");
    has(&mut page, results, "the disk is full");
    assert_eq!(page.focus(), "again");
    page.eval("window.fetch = window.real");
    page.key("Enter");
    assert_eq!(texts(&page.eval(ROWS)), found(&p, &dir, &["held seat"]));

    // Nothing among the active records: one step to the replaced ones.
    page.key("/");
    page.write("confirmation");
    has(&mut page, results, "Nothing matches");
    page.eval("document.getElementById('wider').click()");
    page.settle();
    assert_eq!(texts(&page.eval(ROWS)), found(&p, &dir, &["confirmation", "--all"]));
    assert_eq!(page.text("document.getElementById('state').value"), "all");
    assert_eq!(page.eval("document.getElementById('q').value"), "confirmation");
    only_here(&page, &v);
}

#[test]
fn texts_that_try_to_be_markup_stay_text() {
    let p = Place::new();
    let away = TcpListener::bind("127.0.0.1:0").unwrap();
    away.set_nonblocking(true).unwrap();
    let to = format!("http://{}", away.local_addr().unwrap());
    let bad = format!(
        "<img src=\"{to}/a.png\" onerror=\"window.hit=1\"><script>window.hit=2;fetch('{to}/b')</script>\
         <iframe src=\"{to}/c\"></iframe><a href=\"javascript:window.hit=3\">x</a> ![p]({to}/d.png)"
    );
    let dir = p.project("ferry");
    std::fs::write(dir.join("<img src=x onerror=hit=4>.md"), "").unwrap();
    p.lb(
        &dir,
        &[
            "area",
            "add",
            "a",
            "--title",
            &bad,
            "--about",
            &bad,
            "--path",
            "<img src=x onerror=hit=4>.md",
        ],
    );
    let body = format!("{bad}\n\n## Why {bad}\n\n- {bad}\n\n```\n{bad}\n```");
    p.lb(
        &dir,
        &[
            "add",
            "--area",
            "a",
            "--title",
            &bad,
            "--text",
            &body,
            "--ref",
            "<img src=x onerror=hit=4>.md",
        ],
    );
    p.lb(
        &dir,
        &[
            "add",
            "--area",
            "a",
            "--title",
            "Second",
            "--text",
            "Payload two.",
            "--why",
            "d-0001",
        ],
    );
    p.lb(&dir, &["conflict", "add", "d-0001", "d-0002", "--reason", &bad]);
    p.commit(&dir, &bad);
    let v = p.view(&dir, &["--json"]);
    let mut page = Page::new(&p);
    page.size(1280, 800);
    page.open(&v.url);
    page.eval("document.querySelectorAll('.place')[1].click()");
    page.settle();
    page.eval("document.querySelector('.row').click()");
    page.settle();
    assert_eq!(page.text("document.getElementById('record-title').textContent"), bad);
    // The text is formatted, and what looks like HTML in it is there to the character. Only the
    // image, which is Markdown, is told in words.
    let shown = format!(
        "{}Image: p ({to}/d.png)",
        bad.strip_suffix(&format!("![p]({to}/d.png)")).unwrap()
    );
    let read = "[...document.querySelectorAll('.text:not(.short) :is(h3, p, li, pre)')].map((e) => e.textContent)";
    assert_eq!(
        texts(&page.eval(read)),
        [shown.clone(), format!("Why {shown}"), shown, bad.clone()]
    );
    assert_eq!(page.text("document.querySelector('.steps li > div').textContent"), bad);
    page.picture("markup-as-text");
    page.eval("document.getElementById('q').focus()");
    page.write("onerror");
    assert!(
        page.text("document.querySelector('.snippet').textContent")
            .contains("<script>")
    );
    page.key("Enter");
    page.key("Enter");
    assert_eq!(page.text("document.getElementById('record-title').textContent"), bad);
    let made = "document.querySelectorAll('img, iframe, a, body script, [onerror], [src]:not(head *)').length";
    assert_eq!(page.eval(made), 0);
    assert_eq!(page.text("typeof window.hit"), "undefined");
    page.eval("new Promise((r) => setTimeout(r, 200))");
    assert!(away.accept().is_err(), "nothing was asked from outside");
    only_here(&page, &v);
}
