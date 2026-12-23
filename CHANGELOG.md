# Changelog

## Unreleased

- The release updates the Homebrew formula `bobuk-io/tap/lorebook` (`scripts/homebrew.sh --publish`, step 5 of RELEASING.md) from `packaging/homebrew/lorebook.rb.in`.
- `scripts/release_next.sh` releases the version in `Cargo.toml` with one command, on Linux or macOS: tag, GitHub release, Homebrew formula, crates.io (RELEASING.md).

## 0.1.2

For cm, whose memory now lives in lorebook (`.lorebook/`, `owner = "cm"`).

- The landed export: a store can keep the export as main has it; a landing writes the files that differ from it, so a
  lesson, a retire, an area or a discarded file with no carrier lands too. `discard` marks files of main for removal.
- A numbered draft takes its number at once (`Subject::Numbered`); `Store::take` takes one record as a file says it.
- `at` is a date or a UTC time (`YYYY-MM-DDTHH:MM:SSZ`).
- Reading cm's old export drops a why link that closes a cycle with replaces; `lb import --cm` reports it.
- `put_translation` no longer needs a mutable store.

## 0.1.1

- Writers in parallel on one store: every write takes the store's write lock before it reads, so numbers (with a
  floor) are given each once and in turn, one of several edits on the same base goes through, and a second writer
  waits instead of failing with "database is locked".

## 0.1.0

The first release.

- The store: records cut into chunks with token counts, a deterministic export sealed by a content hash, `lb init`,
  `area`, `add`, `edit`, `show`, `list`, `check`, `sync`, `adopt`.
- Search over chunks (FTS5, BM25, prefixes, stems) and `lb context` within a token budget.
- Branches: `lb status`, `renumber`, `history`, `stale`, `pending`, `search --pending`.
- `[[include]]` of another repository's memory; `lb init --cm`, `lb import --cm`.
- Agents: `lb agent install`, `lb import --prompt`, `lb defrag [--prompt]`.
- lorebook-core for hosts: a number floor, retire, versions, journal, translation cache, search in the person's
  language, kinds kept out of the export, drafts on carriers and their landing, lessons with cues.
