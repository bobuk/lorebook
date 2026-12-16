cm parity 3: lessons with cues

## What

- `lessons.rs` (decision 51, plan-cm part 3), modelled on cm-memory's lesson_cue.rs, lessons.rs, lesson_versions.rs and cm's scripts/runs/lessons.luau:
  - `Cue` (areas, stacks, role, failure, text): cleaned, one line, kept in the head as cue_* fields, read back from cm's own files.
  - `NewLesson`, `Lesson`; `write_lesson` (checks, active at once, numbered above the floor), `rewrite_lesson` on the current version, `bring_back_version` (cm's Undo; `retire`/`bring_back` from part 1), `lessons()` newest first.
  - `fitting_lessons(Work, limit)` and `score`: cm's rule (every set field matches; more fields, then newer; at most 5).
- `New` and `Edit` carry `extra` (the fields of a kind).
- Memory: decision 51, spec-format, plan-cm (parts 1-3 done), area paths.

## Checked

- `cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings`: clean. `cargo test --workspace`: 68 tests pass; new: a lesson's file and its reading back, the checks, cm's picking order with a retire, rewrite on a stale base and bring back, a lesson file in cm's own format.
- `lb check`: memory ok.

## Left

- Moving cm itself onto lorebook-core is work in the cm repository (plan-cm, "After"): cm's Error and Kind map onto lorebook-core's, the train calls land, handoff becomes context.