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
  list. The plain counter still finds all 108 exactly. That is KUT-05.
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
