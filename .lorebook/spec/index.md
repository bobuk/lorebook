```toml
key = "spec-index"
kind = "spec"
area = "index"
state = "active"
version = "v-5032ee7f945a107a"
seq = 5
base = "v-a0b0d16cdf5a4651"
author = "agent"
human = false
adr = false
title = "index spec"
at = 2026-12-15
```

# Index and search

- The store lives in the git common dir, one per clone, shared by its worktrees; lb sync follows the heads. (decision 17)
- Versions are cut into chunks by structure: short, sections, spec bullets, long sections by paragraphs up to ~300 tokens. (decisions 15, 24)
- Every answer is chunks (KEY#n) with token counts; a whole record only on --full. (decision 15)
- Search and context see this checkout only; lb pending and lb search --pending read other branches from git; lb add notes one on the same topic. (decision 40)
- `lb context` fills a token budget chunk by chunk: area spec bullets, then the closest decisions. (decisions 10, 15)
- Goal: a query under 50 ms on a thousand records.
- One store per worktree, a cache of its export; sync reads only files whose size or mtime changed. (decision 38)
- Search: prefix or stem over title, kind fields and chunk; every-word chunks first, any-word ones fill the limit; 2 chunks per record. (decision 36)
- lb context: area specs up to 60% of the budget, then up to 5 decisions (refs, query, newest), then query chunks; never over the budget. (decision 37)
- Included memories: searched with this one, merged by score, keys name:KEY; read only. (decision 42)
