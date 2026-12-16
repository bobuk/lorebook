```toml
key = "spec-format"
kind = "spec"
area = "format"
state = "active"
version = "v-ccbd1bcfdb29f0c9"
seq = 2
base = "v-de119fe918cf7696"
author = "agent"
human = false
adr = false
title = "format spec"
at = 2026-12-15
```

# Record format

- The SQLite store is the truth; the export in git is transport and is never read by agents. (decision 14)
- The export lives in .lorebook/ at the repository root, for lb and for cm. (decision 21)
- One deterministic file per record, written only by lb; lb check refuses anything else; an edit on a stale base is refused. (decision 18)
- A branch carries its pending versions in its export; merged into main they are active. (decision 16)
- A decision gets its number at add; on a merge of main into the branch, lb sync renumbers the branch's colliding decisions. (decision 16)
- Default kinds: decision, spec, logic, map, plan, doc; more in lorebook.toml. Areas have parent and code paths. (decision 26)
- Links: replaces (new decision to old; the old one gets state replaced and replaced_by), why (rule to decision), refs (record to code). No cycles.
- cm's export is read as it is and can be imported until cm moves to lorebook-core. (decision 20)
- The version is a hash of the content and seals it: check finds edits made without lb. (decision 34)
