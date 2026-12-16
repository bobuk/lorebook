cm parity 1: the library basics cm needs from lorebook-core

## What

- plan-cm: the plan of moving cm from cm-memory to lorebook-core, from a reading of how cm uses cm-memory (cm-api, cm-train, cm-foreman, cm-daemon, cm-review): part 1 library basics, part 2 pending versions and landing, part 3 lessons.
- Part 1 (decisions 47-49):
  - Host API (`host.rs`): `set_number_floor`/`number_floor`, `retire`/`bring_back` on a base version, `versions(key)`, `journal(kind, limit)`, `translation`/`put_translation` (migration V4).
  - Search: `[search] language` (name or ISO code, 18 Snowball languages) stems non-ASCII words, the store reindexes when it changes; `Query.also` (other texts joined by OR); `search_records` (one hit per record with number and short part); the area filter moved into SQL, so a narrow search fills its limit.
  - Kinds with `export = false`: stored and searched, never exported, kept across sync (cm's board history).
- Memory: decisions 47-49, spec-index, spec-format, plan-cm, area paths.

## Checked

- `cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings`: clean. `cargo test --workspace`: 57 tests pass; new: the floor, retire with a stale base and back, versions and journal, the translation cache, Russian word forms, another text, record hits, the area filter filling the limit, an unexported kind surviving a load.
- `lb check`: memory ok.

## Left

- plan-cm part 2 (pending versions with carriers, land, drop) and part 3 (lessons).