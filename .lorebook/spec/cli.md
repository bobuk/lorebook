```toml
key = "spec-cli"
kind = "spec"
area = "cli"
state = "active"
version = "v-7648c93ee9f935c7"
seq = 2
base = "v-8d52f4b07cc34721"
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
- Exit codes: 0 done, 1 failed, 2 bad arguments, 3 not found, 4 check found problems, 5 stale base, 6 refused by a rule, 7 owned by cm. (decision 33)
- `lb adopt` takes files lb did not write into the memory as they are. (decision 34)
