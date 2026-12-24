```toml
key = "spec-spruce"
kind = "spec"
area = "spruce"
state = "active"
version = "v-3e88bec858757472"
seq = 5
base = "v-8589c6f1a7291ca1"
author = "worker:work"
human = false
adr = false
title = "spruce spec"
at = 2026-12-24T21:24:52Z
```

# spruce integration

- Not built yet (stage 5 of plan-roadmap). Today lb only takes origin/main as main in a repository with a .spruce/ folder. (decision "lb status, history and stale read git; stale follows links")
- Planned: through spruce-vcs-core behind the feature spruce, on by default; active only with a .spruce/ folder. (decision 25)
- Planned: lb desc for the branch description, lb why to the prompt, search --journal, lessons from sessions. (decision 25)
- lb never pushes, merges or writes spruce refs. (decision 25)

