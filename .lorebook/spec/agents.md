```toml
key = "spec-agents"
kind = "spec"
area = "agents"
state = "active"
version = "v-cdc62d455f6d97ce"
seq = 25
base = "v-8a7763ec4202d2fd"
author = "foreman"
human = false
adr = false
title = "agents spec"
at = 2026-12-25T17:07:05Z
```

# Agents

- Agents read with `lb context` and `lb search`, write with `lb add` and `lb edit`, and never open .lorebook/. (decisions 19, 21)
- Agents reach memory through the CLI, a skill and the block in the root AGENTS.md; hooks and `lb mcp` come on top. (decisions 28, 86, 91)
- `lb import` proposes records from the documents of a project and says what it cannot decide; only a list that a person confirms with `--apply FILE --yes` is written, all of it or nothing. (decision 70)
- An import never changes the documents and never removes a record; imported records keep their source and fingerprints, so a repeated import shows what is new, changed or disputed. (decision 70)
- `lb import --prompt` gives an agent the proposals, the unresolved texts and the documents by area; it answers with a list and does not write by itself. (decision 70)
- lb reminds when memory needs cleaning; the person asks an agent, which works from `lb defrag --prompt` on its own branch. (decision 30)
- Cleaning hints: over limit, one-sided replace, spec citing a replaced record, possible duplicate; lb check says so in one line. (decision 46)
- lb calls no model. (decision 19)
- `lb agent install`: the marked block in AGENTS.md (CLAUDE.md, GEMINI.md), the Claude Code skill, .ignore, hooks and MCP entries; safe to run again. `lb agent uninstall` takes back lb's own parts. (decisions 44, 90)
- Install and uninstall change all files or none. Foreign entries and comments stay; what somebody changed is left and reported. (decision 90)
- An agent that finds two records that cannot both hold links them with `lb conflict add` and tells the person; it does not pick the winner by itself. (decision 55)
- Agents link decisions to code with `--ref` and areas with `--path`, read links with `lb refs`, and choose every suggested link themselves. (decision 62)
- Rules that every task in an area must know go into the section «Mandatory rules» or «Обязательные правила» of its spec; what a context leaves out an agent reads with the `lb show` commands it lists. (decision 73)
- `lb view` is for people. An agent may suggest it; it reads with the commands and never writes the address of a session down. (decisions 75, 79)
- A lesson that fits no task of the host is reported with the field and the allowed values; without a description it is unchecked and nobody is warned. (decision 84)
- An agent that gets a warning about a similar record reads both: the same is kept once, an opposite one is replaced or linked as a conflict, which ends the warning, a different one stays. (decision 83)
- Hooks give memory at the start of a session and before the first edit in an area: Claude Code, Codex and Gemini CLI both, Cursor the start alone. That first edit is refused once, because only then the model reads the text before the change. (decision 86)
- A hook gives at most 2000 tokens, only close matches, and nothing in a project of cm. Silence is no answer: agents still use `lb context`. (decision 86)
- A hook ends within 200 ms and never stops the agent: no answer after 110 ms, every failure is silence with code 0. In a plain checkout git is asked beside the work and does not hold the answer; without it links are as last seen. (decision 94)
- MCP sends nothing by itself; lb never says that it does. Codex and Cursor get it because their hooks do not do everything. (decisions 86, 91)
- `lb context`, `lb status` and `lb check` renew old texts of lb only inside the project: a file that a link leads to outside is neither changed nor reported. (decision 95)
