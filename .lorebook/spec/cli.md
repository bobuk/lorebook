```toml
key = "spec-cli"
kind = "spec"
area = "cli"
state = "active"
author = "agent"
human = false
adr = false
title = "cli spec"
at = 2026-12-15
```

# lb command

- Every command: --json, no questions, a fixed exit code table, -C PATH. (decision 9)
- `lb lint` checks records for CI; `lb stale` finds records whose code changed after them. (decision 11)
- `lb check` refuses export files that lb did not write. (decision 18)
- `lb sync` brings the store up to the exports of main and of the worktrees' branches. (decisions 16, 17)
