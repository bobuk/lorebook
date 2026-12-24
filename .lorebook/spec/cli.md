```toml
key = "spec-cli"
kind = "spec"
area = "cli"
state = "active"
version = "v-728163b1bafc8500"
seq = 7
base = "v-06aa7d51257c6776"
author = "worker:work"
human = false
adr = false
title = "cli spec"
at = 2026-12-24T21:19:35Z
```

# lb command

- Every command: --json, no questions, a fixed exit code table, -C PATH. (decision 9)
- `lb check` is the check for CI: it refuses export files that lb did not write, and checks heads, links, cycles, limits, numbers and refs. (decisions 11, 18)
- `lb stale` finds records whose code changed after them. (decisions 11, 41)
- `lb sync` brings the store up to this checkout's export. (decision 38)
- `lb status`, `lb renumber`, `lb history`, `lb stale`, `lb pending` read git; outside git they exit 6. (decisions 39-41)
- Exit codes: 0 done, 1 failed, 2 bad arguments, 3 not found, 4 check found problems, 5 stale base, 6 refused by a rule, 7 owned by cm. (decision 33)
- `lb adopt` takes files lb did not write into the memory as they are. (decision 34)
- `lb conflict add`, `lb conflicts [--all]`, `lb conflict resolve` and `lb retire`; `lb show` gives a record's conflicts. (new-conflict-link)
- Findings of `lb check` are errors (exit 4) or warnings (exit 0 when alone); an open conflict is a warning. (new-check-severity)

