lorebook keeps the memory of a project for coding agents; its command is `lb` (`lb show d-0001`).

## Memory

- The Spec of lorebook lives in lorebook itself: lorebook.toml and .lorebook/. Read and write it only through lb (decision 19); never open files under .lorebook/.
- Build lb first: `cargo build`, then use `./target/debug/lb`.
- Before work: `lb context <files you will change>` (add `--query "<topic>"`); before you change behaviour: `lb search <words>`.
- Read: `lb area` lists the areas; `lb area show <area>`; `lb show spec-<area> --full` before you change an area's behaviour; `lb list --area <area>`; `lb show d-NNNN` (its short part), `lb show d-NNNN#2` (one chunk), `--full` (all).
- Write: `lb add --area <area> --title "…" --text "…"` (a decision by default; `--why d-NNNN`, `--ref <path>`, `--replaces d-NNNN` when it changes an earlier one); `lb edit <key> --base <version from lb show> …`; then add a bullet to the area spec with `lb edit spec-<area>`.
- Branches: `lb status` shows this branch's pending memory; after `spruce pull` (or when status lists numbers taken on main) run `lb renumber`; `lb pending` and `lb search --pending` show other branches' memory; `lb stale` lists records whose code changed after them.
- Other repositories: `[[include]]` in lorebook.toml makes their memory searchable here as `name:KEY` (read only; write it with `lb -C <path>`). `lb init --cm` reads a cm project's memory; `lb import --cm <dir>` imports cm's export.
- `lb check` must say "memory ok" before you finish.
- Discussions with the person are drafts in drafts/ (Russian); their results are decisions in simplified English.

## Develop

- Version control is spruce: one task branch per task, `spruce commit` checkpoints, `spruce finish --desc "…"` (What / Checked / Left). People merge.
- Before `spruce finish`, all of these pass:
  ```sh
  cargo fmt --all
  cargo clippy --workspace --all-targets -- -D warnings
  cargo test --workspace
  ```
- Libraries first; tests use insta, rstest and proptest where they save code. Every test runs in its own temp folder, in parallel with every other test, with no global env changes; lb CLI tests `git init` their folder so the store goes into its .git.
- lorebook-core reads no environment and no current folder and never prints; the binary lb does.
