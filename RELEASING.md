# Releasing

## Through CM (the usual way)

A release is an ordinary task: it sets the new version in `Cargo.toml` (`[workspace.package]` and the `lorebook-core`
entry of `[workspace.dependencies]`), updates `Cargo.lock` (`cargo update --workspace`) and renames `## Unreleased` in
`CHANGELOG.md` to `## <version>`. When it is on `main` in GitHub, the CM deploy runs `scripts/release_next.sh` from a
clean checkout of that commit, on Linux or macOS. The person sets the deploy command in CM and starts the deploy.

The script:

1. Refuses when `Cargo.toml`, `Cargo.lock` and the newest version section of `CHANGELOG.md` do not name one version.
2. Prints `NOTHING_TO_RELEASE v<version>` and exits 0 when the version is out everywhere, so a deploy after every
   landing is harmless. When only the Homebrew formula is stale, it writes only that. When GitHub or crates.io does not
   answer, it stops: no answer does not mean "missing".
3. Refuses when the checkout has uncommitted changes, the commit is not on `main` in GitHub, or the tag of a release
   that is not finished is on another commit.
4. Runs the stages, each headed `==> [mm:ss] <stage>`:
   - **checks**: asks GitHub for the latest run of the workflow `ci` for the push of this commit to `main`. Passed:
     fmt, clippy and the tests are not repeated. Still going: waits up to 30 minutes (one minute for a run that has not
     shown up). Failed or cancelled: refuses. No run, no answer or the wait over: runs them here, the tests with
     `cargo nextest run --workspace` and `cargo test --workspace --doc`, or `cargo test --workspace` without nextest.
     `RELEASE_FULL_CHECKS=1` runs them here without asking. `cargo package --workspace` always runs here;
   - **tag**: creates `v<version>` on the commit in GitHub, which starts the `release` workflow;
   - **workflow release**: waits for that run; skipped when the release has its 4 archives;
   - **homebrew**: `scripts/homebrew.sh --publish` (below);
   - **crates.io**: `cargo publish` for `lorebook-core`, then `lorebook`, skipping what is already there;
   - **final check**: the archives, the crates and the formula; exit 1 with one line that names what is missing.

After a failure, fix the cause (rerun a failed workflow on GitHub) and run the script again **on the same commit**: it
goes on where it stopped. When `main` has moved on since the tag, check out the tagged commit and run it there.

It needs `gh auth login` (this repository and `bobuk-io/homebrew-tap`) and `cargo login`, and no git remote. It never
reads credential files or prints the environment. The waits are environment variables, listed at the top of the script.
`ci/release_next_test.sh` tests it with stub tools and no network.

## By hand (the fallback)

1. Update the version in `Cargo.toml` (`[workspace.package]` and the `lorebook-core` entry of
   `[workspace.dependencies]`); add a section to `CHANGELOG.md` headed `## <version>`.
2. Check:
   ```sh
   cargo fmt --all --check
   cargo clippy --workspace --all-targets -- -D warnings
   cargo test --workspace
   cargo package --workspace            # builds every crate from its packaged sources
   ./target/debug/lb check
   ```
3. Land the change on `main`, then tag and push the tag:
   ```sh
   git tag v<version> && git push origin v<version>
   ```
   The `release` workflow builds `lb` for Linux and macOS (x86_64 and arm64) and creates the GitHub release with the
   archives, their SHA-256 sums and the changelog section as notes.
4. Publish to crates.io, the library first: `cargo publish --workspace` (or `-p lorebook-core`, then `-p lorebook`).
5. Homebrew: when the `release` workflow has made the GitHub release, write the formula of the version to the tap:
   ```sh
   scripts/homebrew.sh --publish
   ```
   It prints `HOMEBREW_UPDATED …`, or says the formula is current; it is safe to run again. Check with
   `scripts/homebrew.sh --check` (exit 0: the tap has the formula of this version).

The CLI's package is `lorebook`; the binary it installs is `lb`.

## Homebrew

`brew install bobuk-io/tap/lorebook` installs the prebuilt archive of the latest release. The formula is
`packaging/homebrew/lorebook.rb.in` with `@VERSION@` and one `@SHA256_<TARGET>@` per target (the target in capitals,
`-` as `_`, e.g. `@SHA256_AARCH64_APPLE_DARWIN@`); change the formula there, not in the tap: the next
`scripts/homebrew.sh --publish` writes it.

`scripts/homebrew.sh` renders it for the version in `Cargo.toml` with the sha256 from the release's 4
`lb-v<version>-<target>.tar.gz.sha256` assets. It refuses, writing nothing, when the release is a draft or a
prerelease, or lacks an archive or its `.sha256`. With `--publish` it writes the result to `Formula/lorebook.rb` in
`bobuk-io/homebrew-tap` through `gh api -X PUT repos/bobuk-io/homebrew-tap/contents/Formula/lorebook.rb` (the person's
`gh auth login`, with the sha of the file it replaces, message `chore(lorebook): update formula to <version>`); when
the tap already has exactly that content it writes nothing. Without arguments it prints the formula; `--check` exits
0 when the tap has exactly it. `HOMEBREW_TAP_REPO` overrides the tap. `ci/homebrew_test.sh` tests the script with a
stub `gh` and no network.
