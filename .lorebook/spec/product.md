```toml
key = "spec-product"
kind = "spec"
area = "product"
state = "active"
version = "v-786c690655638ab9"
seq = 3
base = "v-eba2e6e0ab71f113"
author = "agent"
human = false
adr = false
title = "product spec"
at = 2026-12-16
```

# Product

- lorebook keeps a project's memory; `lb` is `cm memory` without a daemon, made for large projects and coding agents. (decision 1)
- Only agents read and write memory, through lb, in English. (decision 19)
- lorebook-core replaces cm-memory: carrier, activation, store path, kinds and translations are the client's choice. (decision 20)
- In a cm project lb reads memory and refuses to write it: cm is the writer there. (decision 22)
- A large project is one repository split by areas, or several repositories, each with its own memory and the main one's included read only. (decision 27)
- A Rust workspace: lorebook-core, lorebook-spruce behind a feature, and the binary lb. (decision 2)
- MIT license; macOS and Linux; GitHub releases, install.sh, lorebook-core on crates.io. (decision 31)
- Not in lorebook: a daemon, a Board, a merge train, a language model inside lb, anything on a schedule. (decisions 19, 30)
- lorebook keeps its own documentation in lorebook. Discussions with the person are drafts in drafts/, in English like everything in the repository; their results are decisions.
- Published as lorebook-core and lorebook (binary lb) on crates.io, with GitHub releases for macOS and Linux. (decision 52)
