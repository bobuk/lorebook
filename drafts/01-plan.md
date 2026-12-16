> Historical draft: papirus (`pp`) is now lorebook (`lb`, decision 32), `papirus.toml` is `lorebook.toml`, and the memory is in `.lorebook/`.
>
> **Out of date in its main idea:** the model "files are the truth" was replaced by "SQLite is the truth", see `drafts/02-store.md` (decision 14). The rest (commands, areas, spruce) still holds.

# Papirus · part 1: the plan

> A draft for discussion (as `drafts/` in cm). What is decided by default is already written into `docs/memory/` as decisions 1–13 and is changed through the questions below. A question without an answer keeps its recommendation.

**TL;DR.** `pp` is `cm memory` without the daemon: project memory lives in the repository as Markdown files with a TOML head; SQLite with FTS5 is only a search cache built from the files. A draft of a record = a change on a branch, publishing = a merge into main; git gives the history of versions. Kinds of records and areas are set in `papirus.toml`, and areas are tied to paths of code, so `pp context src/foo.rs` gives the agent the piece of the spec and the decisions it needs. spruce is optional: `pp` sees the task branch, its journal and the prompts a decision came from.

## How it works in cm (what I read)

- The crate `cm-memory` (~6 thousand lines): one SQLite store per Project with `areas`, `records`, `versions`, `links`, FTS5 (`surface` + `stems`), translations, migrations.
- Kinds: decision (the journal, `d-NNNN`), spec (one per area), logic, map, lesson (cue/lesson/evidence), board_history (not exported). ADR is a flag on a decision.
- Versions: pending → active → replaced/dropped; a pending one has a carrier (a Ticket or a memory change); at landing the Train publishes and exports `docs/memory/` byte for byte (`version`, `seq`, `base`, `history/<key>/<version>.md`).
- Links `replaces` and `why`, no cycles; token limits (~10 000 for a spec, ~300 for short).
- Search: FTS5 + BM25 + prefixes + Snowball stems of both languages; a model translates the query into English.
- Handoff to an agent: the area spec + the 3–5 closest decisions. Once a day the Foreman "defragments" memory and checks it against the code.
- CLI: `search`, `show`, `history`, `area`, `record` (inside a Run), `add`, `edit`, `import`, `adopt`, `discard`, lessons.

## The main difference: files are the truth, the index is a cache

In cm the source of truth is the daemon's store, and `docs/memory/` is an export. Hence carriers, landing, `adopt`/`discard` of "foreign" files, the check of the base version, the `history/` folder. `pp` has no daemon, so everything turns around:

| cm | pp |
|---|---|
| the SQLite store is the truth | files in `docs/memory/` are the truth, `index.db` is a cache: delete it and it is rebuilt |
| a pending version on a Ticket | a change of a file on a branch |
| landing through the Train | an ordinary merge (or `spruce merge`) |
| `version`, `seq`, `base`, `history/` | `git log` of the file; the version = a hash of the content, computed, not stored |
| "foreign" and hand-edited files | there are none: editing by hand is a normal way, `pp fmt` evens it out |
| translation and defragmentation by a model | `pp` has no LLM: an external hook command and prompt templates for the agent |
| board_history | not taken |

## The model

- **A record** = one file. Head fields: `key`, `kind`, `area`, `state` (`active` / `replaced` / `draft`), `title`, `short` (optional: else the first paragraph of the body), `replaces`, `replaced_by`, `why`, `refs` (paths of code), `author`, `human`, `adr`, `at` (a date), plus the fields of the kind (a lesson has `cue`).
- **Kinds** are set in `papirus.toml`: folder, key template (`d-{number:04}`, `logic-{slug}`, `spec-{area}`), token limits, required fields. By default, cm's kinds (decision, spec, logic, map, lesson); a project adds its own: `plan`, `runbook`, `glossary`, `adr`…
- **Areas** (`areas/<key>.md`): title, order, `parent` (a hierarchy for large projects) and `paths`, the globs of the code that belongs to the area.
- **Links**: `replaces` (a new decision → an old one; `pp` sets the old one's `state = "replaced"` and `replaced_by`), `why` (a rule → a decision), `refs` (a record → code). Cycles are forbidden.

An example decision:

````markdown
```toml
key = "d-0004"
kind = "decision"
number = 4
area = "format"
state = "active"
author = "agent"
human = false
adr = false
title = "Record file format"
replaces = []
why = []
at = 2026-12-15
```

One record is one Markdown file with a TOML head in a fenced block. …
````

We also read cm's format (`format = 1` of its `docs/memory/`): the fields `version`, `seq`, `base` and a number in `at` are accepted, `history/` is skipped. `pp import --from cm` brings cm's memory over as it is.

## The config `papirus.toml`

At the repository root; `pp` looks for it upwards from the current folder (as git does). Example: this repository's `papirus.toml`. It also holds: the root of the memory (`root = "docs/memory"`), the language of records and the person's language (for stems), the tokenizer's encoding, kinds, the spruce mode, `[[include]]` for the memory of neighbouring repositories.

## Index and search

- SQLite (rusqlite, bundled) + FTS5, BM25, prefixes and Snowball stems of the records' language and the person's language (as in cm).
- It lives in `<git common dir>/papirus/index.db`, shared by all worktrees and not committed; outside git, in the XDG cache.
- It updates itself before every read: compare (path, mtime, size) → hash → reindex only the files that changed. The goal: `pp search` under 50 ms on a thousand records.
- Translating the query is optional, through an external command (`[translate] command = "..."`); the result is cached in the index.

## `pp` commands

All with `--json`, non-interactive, with fixed exit codes (as spruce); the root found can be set with `-C`.

| Command | What it does |
|---|---|
| `pp init [--from-cm PATH]` | `papirus.toml`, folders, the block in `AGENTS.md` |
| `pp search Q [--kind] [--area] [--all]` | search; `--all` adds replaced records |
| `pp show KEY` | the whole record, with links both ways |
| `pp area [KEY]` | the list of areas, or an area: its spec and decisions |
| `pp context PATH… \| --area A \| --query Q [--budget N]` | the block for an agent: the area spec + the 3–5 closest decisions, within a token budget |
| `pp add --kind --area --title [--text\|--file] [--replaces] [--why] [--refs]` | a new record; a decision gets its number at once |
| `pp edit KEY [--title] [--short] [--text\|--file]` | an edit (or `$EDITOR` in a terminal) |
| `pp history KEY` | versions from `git log`; with spruce, branches and prompts |
| `pp status` | what changed in memory on this branch against main |
| `pp lint` | the schema of heads, links, cycles, token limits, double numbers, `refs` to code that does not exist; for CI |
| `pp fmt [--check]` | brings files to their canonical form, byte for byte |
| `pp stale` | records whose code (`refs`, the area's `paths`) changed after `at` |
| `pp renumber` | separates equal decision numbers, fixes the links to them |
| `pp import [--from cm\|adr\|md] PATH` | import: cm's memory, an ADR folder (MADR/adr-tools), plain Markdown |
| `pp lesson add --cue --text [--evidence]` | a lesson |
| `pp agent install <claude\|codex\|…>` | the block in `AGENTS.md`, a skill, optionally a hook that feeds `pp context` |
| `pp defrag --prompt` | changes nothing itself: gives an agent the task (what is long, what repeats, what contradicts) |
| `pp index [--rebuild]` | the index by hand (usually not needed) |

Later: `pp mcp`, an MCP server (stdio) with `search`/`show`/`context`/`add`.

## Agents

- The agent reads: `pp context <the task's files>` before work, `pp search` before changing behaviour.
- The agent writes: `pp add` / `pp edit` are ordinary changes of files on its branch, seen in the diff and the review.
- The block "how to use memory" is only in `AGENTS.md`; if there is no `CLAUDE.md`, `pp` makes one with the single line `@AGENTS.md` (as in cm).
- Short records matter more than complete ones: `pp lint` watches the limits, `pp defrag --prompt` the order.

## Large projects

- Areas with `parent` and `paths`: a code file → an area → its spec and decisions. Without this, `pp context` in a monorepo is useless.
- Several memory roots: nested `papirus.toml` files (subprojects of a monorepo) and `[[include]]` of neighbouring repositories; `pp search --everywhere`.
- `pp stale` and `pp lint` are a cheap replacement for the Foreman's daily check: what is out of date is visible without an LLM.
- Documentation, not only decisions: `plan`, `runbook`, `glossary` are the same files, the same search, the same links.

## spruce (optional)

It turns on by itself when the repository has `.spruce/` and `pp` is built with the feature `spruce` (through `spruce-vcs-core`, without calling the binary).

1. **A branch = a task.** `pp status` knows the task and compares with `origin/main`.
2. **The branch description.** `pp desc` gives a section "Memory: d-0014 new, spec-index changed" for `spruce desc --append`; the squash commit on main carries it.
3. **Origin.** `pp why KEY` → commit → task → journal step → the prompt the decision came from (through `Repo::why` on a line of the head).
4. **Search in the journal.** `pp search --journal` adds the agents' prompts and replies: "why is it so" is often in the conversation, not in the decision.
5. **Lessons from sessions.** `pp lesson add --from-session S` fills the evidence with a link to the session.
6. **Numbers on parallel branches.** Two branches with a new `d-0014.md` give an add/add conflict at `spruce merge`; after `spruce pull`, `pp renumber`.

## Architecture

```
crates/papirus-core    format, config, model, index, search, lint, context; no stdout and no env (as spruce-vcs-core)
crates/papirus-spruce  the bridge to spruce-vcs-core (feature `spruce`)
crates/papirus         the `pp` binary: clap, output, exit codes
```

Libraries: `rusqlite` (bundled, FTS5), `rusqlite_migration`, `rust-stemmers`, `tiktoken-rs`, `toml_edit` (deterministic writing of the head), `pulldown-cmark` (first paragraph, links), `globset`, `clap`, `serde`; git as a subprocess, as in spruce. Tests: `insta`, `rstest`, `proptest` (write → read → write byte for byte).

## Stages

1. **Format.** The workspace, reading and writing records and `papirus.toml`, `pp init/show/area/add/edit/fmt/lint`. Check: papirus's own memory passes `pp lint` and `pp fmt --check`.
2. **Search.** Index, stems, tokens; `pp search`, `pp context`. Check: on a copy of `cm/docs/memory` (600+ records) search finds what `cm memory search` finds.
3. **Git.** `pp history/status/stale/renumber`, import from cm and ADR.
4. **Agents.** `pp agent install`, a skill, a hook, `pp defrag --prompt`; then `pp mcp`.
5. **spruce.** The feature `spruce`, `pp why`, `pp desc`, `--journal`, lessons from sessions.

## How papirus's documentation is kept

From this draft on, in papirus itself: `papirus.toml` + `docs/memory/` (areas, specs, decisions, the plan `plans/roadmap.md`). Until `pp` exists, the files are written by hand in its format; when stage 1 is there, the first check is `pp lint` over them. Discussions are in `drafts/` in Russian, the result is decisions in simple English (as in cm). A decision that changes another one sets that one's `state = "replaced"`.

## Questions

:::question
The language of memory records

- [ ] Simple English, as in cm; search also understands a Russian query (stems of both languages), drafts are in Russian
- [ ] Russian
- [ ] Each project sets the language in `papirus.toml`; English for papirus

Recommended: Each project sets the language in `papirus.toml`; English for papirus
:::

:::question
Decision numbers in parallel work

- [ ] The number at once at `pp add` (above every number in the tree and in main); a clash is caught by `pp lint` and an add/add conflict, and `pp renumber` separates them
- [ ] On a branch the key is `new-<slug>`; `pp seal` gives the number before the merge (`spruce finish` or CI)
- [ ] No numbers: short ids from a hash

Recommended: The number at once at `pp add` (above every number in the tree and in main); a clash is caught by `pp lint` and an add/add conflict, and `pp renumber` separates them
:::

:::question
The relation to cm

- [ ] `pp` reads cm's memory and imports it; what to do with `cm-memory` is decided when papirus-core is mature
- [ ] Design papirus-core at once as the replacement of `cm-memory` (cm will keep its memory in files through papirus)
- [ ] Independent projects, no compatibility with cm needed

Recommended: `pp` reads cm's memory and imports it; what to do with `cm-memory` is decided when papirus-core is mature
:::

:::question
How to connect spruce

- [ ] The cargo feature `spruce` through the library `spruce-vcs-core`, on by default; it works only when the repo has `.spruce/`
- [ ] Call the `spruce --json` binary as a subprocess, with no build dependency
- [ ] The feature off by default

Recommended: The cargo feature `spruce` through the library `spruce-vcs-core`, on by default; it works only when the repo has `.spruce/`
:::

:::question
Where to keep the index

- [ ] `<git common dir>/papirus/index.db`, one for all worktrees; outside git, the XDG cache
- [ ] `.papirus/index.db` at the root, in `.gitignore`

Recommended: `<git common dir>/papirus/index.db`, one for all worktrees; outside git, the XDG cache
:::
