# lorebook-core

The library behind [`lb`](https://github.com/bobuk/lorebook): the memory of a project for coding agents.

- A SQLite store of records (decisions, area specs, logic, maps, plans, lessons) cut into chunks with token counts.
- Full-text search over the chunks (FTS5, BM25, prefixes, Snowball stems), and a context block for an agent that
  never goes over its token budget.
- A deterministic text export (one Markdown file with a TOML head per record), sealed by a content hash, that carries
  the memory through git; branches, renumbering and conflict markers are handled.
- For host programs with their own landing (such as a merge train): drafts on carriers, landing, lessons with cues,
  a translation cache, kinds kept out of the export.

The library reads no environment and no current folder and never prints. See the
[repository](https://github.com/bobuk/lorebook) for the command and the design.

License: MIT.
