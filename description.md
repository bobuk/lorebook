Stage 2: FTS5 search over chunks and lb context with a token budget

## What

- Search (decisions 17, 36): an FTS5 table over the chunks of current versions (title plus the fields of the kind, chunk text, English stems; migration V2, a store made before it is indexed when opened). A word matches by typed prefix or by stem; BM25 with the title weighing 3; chunks with every word first, any-word chunks fill the limit; 2 chunks per record. `lb search WORDS [--kind] [--area] [--all] [--limit]`.
- Context (decisions 10, 15, 37): `lb context [PATHS] [--area] [--query] [--budget] [--decisions]`: areas from paths through the area globs (deeper first, then parents), area spec chunks up to 60% of the budget, up to 5 decisions (refs naming the paths, query hits, newest of the areas), then query chunks of any kind; the rendered text is counted and never goes over the budget; what did not fit is listed by address.
- Memory: decisions 36 and 37 recorded with lb, spec-index and plan-roadmap updated, the index area now lists search.rs, stems.rs and context.rs; AGENTS.md tells agents to run `lb context` before work and `lb search` before changing behaviour.

## Checked

- `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`: clean. `cargo test --workspace`: 34 tests pass (stems, query expression, word forms, filters, any-word fill, context order, context never over budget for budgets 20 to 400, context without an area, CLI search and context).
- Stage 2 check against cm: lb loaded cm's docs/memory export (507 records, read only) in 1.2 s; for four queries lb search found 21 of the 22 records that `cm memory search -p cm` put in its top 10 and that are in the local export. The one missed (lesson-5) has none of the query words in the local export; cm's live store has a later version. A query, including the export check, takes about 41 ms.
- `lb check` on this repository: memory ok.

## Left

- Every command reads and hashes every export file to see whether git changed it (about 40 ms on 500 records); a cheaper check (mtimes, or git's index) can come with stage 3.
- Branch carriers, renumbering, lb status and the shared store are stage 3.