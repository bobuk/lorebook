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

The CLI's package is `lorebook`; the binary it installs is `lb`.
