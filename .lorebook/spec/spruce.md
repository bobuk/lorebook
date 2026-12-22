```toml
key = "spec-spruce"
kind = "spec"
area = "spruce"
state = "active"
version = "v-8589c6f1a7291ca1"
seq = 3
base = "v-9073d429285f01a7"
author = "foreman"
human = false
adr = false
title = "spruce spec"
at = 2026-12-22T07:09:42Z
```

# spruce integration

- Not built yet (stage 5 of plan-roadmap). Today lb only takes origin/main as main in a repository with a .spruce/ folder. (decision 41)
- Planned: through spruce-vcs-core behind the feature spruce, on by default; active only with a .spruce/ folder. (decision 25)
- Planned: lb desc for the branch description, lb why to the prompt, search --journal, lessons from sessions. (decision 25)
- lb never pushes, merges or writes spruce refs. (decision 25)
