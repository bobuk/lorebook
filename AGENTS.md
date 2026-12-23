lorebook keeps the memory of a project for coding agents; its command is `lb` (`lb show d-0001`).

## Memory of this repository

- The Spec of lorebook lives in lorebook itself (decision 19). Build lb first, `cargo build`, and use `./target/debug/lb` wherever the block below says `lb`.
- `lb show spec-<area> --full` before you change an area's behaviour; record each decision with lb and add its bullet to the area spec.
- Discussions with the person are drafts in drafts/; their results are decisions in simplified English. Everything in this repository is in English.

## Develop

- Version control is spruce: one task branch per task, `spruce commit` checkpoints, `spruce finish --desc "…"` (What / Checked / Left). People merge.
- Before `spruce finish`, all of these pass:
  ```sh
  cargo fmt --all
  cargo clippy --workspace --all-targets -- -D warnings
  python3 scripts/test_changed.py
  ```
- While you work run only the tests of what you changed, by name; never the whole suite. The script runs the tests closest to the change, at most a tenth of all (`--part 3`: a third, `--part 1`: every test); the CI on GitHub runs every test.
- Libraries first; tests use insta, rstest and proptest where they save code. Every test runs in its own temp folder, in parallel with every other test, with no global env changes; lb CLI tests `git init` their folder so the store goes into its .git.
- lorebook-core reads no environment and no current folder and never prints; the binary lb does.

<!-- lorebook:begin -->
## Project memory (lorebook)

This project keeps its memory (decisions, area specs, logic, maps, plans) in lorebook. Read and write it only with `lb`; never open files under .lorebook/.

- Before work: `lb context <files you will change>` (add `--query "<topic>"`). Before you change behaviour: `lb search <words>`, then `lb show <KEY>` or `lb show <KEY>#<n>` for one chunk.
- After a decision (a choice someone could later ask "why?" about): `lb add --area <area> --title "…" --text "…"`, with `--why`, `--ref <path>`, `--replaces <KEY>` when it changes an earlier one; then a bullet in the area spec with `lb edit spec-<area> --base <version> …`.
- Branches: `lb status`; after a pull, `lb renumber`. Before you finish: `lb check` must say "memory ok".
- The lorebook skill has the details; `lb --help` lists every command.
<!-- lorebook:end -->
