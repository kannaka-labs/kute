//! Complete event records in small frames: the header once, then frames.
//!
//! A container from [`crate::pack`] names every column in its header, so
//! one event costs more than a kilobyte. A stream says what it is once and
//! then sends frames of one or more events. Writer and reader keep the
//! same small memory of what has passed (the field names, the sets of
//! fields a record has, and the values each field held lately), and a
//! frame says "the same as before" in a byte where it can.
//!
//! ```text
//! start:  "KUTE-ES1\n"  length of header (4 bytes, little-endian)  header (JSON)
//! frame:  varint(length of body)  varint(events * 2 + compressed)
//!         tag (2 bytes)  body  checksum (4 bytes)
//! close:  a frame of no events whose body is varint(events in the
//!         stream) and the first 8 bytes of the SHA-256 of the records
//! ```
//!
//! The tag is the first two bytes of the SHA-256 of the start. The
//! checksum is the first four bytes of the SHA-256 of everything so far:
//! the start, every frame before this one, and this frame up to the
//! checksum. A frame is therefore accepted only after exactly the frames
//! that came before it when it was written. It is a checksum and not a
//! signature: whoever can rewrite a frame can work it out again.
//!
//! The full format is in `docs/events-stream.md`.

use crate::{compress, damaged, expand, invalid, put_varint, sorted, unzigzag, whole_number, zigzag, Codec, Column, Kind, Varints, MAX_COLUMNS, MAX_LINE_BYTES};
use kute_types::{KuteError, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, VecDeque};

/// First bytes of a stream.
pub const STREAM_MAGIC: &[u8; 9] = b"KUTE-ES1\n";
/// Most bytes of body in one frame, as stored.
pub const MAX_FRAME_BYTES: usize = 16 << 20;
/// Most bytes of body in one frame before compression.
pub const MAX_FRAME_RAW_BYTES: usize = 64 << 20;
/// Values a field remembers, most recent first.
pub const RECENT_VALUES: usize = 255;
/// A value longer than this is sent whole each time and not remembered.
pub const MAX_REMEMBERED_BYTES: usize = 64;
/// Most different sets of fields a stream may use.
pub const MAX_SHAPES: usize = 1 << 16;
/// Most field names in all those sets together.
const MAX_SHAPE_USES: usize = 1 << 20;
/// Most bytes in one field name. A writer reads lines of at most
/// [`MAX_LINE_BYTES`], so it never sends a longer one.
pub const MAX_NAME_BYTES: usize = MAX_LINE_BYTES;
/// A frame's body is never more than this many times the records it
/// holds, plus [`FRAME_SLACK_BYTES`]: an event costs at most three bytes
/// to name its set of fields, and a field at most ten bytes more than it
/// takes in the record. A reader uses it to refuse a compressed frame
/// before inflating it.
pub const FRAME_BODY_PER_RECORD_BYTE: u64 = 4;
/// See [`FRAME_BODY_PER_RECORD_BYTE`].
pub const FRAME_SLACK_BYTES: u64 = 1024;
/// Most bytes of stream header.
const MAX_STREAM_HEADER_BYTES: usize = 1 << 16;
/// A body shorter than this is not worth compressing.
const COMPRESS_FROM: usize = 48;
const TAG_BYTES: usize = 2;
const CHECK_BYTES: usize = 4;
const END_DIGEST_BYTES: usize = 8;

/// What a stream says about itself, once.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StreamHeader {
    pub format: u32,
    /// The field holding the time, a whole number, sent as the difference
    /// from the event before. Without it every field is sent the same way.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_field: Option<String>,
    /// How the body of a frame is compressed when that makes it smaller.
    /// Absent: never compressed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub codec: Option<Codec>,
}

/// What is known about a stream after writing or reading it.
#[derive(Clone, Debug, Serialize)]
pub struct StreamReport {
    pub header: StreamHeader,
    pub events: u64,
    /// Frames of events; the closing frame is not counted.
    pub frames: u64,
    /// Whether the closing frame was written or read.
    pub closed: bool,
    /// Bytes of the stream: start, frames and closing frame.
    pub stream_bytes: u64,
    /// Bytes of the start alone.
    pub start_bytes: u64,
    /// Bytes of the records as canonical JSON Lines.
    pub canonical_bytes: u64,
}

/// The values a field held lately, most recent first.
#[derive(Clone, Default)]
struct Recent {
    values: VecDeque<Vec<u8>>,
    /// The last value sent whole and remembered: the next whole value is
    /// sent as what it shares with this one and the rest.
    last: Vec<u8>,
}

impl Recent {
    fn remember(&mut self, text: &[u8]) {
        if text.len() <= MAX_REMEMBERED_BYTES {
            self.values.push_front(text.to_vec());
            self.values.truncate(RECENT_VALUES);
            self.last = text.to_vec();
        }
    }

    fn bring_forward(&mut self, position: usize) {
        if position > 0 {
            let value = self.values.remove(position).expect("a position inside the list");
            self.values.push_front(value);
        }
    }
}

struct Key {
    name: String,
    /// The name as a JSON string.
    text: Vec<u8>,
    recent: Recent,
}

/// What writer and reader both hold. It changes only by frames, in the
/// same way on both sides.
struct State {
    header: StreamHeader,
    start_bytes: u64,
    stream_bytes: u64,
    tag: [u8; TAG_BYTES],
    chain: [u8; 32],
    keys: Vec<Key>,
    key_index: HashMap<String, u32>,
    shapes: Vec<Vec<u32>>,
    shape_index: HashMap<Vec<u32>, u32>,
    shape_uses: usize,
    last_time: i64,
    events: u64,
    frames: u64,
    canonical: Sha256,
    canonical_bytes: u64,
    closed: bool,
    /// Set when a frame failed half way: the memory may no longer match
    /// the other side's, so nothing more is written or read.
    failed: bool,
}

fn start_bytes(header: &StreamHeader) -> Result<Vec<u8>> {
    if header.format != 1 {
        return Err(KuteError::Unsupported(format!("event stream format {}", header.format)));
    }
    if header.time_field.as_deref() == Some("") {
        return Err(KuteError::InvalidConfig("the time field must be named, or left out".into()));
    }
    if let Some(codec) = header.codec {
        if !codec.available() {
            return Err(KuteError::InvalidConfig("this build has no Zstandard: build with the `zstd` feature, or use zlib".into()));
        }
    }
    let text = serde_json::to_vec(header)?;
    let mut out = STREAM_MAGIC.to_vec();
    out.extend_from_slice(&(text.len() as u32).to_le_bytes());
    out.extend_from_slice(&text);
    Ok(out)
}

impl State {
    fn new(header: StreamHeader, start: &[u8]) -> Self {
        let chain: [u8; 32] = Sha256::digest(start).into();
        Self {
            header,
            start_bytes: start.len() as u64,
            stream_bytes: start.len() as u64,
            tag: [chain[0], chain[1]],
            chain,
            keys: Vec::new(),
            key_index: HashMap::new(),
            shapes: Vec::new(),
            shape_index: HashMap::new(),
            shape_uses: 0,
            last_time: 0,
            events: 0,
            frames: 0,
            canonical: Sha256::new(),
            canonical_bytes: 0,
            closed: false,
            failed: false,
        }
    }

    fn report(&self) -> StreamReport {
        StreamReport {
            header: self.header.clone(),
            events: self.events,
            frames: self.frames,
            closed: self.closed,
            stream_bytes: self.stream_bytes,
            start_bytes: self.start_bytes,
            canonical_bytes: self.canonical_bytes,
        }
    }

    fn usable(&self) -> Result<()> {
        if self.failed {
            return Err(damaged("an earlier frame of this stream failed; nothing after it can be trusted"));
        }
        if self.closed {
            return Err(invalid("the stream is closed"));
        }
        Ok(())
    }

    fn new_key(&mut self, name: &str) -> Result<u32> {
        if self.keys.len() >= MAX_COLUMNS {
            return Err(invalid(format!("more than {MAX_COLUMNS} different field names in one stream")));
        }
        let id = self.keys.len() as u32;
        self.keys.push(Key { name: name.to_string(), text: serde_json::to_vec(name)?, recent: Recent::default() });
        self.key_index.insert(name.to_string(), id);
        Ok(id)
    }

    fn new_shape(&mut self, shape: Vec<u32>) -> Result<u32> {
        if self.shapes.len() >= MAX_SHAPES || self.shape_uses + shape.len() > MAX_SHAPE_USES {
            return Err(invalid(format!("more than {MAX_SHAPES} different sets of fields in one stream, or more than {MAX_SHAPE_USES} field names in them")));
        }
        let id = self.shapes.len() as u32;
        self.shape_uses += shape.len();
        self.shape_index.insert(shape.clone(), id);
        self.shapes.push(shape);
        Ok(id)
    }

    /// Close one frame: tag, body and checksum after the two numbers, and
    /// the chain moved on.
    fn seal(&mut self, events: u64, compressed: bool, body: &[u8]) -> Vec<u8> {
        let mut frame = Vec::with_capacity(body.len() + 16);
        put_varint(&mut frame, body.len() as u64);
        put_varint(&mut frame, events << 1 | u64::from(compressed));
        frame.extend_from_slice(&self.tag);
        frame.extend_from_slice(body);
        self.chain = Sha256::new().chain_update(self.chain).chain_update(&frame).finalize().into();
        frame.extend_from_slice(&self.chain[..CHECK_BYTES]);
        self.stream_bytes += frame.len() as u64;
        frame
    }

    fn end_body(&self) -> Vec<u8> {
        let mut body = Vec::new();
        put_varint(&mut body, self.events);
        body.extend_from_slice(&self.canonical.clone().finalize()[..END_DIGEST_BYTES]);
        body
    }
}

/// Writes a stream a frame at a time.
pub struct StreamWriter {
    state: State,
}

impl StreamWriter {
    /// A new stream, and its first bytes: send or store them before any
    /// frame.
    pub fn new(header: StreamHeader) -> Result<(Self, Vec<u8>)> {
        let start = start_bytes(&header)?;
        Ok((Self { state: State::new(header, &start) }, start))
    }

    /// Take up a stream where it stopped: read what there is of it, which
    /// must be whole frames and not closed, and go on from there. Reading
    /// costs the whole stream each time; a sender that stays running keeps
    /// its writer instead.
    pub fn resume(stream: &[u8], max_bytes: u64) -> Result<Self> {
        let (mut reader, mut at) = StreamReader::open(stream)?;
        let mut scratch = Vec::new();
        while at < stream.len() {
            scratch.clear();
            at += reader.read_frame(&stream[at..], &mut scratch, max_bytes)?;
        }
        if reader.state.closed {
            return Err(invalid("the stream is closed: nothing can be added to it"));
        }
        Ok(Self { state: reader.state })
    }

    /// One frame holding the events of `source` (JSON Lines, one object
    /// per event, blank lines skipped). A line that cannot be kept exactly
    /// is an error naming it, and nothing is written.
    pub fn frame(&mut self, source: &[u8]) -> Result<Vec<u8>> {
        self.state.usable()?;
        // First everything that can be wrong with the input, so that a bad
        // line leaves the stream as it was.
        let mut records = Vec::new();
        for (n, line) in source.split(|&b| b == b'\n').enumerate() {
            let n = n + 1;
            if line.iter().all(|b| b.is_ascii_whitespace()) {
                continue;
            }
            if line.len() > MAX_LINE_BYTES {
                return Err(invalid(format!("line {n}: longer than 1 MiB")));
            }
            let (value, canonical) = kute_adapters::canonical_json(line, &format!("line {n}"))?;
            let object = value.as_object().ok_or_else(|| invalid(format!("line {n}: not a JSON object")))?;
            if let Some(field) = &self.state.header.time_field {
                if let Some(v) = object.get(field) {
                    if whole_number(v, &serde_json::to_vec(v)?).is_none() {
                        return Err(invalid(format!("line {n}: field {field:?} is not a whole number written as an integer; choose a finer time unit")));
                    }
                }
            }
            records.push((value, canonical));
        }
        if records.is_empty() {
            return Err(invalid("no events: a frame holds at least one"));
        }
        let made = self.encode(&records);
        if made.is_err() {
            self.state.failed = true;
        }
        made
    }

    fn encode(&mut self, records: &[(serde_json::Value, Vec<u8>)]) -> Result<Vec<u8>> {
        let state = &mut self.state;
        let mut body = Vec::new();
        for (value, canonical) in records {
            let object = value.as_object().expect("checked to be an object");
            let mut names: Vec<&String> = object.keys().collect();
            names.sort();
            let known: Option<Vec<u32>> = names.iter().map(|k| state.key_index.get(k.as_str()).copied()).collect();
            let shape = match known.as_ref().and_then(|ids| state.shape_index.get(ids)) {
                Some(&id) => {
                    put_varint(&mut body, u64::from(id) + 1);
                    state.shapes[id as usize].clone()
                }
                None => {
                    put_varint(&mut body, 0);
                    put_varint(&mut body, names.len() as u64);
                    let mut shape = Vec::with_capacity(names.len());
                    for name in &names {
                        match state.key_index.get(name.as_str()) {
                            Some(&id) => {
                                put_varint(&mut body, u64::from(id) + 1);
                                shape.push(id);
                            }
                            None => {
                                put_varint(&mut body, 0);
                                put_varint(&mut body, name.len() as u64);
                                body.extend_from_slice(name.as_bytes());
                                shape.push(state.new_key(name)?);
                            }
                        }
                    }
                    state.new_shape(shape.clone())?;
                    shape
                }
            };
            for (name, &id) in names.iter().zip(&shape) {
                let v = &object[name.as_str()];
                if state.header.time_field.as_deref() == Some(name.as_str()) {
                    let t = v.as_i64().expect("checked to be a whole number");
                    put_varint(&mut body, zigzag(t.wrapping_sub(state.last_time)));
                    state.last_time = t;
                    continue;
                }
                let text = serde_json::to_vec(&sorted(v))?;
                let recent = &mut state.keys[id as usize].recent;
                let seen = if text.len() <= MAX_REMEMBERED_BYTES { recent.values.iter().position(|old| *old == text) } else { None };
                match seen {
                    Some(position) => {
                        put_varint(&mut body, position as u64 + 1);
                        recent.bring_forward(position);
                    }
                    None => {
                        let shared = recent.last.iter().zip(&text).take_while(|(a, b)| a == b).count();
                        put_varint(&mut body, 0);
                        put_varint(&mut body, shared as u64);
                        put_varint(&mut body, (text.len() - shared) as u64);
                        body.extend_from_slice(&text[shared..]);
                        recent.remember(&text);
                    }
                }
            }
            state.canonical.update(canonical);
            state.canonical.update(b"\n");
            state.canonical_bytes += canonical.len() as u64 + 1;
        }
        if body.len() > MAX_FRAME_RAW_BYTES {
            return Err(invalid("the frame is larger than 64 MiB: send the events in smaller frames"));
        }
        let mut compressed = false;
        if let Some(codec) = state.header.codec {
            if body.len() >= COMPRESS_FROM {
                let mut packed = Vec::new();
                put_varint(&mut packed, body.len() as u64);
                packed.extend_from_slice(&compress(&body, codec)?);
                if packed.len() < body.len() {
                    body = packed;
                    compressed = true;
                }
            }
        }
        if body.len() > MAX_FRAME_BYTES {
            return Err(invalid("the frame is larger than 16 MiB: send the events in smaller frames"));
        }
        state.events += records.len() as u64;
        state.frames += 1;
        Ok(state.seal(records.len() as u64, compressed, &body))
    }

    /// The closing frame. A reader that sees it knows the stream is whole:
    /// it carries the number of events and a digest of the records.
    pub fn close(&mut self) -> Result<Vec<u8>> {
        self.state.usable()?;
        let body = self.state.end_body();
        let frame = self.state.seal(0, false, &body);
        self.state.closed = true;
        Ok(frame)
    }

    pub fn report(&self) -> StreamReport {
        self.state.report()
    }
}

/// Reads a stream a frame at a time.
pub struct StreamReader {
    state: State,
}

impl StreamReader {
    /// Read the start of a stream. Returns the reader and how many bytes
    /// the start took; the frames follow.
    pub fn open(stream: &[u8]) -> Result<(Self, usize)> {
        let fixed = STREAM_MAGIC.len() + 4;
        if stream.len() < fixed || &stream[..STREAM_MAGIC.len()] != STREAM_MAGIC {
            return Err(damaged("not an event stream"));
        }
        let length = u32::from_le_bytes(stream[STREAM_MAGIC.len()..fixed].try_into().expect("four bytes")) as usize;
        if length > MAX_STREAM_HEADER_BYTES || length > stream.len() - fixed {
            return Err(damaged("the stream header is longer than the stream or than 64 KiB"));
        }
        let header: StreamHeader = serde_json::from_slice(&stream[fixed..fixed + length]).map_err(|e| damaged(format!("stream header: {e}")))?;
        // The same bytes the writer made, or the tag and every checksum
        // would be of something else.
        if start_bytes(&header)? != stream[..fixed + length] {
            return Err(damaged("the stream header is not written the way a writer writes it"));
        }
        Ok((Self { state: State::new(header, &stream[..fixed + length]) }, fixed + length))
    }

    /// Read the frame at the start of `bytes`, add its records to `out` as
    /// canonical JSON Lines, and return how many bytes the frame took.
    /// `max_bytes` is the most the whole stream may give back. Nothing of
    /// a frame is used before its tag and checksum have been checked.
    pub fn read_frame(&mut self, bytes: &[u8], out: &mut Vec<u8>, max_bytes: u64) -> Result<usize> {
        if self.state.failed {
            return Err(damaged("an earlier frame of this stream failed; nothing after it can be trusted"));
        }
        if self.state.closed {
            return Err(damaged("bytes after the closing frame"));
        }
        let number = self.state.frames + 1;
        let cut = || damaged(format!("the stream ends inside frame {number}"));
        // The two numbers, read by hand so that a cut is told from damage.
        let mut head = Varints { bytes: &bytes[..bytes.len().min(20)], at: 0, column: "a frame's head" };
        let length = head.next().map_err(|e| if head.at >= bytes.len() { cut() } else { e })?;
        let counted = head.next().map_err(|e| if head.at >= bytes.len() { cut() } else { e })?;
        let length = usize::try_from(length).ok().filter(|&n| n <= MAX_FRAME_BYTES).ok_or_else(|| damaged(format!("frame {number} declares a body larger than 16 MiB")))?;
        let body_at = head.at + TAG_BYTES;
        let end = body_at + length + CHECK_BYTES;
        if bytes.len() < end {
            return Err(cut());
        }
        if bytes[head.at..body_at] != self.state.tag {
            self.state.failed = true;
            return Err(damaged(format!("frame {number} carries the tag of another stream: it was written after a different header")));
        }
        let chain: [u8; 32] = Sha256::new().chain_update(self.state.chain).chain_update(&bytes[..end - CHECK_BYTES]).finalize().into();
        if bytes[end - CHECK_BYTES..end] != chain[..CHECK_BYTES] {
            self.state.failed = true;
            return Err(damaged(format!("frame {number} fails its checksum: it is damaged, or it is not the frame that follows the ones before it")));
        }
        let (events, compressed) = (counted >> 1, counted & 1 == 1);
        let body = &bytes[body_at..body_at + length];
        let done = if events == 0 { self.read_close(compressed, body) } else { self.decode(events, compressed, body, out, max_bytes) };
        if let Err(e) = done {
            self.state.failed = true;
            return Err(e);
        }
        self.state.chain = chain;
        self.state.stream_bytes += end as u64;
        Ok(end)
    }

    fn read_close(&mut self, compressed: bool, body: &[u8]) -> Result<()> {
        if compressed || body != self.state.end_body() {
            return Err(damaged("the closing frame does not match the events read: their number or their digest differs"));
        }
        self.state.closed = true;
        Ok(())
    }

    fn decode(&mut self, events: u64, compressed: bool, stored: &[u8], out: &mut Vec<u8>, max_bytes: u64) -> Result<()> {
        let state = &mut self.state;
        let number = state.frames + 1;
        let inflated;
        let body = if compressed {
            let codec = state.header.codec.ok_or_else(|| damaged(format!("frame {number} is compressed in a stream that names no codec")))?;
            let mut head = Varints { bytes: stored, at: 0, column: "a frame" };
            let raw = head.next()?;
            if raw > MAX_FRAME_RAW_BYTES as u64 {
                return Err(damaged(format!("frame {number} declares more than 64 MiB before compression")));
            }
            // Before anything is inflated: a body of this size holds more
            // records than the reader was told to give back, or it is not
            // a body a writer makes.
            let left = max_bytes.saturating_sub(state.canonical_bytes);
            if raw > left.saturating_mul(FRAME_BODY_PER_RECORD_BYTE).saturating_add(FRAME_SLACK_BYTES) {
                return Err(KuteError::LimitExceeded(format!("the stream unpacks to more than {max_bytes} bytes: frame {number} declares {raw} bytes before compression")));
            }
            let column = Column { name: format!("frame {number}"), kind: Kind::Json, text: None, codec, raw, stored: (stored.len() - head.at) as u64 };
            inflated = expand(&stored[head.at..], &column)?;
            inflated.as_slice()
        } else {
            stored
        };
        // An event takes at least the byte that names its set of fields.
        if events > body.len() as u64 {
            return Err(damaged(format!("frame {number} declares more events than its bytes can hold")));
        }
        let started = out.len();
        // Whether the records so far, and `more` bytes about to be added,
        // are within the limit. Asked before anything long is built or
        // added, so that a frame cannot take memory first and be refused
        // afterwards.
        let before = state.canonical_bytes;
        let room = |out: &Vec<u8>, more: usize| -> Result<()> {
            let total = before.saturating_add((out.len() - started) as u64).saturating_add(more as u64);
            if total > max_bytes {
                return Err(KuteError::LimitExceeded(format!("the stream unpacks to more than {max_bytes} bytes")));
            }
            Ok(())
        };
        let mut reader = Varints { bytes: body, at: 0, column: "a frame" };
        let size = |n: u64, reader: &Varints| -> Result<usize> { usize::try_from(n).ok().filter(|&n| n <= reader.bytes.len() - reader.at).ok_or_else(|| damaged(format!("frame {number} ends early"))) };
        for _ in 0..events {
            let shape = match reader.next()? {
                0 => {
                    let count = usize::try_from(reader.next()?).ok().filter(|&n| n <= MAX_COLUMNS).ok_or_else(|| damaged("a set of fields names more fields than a stream may have"))?;
                    let mut shape = Vec::with_capacity(count);
                    // What the names of this set will take in the record
                    // that follows: each name as JSON text and a colon.
                    let mut owed = 0usize;
                    for _ in 0..count {
                        let id = match reader.next()? {
                            0 => {
                                let length = size(reader.next()?, &reader)?;
                                if length > MAX_NAME_BYTES {
                                    return Err(damaged("a field name is longer than a line may be"));
                                }
                                // A name is in the record at least as it
                                // is, in quotes. Checked before its JSON
                                // text is made, which can be six times as long.
                                room(out, owed.saturating_add(length + 3))?;
                                let name = std::str::from_utf8(&reader.bytes[reader.at..reader.at + length]).map_err(|_| damaged("a field name is not UTF-8"))?;
                                reader.at += length;
                                if state.key_index.contains_key(name) {
                                    return Err(damaged("a field name is sent as new a second time"));
                                }
                                state.new_key(name).map_err(|e| damaged(e.to_string()))?
                            }
                            n => u32::try_from(n - 1).ok().filter(|&id| (id as usize) < state.keys.len()).ok_or_else(|| damaged("a set of fields points outside the field names"))?,
                        };
                        owed = owed.saturating_add(state.keys[id as usize].text.len() + 1);
                        room(out, owed)?;
                        shape.push(id);
                    }
                    // Sorted by name and without repeats, as a writer sends
                    // them, and not a set the reader already has.
                    if shape.windows(2).any(|pair| state.keys[pair[0] as usize].name >= state.keys[pair[1] as usize].name) {
                        return Err(damaged("a set of fields is not sorted, or names one twice"));
                    }
                    if state.shape_index.contains_key(&shape) {
                        return Err(damaged("a set of fields is sent as new a second time"));
                    }
                    state.new_shape(shape.clone()).map_err(|e| damaged(e.to_string()))?;
                    shape
                }
                n => state.shapes.get(usize::try_from(n - 1).unwrap_or(usize::MAX)).ok_or_else(|| damaged("an event points outside the sets of fields"))?.clone(),
            };
            out.push(b'{');
            for (k, &id) in shape.iter().enumerate() {
                if k > 0 {
                    out.push(b',');
                }
                let key = &mut state.keys[id as usize];
                room(out, key.text.len() + 2)?;
                out.extend_from_slice(&key.text);
                out.push(b':');
                if state.header.time_field.as_deref() == Some(key.name.as_str()) {
                    state.last_time = state.last_time.wrapping_add(unzigzag(reader.next()?));
                    out.extend_from_slice(state.last_time.to_string().as_bytes());
                } else {
                    match reader.next()? {
                        0 => {
                            let shared = usize::try_from(reader.next()?).ok().filter(|&n| n <= key.recent.last.len()).ok_or_else(|| damaged("a value shares more with the one before than that one has"))?;
                            let length = size(reader.next()?, &reader)?;
                            room(out, shared + length)?;
                            let mut text = key.recent.last[..shared].to_vec();
                            text.extend_from_slice(&reader.bytes[reader.at..reader.at + length]);
                            reader.at += length;
                            // One JSON value in the form a writer sends it
                            // (sorted keys, no spaces, numbers as KUTE
                            // writes them): what comes out is canonical
                            // records, whatever was sent.
                            let canonical = text.iter().all(|&b| b >= 0x20) && kute_adapters::canonical_json(&text, "a value").is_ok_and(|(value, _)| serde_json::to_vec(&sorted(&value)).is_ok_and(|again| again == text));
                            if !canonical {
                                return Err(damaged("a value is not one JSON value in canonical form"));
                            }
                            out.extend_from_slice(&text);
                            key.recent.remember(&text);
                        }
                        n => {
                            let position = usize::try_from(n - 1).ok().filter(|&p| p < key.recent.values.len()).ok_or_else(|| damaged("a value points outside what its field remembers"))?;
                            out.extend_from_slice(&key.recent.values[position]);
                            key.recent.bring_forward(position);
                        }
                    }
                }
                room(out, 0)?;
            }
            out.extend_from_slice(b"}\n");
            room(out, 0)?;
        }
        reader.done()?;
        state.canonical.update(&out[started..]);
        state.canonical_bytes += (out.len() - started) as u64;
        state.events += events;
        state.frames += 1;
        Ok(())
    }

    /// Whether the closing frame has been read.
    pub fn closed(&self) -> bool {
        self.state.closed
    }

    pub fn report(&self) -> StreamReport {
        self.state.report()
    }
}

/// Pack JSON Lines into a whole stream: the start, a frame for every
/// `frame_events` events, and the closing frame unless `open` is set.
pub fn stream_pack(source: &[u8], header: StreamHeader, frame_events: usize, open: bool) -> Result<(Vec<u8>, StreamReport)> {
    if frame_events == 0 {
        return Err(KuteError::InvalidConfig("a frame holds at least one event".into()));
    }
    let (mut writer, mut out) = StreamWriter::new(header)?;
    let mut lines = source.split(|&b| b == b'\n').enumerate().filter(|(_, line)| !line.iter().all(|b| b.is_ascii_whitespace())).peekable();
    while lines.peek().is_some() {
        // The lines of one frame, each still on its own line, with empty
        // lines in place of the ones before so that an error names the
        // line of the source.
        let mut part = Vec::new();
        let mut first = None;
        for (n, line) in lines.by_ref().take(frame_events) {
            first.get_or_insert(n);
            part.extend_from_slice(line);
            part.push(b'\n');
        }
        let frame = writer.frame(&part).map_err(|e| match (e, first) {
            (KuteError::InvalidInput(why), Some(first)) => invalid(format!("in the frame that starts at line {}: {why}", first + 1)),
            (e, _) => e,
        })?;
        out.extend_from_slice(&frame);
    }
    if !open {
        out.extend_from_slice(&writer.close()?);
    }
    Ok((out, writer.report()))
}

/// The bytes to add to an open stream so that it also holds the events of
/// `source` as one more frame, and the closing frame when `close` is set.
/// `source` may be empty when only closing.
pub fn stream_append(stream: &[u8], source: &[u8], close: bool, max_bytes: u64) -> Result<(Vec<u8>, StreamReport)> {
    let mut writer = StreamWriter::resume(stream, max_bytes)?;
    let mut out = Vec::new();
    if !(close && source.iter().all(|b| b.is_ascii_whitespace())) {
        out.extend_from_slice(&writer.frame(source)?);
    }
    if close {
        out.extend_from_slice(&writer.close()?);
    }
    Ok((out, writer.report()))
}

/// Unpack a whole stream into canonical JSON Lines. A stream without its
/// closing frame may have lost frames from its end and is refused unless
/// `allow_open` is set. Refused past `max_bytes` of records.
pub fn stream_unpack(stream: &[u8], max_bytes: u64, allow_open: bool) -> Result<(Vec<u8>, StreamReport)> {
    let (mut reader, mut at) = StreamReader::open(stream)?;
    let mut out = Vec::new();
    while at < stream.len() {
        at += reader.read_frame(&stream[at..], &mut out, max_bytes)?;
    }
    if !reader.closed() && !allow_open {
        return Err(damaged("the stream has no closing frame: frames may be missing from its end (allow an open stream to read it anyway)"));
    }
    Ok((out, reader.report()))
}
