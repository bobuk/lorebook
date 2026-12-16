# Changelog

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
