# lorebook

The memory of a project for coding agents. Decisions, area specs, plans and notes live in a SQLite store, cut into
small pieces with token counts, so an agent reads what it needs and nothing more. A deterministic text export in
`.lorebook/` carries the memory through git, with the code. The command is `lb`.

Agents write the memory; people ask agents, or read it in the browser with `lb view`. `lb` calls no model and runs no
daemon.

**New here? [The guide](docs/guide.md) goes through the first week with one small project**: decisions and their reasons,
agents, search, two branches, review.

## Install

```sh
brew install bobuk-io/tap/lorebook     # Homebrew, macOS or Linux: the `lb` command
cargo install lorebook                 # or from crates.io
./install.sh                           # or from a checkout, into ~/.local/bin
```

If Homebrew asks you to trust the formula, run `brew trust --formula bobuk-io/tap/lorebook`, then install again.

Prebuilt binaries for macOS and Linux (x86_64, arm64) are on the
[releases page](https://github.com/bobuk/lorebook/releases).

## Start

Five minutes, in the git repository of your project. The example is an invented ferry line:

```sh
lb init
lb area add booking --title "Seat booking" --about "How a seat is held, paid for and released."
lb add --area booking --title "A seat is held for ten minutes" --text "A seat is held for ten minutes while a passenger pays.

## Why

Most cards answer within a minute."
lb view
```

```text
lorebook.toml and .lorebook/ made; next: lb area add <key> --title … --about …
area booking added
d-0001 A seat is held for ten minutes (v-…)
http://127.0.0.1:…/#key=…
This memory is open for reading at the address above. Ctrl+C ends it.
```

`lb view` opens the memory in your browser, to read: areas, records, search, reasons, links and commits. Ctrl+C ends it.
Then let your agents in with `lb agent install`, and commit.

## What agents do

```sh
lb context src/train/land.rs --query "deploy"   # before work: mandatory rules, closest specs and decisions, in 4000 tokens
lb search deploy branches                       # chunks by word, word form or near spelling
lb search "можно ли деплоить в пятницу"         # a Russian question finds English records
lb show d-0001          # the short part and its chunks;  lb show d-0001#2  is one chunk
lb add --area train --title "…" --text "…" --replaces d-0001
lb edit spec-train --base <version> --file -    # the area spec: bullets that end with their decisions
lb check                                        # before finishing: the export is what lb wrote, links and limits hold
```

### What `lb context` gives

`lb context` takes files, `--area`, `--query` or all of them, and prints at most `--budget` tokens: 4000 by default, and
for `--budget 0`. The budget is that of the whole text (o200k_base), with the headings and the list of what is left out.
With `--json` the same text is counted; the JSON around it is not.

- **Mandatory rules.** A section of an area spec with the heading `Mandatory rules` or `Обязательные правила`, up to the
  next heading, is in every context of that area and of the areas inside it. Keep these sections short. All other
  sections compete for the rest.
- **The order.** First what both the files and the query lead to, then decisions that link to the files, then strong
  matches of the query elsewhere, then the rest: other matches, the newest decisions of the areas, the rest of their
  specs. Deeper areas and newer decisions win a tie. A chunk that is too long for the rest of the budget is passed over,
  and the next one is tried. `--decisions` (5) limits the decisions of this memory.
- **Nothing twice.** When a spec bullet and a decision differ only in markup, spaces or links to records, the text is there
  once, as the decision. In a mandatory section the rule stays, with the address of the decision: `[= d-0001#1]`.
- **Did not fit** lists what matched and is left out, the closest first, each with its command `lb show KEY#n`. When the
  list is long, its last line has the number of the others and the command that gives them all: the same ask with
  `--json`, where they are under `omissions`. Run the commands in the folder where you ran `lb context`, with the same `-C`.
- **A budget that is too small** for the mandatory rules, the notices of their conflicts and the headings is refused, with
  exit 6 and no part of a context. The message names the smallest budget that works (`minimum_budget` with `--json`):
  repeat with it.

[docs/context-evaluation.md](docs/context-evaluation.md) measures how much of what a task needs is there.

## Memory that comes by itself

`lb agent install` tells your agents about `lb`, and where a client allows it, gives them the memory without being asked:
at the start of a session, for the work that is open in the checkout (changed files, commits and the name of the
branch), and before the first edit in each area of the project, for the files of that edit.

```sh
lb agent install                    # Claude Code, Codex and Cursor; Gemini CLI too when there is a GEMINI.md
lb agent install --agent claude     # only this one: claude, codex, cursor, gemini; repeat it for more
lb agent install --dry-run          # what would change
lb agent uninstall                  # takes lb's part back; it has --agent and --dry-run too
```

| Client, version tried | At the start | Before the first edit | MCP tools | How it was tried |
|---|---|---|---|---|
| Claude Code 2.1.354 | `SessionStart` | `PreToolUse` | no | the client with a mock model |
| Codex 0.171.0 | `SessionStart` | `PreToolUse` | yes | the client with a mock model |
| Cursor 2026.12.23 | `sessionStart` | no | yes | the protocol, read from its program |
| Gemini CLI 0.74.1 | `SessionStart` | `BeforeTool` | no | the client with a mock model |

- **The first edit in an area is refused once**, with the memory as the reason, and the agent makes it again. No client
  gives the model a text next to an edit that goes through before the change is made. Edits that an agent sends together
  with the refused one may go through.
- **Little, and only once.** A text has at most 2000 tokens, with everything around it. It is chosen as `lb context`
  chooses, without weak matches; when nothing is left, nothing is said. A session does not get the same text again. It
  gets what changed since, and everything again after its context was cleared or compacted. Other sessions, worktrees and
  subagents have their own count.
- **It never stands in the way.** A hook ends within 200 ms, whatever happens. When it fails, comes too late or does not
  know the event, it says nothing and the edit goes on; the next event tries again. So silence does not mean that the
  memory has nothing: `lb context` answers always, and says what is wrong. It does not wait for a slow git: a file that
  moved since any `lb` command last looked may come without the records linked to its old name. In a fresh clone the first run may be too
  late; any `lb` command makes the store ready. Mandatory rules of more than 2000 tokens never fit: use `lb context`.
- **What it does not see.** Files that a shell command writes. In Cursor, every edit: it has no way to give the model a
  text before a change that `lb` could confirm.
- **Trust.** Codex runs the hooks in a trusted project after you accept them in `/hooks`, and again after a change of
  them. Gemini CLI reads them in a trusted folder.
- **In a project of cm** (`owner = "cm"`) the hooks stay silent: cm gives its agents the memory itself.

### MCP

`lb mcp` offers the tools `context`, `search`, `show`, `add` and `edit` over stdin and stdout. The client starts it for a
session and it ends with the session; it opens no port. MCP sends nothing by itself: the agent has to call a tool.
Install adds it for Codex and Cursor, where hooks do not do everything. For other clients add it by hand:

```sh
claude mcp add --scope project lorebook -- lb mcp
gemini mcp add --scope project lorebook lb mcp
```

The tools answer as the commands do, with the JSON of `--json` as `structuredContent`. `edit` needs the version that
`show` gave. A write that is like another record is saved, with the warning of `lb add`. Memory with an `owner` and included memories can be read and not written.

### What install changes

A marked block in `AGENTS.md` (and `GEMINI.md`), the line `@AGENTS.md` in a new `CLAUDE.md`, the skill
`.claude/skills/lorebook/SKILL.md`, a line in `.ignore`, and lb's own entries in `.claude/settings.json`,
`.codex/hooks.json`, `.codex/config.toml`, `.cursor/hooks.json`, `.cursor/mcp.json` and `.gemini/settings.json`. Nothing
outside the project. Commit these files to share them; everybody who uses them needs `lb` in the `PATH`, and without it
the hooks do nothing.

Other settings, hooks and comments stay. An entry that you changed is left as it is and reported ("left as it is",
`conflicts` with `--json`). A file that cannot be read as JSON or TOML stops the command with exit 6 before the first
write, and a write that fails puts all files back. After an update of `lb`, `lb context`,
`lb status` and `lb check` renew its texts for agents by themselves where nobody changed them and git does not track the
file; for a tracked file they say to run `lb agent install` and commit. A file that a link leads
to outside the project is left alone. New hooks come with `lb agent install`.

## Branches

Branches carry their pending memory in their export. `lb status` shows it, `lb renumber` moves a branch's new
records off numbers main took, `lb pending` and `lb search --pending` show other branches', `lb stale` lists
records whose code changed, moved or went away after them, `lb history` shows a record's commits.

## Links to code

A record has refs and an area has paths: files, folders and masks, relative to the folder of `lorebook.toml`.

```sh
lb add --area train --title "Land one by one" --text "The order is kept in src/train/land.rs."
lb area set train --path 'src/train/**' --path docs/train.md    # the whole list; --no-paths clears it
lb refs for src/train/land.rs              # what is linked to a file or a folder; --all adds replaced records
lb refs files d-0001                       # the files of a record; area:train for an area
lb refs suggest --json > links.json        # links the text and the first commit point to; writes no memory
lb refs apply --file links.json --select s-3e29ce6aec84 --dry-run    # check the choice and show the change
lb refs apply --file links.json --select s-3e29ce6aec84
lb stale                                   # what changed, was renamed or is gone since each record
```

- `lb add` and `lb edit` take `--ref` (repeat it for the whole list; `lb edit --no-refs` clears it). A folder holds
  everything under it. A mask is a [globset](https://docs.rs/globset) one, where `*` also crosses folders. `:12` or
  `#anchor` at the end stays in the ref and does not take part in matching. In a name, write a special character in
  brackets: `docs/a[#]b.md`.
- `lb refs for` a folder gives every link that has a file in it, also through a mask that starts above it
  (`src/**/*.rs` for `src/train`).
- A link is direct (the record names the file) or inherited (its area does). `lb refs`, `lb context`, `lb stale` and
  `lb check` read links by the same rules.
- **Renames.** A link follows a file through committed renames, also several in a row and renames with edits, and out of
  a linked folder. The ref itself is not rewritten. A copy moves no link, and a new file under an old name is not the
  old file. When two files could be the old one, or a shallow clone does not have the commits, the link keeps its old
  path and says why. Renames are what git finds (files at least half alike); one that is not committed is not guessed.
- **Suggestions.** `confident` means that the text names this very path, it exists and no other file is meant. All
  else is `doubtful`: a file changed in the record's first commit, a part of a path, a renamed file. Neither is
  applied by itself.
- **The saved list** is the JSON of `lb refs suggest --json`: `{"suggestions": [...], "limitations": [...]}`. Choose with
  `--select <id>` or set `"selected": true` on an item; leave the other fields as they are. `lb refs apply` adds every
  chosen link or none: when a record, an area or the evidence changed since, it ends with code 5, and you ask for
  suggestions again. Applying a list a second time changes nothing.
- `lb check` reports refs that lead nowhere, and area paths that lost all their files. In CI give it the whole
  history (`fetch-depth: 0` for actions/checkout) so it can follow renames.

## Records that contradict each other

```sh
lb conflict add d-0001 d-0007 --reason "One says daily, the other weekly."   # link two records, in any order
lb conflicts                    # the open conflicts;  --all adds the closed ones
lb conflict resolve conflict-1a2b3c4d5e6f --base <version> --reason "Daily is for staging only."
lb retire d-0007 --base <version>   # no longer active, and nothing replaces it
```

A conflict is one record for the pair. `lb show` of either side gives its id, its version, the other side, the reason
and the state. Adding the pair again changes nothing: the first link and its reason stay.

- **Open and closed.** A conflict is open while both sides are active and nobody explained it. Replacing a side
  (`lb add --replaces`), retiring it, or an explanation (`lb conflict resolve`) closes it. The link does not move to
  the replacement. An edit of a side does not close it. When a retired side is active again (its retirement is undone in
  git, or a host calls `Store::bring_back`), the conflict opens again, unless it has an explanation.
- **Check.** `lb check` gives one warning for each open conflict. Such warnings alone say "memory ok" and exit 0; an
  error exits 4, with or without warnings. With `--json` each finding has `"severity": "error"` or `"severity": "warning"`,
  next to the counts `errors` and `warnings`.
- **Context.** `lb context` shows a record only together with its open conflicts: the other key, a short reason and the
  `lb show` commands. They count toward `--budget`; when a record and its conflicts do not fit together, the record is
  left out and is among those that did not fit ("Did not fit"). The short part of the other side is added when there is room. `--json` lists
  the conflicts under `conflicts`.
- **Merges.** Different conflicts merge by themselves. When two branches link the same pair with different reasons, or
  both explain one conflict, git leaves conflict markers in `.lorebook/conflicts/` and lb refuses to load the memory:
  read both sides, keep one file with `git checkout --ours` or `git checkout --theirs`, `git add` it, and write what
  the other one said with `lb conflict resolve`. When the records differed on the two branches, both links stay and
  `lb check` fails with `ambiguous_conflict` until all but one are resolved. `lb renumber` keeps conflicts on the
  records of their branch.
- **What stays local.** A conflict with a record of a kind with `export = false` is never exported either.

A project with its own kind named `conflict`, or with the folder `conflicts`, keeps it and has no conflicts until that
kind is renamed. An lb older than this one cannot load an export that has conflicts.

## Warnings after a write

`lb add`, `lb edit` and `lb check` warn about two things. A warning never stops a write and never merges anything.

- **Similar records.** Two active records seem to speak of one decision, in one language or in English and Russian:
  either the same is said again, or the two contradict each other. The warning names the other record, the similarity
  (50 to 100), the words that meet and what to do in both cases. The same: amend the earlier record, or replace it with
  `--replaces`. A contradiction: let the one that holds replace the other, or link the two. Of two lessons only the
  instruction is compared, not the cue. It is an estimate made from words, without a model, and in a large memory many
  of these pairs only speak of one subject: read both records before you act, and leave both when it is neither. A pair linked with `lb conflict add` is not reported
  again: an open conflict is a warning of its own, and an explained one says nothing.
- **A lesson that never applies.** `--cues FILE` tells `lb` which tasks your host program can have. A lesson is
  `unreachable` when no such task fits its cue; the reason names the field, its value and the values allowed.

```sh
lb add --kind lesson --cue-role fix --cue-failure test.failed --lesson "Run the failing test alone first." \
  --evidence "build 12" --cues cues.json
lb edit lesson-1 --base <version> --cue-role build --cues cues.json   # the other fields stay
lb check --cues cues.json
```

`cues.json` lists the combinations that occur; a lesson has to fit one of them as a whole:

```json
{"combinations": [
  {"role": ["fix", "build"], "failure": ["test.failed"]},
  {"role": ["review"], "failure": ["review.blocked"], "areas": ["shop"], "stacks": []}
]}
```

A field that is left out may have any value; `[]` says that the host never gives one. The file is read before anything
is written: exit 2 when it is missing or wrong. Without `--cues` the cue of a lesson is `unchecked`, and a lesson
written as free text is `legacy_text`; both are notes and not warnings.

**exit 8** means: done, and there is something to look at. After `lb add` and `lb edit` the record **is saved**, so
never repeat the command; look at the record the warning names. `lb check` exits 8 when the memory is ok and has such
warnings, and 4 when it has problems, with the warnings still shown. A CI job that should not stop for warnings
accepts 8:

```sh
lb check || [ $? -eq 8 ]
```

With `--json` a write adds `saved`, `new_warnings`, `cue_status` and `diagnostics` to its answer, and `lb check` adds
`new_warnings`, `cues` (how many lessons have each status) and `diagnostics`. Each diagnostic has a `kind`
(`similar_record`, `cue`), a `severity` (`warning`, `note`) and the `keys`. The number `warnings` of `lb check` counts
what it counted before.

How often the warnings are right: [docs/similarity-evaluation.md](docs/similarity-evaluation.md).

## Import documents

A project often has its rules and decisions written down already. `lb import` reads every `AGENTS.md` and `CLAUDE.md`
and the Markdown under `adr/`, `docs/adr/`, `decisions/` and `docs/decisions/` (in any case), and shows what they could
become in memory. You choose; `lb` writes only what you confirm, and it never changes the documents.

```sh
lb import                                  # the proposals; writes nothing
lb import --json > /tmp/list.json          # the same as a list: take out of "proposals" what you do not want
lb import --apply /tmp/list.json           # check the list and show what it would write; writes nothing
lb import --apply /tmp/list.json --yes     # write all of it, or nothing
lb import --prompt --area train            # a task for an agent that completes the list
```

- **What is proposed.** A choice with its reason becomes a decision, advice for a condition ("when the build is red, …") a
  lesson, the description of the project or of a folder an area. A decision record needs the status "accepted" and a
  decision section. The areas you have are used first. Files that git ignores, the block of `lb agent install` and
  references to `@AGENTS.md` are left out.
- **What is not.** `unresolved` lists every other text with the reason: a rule without its reason, a proposed or rejected
  decision, a record without a status. `lb` calls no model and does not guess. `lb import --prompt` gives these texts, the
  other documents of the project and the shape of the answer to an agent. Its list goes through the same `--apply`.
- **The list** is `{"proposals": [...]}`. You may edit `title`, `area`, `content`, `cue` and `kind`. An added proposal needs
  `kind`, `content`, `source` with the `path`, the `fragment` and its `hash`, and a `title` unless it is a lesson.
- **Again.** A record keeps its source and the fingerprints of the source and of the accepted text (`import_*` in the head;
  an area has them in the last line of its text). So a later `lb import` tells `new`, `unchanged`, `changed` (with the old
  and the new text) and `disputed`, also after lines moved. A confirmed change is a new version of the same record.
- **Disputed** means that you have to look: the record was edited by hand, the text fits several records, or an older record
  only names the file in its refs. Set `"resolve"` to one of the `options`: `update` writes over the `target`, `keep`
  leaves the record and accepts the source, `new` adds another record.
- **Gone.** When a document or a text disappears, its records stay and are listed under `gone`.
- **Refusals.** The whole list is checked before the first write. Exit 2: it cannot be read or is empty. Exit 5: a document
  or a record changed since; make the list again. Exit 6: a rule, such as an area whose proposal was not chosen. With
  `--json` the reasons are in `problems`. The first lesson adds the kind `lesson` to `lorebook.toml`.

## More

`[[include]]` makes another repository's memory searchable (read only); `lb defrag --prompt` prints a cleaning task;
`lb import --cm` and `lb init --cm` read memory written by cm. Every command takes `--json` and `-C <dir>`.

## Search

Search is local: SQLite's full-text index, two small word lists that come with `lb`, and a ranking. A Russian question
finds English records with no model, no network and no translation given to it. On an invented memory of 1000 records the
first Russian answer of a fresh process took at most 28 ms, and the right record was among the first five for 57 of 64
questions in each language. `lb search-eval` measures this on your machine;
[docs/search-evaluation.md](docs/search-evaluation.md) has the method, its limits and what is still missed.

## Read it in the browser

`lb view` serves this memory on `127.0.0.1` at a free port, prints the address and opens the browser; `--json` prints one
line, `{"ready":true,"url":"…"}`, and opens nothing. It only reads, it ends with Ctrl+C, and it leaves nothing running.
Each session has its own key in the address, and the page asks nothing from outside ([SECURITY.md](SECURITY.md)). The search
is the one of `lb search`; included memories are there under their names. [The guide](docs/guide.md#the-viewer) has the
keys.

## The library

[`lorebook-core`](crates/lorebook-core) is the store, search, context and export, for programs that keep project
memory themselves; it also offers conflicts between records, drafts on carriers and their landing, lessons, and a
translation cache. Links to code are there too, with every path given by the caller:

```rust
let co = Checkout::open(project, &cfg);                 // the folder of lorebook.toml; git is optional
let on_file = store.refs_for(&co, "src/train/land.rs", false)?;
let files = store.refs_files(&co, "area:train")?;
let list = store.suggest_refs(&co, &[])?;
let chosen: Vec<Suggestion> = list.suggestions.into_iter().filter(|s| wanted(s)).collect();
let done = store.apply_refs(&co, &chosen, &by, false)?; // then write the export files of done.touched
```

`context_in` gives the text for an agent with its exact tokens, or the budget that would be enough:

```rust
let ask = Ask { paths, query, budget: 0, ..Ask::default() };   // 0: DEFAULT_BUDGET, 4000 tokens
match store.context_in(&ask, &included, Some(&co)) {
    Ok(ctx) => give(ctx.render(), ctx.omissions),              // every omission, with its command
    Err(Error::Budget { minimum, .. }) => ask_again(minimum),
    Err(e) => return Err(e),
}
```

`deliver` gives a session only what it has not read, or nothing. The caller names the session and keeps the state:

```rust
let mut state = Deliveries::open(&file, wait)?;                 // a small file of its own, never the store
let scope = Scope { project, worktree, session };
let now = Occasion { scope: &scope, ask: &ask, lead: "Read this first.\n\n", max_bytes: 0, now: ms, hold: 1000 };
if let Some(d) = store.deliver(&mut state, &now, &included, Some(&co), "")? {
    match give(&d.text) {                                       // inside ask.budget, with the lead
        Ok(()) => state.confirm(&d)?,                           // it does not come again in this session
        Err(_) => state.release(&d)?,                           // the next event brings it
    }
}
```

A `Reader` reads this memory together with the ones it includes, as `lb show`, `lb search` and `lb view` do:

```rust
let volume = Volume { name: None, store, cfg, dir };     // `dir` is the folder of lorebook.toml; its git has the commits
let reader = Reader::new(volume, included);              // included: volumes with the names of their [[include]]
let hits = reader.search("held seat", &Selection::default(), 8)?;     // each with its memory and its key there
let page = reader.page(hits[0].memory.as_deref(), &hits[0].id)?;      // the record, its links and replacement chain
let past = reader.trail(None, "d-0001")?.read(20);       // commits, not committed yet, never exported, or no git
```

Every write has a variant that also says what `lb` warns about. It saves once, in the same transaction, and returns the
key and the version together with the warnings:

```rust
let cues = CueSpace::parse(&description)?;              // the tasks this host can have; None leaves cues unchecked
let w = store.write_lesson_diagnosed(&cfg, &lesson, Some(&cues))?;  // also add_, edit_ and rewrite_lesson_diagnosed
for s in &w.diagnostics.similar { println!("{} is like {}: {}", w.key, s.key, s.similarity); }
let audit = store.audit(Some(&cues))?;                  // every active record, also those never exported; read only
```

A host can note what its agents did with the records. The notes stay in the store: no export has them and a rebuild keeps
them. While a store observes, `context_in` orders equally close decisions and lessons by how often they helped, and keeps one
place for a record that few runs got; mandatory and closer text never gives way. lb itself notes nothing.

```rust
store.start_usage(now)?;                                // observes from here on; nothing is guessed about before
let ctx = store.context_in(&ask, &included, None)?;     // ask.lessons: the lessons whose cue fits the work
send(ctx.render())?;                                    // note only what was sent
store.note_uses(&delivered(run, now, &ctx.records))?;   // each record that is there, with its version
let counts = store.usage_counts(Some(ninety_days_ago))?; // different runs: delivered, opened, mentioned, applied, useful
```

An opened or applied record is a sign that it helped, not a proof.

The import of documents takes its input from the caller too: `preview_import` and `check_import` open and write nothing.

```rust
let memory = Memory::read(&cfg, &export, Some(&store_file))?;
let sources = Sources { documents: vec![Document::new("AGENTS.md", &text)], files };
let preview = preview_import(&cfg, &memory, &sources);
let list = ImportList { format: 1, proposals: preview.proposals.into_iter().filter(|p| wanted(p)).collect() };
let dry = check_import(&config_text, &memory, &sources, &list, &by)?;   // dry.problems, dry.actions
let done = apply_import(&place, &sources, &list, &by)?;                 // store, export and lorebook.toml, or nothing
```

## Design

lorebook keeps its own design in itself: `lb area`, `lb show plan-roadmap`, `lb search <topic>` in this
repository (build with `cargo build`, then use `./target/debug/lb`).

License: MIT.
