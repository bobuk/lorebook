```toml
key = "plan-roadmap"
kind = "plan"
area = "product"
state = "active"
version = "v-d3759e47eafcf55a"
seq = 9
base = "v-df2db6f710e929b1"
author = "foreman"
human = false
adr = false
title = "Roadmap"
at = 2026-12-25T17:07:05Z
```

The order of work. Each stage ends when its check passes.

1. Done 2026-12-15 (decisions 33, 34, 38). Store: the workspace, the SQLite store with migrations, chunks, tokens; export and rebuild, byte for byte both ways; lb init, add, edit, show, area, check, sync.
2. Done 2026-12-16. Search over chunks and lb context with a budget; on cm's export (507 records) lb search found 21 of the 22 records of cm memory search. Both were made anew later (decisions 67, 73).
3. Done 2026-12-16. Git: branches carry pending memory in their export; lb status, renumber, history, stale, pending, search --pending; sync reads only changed files (decisions 38, 39, 40, 63). [[include]] of another repository's memory; lb init --cm; lb import --cm (decisions 42, 43).
4. Done. Agents: lb agent install, lb import, lb defrag and --prompt, cleaning hints in lb check (decisions 44, 46, 70); hooks and lb mcp (decisions 86, 90, 91).
5. Not started. spruce: the feature, lb why, lb desc, search --journal, lessons from sessions (decision 25).
6. Release: done (decisions 52, 54): binaries for macOS and Linux, Homebrew, install.sh, both crates on crates.io. Then cm moves from cm-memory to lorebook-core (plan-cm).
