# Security of lorebook

Please report a security problem privately: open a
[security advisory](https://github.com/bobuk/lorebook/security/advisories/new) in this repository. Do not
open a public issue for it.

`lb` is a local program. It opens no network connection, calls no model and runs no daemon. The only
other program it starts is `git`. There is one exception, and only while you run it: `lb view`.

## `lb view`

`lb view` shows the memory in the browser of this computer. Until you stop it with Ctrl+C:

- It listens on `127.0.0.1`, at a free port, and on no other address. It connects to nothing.
- It starts one more program: `xdg-open` (Linux) or `open` (macOS), with the address of the page. In place
  of the key this address has a ticket that works once, because every account of the computer can see
  the arguments of a program. With `--json` it starts nothing.
- It only reads, and only the memory: there is no request that writes, and none that names a file.
- Every request for the memory needs the key of the session, 256 random bits made at the start. The
  key is in the part of the address after `#`, which a browser sends to nobody; the page takes it out of
  the address bar and sends it back in a header. Requests with another `Host`, `Origin` or
  `Sec-Fetch-Site` are refused, so other web pages cannot read the memory, also not through a name that
  leads to `127.0.0.1`.
- The page comes whole from `lb`, loads nothing from outside, and its policy forbids it. Titles, paths and
  search results are plain text. Answers are marked `no-store`.
- The text of a record is shown as formatted Markdown. The page makes each element itself and puts the text
  in as text: HTML in a record is never parsed, it is shown as it is written. A record can give a page only
  headings, paragraphs, emphasis, lists, quotes, tables, code and links; an image is shown as its description
  and address and is not loaded.
- A link leads outside only when its address, as the browser reads it, has the scheme `http`, `https` or
  `mailto`; any other one, and one with hidden characters, is text. Nothing is asked from its address until
  you click it or press Enter on it. It then opens in a new tab that does not learn the address of the
  viewer and cannot reach its tab. The full address is in the tooltip: look at it, because the text of a link is
  what its author wrote. The key of a record opens that record inside the viewer.

Whoever has the printed address can read the memory until Ctrl+C, but only on this computer: do not share
it. The programs of your own account are trusted, and so are the extensions of your browser.

## Hooks and `lb mcp`

`lb agent install` writes only inside the project, and only what you can read there: the hooks run `lb agent hook`, which reads
the memory, prints it and ends within 200 ms. `lb mcp` runs for one session of its client, over stdin and stdout, and opens no
port. What sessions were given is noted in `sessions.db` next to the store: session ids, the folder of the project, keys
and versions of records and hashes of their parts, not the text. It is never exported.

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
connection or starts a program other than `git`, except for `lb view` as described above.

For `lb view`: it answers on an address other than `127.0.0.1` or after it was stopped; it gives something of
the memory without the key or to another web site; it changes a record, the configuration or the export; it
gives a file that is not part of the page; a record runs as code in the page, becomes a link with
another scheme, or makes the browser ask for something outside before you open a link.
