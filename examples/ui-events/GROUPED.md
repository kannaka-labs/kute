# One record per workflow

The page beside this one (`README.md`) trains on interface events as one
long sequence. This one makes that baseline again and then trains on the
same events with every workflow as a record of its own.

**The events are made up**, by the seeded generator `README.md`
describes. One seed, two sizes. Every figure here is in
`report-grouped-full.json` (200,040 training events, 20,018 test events)
or `report-grouped-small.json`, with the commits, the digests of the
programs and streams, the machine and what was not measured.

## The baseline, made again

Built from commit `55534fe`, corpus from generator commit `3f10768`,
seed 1. The digests of the four streams, the two vocabularies (512 and
4,096 tokens, workflow order), and every published figure on naming for
them, for `kute discover` and for the plain counter are the same as in
`report-full-ui-events-branch.json`; so they are at the small size.
Times and memory were not compared. The other jobs, the time order and
the other vocabulary sizes were not run again.

## Beside each other

Full size. "Whole" is the baseline; "grouped" is one record a workflow.

| | whole, 512 | grouped, 512 | whole, 4,096 | grouped, 4,096 |
|---|---:|---:|---:|---:|
| training records | 1 | 30,033 | 1 | 30,033 |
| learned runs | 392 | 392 | 3,976 | 2,742 |
| **runs found in no workflow** | **11** | **0** | **1,982** | **0** |
| dictionary, bytes (compact form) | 3,104 | 3,171 | 15,343 | 11,827 |
| planted pairs found, of 108 | 77 | 79 | 108 | 108 |
| planted pairs found exactly | 37 | 39 | 59 | 52 |
| planted pairs in the 100 most used runs | 7 | 6 | 0 | 0 |
| planted pairs in the 10 most used runs | 0 | 0 | 0 | 0 |
| test tokens, read as one sequence | 4,460 | 4,492 | 2,674 | 3,078 |
| ... of them used across an edge | 87 | 0 | 466 | 0 |
| test tokens, read by record | 4,547 | 4,492 | 3,149 | 3,078 |
| decode errors | 0 | 0 | 0 | 0 |

"Used across an edge" lays every token over the events it stands for and
counts those that cover events of two workflows.

## What it says

* **Grouping removes the false runs**, as it must: a run cannot be
  learned across records that are never joined.
* **A few false runs are used often.** At 512 only 11 of the 392 runs are
  false, and they make up 87 of the 4,460 test tokens. Every token used
  across an edge, at both sizes, is one of the false runs (checked by a
  second count outside the script).
* **The test events take fewer tokens when each workflow is encoded by
  itself**, 1.2% at 512 and 2.3% at 4,096. The dictionary is 67 bytes
  larger at 512, because it carries the grouping schema, and 23% smaller
  at 4,096.
* **The order of the file does not matter.** The file has the events in
  order of time, and 139,489 of 200,039 neighbours belong to two
  workflows. Sorted by workflow, 30,032 do. Both give the same tokens and
  merges, and none is used across an edge.
* **Read as one sequence, they take more**, 0.7% and 15%. The baseline
  gets there by joining the end of one workflow to the start of another.
  That is a saving in tokens, and nothing about any workflow.

## What it does not do

* **It does not rank.** Planted patterns are no nearer the top of the
  list. The plain counter still finds all 108 exactly. See "The order of
  the list".
* **At 4,096 the grouped vocabulary learns whole workflows by heart.** It
  stops at 2,862 tokens because nothing is left to join: the 30,033
  training workflows become 30,033 tokens, one each. That is also why it
  has fewer exact short patterns (52 against 59). The next section puts
  a limit on the length of a run.
* **A grouped vocabulary is no guard by itself.** Applied to the
  ungrouped test stream it used no token across an edge here, because in
  this corpus no workflow holds an ending followed by a beginning. Data
  where a workflow starts over would. So the vocabulary stores the schema
  and encoding cuts in the same places (`kute events encode`).
* No sizes on the wire: no container holds one token sequence per
  workflow yet. No figures from real traffic. Each run was made once.
* The corpus has no sequence numbers and no named endings, so gaps and
  unfinished records are covered by tests only
  (`crates/kute-adapters/tests/grouped.rs`).

## A limit on the length of a run

`--max-token-length` is the most events one token may stand for. The rule
for choosing it was written before the runs: the fewest bytes on the
validation events (20,019, never learned from), counting the compact
dictionary once and every token id as a varint. The test events were
encoded only with the limit that rule chose.

| longest run | 512: dictionary + ids | 4,096: dictionary + ids | 4,096: learned runs | of them a whole training workflow | planted pairs found | exactly |
|---:|---:|---:|---:|---:|---:|---:|
| 2 | 20,542 | 20,539 | 148 | 0 | 68 | 68 |
| 3 | 19,669 | 19,668 | 308 | 14 | 83 | 68 |
| 4 | 17,731 | 18,066 | 492 | 67 | 96 | 57 |
| 6 | 15,739 | **17,265** | 943 | 302 | 105 | 57 |
| 8 | 14,877 | 17,490 | 1,382 | 679 | 107 | 53 |
| 12 | **14,490** | 19,245 | 2,169 | 1,409 | 108 | 52 |
| none | 14,493 | 21,012 | 2,742 | 1,975 | 108 | 52 |

* **At 4,096 a limit of 6 costs 18% fewer bytes than none**, with a
  dictionary less than half the size and 302 whole workflows learned by
  heart where there were 1,975. It finds 105 of the 108 planted pairs, not
  108, and 57 exactly, not 52.
* **At 512 the limit does nothing useful.** 12 wins over none by three
  bytes. The size is the limit there.
* **The smaller vocabulary is still the cheaper one**, 14,490 bytes
  against 17,265.
* **The choice depends on how much is sent.** On the test events the limit
  of 6 takes 4,683 tokens where none takes 3,078, 52% more. A dictionary
  that is sent once and used for much more than 20,000 events would favour
  longer runs. At the small size the same rule chose 2, for the opposite
  reason.
* **It does not mend the ranking.** With the limit 4 of the 100 most used
  runs are planted ones, and none of the first 10.

For these reasons `kute train` has no default limit for grouped records.

## The order of the list

`kute discover` lists by support times cohesion. That fills the top with
versions of one habit, `running running`, `running running running`, each
counted as if the others were not there. `--rank-on` takes validation
events and asks what each run saves there **beyond those before it**, in
bits, after paying once for its dictionary entry. A run or a symbol seen
`c` times in training costs `log2(N / (c + 1))`; nothing is tuned. A run has
to be used in two validation workflows. Runs that save nothing more follow
in the old order.

`ranking.py` lists the same training events in four orders. The first 100
of each, on four corpora of 200,000 training events:

| seed | order | exactly planted | hold a planted one | different planted ones held | test events inside a run |
|---:|---|---:|---:|---:|---:|
| 1 | counter | 11 | 33 | 11 of 108 | 0.779 |
| 1 | counter, 2 and 3 only | 19 | 35 | 19 of 108 | 0.828 |
| 1 | evidence | 10 | 31 | 11 of 108 | 0.808 |
| 1 | **savings** | 22 | 43 | 39 of 108 | 0.858 |
| 2 | counter | 11 | 33 | 11 of 110 | 0.778 |
| 2 | counter, 2 and 3 only | 19 | 35 | 19 of 110 | 0.828 |
| 2 | evidence | 10 | 32 | 12 of 110 | 0.799 |
| 2 | **savings** | 21 | 51 | 43 of 110 | 0.846 |
| 3 | counter | 11 | 33 | 11 of 110 | 0.774 |
| 3 | counter, 2 and 3 only | 19 | 35 | 19 of 110 | 0.829 |
| 3 | evidence | 10 | 31 | 11 of 110 | 0.806 |
| 3 | **savings** | 22 | 50 | 42 of 110 | 0.875 |
| 4 | counter | 11 | 33 | 11 of 109 | 0.785 |
| 4 | counter, 2 and 3 only | 18 | 35 | 18 of 109 | 0.837 |
| 4 | evidence | 10 | 31 | 11 of 109 | 0.806 |
| 4 | **savings** | 26 | 52 | 46 of 109 | 0.862 |

Seed 1 was used to choose the rule. Seeds 2, 3 and 4 were made after it was
fixed.

* **The first 100 hold about four times as many different planted patterns**
  as the old order or the plain counter, 42 to 46 of about 110 on the new
  seeds, more than twice as many as the counter told the lengths, and cover more of the test events. More of them are exactly a
  planted pattern than in any other order, also when the counter is told
  that the planted ones are 2 or 3 long.
* **The first 10 are no better at naming.** At most one is a planted
  pattern exactly, and one or two hold one. They are the ordinary ways a
  workflow ends, `running running running succeeded`, which save most
  because they happen most. They cover 41 to 42% of the test events where
  the others cover 36 to 40%.
* **On the small corpus it is a draw.** With 150 validation workflows only
  about 30 runs earn their entry. In the first 100, 10 to 15 are exactly
  planted; the counter told the lengths has 17 to 19 and covers a little
  more on all four seeds. See `report-ranking-small.json`.
* **What saves is not what matters.** A rare failure saves little and comes
  late. All planted patterns are still somewhere in the list, and the
  counter still finds each one exactly, which this list does not: a pattern
  that only ever occurs inside a longer one is listed as the longer one.
* The four seeds share one generator and its eleven motifs. This says the
  result is not luck, not that it holds for real events.

Before this rule, on seed 1 only, these were tried: the number of workflows
instead of the number of occurrences, bytes with ids of one or two bytes, and bits with fixed costs for a token and an entry, each both
alone and beyond those before. Ranking each run alone was no better than
the counter at naming. The two others that count beyond those before held
more planted patterns in the first 100 (51) with fewer exact ones (0 and
14) and less of the test events (0.77 and 0.81).

    python -X utf8 examples/ui-events/ranking.py --size full \
        --kute target/release/kute --glyphs ../spacechild-glyphs --work WORK_DIR

## A change in timing, in rate or in order

`kute events compare` asks three questions about new events: has the order
changed, the time each step takes, the rate at which workflows start?
`timing.py` changes exactly one of them in windows of 150 workflows and
counts which question says so. The reference is another corpus, 200 times
as long; duration bins are fitted on it. One false alarm in a hundred is
asked for. The plain rival uses no KUTE: the share of failures, the median
wait and the starts per hour, judged against the same stretches of the
reference.

Windows called changed, on seeds 5 to 8:

| what was changed | windows | order | timing | rate | plain: failures | plain: median wait | plain: starts |
|---|---:|---:|---:|---:|---:|---:|---:|
| unchanged | 797 | 6 | 2 | 14 | 9 | 8 | 11 |
| stored in another order | 797 | 6 | 2 | 14 | 9 | 8 | 11 |
| every wait × 1.1 | 400 | 1 | 19 | 9 | 6 | 15 | 7 |
| every wait × 1.25 | 400 | 1 | 296 | 9 | 6 | 107 | 7 |
| every wait × 1.5 | 400 | 1 | 400 | 9 | 6 | 321 | 7 |
| every wait × 2 | 400 | 1 | 400 | 9 | 6 | 395 | 7 |
| starts × 1.1 | 400 | 1 | 1 | 11 | 6 | 3 | 13 |
| starts × 1.25 | 400 | 1 | 1 | 31 | 6 | 3 | 34 |
| starts × 1.5 | 400 | 1 | 1 | 137 | 6 | 3 | 154 |
| starts × 2 | 400 | 1 | 1 | 358 | 6 | 3 | 360 |
| more retries, share 0.05 | 400 | 2 | 2 | 9 | 14 | 3 | 7 |
| more retries, share 0.1 | 400 | 2 | 2 | 9 | 37 | 2 | 7 |
| more retries, share 0.2 | 400 | 16 | 1 | 9 | 215 | 4 | 7 |
| more retries, share 0.4 | 400 | 291 | 0 | 9 | 399 | 8 | 7 |
| two events swapped, share 0.05 | 400 | 393 | 1 | 9 | 6 | 3 | 7 |
| two events swapped, share 0.1 | 400 | 400 | 1 | 9 | 6 | 3 | 7 |
| two events swapped, share 0.2 | 400 | 400 | 1 | 9 | 6 | 3 | 7 |
| two events swapped, share 0.4 | 400 | 400 | 0 | 9 | 6 | 3 | 7 |

* **False alarms are about as rare as asked for.** Eight are expected for
  each question on the 797 unchanged windows; there were 6, 2 and 14. The
  rate has more than it should, which may be chance. With three questions,
  one window in 36 has an alarm of some kind.
* **Each question answers for itself.** Slower steps move only timing, more
  starts only the rate, and other orders only the order: the other two stay
  where they were.
* **Timing is the clearest gain.** Steps a quarter slower are noticed in 296
  of 400 windows, where the median wait notices 107, because each step is
  compared with itself. A tenth slower is mostly missed.
* **The rate is no better than counting starts**, and both need about twice
  as many starts to be fairly sure (358 and 360 of 400). Work comes in bursts.
* **More of something ordinary is mostly missed.** With a fifth of the
  workflows replaced by ones with a retry, the order question says so in 16 windows of 400;
  the share of failures says so in 215. It spreads its attention over every
  step, and someone who knows what to count should count it. A step that
  never happened before is found at once, and the count of failures cannot
  see it.
* **Storing the lines in another order changes nothing.** Every answer was
  the same to the last digit.

**This is the second version.** The first drew single workflows at random to
learn what is usual. On seeds 1 to 4, with windows of 300, the order question
gave 17 false alarms in 398 windows, because workflows of one session
resemble each other, and the rate missed half of the windows that were twice
as fast, because one very slow stretch hid them
(`report-timing-first-version.json`). The present one was settled before
seeds 5 to 8 were made. The windows changed from 300 to 150 with it, because
an answer about the rate needs 199 stretches. So the two tables cannot be
compared line by line.

All of it is made-up data from one generator, whose habits do not drift.
Real streams change slowly all the time, and will give more alarms.

    python -X utf8 examples/ui-events/timing.py \
        --kute target/release/kute --glyphs ../spacechild-glyphs --work WORK_DIR

## Run it

    git worktree add --detach ../kute-base 55534fe4eb9c9fe3364a77c8a9ea2025fb48c23f
    (cd ../kute-base && cargo build --release --locked -p kute-cli)
    cargo build --release --locked -p kute-cli
    cargo build --release --locked -p kute-engine --example grouped_records
    git clone https://github.com/spacechild-labs/spacechild-glyphs ../spacechild-glyphs
    git -C ../spacechild-glyphs checkout 3f10768ee1916f6a1310742cc8848deb3f790839
    python -X utf8 examples/ui-events/grouped.py --size full \
        --baseline-kute ../kute-base/target/release/kute --baseline-source ../kute-base \
        --kute target/release/kute --example target/release/examples/grouped_records \
        --glyphs ../spacechild-glyphs --work WORK_DIR

About half a minute for `--size small` and four and a half minutes for
`full`. The
rules of the reader are in `docs/grouped.md`.
