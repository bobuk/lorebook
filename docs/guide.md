# lorebook: a guide to the first week

A project forgets why it is the way it is. lorebook keeps the answers next to the code: agents write them down and read
them before they change something, and you read them in the browser.

This guide follows one invented project, the website of a small ferry line, from an empty memory to two branches that
come together. You can type every command as it stands. Under some of them is what `lb` answers; `…` is a part that will
differ for you. You need `git` and an installed `lb` ([how to install](../README.md#install)).

- [Day one: the first decision](#day-one-the-first-decision)
- [Let agents in](#let-agents-in)
- [The first week](#the-first-week)
- [Where the memory is](#where-the-memory-is)
- [Two branches, one number](#two-branches-one-number)
- [What the agent does and what you do](#what-the-agent-does-and-what-you-do)
- [Before the repository is public](#before-the-repository-is-public)
- [The viewer](#the-viewer)

## Day one: the first decision

The ferry line sells seats and shows a timetable. Its repository has two folders of code:

```sh
git init -q -b main ferry
cd ferry
mkdir -p src/booking src/timetable
echo "hold_minutes = 10" > src/booking/hold.toml
echo "tell_from_minutes = 5" > src/timetable/delay.toml
git add -A
git commit -q -m "The website of the ferry line"
```

Give it a memory. An **area** is a part of the project that has its own rules, with the code that belongs to it. A
**decision** is a choice that somebody could later ask "why?" about.

```sh
lb init
lb area add booking --title "Seat booking" --about "How a seat is held, paid for and released." --path 'src/booking/**'
lb add --area booking --title "A seat is held for ten minutes" --ref src/booking/hold.toml --text "A seat is held for ten minutes while a passenger pays.

## Why

Most cards answer within a minute."
```

```text
lorebook.toml and .lorebook/ made; next: lb area add <key> --title … --about …
area booking added
d-0001 A seat is held for ten minutes (v-…)
```

`d-0001` is the key of the decision. Look at it in the browser:

```sh
lb view
```

```text
http://127.0.0.1:…/#key=…
This memory is open for reading at the address above. Ctrl+C ends it.
```

The page only reads. Ctrl+C in the terminal ends it.

## Let agents in

You rarely type `lb add` yourself: agents do. One command tells them how. It writes a block into `AGENTS.md`, a skill for
Claude Code, and `.ignore`, so that a search in the code does not find the memory files. It also sets up hooks, which
bring the memory of an area to your agent before its first edit there, and says what works in each client:

```sh
lb agent install
git add -A
git commit -q -m "Start the project memory"
```

```text
changed:
  AGENTS.md
  CLAUDE.md
  .claude/skills/lorebook/SKILL.md
  .claude/settings.json
  .codex/hooks.json
  .codex/config.toml
  .cursor/hooks.json
  .cursor/mcp.json
  .ignore
Claude Code: hooks at the start and before the first edit
…
Codex: hooks at the start and before the first edit; MCP tools
…
Cursor: hook at the start; MCP tools
…
```

`lb agent uninstall` takes all of it back. [The README](../README.md#memory-that-comes-by-itself) has the details.

From now on you can say to your agent "a seat should be held longer, some banks are slow; change it and write down why".

## The first week

**A decision with its reason.** The first paragraph says what was decided and must make sense alone: agents often read
only that. Then comes the reason: what happened, what you wanted, what you did not choose. "Because it is better" is no
reason. A date, a number or a complaint of a passenger is.

```sh
lb area add timetable --title "Timetable" --about "Sailings, delays and what passengers are told." --path 'src/timetable/**'
lb add --area timetable --title "A delay is told as soon as the bridge reports it" --ref src/timetable/delay.toml --text "Passengers get a message when the bridge reports a delay of five minutes or more.

## Why

People wait outside in winter. A message that comes late is of no use to them."
```

```text
area timetable added
d-0002 A delay is told as soon as the bridge reports it (v-…)
```

**Context, before work.** An agent asks what it has to know about the files it will change. The answer never goes over a
budget of tokens:

```sh
lb context src/booking/hold.toml --query "slow payment"
```

```text
# Memory · areas booking

## Decisions
d-0001#1 A seat is held for ten minutes: A seat is held for ten minutes while a passenger pays.
…
```

**Search, when something looks strange.** Ask in English or in Russian. `d-0001#1` is the first part of `d-0001`, and
`lb show d-0001 --full` gives all of it:

```sh
lb search "how long do we hold a seat"
lb search "сколько держим место"
```

```text
d-0001#1 A seat is held for ten minutes · 12t
A seat is held for ten minutes while a passenger pays.
…
```

**A decision changes.** Nobody edits the old one: a new one replaces it, and the old one stays with its reason. Later you
see what was tried and why it was not enough.

```sh
lb add --area booking --title "A seat is held for fifteen minutes" --replaces d-0001 --ref src/booking/hold.toml --text "A seat is held for fifteen minutes while a passenger pays.

## Why

Some banks ask for a second confirmation. It took up to twelve minutes, and people lost their seat while they paid."
echo "hold_minutes = 15" > src/booking/hold.toml
lb show d-0001
```

```text
d-0003 A seat is held for fifteen minutes (v-…)
d-0001 · decision · booking · replaced · …
A seat is held for ten minutes
replaces — · why — · refs src/booking/hold.toml
REPLACED by d-0003
linked from d-0003 (replaces)
…
```

**The spec of an area** says how the area works now, one line for each rule, with the decision behind it:

```sh
lb add --kind spec --area booking --title "Seat booking: how it works" --text "- A seat is held for fifteen minutes while a passenger pays. (decision 3)"
```

```text
spec-booking Seat booking: how it works (v-…)
```

**The check** comes before every commit, and in CI. It finds files that were edited without `lb`, links that lead nowhere
and texts that are too long:

```sh
lb check
git add -A
git commit -q -m "Hold a seat longer, tell delays at once"
```

```text
memory ok
```

## Where the memory is

| | Where | In git |
| --- | --- | --- |
| The **store** | `.git/lorebook/store.db` for the memory at the root of a worktree | never: `lb` makes it again from the export |
| The **export** | `.lorebook/`, one text file for each record | committed with the code |

Each `lorebook.toml` in a subfolder has its own store at `.git/lorebook/<hash>/store.db`. The hash is of the folder's
path relative to the worktree root. For example, `lb -C books/train` and an `[[include]]` with `path = "books/train"`
at the root use the same store. Moving the folder changes the store path; records with `export = false` stay in the old store.

Every `lb` command first loads into the store what git changed in the export, so you never have to think of the store.
Read and write the memory with `lb`, not by hand in `.lorebook/`.

A record that is on your branch and not on main yet is **pending**. It goes with the branch: it is reviewed with the code,
and when the branch is merged, everybody has it. A branch that is dropped takes its decisions with it.

A project may have kinds of records that never leave your computer (`export = false` in `lorebook.toml`). They are in the
store only.

## Two branches, one number

Two people work at the same time. On one branch an agent decides about refunds:

```sh
git checkout -q -b refunds
lb add --area booking --title "A cancelled sailing is refunded the same day" --text "When the line cancels a sailing, the money goes back the same day.

## Why

The office paid back by hand, and it took a week."
git add -A
git commit -q -m "Refund a cancelled sailing"
```

```text
d-0004 A cancelled sailing is refunded the same day (v-…)
```

On the other, which started from the same main, one decides about messages. Both decisions get the next free number, and
that is the same number:

```sh
git checkout -q main
git checkout -q -b quiet-hours
lb add --area timetable --title "No message is sent at night" --text "Messages wait from ten in the evening until six in the morning.

## Why

Nobody sails at night, and phones woke people up."
git add -A
git commit -q -m "Keep quiet at night"
```

```text
d-0004 No message is sent at night (v-…)
```

`refunds` is merged first, so on main `d-0004` is about refunds. Before you update the second branch, ask for its status:

```sh
git checkout -q main
git merge -q refunds
git checkout -q quiet-hours
lb status
```

```text
branch quiet-hours · main main
added here (pending):
  d-0004 No message is sent at night
main changed 1 files since this branch left it: pull main
numbers taken on main: lb renumber moves
  d-0004 → d-0005 No message is sent at night
```

`lb renumber` gives your record the next number and corrects what refers to it. Main keeps its numbers. Then update the
branch and check:

```sh
lb renumber
git add -A
git commit -q -m "Move a decision to a free number"
git merge -q -m "Update from main" main
lb status
lb check
```

```text
moved d-0004 → d-0005 No message is sent at night
branch quiet-hours · main main
added here (pending):
  d-0005 No message is sent at night
memory ok
```

Now the branch can go to main, and both decisions are there:

```sh
git checkout -q main
git merge -q quiet-hours
lb check
lb list --kind decision
```

```text
memory ok
d-0002  timetable  A delay is told as soon as the bridge reports it  […t]
d-0003  booking  A seat is held for fifteen minutes  […t]
d-0004  booking  A cancelled sailing is refunded the same day  […t]
d-0005  timetable  No message is sent at night  […t]
```

With a server between you, `git fetch` and `git merge origin/main` take the place of the local merges. `lb` looks at
`origin/main` by itself.

## What the agent does and what you do

The agent asks for context before it works, searches before it changes how something behaves, writes down what was
decided, keeps the area spec true, and runs `lb check`.

You do what it cannot:

- **Say what you want.** "Hold seats longer" is a task. "People lose their seat while the bank thinks" is an intention,
  and it lets the agent find a better answer than yours.
- **Give the reason.** The agent was not at the meeting. A reason it had to invent is worse than none.
- **Review the export like code.** A pull request shows the files of `.lorebook/` beside the change. Is this what we
  decided? Is this why? Is it one decision, not three? Does it replace the right one? Once it is merged, every agent
  believes it.

## Before the repository is public

The export is committed. In a public repository everybody can read your decisions and their reasons, and git also keeps
every old version: a record that you replace, retire or delete later stays in the history. So never write a password, a
private address, the name of a customer or anything about a person into a record. Look through `.lorebook/` and its
history (`git log -p -- .lorebook`) before you make a private repository public.

## The viewer

`lb view` shows the memory in your browser: areas and specs, records by area, kind and state, search, the whole text of a
record, its reason, the code it is about, links in both directions, what it replaced and what replaced it, and its
commits. Memories that you include with `[[include]]` are there too; `name:d-0001` is a record of the memory `name`.

- Keys: `/` goes to the search, `↑` and `↓` move in a list, `Enter` opens, `Esc` goes back to where you were.
- The text of a record is formatted Markdown. A key in it, such as `d-0001`, `name:d-0001` or `[[d-0001]]`, opens that record.
  A link outside opens in a new tab, and only when you choose it. HTML is shown as it is written, and an image by its name.
- If the browser does not open, open the printed address yourself. The part after `#` is the key of this session. Do not
  share it: until Ctrl+C, whoever has it can read the memory on this computer.
- `lb view --json` prints the address as one line of JSON and opens no browser. `lb -C <folder> view` shows the memory of
  another project.
- The list says when it was read. An agent may write meanwhile: `Refresh` reads everything again and leaves you where you
  are. After a `git pull` start `lb view` again, or run any other `lb` command and then `Refresh`.

Every other command is in `lb --help` and in the [README](../README.md).
