# Releasing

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
