Stage 3a: git-aware memory: lb status, renumber, history, stale, pending

## What

- Branches carry pending memory in their export (decision 39, replaces 16): a file that differs from the merge base with main is pending; main's export is active.
- `lb renumber` (decision 39): when two branches add a decision with the same number, the branch that lands second moves its records past main's numbers and rewrites references (replaces, why, replaced_by, keys and "decision N" in text) in the files it changed; main's file goes back to its path. It works before a pull and after a pull that left conflict markers (this branch's text comes from its last commit without markers). `lb sync` with conflict markers refuses and names `lb renumber`.
- `lb status`: pending records of this branch, conflict markers, the numbers renumber would move, whether main moved on.
- `lb pending`, `lb search --pending` (decision 40, replaces 23): other branches' and worktrees' pending records, read from git objects; keys come back as branch:KEY; branches this one grew from are skipped. `lb add` notes another branch's pending record on the same topic.
- `lb history KEY`, `lb stale` (decision 41): commits of a record's file with the version each left; active records whose refs changed after the record's last commit, or are gone.
- The store stays one per worktree, a cache of its export (decision 38, replaces 17 and 35); sync reads only files whose size or mtime changed (migration V3). `lb list` sums the stored chunk tokens instead of counting again (0.7 s → 40 ms).
- git is a subprocess with explicit plumbing commands (`git.rs`); main is `[git] main`, else origin/main in a spruce repository, else origin's HEAD, origin/main, main, origin/master, master.
- Memory: decisions 38-41 with lb; spec-index, spec-format, spec-cli, plan-roadmap and area paths updated; AGENTS.md lists the branch commands.

## Checked

- `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`: clean. `cargo test --workspace`: 42 tests pass. New: renumber before a pull (status shows the move, references and "decision N" are rewritten, the pull is then clean), after a pull committed with conflict markers, pending/search --pending/the same-topic note, history, stale; unit tests for blob ids, prose and key rewriting, conflict markers, refs with lines.
- On this repository: `lb status` lists the pending decisions of the stage branches against origin/main in about 0.4 s; `lb stale` flags d-0035 (ctx.rs changed after it); `lb check`: memory ok.

## Left

- Stage 3b: [[include]] of another repository's memory, owner = "cm" checks, import of a cm export.
- A record changed on both sides is left to a person (lb status lists the markers).