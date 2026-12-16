```toml
key = "spec-index"
kind = "spec"
area = "index"
state = "active"
version = "v-224bb06a64f8adc3"
seq = 9
base = "v-c447354a83a3a8fb"
author = "agent"
human = false
adr = false
title = "index spec"
at = 2026-12-16
```

# Index and search

- Versions are cut into chunks by structure: short, sections, spec bullets, long sections by paragraphs up to ~300 tokens. (decisions 15, 24)
- Every answer is chunks (KEY#n) with token counts; a whole record only on --full. (decision 15)
- Search and context see this checkout only; lb pending and lb search --pending read other branches from git; lb add notes one on the same topic. (decision 40)
- `lb context` fills a token budget chunk by chunk: area spec bullets, then the closest decisions. (decisions 10, 15)
- Goal: a query under 50 ms on a thousand records.
- One store per worktree, a cache of its export; sync reads only files whose size or mtime changed. (decision 38)
- Search: prefix or stem over title, kind fields and chunk; every-word chunks first, any-word ones fill the limit; 2 chunks per record. (decision 36)
- lb context: area specs up to 60% of the budget, then up to 5 decisions (refs, query, newest), then query chunks; never over the budget. (decision 37)
- Included memories: searched with this one, merged by score, keys name:KEY; read only. (decision 42)
- Host API: number floor, retire and bring back, versions, journal, translation cache. (decision 47)
- [search] language stems non-ASCII words; queries may carry other texts; search_records gives one hit per record. (decision 48)
- Hosts write drafts on carriers and land them: numbers, key fixes, export files to write; drafts survive sync. (decision 50)
- Every write takes the store's write lock before it reads: parallel writers get each number once, and one edit on a base goes through. (decision 53)
