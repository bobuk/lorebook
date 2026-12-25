# lorebook-core

The library behind [`lb`](https://github.com/bobuk/lorebook): the memory of a project for coding agents.

- A SQLite store of records (decisions, area specs, logic, maps, plans, lessons) cut into chunks with token counts.
- Full-text search over the chunks (FTS5, prefixes, Snowball stems, near spellings), ranked the same way over one memory
  or several. A Russian query finds English records by bundled word lists, with no model and no network; a caller with a
  translation of its own can still give it in `Query::also`. `search_eval` measures the quality.
- A context block for an agent that never goes over its token budget (4000 by default): the mandatory rules of the areas,
  then the closest chunks by one ranking, each text once, and the complete list of what is left out in
  `Context::omissions`. A budget under the mandatory part is `Error::Budget` with the one that is enough.
- The same choice for a session that did not ask: `Store::deliver` leaves out weak matches and what the session was given
  (`Deliveries`, a file of its own next to the store), and gives nothing when nothing is left. A delivery that is not
  confirmed comes again.
- A deterministic text export (one Markdown file with a TOML head per record), sealed by a content hash, that carries
  the memory through git; branches, renumbering and conflict markers are handled.
- Links from records and areas to files, folders and masks, asked both ways and followed through git renames;
  suggestions for records without links, and their application as one checked list.
- Conflicts between two records that contradict each other: `Store::add_conflict` makes one versioned link per pair,
  `Store::conflicts` lists them, `Store::resolve_conflict` explains one on its current version. A link is open while
  both sides are active and nobody explained it: `Store::retire` closes it, `Store::bring_back` opens it again.
  `check` gives a finding of `Severity::Warning` for each open one, `Store::conflict_warnings` also for those that are
  never exported, and `Store::context` puts them next to the records it selects, inside the budget. Two links of one
  pair after a merge are the problem `ambiguous_conflict`. After `renumber`, call `Store::follow_moves` before the
  next sync if the store has kinds kept out of the export.
- Diagnostics: `Store::add_diagnosed`, `edit_diagnosed`, `write_lesson_diagnosed` and `rewrite_lesson_diagnosed` save
  once and also return similar active records and whether a lesson can ever apply in the host's `CueSpace`.
  `Store::audit` looks at every active record, `check_diagnosed` at an export next to the findings of `check`. They
  never merge or refuse anything.
- The reviewed import of a project's documents (AGENTS.md, CLAUDE.md, decision records): `preview_import` proposes records
  and areas and compares them with the memory, `check_import` validates a chosen list, `apply_import` writes all of it or
  nothing. The documents are given by the caller and never changed.
- A `Reader` of a memory together with the ones it includes, for programs that show it to a person: areas, lists, search,
  one record with its links and replacement chain, and its commits. Equal keys of two memories stay apart.
- For host programs with their own landing (such as a merge train): drafts on carriers, landing, lessons with cues,
  a translation cache, kinds kept out of the export.

The library reads no environment and no current folder and never prints. See the
[repository](https://github.com/bobuk/lorebook) for the command and the design.

License: MIT.
