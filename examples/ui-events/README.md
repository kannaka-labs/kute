# Interface events

KUTE given four real jobs on a stream of interface events: pack them,
name the patterns that recur, say what comes next and notice when
behaviour changes, and keep a vocabulary stable while it grows. This is
not a pass or fail trial. Each job says what KUTE does well today, where
it loses, and what the next step is. Every baseline is reported, the
ones that beat KUTE included.

    python -X utf8 examples/ui-events/ui_events.py --kute path/to/kute \
        --glyphs path/to/spacechild-glyphs --work WORK_DIR --size small
    python -X utf8 examples/ui-events/readme.py WORK_DIR/report-small.json

This page itself was made with
`readme.py report-full-kute-0.10.0.json --others other-runs-kute-0.10.0.json --note "..."`.
One script runs everything, from the seed to the tables. `--size small`
is the quick setting (a minute or two; `report-small-kute-0.10.0.json`).
`--size full` is the run this page was written from
(`report-full-kute-0.10.0.json`, 839 seconds, 2,601 `kute` commands);
add `--seed N` for another draw, `--report FILE` to choose where the
report goes. Every figure on this page, and each line under Wins and
Losses, comes from that report through `readme.py`. Python 3.10 or later
and Node 22.18 or later. `zstandard`, `cbor2` and `msgpack` are used
when installed; rows that need a missing one are left out. Brotli comes
from Node, gzip and xz from Python. `--glyphs` is a checkout of the
Space Child Glyphs repository with its `events/` folder: the event
format and the seeded generator live there. `WORK_DIR` must be outside
any git repository, and the script refuses otherwise: two throwaway
signing keys are made in it, and deleted whether the run ends well or
not.

## The events

An event says that a thing in an interface changed state: the thing is
a sigil such as `sc.sigil.development`, the state is one of nine
(idle, pending, running, paused, blocked, succeeded, failed,
unavailable, unknown), and an action glyph such as `sc.glyph.run` may
have caused it. A record also carries a session, a workflow, a time in
milliseconds and a few optional fields (agent, progress, attempt, queue,
reason). Its **symbol** is the thing, the state and the action in one
name, for example `sc.sigil.development.state.pending.by.run`. The
symbol is not the record: it drops everything else.

**The events are made up.** A seeded generator writes them and writes
down the truth beside them: which of twelve named motifs it planted in
which workflow, and the line at which behaviour changes in the drift
stream. No person and no application was observed.

| stream | events | bytes | sha256 matches the generator's lock file |
|---|---:|---:|---|
| train | 200,040 | 25,748,882 | yes |
| validation | 20,019 | 2,558,166 | yes |
| test | 20,018 | 2,559,630 | yes |
| drift | 40,005 | 5,145,375 | yes |

Seed 1, size `full`, kute 0.10.0. The training stream has 120 different symbols;
the format allows 156.

## Standing caveats

* **Made-up data, and tidy.** Ten fixed workflow patterns with evenly
  drawn waits. Real interface traffic is messier, so the scores for
  naming and predicting flatter every method here, KUTE and baselines
  alike. The planted motifs are two or three events long, which a plain
  count of short runs finds as well as anything.
* **KUTE ids are not a language model's prompt tokens.** Nothing here
  makes a model's input shorter or cheaper.
* **This page is one seed.** The section on other seeds and the quick size says which results held on other draws and which did not.
  Sizes repeat exactly. Times do not, and every `kute` time includes
  starting a process, which costs far more than the work for a small
  message. The run this page is from shared its machine with other heavy work, so its times are on the slow side; the quick setting took 55 to 132 seconds across four runs.
* **Token sizes are for names seen in training.** A name the vocabulary
  lacks is carried as text (`--unknown escape`); in this run 0 test
  events needed that. Fixed codes cover all 156 symbols the format allows.
* **"ids alone" is not a file.** Those rows are a token container with
  its header taken off by the script. No `kute` command writes or reads
  that form, and it has no vocabulary check, no count and no checksum.
  It shows what a stream mode could reach; it is not counted as a win.
* **Settings were not tuned.** Where a command has settings, one was
  chosen before the result was seen and it is named beside the figure.
  In two places (`kute discover --top`, `kute live --max-patterns`) the
  first setting cut its list short and a second was tried; both are
  reported.
* **An earlier result still stands:** on agent messages (`examples/queensync`)
  a general compressor was smaller than KUTE's containers. The first
  table below says where that holds here and where it does not.

## Where KUTE is today, job by job

| job | does well | loses | next step |
|---|---|---|---|
| 1. Pack | whole streams of complete records, exactly, in one file with no setup: 111,053 bytes for 20,018 events, 27% to 48% smaller than the same JSON with gzip, zstd, brotli, xz; level with the best of JSON, CBOR or MessagePack under a general compressor (0.1% larger than MessagePack, renamed + xz -9e) | a hand-written coding that knows the format, with a general compressor and no shared context, is smaller (plain columns, format tables, xz -9e a column: 89,485; the container is 24% larger); small messages: 1,208 bytes for one event that is 127 bytes of JSON; short streams | a stream mode (header once, then small frames); time and id columns coded as differences |
| 2. Name | the planted workflows turn up as tokens (77 of 108 pairs at 512, 108 at 4096); `kute discover` lists 108 of 108, more than a plain count of as many runs (93) | trained tokens run across workflow boundaries (11 of 392 runs at 512, 1982 of 3976 at 4096); discover lists the motifs among 2,345 runs and does not rank them first; a count of 2 and 3 event runs finds 108 | one record per workflow in `kute train`; a ranking that puts closed, named patterns first |
| 3. Predict and drift | well calibrated odds on held-out workflows; in this run new names were flagged in 4 of 4 windows after the change and the new order alone in 4 of 4, with 0 of 4 before | top-1 equal to a small table, not better; a change in rates alone and a change in timing are not flagged by surprise; the order change needs traffic to show; KUTE gives numbers, the verdict is the script's | a cut by time or by file, and a command that compares two periods |
| 4. Stable vocabulary | ids never move, growth is append-only, signatures hold, 16 of 19 chosen bad inputs refused; the compressed token container and the events container caught every damaged byte tried | the plain token container has no checksum; the header that names the vocabulary is not protected; `kute decode` has no size limit unless asked; runs added later are mostly unused (1 of 144 places) | a checksum and a default limit; let added runs take part in encoding |

The figures behind each cell follow. The lists of wins and losses at the
end are worked out from the report by `readme.py`, one comparison each.

## Job 1: pack

Input: `test.jsonl`, cut in time order as the events would arrive, into
100 messages of 1 event, 100 messages of 10 events, 50 messages of 100 events, and the whole stream as one message.
Every method gets the same events. Figures are mean bytes per message.

Three things are kept apart on purpose:

* **Renaming.** "Renamed" rows first rewrite each record with fixed
  tables from the format: one-letter keys, ids as numbers, and thing,
  state and action as one number out of 156. Nothing is learned; the
  step is exact both ways and was checked on every test event. What a
  renamed row saves over its plain row is the saving from canonical
  names, and has nothing to do with KUTE.
* **Knowing the format.** The "plain coding" and "plain columns" rows
  go one step further than renaming: a flags byte, numbers of variable
  length, and time stored as the difference from the event before. They
  are what a programmer who knows this format would write in an
  afternoon. With "format tables" they use only the format's own fixed
  tables, so they need no shared context; with "tables from training"
  the numbering is learned and counts as context.
* **Shared context.** A method that needs something both sides already
  hold (a trained dictionary, a vocabulary, a learned numbering) has
  that something's size in the second column. "Cold" is the message
  plus that column; "cached" is the message alone. The break-even
  column is how many events it takes, in 10-event messages, for the
  saving over the smallest method that needs nothing to pay for sending
  the context once; "never" means it is not smaller. The fixed tables
  of the format are counted as part of the format, not as context.

### Complete records

| carried as | shared context, bytes | 1 event | 10 events | 100 events | whole stream (20,018 events) | events to pay back the context (10-event messages) | whole stream, ms |
|---|---:|---:|---:|---:|---:|---:|---:|
| plain coding, tables from training + zstd -19 with a trained dictionary | 20,958 | 25.4 | 92.9 | 617.1 | 109,506 | 35,949 |  |
| plain coding, format tables + zstd -19 with a trained dictionary | 16,384 | 25.5 | 95.1 | 632.7 | 111,674 | 44,522 |  |
| plain coding, tables from training + zstd -19 | 4,574 | 21.4 | 98.2 | 639.8 | 109,277 | 86,302 | 125 |
| plain coding, format tables + zstd -19 | none | 21.5 | 98.8 | 652.2 | 111,508 |  | 131 |
| plain coding, tables from training + gzip -9 | 4,574 | 32.4 | 103.0 | 659.4 | 116,769 | never | 16 |
| plain coding, format tables + gzip -9 | none | 32.5 | 103.5 | 672.8 | 117,266 |  | 16 |
| plain coding, tables from training + brotli -q 11 | 4,574 | 16.4 | 104.9 | 596.9 | 95,653 | never | 991 |
| plain coding, tables from training | 4,574 | 12.4 | 106.4 | 1,043.9 | 208,334 | never |  |
| plain coding, format tables | none | 12.5 | 107.2 | 1,052.3 | 209,994 |  |  |
| plain coding, format tables + brotli -q 11 | none | 16.5 | 107.6 | 614.4 | 97,442 |  | 1,422 |
| MessagePack, renamed + zstd -19 with a trained dictionary | 16,384 | 37.6 | 111.9 | 731.2 | 127,534 | never |  |
| JSON, renamed + zstd -19 with a trained dictionary | 16,384 | 42.0 | 113.4 | 762.6 | 131,400 | never |  |
| CBOR, renamed + zstd -19 with a trained dictionary | 16,384 | 37.0 | 113.4 | 749.8 | 131,308 | never |  |
| plain columns, format tables, zstd -19 a column | none | 22.4 | 116.0 | 674.5 | 95,011 |  | 290 |
| plain columns, format tables, xz -9e a column | none | 22.4 | 116.4 | 854.6 | 89,485 |  | 530 |
| MessagePack, renamed + zstd -19 | none | 34.4 | 138.9 | 758.9 | 126,531 |  | 338 |
| JSON + zstd -19 with a trained dictionary | 16,384 | 45.2 | 139.2 | 953.7 | 162,877 | never |  |
| CBOR, renamed + brotli -q 11 | none | 30.4 | 139.8 | 754.1 | 124,270 |  | 1,973 |
| MessagePack, renamed + brotli -q 11 | none | 29.4 | 140.3 | 726.2 | 119,305 |  | 1,496 |
| CBOR, renamed + zstd -19 | none | 35.4 | 142.1 | 786.4 | 130,632 |  | 634 |
| JSON, renamed + brotli -q 11 | none | 54.5 | 143.4 | 766.7 | 124,195 |  | 2,427 |
| plain coding, tables from training + xz -9e | 4,574 | 69.7 | 144.6 | 649.8 | 89,272 | never | 114 |
| MessagePack + zstd -19 with a trained dictionary | 16,384 | 39.8 | 145.3 | 1,007.0 | 170,900 | never |  |
| CBOR + zstd -19 with a trained dictionary | 16,384 | 39.7 | 145.6 | 1,007.5 | 170,863 | never |  |
| plain coding, format tables + xz -9e | none | 70.0 | 145.8 | 660.9 | 91,212 |  | 107 |
| MessagePack, renamed + gzip -9 | none | 46.4 | 150.2 | 909.7 | 151,599 |  | 78 |
| CBOR, renamed + gzip -9 | none | 46.4 | 151.1 | 915.3 | 152,968 |  | 148 |
| JSON, renamed + zstd -19 | none | 56.6 | 154.4 | 803.4 | 129,550 |  | 1,718 |
| JSON, renamed + gzip -9 | none | 67.8 | 173.7 | 968.1 | 177,280 |  | 168 |
| MessagePack, renamed + xz -9e | none | 82.0 | 179.4 | 817.0 | 110,912 |  | 360 |
| CBOR, renamed + xz -9e | none | 84.2 | 183.4 | 843.3 | 115,480 |  | 469 |
| **split: KUTE token ids alone for the symbols + the other fields** | 4,595 | 77.6 | 189.3 | 928.5 | 141,270 | never |  |
| **split: fixed 1-byte codes for the symbols + the other fields** | none | 77.6 | 191.1 | 942.0 | 137,679 |  |  |
| JSON, renamed + xz -9e | none | 108.6 | 214.0 | 906.1 | 121,576 |  | 2,174 |
| JSON + brotli -q 11 | none | 101.1 | 237.1 | 1,069.0 | 152,928 |  | 7,054 |
| MessagePack, renamed | none | 25.4 | 254.0 | 2,539.5 | 507,681 |  |  |
| CBOR + brotli -q 11 | none | 94.4 | 260.9 | 1,181.9 | 160,717 |  | 6,750 |
| CBOR, renamed | none | 26.4 | 264.4 | 2,647.5 | 529,891 |  |  |
| MessagePack + brotli -q 11 | none | 97.3 | 264.9 | 1,200.7 | 160,980 |  | 7,134 |
| JSON + zstd -19 | none | 112.5 | 279.5 | 1,200.1 | 160,120 |  | 6,621 |
| CBOR + zstd -19 | none | 100.8 | 292.0 | 1,320.1 | 165,925 |  | 3,325 |
| JSON + gzip -9 | none | 123.5 | 294.9 | 1,344.4 | 211,710 |  | 138 |
| MessagePack + zstd -19 | none | 107.4 | 300.9 | 1,329.5 | 165,954 |  | 3,204 |
| CBOR + gzip -9 | none | 114.0 | 314.8 | 1,441.9 | 202,503 |  | 120 |
| MessagePack + gzip -9 | none | 118.6 | 320.7 | 1,450.5 | 202,505 |  | 195 |
| CBOR + xz -9e | none | 156.9 | 336.6 | 1,327.6 | 152,488 |  | 3,108 |
| JSON + xz -9e | none | 175.2 | 341.8 | 1,235.9 | 152,508 |  | 9,291 |
| MessagePack + xz -9e | none | 159.3 | 343.4 | 1,339.0 | 152,736 |  | 4,158 |
| **split: KUTE token container for the symbols + the other fields** | 4,595 | 306.6 | 418.3 | 1,158.5 | 141,503 | never |  |
| JSON, renamed | none | 50.7 | 507.1 | 5,074.5 | 1,014,430 |  |  |
| CBOR | none | 99.7 | 1,006.6 | 10,058.8 | 2,012,401 |  |  |
| MessagePack | none | 99.7 | 1,006.6 | 10,058.8 | 2,012,401 |  |  |
| **KUTE events container (zstd columns) on the renamed form** | none | 1,024.8 | 1,256.8 | 2,006.0 | 95,769 |  |  |
| JSON | none | 126.9 | 1,278.9 | 12,791.1 | 2,559,630 |  |  |
| **KUTE events container (zlib columns)** | none | 1,194.5 | 1,593.8 | 2,552.1 | 122,726 |  | 1,001 |
| **KUTE events container (zstd columns)** | none | 1,208.2 | 1,605.5 | 2,547.7 | 111,053 |  | 3,323 |

Settings:

* **gzip**: Python gzip, level 9, mtime 0
* **zstd**: python-zstandard 0.25.0, level 19
* **zstd dictionary**: 16384 bytes asked, trained on 4000 ten-event messages from train.jsonl, one per form; one setting tried
* **brotli**: Node zlib, quality 11, window 22 bits
* **xz**: Python lzma, preset 9 with the extreme flag, the .xz container; the dictionary is cut to the input's size, which changes no output size
* **no frame header**: symbols table only: Zstandard without magic number, content size or checksum, and deflate without the gzip wrapper. A general compressor with the same framing taken off as `ids alone` has
* **CBOR**: cbor2 defaults, one item per event
* **MessagePack**: msgpack defaults, one item per event
* **renamed**: keys of one letter; session, workflow and agent as numbers; progress in hundredths; thing, state and act as one number from a fixed table of every symbol the format allows; reason as its place in the format's list. Exact both ways, checked on every test event.
* **plain coding, tables from training**: symbols and agents numbered by frequency in train.jsonl (that numbering is the shared context), a flags byte, the rest as variable-length numbers, time as the difference from the event before in the message. Exact both ways, checked on every test event.
* **plain coding, format tables**: the same coding with the symbol numbered from the renaming step's fixed table and the agent by its own number: nothing learned, so no shared context. Exact both ways, checked on every test event.
* **plain columns, format tables**: the same numbers, one column per field, each column compressed by itself when that is smaller, a length before each. A hand-written column store of about fifty lines, with no shared context. Exact both ways, checked on every test event.
* **KUTE events container**: kute events pack --symbol-field state --time-field t --group-field workflow; one setting tried
* **KUTE tokens**: kute encode --unknown escape, the symbol stream only; ids alone is the container without its header
* **split**: symbols as KUTE tokens (vocabulary 1024, time order) or as fixed codes, beside the other fields as canonical JSON with zstd -19

The events container is the one KUTE artifact here that holds whole
records. "split" rows are not a KUTE feature: the script puts the
symbols in a token container (or in fixed one-byte codes) and the other
fields beside them, to see what tokens would add; the whole-stream split
was rebuilt into the original lines (exact).
Peak memory of `kute events pack` on the whole test stream: 32.1 MB.
The whole-stream time of a `kute` row is one command run alone; the
small messages were packed eight at a time.

### How the result moves with the size of the stream

The same comparison on the first N events of the test stream, and on the training stream as one larger rung (the slowest rivals left out there).
Bytes for the whole of each stream:

| carried as | 100 events | 300 events | 1,000 events | 3,000 events | 10,000 events | 20,018 events | 200,040 events (train) |
|---|---:|---:|---:|---:|---:|---:|---:|
| plain columns, format tables, xz -9e a column | 812 | 1,938 | 5,317 | 14,724 | 46,073 | 89,485 | 853,475 |
| plain coding, format tables + xz -9e | 628 | 1,604 | 4,860 | 14,004 | 45,420 | 91,212 | 911,332 |
| plain columns, format tables, zstd -19 a column | 613 | 1,629 | 4,974 | 14,544 | 47,885 | 95,011 | 948,941 |
| **KUTE events container (zstd columns) on the renamed form** | 1,954 | 3,025 | 6,637 | 16,133 | 49,298 | 95,769 | 932,197 |
| plain coding, format tables + brotli -q 11 | 594 | 1,573 | 5,017 | 14,714 | 48,576 | 97,442 | 979,026 |
| MessagePack, renamed + xz -9e | 792 | 2,024 | 6,104 | 17,376 | 55,988 | 110,912 | 1,102,340 |
| **KUTE events container (zstd columns)** | 2,473 | 3,691 | 7,701 | 18,852 | 57,243 | 111,053 | 1,072,322 |
| MessagePack, renamed + brotli -q 11 | 693 | 1,873 | 5,977 | 17,952 | 59,637 | 119,305 | 1,190,451 |
| JSON + xz -9e | 1,172 | 2,780 | 8,300 | 23,780 | 76,788 | 152,508 |  |
| JSON + brotli -q 11 | 1,009 | 2,552 | 7,955 | 23,124 | 76,584 | 152,928 |  |
| JSON + zstd -19 | 1,133 | 2,757 | 8,288 | 24,368 | 80,288 | 160,120 | 1,582,098 |
| JSON + gzip -9 | 1,244 | 3,310 | 10,601 | 31,687 | 105,632 | 211,710 | 2,115,524 |

The events container, against JSON + gzip -9: smaller from 1,000 events (larger at 300); against JSON + zstd -19: smaller from 1,000 events (larger at 300); against JSON + brotli -q 11: smaller from 1,000 events (larger at 300); against JSON + xz -9e: smaller from 1,000 events (larger at 300); against MessagePack, renamed + brotli -q 11: smaller from 10,000 events (larger at 3,000); against MessagePack, renamed + xz -9e: not smaller at any size up to 20,018 events; against plain coding, format tables + brotli -q 11: not smaller at any size up to 20,018 events. On the training stream (200,040 events) the container is 1,072,322 bytes: smaller than MessagePack, renamed + xz -9e (1,102,340), MessagePack, renamed + brotli -q 11 (1,190,451), JSON + zstd -19 (1,582,098), JSON + gzip -9 (2,115,524); larger than plain columns, format tables, xz -9e a column (853,475), plain coding, format tables + xz -9e (911,332), plain columns, format tables, zstd -19 a column (948,941), plain coding, format tables + brotli -q 11 (979,026).

### The symbol stream alone

This table is about names only. It is the like-for-like home of a
learned vocabulary, and it is **not** a way to carry records.

| carried as | shared context, bytes | 1 event | 10 events | 100 events | whole stream (20,018 events) | events to pay back the context (10-event messages) | whole stream, ms |
|---|---:|---:|---:|---:|---:|---:|---:|
| **KUTE tokens, vocabulary 1024 trained in time order: ids alone** | 4,595 | 1.0 | 8.2 | 81.1 | 16,202 | 25,961 |  |
| **KUTE tokens, vocabulary 1024 trained in workflow order: ids alone** | 5,235 | 1.0 | 8.6 | 84.6 | 16,985 | 38,212 |  |
| **KUTE tokens, vocabulary 256 trained in time order: ids alone** | 1,930 | 1.0 | 8.8 | 86.9 | 17,431 | 15,440 |  |
| **KUTE tokens, vocabulary 256 trained in workflow order: ids alone** | 1,999 | 1.0 | 8.9 | 87.4 | 17,586 | 18,010 |  |
| symbols as fixed 1-byte codes | none | 1.0 | 10.0 | 100.0 | 20,018 |  |  |
| symbols as fixed 1-byte codes + deflate -9, no frame header | none | 3.0 | 11.8 | 93.6 | 12,903 |  | 1 |
| symbols as fixed 1-byte codes + brotli -q 11 | none | 5.0 | 14.0 | 95.8 | 12,727 |  | 51 |
| symbols as fixed 1-byte codes + zstd -19, no frame header | none | 6.0 | 15.0 | 90.9 | 12,606 |  | 8 |
| symbols as fixed 1-byte codes + zstd -19 | none | 10.0 | 19.0 | 94.9 | 12,611 |  | 8 |
| symbols as fixed 1-byte codes + zstd -19 with a trained dictionary | 16,384 | 14.0 | 23.0 | 98.1 | 12,416 | never |  |
| symbols as fixed 1-byte codes + gzip -9 | none | 21.0 | 29.8 | 111.6 | 12,921 |  | 2 |
| symbols as text + zstd -19 with a trained dictionary | 771 | 23.3 | 44.3 | 213.0 | 30,943 | never |  |
| symbols as fixed 1-byte codes + xz -9e | none | 60.0 | 68.0 | 155.5 | 13,024 |  | 9 |
| symbols as text + brotli -q 11 | none | 34.2 | 78.5 | 270.3 | 21,907 |  | 3,120 |
| symbols as text + deflate -9, no frame header | none | 35.0 | 91.5 | 310.0 | 27,100 |  | 29 |
| symbols as text + zstd -19, no frame header | none | 38.5 | 95.7 | 304.4 | 21,757 |  | 989 |
| symbols as text + zstd -19 | none | 42.5 | 100.7 | 309.4 | 21,764 |  | 979 |
| symbols as text + gzip -9 | none | 53.0 | 109.5 | 328.0 | 27,118 |  | 35 |
| symbols as text + xz -9e | none | 90.6 | 159.0 | 383.8 | 19,984 |  | 830 |
| **KUTE tokens, vocabulary 1024 trained in time order: container** | 4,595 | 230.0 | 237.2 | 311.1 | 16,435 | never | 216 |
| **KUTE tokens, vocabulary 256 trained in time order: container** | 1,930 | 230.0 | 237.8 | 316.9 | 17,664 | never | 109 |
| **KUTE tokens, vocabulary 1024 trained in workflow order: container** | 5,235 | 234.0 | 241.7 | 318.6 | 17,222 | never | 202 |
| **KUTE tokens, vocabulary 256 trained in workflow order: container** | 1,999 | 234.0 | 242.0 | 321.4 | 17,823 | never | 173 |
| symbols as text | none | 33.5 | 336.0 | 3,350.1 | 673,774 |  |  |
| **KUTE tokens, vocabulary 256 trained in time order: container --compress** | 1,930 |  |  | 319.5 | 12,215 |  |  |
| **KUTE tokens, vocabulary 256 trained in workflow order: container --compress** | 1,999 |  |  | 332.2 | 12,458 |  |  |
| **KUTE tokens, vocabulary 160 trained in time order: container --compress** | 1,468 |  |  |  | 12,560 |  |  |
| **KUTE tokens, vocabulary 160 trained in workflow order: container --compress** | 1,489 |  |  |  | 12,819 |  |  |
| **KUTE tokens, vocabulary 4096 trained in time order: container --compress** | 14,267 |  |  |  | 14,133 |  |  |
| **KUTE tokens, vocabulary 4096 trained in time order: ids alone** | 14,267 |  |  |  | 14,852 |  |  |
| **KUTE tokens, vocabulary 1024 trained in time order: container --compress** | 4,595 |  |  | 357.6 | 14,932 |  |  |
| **KUTE tokens, vocabulary 4096 trained in time order: container** | 14,267 |  |  |  | 15,084 |  | 739 |
| **KUTE tokens, vocabulary 512 trained in time order: container --compress** | 2,835 |  |  |  | 15,275 |  |  |
| **KUTE tokens, vocabulary 1024 trained in workflow order: container --compress** | 5,235 |  |  | 369.5 | 15,462 |  |  |
| **KUTE tokens, vocabulary 4096 trained in workflow order: container --compress** | 15,343 |  |  |  | 15,470 |  |  |
| **KUTE tokens, vocabulary 512 trained in workflow order: container --compress** | 3,104 |  |  |  | 15,491 |  |  |
| **KUTE tokens, vocabulary 512 trained in time order: ids alone** | 2,835 |  |  |  | 16,814 |  |  |
| **KUTE tokens, vocabulary 4096 trained in workflow order: ids alone** | 15,343 |  |  |  | 16,833 |  |  |
| **KUTE tokens, vocabulary 512 trained in time order: container** | 2,835 |  |  |  | 17,047 |  | 130 |
| **KUTE tokens, vocabulary 4096 trained in workflow order: container** | 15,343 |  |  |  | 17,070 |  | 284 |
| **KUTE tokens, vocabulary 512 trained in workflow order: ids alone** | 3,104 |  |  |  | 17,196 |  |  |
| **KUTE tokens, vocabulary 512 trained in workflow order: container** | 3,104 |  |  |  | 17,433 |  | 165 |
| **KUTE tokens, vocabulary 160 trained in workflow order: ids alone** | 1,489 |  |  |  | 17,935 |  |  |
| **KUTE tokens, vocabulary 160 trained in time order: ids alone** | 1,468 |  |  |  | 17,962 |  |  |
| **KUTE tokens, vocabulary 160 trained in workflow order: container** | 1,489 |  |  |  | 18,172 |  | 156 |
| **KUTE tokens, vocabulary 160 trained in time order: container** | 1,468 |  |  |  | 18,195 |  | 106 |

"ids alone" is a token container without its header, which is what
would remain if both sides had agreed the vocabulary some other way. No
`kute` command writes or reads that form: the script subtracts the
header, and with it goes every check of job 4. The fair rivals for it
are the "no frame header" rows, a general compressor with its own
framing taken off in the same way.

What a stream mode could reach, on those terms (not counted as wins):

* Messages of 1 event: ids alone (vocabulary 256 trained in workflow order) are 1.0 bytes against 1.0 for symbols as fixed 1-byte codes (the same).
* Messages of 10 events: ids alone (vocabulary 1024 trained in time order) are 8.2 bytes against 10.0 for symbols as fixed 1-byte codes (18% smaller). The vocabulary (4,595 bytes) would be paid back after 25,961 events, counted against the smallest rival that keeps its frame.
* Messages of 100 events: ids alone (vocabulary 1024 trained in time order) are 81.1 bytes against 90.9 for symbols as fixed 1-byte codes + zstd -19, no frame header (11% smaller). The vocabulary (4,595 bytes) would be paid back after 33,298 events, counted against the smallest rival that keeps its frame.
* The whole stream in time order: ids alone (vocabulary 4096 trained in time order) are 14,852 bytes against 12,606 for symbols as fixed 1-byte codes + zstd -19, no frame header (18% larger).

The same whole stream with each workflow's events put together, which
is the order the "workflow order" vocabularies were trained in (the
receiver would need the times to restore the arrival order):

| carried as | bytes |
|---|---:|
| **KUTE tokens, vocabulary 4096 trained in workflow order: container --compress** | 4,554 |
| **KUTE tokens, vocabulary 1024 trained in workflow order: container --compress** | 5,112 |
| **KUTE tokens, vocabulary 4096 trained in workflow order: ids alone** | 5,318 |
| **KUTE tokens, vocabulary 256 trained in workflow order: container --compress** | 5,440 |
| **KUTE tokens, vocabulary 512 trained in workflow order: container --compress** | 5,722 |
| symbols as fixed 1-byte codes + brotli -q 11 | 5,932 |
| **KUTE tokens, vocabulary 160 trained in workflow order: container --compress** | 5,960 |
| symbols as fixed 1-byte codes + xz -9e | 5,968 |
| symbols as fixed 1-byte codes + zstd -19 | 5,988 |
| symbols as fixed 1-byte codes + gzip -9 | 6,379 |
| **KUTE tokens, vocabulary 1024 trained in workflow order: ids alone** | 6,585 |
| **KUTE tokens, vocabulary 512 trained in workflow order: ids alone** | 8,328 |
| **KUTE tokens, vocabulary 256 trained in workflow order: ids alone** | 10,796 |
| **KUTE tokens, vocabulary 160 trained in workflow order: ids alone** | 13,334 |
| symbols as fixed 1-byte codes | 20,018 |

### The vocabularies

| trained in | size asked | tokens | longest token, events | text file, bytes | compact file, bytes | train, s | peak memory, MB |
|---|---:|---:|---:|---:|---:|---:|---:|
| workflow | 160 | 160 | 7 | 18,494 | 1,489 | 1.158 | 29.8 |
| workflow | 256 | 256 | 11 | 41,923 | 1,999 | 1.146 | 29.7 |
| workflow | 512 | 512 | 14 | 110,937 | 3,104 | 1.372 | 29.8 |
| workflow | 1024 | 1,024 | 16 | 290,617 | 5,235 | 1.594 | 29.8 |
| workflow | 4096 | 4,096 | 27 | 1,746,059 | 15,343 | 2.251 | 29.8 |
| time | 160 | 160 | 4 | 16,890 | 1,468 | 1.247 | 29.8 |
| time | 256 | 256 | 5 | 34,135 | 1,930 | 1.161 | 29.8 |
| time | 512 | 512 | 7 | 81,472 | 2,835 | 1.554 | 29.9 |
| time | 1024 | 1,024 | 8 | 179,950 | 4,595 | 2.079 | 29.8 |
| time | 4096 | 4,096 | 10 | 822,863 | 14,267 | 1.724 | 29.9 |

The compact file is what "shared context" counts for a vocabulary.

### Exact records

The symbolic stream is not the record, so the record has to survive
somewhere. `kute events pack` then `kute events unpack`, and the
unpacked file compared byte for byte with the source:

| stream | events | source bytes | container bytes | byte for byte | gzip -9 of the source | zstd -19 of the source | pack, s | peak memory, MB |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| train | 200,040 | 25,748,882 | 1,072,322 | yes | 2,115,524 | 1,582,098 | 27.66 | 218.7 |
| validation | 20,019 | 2,558,166 | 110,897 | yes | 211,305 | 159,888 | 4.16 | 32.3 |
| test | 20,018 | 2,559,630 | 111,053 | yes | 211,710 | 160,120 | 3.15 | 32.1 |
| drift | 40,005 | 5,145,375 | 225,225 | yes | 430,632 | 324,470 | 5.28 | 56.7 |

The corpus is tidy, so the container was also given inputs that are
not. "Exact" is the unpacked bytes equal to the source; the header's
`byte_exact` flag is shown beside it because the two can disagree:

| input | result | header says byte exact | it says |
|---|---|---|---|
| a single event | exact | yes |  |
| an empty file | exact | yes |  |
| an empty line between two records | **WRONG FLAG: the header says byte exact, the bytes differ** | yes |  |
| a line of spaces between two records | values kept, bytes differ, and the header says so | no |  |
| no line break at the end | values kept, bytes differ, and the header says so | no |  |
| Windows line ends | values kept, bytes differ, and the header says so | no |  |
| keys not sorted, spaces after the commas | values kept, bytes differ, and the header says so | no |  |
| time going back | exact | yes |  |
| a negative time | exact | yes |  |
| time 2^63 - 1 | exact | yes |  |
| time 2^63 | refused at pack |  | invalid input: line 1: field "t" is not a whole number written as an integer; choose a finer time unit |
| a time with a fraction | refused at pack |  | invalid input: line 1: field "t" is not a whole number written as an integer; choose a finer time unit |
| a time written as text | refused at pack |  | invalid input: line 1: field "t" is not a whole number written as an integer; choose a finer time unit |
| an extra field with emoji, CJK and U+2028 | exact | yes |  |
| an extra field holding nested values | exact | yes |  |
| an extra field of 100,000 characters | exact | yes |  |
| a number written as 0.50 | values kept, bytes differ, and the header says so | no |  |
| the same key twice | refused at pack |  | invalid input: line 1: an object repeats the key "t" (the adapter option strict=false accepts it) |
| a byte order mark at the start | refused at pack |  | invalid input: line 1: expected value at line 1 column 1 |
| bytes that are not UTF-8 | refused at pack |  | invalid input: line 1: invalid unicode code point at line 1 column 131 |

## Job 2: name recurring patterns

The generator planted 11 named motifs in the training stream
(start 23,064, asked_queued 5,114, retry 4,938, dismissed 3,338, answered 2,366, pause_resume 2,013, came_back 1,762, cancelled 1,554, blocked_stopped 735, flap 186, lost 118); the script's own search
agrees with the generator's counts. A motif on a thing is a
"planted pair"; 108 pairs occur five times or more. Each learned run of two
or more events is put in one of four kinds:

* **is a planted motif**: exactly a motif's events;
* **contains a planted motif**: a longer run with a motif inside it;
* **other**: a run that really recurs inside single workflows but has
  no planted name (`running, running`, or `running, succeeded`);
* **false**: a run that never occurs inside one workflow. It joins the
  end of one workflow to the start of the next.

A pair counts as **found** when its motif is inside any listed run, so
a long list finds pairs easily; the two columns beside it say how much
of the list is a motif and nothing else, and how many of the first 108
runs a method lists are a planted pair exactly (its own order: use for
tokens, discover's order, count for the plain rows).

| method | runs listed | is a motif (share of runs) | contains a motif | other | false | planted pairs found | planted pairs exactly, in the first 108 listed | motifs missed |
|---|---:|---:|---:|---:|---:|---:|---:|---|
| sequence-bpe, workflow order, 160 | 40 | 2 (5%) | 11 | 27 | 0 | 10 of 108 | 2 of 108 | answered, asked_queued, blocked_stopped, came_back, cancelled, dismissed, flap, lost, pause_resume |
| sequence-bpe, workflow order, 256 | 136 | 18 (13%) | 61 | 56 | 1 | 31 of 108 | 15 of 108 | blocked_stopped, cancelled, flap, lost |
| sequence-bpe, workflow order, 512 | 392 | 37 (9%) | 250 | 94 | 11 | 77 of 108 | 7 of 108 | flap, lost |
| sequence-bpe, workflow order, 1024 | 904 | 48 (5%) | 650 | 112 | 94 | 97 of 108 | 1 of 108 | none |
| sequence-bpe, workflow order, 4096 | 3,976 | 61 (2%) | 1,765 | 168 | 1,982 | 108 of 108 | 0 of 108 | none |
| sequence-bpe, time order, 160 | 40 | 11 (28%) | 1 | 21 | 7 | 11 of 108 | 11 of 108 | answered, blocked_stopped, came_back, cancelled, dismissed, flap, lost, pause_resume, retry |
| sequence-bpe, time order, 256 | 136 | 21 (15%) | 20 | 57 | 38 | 21 of 108 | 21 of 108 | answered, blocked_stopped, came_back, cancelled, dismissed, flap, lost, pause_resume |
| sequence-bpe, time order, 512 | 392 | 26 (7%) | 51 | 102 | 213 | 27 of 108 | 21 of 108 | answered, blocked_stopped, came_back, cancelled, dismissed, flap, lost, pause_resume |
| sequence-bpe, time order, 1024 | 904 | 32 (4%) | 97 | 145 | 630 | 33 of 108 | 21 of 108 | blocked_stopped, came_back, dismissed, flap, lost, pause_resume |
| sequence-bpe, time order, 4096 | 3,976 | 40 (1%) | 267 | 259 | 3,410 | 44 of 108 | 22 of 108 | blocked_stopped, came_back, flap, lost, pause_resume |
| `kute discover`, by workflow | 2,345 | 50 (2%) | 1,970 | 325 | 0 | 108 of 108 | 11 of 108 | none |
| plain count, no KUTE: every run of 2 or 3 events seen 5 times or more | 594 | 108 (18%) | 186 | 300 | 0 | 108 of 108 | 22 of 108 | none |
| plain count, no KUTE: the 2345 most common runs of 2 to 8 events | 2,345 | 93 (4%) | 1,712 | 540 | 0 | 93 of 108 | 11 of 108 | none |

The plain count rows use no KUTE: counted inside workflows, so no run can span two; ordered by count. The second row takes as many runs as kute discover listed.
`kute discover` reads workflows as separate records, so its zero in the
"false" column is by construction, like the plain count's.

The most used tokens of the 512 vocabulary trained in workflow order:

| thing | events in the token | times used | times in one workflow | kind |
|---|---|---:|---:|---|
| development | pending.by.run, running, running, running, succeeded | 1,543 | 2,841 | contains a planted motif (start) |
| learning | pending.by.run, running, running, running, running, running, succeeded | 1,041 | 1,572 | contains a planted motif (start) |
| shopping | pending.by.run, running, succeeded | 878 | 1,203 | contains a planted motif (start) |
| investing | pending.by.run, running, running, succeeded | 709 | 913 | contains a planted motif (start) |
| socials | pending.by.run, running, succeeded | 643 | 796 | contains a planted motif (start) |
| socials | pending.by.run, running, running, succeeded | 621 | 780 | contains a planted motif (start) |
| shopping | pending.by.run, running, blocked, running, succeeded | 469 | 535 | contains a planted motif (start, answered) |
| development | pending.by.run, running, running, running, succeeded, idle | 376 | 376 | contains a planted motif (start, dismissed) |
| development | pending.by.run, pending, running, running, running, succeeded | 369 | 421 | contains a planted motif (asked_queued) |
| fashion | pending.by.run, running, running, succeeded | 348 | 407 | contains a planted motif (start) |

"Times used" counts the token when the training stream is encoded;
"times in one workflow" counts the run wherever it occurs, including
inside longer tokens. `kute discover` settings: --group-field workflow --window 0 --top 5000, other settings default. Two settings tried: --top 500 came first and cut the list off at 500 patterns on the full corpus (63 of 108 planted pairs found).

## Job 3: next event and drift

### Next event

Counts from `train.jsonl`; scored on `test.jsonl`, whose workflows and
sessions are not in training. 20,018 events, 2,980 of them the first of a
workflow, where the only thing to go on is how common each start is.

| predictor | top-1 accuracy | bits per event | calibration error |
|---|---:|---:|---:|
| Python: always the most common event | 11.8% | 5.28 (add-one) |  |
| Python: first-order table (the event before) | 65.5% | 1.50 (add-one) |  |
| Python: table of up to three past events | 69.8% |  |  |
| `kute predict`: frequency | 11.8% | 5.28 | 0.009 |
| `kute predict`: previous | 65.5% | 1.43 | 0.003 |
| **`kute predict`: context (up to three)** | **69.8%** | **1.25** | 0.005 |

The first-order table is right 19.9% of the time on first events and
73.5% on later ones. Bits from the Python tables use add-one
smoothing and are not comparable with KUTE's, which is smoothed
another way; top-1 is the like-for-like column. `kute predict` cannot be
given a held-out file, so the two streams were joined with the test
times moved after the training times and the cut asked for by share of
events; it held out 20,019 events where 20,018 were wanted.
The run took 2.31 s and 36.1 MB.

### Drift

The drift stream changes at line 20,050 in four planted ways:

* rate: sc.sigil.development fails and retries far more often
* order: on every thing, most workflows that wait for a person now time out: blocked is followed by failed, which never happened before
* new_symbols: two sigils and five agents not seen before start work
* timing: every running step takes twice as long. Only the times show it: the symbols are the same

**By surprise.** `kute predict` prints its scores over the held-out
time in windows. The rule was fixed first: a window is flagged when its context bits per event exceed the control's highest window by more than the control's own spread.
The control is the unchanged test stream. KUTE prints the numbers; the
rule and the verdict are this script's.

| stream | threshold, bits | context bits per window (b before, a after, x across the change) | flagged before | flagged after | noticed |
|---|---:|---|---|---|---|
| everything that changed | 1.2864 | b1.25 b1.26 b1.26 b1.25 x3.86! a3.70! a5.54! a5.70! | 0 of 4 | 4 of 4 | yes |
| without the new things | 1.2864 | b1.25 b1.25 b1.26 b1.26 x1.34! a1.55! a1.48! a1.56! | 0 of 4 | 4 of 4 | yes |
| without the new things and the new order | 1.2864 | b1.24 b1.26 b1.26 b1.27 x1.20 a1.22 a1.20 a1.19 | 0 of 4 | 0 of 4 | no |
| timing only (also without development, in both halves) | 1.3368 | b1.32 b1.33 b1.33 b1.33 x1.33 a1.31 a1.31 a1.29 | 0 of 4 | 0 of 4 | no |

A `!` marks a flagged window. The later rows take planted changes away
one at a time (using the generator's labels) to see which one is being
noticed. The last row keeps only the change in timing, which symbols
cannot show. These verdicts are for this stream of 40,005 events; the section on other seeds and the quick size shows how they move.

**By new patterns.** `kute live` reports, for each window of time, the
patterns found and which of them were not in the window before.
Settings: --group-field workflow --pane 29584296 (a ninth of the drift stream's length), other settings default.

|  | before the change | after the change | of those, planted | of those, blocked then failed | unchanged stream |
|---|---:|---:|---:|---:|---:|
| `appeared`, as `kute live` reports it; 100 patterns a report (the default) | 17 | 119 | 22 |  | 23 |
| first seen in the run, worked out by the script; 100 patterns a report (the default) | 16 | 28 | 22 | 0 | 16 |
| `appeared`, as `kute live` reports it; every pattern (--max-patterns 100000) | 177 | 570 | 99 |  | 120 |
| first seen in the run, worked out by the script; every pattern (--max-patterns 100000) | 173 | 145 | 98 | 17 | 111 |

Planted means a pattern on one of the new things or one with blocked
followed by failed. Settings tried: two: the default of 100 patterns a report came first; the list was full in every window, so what entered and left it was mostly churn at the cut-off. --max-patterns 100000 is the second.
The first window of a run has nothing to be compared with and is left out of the counts. `appeared` is what kute live reports, against the window before; first seen is worked out in this script, against every earlier window.

**In timing.** Median time from the first to the last event of each recurring run, second period over first; runs on development are left out because its mix of workflows also changed.
Rule: noticed when the middle ratio is 1.5 or more in the drift stream and between 0.8 and 1.25 in the control.

|  | runs compared | middle ratio | share at 1.5 or more |
|---|---:|---:|---:|
| drift stream, after over before | 146 | 1.872 | 0.767 |
| unchanged stream, second half over first | 142 | 0.994 | 0.0 |

Noticed: yes. How: kute discover has no way to compare two periods; this script reads two reports and divides.

## Job 4: a stable vocabulary

Version 0.1.0 (512 tokens) was trained on the training symbols with
every workflow that reaches the state `unknown` left out, so that a
state it has never seen can arrive later, along with the two new things
of the drift stream. "Old events" below are the 19,964 test events of
workflows made only of names 0.1.0 knows.

| step | result |
|---|---|
| `kute validate` 0.1.0 | 1 of 1 embedded test vectors pass, 0 failures |
| digest | `sha256:f05ba82a391781d5cc9e70c5a1b4f8a13ce208ca7db060f6350f644a6f377486` |
| `kute convert` to the compact form and back | 3,160 bytes against 114,243 as text; same digest: yes; text form again byte for byte: yes |
| `kute evolve` to 0.2.0 | 32 symbols added (10 of the new state, the rest on hardware, web3); 544 tokens; parent recorded: yes |
| `kute evolve` to 0.3.0 | 10 runs added (blocked then failed, on each thing seen before); 554 tokens |
| old ids that moved | 0 in 0.2.0, 0 in 0.3.0; `kute compare`: 512 of 512 shared with the same id |
| old events under each version | 4,370 tokens under 0.1.0, 4,370 tokens under 0.2.0, 4,370 tokens under 0.3.0; same ids: yes |
| changed stream, 0.1.0, strict | refused: "unknown symbol "sc.sigil.development.state.unknown": it is not in the vocabulary and this vocabulary has no lossless fallback for it" |
| changed stream, 0.1.0, `--unknown escape` | 29,858 tokens, 38,607 bytes, 31 escaped, decodes exactly: yes |
| changed stream, 0.2.0, strict | 29,858 tokens, 37,522 bytes, 0 escaped, decodes exactly: yes |
| changed stream, 0.3.0, strict | 29,857 tokens, 37,522 bytes |
| a new agent | changes nothing: the agent is not part of the symbol, so `a31` to `a35` grow no vocabulary |

Signing, with two keys made in the work folder and deleted afterwards:

| check | holds |
|---|---|
| digest unchanged by signing | yes |
| verifies with the signer's key | yes |
| compact form still verifies | yes |
| refused with another key | yes |
| unsigned file refused | yes |
| signature moved to another vocabulary refused | yes |
| altered signed file refused by verify | yes |
| altered signed file refused by validate | yes |
| keys deleted | yes |

A signature adds 267 bytes to the text file.

What the readers refuse. "Refused" means a non-zero exit and no output
file. These are chosen cases, each one deterministic:

| reader | input | refused | it says, or what it wrote |
|---|---|---|---|
| `kute decode` | not a container at all | yes | invalid input: not a valid .kute token sequence: missing KUTE magic |
| `kute decode` | wrong first bytes | yes | invalid input: not a valid .kute token sequence: missing KUTE magic |
| `kute decode` | cut short | yes | invalid input: not a valid .kute token sequence: declared token count exceeds the data present |
| `kute decode` | bytes added at the end | yes | invalid input: not a valid .kute token sequence: token count does not match the header |
| `kute decode` | a token id the vocabulary does not have | yes | unknown token id 127999939 |
| `kute decode` | larger than the reader was told to allow (--max-units) | yes | limit exceeded: the sequence decodes to 19964 units; the budget is 9982 |
| `kute decode` | made with an earlier version of the vocabulary | yes | vocabulary mismatch: sequence was encoded with example:ui:events 0.1.0 but the loaded vocabulary is example:ui:events 0.2.0 |
| `kute decode` | made with other content under the same name, version and size | yes | vocabulary mismatch: same id and version but different content: sequence has sha256:f05ba82a391781d5cc9e70c5a1b4f8a13ce208ca7db060f6350f644a6f377486,  |
| `kute decode` | the same, with the digest in the header rewritten to the reader's | **NO** | wrote 839,525 bytes, not the events that were encoded |
| `kute decode` | compressed container cut short | yes | invalid input: not a valid .kute token sequence: compressed ids: incomplete deflate stream |
| `kute decode` | compressed container with one byte changed | yes | invalid input: not a valid .kute token sequence: token count does not match the header |
| `kute decode` | plain container with one id changed to another valid id | **NO** | wrote 911,488 bytes, not the events that were encoded |
| `kute decode` | compressed container of 363 bytes that claims 50,000 tokens, with --max-units | yes | limit exceeded: the sequence decodes to 700000 units; the budget is 199640 |
| `kute decode` | the same 363 bytes, no limit given (the default) | **NO** | wrote 31,700,000 bytes |
| `kute events unpack` | not a container at all | yes | integrity check failed: event container: not an event container |
| `kute events unpack` | cut short | yes | integrity check failed: event container: column f:reason runs past the end |
| `kute events unpack` | one byte changed in a column | yes | integrity check failed: event container: column f:reason: Data corruption detected |
| `kute events unpack` | bytes added at the end | yes | integrity check failed: event container: bytes after the last column |
| `kute events unpack` | larger than the reader was told to allow (--max-bytes) | yes | limit exceeded: the container unpacks to 50366 bytes; the limit is 1000 |

Three of these deserve a plain sentence each. The header of a token
container is readable text that names the vocabulary by id, version and
digest; nothing signs or checks it, so a container whose header is
rewritten to name the reader's vocabulary decodes under that vocabulary
to other events. `kute decode` has no size limit unless `--max-units`
is given, so a few hundred bytes can ask for any amount of output
(`kute events unpack` has a default limit of 4 GiB). And a plain token
container has no checksum.

Damage, swept instead of hand-picked: 40 events; the lowest bit of a byte is changed, one byte at a time; cuts at 8 evenly spread lengths.

| container and bytes tried | file bytes | single-bit changes | refused | accepted, same output | accepted, OTHER events | failed but left output | cuts refused |
|---|---:|---:|---:|---:|---:|---:|---:|
| plain token container, every id byte | 241 | 16 | 2 | 0 | **14** | 0 | 8 of 8 |
| plain token container, every fifth header byte | 241 | 45 | 40 | 5 | 0 | 0 | 8 of 8 |
| compressed token container, every body byte | 266 | 28 | 28 | 0 | 0 | 0 | 8 of 8 |
| events container, 64 bytes evenly spread | 1971 | 64 | 64 | 0 | 0 | 0 | 8 of 8 |

For anything stored or sent, `kute encode --compress` or the events
container is the form to use until the plain container has a checksum.
A changed header byte that is accepted with the same output sits in a
field the decoder does not use.

Would the grown vocabulary earn its place? `kute shadow` on the changed half of the drift stream in 20 parts, event names only, each one message; --unknown escape; the candidate in its compact form:

| candidate | decision | parent bytes | candidate bytes | escapes, parent | escapes, candidate | candidate file | break-even horizon |
|---|---|---:|---:|---:|---:|---:|---:|
| v2, horizon 1 | approve | 35,079 | 23,865 | 323 | 0 | 3,454 | 0.31 |
| v2, horizon 100 | approve | 35,079 | 23,865 | 323 | 0 | 3,454 | 0.31 |
| v3, horizon 1 | approve | 35,079 | 23,865 | 323 | 0 | 3,428 | 0.31 |
| v3, horizon 100 | approve | 35,079 | 23,865 | 323 | 0 | 3,428 | 0.31 |

The decision is information, not a gate. The parent carries each unseen
name as an escape, every time; the candidate pays once, for its file.
The horizon is how many times this much traffic the file has to pay for.

## Other seeds and the quick size

One seed is one draw. The same script was run on 6 corpora: `--size full`
and `--size small`, each with seeds 1, 2, 3. The first column is the run
this page is written from. The figures are in `other-runs-kute-0.10.0.json`,
made by `readme.py --headlines`.

| measure | full, seed 1 | full, seed 2 | full, seed 3 | small, seed 1 | small, seed 2 | small, seed 3 |
|---|---:|---:|---:|---:|---:|---:|
| events in the test stream | 20,018 | 20,009 | 20,029 | 1,029 | 1,024 | 1,026 |
| events container, whole stream, bytes | 111,053 | 111,249 | 110,570 | 7,592 | 7,656 | 7,754 |
| JSON + zstd -19 | 160,120 | 160,172 | 158,702 | 8,206 | 8,441 | 8,328 |
| MessagePack, renamed + brotli -q 11 | 119,305 | 119,398 | 118,050 | 6,070 | 6,157 | 6,169 |
| smallest standard format with a general compressor | MessagePack, renamed + xz -9e: 110,912 | MessagePack, renamed + xz -9e: 110,756 | MessagePack, renamed + xz -9e: 110,264 | MessagePack, renamed + brotli -q 11: 6,070 | MessagePack, renamed + brotli -q 11: 6,157 | MessagePack, renamed + brotli -q 11: 6,169 |
| smallest rival without shared context | plain columns, format tables, xz -9e a column: 89,485 | plain columns, format tables, xz -9e a column: 89,281 | plain columns, format tables, xz -9e a column: 88,837 | plain columns, format tables, zstd -19 a column: 4,889 | plain columns, format tables, zstd -19 a column: 4,947 | plain coding, format tables + xz -9e: 4,932 |
| container against the smallest standard format | 0.1% larger | 0.4% larger | 0.3% larger | 25% larger | 24% larger | 26% larger |
| container against the smallest rival without shared context | 24% larger | 25% larger | 24% larger | 55% larger | 55% larger | 57% larger |
| events container, one event, bytes | 1,208.2 | 1,210.9 | 1,209.3 | 1,197.0 | 1,230.2 | 1,219.2 |
| test events with a name training lacks | 0 | 0 | 0 | 0 | 4 | 1 |
| sequence-bpe 512, workflow order: pairs found | 77 of 108 | 78 of 110 | 74 of 110 | 51 of 52 | 53 of 53 | 49 of 51 |
| sequence-bpe 512, workflow order: runs across workflows | 11 of 392 | 13 of 392 | 12 of 392 | 56 of 399 | 78 of 402 | 74 of 402 |
| kute discover: pairs found | 108 of 108 | 110 of 110 | 110 of 110 | 52 of 52 | 53 of 53 | 51 of 51 |
| plain count of 2 and 3 event runs: pairs found | 108 of 108 | 110 of 110 | 110 of 110 | 52 of 52 | 53 of 53 | 51 of 51 |
| next event, kute predict context, top-1 | 69.8% | 68.9% | 69.3% | 67.9% | 64.5% | 71.1% |
| next event, Python table of three, top-1 | 69.8% | 68.9% | 69.3% | 67.9% | 64.5% | 70.8% |
| drift windows flagged: everything that changed | 4 of 4 after, 0 of 4 before | 4 of 5 after, 0 of 3 before | 4 of 5 after, 0 of 3 before | 4 of 4 after, 0 of 4 before | 3 of 4 after, 0 of 4 before | 4 of 4 after, 0 of 4 before |
| drift windows flagged: without the new things | 4 of 4 after, 0 of 4 before | 4 of 4 after, 0 of 4 before | 4 of 4 after, 0 of 4 before | 1 of 4 after, 0 of 4 before | 0 of 4 after, 0 of 4 before | 0 of 4 after, 0 of 4 before |
| drift windows flagged: without the new things and the new order | 0 of 4 after, 0 of 4 before | 0 of 4 after, 0 of 4 before | 0 of 4 after, 0 of 4 before | 0 of 4 after, 0 of 4 before | 0 of 4 after, 0 of 4 before | 0 of 4 after, 0 of 4 before |
| drift windows flagged: timing only (also without development, in both halves) | 0 of 4 after, 0 of 4 before | 0 of 4 after, 0 of 4 before | 0 of 4 after, 0 of 4 before | 1 of 4 after, 1 of 4 before | 0 of 4 after, 0 of 4 before | 0 of 4 after, 0 of 4 before |
| timing ratio, drift stream and unchanged stream | 1.872 and 0.994 | 1.96 and 0.992 | 1.915 and 1.008 | 1.946 and 1.078 | 1.973 and 1.089 | 2.041 and 0.848 |
| old ids that moved | 0 | 0 | 0 | 0 | 0 | 0 |
| chosen bad inputs refused | 16 of 19 | 16 of 19 | 16 of 19 | 16 of 19 | 16 of 19 | 16 of 19 |
| plain token container, one bit changed in an id byte: decodes to other events | 14 of 16 | 15 of 18 | 12 of 15 | 15 of 18 | 14 of 19 | 12 of 18 |
| exact round trip of all four streams | yes | yes | yes | yes | yes | yes |

What moves from run to run, read off that table:

* **Packing and size.** The events container against the best of JSON, CBOR or MessagePack with a general compressor (full, seeds 1/2/3: 0.1% larger / 0.4% larger / 0.3% larger; small, seeds 1/2/3: 25% larger / 24% larger / 26% larger).
* The events container against the best hand-written coding (full, seeds 1/2/3: 24% larger / 25% larger / 24% larger; small, seeds 1/2/3: 55% larger / 55% larger / 57% larger).
* **The order change.** With the new things taken out, what is left is the new order of events and the change in rates. Windows flagged (full, seeds 1/2/3: 4 of 4 after, 0 of 4 before / 4 of 4 after, 0 of 4 before / 4 of 4 after, 0 of 4 before; small, seeds 1/2/3: 1 of 4 after, 0 of 4 before / 0 of 4 after, 0 of 4 before / 0 of 4 after, 0 of 4 before).
* **Everything that changed.** Windows flagged (full, seeds 1/2/3: 4 of 4 after, 0 of 4 before / 4 of 5 after, 0 of 3 before / 4 of 5 after, 0 of 3 before; small, seeds 1/2/3: 4 of 4 after, 0 of 4 before / 3 of 4 after, 0 of 4 before / 4 of 4 after, 0 of 4 before).
* **Timing only**, where no symbol changed and a flag is a false alarm. Windows flagged (full, seeds 1/2/3: 0 of 4 after, 0 of 4 before / 0 of 4 after, 0 of 4 before / 0 of 4 after, 0 of 4 before; small, seeds 1/2/3: 1 of 4 after, 1 of 4 before / 0 of 4 after, 0 of 4 before / 0 of 4 after, 0 of 4 before).
* **Names training never saw.** A run with any finishes only because the name is carried as text; in strict mode `kute encode` stops. Test events with such a name (full, seeds 1/2/3: 0 / 0 / 0; small, seeds 1/2/3: 0 / 4 / 1).
* **Damage to a plain token container.** One bit changed in an id byte, decoded to other events without complaint (full, seeds 1/2/3: 14 of 16 / 15 of 18 / 12 of 15; small, seeds 1/2/3: 15 of 18 / 14 of 19 / 12 of 18).
* Chosen bad inputs refused (full, seeds 1/2/3: 16 of 19 / 16 of 19 / 16 of 19; small, seeds 1/2/3: 16 of 19 / 16 of 19 / 16 of 19).

The same in every run: drift windows flagged: without the new things and the new order; chosen bad inputs refused; exact round trip of all four streams.

## What KUTE could not do, or did badly

Each is a candidate issue. Where the script did something else instead,
it says what.

1. **No small-message mode.** Every token container names its
   vocabulary in a JSON header of about 233 bytes, and an events container
   for one event is 1,208 bytes. Interface traffic is small messages. There
   is no way to send the header once and frames after it. The "ids
   alone" rows subtract the header in the script. A real stream mode
   would need what the header gives today in a few bytes a frame: a
   short tag of the vocabulary digest, a count and a checksum.
2. **The events container does not code times and ids as
   differences, and uses no knowledge of the names.** A hand-written
   coding that stores each time as the difference from the one before
   is 19% smaller than the container on the whole stream, with no shared
   context. This is the largest packing gap found.
3. **`kute train` has no group field.** With the `jsonl-events` adapter
   a file is one record, so `sequence-bpe` merges across the end of one
   workflow and the start of the next. Regrouping the file by workflow
   (done here) does not stop it. `kute discover --group-field` reads
   workflows as records; `kute train` cannot.
4. **The events container uses no vocabulary, and tokens carry only
   names.** No single KUTE file holds exact records and uses what was
   learned. The "split" rows glue the two together outside KUTE.
5. **`kute events pack` wants the event name as one string field.** It
   cannot build the symbol from thing, state and action, and it refuses
   a number as the name, so the renamed form was packed with its code
   written as text.
6. **`kute discover` lists, it does not rank.** The planted motifs are
   in its list, among many longer runs that contain them. There is no
   option that puts short, closed patterns first.
7. **`kute predict` cuts by share of events only.** There is no cut
   time and no held-out file. The sealed split was approximated by
   joining the files; the cut was one event off in 4 of the 5 runs here.
8. **Nothing gives a drift verdict.** `kute predict` prints windows and
   `kute live` prints what appeared; the threshold, the control and the
   yes or no are this script's. `kute live` compares a window with the
   one before only, so after a quiet window everything "appears".
9. **Timing has no comparison.** `kute discover` reports how long a
   pattern takes in one input. Comparing two periods is done here by
   reading two reports. `kute signals` is a container for numbers, not a
   detector.
10. **The plain token container has no checksum, and its header is not
    protected.** A changed id that is still a valid id decodes to other
    events, and a rewritten header makes another vocabulary's ids
    acceptable (see the refusal and damage tables). The compressed
    container catches a damaged body; its header is as open.
11. **`kute decode` has no default size limit.** `--max-units` must be
    given by the caller. This script now gives it on every decode.
    `kute events unpack` defaults to 4 GiB, which is more than many
    disks have free.
12. **`byte_exact` can be wrong.** For a source with an empty line
    between records the events container's header says the bytes are
    exact, and they are not: the empty line is dropped. The pack
    report's source and canonical byte counts differ, and that is the
    reliable check; so is comparing the files, which is what this
    script reports.
13. **`kute shadow` and `kute decode` with `jsonl-events` give back the
    event field only.** A file with other fields beside the event "does
    not decode to itself", and shadow then says the parent "cannot carry
    the inputs". `docs/shadow.md` does not say that inputs must hold the
    one field. Inputs here were written with the event field alone.
14. **Runs added with `kute evolve` are not used where they occur**
    (1 of 144 places), though the pair alone encodes to one token.
15. **One process per message.** A small message costs a process start.
    `kute serve` and `kute mcp` can encode many without that; they were
    not used here.

Every option used was checked against the installed program's `--help`
first. None differed from what the documents describe.

## Wins

* Pack, whole stream, same input bytes: the events container is 111,053 bytes against 211,710 for JSON + gzip -9 (48% smaller).
* Pack, whole stream, same input bytes: the events container is 111,053 bytes against 160,120 for JSON + zstd -19 (31% smaller).
* Pack, whole stream, same input bytes: the events container is 111,053 bytes against 152,928 for JSON + brotli -q 11 (27% smaller).
* Pack, whole stream, same input bytes: the events container is 111,053 bytes against 152,508 for JSON + xz -9e (27% smaller).
* Symbols only, the whole stream in time order, a file `kute` can read: the smallest (vocabulary 256 trained in time order, container --compress) is 12,215 bytes against 12,611 for symbols as fixed 1-byte codes + zstd -19 (3% smaller). Sending the vocabulary once (1,930 bytes) is paid back after 96,500 events.
* Symbols only, whole stream regrouped by workflow, a file `kute` can read: the smallest (vocabulary 4096 trained in workflow order, container --compress) is 4,554 bytes against 5,932 for symbols as fixed 1-byte codes + brotli -q 11 (23% smaller). The receiver would need the times as well to put the events back in arrival order.
* Exact records: all four streams and 251 of 251 test messages came back from the events container byte for byte (the unpacked file compared with the source).
* Name, `kute discover` with workflows as records against a plain count of the same number of runs: discover lists 108 of 108 planted pairs among its 2,345 runs; the 2,345 most common runs of 2 to 8 events hold 93. Discover's list is the better chosen of the two. (It has no runs across workflows, but that is by construction: it reads workflows as separate records.)
* Next event on held-out workflows: `kute predict` with up to three past events is right 69.8% of the time, against 65.5% for a first-order table and 11.8% for always saying the most common event.
* Drift by surprise, everything that changed: windows flagged before the change 0 of 4, after it 4 of 4.
* Drift by surprise, without the new things: windows flagged before the change 0 of 4, after it 4 of 4.
* Drift in timing only: recurring runs take 1.872 times as long after the change (middle of 146 runs; the planted figure is 2 for running steps), 0.994 in the unchanged stream. The durations come from `kute discover`; the comparison is this script's.
* Stable ids: growing from 512 to 544 tokens (10 symbols of a new state, the rest on 2 new things) and then to 554 moved 0 old ids, and old events encode to the same ids under all three.
* New names: the old vocabulary refuses the changed stream in strict mode, carries it exactly with 31 escapes (38,607 bytes), and the grown one carries it with none (37,522 bytes).
* Signing: 9 of 9 checks hold (digest unchanged by signing, verifies in both file forms, refused for another key, for no signature, for a signature moved to another vocabulary, and an altered file refused by both `kute verify` and `kute validate`; the throwaway keys were deleted).
* Refusals: 16 of 19 chosen bad inputs were refused with nothing written: every cut, every added byte, every wrong or missing vocabulary whose honest header was still attached, and every limit that was given.
* Damage, compressed token container, every body byte: 28 single-bit changes, 0 decoded to other events without complaint; 8 of 8 cuts refused.
* Damage, events container, 64 bytes evenly spread: 64 single-bit changes, 0 decoded to other events without complaint; 8 of 8 cuts refused.

## Losses

* Pack, whole stream, against JSON, CBOR or MessagePack, plain or renamed, with any of the four general compressors and no shared context: the smallest is MessagePack, renamed + xz -9e at 110,912 bytes; the events container is 111,053 (0.1% larger).
* Pack, whole stream, against any form that needs no shared context: the smallest rival is plain columns, format tables, xz -9e a column at 89,485 bytes, a hand-written coding of about fifty lines that knows the format. The events container on the plain records is 111,053 (24% larger) and on the renamed records 95,769 (7% larger).
* Pack, whole stream, against forms that need shared context: the smallest is plain coding, tables from training + xz -9e at 89,272 bytes with 4,574 bytes held by both sides; the events container is 111,053 (24% larger).
* Pack, the whole-stream result depends on the size of the stream. The events container against JSON + gzip -9: smaller from 1,000 events (larger at 300); against JSON + zstd -19: smaller from 1,000 events (larger at 300); against JSON + brotli -q 11: smaller from 1,000 events (larger at 300); against JSON + xz -9e: smaller from 1,000 events (larger at 300); against MessagePack, renamed + brotli -q 11: smaller from 10,000 events (larger at 3,000); against MessagePack, renamed + xz -9e: not smaller at any size up to 20,018 events; against plain coding, format tables + brotli -q 11: not smaller at any size up to 20,018 events. Below those sizes the container's fixed cost decides.
* Pack, messages of 1 event: the events container is 1,208 bytes a message, against 127 for the JSON it carries and 12.5 for the smallest rival without shared context (plain coding, format tables). The container has a fixed cost of about 1,081 bytes: a header that lists every column, and a compressed column for each field.
* Pack, messages of 10 events: the events container is 1,606 bytes a message, against 1,279 for the JSON it carries and 98.8 for the smallest rival without shared context (plain coding, format tables + zstd -19).
* Pack, messages of 100 events: the events container is 2,548 bytes a message, against 12,791 for the JSON it carries and 614.4 for the smallest rival without shared context (plain coding, format tables + brotli -q 11).
* Symbols only, messages of 1 event, a file `kute` can read: the smallest (vocabulary 256 trained in time order, container) is 230.0 bytes against 1.0 for symbols as fixed 1-byte codes (230 times as large).
* Symbols only, messages of 10 events, a file `kute` can read: the smallest (vocabulary 1024 trained in time order, container) is 237.2 bytes against 10.0 for symbols as fixed 1-byte codes (24 times as large).
* Symbols only, messages of 100 events, a file `kute` can read: the smallest (vocabulary 1024 trained in time order, container) is 311.1 bytes against 94.9 for symbols as fixed 1-byte codes + zstd -19 (3 times as large).
* A token container for one event is 234 bytes, of which the ids are 1: every message names its vocabulary by id, version and digest.
* Whole records with the symbols as tokens and the other fields beside them: 141,270 bytes with token ids against 137,679 with fixed one-byte codes (3% larger). The symbols are a small part of a record; the times and ids are the rest.
* Untidy inputs to the events container: 19 of 20 were handled as the documents say (kept exactly, kept as the same values with the header saying the bytes differ, or refused at pack). Not so: an empty line between two records (wrong flag: the header says byte exact, the bytes differ).
* Speed and memory: `kute events pack` took 27.66 s and 219 MB for the 25.7 MB training stream; it holds the whole input in memory. On the test stream, run alone, it took 3.15 s, against 0.14 s for gzip -9 and 6.62 s for zstd -19 in Python. One run each; the `kute` time includes starting the process.
* Name, vocabulary of 512 trained in workflow order: 77 of the 108 planted pairs of thing and motif are inside a learned token; missed motifs: flap, lost.
* Name, same vocabulary: 11 of its 392 learned runs span two workflows, which is a pattern that does not exist. The share grows with size: 0 of 40 at 160, 1 of 136 at 256, 11 of 392 at 512, 94 of 904 at 1024, 1982 of 3976 at 4096.
* Name, vocabulary of 512 trained in time order, as the events arrive: 27 of 108 planted pairs found and 213 of 392 runs span two workflows. Interleaved traffic hides the workflows from the trainer.
* Name, `kute discover` against the simplest count: every run of 2 or 3 events seen five times or more is 594 runs and holds 108 of 108 planted pairs, with no KUTE at all; discover needs 2,345 runs for 108. The planted motifs are 2 or 3 events long, so this corpus is easy for a short count.
* Name, picking the motifs out: 50 of discover's 2,345 runs (2%) are exactly a planted motif; the rest are longer runs around one, or unnamed. Of the first 108 runs it lists, 11 are a planted pair exactly (plain count of short runs: 22; sequence-bpe 512 by use: 7). Nothing here ranks the planted motifs first.
* Name, `kute discover --control`: on a shuffled copy of the stream it still reports 5,000 patterns (the limit asked for), against 2,345 contiguous ones on the real stream. The control does not tell the real stream from the shuffled one on this corpus; why was not looked into.
* Next event: a plain table of up to three past events, twenty lines of Python, scores 69.8% against KUTE's 69.8%. KUTE adds calibrated odds (1.25 bits an event, calibration error 0.005) and intervals, not accuracy.
* Drift by surprise, without the new things and the new order: windows flagged before the change 0 of 4, after it 0 of 4.
* Drift by surprise, timing only (also without development, in both halves): windows flagged before the change 0 of 4, after it 0 of 4. The change in timing is not seen: the symbols did not change, and a predictor of symbols cannot see time.
* Drift by new patterns (`kute live`, 100 patterns a report (the default)): after the change 28 patterns are seen for the first time, 22 of them planted (0 with blocked then failed, the rest on the new things); before it 16, in the unchanged stream 16. `kute live`'s own `appeared` list, which compares with the window before only: 119 after (22 planted), 17 before, 23 in the unchanged stream.
* Drift by new patterns (`kute live`, every pattern (--max-patterns 100000)): after the change 145 patterns are seen for the first time, 98 of them planted (17 with blocked then failed, the rest on the new things); before it 173, in the unchanged stream 111. `kute live`'s own `appeared` list, which compares with the window before only: 570 after (99 planted), 177 before, 120 in the unchanged stream.
* Not refused: `kute decode` took this input and wrote output: the same, with the digest in the header rewritten to the reader's. The output is not the events that were encoded.
* Not refused: `kute decode` took this input and wrote output: plain container with one id changed to another valid id. The output is not the events that were encoded.
* Not refused: `kute decode` took this input and wrote output: the same 363 bytes, no limit given (the default). It wrote 31,700,000 bytes from 363 (87,328 times the input).
* Damage, plain token container, every id byte: 16 single-bit changes, 14 decoded to other events without complaint; 8 of 8 cuts refused. The plain token container has no checksum; `--compress` and the events container do.
* The 10 runs added by `kute evolve` in 0.3.0 (blocked then failed, on each thing) made the changed stream 1 token shorter, where it has 144 such places. The pair alone encodes to one token (checked). The likely cause, not confirmed: in the stream `blocked` has already been taken into an older, longer token by the time the new merge is tried.

## Next steps

1. **A stream mode for containers**: the header once, then frames of a
   few bytes, each with a short vocabulary tag, a count and a checksum.
   On the figures above this is the difference between losing and
   competing on small messages.
2. **Differences in the events container's time and id columns**, and
   a column of learned names. The hand-written coding shows the room:
   89,485 bytes against 111,053. Measure each change by itself.
3. **Records in `kute train`**: a group field, so that a token cannot
   join two workflows. Then score this job again.
4. **A ranking in `kute discover`** that puts closed patterns first,
   scored as here: planted pairs exactly among the first listed.
5. **A cut by time or by file in `kute predict`, and a command that
   compares two periods** and says whether order, names, rates or
   timing changed, with the control built in.
6. **A checksum in the plain token container, a protected header, and
   a default limit in `kute decode`.**
7. **Fix `byte_exact`** for sources with empty lines.
8. **A symbol made from several fields** in `kute events pack` and the
   `jsonl-events` adapter.
9. **Messier data.** Everything here is generated. The next corpus
   should have noise, missing events, clock skew and motifs longer than
   three events planted on purpose, still with the truth written down,
   before any real traffic is used.

## Not done

* No real interface traffic, by design.
* Zstandard dictionary size and window lengths were not tuned. Where a
  second setting was tried, both are named. bzip2 was not run.
* Latency of a single message through a long-running `kute serve` was
  not measured.
* The damage sweep changes one bit in each byte tried, not every bit,
  and samples the events container; it is a sample, not a proof.
* Only the event symbol was tokenized. Whether the agent belongs in
  the symbol is an open question for the event format.
