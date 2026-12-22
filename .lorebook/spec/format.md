```toml
key = "spec-format"
kind = "spec"
area = "format"
state = "active"
version = "v-303b96764991d904"
seq = 8
base = "v-dfd11728d235685a"
author = "foreman"
human = false
adr = false
title = "format spec"
at = 2026-12-22T07:09:42Z
```

# Record format

- Agents read memory from the SQLite store through lb, never from the export: the export in git is transport. In lb each worktree's store is a cache of its checkout's export. (decisions 14, 38)
- The export lives in .lorebook/ at the repository root, for lb and for cm. (decision 21)
- One deterministic file per record, written only by lb; lb check refuses anything else; an edit on a stale base is refused. (decision 18)
- A branch carries its pending versions in its export; merged into main they are active. (decision 39)
- A decision gets its number at add; lb renumber moves the branch's new records off numbers main took, before or after the pull; main wins. (decision 39)
- Default kinds: decision, spec, logic, map, plan, doc; more in lorebook.toml. Areas have parent and code paths. (decision 26)
- Links: replaces (new decision to old; the old one gets state replaced and replaced_by), why (rule to decision), refs (record to code). No cycles.
- A memory that cm owns is read as it is: writes refused, no seal check. For cm's old export in docs/memory: lb init --cm reads it in place, lb import --cm imports it. (decisions 22, 43)
- The version is a hash of the content and seals it: check finds edits made without lb. (decision 34)
- A kind with export = false stays in the store only and survives sync. (decision 49)
- Lessons: the cue in cue_* head fields, body Cue/Lesson/Evidence; written active; picked by cm's rule. (decision 51)
