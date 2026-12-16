```toml
key = "plan-cm"
kind = "plan"
area = "product"
state = "active"
version = "v-092bf0546cc8a441"
seq = 5
base = "v-af741fa5397418a2"
author = "agent"
human = false
adr = false
title = "Moving cm from cm-memory to lorebook-core"
refs = ["crates/lorebook-core/src/lib.rs"]
at = 2026-12-16
```

What lorebook-core must offer before cm drops cm-memory (decision 20), from a reading of cm on 2026-12-16. cm uses cm-memory in cm-api (routes, landing, import, translate, lessons), cm-train (the memory lander), cm-foreman (lessons, drift, defrag, undo), cm-daemon (the Analyst's search) and cm-review.

## Part 1: library basics (done 2026-12-16, decisions 47-49)

- A number floor for new decisions (cm numbers above main's highest).
- Retire a record: replaced with no replacement (cm retires lessons this way).
- The versions of a record and a newest-first journal from the store.
- Search by record as well as by chunk: number and short part in each hit; several query texts joined by OR (cm adds the English of a query in the person's language).
- A translation cache: text hash and language to text.
- Stems in the person's language for words that are not ASCII (cm supports 18).
- Kinds that are stored and searched but never exported (cm's board_history); sync keeps them.

## Part 2: pending versions and landing (done 2026-12-16, decision 50)

- A pending version has a carrier (an opaque name: a Ticket or a memory change for cm). Propose writes one draft per record and carrier, a retry replaces the draft; a stale base is refused.
- Land(carriers) makes their drafts active in order: new numbers above the floor, new-<slug> keys renamed with their links, replaces applied; it returns the export files to write and remove. Drop(carrier) discards its drafts.
- Views fall back to the newest draft when a record has no active version.
- lb keeps git branches as its carriers (decision 39); this part is for cm and for any host with its own landing.

## Part 3: lessons (done 2026-12-16, decision 51)

- A lesson has a cue (areas, stacks, role, failure, text), a body Cue/Lesson/Evidence, a counter that never goes down, and is written active at once.
- Retire, rewrite on the active version, bring back (cm's Undo).
- Picking lessons for a prompt: every set cue field must match, ranked by matches then newest, at most 5.

## After

- cm writes its export with lb's format in .lorebook/ (decision 21), imported once with lb import --cm; cm's history/ folder is not carried (git keeps it).
- cm's handoff becomes lb context with a budget.
- cm depends on the published lorebook-core (0.1.1 or newer: parallel writers are safe, decision 53), and drops its own lock around lesson numbers.
