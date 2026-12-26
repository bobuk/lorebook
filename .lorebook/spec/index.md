```toml
key = "spec-index"
kind = "spec"
area = "index"
state = "active"
version = "v-eae3dee2b5207c43"
seq = 43
base = "v-3c691c01a6615033"
author = "worker:work"
human = false
adr = false
title = "index spec"
at = 2026-12-26T18:06:00Z
```

# Index and search

- Versions are cut into chunks by structure: short, sections, spec bullets, long sections by paragraphs up to ~300 tokens. (decision 24)
- Every answer is chunks (KEY#n) with token counts; a whole record only on --full. (decision 24)
- Search and context see this checkout only; lb pending and lb search --pending read other branches from git; lb add notes one on the same topic. (decision 40)
- Goal: a query under 50 ms on a thousand records.
- One store per worktree, a cache of its export; sync reads only files whose size or mtime changed. (decision 38)
- Search: a word is met by prefix, stem, near spelling or near meaning; title, then short part, then text; every-word chunks first; 2 chunks per record. (decision 67)
- A Russian question finds English records by bundled word lists: no model, no network. The lists are written without sight of the evaluation questions. (decision 67)
- Active records come before replaced ones; equal scores go by memory, key and chunk number. (decision 67)
- Cyrillic words take Russian stems, [search] language is for other scripts; queries may carry other texts; search_records gives one hit per record. (decisions 48, 67)
- lb search-eval measures search on a frozen corpus; CI refuses less than the floors and a first Russian answer over 300 ms in each of 3 tries. Goal: Hit@5 of 90%; held out it is 84%. (decision 67) (decision new-first-answer-tries)
- Included memories: searched with this one and ranked as one memory, keys name:KEY; read only. (decisions 42, 67)
- `Reader` reads this memory and its includes for `lb show`, `lb search` and `lb view`: a record is named by its memory and its key, history comes from the git of its own memory. (decision 76)
- lb context has a strict budget of the whole text, 4000 tokens by default. A budget under the mandatory part is refused with the smallest one that works, without a partial context. (decision 73)
- The sections «Mandatory rules» and «Обязательные правила» of the specs of the areas and of the areas above are in every context; keep them short. (decision 73)
- All other chunks compete in one ranking: path and query together, direct links, strong matches, the rest; a chunk that is too long is passed over. A decision linked to the path is enough without an area. (decision 73)
- A text that a spec and a decision share is shown once, with the address of the decision; what is left out is listed with its commands, complete in --json. (decision 73)
- context_quality measures the recall of the context on frozen invented tasks; it must not fall at an equal budget. (decision 73)
- Context shows a record only with its open conflicts, in the same budget; the other side's short part comes last, if it fits. Search does not return conflicts. (decisions 55, 58)
- While a store observes use, a closer area goes first and use orders inside one area; the kept place goes to the new record with the fewest deliveries that can really be taken. `Ask::kinds` holds for decisions that only the query finds. (decision 92)
- `Store::deliver` gives a session only what it has not read, by the choice of the context; `sessions.db` keeps what was given, outside the store and the export. A text is claimed, then confirmed; an unconfirmed one comes again. (decision 88)
- Tokens are counted with a table of o200k_base made by the build script: nothing to load, the counts of tiktoken-rs. (decision 89)
- Host API: number floor, retire and bring back, versions, journal, translation cache. (decision 47)
- Hosts write drafts on carriers and land them: numbers, key fixes in links and in the text of all live drafts, export files to write; drafts survive sync. A waiting draft keeps its version, a landed record is sealed anew. (decision 50)
- Every write takes the store's write lock before it reads: parallel writers get each number once, and one edit on a base goes through. (decision 53)
- Links of records and areas to files are indexed both ways in the store: a cache of the records and git, two git calls for a warm question. (decision 61)
- A folder has every link with a file in it, also through a mask that starts above it; what a commit did is kept with its parents and read again when they differ. (decision 61)
- A link follows its files through confirmed renames; a copy moves nothing, an unclear history is said and not guessed. (decision 60)
- Active records are compared by their words, on a write and in an audit of all; a similarity from 50 of 100 is a warning, nothing is merged or refused. A pair that a conflict links is not reported. The warning names both cases: the same is said again, or a contradiction to settle. (decision 83)
- A frozen set holds the quality of the comparison: at least 40 of 50 similar pairs found, at most 3 of 75 different pairs wrong, opposites counted apart. Each pair alone misses this goal by one wrong pair. (decision 83)
- The audit compares the pairs that a filter lets through: either side reaches its own limit, by the heads or, for copies, by all words. The filter loses no pair that the comparison reports. (decision 96)
