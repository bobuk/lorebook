```toml
key = "spec-cli"
kind = "spec"
area = "cli"
state = "active"
version = "v-06aa7d51257c6776"
seq = 5
base = "v-de6054df898d95e0"
author = "foreman"
human = false
adr = false
title = "cli spec"
at = 2026-12-22T07:09:42Z
```

# lb command

- Every command: --json, no questions, a fixed exit code table, -C PATH. (decision 9)
- `lb check` is the check for CI: it refuses export files that lb did not write, and checks heads, links, cycles, limits, numbers and refs. (decisions 11, 18)
- `lb stale` finds records whose code changed after them. (decisions 11, 41)
- `lb sync` brings the store up to this checkout's export. (decision 38)
- `lb status`, `lb renumber`, `lb history`, `lb stale`, `lb pending` read git; outside git they exit 6. (decisions 39-41)
- Exit codes: 0 done, 1 failed, 2 bad arguments, 3 not found, 4 check found problems, 5 stale base, 6 refused by a rule, 7 owned by cm. (decision 33)
- `lb adopt` takes files lb did not write into the memory as they are. (decision 34)
