# Grouped event records

The `jsonl-events` adapter reads a file of events as one long sequence.
When a file holds several workflows, interleaved or one after another, a
learned run of events can start in one workflow and end in the next.
`kute events group` reads the same file as one record per workflow.

    kute events group builds.jsonl --output grouped.jsonl \
        --symbol-field event --group-field session --group-field workflow \
        --sequence-field seq --sequence-start 0 \
        --time-field ms --time-unit ms \
        --closing-symbol ready --closing-symbol failed

Stability: **experimental**. The command, its output and the library
(`kute_adapters::grouped`) may change. It is opt-in: `kute train`,
`encode`, `discover` and every file format read and write what they did
before. **`kute train` does not take grouped records yet.** From the
library, give each slice to `Engine::train` as a document of its own;
`crates/kute/examples/grouped_records.rs` does that.

## An example

Two preview builds, six events in the order they were written:

| line | workflow | seq | ms | event |
|---:|---|---:|---:|---|
| 1 | A | 0 | 0 | queued |
| 2 | B | 0 | 1 | queued |
| 3 | A | 1 | 10 | building |
| 4 | B | 1 | 11 | building |
| 5 | B | 2 | 31 | failed |
| 6 | A | 2 | 90 | ready |

come out as two lines:

```json
{"closed":true,"deltas":[0,10,80],"lines":[1,3,6],"record":{"session":"s","workflow":"A"},"sequence":[0,1,2],"slice":0,"symbols":["queued","building","ready"],"times":[0,10,90]}
{"closed":true,"deltas":[0,10,20],"lines":[2,4,5],"record":{"session":"s","workflow":"B"},"sequence":[0,1,2],"slice":0,"symbols":["queued","building","failed"],"times":[1,11,31]}
```

`lines` leads every event back to where it stood in the file.

## The rules

* **Membership.** All group fields together name a record. A workflow `A`
  in two sessions is two records. Values are compared as JSON values: the
  number 1 and the string `"1"` differ. (`kute discover --group-field`
  takes one field and treats those two as the same.)
* **Order.** The sequence field decides. The lines of the file may be
  stored in any order. Without a sequence field the order is that of the
  lines.
* **Time.** Kept as read. `deltas` are worked out inside a slice, and the
  first one is 0. Times are checked against the order and never used to
  make it: a step back is refused.
* **Gaps.** A jump in the sequence numbers ends the slice. The next slice
  has `gap_before` with the first and last missing number, and its first
  delta is 0, because the time across a gap is not the time between two
  neighbours. The times themselves are still there. With
  `--sequence-start`, a record whose beginning is missing says so too.

## Records that are not complete

| what | what happens |
|---|---|
| numbers missing in the middle | kept; marked, and cut into two slices |
| numbers missing at the start | kept; marked when `--sequence-start` is given, otherwise it cannot be noticed |
| no closing event | refused when closing names are given; with `--allow-open` kept and marked `"closed": false` |
| no closing names given | kept; `closed` is left out, because nobody can tell |
| no sequence field | kept; missing events cannot be noticed |

## What is refused

A repeated sequence number, a missing field, a step back in time, an
event after a closing one, a line that is not a JSON object, a key given
twice on one line. `--allow-open` does not change any of these. All
problems are counted, the first eight are named with their line, and
nothing is written.

A limit that is reached is an error, never a record cut short: open
records at once (`--max-open-records`, 1,048,576), bytes held
(`--max-bytes`, 1 GiB, counting names, keys and 24 bytes an event), and
1 MiB a line. The whole input is held in memory. Without closing names
every record counts as open until the end.

## What is not kept

Only the selected fields. Anything else on a line cannot be had back from
this output; `kute events pack` keeps whole records.

## What it changes

Measured on made-up interface events, beside the published baseline:
`examples/ui-events/GROUPED.md`.
