# lorebook

The memory of a project for coding agents. Decisions, area specs, plans and notes live in one SQLite store, cut into small pieces with token counts, so an agent reads what it needs and nothing more. A deterministic text export in `.lorebook/` carries the memory through git, with the code.

```sh
lb init
lb area add train --title "Merge train" --about "How work lands on main." --path 'src/train/**'
lb add --area train --title "Deploy only from main" --text "No deploys from branches."
lb show d-0001          # the short part, and the chunks there are
lb show spec-train#3    # one chunk
lb check                # the export is what lb wrote, links and limits hold
```

Agents use `lb` from the shell; people ask agents. The command is `lb`, the crates are `lorebook` and `lorebook-core`.

Status: early. See `lb show plan-roadmap`.

License: MIT.
