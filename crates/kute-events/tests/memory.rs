//! What a small file made on purpose can make a reader take in memory.
//!
//! Every case is in one test, run one after the other, because the
//! measure is the peak of the whole process: every byte asked of the
//! allocator while a reader runs.

use kute_events::{stream_pack, stream_unpack, unpack, Affix, Codec, Column, Header, Kind, Layout, StreamHeader, StreamReader};
use sha2::{Digest, Sha256};
use std::alloc::{GlobalAlloc, Layout as Block, System};
use std::io::Write;
use std::sync::atomic::{AtomicUsize, Ordering};

struct Counting;
static NOW: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, block: Block) -> *mut u8 {
        let now = NOW.fetch_add(block.size(), Ordering::SeqCst) + block.size();
        PEAK.fetch_max(now, Ordering::SeqCst);
        unsafe { System.alloc(block) }
    }
    unsafe fn dealloc(&self, at: *mut u8, block: Block) {
        NOW.fetch_sub(block.size(), Ordering::SeqCst);
        unsafe { System.dealloc(at, block) }
    }
    unsafe fn realloc(&self, at: *mut u8, block: Block, size: usize) -> *mut u8 {
        if size >= block.size() {
            let now = NOW.fetch_add(size - block.size(), Ordering::SeqCst) + size - block.size();
            PEAK.fetch_max(now, Ordering::SeqCst);
        } else {
            NOW.fetch_sub(block.size() - size, Ordering::SeqCst);
        }
        unsafe { System.realloc(at, block, size) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// The most memory held at once while `run` ran, above what was held
/// when it started.
fn peak_of<T>(run: impl FnOnce() -> T) -> (T, usize) {
    let start = NOW.load(Ordering::SeqCst);
    PEAK.store(start, Ordering::SeqCst);
    let result = run();
    (result, PEAK.load(Ordering::SeqCst).saturating_sub(start))
}

const MIB: usize = 1 << 20;

fn varint(out: &mut Vec<u8>, mut n: u64) {
    loop {
        let byte = (n & 0x7f) as u8;
        n >>= 7;
        if n == 0 {
            out.push(byte);
            return;
        }
        out.push(byte | 0x80);
    }
}

fn zlib(raw: &[u8]) -> Vec<u8> {
    let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::best());
    encoder.write_all(raw).unwrap();
    encoder.finish().unwrap()
}

/// A format 2 container made by hand: `entries` entities that are all
/// one long text followed by a number, and one event for each.
fn container_with_a_long_prefix(prefix_bytes: usize, entries: u64, declared_bytes: u64) -> Vec<u8> {
    let numbers = |values: &mut dyn Iterator<Item = u64>| {
        let mut out = Vec::new();
        for v in values {
            varint(&mut out, v);
        }
        out
    };
    let affix = Affix { prefix: "a".repeat(prefix_bytes), width: 0 };
    let columns: Vec<(&str, Kind, Option<Affix>, Vec<u8>)> = vec![
        ("@names", Kind::Json, None, b"\"A\"".to_vec()),
        ("@shapes", Kind::Json, None, b"[\"g\",\"s\"]".to_vec()),
        ("@shape", Kind::Varint, None, numbers(&mut (0..entries).map(|_| 0))),
        ("@entities", Kind::Whole, Some(affix), numbers(&mut (0..entries).map(|i| i * 2))),
        ("@entity", Kind::Varint, None, numbers(&mut (0..entries))),
        ("@symbols", Kind::Varint, None, numbers(&mut (0..entries).map(|_| 0))),
    ];
    let mut body = Vec::new();
    let mut described = Vec::new();
    for (name, kind, text, raw) in columns {
        let stored = zlib(&raw);
        described.push(Column { name: name.into(), kind, text, codec: Codec::Zlib, raw: raw.len() as u64, stored: stored.len() as u64 });
        body.extend(stored);
    }
    let header = Header {
        format: 2,
        layout: Layout { symbol_field: "s".into(), time_field: None, group_field: Some("g".into()) },
        events: entries,
        canonical_bytes: declared_bytes,
        sha256: kute_types::sha256_tagged(b""),
        byte_exact: true,
        time_order: None,
        columns: described,
    };
    let header = serde_json::to_vec(&header).unwrap();
    let mut out = kute_events::MAGIC.to_vec();
    out.extend((header.len() as u32).to_le_bytes());
    out.extend(header);
    out.extend(body);
    out
}

/// One frame made by hand after the start of a stream, with the right tag
/// and checksum, its body compressed.
fn stream_with_one_frame(body: &[u8]) -> Vec<u8> {
    let header = StreamHeader { format: 1, time_field: None, codec: Some(Codec::Zlib) };
    let (mut stream, _) = stream_pack(b"", header, 1, true).unwrap();
    assert_eq!(StreamReader::open(&stream).unwrap().1, stream.len(), "a stream of no events is its start");
    let chain: [u8; 32] = Sha256::digest(&stream).into();
    let mut stored = Vec::new();
    varint(&mut stored, body.len() as u64);
    stored.extend(zlib(body));
    let mut frame = Vec::new();
    varint(&mut frame, stored.len() as u64);
    varint(&mut frame, 1 << 1 | 1);
    frame.extend_from_slice(&chain[..2]);
    frame.extend_from_slice(&stored);
    let check: [u8; 32] = Sha256::new().chain_update(chain).chain_update(&frame).finalize().into();
    frame.extend_from_slice(&check[..4]);
    stream.extend(frame);
    stream
}

/// One event whose only field has a name of `name_bytes` NUL bytes, which
/// as JSON text is six times as long, and the value 1.
fn body_with_a_long_name(name_bytes: usize) -> Vec<u8> {
    let mut body = vec![0, 1, 0];
    varint(&mut body, name_bytes as u64);
    body.resize(body.len() + name_bytes, 0);
    body.extend([0, 0, 1, b'1']);
    body
}

#[test]
fn a_small_file_made_on_purpose_cannot_take_far_more_memory_than_the_limit() {
    // An events container of a few kilobytes: 75,000 entities, each the
    // header's 8,000-byte prefix and a number. As a table of texts that
    // is 600 MB; the limit asked for is 1 MB.
    let forged = container_with_a_long_prefix(8000, 75_000, 1_000_000);
    assert!(forged.len() < 400_000, "{} bytes", forged.len());
    let (result, peak) = peak_of(|| unpack(&forged, 1_000_000));
    let error = result.expect_err("the records are longer than the header declares").to_string();
    assert!(error.contains("longer than the header declares"), "{error}");
    assert!(peak < 8 * MIB, "unpack took {peak} bytes for a limit of 1,000,000");

    // The same shape of container, honest, is read: a short prefix, and
    // the bytes and digest the records really have.
    let source: String = (0..2000u32).map(|i| format!("{{\"g\":\"w{:07}\",\"s\":\"A\"}}\n", 33_000 + i)).collect();
    let (packed, report) = kute_events::pack_with(source.as_bytes(), &Layout { symbol_field: "s".into(), time_field: None, group_field: Some("g".into()) }, Codec::Zlib).unwrap();
    assert!(report.header.columns.iter().any(|c| c.name == "@entities" && c.text.is_some()), "the entities are stored as numbers after a text");
    let (back, peak) = peak_of(|| unpack(&packed, source.len() as u64).unwrap());
    assert_eq!(back, source.as_bytes());
    assert!(peak < MIB, "an honest container of {} bytes took {peak}", source.len());

    // A stream of a few kilobytes with one frame: one field name of
    // 16,000,000 NUL bytes. Its JSON text alone would be 96 MB.
    let bomb = stream_with_one_frame(&body_with_a_long_name(16_000_000));
    assert!(bomb.len() < 64_000, "{} bytes", bomb.len());
    for allow_open in [true, false] {
        let (result, peak) = peak_of(|| stream_unpack(&bomb, 1 << 20, allow_open));
        let error = result.expect_err("a frame far beyond the limit").to_string();
        assert!(error.contains("more than 1048576 bytes"), "{error}");
        assert!(peak < MIB, "stream unpack took {peak} bytes for a limit of 1 MiB");
    }
    // With a limit that would let the frame be inflated, the name is
    // still longer than any line a writer reads.
    let (result, peak) = peak_of(|| stream_unpack(&bomb, 1 << 30, true));
    assert!(result.unwrap_err().to_string().contains("a field name is longer"));
    assert!(peak < 64 * MIB, "{peak}");
    // A name of the greatest length a reader accepts, under a limit it
    // does not fit: refused before its JSON text is made.
    let long = stream_with_one_frame(&body_with_a_long_name(MIB));
    let (result, peak) = peak_of(|| stream_unpack(&long, 1 << 20, true));
    assert!(result.unwrap_err().to_string().contains("more than 1048576 bytes"));
    assert!(peak < 4 * MIB, "{peak}");
    // And where it fits, it is read: the reader is not refusing names.
    let (result, _) = peak_of(|| stream_unpack(&long, 16 << 20, true));
    let (records, report) = result.unwrap();
    assert_eq!((report.events, records.len()), (1, 6 * MIB + 7));
}
