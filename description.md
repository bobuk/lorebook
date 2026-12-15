Stage 4: agents: lb agent install, the skill, import and cleaning tasks

## What

- `lb agent install [--agent claude|codex|cursor|gemini] [--dry-run]` (decision 44): lb's rules between `<!-- lorebook:begin/end -->` in AGENTS.md (put back in place on every run), CLAUDE.md (`@AGENTS.md`) and the skill `.claude/skills/lorebook/SKILL.md` for Claude Code, GEMINI.md when asked or present, the export in .ignore.
- `lb import --prompt [--area]` (decision 45): the task of bringing a project's documents into memory, documents grouped by area with tokens and `[in memory]` where a record's refs name them; `lb import --cm` stays.
- Cleaning (decision 46): `hints` in lorebook-core (over limit, one-sided replace, a spec citing a replaced record, possible duplicates); `lb check` adds one line when there are any; `lb defrag` lists them; `lb defrag --prompt` prints the cleaning task with lb stale's findings.
- Fix: `--text` and `--short` take values that start with "-" (a spec's bullet list was refused by clap).
- This repository now uses the installed block and skill; AGENTS.md keeps only what is particular to lorebook. The hints found a real problem here: spec-index still cited replaced decision 17 (bullet removed).
- Memory: decisions 44-46, spec-agents, plan-roadmap (stage 4 done), agents area paths.

## Checked

- `cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings`: clean. `cargo test --workspace`: 50 tests pass; new: install (fresh files, a second run changes nothing, gemini dry run), the import task (documents, [in memory], unknown area), cleaning hints in check, defrag and the task; unit tests for the block and for citations.
- On cm's imported memory (507 records): 6 hints (3 possible duplicates, 2 specs citing replaced decisions, 1 one-sided replace).
- `lb check`: memory ok.

## Left

- A hook that feeds lb context by itself and lb mcp, only if the CLI is not enough (decision 28).