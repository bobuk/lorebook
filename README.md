# lorebook

The memory of a project for coding agents. Decisions, area specs, plans and notes live in a SQLite store, cut into
small pieces with token counts, so an agent reads what it needs and nothing more. A deterministic text export in
`.lorebook/` carries the memory through git, with the code. The command is `lb`.

Agents read and write the memory; people ask agents. `lb` calls no model and runs no daemon.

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

```sh
lb init                                 # lorebook.toml and .lorebook/
lb agent install                        # the block in AGENTS.md, the Claude Code skill, .ignore
lb area add train --title "Merge train" --about "How work lands on main." --path 'src/train/**'
lb add --area train --title "Deploy only from main" --text "No deploys from branches."
```

## What agents do

```sh
lb context src/train/land.rs --query "deploy"   # before work: area specs, closest decisions, within a token budget
lb search deploy branches                       # chunks by word, word form or near spelling
lb search "можно ли деплоить в пятницу"         # a Russian question finds English records
lb show d-0001          # the short part and its chunks;  lb show d-0001#2  is one chunk
lb add --area train --title "…" --text "…" --replaces d-0001
lb edit spec-train --base <version> --file -    # the area spec: bullets that end with their decisions
lb check                                        # before finishing: the export is what lb wrote, links and limits hold
```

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
- **Check.** `lb check` gives one warning for each open conflict. Warnings alone say "memory ok" and exit 0; an error
  exits 4, with or without warnings. With `--json` each finding has `"severity": "error"` or `"severity": "warning"`,
  next to the counts `errors` and `warnings`.
- **Context.** `lb context` shows a record only together with its open conflicts: the other key, a short reason and the
  `lb show` commands. They count toward `--budget`; when a record and its conflicts do not fit together, the record is
  left out and listed under "Did not fit". The short part of the other side is added when there is room. `--json` lists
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

## More

`[[include]]` makes another repository's memory searchable (read only); `lb import --prompt` prints the task
of bringing a project's documents into memory; `lb defrag --prompt` prints a cleaning task; `lb import --cm` and
`lb init --cm` read memory written by cm. Every command takes `--json` and `-C <dir>`.

## Search

Search is local: SQLite's full-text index, two small word lists that come with `lb`, and a ranking. A Russian question
finds English records with no model, no network and no translation given to it. On an invented memory of 1000 records the
first Russian answer of a fresh process took at most 28 ms, and the right record was among the first five for 57 of 64
questions in each language. `lb search-eval` measures this on your machine;
[docs/search-evaluation.md](docs/search-evaluation.md) has the method, its limits and what is still missed.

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

## Design

lorebook keeps its own design in itself: `lb area`, `lb show plan-roadmap`, `lb search <topic>` in this
repository (build with `cargo build`, then use `./target/debug/lb`).

License: MIT.
