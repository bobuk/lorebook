// The page of `lb view`. Everything a memory says goes into the page as text nodes: records,
// paths and hits are never read as markup. Queries and keys stay out of the address and the
// title, where a browser would remember them.
"use strict";

(() => {
  const root = document.documentElement;
  const $ = (id) => document.getElementById(id);

  // ---- the session ----

  const kept = {
    get(name) {
      try { return sessionStorage.getItem(name) || ""; } catch { return ""; }
    },
    set(name, value) {
      try { sessionStorage.setItem(name, value); } catch { /* the page works without */ }
    },
  };

  // The address brings the key, or a ticket that the opened browser changes for it once. It
  // leaves the address bar at once; sessionStorage forgets the key with the tab.
  const given = new URLSearchParams(location.hash.slice(1));
  const ticket = given.get("ticket");
  let key = ticket || given.get("key") || kept.get("key");
  if (given.get("key")) kept.set("key", key);
  if (location.hash) history.replaceState(history.state, "", "/");
  root.dataset.theme = kept.get("theme") || "system";
  // A new address pasted into this tab changes only the fragment.
  addEventListener("hashchange", () => { if (/^#(key|ticket)=/.test(location.hash)) location.reload(); });

  class Ended extends Error {}
  class Failed extends Error {
    constructor(status, message) {
      super(message);
      this.status = status;
    }
  }

  async function api(what, ask = {}) {
    const query = new URLSearchParams(Object.entries(ask).filter(([, v]) => v));
    let answer, data;
    try {
      answer = await fetch(`/api/${what}?${query}`, {
        headers: { "X-Lorebook-Key": key }, cache: "no-store", credentials: "omit", redirect: "error",
      });
      data = await answer.json();
    } catch {
      throw new Ended("gone");
    }
    if (answer.status === 403) throw new Ended("key");
    if (!answer.ok) throw new Failed(answer.status, data.error);
    return data;
  }

  // ---- making elements ----

  function el(tag, attrs = {}, ...inside) {
    const e = document.createElement(tag);
    for (const [name, value] of Object.entries(attrs)) {
      if (name === "on") {
        // Safari does not focus a button that is clicked, and the way back returns to it.
        e.addEventListener("click", () => { e.focus({ preventScroll: true }); value(); });
      }
      else if (value === true) e.setAttribute(name, "");
      else if (value !== false && value != null) e.setAttribute(name, value);
    }
    e.append(...inside.flat().filter((x) => x != null && x !== false));
    return e;
  }

  const button = (attrs, ...inside) => el("button", { type: "button", ...attrs }, ...inside);
  const keyed = (text) => el("span", { class: "key" }, text);
  const plural = (n, one, many) => `${n} ${n === 1 ? one : many}`;
  const fullKey = (memory, id) => (memory ? `${memory}:${id}` : id);

  function say(title, text, ...more) {
    return el("div", { class: "say" }, el("h2", {}, title), text && el("p", {}, text), ...more);
  }

  /** The state of a record when it is not simply active. */
  function stateTag(state, replacedBy) {
    if (!state || state === "active") return null;
    return el("span", { class: "tag" }, state === "replaced" && replacedBy === null ? "retired" : state);
  }

  // ---- where the person is ----

  // A view: q, in (this, include:NAME or every memory), area, kind, state; open: the record;
  // nav: the areas on a narrow screen. An entry of the browser's history has the view, how
  // many records were opened since the results, and what the way back is called.
  const START = { q: "", in: "", area: "", kind: "", state: "active", open: null, nav: false };
  let here = { id: 0, view: START, depth: 0, back: "" };
  let nextId = 1;
  let memory = null;
  /** Scroll and focus of every entry, in this page only. */
  const marks = new Map();
  const PANES = ["nav", "results", "detail"];

  const narrow = matchMedia("(max-width: 959px)");
  const paneOf = (view) => (view.nav ? "nav" : view.open ? "detail" : "results");

  function mark() {
    marks.set(here.id, {
      focus: document.activeElement?.id || "",
      tops: PANES.map((p) => $(p).scrollTop),
    });
  }

  /** A scroll of the record that waits for its commits to be drawn: they come last. */
  let owed = null;

  function restore() {
    const m = marks.get(here.id);
    if (!m) return false;
    PANES.forEach((p, i) => {
      // A pane that is not shown has no scroll.
      if ($(p).clientHeight) $(p).scrollTop = m.tops[i];
    });
    owed = { top: m.tops[2], got: $("detail").scrollTop };
    const e = m.focus && $(m.focus);
    if (!e) return false;
    e.focus({ preventScroll: true });
    return document.activeElement === e;
  }

  /** Goes to a view. `replace` changes the current entry; `focus` is what to focus then. */
  function go(change, { replace = false, focus = "" } = {}) {
    mark();
    owed = null;
    const view = { ...here.view, nav: false, ...change };
    if (replace) {
      here = { ...here, view };
    } else {
      const opened = view.open && !view.nav;
      const from = here.view.open;
      here = {
        id: nextId++,
        view,
        depth: opened ? here.depth + 1 : 0,
        back: opened && from ? fullKey(from.memory, from.id) : "Results",
      };
    }
    history[replace ? "replaceState" : "pushState"](here, "");
    show().then(() => { if (focus) $(focus)?.focus(); });
  }

  addEventListener("popstate", (e) => {
    if (!e.state?.view || !memory) return;
    mark();
    here = e.state;
    clearTimeout(typing);
    $("q").value = here.view.q;
    show().then(() => { restore() || (here.view.open ? $("record-title") : $("results-title"))?.focus(); });
  });

  // ---- the areas ----

  const inOf = (name) => (name == null ? "this" : `include:${name}`);

  function drawNav() {
    const list = $("nav-list");
    let n = 0;
    const many = memory.memories.length > 1;
    const place = (name, count, view, depth = 0) => {
      const current = here.view.in === view.in && here.view.area === view.area;
      const b = button({
        id: `place-${n++}`, class: "place", "aria-current": current && "true", tabindex: current ? 0 : -1,
        on: () => go({ ...view, open: null }, { focus: narrow.matches ? "results-title" : b.id }),
      }, el("span", {}, name), el("span", { class: "n" }, String(count)));
      b.style.paddingInlineStart = `${8 + 14 * Math.min(depth, 4)}px`;
      return el("li", {}, b);
    };
    const total = memory.memories.reduce((s, m) => s + m.active, 0);
    const parts = [el("ul", {}, place("All records", total, { in: "", area: "" }))];
    for (const m of memory.memories) {
      const areas = memory.areas.filter((a) => a.memory === m.name);
      if (many) parts.push(el("h2", {}, m.name === null ? "This memory" : `Included: ${m.name}`));
      const items = many ? [place("All of it", m.active, { in: inOf(m.name), area: "" })] : [];
      // Parents before their areas; an area whose parents make a circle comes at the end.
      const seen = new Set();
      const under = (parent, depth) => {
        for (const a of areas.filter((a) => a.area.parent === parent && !seen.has(a.area.key))) {
          seen.add(a.area.key);
          items.push(place(a.area.title, a.records, { in: inOf(m.name), area: a.area.key }, depth));
          under(a.area.key, depth + 1);
        }
      };
      under(null, 0);
      for (const a of areas.filter((a) => !seen.has(a.area.key))) {
        items.push(place(a.area.title, a.records, { in: inOf(m.name), area: a.area.key }));
      }
      if (items.length) parts.push(el("ul", {}, items));
      else parts.push(el("p", { class: "gone" }, "No areas yet."));
    }
    for (const name of memory.missing) {
      parts.push(el("h2", {}, `Included: ${name}`), el("p", { class: "gone" }, "Not on this computer."));
    }
    const top = $("nav").scrollTop;
    const focused = list.contains(document.activeElement) ? document.activeElement.id : "";
    list.replaceChildren(...parts);
    rove(list, ".place");
    $("nav").scrollTop = top;
    if (focused) $(focused)?.focus({ preventScroll: true });
  }

  function drawKinds() {
    $("kind").replaceChildren(el("option", { value: "" }, "Any"), ...memory.kinds.map((k) => el("option", { value: k }, k)));
  }

  /** Reads all of it again, for an agent may write meanwhile; the person stays where they are. */
  async function refresh() {
    mark();
    // An equal count is said again.
    $("count").textContent = "";
    listed = "";
    try {
      memory = await api("memory");
    } catch (e) {
      if (e instanceof Ended) return end(e);
      $("results-body").replaceChildren(trouble("The memory could not be read", e, refresh));
      $("again").focus();
      return;
    }
    drawKinds();
    await show();
    restore() || (here.view.open ? $("record-title") : $("results-title"))?.focus();
  }

  const areaOf = (view) =>
    view.area && memory.areas.find((a) => a.area.key === view.area && inOf(a.memory) === view.in);

  // ---- the results ----

  /** One tab stop for a list: the arrows move inside it, and the stop is where they left it. */
  function rove(list, what) {
    const all = [...list.querySelectorAll(what)];
    if (all.length && !all.some((e) => e.tabIndex === 0)) all[0].tabIndex = 0;
    for (const e of all) e.addEventListener("focus", () => all.forEach((x) => { x.tabIndex = x === e ? 0 : -1; }));
  }

  function step(e, list, what) {
    const all = [...list.querySelectorAll(what)];
    const at = all.indexOf(e.target.closest(what));
    const to = { ArrowDown: at + 1, ArrowUp: at - 1, Home: 0, End: all.length - 1 }[e.key];
    if (at < 0 || to === undefined) return;
    e.preventDefault();
    const next = all[to];
    if (!next) return;
    next.focus();
    next.scrollIntoView({ block: "nearest" });
  }

  /** What is in the list now: the same question keeps the list and its scroll. */
  let listed = "";
  let asked = 0;

  async function drawResults() {
    const v = here.view;
    const question = JSON.stringify([v.q, v.in, v.area, v.kind, v.state]);
    markOpen();
    if (question === listed) return;
    const turn = ++asked;
    const area = areaOf(v);
    const included = v.in.startsWith("include:") ? v.in.slice(8) : null;
    const scope = area ? area.area.title : v.in === "this" ? "This memory" : included ?? "";
    const wait = later($("results"), () => { $("count").textContent = "Reading…"; });
    const ask = { q: v.q, in: v.in, area: v.area, kind: v.kind, state: v.state };
    let rows, count, body;
    try {
      const got = await api(v.q ? "search" : "records", ask);
      if (turn !== asked) return;
      if (v.q) {
        rows = got.hits.map(hitRow);
        count = rows.length >= got.limit
          ? `The best ${got.limit} matches; narrow the search for others`
          : plural(rows.length, "match", "matches");
      } else {
        rows = got.records.map(recordRow);
        count = plural(rows.length, "record", "records");
      }
      body = rows.length ? el("ul", {}, rows.map((r) => el("li", {}, r))) : nothing(v);
      listed = question;
    } catch (e) {
      if (turn !== asked) return;
      if (e instanceof Ended) return end(e);
      count = "";
      listed = "";
      body = trouble("The results could not be read", e, () => { drawResults(); $("results-title").focus(); });
    } finally {
      wait();
    }
    $("results-title").textContent = v.q
      ? `Search: ${v.q}${scope && ` in ${scope}`}`
      : scope || "All records";
    $("count").textContent = count;
    if (listed) {
      const now = new Date().toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
      $("read-at").textContent = `Read at ${now}`;
    }
    $("partial").textContent = v.in || !memory.missing.length ? ""
      : `Not on this computer, so not listed here: ${memory.missing.join(", ")}. Get it and start lb view again.`;
    $("area-card").replaceChildren(...(area && !v.q ? areaCard(area) : []));
    $("results-body").replaceChildren(body);
    $("results").scrollTop = 0;
    rove($("results-body"), ".row");
    markOpen();
  }

  function areaCard({ memory: name, area, spec }) {
    return [
      area.about && el("p", {}, area.about),
      area.paths.length > 0 && el("p", { class: "paths" }, "Code: ", keyed(area.paths.join(", "))),
      spec && button({ id: "open-spec", class: "plain", on: () => open(name, spec) }, "Read the area spec"),
    ].filter(Boolean);
  }

  function nothing(v) {
    if (memory.memories.every((m) => m.records === 0)) {
      return say("This memory is empty", "No record is written yet. An agent adds the first decision with ",
        el("p", {}, el("code", {}, 'lb add --title "…" --text "…"')));
    }
    const narrowed = v.area || v.in || v.kind || v.state !== "active";
    const clear = narrowed && button({
      id: "clear", class: "plain",
      on: () => go({ in: "", area: "", kind: "", state: "active", open: null }, { focus: "results-title" }),
    }, "Clear the filters");
    const wider = !narrowed && button({
      id: "wider", class: "plain", on: () => go({ state: "all", open: null }, { focus: "results-title" }),
    }, "Search replaced records too");
    return v.q
      ? say("Nothing matches", narrowed
        ? "No record that passes the filters has these words."
        : "Try the words the record itself would use.", clear, wider)
      : say("No records here", "The memory has records, but none passes these filters.", clear);
  }

  function row(record, n, ...inside) {
    const at = `row-${n}`;
    return button({
      id: at, class: "row", tabindex: -1, "data-key": fullKey(record.memory, record.id),
      on: () => open(record.memory, record.id, record.heading),
    }, ...inside);
  }

  const headOf = (r, extra) => el("span", { class: "head" }, keyed(fullKey(r.memory, r.id) + (extra ?? "")),
    el("span", {}, r.kind), r.area && el("span", {}, r.area), stateTag(r.state, r.replaced_by));

  const recordRow = (r, n) => row(r, n, headOf(r), el("span", { class: "title", lang: "" }, r.title));

  function hitRow({ memory: name, id, hit }, n) {
    const r = { ...hit, memory: name, id };
    const b = row(r, n, headOf(r, `#${hit.n}`),
      el("span", { class: "title", lang: "" }, hit.heading ? `${hit.title} · ${hit.heading}` : hit.title),
      el("span", { class: "snippet", lang: "" }, hit.text));
    return b;
  }

  function markOpen() {
    const o = here.view.open;
    const now = o && fullKey(o.memory, o.id);
    for (const r of document.querySelectorAll(".row")) {
      if (r.dataset.key === now) r.setAttribute("aria-current", "true");
      else r.removeAttribute("aria-current");
    }
  }

  // ---- a record ----

  function open(name, id, heading) {
    const o = here.view.open;
    if (o && !narrow.matches && o.memory === name && o.id === id && o.heading === heading) $("record-title")?.focus();
    else go({ open: { memory: name, id, heading } }, { focus: "record-title" });
  }

  /** Headings that say why, in the languages of the search. */
  const WHY = /^((why|reasons?|rationale|because)\b|почему|зачем|причин[аы]|обоснование)/i;

  /** The text as it was written, every character of it; only the look of its lines differs. */
  function prose(text) {
    const box = el("div", { class: "text", lang: "" });
    let part = el("div", { class: "part" });
    let block = null;
    let fence = "";
    const add = (look, line) => {
      if (!block || block.className !== look || look === "li" || look === "h") {
        block = el("div", { class: look });
        part.append(block);
      }
      block.append(line);
    };
    for (const line of text.match(/[^\n]*\n|[^\n]+$/g) ?? []) {
      const edge = /^\s*(```|~~~)/.exec(line)?.[1];
      if (fence || edge) {
        add("code", line);
        if (!fence) fence = edge;
        else if (edge === fence) { fence = ""; block = null; }
        continue;
      }
      const [, sign, heading] = /^(#{1,6}\s+)(.*?)\s*$/.exec(line) ?? [];
      if (sign) {
        if (part.childNodes.length) box.append(part);
        part = el("div", { class: WHY.test(heading) ? "part reason" : "part", tabindex: -1 });
        part.dataset.heading = heading;
        block = null;
        add("h", el("span", { class: "sign" }, sign));
        block.append(line.slice(sign.length));
      } else if (!line.trim()) {
        add("gap", line);
      } else {
        add(/^\s*([-*+]|\d+[.)])\s/.test(line) ? "li" : "p", line);
      }
    }
    box.append(part);
    return box;
  }

  function linkTo(name, r, n, how) {
    const inside = [keyed(fullKey(name, r.id)),
      r.title === null ? el("span", {}, "is not in this memory") : el("span", { class: "name", lang: "" }, r.title),
      " ", stateTag(r.state), how && el("div", { class: "how" }, how)];
    if (r.title === null) return el("li", {}, el("div", { class: "link dead" }, ...inside));
    return el("li", {}, button({ id: `link-${n}`, class: "link", on: () => open(name, r.id) }, ...inside));
  }

  const section = (id, title, ...inside) =>
    el("section", { "aria-labelledby": id }, el("h2", { id }, title), ...inside);

  let reading = 0;

  async function drawDetail() {
    const box = $("detail");
    const o = here.view.open;
    const turn = ++reading;
    if (!o) {
      box.replaceChildren(say("Choose a record", "Its text, its reason and its links open here.",
        el("div", { class: "hints" },
          ...[["/", "search"], ["↑ ↓", "move in a list"], ["Enter", "open"], ["Esc", "go back"]]
            .flatMap(([k, what]) => [el("span", {}, el("kbd", {}, k)), el("span", {}, what)]))));
      return;
    }
    const wait = later(box, () => {
      const had = box.contains(document.activeElement);
      box.replaceChildren(trailBack(), titled(say("Reading the record…")));
      if (had) $("record-title").focus();
    });
    let inside;
    let page = null;
    try {
      page = await api("record", { memory: o.memory, id: o.id });
      if (turn !== reading) return;
      inside = recordParts(page, o);
    } catch (e) {
      if (turn !== reading) return;
      if (e instanceof Ended) return end(e);
      inside = e.status === 404
        ? [say(`${fullKey(o.memory, o.id)} is not in this memory`,
          "It may have a new number, or this checkout does not have it. Refresh to see the records of now.",
          button({ id: "refresh-gone", class: "plain", on: refresh }, "Refresh"))]
        : [trouble("This record could not be read", e, () => { drawDetail().then(() => $("record-title")?.focus()); })];
      titled(inside[0]);
    } finally {
      wait();
    }
    box.replaceChildren(trailBack(), ...inside);
    box.scrollTop = 0;
    if (page) drawHistory(o, turn);
  }

  /** A message in the place of a record takes the focus as its title does. */
  function titled(message) {
    const title = message.querySelector("h2");
    title.id = "record-title";
    title.tabIndex = -1;
    return message;
  }

  function trailBack() {
    return el("div", { class: "trail" },
      here.depth > 0 && button({ id: "back", class: "back", on: () => history.back() }, here.back),
      here.depth > 1 && button({ id: "to-results", class: "plain", on: () => history.go(-here.depth) }, "Results"),
      here.depth === 0 && button({ id: "to-results", class: "plain", on: () => go({ open: null }, { focus: "results-title" }) }, "Results"));
  }

  function recordParts(page, o) {
    const r = page.record;
    let n = 0;
    const link = (x, how) => linkTo(page.memory, x, n++, how);
    const own = (k) => (page.memory && k.startsWith(`${page.memory}:`) ? k.slice(page.memory.length + 1) : k);
    const area = memory.areas.find((a) => a.memory === page.memory && a.area.key === r.area);
    const parts = [
      el("p", { class: "meta" }, keyed(r.key), el("span", {}, r.kind), area && el("span", {}, area.area.title),
        el("span", {}, r.at.slice(0, 10)), r.adr && el("span", {}, "ADR"), stateTag(r.state, r.replaced_by)),
      el("h1", { id: "record-title", tabindex: -1, lang: "" }, r.title),
    ];
    if (r.state === "replaced") {
      const by = page.chain.find((c) => c.id === r.replaced_by);
      parts.push(r.replaced_by
        ? el("div", { class: "note" }, "This record no longer holds. It was replaced by:",
          el("ul", { class: "links" }, link(by ?? { id: r.replaced_by, title: null })))
        : el("p", { class: "note" }, "This record was retired. Nothing replaces it."));
    }
    const text = prose(r.body);
    if (o.heading) {
      const found = [...text.querySelectorAll(".part")].find((p) => p.dataset.heading === o.heading);
      if (found) {
        parts.push(button({
          id: "to-match", class: "plain",
          on: () => { found.scrollIntoView({ block: "start" }); found.focus({ preventScroll: true }); },
        }, `Go to the match: ${o.heading}`));
      }
    }
    if (page.why.length) {
      parts.push(section("s-why", "Because of", el("ul", { class: "links" }, page.why.map((x) => link(x)))));
    }
    parts.push(section("s-text", "Text",
      r.short && el("div", { class: "text short", lang: "" }, r.short), text));
    const already = new Set(page.why.map((x) => x.id));
    const named = page.named.filter((x) => !already.has(x.id));
    if (named.length) {
      parts.push(section("s-named", "Named in the text", el("ul", { class: "links" }, named.map((x) => link(x)))));
    }
    if (page.conflicts.length) {
      parts.push(section("s-conflicts", "Contradicts", el("ul", { class: "links" }, page.conflicts.map((c) =>
        link({ id: own(c.other), title: c.other_title },
          `${c.state === "open" ? "Open" : "Settled"}: ${c.reason}${c.closed_by.map((x) => closure(x)).join("")}`)))));
    }
    if (page.chain.length) {
      parts.push(section("s-chain", "Replacements, oldest first", el("ol", { class: "links" }, page.chain.map((c) =>
        c.id === page.id
          ? el("li", {}, el("div", { class: "link", "aria-current": "true" }, keyed(r.key), "this record ", el("span", { class: "how" }, r.at.slice(0, 10))))
          : link(c, c.at?.slice(0, 10))))));
    }
    if (page.linked_from.length) {
      const how = { why: "gives this record as its reason", replaces: "replaces this record" };
      parts.push(section("s-from", "Linked from", el("ul", { class: "links" },
        page.linked_from.map((x) => link(x, how[x.link] ?? x.link)))));
    }
    if (r.refs.length) {
      parts.push(section("s-code", "Code", el("ul", {}, r.refs.map((x) => el("li", {}, keyed(x))))));
    }
    parts.push(section("s-history", "Commits", el("div", { id: "history", tabindex: -1, "aria-live": "polite" }, el("p", { class: "quiet" }, "Reading git…"))));
    const facts = [
      ["Memory", page.memory ?? "this one"], ["Area", r.area ?? "none"], ["Version", r.version],
      ["Written by", r.human ? `${r.author}, in the person's words` : r.author], ["Date", r.at],
      r.extra?.import_path && ["Imported from", r.extra.import_path],
      !page.exported && ["Stored", "on this computer only"],
    ].filter(Boolean);
    parts.push(section("s-facts", "About this record", el("dl", { class: "facts" },
      facts.flatMap(([k, v]) => [el("dt", {}, k), el("dd", {}, String(v))]))));
    return parts;
  }

  function closure(c) {
    if (c.why === "compatible") return ` Both hold: ${c.explanation}`;
    if (c.why === "replaced") return ` ${c.key} was replaced by ${c.by}.`;
    return c.why === "retired" ? ` ${c.key} was retired.` : ` ${c.key} is not in this checkout.`;
  }

  async function drawHistory(o, turn) {
    const box = $("history");
    const quiet = (text) => el("p", { class: "quiet" }, text);
    let inside;
    try {
      const past = await api("history", { memory: o.memory, id: o.id });
      if (turn !== reading) return;
      box.dataset.state = past.state;
      inside = {
        committed: () => [
          !past.current && quiet("The version shown here is not committed yet."),
          el("ol", { class: "steps" }, past.steps.map((s) => el("li", {},
            el("div", {}, s.commit.subject || "(no message)"),
            el("div", { class: "quiet" }, s.commit.date, " · ", keyed(s.commit.id.slice(0, 10)),
              " · ", keyed(s.version ?? "removed"))))),
        ],
        uncommitted: () => [quiet("Not committed yet: git has no commit with this record.")],
        local: () => [quiet("Records of this kind stay on this computer, so git never has them.")],
        unavailable: () => [quiet(`Git is not available: ${past.reason}. The record itself is complete.`)],
      }[past.state]();
    } catch (e) {
      if (turn !== reading) return;
      if (e instanceof Ended) return end(e);
      box.dataset.state = "error";
      inside = [quiet(`The commits could not be read: ${e.message}. The record itself is complete.`), button({
        id: "again-history", class: "plain",
        on: () => {
          box.replaceChildren(quiet("Reading git…"));
          box.focus();
          drawHistory(o, turn);
        },
      }, "Try again")];
    }
    box.replaceChildren(...inside.filter(Boolean));
    if (owed && $("detail").scrollTop === owed.got) $("detail").scrollTop = owed.top;
    owed = null;
  }

  // ---- trouble ----

  function trouble(title, e, again) {
    return say(title, e.message, button({ id: "again", class: "plain", on: again }, "Try again"));
  }

  /** Runs `slow` only when the work is not done soon; the returned function ends the wait. */
  function later(box, slow) {
    box.setAttribute("aria-busy", "true");
    const timer = setTimeout(slow, 250);
    return () => { clearTimeout(timer); box.removeAttribute("aria-busy"); };
  }

  let over = false;

  /** Nothing can be read any more: the memory leaves the page too. */
  function end(e) {
    if (over) return;
    over = true;
    const wrong = e.message === "key";
    const box = el("section", { id: "ended", role: "alert", tabindex: -1 },
      el("h1", {}, wrong ? "This address has no valid key" : "This session has ended"),
      el("p", {}, wrong
        ? "Open the whole address that lb view printed, with the part after #. An address of an earlier lb view does not work any more."
        : "lb view is not running any more, so the memory cannot be read here. Run lb view again and open the new address."));
    $("panes").replaceChildren(box);
    $("panes").style.display = "block";
    $("search").hidden = true;
    $("skip").remove();
    box.focus();
  }

  // ---- all together ----

  async function show() {
    if (over) return;
    const v = here.view;
    document.body.dataset.pane = paneOf(v);
    if ($("q").value !== v.q && document.activeElement !== $("q")) $("q").value = v.q;
    $("kind").value = v.kind;
    $("state").value = v.state;
    const area = areaOf(v);
    $("open-nav").textContent = `Areas: ${area ? area.area.title : v.in === "" ? "all" : v.in === "this" ? "this memory" : v.in.slice(8)}`;
    drawNav();
    await Promise.all([drawResults(), drawDetail()]);
  }

  function narrowTo(change, focus) {
    clearTimeout(typing);
    go({ q: $("q").value.trim(), open: null, ...change }, { focus });
  }

  let typing = 0;

  function searched() {
    clearTimeout(typing);
    const q = $("q").value.trim();
    const v = here.view;
    if (q === v.q && !v.open && !v.nav) return;
    // Every letter is not a step to go back over: only the first one is.
    go({ q, open: null }, { replace: !v.open && !v.nav && v.q !== "" });
  }

  function keys(e) {
    if (e.ctrlKey || e.metaKey || e.altKey || over) return;
    const field = e.target.closest?.("input, select, textarea");
    if (e.key === "/" && !field) {
      e.preventDefault();
      $("q").focus();
      $("q").select();
    } else if (e.key === "Escape" && !field) {
      if (here.view.nav || here.depth > 0) {
        e.preventDefault();
        history.back();
      }
    } else if (e.target.closest?.(".row")) {
      step(e, $("results-body"), ".row");
    } else if (e.target.closest?.(".place")) {
      step(e, $("nav-list"), ".place");
    } else if (e.target === $("q") && e.key === "ArrowDown") {
      const first = $("results-body").querySelector(".row");
      if (first && $("results").clientHeight) {
        e.preventDefault();
        first.focus();
      }
    }
  }

  async function start() {
    $("theme").value = root.dataset.theme;
    $("theme").addEventListener("change", (e) => {
      root.dataset.theme = e.target.value;
      kept.set("theme", e.target.value);
    });
    try {
      if (ticket) {
        key = (await api("session")).key;
        kept.set("key", key);
      }
      memory = await api("memory");
    } catch (e) {
      if (e instanceof Ended) return end(e);
      $("results-body").replaceChildren(trouble("The memory could not be read", e, () => location.reload()));
      return;
    }
    $("brand").textContent = memory.project || "lorebook";
    $("brand").title = memory.project;
    drawKinds();
    $("refresh").addEventListener("click", () => { $("refresh").focus({ preventScroll: true }); refresh(); });
    $("search").addEventListener("submit", (e) => {
      e.preventDefault();
      searched();
      // The list may still be on its way.
      drawResults().then(() => ($("results-body").querySelector(".row") ?? $("results-title")).focus());
    });
    $("q").addEventListener("input", () => { clearTimeout(typing); typing = setTimeout(searched, 200); });
    $("kind").addEventListener("change", (e) => narrowTo({ kind: e.target.value }));
    $("state").addEventListener("change", (e) => narrowTo({ state: e.target.value }));
    $("open-nav").addEventListener("click", () => {
      go({ nav: true, open: null });
      $("nav-list").querySelector('.place[tabindex="0"]')?.focus();
    });
    $("nav-back").addEventListener("click", () => history.back());
    $("skip").addEventListener("click", () => {
      if (here.view.open || here.view.nav) go({ open: null }, { focus: "results-title" });
      else $("results-title").focus();
    });
    addEventListener("keydown", keys);
    addEventListener("focus", () => { fetch("/style.css", { cache: "no-store" }).catch(() => end(new Ended("gone"))); });
    if (history.state?.view) {
      here = history.state;
      nextId = here.id + 1;
    }
    history.replaceState(here, "");
    await show();
  }

  addEventListener("DOMContentLoaded", start);
})();
