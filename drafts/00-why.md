# Lorebook: why `lb`

## The problem

A large project lives for years, and things are decided in it all the time: why a deploy waits for green checks, why Redis was dropped, how the file format works, what counts as an error and what is meant to be so. Today this knowledge sits in closed PRs, in chats, in people's heads and in scattered `.md` files.

More and more of the work in such projects is done by agents, and they have three troubles:

1. **The agent does not know what is already decided.** It redoes what was done that way on purpose, or asks again what was answered a month ago.
2. **The agent cannot be given everything.** Put all the documentation of a large project into its context, and the context runs out before the work starts. And it will read `.md` files whole: it has no other way.
3. **Decisions get lost.** An agent made a decision during a task, it stayed in the conversation, and the next agent does not know about it.

## What `lb` is

`lb` is the memory of a project for agents. One command that:

- **keeps** decisions, descriptions of the parts of the project, plans and lessons, cut into small pieces, with the size of each counted;
- **gives the agent exactly what the task needs**: "here is the description of this part of the project and five decisions about it, all of it no more than 1500 tokens";
- **finds** by the meaning of a query: "what did we decide about deploys?", and returns pieces, not whole files;
- **records** the agent's new decisions so that they travel with its branch and become shared when the work is merged into main;
- **keeps order**: what is out of date, what is too long, where two decisions contradict each other.

People do not read or edit the memory themselves. A person tells an agent "remember that we do not do this any more" or "why is it built this way?", and the agent goes to `lb`.

## Where it comes from

It is `cm memory` from SeaMonsta, taken out into a tool of its own. In cm, project memory already works, but it is tied to the daemon, the Board and the Train. `lb` is for where cm is not: any repository, any agent (Claude Code, Codex, Cursor), no server.

Later cm will drop its `cm-memory` and keep its memory through the lorebook library. So lorebook is built from the start so that cm can move onto it: cm has its own carrier of a draft (a Ticket instead of a branch), its own publishing (the Train), its own kinds of records (the Board's history), and translation for the person. The library must allow this, and `lb` is only one of its users.

## What it looks like

```sh
lb context src/train/merge.rs      # before work: what to know about this part
lb search "deploy from branch"     # before changing behaviour: what is already decided
lb add --area train --title "Deploy only from main" --text "..."   # a new decision
lb check                           # before finishing a task: the memory is in order
```

A short block in `AGENTS.md`, put there by `lb agent install`, explains this to the agent.

## What it is not

- Not a wiki and not a documentation site: it is not shown to people.
- Not RAG with a vector database: plain full-text search over pieces, predictable and fast.
- Not an agent: there is no neural network inside `lb`. Agents think; `lb` keeps and gives.
- Not a version control system: memory travels through ordinary git.

## spruce

If the project is run with spruce, `lb` can do more: show which agent prompt a decision came from, find the answer to "why is it so" in the agents' journal and not only in memory, and add to a task's description the list of decisions it made. Without spruce, everything essential works.

## What we get in the end

- An agent in a large project starts a task knowing the decisions it needs, without spending its context on them.
- A decision made in one task becomes known to every later one through the merge.
- Half a year later, "why is it so?" has an answer, and an agent finds it in one query.
