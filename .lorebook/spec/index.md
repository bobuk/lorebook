```toml
key = "spec-index"
kind = "spec"
area = "index"
state = "active"
version = "v-2f486a90582fc805"
seq = 21
base = "v-a80bb055b781eb17"
author = "worker:work"
human = false
adr = false
title = "index spec"
at = 2026-12-24T22:24:23Z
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
- lb context fills a token budget: area specs up to 60% of it, then up to 5 decisions (links, query, newest), then query chunks; never over the budget. A decision linked to the path is enough without an area. (decision "lb context finds direct links first and fills its budget")
- Included memories: searched with this one and ranked as one memory, keys name:KEY; read only. (decision 42, decision "Search finds English records by Russian questions and ranks by its own rules")
- Host API: number floor, retire and bring back, versions, journal, translation cache. (decision 47)
- Cyrillic words take Russian stems, [search] language is for other scripts; queries may carry other texts; search_records gives one hit per record. (decision 48)
- Hosts write drafts on carriers and land them: numbers, key fixes, export files to write; drafts survive sync. (decision 50)
- Every write takes the store's write lock before it reads: parallel writers get each number once, and one edit on a base goes through. (decision 53)
- Context shows a record only with its open conflicts, in the same budget; the other side's short part comes last, if it fits. Search does not return conflicts. (new-conflict-context, new-conflict-link)
- Links of records and areas to files are indexed both ways in the store: a cache of the records and git, two git calls for a warm question. (decision "The link index is a cache of the records and git")
- A folder has every link with a file in it, also through a mask that starts above it; what a commit did is kept with its parents and read again when they differ. (decision "The link index is a cache of the records and git")
- A link follows its files through confirmed renames; a copy moves nothing, an unclear history is said and not guessed. (decision "Links follow files through confirmed renames")

