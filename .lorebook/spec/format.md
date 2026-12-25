```toml
key = "spec-format"
kind = "spec"
area = "format"
state = "active"
version = "v-21ed43d2d1cfa85a"
seq = 16
base = "v-00f5f33b6f4748bb"
author = "foreman"
human = false
adr = false
title = "format spec"
at = 2026-12-25T17:07:05Z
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
- A lesson in the form Cue/Lesson/Evidence can be changed by one field; a free-text lesson only as a whole. The host's description of its tasks and the warnings are never stored or exported. (decision 84)
- Conflicts: one record of the service kind conflict per pair; open while both sides are active and there is no explanation, never a stored state; not exported when a side is not. (decision 55)
- One conflict written differently on two branches stays ambiguous until somebody decides; renumber keeps its id and moves its sides. (decision 56)
- Refs and area paths name files, folders and globset masks relative to the project root; :line and #anchor stay in the text and do not match. (decision 59)
- What git and the index know about links stays outside the export; refs and paths are never rewritten for a rename. (decision 60)
