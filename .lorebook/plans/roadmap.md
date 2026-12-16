```toml
key = "plan-roadmap"
kind = "plan"
area = "product"
state = "active"
version = "v-4668824605cd842c"
seq = 3
base = "v-ed5bb7069f791750"
author = "agent"
human = false
adr = false
title = "Roadmap"
at = 2026-12-15
```

The order of work. Each stage ends when its check passes.

1. Done 2026-12-15 (decisions 33-35). Store: the workspace, the SQLite store with migrations, chunks, tokens; export and rebuild, byte for byte both ways; lb init, add, edit, show, area, check, sync. Check: this repository's memory imports into the store and exports back unchanged.
2. Done 2026-12-16 (decisions 36, 37): on cm's export (507 records) lb search found 21 of the 22 records cm memory search put in its top 10 for four queries (the one missed differs in cm's live store); a query takes about 41 ms with the export check. Search: FTS5 over chunks; lb search, lb context with a budget. Check: on cm's docs/memory (600+ records) lb search finds what `cm memory search` finds, and lb context stays inside its budget.
3. Git: branches as carriers, renumbering on sync, lb history, status, stale; [[include]] of another repository's memory; owner = "cm"; import of a cm export.
4. Agents: lb agent install (AGENTS.md block, skill, .ignore), lb import --prompt, lb defrag --prompt; a hook and lb mcp only if the CLI is not enough.
5. spruce: the feature, lb why, lb desc, search --journal, lessons from sessions.
6. Release: static binaries for macOS and Linux, install.sh, lorebook-core on crates.io. Then cm moves from cm-memory to lorebook-core.
