```toml
key = "spec-product"
kind = "spec"
area = "product"
state = "active"
version = "v-cd6299e310322c9b"
seq = 5
base = "v-786c690655638ab9"
author = "foreman"
human = false
adr = false
title = "product spec"
at = 2026-12-16T18:24:46Z
```

# Product

- lorebook keeps a project's memory; `lb` is `cm memory` without a daemon, made for large projects and coding agents. (decision 1)
- Only agents read and write memory, through lb, in English. (decision 19)
- lorebook-core replaces cm-memory: carrier, activation, store path, kinds and translations are the client's choice. (decision 20)
- In a cm project lb reads memory and refuses to write it: cm is the writer there. (decision 22)
- A large project is one repository split by areas, or several repositories, each with its own memory and the main one's included read only. (decision 27)
- A Rust workspace: lorebook-core, lorebook-spruce behind a feature, and the binary lb. (decision 2)
- MIT; macOS and Linux; lorebook-core and lorebook (binary lb) on crates.io, GitHub releases built from a tag, install.sh from a checkout. (decision 52)
- Not in lorebook: a daemon, a Board, a merge train, a language model inside lb, anything on a schedule. (decisions 19, 30)
- lorebook keeps its own documentation in lorebook. Discussions with the person are drafts in drafts/, in English like everything in the repository; their results are decisions.
