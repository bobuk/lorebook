# Changelog

## Unreleased

- **Several lb at one moment lose no record.** While one command saved a record, another one could load the memory from its
  files before the new file was there. The record was lost although `lb add` had reported it as saved, and its number was
  given again. A command that changes a memory now holds it until its files are written, and the others wait up to 10 s.
  Every lb that uses the memory needs this version: an older one does not know the lock.
- Two processes that open a new store together, as after a clone, no longer fail with `store migration` or
  `database is locked`.
- lorebook-core: `Store::lock` and `Store::begin` with `Held`. A host that writes the store and its export takes the lock
  itself.

## 0.2.1

- **`lb view` shows records as formatted Markdown**: headings, bold and italic, lists, quotes, tables, code and links in place
  of the raw signs, in the text and in the short part. Wide tables and long code scroll by themselves. Titles, paths and
  search results stay plain text.
- The key of a record in the text (`d-0001`, `port:d-0001`, `[[d-0001]]`) opens that record, in the memory the text means. A key
  that leads to no record stays text.
- HTML in a record is shown as it is written and never runs. Links lead outside only with `http`, `https` and `mailto`, open
  in a new tab when you choose them and do not say where you came from. Images are named, not loaded.
- lorebook-core: `Store::land` puts the number of a new record also in the text of the drafts that name it by its draft key,
  whatever their order and carrier: `(decision new-foo)` becomes `(decision 98)`, any other `new-foo` becomes `d-0098`. The
  version of a landed record is always the hash of its final content; a draft that waits keeps the version its host knows.
- `lb search-eval --timings` asks a first Russian answer over the budget again, at most 3 times in all, and counts the fastest
  try: one pause of the machine is no slow search. Every try over the budget is listed in the output. The budget stays 300 ms.

## 0.2.0

- **`lb check` finds every similar pair, in any order of the keys.** It could miss a pair whose words are usual in one record
  and rare in the other, such as an English record and its Russian paraphrase, and a copy under another title and opening.
  `lb add` reported the first kind already. Similarities and their bounds are the same.
- **A spec is not compared with other records.** It tells again what the decisions of its area say, so `lb add`, `lb edit`
  and `lb check` do not warn about such a pair any more.
- **The texts for agents stay current.** `lb context`, `lb status` and `lb check` renew the skill and the block in AGENTS.md,
  CLAUDE.md and GEMINI.md that an earlier lb wrote and nobody changed. A file git tracks stays, and `lb status` and
  `lb check` say to run `lb agent install` and commit (not with `--json`). A file that a link leads to outside the project is
  never touched. Nothing in a project with `owner = "cm"`.
- `lb agent install` also sets up hooks: Claude Code, Codex and Gemini CLI get the memory at the start of a session and
  before the first edit in an area, Cursor at the start. That first edit is refused once, with the memory as the reason,
  so that the model reads it before the change. A text has at most 2000 tokens and comes once in a session; a hook ends
  within 200 ms and says nothing when it fails. In a project with `owner = "cm"` hooks are silent.
- Hooks keep their 200 ms on macOS. They find the checkout, its branch and main without git, ask git the rest beside the
  work and answer also when it is slow: links then lead where any command last saw them. The clock no longer waits on
  timers that macOS puts off by up to 150 ms for background work, and sessions that ask at the same moment do not wait
  for each other on such timers. The time counts from the start of the process on macOS. No answer is given after 110 ms
  (before: 155).
- lb starts the git of the selected developer tools directly when /usr/bin/git is the first in PATH on macOS: Apple's
  /usr/bin/git looks for it anew each time.
- `lb context`, `lb refs` and the MCP tool `context` take an absolute path that leads to the project through a link, as
  /tmp does on macOS.
- lorebook-core: `set_up_git` with `GitSetup` says which git to start and whether files of a plain checkout may answer in
  its place, `Git::git_dir`, `Checkout::as_seen`, `Checkout::changes` and `Store::refresh_links_from`. Without `set_up_git`
  everything is as before.
- `lb mcp` offers `context`, `search`, `show`, `add` and `edit` to an MCP client for the time of its session. Install adds
  it for Codex and Cursor.
- `lb agent uninstall` takes back what install added, with `--agent` and `--dry-run`. Both change all files or none, leave
  foreign and changed entries alone, and list them (`conflicts` with `--json`). `lb agent install --json` has `agents` with
  the mode and the limitations of each client.
- `lb context` is several times faster, about 12 ms in place of 80 to 109 on the same machine: the tokenizer has nothing
  to load any more. The counts are the same.
- lorebook-core: `Store::deliver` with `Deliveries`, `Occasion`, `Scope`, `Delivery` and `DeliveredItem` gives a session only
  what it has not read. The state is a file of its own, not in the store and not in the export.
- `lb add`, `lb edit` and `lb check` warn about active records that seem to say the same, with the similarity, the words
  that meet and an advice, which names both cases: the same is said again, or the two contradict each other. `--cues FILE` describes the tasks a host program can have; a lesson whose cue fits none of them
  is reported with the reason. Nothing is merged and no write is stopped. A pair that a conflict links, open or explained,
  is not reported again.
- **New exit code 8**: done, with new warnings. After a write the record is saved: do not repeat the command. `lb check`
  exits 8 when the memory is ok and has similar records or lessons that never apply; a CI job that should not stop for
  them runs `lb check || [ $? -eq 8 ]`. Codes 0 to 7 mean what they meant.
- `lb add --kind lesson` and `lb edit` take the fields of a lesson: `--cue-area`, `--cue-stack`, `--cue-role`,
  `--cue-failure`, `--lesson`, `--evidence`. The general form with `--title` and `--text` works as before.
- `--json`: writes add `saved`, `new_warnings`, `cue_status` and `diagnostics`; `lb check` adds `new_warnings`, `cues` and
  `diagnostics`. Every earlier field stays, and `warnings` counts what it counted.
- lorebook-core: `Store::add_diagnosed`, `edit_diagnosed`, `write_lesson_diagnosed`, `rewrite_lesson_diagnosed`,
  `Store::audit`, `check_diagnosed`, `CueSpace`, `Store::lesson_record`, `Store::lesson_edit`, `NewLesson::of`. They change
  no earlier function and nothing in the store or the export.
- `lb view` shows the memory in the browser, to read: areas and specs, records by area, kind and state, the search of
  `lb search` in English and Russian, the whole text, the reason, code, links in both directions, replacement chains and
  commits, also of included memories. It listens on 127.0.0.1 only, with a key for each session, and ends with Ctrl+C.
  `--json` prints the address as one line and opens no browser. The list says when it was read; `Refresh` reads it again
  and keeps the place.
- [docs/guide.md](docs/guide.md) goes through the first week with lorebook around one invented project. The quick start of
  the README ends in `lb view`. The tests run the commands of both.
- lorebook-core: `Reader` with `areas`, `list`, `search`, `show`, `page` and `trail` reads a memory and its includes as `lb`
  does; `Volume`, `Selection`, `Memories`, `States`, `Past`, `split_key`.
- lorebook-core: a host may note what its agents did with records: `Store::start_usage`, `note_run`, `note_uses`, `uses_of`,
  `uses_in` and `usage_counts` (delivered, opened, mentioned, applied, by run and version). The notes stay in the store: no
  export has them, and a rebuild from the export keeps them. lb notes nothing, so its answers stay as they were.
- lorebook-core: while a store observes, `context_in` orders equally close decisions and lessons by
  (useful runs + 1) / (runs that got it + 2) and keeps one place for a record that fewer than five runs got. Closer and
  mandatory text never gives way to either: the decisions of a closer area come first, and a new record that cannot be
  taken leaves the place to the next one.
- lorebook-core: `Ask::lessons` and `Ask::lesson_places` put lessons that fit the work into the same ranking and budget,
  `Ask::kinds` limits what the query brings in, decisions too, and `Context::records` lists each record whose text is there
  with its version (also in `lb context --json`). `Reason`, `LeftOut`, `Ask`, `Context` have new members. The schema of a
  store is 8.
- `lb context` chooses by one ranking inside a strict budget: what the files and the query both lead to, then direct links
  and strong matches, then the rest. It takes chunks from the middle of a spec and passes over one that is too long. Before,
  the beginning of the specs filled up to 60% of the budget.
- The default budget is 4000 tokens (it was 1500), also for `--budget 0` and `Ask::budget` 0. It counts the whole text.
- The sections `Mandatory rules` and `Обязательные правила` of an area spec are in every context of the area and of the
  areas inside it. When they, the notices of their conflicts and the headings do not fit, `lb context` ends with exit 6 and
  names the smallest budget that works (`minimum_budget` with `--json`); it prints no part of a context.
- A spec bullet and a decision that differ only in markup, spaces or links to records are shown once.
- "Did not fit" has a line with `lb show KEY#n` for each chunk that is left out, the closest first, or their number and
  the `lb context … --json` command that lists them all. `--decisions` now limits every decision of this memory, also those
  found by `--query`.
- `lb context --json`: `omissions` (address, title, heading, tokens, cause, show) replaces `left_out`; `listed` and
  `request` are new, and a piece has `kind`, `mandatory` and `same_as`.
- lorebook-core: `Error::Budget`, `Omission`, `LeftOut`, `DEFAULT_BUDGET`, `DEFAULT_DECISIONS` and `Store::context_from`;
  `Context` and `Piece` have the fields above, so code that builds them or matches every `Error` changes.
- `context_quality` measures the records a context brings for invented tasks, before and after (docs/context-evaluation.md).
- `lb import` shows what AGENTS.md, CLAUDE.md and the decision records of a project (`adr/`, `docs/adr/`, `decisions/`,
  `docs/decisions/`) could become in memory: decisions, lessons and areas, each with its source, and the texts it cannot
  decide on with the reason. It writes nothing. Before, `lb import` alone was an error.
- `lb import --apply FILE` checks a chosen list and shows the result, `--yes` writes all of it or nothing: records, areas,
  the export and, for the first lesson, the kind `lesson` in `lorebook.toml`. A document or a record that changed since
  ends with code 5.
- A repeated import knows its records by the source: `new`, `unchanged`, `changed`, `disputed`. It updates the same record
  with history, asks before it writes over an edit by hand, and keeps records whose source is gone.
- `lb import --prompt` gives an agent the proposals, the unresolved texts, the other documents and the schema of its answer.
  The agent answers with a list for `--apply`. The task no longer tells it to write records itself or to ask about removing
  documents; `lb import` never changes them.
- `lb show` says where an imported record came from. With `--json` a refused list has its reasons in `problems`.
- lorebook-core: `preview_import`, `check_import`, `apply_import`, `parse_list`, `Memory`, `Sources`, `Document`,
  `fragments`, `Provenance`, `with_kind`, `Store::peek`. The new head fields `import_path`, `import_fragment`,
  `import_source` and `import_content` are kept by an older lb; the format of the export is the same.
- A sync loads the export and remembers its files in one transaction.
- A Russian question finds English records by itself: `lb search`, `lb context --query` and `Store::search` read Russian
  words through a bundled word list, with no model and no network. `Query::also` works as before.
- Search ranks anew: title and short part weigh more, words that stand close count, misspelled words find the nearest
  ones, irregular forms (kept, written) and English words of near meaning are found, words that only ask ("how", "we")
  are left out. Cyrillic words take Russian stems without `[search] language`.
- Several memories (`[[include]]`, `search_many`) are ranked as one. With `--all` every active record comes before the
  replaced ones. `score` is still lower for better, now from 0 to -2; below -1 the chunk has every word.
- A store made by an older lb is indexed again when it is first opened (about 0.1 s for 1000 records). The
  export is as before.
- `lb search-eval` and `lorebook_core::search_eval` measure search on a frozen invented memory (docs/search-evaluation.md);
  CI refuses less than the committed floors and a first Russian answer over 300 ms.
- Links between memory and code. `lb refs for PATH` lists the records and areas linked to a file or a folder, `lb refs
  files KEY` (or `area:KEY`) the files of a record or an area. Refs and area paths take files, folders and globset
  masks; one that cannot be read is refused. `lb area set --no-paths` clears the paths of an area.
- `lb refs for` and `lb context` on a folder count masks that start above it: `src/**/*.rs` and `**/*.md` are links of
  `src/train` when they match a file in it. A link in the folder that lost all its files is listed with the reason, and
  the name of a folder that moved says where its files are.
- After `git fetch --unshallow` or `--deepen` the commit where the clone ended is read again, so its renames and
  deletions count. A store that kept the wrong answer is made right when it is opened.
- Links follow files through committed renames. A deleted file is a lost link; a rename that is not clear is said, not
  guessed. Refs, paths and the export are never rewritten for it.
- `lb refs suggest` finds links for records that have none, from their text and their first commit; `lb refs apply` adds
  the chosen ones of a saved list, all or none.
- `lb context` works for a file that only a decision links to, and finds the decisions of a renamed file.
- `lb stale` follows masks and the paths of the record's area, and tells a change, a rename and a loss apart. Its JSON
  has a new list `links`; `changed` names each file of a linked folder.
- `lb check` no longer calls refs with a mask or a line missing; it reports area paths that lost all their files.
- lorebook-core: `Checkout`, `LinkExpr`, `Store::refs_for`, `refs_files`, `suggest_refs`, `apply_refs`, `refresh_links`,
  `stale`, `context_in`, `check_in`, `Area::revision`. The store gets new tables, made from the records and git; an
  older store is brought up to date when it is opened.
- Loading a large memory takes time in proportion to its size (it grew with the square of it).
- A numbered draft keeps its number when the export is loaded again; `import_cm` works in a store that has records of
  a kind that is not exported.
- Conflicts: `lb conflict add A B --reason …` links two records that contradict each other, `lb conflicts [--all]` lists
  the links, `lb conflict resolve ID --base VERSION --reason …` explains why both hold. A conflict is open while both
  sides are active and nobody explained it; replacing or retiring a side closes it, bringing the side back opens it
  again. `lb show` gives the conflicts of a record.
- `lb retire KEY --base VERSION` retires a record with nothing replacing it.
- `lb check` tells errors from warnings: an open conflict is a warning, and warnings alone exit 0. With `--json` each
  finding has a `severity`, and the counts are in `errors` and `warnings`.
- `lb context` shows a record only with its open conflicts, inside the same budget; `--json` has them in `conflicts`.
- Two branches that write one conflict differently stay a merge conflict, or `ambiguous_conflict` in `lb check`, until
  somebody decides. `lb renumber` keeps conflicts on the records of their branch.
- lorebook-core: `Store::add_conflict`, `resolve_conflict`, `conflicts`, `conflict`, `conflicts_of`,
  `conflict_warnings` and `follow_moves`; `conflicts_in`; `Finding::severity`, `Context::conflicts` and
  `Reason::Conflict` are new, so code that builds or matches these types changes. `Store::records` returns the links
  too, as records of the kind `conflict`. The store needs no migration. An older lb refuses an export with conflicts.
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
