```toml
key = "spec-cli"
kind = "spec"
area = "cli"
state = "active"
version = "v-e87609303e382114"
seq = 25
base = "v-a6aa7143861b6b1f"
author = "worker:work"
human = false
adr = false
title = "cli spec"
at = 2026-12-26T00:06:56Z
```

# lb command

- Every command: --json, no questions, a fixed exit code table, -C PATH. (decision 9)
- `lb check` is the check for CI: it refuses export files that lb did not write, and checks heads, links, cycles, limits, numbers and refs. (decisions 11, 18)
- `lb stale` finds records whose linked code changed, was renamed or went away after them, also through the area. (decision 63)
- `lb sync` brings the store up to this checkout's export. (decision 38)
- `lb status`, `lb renumber`, `lb history`, `lb stale`, `lb pending` read git; outside git they exit 6. (decisions 39, 40, 63)
- Exit codes: 0 done, 1 failed, 2 bad arguments, 3 not found, 4 check found problems, 5 stale base, 6 refused by a rule, 7 owned by cm, 8 done with new warnings. (decision 33)
- `lb adopt` takes files lb did not write into the memory as they are. (decision 34)
- `lb conflict add`, `lb conflicts [--all]`, `lb conflict resolve` and `lb retire`; `lb show` gives a record's conflicts. (decision 55)
- Findings of `lb check` are errors (exit 4) or warnings (exit 0 when alone); an open conflict is a warning. Similar records and cues that never come are new warnings: exit 8 when there is no error. (decision 57)
- `lb refs for PATH` and `lb refs files KEY|area:KEY` show links both ways; a direct link comes before one through the area. (decision 59)
- `lb refs suggest` writes nothing; `lb refs apply` adds the chosen links of a saved list, all or none. (decision 62)
- `lb check` reports links that are lost, unclear or cannot be read; a rename is no finding. (decision 65)
- `lb context` prints its text as it is counted; a budget under the mandatory part exits 6 and names the smallest one that works (`minimum_budget` with --json). The commands it prints run in the folder where it ran, with the same -C. (decision 73)
- `lb view` serves the memory to the browser of this computer, read only, until Ctrl+C, also when its starter ignores Ctrl+C: 127.0.0.1 alone, a key for each session, a one-time ticket for the opened browser. `--json` prints one line and opens nothing. (decision 79)
- `lb view` shows the text of a record as formatted Markdown: HTML stays text, images are not loaded, a link leads outside only with `http`, `https` or `mailto` and when a person opens it, a key opens the record of the right memory. (decision new-view-markdown)
- After `lb add` and `lb edit` code 8 means saved: never repeat the command. `--json` has `saved`, `new_warnings`, `cue_status` and `diagnostics`; every older field stays. (decision 82)
- `lb add` and `lb edit` take the fields of a lesson: `--cue-area`, `--cue-stack`, `--cue-role`, `--cue-failure`, `--lesson`, `--evidence`; `--cues FILE` on add, edit and check is the host's description of its tasks. (decision 84)
- `lb agent install`, `lb agent uninstall`: `--agent`, `--dry-run`; `--json` lists `changed`, `deleted`, `conflicts` and, for install, the mode and limitations of each client. (decision 90)
- `lb agent hook CLIENT` reads one event from stdin and prints the answer of the client's protocol or nothing (`{}` for Cursor); always exit 0. (decision 94)
- `lb mcp` speaks JSON-RPC over stdin and stdout until stdin ends; tools answer as the commands, errors carry their exit code. (decision 91)
- lb reads the git dir, the branch and the branches of a plain checkout from its files and asks git in every other case; on macOS it starts the git behind /usr/bin/git directly. (decision 93)
