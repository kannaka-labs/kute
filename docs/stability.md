# What may change, and what is held

KUTE is before 1.0. Nothing here is a promise of the kind a 1.0 makes. This
page says, for each public surface, which of three classes it is in, so that
someone building on it knows what a new release may do to them.

| class | what a release may do | how you find out |
|---|---|---|
| **held** | Not change the meaning of anything already written or accepted. A break needs a new format or protocol version, a migration written down here, and the old vectors kept passing or explicitly retired. | A test in this repository fails first. |
| **provisional** | Change in a minor release (0.x to 0.y), never in a patch release. | The release notes list it. |
| **experimental** | Change or disappear in any release. | Assume it will. |

## Formats

| surface | class | notes |
|---|---|---|
| KVF vocabulary file, text form (`kvf_version` 0.1) | held | A vocabulary written by any release since v0.2.0 loads, verifies and keeps its digest. |
| Vocabulary digest (canonical JSON, SHA-256) | held | Reimplemented independently in `conformance/kvf_digest.py`, which CI runs against every recorded vocabulary. |
| Token sequence container (`.kute`), plain and compressed | held | Recorded sequences decode to the recorded bytes. Formats 1 and 2 stay readable; formats 3 and 4, which add a checksum, are what is written after v0.10.0 (see the changes below). |
| Token ids of a published vocabulary version | held | `kute evolve` only appends; a parent's ids keep their meaning in every child. |
| Compact vocabulary file (`.kvfb`) | provisional | Same content and digest as the text form; the byte layout may change. Keep the text form as the record. |
| Training and evolution rules (`generator` strings such as `kute evolve-3`) | provisional | A changed rule gets a new name. A vocabulary records the rule that made it, and stays valid; what may change is what a new training run produces from the same input. |
| Strict input normalization | provisional | Rejects duplicate keys and numbers that would not survive a round trip. Further rejections may be added. |
| Token envelope (`specifications/token-envelope`) | experimental | |

## Protocol

| surface | class | notes |
|---|---|---|
| Peer protocol messages (protocol number 2) | provisional | Peers that speak different numbers refuse each other in `HELLO`; there is no negotiation down. The number changes whenever a message changes. |
| Mutual TLS transport and fingerprint allow list | provisional | TLS 1.3 only. |
| Policy defaults (everything off unless asked for) | held | A release will not turn on giving vocabularies, answering queries, translating or accepting vocabularies by default. |
| Error codes | provisional | Codes may be added. |

## Command line

| surface | class | notes |
|---|---|---|
| `train`, `encode`, `decode`, `inspect`, `convert`, `export`, `evolve`, `benchmark`, `capabilities`: names and existing flags | provisional | Flags may be added. |
| JSON printed on standard output | provisional | Keys may be added; a consumer should ignore keys it does not know. |
| Exit status: 0 for success, 1 when a command fails, 2 when the command line itself is wrong (unknown command or flag, missing argument) | held | Finer exit codes do not exist yet; the error text on standard error is for people and is not a contract. |
| `discover` | provisional | The report's fields are still settling. |
| `peer serve`, `peer send`, `peer fingerprint` | provisional | Follows the protocol's class. |
| `mcp` | experimental | See `docs/mcp.md`. |
| `keygen`, `sign`, `verify`, the signature scheme, `peer serve --require-signature-from` | experimental | See `docs/signing.md`. |
| `serve --studio` | experimental | See `docs/studio.md`. |
| `serve --registry`, `serve --registry-only`, `fetch`, `GET /v1/vocabularies` | experimental | New in 0.9. See `docs/http.md`. |
| `predict`, `kute_discover::predict` | experimental | See `docs/predict.md`. |
| `shadow` | experimental | See `docs/shadow.md`. |
| `live`, `kute_discover::watch`, its checkpoint | experimental | See `docs/live.md`. |
| `events bins`, `events compare`, `kute_discover::change`, the file of bins | experimental | See `docs/grouped.md`. |
| `events`, the `KUTE-EV1` container, the `kute-events` crate | experimental | See `docs/events.md`. |
| `events stream`, the `KUTE-ES1` stream | experimental | See `docs/events-stream.md`. |
| `events group`, `events encode`, `--grouped-schema`, the `grouped-events` adapter, `kute_adapters::grouped` | experimental | See `docs/grouped.md`. |
| `signals`, the `KUTE-SG1` container, the `kute-signals` crate | experimental | See `docs/signals.md`. |
| `serve` (HTTP, `/v1/`) | experimental | See `docs/http.md`. A breaking change to the interface arrives as a new path version. |

## Libraries

| surface | class | notes |
|---|---|---|
| `kute` crate: `Engine`, `Vocabulary`, `Tokenizer`, training, encode, decode, verify | provisional | |
| `kute-types`, `kute-vocab` | provisional | |
| `kute-core`, `kute-bpe`, `kute-algorithms`, `kute-adapters` | provisional | Public so that backends and adapters can be written against them; expect more change here than in `kute`. |
| `kute-protocol` | provisional | `Policy` gains fields; build it with `..Policy::default()`. |
| `kute-discover` | provisional | |
| `kute-discover::live` | experimental | A prototype. Its counts are estimates with a stated error; see ADR-0036. |
| `kute-bench` | experimental | A tool for this repository, published so that reports can be reproduced. |
| Python package `kute-engine` (`kute.Engine`, `kute.Vocabulary`, `kute.discover`) | provisional | Tracks the Rust `kute` crate. |
| HRM adapter contract and plugin | experimental | An interface and one reference mapping. |
| `kute_hrm::compose` (bundle, permute-bundle, bind-chain) | experimental, research | Measured once, with a negative result: `docs/representations.md`. May be removed. |
| `backends/rustbpe` | experimental | A reference backend for comparison. |

Minimum supported Rust is 1.85 and is checked in CI. Raising it is a minor
release.

## Historical vectors

`specifications/kvf/vectors` holds vocabularies and sequences that are never
regenerated. The directory `v0.2.0` in it was written by the released v0.2.0
binary. On every commit:

- `crates/kute/tests/conformance.rs` loads every recorded vocabulary, runs
  its embedded test vectors, recomputes its digest and compares it with the
  recorded one; and decodes every recorded sequence and compares the result
  with the recorded bytes.
- `conformance/kvf_digest.py`, which shares no code with the Rust
  implementation, recomputes the digest of every recorded vocabulary.

All of them pass at this release, so no migration is needed for anything
written since v0.2.0. Files from v0.1.0 are not among the vectors and are
not covered.

## Changes since v0.10.0 that need action

Not yet released. Each change is given with what it costs.

- **Token containers end in a checksum, and KUTE 0.10 and earlier cannot
  read them.** `kute encode` now writes format 3 (format 4 with
  `--compress`): the old layout followed by eight bytes, the start of the
  SHA-256 of everything before them, header included. A reader refuses
  a container in which one bit changed, or whose header was rewritten to
  name another vocabulary, version or digest. Every release still reads
  formats 1 and 2. What it costs: eight bytes a container; one hash of
  the container on writing and reading; and a reader that has not been
  updated answers "missing KUTE magic" to a new file. For such readers,
  `kute encode --old-format` writes formats 1 and 2 as before. Rust:
  `TokenSequence::to_bytes` and `to_bytes_compressed` write the new
  formats; `to_bytes_unchecked` and `to_bytes_compressed_unchecked`
  write the old ones; `TokenSequence::container_format` says which a
  file is. Python `Engine.pack` writes the new formats. `kute mcp`
  returns format 4. The peer protocol still carries format 2, so peers
  of different releases keep talking; a container in a protocol message
  is covered by the receipt (the SHA-256 of what was decoded) and not by
  this checksum.
- **What the checksum is not.** It is made without a key. It catches
  damage, and a rewrite that leaves the checksum alone. Someone who
  rewrites a container and works the checksum out again produces a file
  that reads as valid. And it says nothing about files in formats 1 and
  2, which are read as before: a format 1 file has no check of its
  content, a format 2 file none of its header. `kute decode` prints the
  format it read (`container.checked`), and `--require-checksum`
  refuses formats 1 and 2. A checked file can be made into an unchecked
  one: take off its last eight bytes and change its format number from
  3 to 1, or 4 to 2, and it is a well-formed old file whose ids and
  header can then be changed. `kute decode` reads it, because it reads
  old files by default; it now prints a warning on standard error for
  every format 1 or 2 file it reads, which scripts that treat any
  output on standard error as failure will notice. Only
  `--require-checksum` refuses such a file. Making that the default,
  with an option to allow old files, is a decision not yet taken.
- **`kute decode` has a default limit.** Without `--max-bytes` it
  refuses a container that decodes to more than 1,000 times the size of
  the file, never less than 1 MiB and never more than 1 GiB; without
  `--max-units` the unit limit is the same number. It had no limit. A
  very repetitive input can honestly decode to more than 1,000 times its
  container, and any output above 1 GiB is over the ceiling: both now
  need `--max-bytes N`, and the refusal says so. The limit is on output and not on
  memory: decoding holds four bytes for every token beside the output,
  so a container of one-byte tokens takes about six times its output in
  memory (measured: 607 MB at the peak for 100 MB of output from a
  969 KB file, no option given), and the default still allows 1,000
  times the file up to 1 GiB. For files from an unknown source give
  `--max-bytes` a number you can afford. `--max-units` alone no
  longer lifts every limit. The report gains `container`, `max_bytes`
  and `max_units`. The library calls are unchanged and have no default.
- **`kute events unpack --max-bytes` defaults to the same rule, not
  4 GiB.** A container that unpacks to more than 1,000 times its size
  (a hundred thousand identical records will) or to more than 1 GiB
  needs the option.
- **`byte_exact` in an events container is false for a source with an
  empty line.** It was `true` when the only difference was an empty
  line between two records. The container format is unchanged, so a
  container packed by 0.10 or earlier keeps its flag, right or wrong;
  compare the unpacked file with the source, or pack again. A consumer
  that relied on `true` for such sources will now see `false`.
- **An events container may say `"format": 2`, and KUTE 0.10 and
  earlier refuse it.** `kute events pack` now stores whole numbers, and
  names that are one text followed by a number, as numbers or as their
  differences when that is smaller, and says which entity an event
  belongs to as a difference when that is smaller. A container that
  uses any of these is format 2; one that uses none is still format 1.
  `kute events pack --old-format` writes format 1 always. Both are
  read. Rust: `Column` has a new field `text`, `Kind` a new variant
  `Whole`, and `Header.format` may be 2, so code that builds a `Column`
  or matches on `Kind` has to be changed; `pack_options` is new and
  `pack` and `pack_with` keep their signatures. The Python binding's
  `pack` writes format 2 where it applies and was not built or tested
  with this change.
- **New: `kute events stream`** (`pack`, `append`, `unpack`, `inspect`)
  and `kute_events::stream`. Nothing existing changes. A frame of a
  stream is read only after every frame before it; see
  `docs/events-stream.md` for what that costs.

## Changes since v0.9.4 that need action

- `kute serve --tls-cert --tls-key --tls-client-ca` (and `--allow`,
  `--tls-handshake-timeout`, `--tls-ca`) and `--tls-cert --tls-key --tls-ca` on `kute fetch` and
  `kute job` are new; without them everything is as it was, except the
  words of two refusals: an `https://` address, and a start on an
  address that is not loopback.
- A service with both `--registry` and `--jobs-dir` lists and gives
  what its jobs trained, without a restart; it listed only what it was
  started with, for as long as it runs. Entries from jobs carry
  `trained_by`. A registry downstream that names it as an upstream
  passes those files on. Rust: `jobs::Jobs::trained`,
  `jobs::Jobs::file_by_digest`.
- `GET /v1/capabilities` has a new field, `tls`. What `kute serve`
  prints at start has `tls` and `callers_answered`.
- Rust, `kute-cli` as a library: `registry::parse_url` returns a
  `registry::Target` and not a pair, and `registry::request` takes one
  in place of an authority, with a path that is under the target's own.
  `http::Options` has a new field, `tls` (`None` is the service as it
  was). New: `registry::client_identity`, `http::Tls`.
- `kute fetch` and `kute job` over `https`: a connection the service
  ends with a TLS alert is reported with the alert's reason.
- Rust, `kute-protocol`: `tls::accept_by` and `tls::connect_by` (a
  handshake with a deadline), `Secured::socket`, `Secured::close`, and
  `tls::ServerConfig` and `tls::ClientConfig` by name. Nothing changed
  for `accept` and `connect`.

## Changes since v0.9.3 that need action

- `DELETE /v1/jobs/{id}` withdraws a waiting job; it was answered `405`.
  A job's `state` can now be `withdrawn`, with `finished_unix` set and
  no `started_unix`: a reader that takes any finished job without an
  error for a trained one needs to look at `state`.
- `kute job` is a new command. Rust, `kute-cli` as a library: a new
  module `job`, and `registry::request`.
- `kute serve --vocab-dir DIR` is new and off unless given.
- `kute fetch --mirror DIR`, `--max-files` and `--max-total-bytes` are
  new. Rust: `registry::mirror`, `registry::MirrorLimits`.
- `kute fetch`: a connection that fails while an answer is read is
  reported as failed, with the kind of failure, where it was reported
  as "no complete answer in time". Only running out of time says that
  now.

## Changes since v0.9.2 that need action

- Python `Engine.unpack`, `translate` and `inspect_container` are new
  and read at most 16,777,216 units by default (`max_units=`,
  `max_tokens=`): a container can claim a thousand times what it weighs.
- Rust, `kute-cli` as a library: `http::Options` has a new field,
  `jobs` (`None` is the service as it was). `kute serve --jobs-dir` is
  new and off unless given.
- Rust, `kute-discover`: `HeldOutPattern` has a new field,
  `evidence_bits`. Code that builds one by naming its fields needs it;
  JSON written before reads with the field absent.
- Studio has a ninth view, Jobs, between Peer and Reports. Anything
  that picks a view by its position needs the new order.
- **Python `kute.signals_unpack` reads at most 16,777,216 values by
  default, not 134,217,728.** This is the command line's default. A
  container with more needs `max_values=`. The old default let a small
  container of compressed zeros ask a caller for several gigabytes.

## Changes since v0.9.1 that need action

None for the command line: `--status-file` and `--peer-status` are new
and off unless given. Rust: `kute-cli`'s `http::Options` has a new
field, `peer_status` (`None` is the service as it was), and
`kute_protocol::Session` gains `serve_observed`; `serve` is unchanged.
Studio has an eighth view, Peer, and its "Not here" list no longer
names peer status.

## Changes since v0.9.0 that need action

- **`kute fetch --max-bytes` defaults to 64 MiB, not 256 MiB.** A
  vocabulary file larger than that now needs the option.
- **`kute fetch` reports and errors are worded for several registries.**
  The report gains `registries_passed_over` (empty with one registry)
  and, since the same release, `signatures_in_the_file` and
  `signatures_in_the_file_means`. A failure now reads `nothing was
  written. <registry>: <why>` for each registry asked; the reason
  inside is worded as before. With one `--from`, `--list` prints what
  it did, plus `says_it_asks`; with several it prints `registries`, a
  row each.
- **The registry listing has two new fields**, `upstreams` and
  `upstream_files_need_a_trusted_signature`. A registry started without
  `--upstream` behaves as in 0.9.0.
- **Rust, `kute-cli` as a library:** `registry::fetch` and
  `registry::list` take `&[String]` where they took `&str`, and
  `http::Options` has a new field, `federation` (`None` is the service
  as it was; `..Default::default()` already gives that).

## Changes since v0.8.1 that need action

- **`kute_protocol::Message::SymbolPropose` has a new field,
  `signatures`.** Rust code that builds the variant must give it
  (`signatures: vec![]` is the message as it was), and code that matches
  it in full must name it or use `..`. On the wire nothing changes for a
  proposal without signatures, and the protocol number is still 2.
- **A peer with a vocabulary check no longer refuses every proposal.**
  `Peer::require_vocabulary_check` used to make proposals fail outright;
  now a proposal that carries signatures is derived and put to the
  check. A check that looks only at content, and not at who signed,
  will now pass a proposed vocabulary it would pass if sent whole.
  `kute peer serve --require-signature-from` may be combined with
  `--accept-proposals`; it takes proposals only when both are given.
- **The crates are on Rust edition 2024.** The minimum compiler is
  unchanged (1.85). Nothing changes for code that depends on them.
- **`kute serve` prints two more keys** when it starts (`registry`,
  `operations`), and `GET /v1/capabilities` has `registry`. Additions
  only.
- Nothing changes in a file format: vocabularies, token sequences, and
  event and signal containers written by 0.8.1 are read as before, and
  Zstandard stays the default codec.

## Changes since v0.7.0 that need action

- **`kute-events` and `kute-signals` compile C by default**, for
  Zstandard through the `zstd` crate. Since 0.8.1 that is a feature,
  `zstd`, on unless turned off: with `default-features = false` the two
  libraries are Rust only, write zlib, and refuse a Zstandard container
  by name. Corrected in 0.8.1: this note said in 0.8.0 that building
  `kute-cli` had come to need a C compiler. It already did in 0.7.0,
  through `ring` for TLS, and still does with the feature off.
- **A signal container may name its codec** (0.8.1). One written with
  zlib carries `"codec":"zlib"` in its header; 0.8.0 does not know the
  field and reports such a container as damaged. Containers written
  with Zstandard are byte for byte what 0.8.0 wrote.
- **A vocabulary file may carry signatures**, and one with more than 16,
  or with an overlong field in one, is refused. Signatures are outside
  the digest: signing changes no digest, and the engine checks none
  (`kute verify` does).
- **`kute_hrm::inner_product` sums in `f64`.** Similarities can differ
  from v0.7.0 in the last digits; the stated tolerance is 1e-4.
- **Vocabularies trained by this release have new digests**, as with
  every release: the generator string is part of the digest. The tokens
  are the same.
- Everything added in this release (`kute serve`, `kute events`,
  `kute signals`, `kute live`, `kute shadow`, `kute predict`, signing) is
  experimental: its formats (`KUTE-EV1`, `KUTE-SG1`, signature files,
  checkpoints) may change before 1.0.

## Changes since v0.6.0 that need action

- **Evolved vocabularies** made by this release record their parent by
  digest (`kute evolve-3`), not by a copy of the parent's history. Older
  evolved vocabularies stay valid and keep their digests. Anything that read
  `provenance.training.parent_training` must read `evolved_from` instead.
- **`kute peer serve` and `kute peer send`** refuse to run without TLS
  unless `--insecure-plain` is given.
- **A listening peer gives nothing by default.** Serving vocabularies,
  answering symbol queries and translating each need their flag
  (`--give-vocabularies`, `--answer-queries`, `--translate`) or `Policy`
  field.
- **The peer protocol number is 2.** A v0.6.0 peer and this one refuse each
  other.
- **Strict JSON input** rejects duplicate keys and numbers that cannot be
  represented exactly, which earlier releases accepted and rounded. The
  adapter option `strict=false` restores the earlier behaviour (ADR-0029).
- **A few JSON numbers canonicalize differently.** Decimals are now parsed
  so that they survive a round trip exactly; a number whose last digit
  earlier releases changed is now kept. Documents containing such numbers
  give different canonical bytes, and so different tokens, than under 0.6.
