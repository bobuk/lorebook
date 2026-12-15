Stage 1: workspace, SQLite store, chunks, export and rebuild, lb basics

## What

- Rust workspace: `lorebook-core` (library) and `lorebook` (binary `lb`), MIT.
- lorebook-core: lorebook.toml with default kinds and key templates; the record file format (fenced TOML head written in a fixed order, `version` = content hash that seals the file); records cut into chunks by structure with o200k token counts; the SQLite store with migrations (areas, records, versions, links, chunks); add with numbers and replaces, edit on a base version (stale base refused); validation (links, cycles, keys, numbers, limits); export, sync (reload when export files changed), check, adopt. Reads cm's export heads (Unix `at`, cue fields).
- lb: init, area (list/show/add/set), add, edit, show (short part, `KEY#N`, `--full`), list, check (exit 4), sync, adopt; `--json`, `-C`; exit code table; writes refused when `owner = "cm"`.
- lorebook's own memory is now written by lb: all files adopted (version, canonical form), decisions 33-35 recorded with lb, area paths point to the code, specs and plan-roadmap updated.
- AGENTS.md: how to read and write memory with lb, spruce workflow, checks before finish. README.

## Checked

- `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`: clean.
- `cargo test --workspace`: 24 tests pass (head round trip incl. proptest, chunking, store add/edit/stale/replace/cycles, export → load byte for byte, bad export keeps the store, this repository's memory round trips, lb end to end in temp git folders).
- `lb check` on this repository: memory ok.

## Left

- Store is per worktree until stage 3 (decision 35); no branch carriers, renumbering or `lb status` yet.
- No search and no `lb context` yet (stage 2).
- `lorebook-spruce` crate not made yet (stage 5).