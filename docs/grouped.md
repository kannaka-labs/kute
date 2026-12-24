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
(`kute_adapters::grouped`) may change. It is opt-in: without a grouped
schema, `kute train`, `encode`, `discover` and `live` do what they did
before, and no file format has changed.

## Learning and encoding with it

What the options above say can be kept in a file and given to the other
commands, so that all of them keep the same edges:

    kute events group builds.jsonl ... --output grouped.jsonl --write-schema builds.json
    kute train --input builds.jsonl --grouped-schema builds.json \
        --id example:builds --vocab-size 512 --max-token-length 8 --output builds.kvf
    kute events encode --vocab builds.kvf --input builds.jsonl
    kute discover --input builds.jsonl --grouped-schema builds.json
    kute live builds.jsonl --grouped-schema builds.json --pane 60000

The file holds the same names as the options:

```json
{"symbol_field":"event","group_fields":["session","workflow"],"sequence_field":"seq","sequence_start":0,
 "time_field":"ms","time_unit":"milliseconds","closing_symbols":["ready","failed"]}
```

* **`train`** counts inside a slice and nowhere else. The schema is stored
  in the vocabulary (adapter `grouped-events`), so encoding reads events
  the same way without being told. KUTE 0.10 and earlier do not know that
  adapter and refuse to encode with such a vocabulary. Several files are
  several inputs: a workflow spread over two of them is a record in each.
  `--stream-bytes` is refused, because a piece could end inside a workflow.
* **`--max-token-length` matters here.** Records are short, and with a
  large vocabulary the learner joins whole ones until each is a single
  token that is of no use for any other. `examples/ui-events/GROUPED.md`
  shows by how much and how a limit can be chosen.
* **`events encode`** gives one line per slice, and for each token the
  events it stands for and the lines they came from. Each slice is decoded
  again and compared. It is for looking at; it is not a container.
* **`encode`**, `peer send`, `shadow` and the MCP server make one token
  sequence for one input. With such a vocabulary they take an input that
  holds one slice and refuse any other, because joining slices would let a
  token span two. From the library, `Engine::encode_records` gives one
  sequence per slice.
* **`discover`** takes one file, holds out whole records, and leads every
  example back to its lines (`events.example_lines`). With `--rank-on FILE`
  or `--rank-fraction 0.1` it lists first what saves the most on other
  workflows; `examples/ui-events/GROUPED.md` has what that is worth.
* **`live`** takes events as they come and keeps no records, so it cannot
  refuse what `events group` refuses. A sequence ends at a closing event,
  at a missing number, and at a number that is not above the last one,
  and the summary counts the last two (`gap_ended`, `disorder_ended`). An
  event that is dropped for being late leaves a gap like any other. It
  knows a record by a 64-bit hash of its key; two records with one hash
  would be taken for one.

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

## How long steps take, and whether that changed

    kute events bins --input before.jsonl --grouped-schema builds.json --output bins.json
    kute events compare --reference before.jsonl --input today.jsonl \
        --grouped-schema builds.json --duration-bins bins.json

* **`bins`** sorts the durations of each step, from one event to the next,
  into bins that hold about as many each (`--bins`, 4). Fit them on
  training data; nothing that uses the file changes it. It records the
  unit, the edges, how often each step was seen and how many were left out
  for being rare (`--min-count`, 20). Time over missing events is not a
  step.
* **`events group --duration-bins bins.json`** adds the bin of every event
  beside its `deltas`, which stay as they were. Training still sees event
  names and nothing else.
* **`compare`** answers three questions for each input, apart from each
  other: `order` (which event follows which, and which begin and end a
  record), `timing` (how long each step took) and `rate` (how fast records
  start). Each has `changed`, a `p_value` and, for the first two, the steps
  that differ most.

What is usual is learned from the reference, cut into stretches with as many
records as the input. `changed` is `true` when the input differs more than
all but `--alpha` (0.01) of them, for each question by itself. So the
reference has to be long: at 0.01 it needs 99 times the records of the
input, and 199 times for the rate. With less, `changed` is `null`: there is
no answer. Give a greater `--alpha`, or a shorter input.

It says that something differs, not that it matters or why. Slow drift that
is normal for a stream is reported as well. Steps the bins do not have are
counted (`new_steps_without_bins`) and are the business of `order`. Without
a time field only `order` is answered, and the stretches follow the order of
the file. How often it is right and wrong: `examples/ui-events/GROUPED.md`.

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
