Atomic record numbers under concurrent writers; release 0.1.1

## What

- Every write to the store is one IMMEDIATE transaction opened before anything is read (`Store::write`): add, edit, put_area, load, propose, land, retire, bring_back. The next number (with its floor), a base version and a landing's numbers are read under the write lock; a second writer waits (busy timeout) instead of failing with "database is locked" or taking the same number.
- Tests: 8 threads with their own connections add 40 decisions and 40 lessons (numbers 1..40 and 36..75, each once); 8 edits on one base let exactly one through. Both fail with the old deferred transactions.
- Memory: decision 53, spec-index, plan-cm. Version 0.1.1, CHANGELOG.

## Checked

- `cargo test --workspace` (70) with no user git config, fmt, clippy -D warnings, `cargo package --workspace`, `lb check`.

## Left

- Moving cm onto lorebook-core 0.1.1.