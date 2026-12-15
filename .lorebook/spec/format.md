```toml
key = "spec-format"
kind = "spec"
area = "format"
state = "active"
version = "v-5e0a1d50e97bce54"
seq = 3
base = "v-ccbd1bcfdb29f0c9"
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
- A branch carries its pending versions in its export; merged into main they are active. (decision 39)
- A decision gets its number at add; lb renumber moves the branch's new records off numbers main took, before or after the pull; main wins. (decision 39)
- Default kinds: decision, spec, logic, map, plan, doc; more in lorebook.toml. Areas have parent and code paths. (decision 26)
- Links: replaces (new decision to old; the old one gets state replaced and replaced_by), why (rule to decision), refs (record to code). No cycles.
- cm's export is read as it is and can be imported until cm moves to lorebook-core. (decision 20)
- The version is a hash of the content and seals it: check finds edits made without lb. (decision 34)
