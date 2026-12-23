# Complete event records

A token sequence of event names keeps the names and nothing else. `kute
events` keeps the whole record: which entity it belongs to, when it
happened, and every other field.

    kute events pack events.jsonl --output events.kev \n        --symbol-field event --time-field t --group-field block
    kute events unpack events.kev --output back.jsonl
    kute events inspect events.kev

Stability: **experimental**. The container format (`KUTE-EV1`) and the
commands may change. Library: the `kute-events` crate.

A container costs more than a kilobyte before its first event. For small
messages there is a stream, the header once and then frames:
`docs/events-stream.md`.

## What comes back

The input is JSON Lines, one object per event. `unpack` gives every record
back, in the order of the source, in canonical JSON: keys sorted, no
spaces, one record per line. That is the form the `jsonl` adapter writes.

* If the source was already in that form, the output is the source byte
  for byte, and the header says `"byte_exact": true`.
* Otherwise the output holds the same records with the same values, and
  the header says `false`. The order of keys and the spacing of the
  source are not kept, and neither are empty lines: a source with an
  empty line anywhere (between two records, before the first, after the
  last) is not byte exact.

`pack` sets the flag by comparing the length and the SHA-256 of the
source with those of what `unpack` will return, so it is true only when
the two are the same bytes. KUTE 0.10 and earlier set it by looking for
particular differences and missed one: a source with an empty line
between two records was marked `true`, though the empty line does not
come back. A container packed by those versions keeps the flag it was
given, and nothing in the container shows whether it is right. For such
a container, compare the unpacked file with the source, or pack again.

Numbers keep their spelling as far as canonical JSON keeps it: `5` stays
`5` and `5.0` stays `5.0`. A line whose meaning canonical JSON would
change (a repeated key, a number too large or too precise to survive) is
refused with its line number, as the `jsonl` adapter refuses it.

The header carries the length and the SHA-256 of what `unpack` returns,
and `unpack` checks both before returning anything.

## What a record must have

| option | field | rule |
|---|---|---|
| `--symbol-field` | the event name | required in every record; a non-empty string |
| `--time-field` | the time | when named, required in every record; a whole number written as an integer |
| `--group-field` | the entity | when named, required in every record; a string, a number or a boolean |

Every other field is an attribute and may hold any JSON value, or be
absent from some records. A record missing a required field is an error
naming the line. Nothing is skipped, defaulted or rounded.

An entity is identified by the JSON value of its field: the number `1`
and the string `"1"` are two entities.

Events are kept in source order. They are not sorted by time, and times
need not increase.

## The container

    "KUTE-EV1\n"  length of header (4 bytes, little-endian)  header (JSON)  columns

The header lists the columns in order with their kind, their codec, their
size before compression and their size in the file. A reader refuses a
codec it does not know.

| codec | a column is | written by |
|---|---|---|
| `zstd` | one Zstandard frame, window at most 128 MiB, no checksum of its own | `pack`, by default |
| `zlib` | one zlib stream | `pack --codec zlib`, and `pack` in a build without Zstandard |

`zstd` is the smaller; `zlib` is for a container that must be readable
with nothing but a zlib library. Both unpack to the same records and the
same digest.

Zstandard is a build feature, `zstd`, on unless turned off (since
0.8.1). It is the one part of `kute-events` that compiles C. A build
without it (`default-features = false` for the library,
`cargo install kute-cli --no-default-features` for the command) is Rust
only, writes zlib columns by default, and refuses a Zstandard container
with an error that names the feature. The figures in this document are
for Zstandard columns unless a row says zlib.

| column | kind | holds |
|---|---|---|
| `@names` | json | the distinct event names, in order of first use |
| `@shapes` | json | the distinct sets of keys a record has, each a sorted list |
| `@shape` | varint | for each event, which shape |
| `@entities` | json, or delta or whole (format 2) | the distinct entities, in order of first use |
| `@entity` | varint, or delta (format 2) | for each event, which entity |
| `@symbols` | varint | the event names as indexes, grouped by entity: all of the first entity's events in order, then the second's |
| `@time` | delta | the times as differences, see below |
| `f:NAME` | json, delta, or whole (format 2) | the values of the attribute NAME, in source order, over the events that have it |

Kinds: `json` is canonical JSON texts joined by line breaks; `varint` is
unsigned LEB128; `delta` is the zigzag LEB128 of each value minus the one
before it, starting from zero, wrapping at 64 bits; `whole` is the
zigzag LEB128 of each value by itself.

Times are differenced either from the previous event in the source or
from the previous event of the same entity. `pack` builds both, keeps the
smaller after compression, and records which in `time_order`.

### Numbers, and names that end in numbers

`pack` writes each column in the way that is smallest for it and the
header records the choice, column by column:

* An attribute whose every value is a plain integer is stored as
  `delta` or as `whole`, whichever is smaller, when that is smaller than
  its text.
* A column of strings that are all one text followed by a number, such
  as `"w0033039"`, is stored as those numbers (`delta` or `whole`), and
  the column's entry in the header gains `"text": {"prefix": "w",
  "width": 7}`. `unpack` writes each value back as a quote, the prefix,
  the number padded with zeros to the width, and a quote. This is used
  only when the values can be written back exactly: the same text
  before the number in every value, with no quote or backslash in it;
  at most 18 digits; and either the same number of digits in every
  value (`width` is that number) or no value with a leading zero
  (`width` is 0, no padding). It is used only when it saves more than
  naming the prefix adds to the header. The same holds for the table of
  entities, which may also be plain integers.
* `@entity`, which says for each event which entity it belongs to, is
  stored as `delta` when that is smaller: in a log of ids handed out in
  order, an event's entity is often the one after the previous event's.

A container that uses `whole`, a `text` entry, or numbers in `@entity`
or `@entities` says `"format": 2`; one that uses none says `"format":
1`. KUTE 0.10 and earlier read format 1 only and refuse format 2 by its
number. `kute events pack --old-format` (library: `pack_options` with
`old_format`) writes format 1 whatever the input, and is larger where
the new ways would have been used. Both formats are read.

What this costs: at pack time a column of numbers is written two ways,
and three when its text is also a candidate, to see which is smaller.
The choice is made on a quick compression of each candidate and can
miss the smaller one by a little; when two are within an eighth of each
other both are compressed in full. Nothing about the choice changes what
`unpack` returns, which is checked against the digest in the header as
before.

What it does not do: a value that is the same for every event of an
entity (the session of a workflow, say) is still stored once for every
event. Storing it once for the entity has been measured as an estimate
in `examples/ui-events` and is not built.

Nothing in a container is learned from other data, and no vocabulary is
needed to read one.

## Limits

* `pack` holds the whole input and its columns in memory. It is not a
  streaming writer.
* A line may be at most 1 MiB; a file may use at most 4,088 different
  attribute names.
* `unpack --max-bytes` is checked against the header
  before any column is inflated. Without the option the limit is 1,000
  times the size of the container file, never less than 1 MiB and never
  more than 1 GiB; it was 4 GiB in KUTE 0.10 and earlier. A container of
  very repetitive records can honestly unpack to more than 1,000 times
  its size, and any container can hold more than 1 GiB: both need the
  option, and the refusal names it. The library call `unpack` has no
  default; the caller gives the number. The columns together are refused past
  twice that plus 1 MiB, by their declared sizes, and each is inflated
  only to its declared size.
* A table (names, entities, shapes) with more entries than the container
  has events is refused before it is read into memory, and so is a shape
  that names a field twice or more fields than the result could hold.
  What unpacking keeps for each event is some tens of bytes, so for a
  container of very short records memory can reach several times
  `--max-bytes`; for records of a hundred bytes or more it stays under it.
  Names stored as numbers after a text (format 2) are kept as numbers,
  eight bytes an entry, and the text is written out only where a record
  uses it, under the check on the length of the result. An earlier state
  of this branch built such a table as texts first, and a container of
  9 KB with a long text in its header then took more than a gigabyte
  before it was refused; a test now holds a container of that kind to a
  few megabytes.
* A column of names becomes numbers only when the text before the number
  can be written back as it is: no quote, no backslash and no control
  character, DEL and U+0080 to U+009F included, which JSON does not
  escape. `pack` reads back the header of what it wrote before it
  returns, so that it cannot hand out a container that `unpack` refuses.
* Bytes that no record uses (after a column's compressed data, or values
  left in a column) make a container invalid.
* A container cannot be read from the middle or searched without
  unpacking it.
* The event names in a container are not tokenized with a vocabulary,
  so the motifs `kute discover` finds are not used to store them. Whether
  that would make the container smaller has not been measured.

Measured sizes on real data are in `benchmarks/README.md`.
