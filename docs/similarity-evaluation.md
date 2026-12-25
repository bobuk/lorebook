# How warnings about similar records are measured

`lb add`, `lb edit` and `lb check` compare the active records of a memory by their words and report a pair from a
similarity of 50 of 100. Specs are not compared: a spec tells again what the decisions of its area say. The comparison uses no model and no network, so it is an estimate. This page says how good it is.

```sh
cargo test -p lorebook-core --test similarity_quality -- --nocapture
```

## Result

150 invented pairs were labelled before the measurement. 50 say the same in other words. 75 say different things: other
decisions on one topic, other lessons with one cue, plain records of one project. 25 are opposite decisions about one
thing. The warning exists to show those too, because one of the two may have to replace the other, so they are counted
apart and not as mistakes.

The goal is at least 40 of the 50 and at most 3 of the 75.

| Threshold 50 | True positives | Misses | False positives | True negatives | Opposites shown | Goal |
|---|---|---|---|---|---|---|
| All 300 records in one memory, as `lb check` sees them | 40 | 10 | 3 | 72 | 15 of 25 | met |
| Each pair alone in a new memory, as the second `lb add` sees it | 45 | 5 | 4 | 71 | 20 of 25 | **missed by 1 false positive** |

A memory of two records does not know yet which words are usual in it, so it reports a little more.

The first row meets the goal with nothing to spare. Other pairs of the same kind may well give one or two more mistakes:
the versions read before this one gave 36 to 39 found and 2 to 4 wrong (see Readings).

The same pairs with the comparison before this change (tuned on short records): 11 of 50, 5 of 75 and 1
of 25 in one memory; 13, 9 and 4 alone.

| Reported | In one memory | Alone |
|---|---|---|
| The same in English | 15 of 20 | 18 of 20 |
| The same in Russian | 11 of 14 | 12 of 14 |
| The same in both languages | 8 of 8 | 8 of 8 |
| The same lesson under another cue | 6 of 8 | 7 of 8 |
| Different decisions with the same terms | 2 of 35 | 3 of 35 |
| Different lessons with one cue | 1 of 20 | 1 of 20 |
| Nothing in common | 0 of 20 | 0 of 20 |

Between records of different pairs, which nobody labelled, it reports 7 more pairs of about 44,700. Before: 196.

Other thresholds, as found of 50, wrong of 75 and opposites of 25:

| From | 50 | 55 | 60 | 65 | 70 | 80 |
|---|---|---|---|---|---|---|
| In one memory | 40, 3, 15 | 38, 3, 14 | 36, 2, 12 | 34, 2, 11 | 33, 2, 10 | 27, 2, 6 |
| Alone | 45, 4, 20 | 43, 4, 18 | 43, 2, 18 | 42, 2, 17 | 40, 2, 15 | 37, 2, 13 |

The test holds the measured numbers of threshold 50 for both ways, also for the opposites.

### What it gets wrong

- **A large real memory still has many warnings that are no repetition.** On a private memory of 678 active records it
  reported 881 pairs before and reports 275 now; pairs of lessons fell from 50 to 6 of 528. In a random sample of 30 of
  the pairs that a version shortly before the last one reported (312 pairs), read by their titles, most were neighbours:
  two decisions on one subject that hold side by side. Repetitions are rare among 229,000 pairs, so even one mistake in
  a thousand is more than all of them. The invented pairs do not show this.
- **Opposite decisions** cannot be told from paraphrases by words. The advice therefore names both cases.
- **Paraphrases with few common words** are the misses.
- **One sentence about many things.** In the invented memory of 1000 records of `lb search-eval`, 900 are made from
  sentence patterns ("… has one owner in the team"). 1103 pairs of that memory are reported, 8 of them between its
  records written by hand. The comparison before this change reported 469 and none. A memory made from templates gets
  more warnings than before.

### Time

On that invented memory of 1000 records, with a release build on a Linux desktop: `Store::audit` 2.9 s (1.0 s before), a
write 0.1 s more than without the comparison. On the private memory of 678 long records the whole `lb check` takes 12.6 s
(15.8 s before).

Later the filter that picks the pairs to compare was corrected: it had lost pairs that the comparison reports. On the same
memory, now without the specs, the audit reports 1094 pairs in place of 1083 and takes 2.7 s in place of 2.1 s. The counts
on the frozen pairs did not change.

## The method

- **The comparison** is in `crates/lorebook-core/src/diagnostics/similar.rs`. Words meet as in search: by stem, by the
  bundled Russian word list, by near meaning. A word that many records of the memory have counts less, and so does a word
  that is usual in records in general (`usual.txt`, counted on the tuning records): a small memory has no numbers of its
  own yet. The similarity is a weighted sum of signs: how much the heads share, how much of all words
  meets, one sentence told in both, common and different numbers, one place with other words in the same title, and the
  length, because long texts share more words by chance. Two rules stand beside it: records with one title, and copies
  with 75% or more of the same words, are always reported.
- **A lesson** has no title. Its opening sentences are its head, and they are looked up anywhere in the other lesson.
- **Lines wholly in brackets** in a body say where a record comes from ("(Request 12: …)") and are not read.
- **The weights** were fitted by logistic regression on
  [similarity_tuning.json](../crates/lorebook-core/tests/fixtures/similarity_tuning.json): 725 other invented pairs in
  five sets, 142 of them long, pairs of records from different pairs of a set, and the 48 records of one invented project;
  and on pairs of the records of `lb search-eval`. The opposites were left out of the fit. The signs and the constants
  were chosen by predictions for pairs that the fit had not seen. The private memory was only counted, never fitted.
- **The frozen pairs** are in [similarity.json](../crates/lorebook-core/tests/fixtures/similarity.json). They were written
  without sight of the comparison or of the other pairs, half of the decisions long: 150 words in a decision and 63 in a
  lesson, by the median (47 and 18 in the set before, which is a tuning set now). While the comparison was developed only
  their counts were looked at, never the pairs. The test checks that no text is in both files.
- **Readings.** The frozen counts were read after each of these versions, as found and wrong in one memory, then alone:
  1. 36 and 2; 43 and 5.
  2. Near meanings count more, links through a translation less: 38 and 4; 45 and 5.
  3. The opening of a lesson is looked up in the whole other lesson: 39 and 4; 45 and 6. One rule for clear cases was
     added after it (one word that meets is not enough) and changed no count.
  4. The present one: 40 and 3; 45 and 4. The reason for it was the memory of `lb search-eval`, where reading 3 reported
     9273 pairs: exchanged words of a title count less when they meet, heads have to share more, and the fit saw such
     pairs.
  5. A trial that was taken back: a memory of fewer than 100 records asks for a higher score, by an amount chosen on the
     tuning pairs. In one memory nothing changed; alone it gave 43 and 4, so it lost two paraphrases and no mistake. A
     still higher score would give 43 and 2, but only these frozen pairs say so, and they must not choose it.

  Each change was chosen on the tuning sets, but the later readings are less blind than the first. Whoever changes the
  comparison to do better needs new pairs.
