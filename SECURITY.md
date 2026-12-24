# Security of lorebook

Please report a security problem privately: open a
[security advisory](https://github.com/bobuk/lorebook/security/advisories/new) in this repository. Do not
open a public issue for it.

`lb` is a local program. It opens no network connection, calls no model and runs no daemon. The only
other program it starts is `git`.

## Trusted

- You, your user account, and every agent that runs as you. An agent can change the memory: that is
  what lorebook is for.
- The git repository and the people who can push to it.

## Not trusted

- **A record is text, not a command.** Records of other people and of repositories you include reach
  your agent as context. An agent can be misled by them as by any file of the project. Review a change
  in `.lorebook/` as you review code.
- **Hand edits of the export.** `lb check` refuses a record whose content does not match its version.
  This finds accidents. It is a checksum, not a signature: who can commit can also make a valid record.

## Keep in mind

- `.lorebook/` is committed with the code. In a public repository everybody reads your decisions and
  their reasons. Never write a secret, a private address or a person's data into a record: git keeps
  the old versions.
- A kind with `export = false` stays in the store on your computer and is not encrypted.

## What counts as a security problem

`lb` writes outside the repository and its own store; a record or a config makes `lb`
run a program; a record of a kind with `export = false` gets into the export; `lb` opens a network
connection.
