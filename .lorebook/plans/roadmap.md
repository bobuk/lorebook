```toml
key = "plan-roadmap"
kind = "plan"
area = "product"
state = "active"
version = "v-df2db6f710e929b1"
seq = 7
base = "v-b77d1a2549de3153"
author = "agent"
human = false
adr = false
title = "Roadmap"
at = 2026-12-15
```

The order of work. Each stage ends when its check passes.

1. Done 2026-12-15 (decisions 33-35). Store: the workspace, the SQLite store with migrations, chunks, tokens; export and rebuild, byte for byte both ways; lb init, add, edit, show, area, check, sync. Check: this repository's memory imports into the store and exports back unchanged.
2. Done 2026-12-16 (decisions 36, 37): on cm's export (507 records) lb search found 21 of the 22 records cm memory search put in its top 10 for four queries (the one missed differs in cm's live store); a query takes about 41 ms with the export check. Search: FTS5 over chunks; lb search, lb context with a budget. Check: on cm's docs/memory (600+ records) lb search finds what `cm memory search` finds, and lb context stays inside its budget.
3. Git. Part a done 2026-12-16 (decisions 38-41): branches carry pending memory in their export; lb status, renumber (before a pull and after one with conflict markers), history, stale, pending, search --pending; sync reads only changed files. Part b done 2026-12-16 (decisions 42, 43): [[include]] of another repository's memory; lb init --cm; lb import --cm (cm's 507 records in 1.6 s).
4. Agents. Done 2026-12-16 (decisions 44-46): lb agent install (AGENTS.md block, skill, .ignore), lb import --prompt, lb defrag and --prompt, cleaning hints in lb check. A hook and lb mcp only if the CLI is not enough.
5. spruce: the feature, lb why, lb desc, search --journal, lessons from sessions.
6. Release: static binaries for macOS and Linux, install.sh, lorebook-core on crates.io. Then cm moves from cm-memory to lorebook-core.
