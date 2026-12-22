```toml
key = "spec-product"
kind = "spec"
area = "product"
state = "active"
version = "v-9a3245cd9343bc95"
seq = 9
base = "v-e9c705d7173b7b70"
author = "worker:work"
human = false
adr = false
title = "product spec"
at = 2026-12-22T07:29:03Z
```

# Product

- lorebook keeps a project's memory; `lb` is `cm memory` without a daemon, made for large projects and coding agents. (decision 1)
- Only agents read and write memory, through lb, in English. (decision 19)
- lorebook-core replaces cm-memory: carrier, activation, store path, kinds and translations are the client's choice. (decision 20)
- In a cm project lb reads memory and refuses to write it: cm is the writer there. (decision 22)
- A large project is one repository split by areas, or several repositories, each with its own memory and the main one's included read only. (decision 27)
- A Rust workspace: lorebook-core and lorebook (the binary lb); lorebook-spruce behind a feature is planned, not built yet. (decision 2)
- MIT; macOS and Linux; lorebook-core and lorebook (binary lb) on crates.io, GitHub releases built from a tag, install.sh from a checkout. (decision 52)
- Not in lorebook: a daemon, a Board, a merge train, a language model inside lb, anything on a schedule. (decisions 19, 30)
- lorebook keeps its own documentation in lorebook. Discussions with the person are drafts in drafts/, in English like everything in the repository; their results are decisions.
- A release is one script, scripts/release_next.sh, run by the CM deploy: it publishes only what is missing, all from the commit of the tag. (decision release-by-one-script)

