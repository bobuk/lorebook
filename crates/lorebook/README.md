# lorebook (`lb`)

`lb` keeps the memory of a project for coding agents: decisions, area specs, plans and notes, in the repository,
read by agents in small pieces. See the [repository](https://github.com/bobuk/lorebook).

```sh
cargo install lorebook   # installs the `lb` command
```

`lb search` takes questions in English and in Russian and finds English records with either, locally. `lb search-eval`
measures it on a bundled invented memory; see
[how search is measured](https://github.com/bobuk/lorebook/blob/main/docs/search-evaluation.md).

`lb agent install` sets up Claude Code, Codex, Cursor and Gemini CLI: instructions, hooks that bring the memory at the start
of a session and before the first edit in an area, and `lb mcp` where hooks do not do everything.

`lb view` shows the memory in the browser of this computer, to read;
[the guide](https://github.com/bobuk/lorebook/blob/main/docs/guide.md) goes through the first week.

License: MIT.
