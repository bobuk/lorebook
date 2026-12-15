Stage 3b: include other repositories' memory read only; read and import cm's export

## What

- `[[include]]` (decision 42, after 27): another repository's memory, by name and path. lb opens its store, syncs it and only reads it; a missing one is skipped with a note. `lb search` merges hits of all memories by BM25 score (keys `name:KEY`; `--area` keeps to this memory); `lb context` adds query chunks from included memories; `lb show name:KEY`.
- cm (decision 43, after 20 and 22): `lb init --cm` writes a lorebook.toml that reads cm's docs/memory in place (owner cm, lesson kind); writes are refused, `lb check` skips seals and canonical form there; a numbered record without a number takes it from its key (cm's lessons). `lb import --cm DIR` loads cm's export into an lb memory: versions sealed again, one-sided replaces completed unless that makes a cycle, cm's kinds added to lorebook.toml after a successful import; refused when keys or areas are taken.
- A load refused by many problems names five and counts the rest.
- Memory: decisions 42, 43; spec-format, spec-index, plan-roadmap (stage 3 done), area paths; AGENTS.md mentions include and the cm commands.

## Checked

- `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`: clean. `cargo test --workspace`: 45 tests pass; new: a cm memory read in place and refusing writes, a cm export imported (numbers from keys, completed replaces, the lesson kind, a second import refused), an included memory in search, show and context.
- On a copy of cm's docs/memory (cm's repository untouched): `lb init --cm` reads 507 records and refuses writes; `lb check` lists only cm's 141 one-sided replaces. `lb import --cm` into a new lb memory: 12 areas, 507 records in 1.6 s, 140 replaces completed, `lb check` leaves one (a cycle in cm's data: d-0388 why d-0370). A sub repository including the copy finds cm's deploy decisions as cm:d-0406 and puts them in its context.
- `lb check` on this repository: memory ok.

## Left

- Stage 4: lb agent install, the skill, lb import --prompt and lb defrag --prompt.