cm parity 2: drafts on carriers and their landing

## What

- `pending.rs` (decision 50, plan-cm part 2), modelled on cm-memory's propose.rs and land.rs:
  - `propose(cfg, Proposal{subject, carrier, …, base, replaces, why, refs, extra})`: one draft per record and carrier (a retry replaces it), a stale base refused, new numbered records wait as `new-<slug>`; links of the targets must exist (as records or drafts).
  - A draft is a version row with a carrier (migration V5: `links`, `dropped`): no chunks, no search rows; every current-version query now skips drafts. `show(key)` falls back to the newest live draft; `drafts(carrier)`, `drafts_of(key)`, `carriers(prefix)`.
  - `land(cfg, carriers)`: numbers above the floor, key renamed in links, search rows and other drafts' links, the draft becomes current with chunks and search rows, replaces marked; returns export files to write/remove and the keys given.
  - `drop_carrier`: drafts stay as dropped. `State` gains Pending and Dropped, which an export never holds (refused when read).
  - `load` (and so sync) keeps every draft.
- Memory: decision 50, spec-index, plan-cm, area paths.

## Checked

- `cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings`: clean. `cargo test --workspace`: 61 tests pass; new: a draft hidden from lists and search, a retry, a stale base, landing with a floor, a replace, a link from another ticket's draft that follows the new key, the export files, drop, drafts surviving a load.
- `lb check`: memory ok.

## Left

- plan-cm part 3: lessons.