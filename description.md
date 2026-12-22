Выпуск lorebook одной командой, на Linux

lorebook has no release command: versions 0.1.0 to 0.1.2 were published by hand. The owner wants to release it as spruce is released: by a deploy of CM, on the Linux Machine, not on the Mac.

Add `scripts/release_next.sh` (and `scripts/homebrew.sh`) after the scripts of the same names in the repository `bobuk/spruce-vcs` (take them from its `main` on GitHub; take over the change of the spruce Ticket `relchecks#01` if it has landed, else write criterion 2 here yourself).

Criteria:
1. Stages: refuse when the version files, the lock file and CHANGELOG.md disagree or HEAD is not on `main` in GitHub; tag `v<version>` through `gh`; wait for the workflow `release`; write the Homebrew formula `Formula/lorebook.rb` in `bobuk-io/homebrew-tap`; publish `lorebook-core`, then `lorebook`, on crates.io, only what is missing; a final check of all of it. No PyPI.
2. Tests are not repeated for a commit whose workflow `ci` on `main` passed: ask GitHub, wait for a run still going, refuse on a failed one. With no answer run fmt, clippy and the tests here (`cargo nextest run --workspace` when installed). `cargo package` always runs.
3. When the version is already out everywhere it prints `NOTHING_TO_RELEASE v<version>` and exits 0, so a deploy after every landing publishes nothing until the version changes. A second start after a failure goes on where it stopped.
4. It works on Linux and on macOS (Bash 3.2, no GNU-only or BSD-only flags), non-interactive, needs only `gh` and `cargo` logins, never reads or prints credentials.
5. `ci/release_next_test.sh` with stubs and no network, run by `ci.yml` on both systems.
6. AGENTS.md says in a few lines how to release.
7. Do not change the version and publish nothing in this Ticket.

Linux work.

## Criteria

This Request has no Draft and no Spec: it went straight to this Ticket. Before you change code, write the Done criteria you work to, from the text above, in `## Criteria` of your Report: the review reads them as this Ticket's criteria. When the text is too unclear to write them, say so in `## Gaps` and change nothing.