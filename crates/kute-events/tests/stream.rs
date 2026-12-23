//! The stream of small frames: what comes back, and what is refused.

use kute_events::stream::{MAX_REMEMBERED_BYTES, RECENT_VALUES};
use kute_events::{stream_append, stream_pack, stream_unpack, Codec, StreamHeader, StreamReader, StreamWriter};
use sha2::{Digest, Sha256};

const LIMIT: u64 = 1 << 24;

fn header() -> StreamHeader {
    StreamHeader { format: 1, time_field: Some("t".into()), codec: Some(Codec::Zlib) }
}

/// Interface events of several workflows at once, canonical JSON.
fn events(count: u32) -> String {
    let mut source = String::new();
    for i in 0..count {
        let workflow = 33_000 + i / 5 + (i * 7 % 3);
        let state = ["pending", "running", "running", "succeeded"][(i % 4) as usize];
        let extra = if i % 6 == 0 { format!("\"queue\":{},", i % 9) } else { String::new() };
        source.push_str(&format!("{{\"agent\":\"a{:02}\",{extra}\"session\":\"s{:06}\",\"state\":\"{state}\",\"t\":{},\"thing\":\"sc.sigil.t{}\",\"workflow\":\"w{workflow:07}\"}}\n", workflow % 40, 6000 + workflow / 3, i * 1000 + (i * i) % 977, workflow % 5));
    }
    source
}

/// Where each frame of a stream starts and ends, the closing frame included.
fn frames(stream: &[u8]) -> Vec<(usize, usize)> {
    let (mut reader, mut at) = StreamReader::open(stream).unwrap();
    let mut out = Vec::new();
    let mut scratch = Vec::new();
    while at < stream.len() {
        let length = reader.read_frame(&stream[at..], &mut scratch, LIMIT).unwrap();
        out.push((at, at + length));
        at += length;
    }
    out
}

#[test]
fn records_come_back_whatever_the_size_of_the_frames() {
    let source = events(700);
    for codec in [None, Some(Codec::Zlib), Some(Codec::preferred())] {
        for frame_events in [1, 3, 10, 100, 10_000] {
            let head = StreamHeader { codec, ..header() };
            let (stream, report) = stream_pack(source.as_bytes(), head.clone(), frame_events, false).unwrap();
            let (back, read) = stream_unpack(&stream, LIMIT, false).unwrap();
            assert_eq!(back, source.as_bytes(), "frames of {frame_events}");
            assert_eq!((report.events, report.frames, report.closed), (700, 700u64.div_ceil(frame_events as u64), true));
            assert_eq!((read.events, read.frames, read.closed, read.stream_bytes), (report.events, report.frames, true, stream.len() as u64));
            assert_eq!(read.canonical_bytes, source.len() as u64);
            assert_eq!(read.header, head);
        }
    }
    // No events at all: a start and a closing frame.
    let (empty, report) = stream_pack(b"", header(), 1, false).unwrap();
    assert_eq!((report.events, report.frames), (0, 0));
    assert_eq!(stream_unpack(&empty, LIMIT, false).unwrap().0, b"");
    assert!(stream_pack(b"", header(), 0, false).is_err());
}

#[test]
fn one_event_costs_tens_of_bytes_once_the_stream_is_under_way() {
    let source = events(400);
    let (stream, _) = stream_pack(source.as_bytes(), StreamHeader { codec: None, ..header() }, 1, false).unwrap();
    let all = frames(&stream);
    let later: Vec<usize> = all[200..400].iter().map(|(a, b)| b - a).collect();
    let mean = later.iter().sum::<usize>() as f64 / later.len() as f64;
    assert!(mean < 30.0, "a frame of one event is {mean} bytes on average");
    assert!(*later.iter().max().unwrap() < 60, "{later:?}");
    // And far less than the lines they carry.
    assert!(stream.len() * 4 < source.len());
}

#[test]
fn untidy_and_unusual_records_come_back_as_canonical_json() {
    let long = "x".repeat(MAX_REMEMBERED_BYTES * 30);
    let source = format!(
        concat!(
            "{{ \"t\": 5, \"b\": {{\"z\": 1, \"a\": [1, 2.50, null, \"q\\n\"]}}, \"a\": \"\u{1f600} \u{6f22} \\u2028\" }}\r\n",
            "\n",
            "{{\"t\":-9223372036854775808}}\n",
            "{{\"t\":9223372036854775807,\"v\":\"{long}\"}}\n",
            "{{}}\n",
            "{{\"v\":\"{long}\"}}\n",
            "{{\"t\":3,\"v\":5.0}}\n   \n",
            "{{\"t\":3,\"v\":5}}",
        ),
        long = long
    );
    // The canonical form of each line, as the adapters write it.
    let canonical: String = source
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| String::from_utf8(kute_adapters::canonical_json(line.as_bytes(), "a line").unwrap().1).unwrap() + "\n")
        .collect();
    assert!(canonical.starts_with("{\"a\":") && canonical.contains(",\"b\":{\"a\":[1,") && canonical.ends_with("{\"t\":3,\"v\":5.0}\n{\"t\":3,\"v\":5}\n"), "{canonical}");
    for frame_events in [1, 2, 100] {
        let (stream, report) = stream_pack(source.as_bytes(), header(), frame_events, false).unwrap();
        assert_eq!(report.events, 7);
        let back = stream_unpack(&stream, LIMIT, false).unwrap().0;
        assert_eq!(String::from_utf8(back).unwrap(), canonical, "frames of {frame_events}");
        // The same values as the source, line for line.
        let values = |text: &str| text.lines().filter(|l| !l.trim().is_empty()).map(|l| serde_json::from_str::<serde_json::Value>(l).unwrap()).collect::<Vec<_>>();
        assert_eq!(values(&canonical), values(&source));
    }
    // More different values than a field remembers, and then the first again.
    let many: String = (0..RECENT_VALUES as u32 * 3).map(|i| format!("{{\"v\":\"value {}\"}}\n", i % (RECENT_VALUES as u32 + 40))).collect();
    let (stream, _) = stream_pack(many.as_bytes(), header(), 7, false).unwrap();
    assert_eq!(stream_unpack(&stream, LIMIT, false).unwrap().0, many.as_bytes());
}

#[test]
fn what_cannot_be_kept_exactly_is_refused_and_the_stream_goes_on() {
    let (mut writer, start) = StreamWriter::new(header()).unwrap();
    let mut stream = start;
    stream.extend(writer.frame(b"{\"t\":1,\"v\":\"a\"}\n").unwrap());
    let cases: [(&[u8], &str); 6] = [
        (b"{\"t\":2}\n[1]\n", "line 2"),
        (b"{\"t\":1.5}\n", "whole number"),
        (b"{\"t\":\"3\"}\n", "whole number"),
        (b"{\"t\":1,\"t\":2}\n", "repeats the key"),
        (b"{\"t\":1,\"v\":1e400}\n", "line 1"),
        (b"\n  \n", "at least one"),
    ];
    for (source, expect) in cases {
        let error = writer.frame(source).unwrap_err().to_string();
        assert!(error.contains(expect), "{error}");
    }
    stream.extend(writer.frame(b"{\"t\":2,\"v\":\"a\"}\n").unwrap());
    stream.extend(writer.close().unwrap());
    assert!(writer.frame(b"{\"t\":3}\n").is_err(), "nothing is added to a closed stream");
    assert_eq!(stream_unpack(&stream, LIMIT, false).unwrap().0, b"{\"t\":1,\"v\":\"a\"}\n{\"t\":2,\"v\":\"a\"}\n");
    assert!(StreamWriter::new(StreamHeader { format: 2, ..header() }).is_err());
}

#[test]
fn a_cut_stream_is_refused() {
    let source = events(60);
    let (stream, _) = stream_pack(source.as_bytes(), header(), 4, false).unwrap();
    let ends: Vec<usize> = frames(&stream).iter().map(|&(_, end)| end).collect();
    let first = frames(&stream)[0].0;
    for cut in 0..stream.len() {
        // Closed is what is asked for by default: every cut is refused.
        assert!(stream_unpack(&stream[..cut], LIMIT, false).is_err(), "cut at {cut}");
        // Allowing an open stream, a cut inside a frame is still refused,
        // and a cut between frames gives the records up to there and no others.
        match stream_unpack(&stream[..cut], LIMIT, true) {
            Ok((back, report)) => {
                assert!(cut == first || ends.contains(&cut), "cut at {cut} was accepted");
                assert!(!report.closed);
                assert!(source.as_bytes().starts_with(&back));
                assert_eq!(back.iter().filter(|&&b| b == b'\n').count() as u64, report.events);
            }
            Err(e) => assert!(cut < first || !ends.contains(&cut), "cut at {cut}: {e}"),
        }
    }
    let mut longer = stream.clone();
    longer.push(0);
    assert!(stream_unpack(&longer, LIMIT, true).unwrap_err().to_string().contains("after the closing frame"));
}

#[test]
fn a_damaged_stream_is_refused() {
    let source = events(120);
    for codec in [None, Some(Codec::Zlib)] {
        let (stream, _) = stream_pack(source.as_bytes(), StreamHeader { codec, ..header() }, 5, false).unwrap();
        for at in 0..stream.len() {
            for flip in [0x01u8, 0x10, 0x80] {
                let mut bad = stream.clone();
                bad[at] ^= flip;
                assert!(stream_unpack(&bad, LIMIT, true).is_err(), "byte {at} changed by {flip:#x} and the stream was accepted");
            }
        }
    }
}

#[test]
fn frames_missing_repeated_or_out_of_order_are_refused() {
    let source = events(40);
    let (stream, _) = stream_pack(source.as_bytes(), header(), 4, false).unwrap();
    let all = frames(&stream);
    let start = &stream[..all[0].0];
    let piece = |i: usize| &stream[all[i].0..all[i].1];
    let build = |order: &[usize]| {
        let mut out = start.to_vec();
        for &i in order {
            out.extend_from_slice(piece(i));
        }
        out
    };
    let whole: Vec<usize> = (0..all.len()).collect();
    assert_eq!(build(&whole), stream);
    let mut dropped = whole.clone();
    dropped.remove(3);
    let mut swapped = whole.clone();
    swapped.swap(2, 3);
    let mut repeated = whole.clone();
    repeated.insert(3, 3);
    let mut first_gone = whole.clone();
    first_gone.remove(0);
    let closed_early = [0, 1, all.len() - 1];
    for (what, order) in [("dropped", &dropped[..]), ("swapped", &swapped), ("repeated", &repeated), ("the first one gone", &first_gone), ("closed early", &closed_early)] {
        let error = stream_unpack(&build(order), LIMIT, true).unwrap_err().to_string();
        assert!(error.contains("checksum"), "{what}: {error}");
    }
}

#[test]
fn a_frame_of_another_stream_is_refused() {
    let source = events(40);
    let (ours, _) = stream_pack(source.as_bytes(), header(), 4, true).unwrap();
    // Another header: its frames carry another tag.
    for other in [StreamHeader { time_field: None, ..header() }, StreamHeader { time_field: Some("at".into()), ..header() }, StreamHeader { codec: None, ..header() }] {
        let (theirs, _) = stream_pack(source.as_bytes(), other, 4, true).unwrap();
        let (a, b) = frames(&theirs)[frames(&ours).len() - 1];
        let mut mixed = ours.clone();
        mixed.extend_from_slice(&theirs[a..b]);
        let error = stream_unpack(&mixed, LIMIT, true).unwrap_err().to_string();
        assert!(error.contains("another stream"), "{error}");
        // And their frames after our start.
        let mut grafted = ours[..frames(&ours)[0].0].to_vec();
        grafted.extend_from_slice(&theirs[frames(&theirs)[0].0..]);
        assert!(stream_unpack(&grafted, LIMIT, true).unwrap_err().to_string().contains("another stream"));
    }
    // The same header and other events before: the same tag, and the
    // checksum says the frame does not follow.
    let (theirs, _) = stream_pack(events(44).split_inclusive('\n').skip(4).collect::<String>().as_bytes(), header(), 4, true).unwrap();
    let (a, b) = *frames(&theirs).last().unwrap();
    let mut mixed = ours.clone();
    mixed.extend_from_slice(&theirs[a..b]);
    assert!(stream_unpack(&mixed, LIMIT, true).unwrap_err().to_string().contains("checksum"));
}

#[test]
fn the_limit_holds_and_an_open_stream_is_named() {
    let source = events(200);
    let (stream, _) = stream_pack(source.as_bytes(), header(), 50, false).unwrap();
    assert!(stream_unpack(&stream, source.len() as u64, false).is_ok());
    let error = stream_unpack(&stream, source.len() as u64 - 1, false).unwrap_err().to_string();
    assert!(error.contains("limit") || error.contains("more than"), "{error}");
    assert!(stream_unpack(&stream, 10, false).is_err());
    let (open, report) = stream_pack(source.as_bytes(), header(), 50, true).unwrap();
    assert!(!report.closed);
    assert!(stream_unpack(&open, LIMIT, false).unwrap_err().to_string().contains("no closing frame"));
    assert_eq!(stream_unpack(&open, LIMIT, true).unwrap().0, source.as_bytes());
}

#[test]
fn a_stream_taken_up_again_is_the_stream_written_in_one_go() {
    let source = events(90);
    let lines: Vec<&str> = source.split_inclusive('\n').collect();
    let (whole, _) = stream_pack(source.as_bytes(), header(), 30, false).unwrap();
    let (mut grown, _) = stream_pack(lines[..30].concat().as_bytes(), header(), 30, true).unwrap();
    let (more, report) = stream_append(&grown, lines[30..60].concat().as_bytes(), false, LIMIT).unwrap();
    assert_eq!((report.events, report.frames, report.closed), (60, 2, false));
    grown.extend(more);
    let (more, report) = stream_append(&grown, lines[60..].concat().as_bytes(), true, LIMIT).unwrap();
    assert!(report.closed);
    grown.extend(more);
    assert_eq!(grown, whole);
    assert!(stream_append(&grown, lines[0].as_bytes(), false, LIMIT).unwrap_err().to_string().contains("closed"));
    // Closing alone.
    let (mut open, _) = stream_pack(source.as_bytes(), header(), 30, true).unwrap();
    open.extend(stream_append(&open, b"", true, LIMIT).unwrap().0);
    assert_eq!(open, whole);
    // A stream cut inside a frame cannot be taken up.
    assert!(stream_append(&whole[..whole.len() - 20], lines[0].as_bytes(), false, LIMIT).is_err());
}

/// A frame made by hand with the right tag and checksum, as someone who
/// can work them out would make it.
fn sealed(before: &[u8], counted: u64, body: &[u8]) -> Vec<u8> {
    let at = frames_end_of_start(before);
    let mut chain: [u8; 32] = Sha256::digest(&before[..at]).into();
    let tag = [chain[0], chain[1]];
    let (mut reader, mut pos) = StreamReader::open(before).unwrap();
    let mut scratch = Vec::new();
    while pos < before.len() {
        let length = reader.read_frame(&before[pos..], &mut scratch, LIMIT).unwrap();
        chain = Sha256::new().chain_update(chain).chain_update(&before[pos..pos + length - 4]).finalize().into();
        pos += length;
    }
    let mut frame = Vec::new();
    for n in [body.len() as u64, counted] {
        let mut n = n;
        loop {
            let byte = (n & 0x7f) as u8;
            n >>= 7;
            if n == 0 {
                frame.push(byte);
                break;
            }
            frame.push(byte | 0x80);
        }
    }
    frame.extend_from_slice(&tag);
    frame.extend_from_slice(body);
    let check: [u8; 32] = Sha256::new().chain_update(chain).chain_update(&frame).finalize().into();
    frame.extend_from_slice(&check[..4]);
    frame
}

fn frames_end_of_start(stream: &[u8]) -> usize {
    StreamReader::open(stream).unwrap().1
}

/// The checksum is not a signature. A frame whose checksum was worked out
/// again is read, and then it has to be a frame a writer could have sent:
/// it cannot point outside what the stream holds, give something that is
/// not records, or stop the program.
#[test]
fn a_frame_made_by_hand_with_a_right_checksum_cannot_do_more_than_a_writer() {
    let (open, _) = stream_pack(b"{\"t\":1,\"v\":\"a\"}\n", StreamHeader { codec: None, ..header() }, 1, true).unwrap();
    // The honest second event, by hand: the same set of fields, a time
    // one later, the same value.
    let mut honest = open.clone();
    honest.extend(sealed(&open, 1 << 1, &[1, 2, 1]));
    assert_eq!(stream_unpack(&honest, LIMIT, true).unwrap().0, b"{\"t\":1,\"v\":\"a\"}\n{\"t\":2,\"v\":\"a\"}\n");
    let refused: [(&str, u64, &[u8]); 17] = [
        ("a set of fields that does not exist", 1, &[9, 2, 1]),
        ("a value the field does not remember", 1, &[1, 2, 5]),
        ("more events than bytes", 9, &[1, 2, 1]),
        ("bytes left over", 1, &[1, 2, 1, 0]),
        ("ends early", 2, &[1, 2, 1, 1]),
        ("a new value that is not JSON", 1, &[1, 2, 0, 0, 2, b'h', b'i']),
        ("a new value with a line break in it", 1, &[1, 2, 0, 0, 3, b'1', b'\n', b'2']),
        ("a new value with spaces in it", 1, &[1, 2, 0, 0, 6, b'[', b'1', b',', b' ', b'2', b']']),
        ("a new number spelled another way", 1, &[1, 2, 0, 0, 5, b'1', b'.', b'0', b'e', b'0']),
        ("a new value with its keys out of order", 1, &[1, 2, 0, 0, 13, b'{', b'"', b'b', b'"', b':', b'1', b',', b'"', b'a', b'"', b':', b'2', b'}']),
        ("a new value with a key twice", 1, &[1, 2, 0, 0, 13, b'{', b'"', b'a', b'"', b':', b'1', b',', b'"', b'a', b'"', b':', b'2', b'}']),
        ("a new value with a needless escape", 1, &[1, 2, 0, 0, 8, b'"', b'\\', b'u', b'0', b'0', b'4', b'1', b'"']),
        ("a value sharing more than there is", 1, &[1, 2, 0, 40, 1, b'1']),
        ("a field name sent as new again", 1, &[0, 1, 0, 1, b't', 2]),
        ("a set of fields sent as new again", 1, &[0, 2, 1, 2, 2, 1]),
        ("a set of fields out of order", 1, &[0, 2, 2, 1, 1, 2]),
        ("a value longer than the frame", 1, &[1, 2, 0, 0, 200, 1]),
    ];
    // A new value in the form a writer sends is read.
    let mut nested = open.clone();
    nested.extend(sealed(&open, 1 << 1, &[1, 2, 0, 0, 13, b'{', b'"', b'a', b'"', b':', b'2', b',', b'"', b'b', b'"', b':', b'1', b'}']));
    assert_eq!(stream_unpack(&nested, LIMIT, true).unwrap().0, b"{\"t\":1,\"v\":\"a\"}\n{\"t\":2,\"v\":{\"a\":2,\"b\":1}}\n");
    for (what, events, body) in refused {
        let mut stream = open.clone();
        stream.extend(sealed(&open, events << 1, body));
        let error = stream_unpack(&stream, LIMIT, true).expect_err(what).to_string();
        assert!(error.contains("event container"), "{what}: {error}");
    }
    // Many bodies of arbitrary bytes: refused or read, never a stop, and
    // what is read is lines of JSON.
    let mut seed = 0x2545_f491_4f6c_dd1du64;
    for round in 0..4000 {
        let mut body = Vec::new();
        for _ in 0..(round % 23) + 1 {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            body.push(if round % 3 == 0 { (seed % 4) as u8 } else { (seed >> 32) as u8 });
        }
        let mut stream = open.clone();
        stream.extend(sealed(&open, ((round % 4) as u64 + 1) << 1, &body));
        if let Ok((back, _)) = stream_unpack(&stream, LIMIT, true) {
            for line in back.split(|&b| b == b'\n').filter(|l| !l.is_empty()) {
                assert!(serde_json::from_slice::<serde_json::Value>(line).unwrap().is_object());
            }
        }
    }
    // A compressed frame in a stream that names no codec.
    let mut stream = open.clone();
    stream.extend(sealed(&open, 1 << 1 | 1, &[1, 2, 1]));
    assert!(stream_unpack(&stream, LIMIT, true).unwrap_err().to_string().contains("names no codec"));
}
