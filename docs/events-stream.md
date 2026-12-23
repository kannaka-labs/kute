# Event records in small frames

An events container (`docs/events.md`) names every column in its header,
so one event costs more than a kilobyte. A stream says what it is once
and then sends frames of one or more events, each with a count, a tag
and a checksum.

    kute events stream pack events.jsonl --output events.kes --time-field t
    kute events stream unpack events.kes --output back.jsonl
    kute events stream inspect events.kes --frames
    kute events stream pack first.jsonl --output live.kes --time-field t --open
    kute events stream append live.kes next.jsonl
    kute events stream append live.kes --close

Stability: **experimental**. The format (`KUTE-ES1`) and the commands may
change. Library: `kute_events::stream` (`StreamWriter`, `StreamReader`,
`stream_pack`, `stream_append`, `stream_unpack`).

## What it is for, and what it is not

A sender that stays running holds a `StreamWriter`, sends the start once
and then one frame for each message. The reader holds a `StreamReader`
and gets the records back as canonical JSON Lines, in the order sent:
the same bytes `kute events unpack` gives.

* **A frame cannot be read alone.** It is read only after every frame
  before it. One lost, repeated or reordered frame ends the stream: that
  frame and every later one fail their checksum. Nothing re-sends and
  nothing re-starts; that is left to whatever carries the frames.
* **A reader cannot join in the middle.** It needs the start and every
  frame since.
* **It is not a signature.** The checksum has no key. Whoever can
  rewrite a frame can work it out again, and whoever can read a stream
  can write another one.
* **It uses no vocabulary and learns nothing from other data.** There is
  no stream of token ids; a token container still names its vocabulary
  in every message.
* **For a large file in one piece the events container is the smaller
  form.** For a short one the stream can be, because it starts with a
  few tens of bytes and a container with a header of more than a
  kilobyte. The example has both figures. The stream is for small
  messages.

## What comes back

Every record, in the order sent, in canonical JSON: keys sorted, no
spaces, one record per line. Empty lines in the input are skipped. A
line that is not a JSON object, or whose meaning canonical JSON would
change (a repeated key, a number too large to survive), is refused with
its line number and nothing is written for that frame; the stream can go
on. When a record has the time field, it must be a whole number written
as an integer.

There is no `byte_exact` flag. If the input was canonical JSON Lines the
output is the input byte for byte; otherwise it is the same values.

## The format

    start   "KUTE-ES1\n"
            length of header, 4 bytes, little-endian
            header, JSON

    frame   varint: length of body in bytes
            varint: events * 2 + (1 if the body is compressed)
            tag, 2 bytes
            body
            checksum, 4 bytes

    close   a frame with no events: the second number is 0, and the body
            is varint(events in the whole stream) followed by the first
            8 bytes of the SHA-256 of all the records as unpacked

A varint is unsigned LEB128. A stream is the start, any number of
frames, and the closing frame.

The header:

| field | meaning |
|---|---|
| `format` | 1 |
| `time_field` | the field holding the time, sent as differences; may be absent |
| `codec` | `zstd` or `zlib`: how a body is compressed when that makes it smaller; absent: never |

A reader accepts a header only when it is written byte for byte as a
writer writes it (the fields in this order, no spaces, absent fields
left out), because the tag and every checksum are of those bytes.

**Tag.** The first two bytes of the SHA-256 of the start. A frame with
another tag was written after another header and is refused with a
message that says so. Two streams with the same header have the same
tag; the checksum tells them apart.

**Checksum.** Let `chain` be the SHA-256 of the start. For each frame,
`chain = SHA-256(chain, the frame up to its checksum)`, and the checksum
is the first four bytes of the new `chain`. A frame is accepted only
after exactly the bytes that came before it when it was written. A
damaged frame is accepted with a chance of about one in 2^32.

**Compressed body.** When the low bit of the second number is set, the
body is a varint (its length before compression, at most 64 MiB)
followed by one zlib stream or one Zstandard frame, as the header's
`codec` says. A writer compresses a body of 48 bytes or more when that
makes it smaller. Each body is compressed by itself.

**Limits.** A body is at most 16 MiB as stored and 64 MiB before
compression. A stream may use 4,096 different field names, each at most
1 MiB (the longest line a writer reads), and 65,536 different sets of
fields.

A body is never more than four times as long as the records it holds:
an event costs at most three bytes to name its shape, and a field at
most ten bytes more than it takes in the record. A reader uses this
before it inflates a compressed body: a body that declares more than
four times the bytes the reader may still give back, plus 1,024, is
refused as over the limit.

### The body

Writer and reader keep the same memory, which changes only as frames
pass:

* the **field names**, numbered from 0 in order of first use;
* the **shapes**: each a sorted list of field names, numbered from 0 in
  order of first use (a shape is the set of fields one record has);
* for each field, its **recent values**: up to 255 canonical JSON texts
  of at most 64 bytes, most recent first, and the **last new value**
  remembered;
* the **last time**, starting at 0.

The body is the events one after another. One event:

1. Its shape: varint `n`. If `n > 0`, shape `n - 1`. If `n = 0`, a new
   shape follows: varint count of fields, then each field as a varint
   `k`: field `k - 1` if `k > 0`; if `k = 0`, a new field name follows
   as varint length and UTF-8 bytes. The fields must be in sorted order
   without repeats, a new name must not be one already known, and the
   shape must not be one already known.
2. For each field of the shape, in order, its value:
   * the time field: zigzag varint of the time minus the last time
     (wrapping at 64 bits); the last time becomes this one;
   * any other field: varint `r`. If `r > 0`, the value at place
     `r - 1` of the field's recent values, which then moves to the
     front. If `r = 0`, a new value follows: varint `shared`, varint
     `length`, and `length` bytes. The value is the first `shared`
     bytes of the field's last new value followed by those bytes. It
     must be one JSON value in canonical form, exactly the bytes a
     writer sends: keys sorted, no spaces, no key twice, strings and
     numbers spelled as KUTE writes them. A reader parses each new
     value and writes it again to check this, which is one more pass
     over every new value. If it is at most 64
     bytes it goes to the front of the recent values (the 256th is
     dropped) and becomes the last new value.

A value longer than 64 bytes is sent whole each time. Nested objects in
a value have their keys sorted, as everywhere in canonical JSON.

A body must hold exactly the events the frame declares and no other
byte.

## What a reader refuses

| input | refused |
|---|---|
| not a stream, or a header a writer would not write | yes |
| cut inside a frame | yes |
| cut between frames, so that the closing frame is missing | yes, unless told to allow an open stream |
| a changed bit anywhere | yes (a frame: with a chance of 1 in 2^32 of not) |
| a frame missing, repeated or out of order | yes |
| a frame of a stream with another header | yes, by its tag |
| a frame of a stream with the same header and other frames before | yes, by its checksum |
| bytes after the closing frame | yes |
| more output than `--max-bytes` | yes, before the name or value that would pass it is built |
| a compressed frame that declares more than four times the output still allowed, plus 1,024 bytes | yes, before it is inflated |
| a field name longer than 1 MiB | yes |
| a frame whose checksum was worked out again and whose new values are JSON but not canonical JSON (spaces, unsorted or repeated keys, `1.0e0`, a needless escape) | yes |
| a frame whose checksum was worked out again and whose body points outside what the stream holds, is not records, or has bytes left over | yes |
| a stream rewritten as a whole, checksums and closing frame included | **no** |

After a refused frame a reader reads nothing more of that stream.

`kute events stream unpack --max-bytes` defaults to 1,000 times the size
of the stream, never less than 1 MiB and never more than 1 GiB, as for
`kute events unpack`. The library calls have no default.

`--allow-open` reads a stream that has no closing frame. Frames may be
missing from its end and nothing in the stream can show it; the report
says `"closed": false`.

## Adding to a stream from the command line

`kute events stream pack --open` leaves the closing frame out.
`kute events stream append STREAM INPUT` reads the whole stream to
rebuild the memory, then adds the events of INPUT as one frame at the
end of the file; `--close` writes the closing frame. This costs a read
of the whole stream for each frame added, and a process. It is there so
that the format can be used and checked from the command line; a sender
with many messages uses `StreamWriter`.

## Memory

Both sides hold, for each field, up to 255 values of at most 64 bytes;
every field name; and every shape. These have limits, and the limits
are not small:

* **Recent values**: 255 values of 64 bytes for each of 4,096 fields is
  about 67 MB of values at the very most, and more with bookkeeping. A
  stream with a dozen fields holds a few hundred kilobytes.
* **Shapes**: 65,536 shapes and 1,048,576 field uses in them, some tens
  of megabytes at the very most.
* **Field names**: a name is at most 1 MiB, and as JSON text up to six
  times that. A reader makes a name only after checking that the record
  it is in fits the limit, so all names together take no more than
  about twice the output limit. A writer has no output limit: its names
  are bounded by its input.
* **A compressed frame** is inflated whole, and so takes up to four
  times the output still allowed plus 1,024 bytes, and never more than
  64 MiB.
* **The output** is checked against the limit before each name or value
  is added, not after.
* **The stream itself**: `stream_unpack` and the command line hold the
  whole stream and the whole output in memory.

So a reader's memory is the stream, plus about seven times the output
limit at the very most, plus the fixed parts above. It is not "at most
the limit". An earlier state of this branch checked the limit only
after a name was built, and a stream of 578 bytes holding one name of
16,000,000 NUL bytes then took 452 MB under a limit of 1 MiB; the
same stream is now refused before its frame is inflated, and a test
holds it under 1 MiB of memory.

## Measured

`examples/ui-events/README.md` has the sizes on a made-up corpus of
interface events, against JSON, CBOR, MessagePack and hand-written
codings, with the losses listed.
