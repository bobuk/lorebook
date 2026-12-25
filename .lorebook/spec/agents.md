```toml
key = "spec-agents"
kind = "spec"
area = "agents"
state = "active"
version = "v-f60955b1024f5569"
seq = 16
base = "v-66d6e928ab607b4f"
author = "worker:fix"
human = false
adr = false
title = "agents spec"
at = 2026-12-25T00:03:23Z
```

# Agents

- Agents read with `lb context` and `lb search`, write with `lb add` and `lb edit`, and never open .lorebook/. (decisions 19, 21)
- First version: the CLI, a skill and the block in the root AGENTS.md; a hook and lb mcp later. (decision 28)
- `lb import` proposes records from the documents of a project and says what it cannot decide; only a list that a person confirms with `--apply FILE --yes` is written, all of it or nothing. (new-reviewed-document-import)
- An import never changes the documents and never removes a record; imported records keep their source and fingerprints, so a repeated import shows what is new, changed or disputed. (new-reviewed-document-import)
- lb reminds when memory needs cleaning; the person asks an agent, which works from `lb defrag --prompt` on its own branch. (decision 30)
- lb calls no model. (decision 19)
- `lb agent install`: the marked block in AGENTS.md (CLAUDE.md, GEMINI.md), the Claude Code skill, .ignore; safe to run again. (decision 44)
- `lb import --prompt` gives an agent the proposals, the unresolved texts and the documents by area; it answers with a list and does not write by itself. (new-reviewed-document-import)
- Cleaning hints: over limit, one-sided replace, spec citing a replaced record, possible duplicate; lb check says so in one line. (decision 46)
- An agent that finds two records that cannot both hold links them with `lb conflict add` and tells the person; it does not pick the winner by itself. (new-conflict-link)
- Agents link decisions to code with `--ref` and areas with `--path`, read links with `lb refs`, and choose every suggested link themselves. (decision "Links are suggested to a list and applied from it by choice")
- Rules that every task in an area must know go into the section «Mandatory rules» or «Обязательные правила» of its spec; what a context leaves out an agent reads with the `lb show` commands it lists. (decision "lb context ranks chunks inside a strict budget and keeps mandatory rules")
- `lb view` is for people. An agent may suggest it; it reads with the commands and never writes the address of a session down. (new-people-read-in-the-browser, new-view-session)
- A lesson that fits no task of the host is reported with the field and the allowed values; without a description it is unchecked and nobody is warned. (decision "The host describes its tasks; a lesson no task fits is reported")
- An agent that gets a warning about a similar record reads both: the same is kept once, an opposite one is replaced or linked as a conflict, which ends the warning, a different one stays. (decision "Similar records are found by words, warned about and never merged")

