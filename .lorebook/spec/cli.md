```toml
key = "spec-cli"
kind = "spec"
area = "cli"
state = "active"
version = "v-16f018f5c357ecdc"
seq = 15
base = "v-103ab010cff3d653"
author = "worker:fix"
human = false
adr = false
title = "cli spec"
at = 2026-12-24T23:24:23Z
```

# lb command

- Every command: --json, no questions, a fixed exit code table, -C PATH. (decision 9)
- `lb check` is the check for CI: it refuses export files that lb did not write, and checks heads, links, cycles, limits, numbers and refs. (decisions 11, 18)
- `lb stale` finds records whose linked code changed, was renamed or went away after them, also through the area. (decision "lb status, history and stale read git; stale follows links")
- `lb sync` brings the store up to this checkout's export. (decision 38)
- `lb status`, `lb renumber`, `lb history`, `lb stale`, `lb pending` read git; outside git they exit 6. (decisions 39, 40) (decision "lb status, history and stale read git; stale follows links")
- Exit codes: 0 done, 1 failed, 2 bad arguments, 3 not found, 4 check found problems, 5 stale base, 6 refused by a rule, 7 owned by cm. (decision 33)
- `lb adopt` takes files lb did not write into the memory as they are. (decision 34)
- `lb conflict add`, `lb conflicts [--all]`, `lb conflict resolve` and `lb retire`; `lb show` gives a record's conflicts. (new-conflict-link)
- Findings of `lb check` are errors (exit 4) or warnings (exit 0 when alone); an open conflict is a warning. (new-check-severity)
- `lb refs for PATH` and `lb refs files KEY|area:KEY` show links both ways; a direct link comes before one through the area. (decision "What a ref and an area path can name")
- `lb refs suggest` writes nothing; `lb refs apply` adds the chosen links of a saved list, all or none. (decision "Links are suggested to a list and applied from it by choice")
- `lb check` reports links that are lost, unclear or cannot be read; a rename is no finding. (decision "What lb check says about links")
- `lb context` prints its text as it is counted; a budget under the mandatory part exits 6 and names the smallest one that works (`minimum_budget` with --json). The commands it prints run in the folder where it ran, with the same -C. (decision "lb context ranks chunks inside a strict budget and keeps mandatory rules")
- `lb view` serves the memory to the browser of this computer, read only, until Ctrl+C, also when its starter ignores Ctrl+C: 127.0.0.1 alone, a key for each session, a one-time ticket for the opened browser. `--json` prints one line and opens nothing. (new-view-session)

