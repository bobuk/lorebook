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
lb search deploy branches                       # chunks by word or word form
lb show d-0001          # the short part and its chunks;  lb show d-0001#2  is one chunk
lb add --area train --title "…" --text "…" --replaces d-0001
lb edit spec-train --base <version> --file -    # the area spec: bullets that end with their decisions
lb check                                        # before finishing: the export is what lb wrote, links and limits hold
```

Branches carry their pending memory in their export. `lb status` shows it, `lb renumber` moves a branch's new
records off numbers main took, `lb pending` and `lb search --pending` show other branches', `lb stale` lists
records whose code changed after them, `lb history` shows a record's commits.

More: `[[include]]` makes another repository's memory searchable (read only); `lb import --prompt` prints the task
of bringing a project's documents into memory; `lb defrag --prompt` prints a cleaning task; `lb import --cm` and
`lb init --cm` read memory written by cm. Every command takes `--json` and `-C <dir>`.

## The library

[`lorebook-core`](crates/lorebook-core) is the store, search, context and export, for programs that keep project
memory themselves; it also offers drafts on carriers and their landing, lessons, and a translation cache.

## Design

lorebook keeps its own design in itself: `lb area`, `lb show plan-roadmap`, `lb search <topic>` in this
repository (build with `cargo build`, then use `./target/debug/lb`).

License: MIT.
