> Historical draft: papirus (`pp`) is now lorebook (`lb`, decision 32), and `.papirus/` is `.lorebook/`.

# Papirus · part 2: the store is the truth

> Replaces the main idea of part 1. Recorded as decisions 14–19; decisions 3, 4, 6, 8 and 12 are marked `replaced`. A question without an answer keeps its recommendation.

**TL;DR.** The truth is a SQLite store, as in cm. In it, records are already cut into pieces with counted tokens, and the agent gets only the pieces it needs, through pointed queries. The text export in git is only transport between machines and branches: the agent does not open it, and `pp check` does not let through files that `pp` did not write. A draft of a record travels with its branch; on a merge into main it becomes active by itself, with no separate landing step.

## Why

In large projects an agent that reads `.md` files fills up its context. The store gives exactly as much as was asked for: a piece, the `short` part, or a budget of N tokens. Reading and writing go only through `pp`.

## Pieces (decision 15)

- Every version of a record is cut into pieces when it is written: `short`, each section of the body (by heading), each bullet of an area spec. A piece has its record, position, kind and token count.
- The answer of every command is pieces, with an address `KEY#n` and a token count:
  - `pp search deploy` → 5 pieces of ~60 tokens, not 5 whole records;
  - `pp show d-0014` → only `short`; `pp show d-0014#2` → the second piece; `--full` → the whole record;
  - `pp context src/train.rs --budget 1500` → the bullets of the area spec, then the closest pieces of decisions, until the budget runs out.
- FTS5 is built over the pieces, so BM25 ranks pieces, not records.

## Where the store lives (decision 17)

- `<git common dir>/papirus/store.db`: one per clone, shared by all its worktrees, in WAL mode. Parallel agents in different worktrees write to one store and see each other's drafts.
- Outside git, in the XDG data folder.
- The schema is as in `cm-memory`: `areas`, `records`, `versions` (with carrier), `links`, plus `chunks` and FTS over them, migrations through `rusqlite_migration`. No `translations` and no `board_history`.

## How memory travels (decisions 14, 16, 18)

There is no daemon, and agents work on different machines. So git stays the shared thing, and the export is needed as transport.

1. An agent on branch `task-x` runs `pp add`. The version goes into the store as pending with carrier = the branch, and at once into that branch's export. The agent commits it together with the code.
2. The branch goes to another machine. There `pp sync` sees versions it does not know in the branch's export and takes them in as pending.
3. A merge into main (git or `spruce merge`). The version is now in main's export, so it is active. No separate landing is needed: "active" = "in main", "pending" = "only in the branch".
4. Numbers: a decision gets its number at `pp add`. If main has taken the same number meanwhile, then when main is merged into the branch (`git merge`, `spruce pull`), `pp sync` renumbers this branch's decisions and fixes the links to them. main is always right.
5. The store can be rebuilt from the export of any commit: everything is checked first, then swapped in (as cm's decision 113).

The export is deterministic to the byte, one file per record: git merges it line by line, and when spec bullets are rewritten, a conflict comes only on the lines both sides changed. The head has `version` and `base`, and an edit of an out-of-date version is refused.

## What else changed

- Agents only: records and search in English, with no translation and no Russian stems (decision 19).
- `pp fmt` is gone. There is `pp check`: the export matches what the store would write; for CI and before `spruce finish`.
- `pp sync` is a new command: the store catches up with the exports of main and of the worktrees' branches. Other commands call it themselves when HEAD has moved.
- `pp agent install` hides the export folder from agents' search (a `.ignore` file and a rule in `AGENTS.md`).

## Questions

:::question
Where the export lives

It is transport; the agent does not read it. The less it comes into the agent's view, the better.

- [ ] `.papirus/` at the repository root (a hidden folder), plus `.ignore` for `rg` and a rule in `AGENTS.md`
- [ ] `docs/memory/`, as in cm
- [ ] Outside the tree, in refs `refs/papirus/*` (as spruce's journal): the tree stays clean, but memory is not tied to the commit of the code and is not merged by an ordinary merge

Recommended: `.papirus/` at the repository root (a hidden folder), plus `.ignore` for `rg` and a rule in `AGENTS.md`
:::

:::question
Are other branches' drafts visible in search

The store is shared by the worktrees of one machine, so other branches' drafts are already in it.

- [ ] Hidden by default; `--pending` shows them marked with their branch; `pp add` warns when another branch already has a draft on the same topic
- [ ] Always visible, marked with their branch
- [ ] Never visible

Recommended: Hidden by default; `--pending` shows them marked with their branch; `pp add` warns when another branch already has a draft on the same topic
:::

:::question
How to cut records

- [ ] `short` + sections by heading + spec bullets; a long section without headings is cut by paragraphs up to ~300 tokens
- [ ] Only by paragraphs, of a fixed size

Recommended: `short` + sections by heading + spec bullets; a long section without headings is cut by paragraphs up to ~300 tokens
:::

From part 1, the question of how to connect spruce stays open; the relation to cm is settled: papirus-core will replace `cm-memory` (decision 20). The questions about language, numbers and the place of the index are closed by decisions 16, 17 and 19.
