# How warnings about similar records are measured

`lb add`, `lb edit` and `lb check` compare the active records of a memory by their words and report a pair from a
similarity of 50 of 100. The comparison uses no model and no network, so it is an estimate. This page says how good it is.

```sh
cargo test -p lorebook-core --test similarity_quality -- --nocapture
```

## Result

150 invented pairs were labelled before the measurement: 50 say the same in other words, 100 do not. The goal was to
report at least 40 of the 50 and at most 3 of the 100. The first part is met, the second is **not met**.

| Threshold 50 | True positives | Misses | False positives | True negatives |
|---|---|---|---|---|
| All 300 records in one memory, as `lb check` sees them | 42 | 8 | 6 | 94 |
| Each pair alone in a new memory, as the second `lb add` sees it | 41 | 9 | 11 | 89 |

A memory of two records does not know yet which words are usual in it, so it reports more pairs by mistake.

| In one memory, reported | Pairs |
|---|---|
| The same in English, in Russian, in both | 15 of 20, 11 of 14, 8 of 8 |
| The same lesson under another cue | 8 of 8 |
| Opposite decisions | 5 of 25 |
| Different decisions about one thing | 1 of 35 |
| Different lessons with one cue | 0 of 20 |
| Nothing in common | 0 of 20 |

Between records of different pairs, which nobody labelled, it reports 13 more pairs of about 44,700.

No threshold meets both parts of the goal:

| From | 50 | 55 | 60 | 65 | 70 | 75 | 80 |
|---|---|---|---|---|---|---|---|
| True positives | 42 | 40 | 40 | 39 | 36 | 34 | 29 |
| False positives | 6 | 5 | 4 | 4 | 4 | 2 | 1 |

The test holds the measured level: at least 40 true positives in both ways, at most 6 false positives in one memory and at
most 11 alone.

### What it gets wrong

- **Opposite decisions** in nearly the same words are 5 of the 6 false positives: "… is on by default" and "… is off until
  the player enables it". Words alone do not tell them apart well. A look at such a pair is useful all the same: one of the
  two may replace the other or contradict it.
- **Paraphrases with few common words** are the misses.
- **One sentence about many things.** In the invented memory of 1000 records of `lb search-eval`, 900 are made from
  sentence patterns ("The … is hidden from guests"), and 469 pairs of those are reported. Between its 100 records written by
  hand it reports none.
- **Long records.** The invented records are short: 47 words in a decision and 18 in a lesson, by the median. Long texts
  share more words by chance. On a private memory of 489 active records, three to four times as long, it reported 165 pairs:
  87 of 104,196 pairs of decisions, 49 of 496 pairs of lessons and 29 of a decision with a lesson. Of the 46 that were read
  about 5 were worth a look. The frozen pairs do not show this: new ones should have long records too.

### Time

On that invented memory of 1000 records, with a release build on a Linux desktop: `Store::audit` 1.0 s, a write 0.1 s more
than without the comparison. On the private memory of 489 long records: `Store::audit` 7 to 10 s, a write 0.5 s more.

## The method

- **The comparison** is in `crates/lorebook-core/src/diagnostics/similar.rs`. Words meet as in search: by stem, by the
  bundled Russian word list, by near meaning. A word that many records of the memory have counts less. The similarity is a
  weighted sum of signs, such as how many words the titles and short parts share, how much of the bodies meets, common
  numbers, a negation on one side only, and one word exchanged in the same title. Two rules stand beside it: records
  with one title, and copies with 75% or more of the same words, are always reported.
- **The weights** were fitted by logistic regression on
  [similarity_tuning.json](../crates/lorebook-core/tests/fixtures/similarity_tuning.json): 433 other invented pairs in three
  sets, and pairs of records from different pairs of a set. The signs and the threshold were chosen by predictions for
  pairs that the fit had not seen.
- **The frozen pairs** are in [similarity.json](../crates/lorebook-core/tests/fixtures/similarity.json). They were written
  without sight of the comparison and were not changed since. While the comparison was developed only the counts were
  looked at, never the pairs. The test checks that no text is in both files.
- **Readings.** The counts were read after each of these versions, as true and false positives in one memory: a first
  version with weights set by hand 32 and 9, a fit on the first two sets 41 and 7, a fit on three sets 44 and 8, the
  fit with pairs across the sets 42 and 6. The two rules were added after that, for clear cases of our own tests, and
  changed no count. The later readings are therefore less blind than the first. The pairs have been read by now: who
  changes the comparison to do better needs new ones.
