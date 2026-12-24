```toml
key = "spec-agents"
kind = "spec"
area = "agents"
state = "active"
version = "v-4a2b16806f5128f1"
seq = 6
base = "v-b9d0cef6d531979c"
author = "worker:work"
human = false
adr = false
title = "agents spec"
at = 2026-12-24T21:23:40Z
```

# Agents

- Agents read with `lb context` and `lb search`, write with `lb add` and `lb edit`, and never open .lorebook/. (decisions 19, 21)
- First version: the CLI, a skill and the block in the root AGENTS.md; a hook and lb mcp later. (decision 28)
- Existing documents come in through `lb import --prompt`, an agent's task per area; the person decides what happens to the sources. (decision 29)
- lb reminds when memory needs cleaning; the person asks an agent, which works from `lb defrag --prompt` on its own branch. (decision 30)
- lb calls no model. (decision 19)
- `lb agent install`: the marked block in AGENTS.md (CLAUDE.md, GEMINI.md), the Claude Code skill, .ignore; safe to run again. (decision 44)
- `lb import --prompt` lists documents by area, marking those records already refer to. (decision 45)
- Cleaning hints: over limit, one-sided replace, spec citing a replaced record, possible duplicate; lb check says so in one line. (decision 46)
- An agent that finds two records that cannot both hold links them with `lb conflict add` and tells the person; it does not pick the winner by itself. (new-conflict-link)
- Agents link decisions to code with `--ref` and areas with `--path`, read links with `lb refs`, and choose every suggested link themselves. (decision "Links are suggested to a list and applied from it by choice")

