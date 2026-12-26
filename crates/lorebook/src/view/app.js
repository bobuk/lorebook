// The page of `lb view`. Everything a memory says goes into the page as text nodes, never as
// HTML: the Markdown of a record becomes elements that this file makes, and titles, paths and
// hits stay plain. Queries and keys stay out of the address and the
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
    // One by one: a long text has more parts than a call may have arguments.
    for (const x of inside.flat()) if (x != null && x !== false) e.append(x);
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

  // ---- the text of a record ----

  // Markdown becomes elements that are made here, one by one, and every character of the record
  // goes in as text: nothing is ever parsed as HTML. What is not understood stays as written.

  /** Headings that say why, in the languages of the search. */
  const WHY = /^((why|reasons?|rationale|because)\b|почему|зачем|причин[аы]|обоснование)/i;
  /** Quotes and lists inside each other, and emphasis inside emphasis; what is deeper is text. */
  const DEEPEST = 12;
  const HEADING = /^ {0,3}(#{1,6})(?:[ \t]+(.*))?$/;
  const FENCE = /^[ \t]*(`{3,}|~{3,})(.*)$/;
  const QUOTE = /^ {0,3}>[ \t]?/;
  const ITEM = /^( {0,3})([-*+]|(\d{1,9})[.)])([ \t]+|$)/;
  /** What opens a block of HTML. It is shown as it is, up to its end or to an empty line. */
  const HTML = new RegExp("^ {0,3}<(?:(script|pre|style|textarea)(?=[\\s>]|$)|(!--)|[?]|![a-z]|/?(?:address|article|"
    + "aside|base|body|center|dd|details|dialog|div|dl|dt|embed|fieldset|figcaption|figure|footer|form|frame|frameset|"
    + "h[1-6]|head|header|hr|html|iframe|legend|li|link|main|menu|meta|nav|object|ol|optgroup|option|p|param|section|"
    + "source|summary|svg|table|tbody|td|tfoot|th|thead|title|tr|track|ul|video)(?=[\\s/>]|$))", "i");

  const isBlank = (line) => !line.trim();
  const isRule = (line) => /^ {0,3}[-*_]/.test(line) && /^(-{3,}|\*{3,}|_{3,})$/.test(line.replace(/[ \t]/g, ""));

  function fenceOf(line) {
    const [, sign, info] = FENCE.exec(line) ?? [];
    return sign && !(sign[0] === "`" && info.includes("`")) ? sign : "";
  }
  const isFenceEnd = (line, sign) => {
    const t = line.trim();
    return t.length >= sign.length && t === sign[0].repeat(t.length);
  };

  /** Columns of white space before the text of a line; a tab goes to the next fourth one. */
  function indentOf(line) {
    let n = 0;
    for (const c of line) {
      if (c === " ") n += 1;
      else if (c === "\t") n += 4 - (n % 4);
      else break;
    }
    return n;
  }

  /** The line without its first `n` columns of white space, or without what it has of them. */
  function dedent(line, n) {
    let at = 0, col = 0;
    for (; col < n && (line[at] === " " || line[at] === "\t"); at++) col += line[at] === "\t" ? 4 - (col % 4) : 1;
    return " ".repeat(Math.max(0, col - n)) + line.slice(at);
  }

  /** The cells of a row of a table; `\|` is a bar inside a cell. */
  function cellsOf(line) {
    const cells = [""];
    const t = line.trim();
    for (let i = t[0] === "|" ? 1 : 0; i < t.length; i++) {
      if (t[i] === "\\" && t[i + 1] === "|") cells[cells.length - 1] += t[++i];
      else if (t[i] === "\\" && i + 1 < t.length) cells[cells.length - 1] += t[i] + t[++i];
      else if (t[i] !== "|") cells[cells.length - 1] += t[i];
      else if (i < t.length - 1) cells.push("");
    }
    return cells.map((c) => c.trim());
  }

  /** The sides of the columns when a table starts here, else null. */
  function tableAt(lines, i) {
    const rule = lines[i + 1];
    if (!lines[i].includes("|") || !rule?.includes("|")) return null;
    const signs = cellsOf(rule);
    if (!signs.every((c) => /^:?-+:?$/.test(c)) || signs.length !== cellsOf(lines[i]).length) return null;
    return signs.map((c) => (c.endsWith(":") ? (c[0] === ":" ? "center" : "right") : ""));
  }

  /** Whether a block starts at this line, which ends the paragraph before it. */
  function startsAt(lines, i) {
    const line = lines[i];
    const item = ITEM.exec(line);
    return HEADING.test(line) || !!fenceOf(line) || QUOTE.test(line) || isRule(line) || HTML.test(line)
      || (!!item && item[0].length < line.length && (!item[3] || Number(item[3]) === 1)) || !!tableAt(lines, i);
  }

  /** The lines as blocks. */
  function blocksOf(lines, depth = 0) {
    const out = [];
    let i = 0;
    while (i < lines.length) {
      const line = lines[i];
      const sign = fenceOf(line);
      const heading = HEADING.exec(line);
      const html = HTML.exec(line);
      const sides = tableAt(lines, i);
      if (isBlank(line)) {
        i++;
      } else if (sign) {
        const code = [];
        const by = indentOf(line);
        for (i++; i < lines.length && !isFenceEnd(lines[i], sign); i++) code.push(dedent(lines[i], by));
        i++;
        out.push({ is: "code", text: code.join("\n") });
      } else if (indentOf(line) >= 4) {
        const code = [];
        for (; i < lines.length && (isBlank(lines[i]) || indentOf(lines[i]) >= 4); i++) code.push(dedent(lines[i], 4));
        out.push({ is: "code", text: code.join("\n").trimEnd() });
      } else if (heading) {
        out.push({ is: "heading", level: heading[1].length, text: (heading[2] ?? "").trim() });
        i++;
      } else if (isRule(line)) {
        out.push({ is: "rule" });
        i++;
      } else if (html) {
        const end = html[1] ? `</${html[1].toLowerCase()}>` : html[2] ? "-->" : "";
        const raw = [];
        for (let over = false; i < lines.length && !over && (end || !isBlank(lines[i])); i++) {
          raw.push(lines[i]);
          over = !!end && lines[i].toLowerCase().includes(end);
        }
        out.push({ is: "html", text: raw.join("\n") });
      } else if (depth < DEEPEST && QUOTE.test(line)) {
        const inside = [];
        for (; i < lines.length && !isBlank(lines[i]); i++) {
          if (!QUOTE.test(lines[i]) && (isBlank(inside.at(-1)) || startsAt(lines, i))) break;
          inside.push(lines[i].replace(QUOTE, ""));
        }
        out.push({ is: "quote", inside: blocksOf(inside, depth + 1) });
      } else if (depth < DEEPEST && ITEM.test(line)) {
        const list = listAt(lines, i, depth);
        out.push(list.block);
        i = list.end;
      } else if (sides) {
        const rows = [];
        const head = cellsOf(line);
        for (i += 2; i < lines.length && !isBlank(lines[i]) && !startsAt(lines, i); i++) rows.push(cellsOf(lines[i]));
        out.push({ is: "table", head, sides, rows });
      } else {
        const text = [line];
        for (i++; i < lines.length && !isBlank(lines[i]) && !startsAt(lines, i); i++) text.push(lines[i]);
        out.push({ is: "text", text: text.map((l) => l.trimStart()).join("\n").trimEnd() });
      }
    }
    return out;
  }

  function listAt(lines, i, depth) {
    const [, , first, number] = ITEM.exec(lines[i]);
    const items = [];
    let width = 0, sign = "", loose = false, gap = false;
    for (; i < lines.length; i++) {
      const line = lines[i];
      const item = items.at(-1);
      const next = ITEM.exec(line);
      if (isBlank(line)) {
        item.push("");
        gap = true;
        continue;
      }
      if (item && indentOf(line) >= width) {
        const own = dedent(line, width);
        item.push(own);
        if (sign) sign = isFenceEnd(own, sign) ? "" : sign;
        else sign = fenceOf(own);
      } else if (next && next[2].at(-1) === first.at(-1) && !isRule(line)) {
        loose ||= gap;
        const before = next[1].length + next[2].length;
        const after = indentOf(line.slice(before));
        // More than four columns are code inside the item.
        width = before + (after > 4 || before + next[4].length === line.length ? 1 : after);
        items.push([dedent(line.slice(before), width - before)]);
        sign = fenceOf(items.at(-1)[0]);
      } else if (!sign && !gap && !startsAt(lines, i)) {
        item.push(line);
      } else {
        break;
      }
      gap = false;
    }
    const inside = items.map((l) => blocksOf(l, depth + 1));
    loose ||= inside.some((b) => b.filter((x) => x.is === "text").length > 1);
    return { end: i, block: { is: "list", start: number && Number(number), loose, inside } };
  }

  /** The only addresses outside that the page links to. */
  const OUTSIDE = new Set(["http:", "https:", "mailto:"]);

  /** The address as the browser will read it, or "" when it does not lead outside by one of them. */
  function outside(to) {
    // The browser drops these, and then javascript: may be behind them.
    if (/[\p{Cc}\p{Cf}\p{Z}]/u.test(to)) return "";
    let url;
    try { url = new URL(to); } catch { return ""; }
    return OUTSIDE.has(url.protocol) ? url.href : "";
  }

  const quoted = (text) => text.replace(/[\\^$.*+?()[\]{}|]/g, "\\$&");
  const brief = (to) => (to.length > 120 ? `${to.slice(0, 120)}…` : to);
  const plain = (text) => text.replace(/\\([!-/:-@[-`{-~])/g, "$1");
  /** The rest of a link after its label: the address, bare or in <>, and a title. */
  const TARGET = /\(\s{0,9}(?:<([^<>\n]*)>|((?:[^\s()<>\\]|\\.|\((?:[^\s()<>\\]|\\.)*\))*))(?:\s{1,9}(?:"(?:[^"\\]|\\.)*"|'(?:[^'\\]|\\.)*'))?\s{0,9}\)/y;
  const TAG = /<[/]?[a-z][a-z0-9:-]*(?:[^<>"']|"[^"]*"|'[^']*')*>|<[!?][^<>]*>/iy;
  /** What is inside these is no text for a reader, so it is not read as Markdown either. */
  const RAW = /<(script|style|textarea)(?=[\s>])[^]{0,9999}?<[/]\1>/iy;
  const KEYED = /\[\[([^[\]\n|]{1,200})(?:\|([^[\]\n]{1,200}))?\]\]/y;
  const ADDRESS = /<([a-z][a-z0-9+.-]{1,31}:[^\s<>]*)>/iy;

  /**
   * The text of one record. `targets` are the records its keys lead to, as lb looked them up in
   * the memory of the record; a key that is not among them stays text.
   */
  function writer(targets) {
    const known = new Map(targets.map((t) => [t.text, t]));
    const keys = [...known.keys()].sort((a, b) => b.length - a.length).map(quoted).join("|");
    // A key inside a path, an address or a longer word is no link, nor is one of an unknown memory.
    const some = keys && `|(?<![\\p{L}\\p{N}:/.\\\\@-]|[\\p{L}\\p{N}]_)(?:${keys})(?![\\p{L}\\p{N}-]|_[\\p{L}\\p{N}]|[/@]|[.:][\\p{L}\\p{N}])`;
    const special = new RegExp(`[\\\\\`<![*_~\\n]|(?<![\\p{L}\\p{N}_])(?:https?://|mailto:)[^\\s<>"'\`[\\]\\\\|]+${some}`, "gu");
    let links = 0, scrolls = 0;

    const toRecord = (t, label) => button({
      id: `ref-${links++}`, class: "ref", title: `${fullKey(t.memory, t.id)} · ${t.title}`, on: () => open(t.memory, t.id),
    }, label);

    const toOutside = (href, inside) => el("a", {
      id: `out-${links++}`, href, title: href, target: "_blank", rel: "noopener noreferrer", referrerpolicy: "no-referrer",
    }, inside);

    /** A line of text as elements. A link has no other link inside. */
    function inline(text, linked = false) {
      // Open emphasis: every level has its sign and what was written since.
      const levels = [{ sign: "", n: 0, inside: [] }];
      const add = (x) => {
        const to = levels.at(-1).inside;
        if (typeof x === "string" && typeof to.at(-1) === "string") to[to.length - 1] += x;
        else if (x !== "") to.push(x);
      };
      const close = (to) => {
        while (levels.length > to) {
          const { sign, n, inside } = levels.pop();
          add(sign.repeat(n));
          inside.forEach(add);
        }
      };

      const ticks = new Map();
      for (const m of text.matchAll(/`+/g)) ticks.set(m[0].length, m.index);
      /** The end of the code that starts here, or -1. */
      const codeEnd = (i, n) => {
        if ((ticks.get(n) ?? -1) <= i) return -1;
        const run = /`+/g;
        run.lastIndex = i + n;
        for (let m = run.exec(text); m; m = run.exec(text)) if (m[0].length === n) return m.index;
        return -1;
      };
      const runAt = (i) => {
        let end = i + 1;
        while (text[end] === text[i]) end++;
        return end - i;
      };

      let pairs = null;
      /** The bracket that closes this one. Brackets in code do not count. */
      const pairOf = (i) => {
        if (!pairs) {
          pairs = new Map();
          const waiting = [];
          for (let j = 0; j < text.length; j++) {
            if (text[j] === "\\") j++;
            else if (text[j] === "[") waiting.push(j);
            else if (text[j] === "]" && waiting.length) pairs.set(waiting.pop(), j);
            else if (text[j] === "`") {
              const n = runAt(j);
              const end = codeEnd(j, n);
              j = (end < 0 ? j : end) + n - 1;
            }
          }
        }
        return pairs.get(i) ?? -1;
      };
      const match = (what, i) => { what.lastIndex = i; return what.exec(text); };

      const emphasis = (i, n) => {
        const sign = text[i];
        const [before, after] = [text[i - 1] ?? " ", text[i + n] ?? " "];
        const space = /\s/, mark = /[\p{P}\p{S}]/u;
        const left = !space.test(after) && (!mark.test(after) || space.test(before) || mark.test(before));
        const right = !space.test(before) && (!mark.test(before) || space.test(after) || mark.test(after));
        const word = sign === "_";
        const opens = left && (!word || !right || mark.test(before));
        const closes = right && (!word || !left || mark.test(after));
        let rest = n;
        while (closes && rest) {
          const fits = (l) => l.sign === sign && !((opens || l.both) && (l.all + n) % 3 === 0 && (l.all % 3 || n % 3));
          const at = levels.findLastIndex(fits);
          if (at < 0) break;
          close(at + 1);
          const level = levels.at(-1);
          const use = Math.min(level.n, rest, 2);
          const made = el(use === 2 ? "strong" : "em", {}, level.inside);
          level.n -= use;
          rest -= use;
          level.inside = [made];
          if (!level.n) {
            levels.pop();
            add(made);
          }
        }
        if (rest && opens && levels.length <= DEEPEST) levels.push({ sign, n: rest, all: n, both: closes, inside: [] });
        else if (rest) add(sign.repeat(rest));
      };

      /** Writes what starts at `i` and says where it ends. */
      const at = (i, found) => {
        const c = text[i];
        if (known.has(found)) {
          add(linked ? found : toRecord(known.get(found), found));
          return i + found.length;
        }
        if (found.length > 1) {
          // Signs at the end belong to the sentence, and so does a bracket that nothing opened.
          const count = (sign) => found.split(sign).length - 1;
          let spare = count(")") - count("(");
          let end = found.length;
          for (; end > 1; end--) {
            if (found[end - 1] === ")" ? spare-- <= 0 : !".,;:!?*_~".includes(found[end - 1])) break;
          }
          const to = found.slice(0, end);
          const href = !linked && outside(to);
          add(href ? toOutside(href, to) : to);
          return i + to.length;
        }
        if (c === "\\") {
          if (text[i + 1] === "\n") add(el("br"));
          else if (/[!-/:-@[-`{-~]/.test(text[i + 1] ?? "")) add(text[i + 1]);
          else return add(c), i + 1;
          return i + 2;
        }
        if (c === "\n") {
          const last = levels.at(-1).inside.at(-1);
          add(typeof last === "string" && last.endsWith("  ") ? el("br") : "\n");
          return i + 1;
        }
        if (c === "`") {
          const n = runAt(i);
          const end = codeEnd(i, n);
          if (end < 0) return add("`".repeat(n)), i + n;
          const code = text.slice(i + n, end).replace(/\n/g, " ");
          add(el("code", {}, /^ .*[^ ].* $/.test(code) ? code.slice(1, -1) : code));
          return end + n;
        }
        if (c === "<") {
          const address = match(ADDRESS, i);
          const href = address && !linked && outside(address[1]);
          const raw = address ?? match(RAW, i) ?? match(TAG, i);
          add(href ? toOutside(href, address[1]) : raw ? raw[0] : c);
          return i + (raw ? raw[0].length : 1);
        }
        if (c === "[" || (c === "!" && text[i + 1] === "[")) {
          const image = c === "!";
          const key = !image && match(KEYED, i);
          if (key) {
            const t = known.get(key[1].trim().replace(/#\d+$/, ""));
            add(t && !linked ? toRecord(t, (key[2] ?? key[1]).trim()) : key[0]);
            return i + key[0].length;
          }
          const start = image ? i + 2 : i + 1;
          const end = pairOf(start - 1);
          const target = end >= 0 && match(TARGET, end + 1);
          if (!target || (linked && !image)) return add(image ? "![" : c), start;
          const label = text.slice(start, end);
          const to = target[1] ?? plain(target[2]);
          const href = !image && outside(to);
          // An image is never asked for, and an address that is not allowed is no link: both are said.
          if (image) add(el("span", { class: "image" }, `Image: ${plain(label) || "no description"}`, to && ` (${brief(to)})`));
          else if (href) add(toOutside(href, inline(label || href, true)));
          else add(el("span", { class: "unlinked" }, inline(label, true), ` (${brief(to)})`));
          return target.index + target[0].length;
        }
        const n = runAt(i);
        if (c === "*" || c === "_") emphasis(i, n);
        else add(c.repeat(n));
        return i + n;
      };

      let i = 0;
      while (i < text.length) {
        const next = match(special, i);
        add(text.slice(i, next?.index ?? text.length));
        i = next ? at(next.index, next[0]) : text.length;
      }
      close(1);
      return levels[0].inside;
    }

    /** What may be wider than the page scrolls by itself, see `reachable`. */
    const wide = (tag, label, ...inside) =>
      el(tag, { id: `wide-${scrolls++}`, class: "wide", role: "group", "aria-label": label }, ...inside);

    /** One block. `top` is the largest heading of the text: it comes right under the section's own. */
    function draw(b, top) {
      const within = (inside) => inside.map((x) => draw(x, top));
      switch (b.is) {
        case "heading": {
          const level = Math.max(3, 3 + b.level - top);
          const text = b.text.replace(/(?:^|(?<![ \t])[ \t]+)#+$/, "");
          return el(`h${Math.min(level, 6)}`, { "aria-level": level > 6 && level }, inline(text));
        }
        case "code": return wide("pre", "Code", el("code", {}, b.text));
        case "rule": return el("hr");
        case "html": return el("p", { class: "html" }, b.text);
        case "quote": return el("blockquote", {}, within(b.inside));
        case "list": {
          const items = b.inside.map((inside) =>
            el("li", {}, inside.flatMap((x) => (x.is === "text" && !b.loose ? inline(x.text) : draw(x, top)))));
          return b.start == null ? el("ul", {}, items) : el("ol", { start: b.start !== 1 && b.start }, items);
        }
        case "table": {
          const cells = (tag, row) => el("tr", {}, row.map((c, n) =>
            el(tag, { class: b.sides[n] || false, scope: tag === "th" && "col" }, inline(c))));
          return wide("div", "Table", el("table", {}, el("thead", {}, cells("th", b.head)),
            b.rows.length > 0 && el("tbody", {}, b.rows.map((r) => cells("td", r)))));
        }
        default: return el("p", {}, inline(b.text));
      }
    }

    /** Markdown as a box with a part for every heading. */
    return (text, look = "text") => {
      const blocks = blocksOf(text.split(/\r?\n/));
      const top = Math.min(6, ...blocks.filter((b) => b.is === "heading").map((b) => b.level));
      const box = el("div", { class: look, lang: "" });
      let part = el("div", { class: "part" });
      for (const b of blocks) {
        const made = draw(b, top);
        if (b.is === "heading") {
          if (part.childNodes.length) box.append(part);
          part = el("div", { class: WHY.test(made.textContent) ? "part reason" : "part", tabindex: -1 });
          part.dataset.heading = b.text;
        }
        part.append(made);
      }
      box.append(part);
      return box;
    };
  }

  /** A box that scrolls sideways is a stop of the Tab key, one that shows everything is not. */
  function reachable(box) {
    if (box.scrollWidth > box.clientWidth) box.tabIndex = 0;
    else if (box !== document.activeElement) box.removeAttribute("tabindex");
  }
  const resized = new ResizeObserver((all) => all.forEach((e) => reachable(e.target)));

  function watchWide() {
    resized.disconnect();
    for (const box of $("detail").querySelectorAll(".wide")) {
      reachable(box);
      resized.observe(box);
    }
  }

  // ---- a record ----

  function open(name, id, heading) {
    const o = here.view.open;
    if (o && !narrow.matches && o.memory === name && o.id === id && o.heading === heading) $("record-title")?.focus();
    else go({ open: { memory: name, id, heading } }, { focus: "record-title" });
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
    watchWide();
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
    const write = writer(page.targets);
    const short = r.short && write(r.short, "text short");
    const text = write(r.body);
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
      short, text));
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
