```toml
key = "spec-index"
kind = "spec"
area = "index"
state = "active"
version = "v-c95ce4b36def1c14"
seq = 15
base = "v-2704555681b5f00c"
author = "worker:work"
human = false
adr = false
title = "index spec"
at = 2026-12-24T21:19:35Z
```

# Index and search

- Versions are cut into chunks by structure: short, sections, spec bullets, long sections by paragraphs up to ~300 tokens. (decision 24)
- Every answer is chunks (KEY#n) with token counts; a whole record only on --full. (decision 24)
- Search and context see this checkout only; lb pending and lb search --pending read other branches from git; lb add notes one on the same topic. (decision 40)
- Goal: a query under 50 ms on a thousand records.
- One store per worktree, a cache of its export; sync reads only files whose size or mtime changed. (decision 38)
- Search: prefix or stem over title, kind fields and chunk; every-word chunks first, any-word ones fill the limit; 2 chunks per record. (decision 36)
- lb context fills a token budget: area specs up to 60% of it, then up to 5 decisions (refs, query, newest), then query chunks; never over the budget. (decision 37)
- Included memories: searched with this one, merged by score, keys name:KEY; read only. (decision 42)
- Host API: number floor, retire and bring back, versions, journal, translation cache. (decision 47)
- [search] language stems non-ASCII words; queries may carry other texts; search_records gives one hit per record. (decision 48)
- Hosts write drafts on carriers and land them: numbers, key fixes, export files to write; drafts survive sync. (decision 50)
- Every write takes the store's write lock before it reads: parallel writers get each number once, and one edit on a base goes through. (decision 53)
- Context shows a record only with its open conflicts, in the same budget; the other side's short part comes last, if it fits. Search does not return conflicts. (new-conflict-context, new-conflict-link)

