# How search is measured

`lb search-eval` asks a frozen, invented memory 64 questions in Russian and the same 64 in English and counts how
often the right record comes first (Hit@1) and among the first five (Hit@5). It works in a temporary folder of its
own: it needs no project and never opens the one it is started in.

```sh
cargo build --release
./target/release/lb search-eval                    # quality, a few seconds
./target/release/lb search-eval --timings --json   # and times, with fresh processes
./target/release/lb search-eval --timings --check  # exit 4 below the floors or over 300 ms
```

## Result

Hit@5 is the share of questions with their record among the first five. The goal was 90% for each language in each
part. It is **not met** on the held-out questions (`goal_met` is false).

| Records | Hit@1 before | Hit@1 after | Hit@5 before | Hit@5 after |
|---|---|---|---|---|
| Russian, development (33) | 0 | 29 | 1 | 31 (94%) |
| Russian, held out (31) | 0 | 23 | 0 | 26 (84%) |
| Russian, all (64) | 0 | 52 | 1 | 57 (89%) |
| English, development (33) | 29 | 30 | 31 | 31 (94%) |
| English, held out (31) | 21 | 21 | 24 | 26 (84%) |
| English, all (64) | 50 | 51 | 55 | 57 (89%) |

By the places `lb search` shows, where a second chunk of a record takes a place too, Hit@5 over all questions went from
1 to 56 of 64 in Russian and from 54 to 57 in English.

| Time, ms (p50 / p95 / max) | Before | After |
|---|---|---|
| First Russian answer, fresh process and memory (12) | 5.9 / 7.2 / 7.2, nothing right | 23.1 / 28.0 / 28.0 |
| Russian answers, fresh processes (64) | 6.4 / 8.3 / 11.0 | 22.6 / 26.6 / 31.3 |
| English answers, fresh processes (64) | 11.8 / 17.3 / 19.4 | 16.4 / 20.9 / 22.3 |
| Library call, Russian (64) | 0.5 / 0.8 / 1.1 | 5.5 / 9.5 / 12.6 |
| Library call, English (64) | 5.3 / 8.1 / 8.9 | 5.4 / 9.3 / 10.7 |
| Index preparation, `lb sync` of 1000 records (3) | 361 / 383 / 383 | 159 / 166 / 166 |
| First answer of a store with an old index (3) | 241 / 245 / 245 | 94.7 / 98.9 / 98.9 |

The index is prepared faster because loading a memory became faster on main in the meantime, not because of search.

Everything is in [baseline.json](search-evaluation/baseline.json) and [final.json](search-evaluation/final.json), with
the missed questions, the source revisions and the hashes of the search sources.

### What is still missed

- Held out, both languages: q06 (no internet), q18 (notify at night), q28 (colour blind), q52 (time zone). Russian also
  q60 (an unpaid seat), English also q38 (how long a build takes). These are paraphrases: the record says it in words that
  neither list joins to the question, or shares one common word with it that many other records have too.
- Development: q22 (nothing found) in both; q58 in Russian, where a distractor, "The partner timetable is refreshed every
  five minutes", answers the question as well as the expected record does; q42 in English, a slip in a word with a common
  one beside it.

Work stopped here because the held-out questions had been read twice: once before and once after the list of near
English meanings, which the development misses q09 and q22 had asked for. The first reading was 27 (Russian) and 24
(English) of 31. That the second one would be final was decided before it was made.

## The method

No model, no network, no daemon, no saved translation. SQLite's FTS5 finds every chunk with any word of the query (up to
600 by BM25, and the chunks with every word apart), and `search.rs` ranks them.

| What meets a word of the query | Weight |
|---|---|
| The word itself; its stem; the beginning of a word | 1; 0.95; 0.8 |
| A Russian word's English from `ru_en.txt`, by place in the line | 0.9, down by 0.04 |
| The nearest spelling, only for a word the memory does not have | 0.95 − 0.2 for each slip |
| A Russian spelling of a name, by its sound (постгрес, Postgres) | 0.7 |
| An English word of near meaning from `en_kin.txt` | 0.3 |

- A match weighs 3 in the title, 1.6 in the short part, 1 in another chunk, and 0.5 in the short part for the record's
  other chunks; more matches matter less and less (saturation 2).
- Rare words weigh more. Rarity is counted over all memories searched, so scores compare between them.
- 15% of the score is how close neighbours of the query stand to each other.
- A chunk with every word of the query comes before one without. Near meanings do not count for this. Words that only ask
  ("how", "we", «как», «ли») are left out unless there is nothing else.
- Active records come before replaced ones (`--all`), then by score, then this memory before included ones, then by key
  and chunk number.
- One slip is allowed from 4 letters, two from 8. Words with digits and short words are never guessed.

The weights were chosen on the development questions, one at a time (title 2 to 4, short part 1 to 2.2, saturation 0.6 to
2.5, closeness 0 to 0.3, near meanings 0 to 0.7). Hit@5 there moved by at most one question, except for near meanings,
which do harm from about 0.5.

### Limits

- Russian to English only: an English question does not find a Russian record. Other languages need `Query.also`.
- The lists are general. A term of your field that is not in them is found by its sound, by the English word, or not.
- `Query.also` works as before: a caller that has a translation may give it, and the best of the texts counts.

## The corpus

`crates/lorebook-core/fixtures/search_eval.json`, version 1, digest `0f617b9cec56731fc12be2fa`: 1000 invented records in
16 areas. 100 are written by hand (64 that answer a question, 24 that use its words in another sense, 12 replaced ones);
884 distractors and 16 specs are generated from the fixture with a fixed generator. The questions try titles, short
parts, paraphrases, inflections, slips and words side by side.

- The parts (33 development, 31 held out) and the expected keys were fixed before the first run of any new code. A test
  holds the digest: another corpus needs a new version and a new baseline.
- The word lists were written by separate agents that had the format and the subject "software teams", not the corpus or
  the questions. After that three entries changed, all from development misses: `сигнал` got `alarm`; `перед: before`
  and `ничего: nothing` were added. Five lines of opposites were taken out of the English list.
- The corpus and its questions have one author, who also wrote the search. The held-out part limits what this can do to
  the result; it does not make the questions those of a stranger.

## The protocol of the times

1. Build with `cargo build --release` (the default release profile) before anything is measured.
2. `--timings` writes the corpus as a project with its own git repository in a temporary folder. Children get their own
   home and no git settings of the user.
3. Index preparation: `lb sync` on 3 copies with an export and no store.
4. First Russian answer: 12 questions, each on its own copy of the prepared memory that was never searched. The time runs
   from the launch of `lb search --json` until its whole output is read: it holds the start of the process, opening the
   project, the check of 1000 export files and the search. The slowest of the 12 counts against the budget. An answer
   over the budget is asked again, at most 3 times in all, each time on a new copy, and its fastest try counts: a machine
   that pauses for a second only adds time to one try, a slow lb is slow in all. `first_russian_answers_slow_tries_ms`
   lists every try over the budget.
5. First answer of an old store: 3 copies whose index is marked as one of an older lb, so the search indexes all again.
6. Every question in both languages once, each in a fresh process on one copy. These answers are what "shown" counts, and
   each must be the library's, and the first ones must be the same as here.
7. Library calls: `Store::search` in one process, the first call included.

Percentiles are nearest-rank. Nothing is thrown away as a warm-up, and only a first answer over the budget is repeated.
The files are written shortly before they are read, so the operating system most likely has them in memory: the numbers
say nothing about a cold disk. The committed results are from one Linux machine (x86_64, 32 threads) that had other work
at the time.

## The gate

The floors are the hits of the final result for each language and part, in `search_eval.rs`. Nothing writes them. CI runs
`cargo test` (the floors through the library and through `lb`) and, on the release build,
`cargo test --release -p lorebook --test search_eval -- --test-threads=1`, where `cold_russian_search_meets_budget` holds
the 300 ms and the quality of the timed answers. The tests run one at a time there, so that none slows the one that
measures. `--budget-ms` can only make the budget smaller.

To repeat the baseline, build the revision in `baseline.json` (when the branch was landed as one commit: this evaluator
with the search sources of `f5774db`) and run `lb search-eval --timings --json` with it.
