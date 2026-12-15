lorebook keeps project memory in the repository; its command is `lb` (see .lorebook/decisions/d-0001.md).

- The Spec lives in lorebook itself: lorebook.toml and .lorebook/ (areas/, spec/<area>.md, decisions/d-NNNN.md, plans/). Read the area spec before you change behaviour.
- Until `lb` works, records are written by hand in its format. New Spec parts are discussed with the person in drafts/ (Russian), then written as decision records in simplified English. A decision that changes another one marks the other `state = "replaced"` and sets its `replaced_by`.
- Once `lb` works, memory is read and written only through it (decision 19): `lb context <files>` before work, `lb search <topic>` before changing behaviour, `lb check` before finishing. Do not open files under .lorebook/ then.
- Libraries first; tests use insta, rstest and proptest where they save code. Every test runs in its own temp folder, in parallel with every other test.
