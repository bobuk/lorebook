```toml
key = "spec-index"
kind = "spec"
area = "index"
state = "active"
version = "v-d99a18f84f5137bd"
seq = 37
base = "v-dfecfd24ba60db7d"
author = "worker:work"
human = false
adr = false
title = "index spec"
at = 2026-12-25T03:47:43Z
```

# Index and search

- Versions are cut into chunks by structure: short, sections, spec bullets, long sections by paragraphs up to ~300 tokens. (decision 24)
- Every answer is chunks (KEY#n) with token counts; a whole record only on --full. (decision 24)
- Search and context see this checkout only; lb pending and lb search --pending read other branches from git; lb add notes one on the same topic. (decision 40)
- Goal: a query under 50 ms on a thousand records.
- One store per worktree, a cache of its export; sync reads only files whose size or mtime changed. (decision 38)
- Search: a word is met by prefix, stem, near spelling or near meaning; title, then short part, then text; every-word chunks first; 2 chunks per record. (decision "Search finds English records by Russian questions and ranks by its own rules")
- A Russian question finds English records by bundled word lists: no model, no network. The lists are written without sight of the evaluation questions. (decision "Search finds English records by Russian questions and ranks by its own rules")
- Active records come before replaced ones; equal scores go by memory, key and chunk number. (decision "Search finds English records by Russian questions and ranks by its own rules")
- lb search-eval measures search on a frozen corpus; CI refuses less than the floors and a first Russian answer over 300 ms. Goal: Hit@5 of 90%; held out it is 84%. (decision "Search finds English records by Russian questions and ranks by its own rules")
- lb context has a strict budget of the whole text, 4000 tokens by default. A budget under the mandatory part is refused with the smallest one that works, without a partial context. (decision "lb context ranks chunks inside a strict budget and keeps mandatory rules")
- The sections «Mandatory rules» and «Обязательные правила» of the specs of the areas and of the areas above are in every context; keep them short. (decision "lb context ranks chunks inside a strict budget and keeps mandatory rules")
- All other chunks compete in one ranking: path and query together, direct links, strong matches, the rest; a chunk that is too long is passed over. A decision linked to the path is enough without an area. (decision "lb context ranks chunks inside a strict budget and keeps mandatory rules")
- A text that a spec and a decision share is shown once, with the address of the decision; what is left out is listed with its commands, complete in --json. (decision "lb context ranks chunks inside a strict budget and keeps mandatory rules")
- context_quality measures the recall of the context on frozen invented tasks; it must not fall at an equal budget. (decision "lb context ranks chunks inside a strict budget and keeps mandatory rules")
- Included memories: searched with this one and ranked as one memory, keys name:KEY; read only. (decision 42, decision "Search finds English records by Russian questions and ranks by its own rules")
- Host API: number floor, retire and bring back, versions, journal, translation cache. (decision 47)
- Cyrillic words take Russian stems, [search] language is for other scripts; queries may carry other texts; search_records gives one hit per record. (decision 48)
- Hosts write drafts on carriers and land them: numbers, key fixes, export files to write; drafts survive sync. (decision 50)
- Every write takes the store's write lock before it reads: parallel writers get each number once, and one edit on a base goes through. (decision 53)
- Context shows a record only with its open conflicts, in the same budget; the other side's short part comes last, if it fits. Search does not return conflicts. (new-conflict-context, new-conflict-link)
- Links of records and areas to files are indexed both ways in the store: a cache of the records and git, two git calls for a warm question. (decision "The link index is a cache of the records and git")
- A folder has every link with a file in it, also through a mask that starts above it; what a commit did is kept with its parents and read again when they differ. (decision "The link index is a cache of the records and git")
- A link follows its files through confirmed renames; a copy moves nothing, an unclear history is said and not guessed. (decision "Links follow files through confirmed renames")
- `Reader` reads this memory and its includes for `lb show`, `lb search` and `lb view`: a record is named by its memory and its key, history comes from the git of its own memory. (new-one-reader)
- Active records are compared by their words, on a write and in an audit of all; a similarity from 50 of 100 is a warning, nothing is merged or refused. A pair that a conflict links is not reported. The warning names both cases: the same is said again, or a contradiction to settle. A frozen set holds the quality: in one memory 40 of 50 found, 3 of 75 wrong and 15 of 25 opposites shown; each pair alone 45, 4 and 20, one wrong pair over the goal of 3. (decision "Similar records are found by words, warned about and never merged")
- The audit compares the pairs that a filter lets through: either side reaches its own limit, by the heads or, for copies, by all words. The filter loses no pair that the comparison reports. (new-near-pairs-from-either-side)
- `Store::deliver` gives a session only what it has not read, by the choice of the context; `sessions.db` keeps what was given, outside the store and the export. A text is claimed, then confirmed; an unconfirmed one comes again. (new-session-delivery)
- Tokens are counted with a table of o200k_base made by the build script: nothing to load, the counts of tiktoken-rs. (new-token-table)
- While a store observes use, a closer area goes first and use orders inside one area; the kept place goes to the new record with the fewest deliveries that can really be taken. Ask::kinds holds for decisions that only the query finds. (new-usage-after-closeness)

