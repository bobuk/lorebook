```toml
key = "spec-index"
kind = "spec"
area = "index"
state = "active"
version = "v-706534ad8bf50964"
seq = 2
base = "v-c83be4f15ee28e7d"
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
- Search: FTS5 over chunks, BM25, prefixes, English stems. (decision 17)
- Other branches' pending versions are shown only with --pending; lb add warns about one on the same topic. (decision 23)
- `lb context` fills a token budget chunk by chunk: area spec bullets, then the closest decisions. (decisions 10, 15)
- Goal: a query under 50 ms on a thousand records.
- Until stage 3 every worktree has its own store in its git dir. (decision 35)
