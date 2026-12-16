Stage 6: release: crate metadata, CI, release workflow, install.sh

## What

- Crates ready for crates.io (decision 52): `lorebook-core` and `lorebook` (binary `lb`), 0.1.0, MIT, keywords and categories, a README per crate; rust-version 1.89 (rusqlite 0.43 needs it).
- `.github/workflows/ci.yml`: fmt, clippy, tests on Linux and macOS with no user git config, `lb check`, an MSRV build on 1.89, `cargo package`.
- `.github/workflows/release.yml`: on a `v*` tag, `lb` for Linux and macOS (x86_64, arm64), archives with SHA-256 sums, a GitHub release with the changelog section (as spruce does).
- `install.sh` (build from a checkout into ~/.local/bin), `CHANGELOG.md`, `RELEASING.md`, an English README for the public.
- Memory: decision 52, spec-product.

## Checked

- `cargo package --workspace`: both crates build from their packaged sources (lorebook-core 66 KB, lorebook 31 KB). `cargo fmt --check`, `lb check`: clean.
- crates.io: the names lorebook and lorebook-core are free.

## Left

- Merging the stack into main, making the repository public, the v0.1.0 tag and `cargo publish` wait for the person.