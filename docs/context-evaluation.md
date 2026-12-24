# How the context is measured

`lb context` has a budget, so the question is what it brings inside it. A frozen, invented memory has 36 asks made for
this (22 tasks, most of them in Russian and in English) and 32 questions of the search evaluation. Each ask has the
records it needs, and for each record a fragment of text that carries the fact.

```sh
cargo test -p lorebook-core --test context_quality -- --nocapture    # every task before and after, and the sums
```

The test fails when the recall of all tasks falls at an equal budget, or when long specs gain nothing.

## Result

**Recall** is the number of facts whose fragment is in the text of a selected chunk of the right record. A title, an
address or a line under "Did not fit" does not count. **Tokens** are those of the whole rendered text; **useful** tokens
are those of the selected chunks that have a needed fragment. Both are sums over the 68 asks.

| | Recall before | Recall after | Tokens (useful) before | Tokens (useful) after |
|---|---|---|---|---|
| Equal budget, 4000 | 88 of 104 | 102 of 104 | 53868 (1725) | 58977 (1497) |
| Equal budget, 1500 | 84 of 104 | 93 of 104 | 39023 (1632) | 40512 (1366) |
| Old default 1500 → new default 4000 | 84 of 104 | 102 of 104 | 39023 (1632) | 58977 (1497) |

| Recall by kind of task | 4000 before | 4000 after | 1500 before | 1500 after |
|---|---|---|---|---|
| The answer near the end of a long spec | 19 of 30 | 30 of 30 | 15 of 30 | 21 of 30 |
| Mandatory rules, by path alone | 0 of 2 | 2 of 2 | 0 of 2 | 2 of 2 |
| Several areas | 10 of 10 | 10 of 10 | 10 of 10 | 10 of 10 |
| Paths alone | 9 of 9 | 9 of 9 | 9 of 9 | 9 of 9 |
| A path and words | 5 of 6 | 6 of 6 | 5 of 6 | 6 of 6 |
| Words alone | 5 of 6 | 5 of 6 | 5 of 6 | 5 of 6 |
| A decision repeated in a spec | 7 of 8 | 7 of 8 | 7 of 8 | 7 of 8 |
| A Russian text | 1 of 1 | 1 of 1 | 1 of 1 | 1 of 1 |
| Questions of the search evaluation | 32 of 32 | 32 of 32 | 32 of 32 | 32 of 32 |

### What became worse

- **Recall: no task lost a fact**, at either budget.
- **More tokens.** At an equal budget the text is 9% longer at 4000 and 4% at 1500: the place that the 60% limit left empty
  is used. With the new default a context is half as long again (on average 867 tokens instead of 574).
- **Fewer useful tokens** with more facts: before, a fact that a spec and a decision both state was often there twice, and
  both copies counted.

### What is still missed

- At 4000: `words-bed ru`, whose words the search does not translate, and the reason of a decision in `repeat-area`, where
  neither a link nor a query leads to it (`lb show` gives it).
- At 1500 also a part of `long-truck ru` and `long-storm ru` and all of `long-reefer ru`: the search has no Russian word
  for "truck" and "reefer", so the ranking has nothing to go by, and the spec is longer than the budget.

## The method

The sections `Mandatory rules` and `Обязательные правила` of the area specs come first, outside of the ranking. All other
chunks compete in this order; within a step the better text match, then the path, the area and the newer record win, and
the key and the number of the chunk settle the rest.

1. The paths or areas and the query lead to the chunk, and the match is strong.
2. The short part of a decision that links to a path.
3. A strong match elsewhere, in this memory or an included one.
4. The paths or areas lead to it, and the match is weak.
5. The short parts of the newest decisions of the areas, while there are places under `--decisions`.
6. A weak match elsewhere.
7. The other parts of a decision that links to a path.
8. The rest of the area specs.
9. What only shares a common word or a near meaning with the query.

A match is strong when it has every word, or a score of 0.2 and 60% of the best one. It is by chance under 0.1 and under
60% of the best one. From outside the areas come the 12 best chunks of the search, at most 2 of a record.

A chunk is taken when the text with it, its headings, the notices of its record's conflicts and the shortest note of what
is left out fit the budget. If not, the next one is tried. The finished text is counted as a whole.

### Limits

- The tasks and the ranking have one author, and there is no held-out part: the thresholds were chosen on these tasks. With
  0.1 and 0.3 for 0.2, 40% and 80% for 60%, 0.07 and 0.15 for 0.1, one at a time, the recall at 4000 was always 102. At 1500
  it was from 93 to 97; the two settings that gave more (40%, 0.07) each lost facts in one task, so they were not taken.
- The number says that a fact is in the text, not that an agent uses it.

## The corpus

`crates/lorebook-core/fixtures/context_eval.json`, version 1: 6 areas, 29 records and 22 tasks, together with the 1000
records of `search_eval.json` and every fourth of its questions. Two specs are long (168 and 126 bullets that answer
nothing) and have their answers at the end. Everything in it is invented. It was frozen, with the baseline, before the selection was
changed; a test holds the digest `655122baec1f899f56f80a90` of the baseline. Another corpus needs a new version and a
new baseline.

## To repeat the baseline

[baseline.json](context-evaluation/baseline.json) has every task at 1500 and 4000 tokens, the revision and the hashes of
its sources. The test uses only what the library had then:

```sh
git worktree add ../before 57ce084
cp crates/lorebook-core/tests/context_quality.rs ../before/crates/lorebook-core/tests/
cp crates/lorebook-core/fixtures/context_eval.json ../before/crates/lorebook-core/fixtures/
cd ../before
cargo test -p lorebook-core --test context_quality -- --ignored --nocapture print_measurements
```
