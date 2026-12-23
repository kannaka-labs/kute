use kute_events::{header, pack, unpack, Kind, Layout, TimeOrder, Codec};

fn layout() -> Layout {
    Layout { symbol_field: "event".into(), time_field: Some("t".into()), group_field: Some("id".into()) }
}

const LIMIT: u64 = 1 << 24;

#[test]
fn canonical_records_come_back_byte_for_byte() {
    let source = concat!(
        "{\"event\":\"open\",\"id\":\"a\",\"n\":1,\"t\":10}\n",
        "{\"event\":\"open\",\"id\":7,\"n\":2,\"t\":11}\n",
        "{\"event\":\"read\",\"id\":\"a\",\"n\":3,\"note\":{\"k\":[1,2.5,null,\"x\\ny\"]},\"t\":11}\n",
        "{\"event\":\"close\",\"id\":\"7\",\"t\":-4}\n",
        "{\"event\":\"close\",\"id\":true,\"n\":-9223372036854775808,\"t\":9223372036854775807}\n",
    )
    .as_bytes();
    let (container, report) = pack(source, &layout()).unwrap();
    assert!(report.header.byte_exact);
    assert_eq!(report.header.events, 5);
    // 7, "7", "a" and true are four entities.
    assert_eq!(report.entities, 4);
    assert_eq!(unpack(&container, LIMIT).unwrap(), source);
}

#[test]
fn records_that_are_not_canonical_come_back_canonical_and_the_header_says_so() {
    let source = b"{ \"t\": 3, \"id\": \"a\", \"event\": \"x\", \"z\": {\"b\": 1, \"a\": 2} }\r\n\n{\"event\":\"y\",\"id\":\"a\",\"t\":4}";
    let (container, report) = pack(source, &layout()).unwrap();
    assert!(!report.header.byte_exact);
    assert_eq!(
        unpack(&container, LIMIT).unwrap(),
        b"{\"event\":\"x\",\"id\":\"a\",\"t\":3,\"z\":{\"a\":2,\"b\":1}}\n{\"event\":\"y\",\"id\":\"a\",\"t\":4}\n"
    );
}

#[test]
fn numbers_keep_their_spelling() {
    // 5 and 5.0 in one field: the column cannot be stored as integers.
    let source = b"{\"event\":\"x\",\"v\":5}\n{\"event\":\"x\",\"v\":5.0}\n{\"event\":\"x\",\"v\":1e3}\n";
    let layout = Layout { symbol_field: "event".into(), time_field: None, group_field: None };
    let (container, report) = pack(source, &layout).unwrap();
    assert_eq!(report.header.columns.iter().find(|c| c.name == "f:v").unwrap().kind, Kind::Json);
    let back = unpack(&container, LIMIT).unwrap();
    assert_eq!(pack(&back, &layout).unwrap().1.header.sha256, report.header.sha256);
    assert!(std::str::from_utf8(&back).unwrap().contains("5.0"));
}

#[test]
fn layouts_without_time_or_entity_work() {
    let source = b"{\"event\":\"a\",\"x\":1}\n{\"event\":\"b\"}\n{\"event\":\"a\",\"x\":2}\n";
    for (time, group) in [(None, None), (Some("x"), None), (None, Some("event2"))] {
        let layout = Layout { symbol_field: "event".into(), time_field: time.map(str::to_string), group_field: group.map(str::to_string) };
        match pack(source, &layout) {
            Ok((container, _)) => assert_eq!(unpack(&container, LIMIT).unwrap(), source),
            // A named field that a record lacks is refused, not skipped.
            Err(e) => assert!(time.is_some() || group.is_some(), "{e}"),
        }
    }
    assert_eq!(unpack(&pack(b"", &layout()).unwrap().0, LIMIT).unwrap(), b"");
}

#[test]
fn times_use_whichever_order_is_smaller_and_both_come_back() {
    // Two entities far apart in time, interleaved: differences within an
    // entity are small, differences in source order are large.
    let mut far = String::new();
    // One clock for everything, a new entity per event.
    let mut near = String::new();
    for i in 0..4000u64 {
        far.push_str(&format!("{{\"event\":\"e\",\"id\":{},\"t\":{}}}\n", i % 2, (i % 2) * 1_000_000_007 + i * 3 + (i * i) % 5));
        near.push_str(&format!("{{\"event\":\"e\",\"id\":{},\"t\":{}}}\n", i, i * 3 + (i * i) % 5));
    }
    for (source, expect) in [(far, TimeOrder::Entity), (near, TimeOrder::Source)] {
        let (container, report) = pack(source.as_bytes(), &layout()).unwrap();
        assert_eq!(report.header.time_order, Some(expect));
        assert_eq!(unpack(&container, LIMIT).unwrap(), source.as_bytes());
    }
}

#[test]
fn what_cannot_be_kept_exactly_is_refused_with_its_line() {
    let cases: [(&[u8], &str); 8] = [
        (b"{\"event\":\"x\",\"id\":1,\"t\":1}\n[1]\n", "line 2"),
        (b"{\"id\":1,\"t\":1}\n", "no field \"event\""),
        (b"{\"event\":7,\"id\":1,\"t\":1}\n", "not a string"),
        (b"{\"event\":\"x\",\"id\":1,\"t\":1.5}\n", "whole number"),
        (b"{\"event\":\"x\",\"id\":1,\"t\":1.0}\n", "whole number"),
        (b"{\"event\":\"x\",\"id\":[1],\"t\":1}\n", "not a string, a number or a boolean"),
        (b"{\"event\":\"x\",\"id\":1,\"t\":1,\"t\":2}\n", "repeats the key"),
        (b"{\"event\":\"x\",\"id\":1,\"t\":1,\"v\":1e400}\n", "line 1"),
    ];
    for (source, expect) in cases {
        let error = pack(source, &layout()).unwrap_err().to_string();
        assert!(error.contains(expect), "{error}");
    }
    let same = Layout { symbol_field: "a".into(), time_field: Some("a".into()), group_field: None };
    assert!(pack(b"", &same).is_err());
}

#[test]
fn a_damaged_container_is_refused_and_never_gives_wrong_records() {
    let mut source = String::new();
    for i in 0..300u32 {
        source.push_str(&format!("{{\"event\":\"e{}\",\"id\":\"n{}\",\"t\":{},\"v\":\"{}\"}}\n", i % 5, i % 7, i * 3, i % 11));
    }
    let (container, _) = pack(source.as_bytes(), &layout()).unwrap();
    assert_eq!(unpack(&container, LIMIT).unwrap(), source.as_bytes());
    // Every single-byte change either is refused or (never) gives the source back changed.
    for at in 0..container.len() {
        for flip in [0x01u8, 0x80] {
            let mut bad = container.clone();
            bad[at] ^= flip;
            if let Ok(out) = unpack(&bad, LIMIT) {
                assert_eq!(out, source.as_bytes(), "byte {at} changed and different records came back");
            }
        }
    }
    for cut in 0..container.len() {
        assert!(unpack(&container[..cut], LIMIT).is_err(), "cut at {cut}");
    }
    let mut longer = container.clone();
    longer.push(0);
    assert!(unpack(&longer, LIMIT).is_err());
}

#[test]
fn the_limit_is_checked_before_anything_is_inflated() {
    let source = "{\"event\":\"e\",\"v\":0}\n".repeat(50_000);
    let layout = Layout { symbol_field: "event".into(), time_field: None, group_field: None };
    let (container, report) = pack(source.as_bytes(), &layout).unwrap();
    assert!(report.container_bytes < 2_000);
    assert!(unpack(&container, 1000).unwrap_err().to_string().contains("limit"));

    // A header that declares little and columns that inflate to much.
    let (h, start) = header(&container).unwrap();
    let mut lying = h.clone();
    lying.canonical_bytes = 100;
    lying.events = 5;
    let text = serde_json::to_vec(&lying).unwrap();
    let mut forged = Vec::new();
    forged.extend_from_slice(kute_events::MAGIC);
    forged.extend_from_slice(&(text.len() as u32).to_le_bytes());
    forged.extend_from_slice(&text);
    forged.extend_from_slice(&container[start..]);
    assert!(unpack(&forged, 1 << 30).is_err());
    // Columns that declare more than the budget are refused by their declared size.
    lying.columns[0].raw = u64::MAX / 2;
    let text = serde_json::to_vec(&lying).unwrap();
    let mut forged = Vec::new();
    forged.extend_from_slice(kute_events::MAGIC);
    forged.extend_from_slice(&(text.len() as u32).to_le_bytes());
    forged.extend_from_slice(&text);
    forged.extend_from_slice(&container[start..]);
    assert!(unpack(&forged, 1000).is_err());
}

/// A container written by hand, with whatever the columns say.
fn forged(events: u64, canonical: &[u8], columns: &[(&str, Kind, &[u8])]) -> Vec<u8> {
    use std::io::Write;
    let mut body = Vec::new();
    let mut described = Vec::new();
    for (name, kind, raw) in columns {
        let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::best());
        encoder.write_all(raw).unwrap();
        let stored = encoder.finish().unwrap();
        described.push(kute_events::Column { name: name.to_string(), kind: *kind, text: None, codec: kute_events::Codec::Zlib, raw: raw.len() as u64, stored: stored.len() as u64 });
        body.extend(stored);
    }
    let header = kute_events::Header {
        format: 1,
        layout: Layout { symbol_field: "s".into(), time_field: None, group_field: Some("g".into()) },
        events,
        canonical_bytes: canonical.len() as u64,
        sha256: kute_types::sha256_tagged(canonical),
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

/// What a container's tables may cost is bounded by its events, and a
/// shape is what `pack` would have written. A container made by hand that
/// breaks either is refused: it does not take memory far beyond its size,
/// and it does not stop the program.
#[test]
fn a_forged_container_cannot_cost_more_than_its_events_or_stop_the_program() {
    let record = b"{\"g\":1,\"s\":\"A\"}\n";
    let honest: [(&str, Kind, &[u8]); 6] = [
        ("@names", Kind::Json, b"\"A\""),
        ("@shapes", Kind::Json, b"[\"g\",\"s\"]"),
        ("@shape", Kind::Varint, &[0]),
        ("@entities", Kind::Json, b"1"),
        ("@entity", Kind::Varint, &[0]),
        ("@symbols", Kind::Varint, &[0]),
    ];
    assert_eq!(unpack(&forged(1, record, &honest), 1 << 20).unwrap(), record, "the hand-made container is a real one");

    let refused = |what: &str, column: usize, raw: &[u8]| {
        let mut columns: Vec<(&str, Kind, &[u8])> = honest.to_vec();
        columns[column].2 = raw;
        let error = unpack(&forged(1, record, &columns), 1 << 20).expect_err(what).to_string();
        assert!(error.contains("event container"), "{what}: {error}");
    };
    // The event name twice in one record: each use takes the next name of
    // the entity, and the second ran past the end of the column.
    refused("the name field twice in a shape", 1, b"[\"g\",\"s\",\"s\"]");
    refused("a shape out of order", 1, b"[\"s\",\"g\"]");
    // Tables of nothing but line breaks: sixteen bytes of table and more
    // for every byte of column, from a column that compresses a thousandfold.
    let breaks = vec![b'\n'; 1 << 20];
    refused("names nobody uses", 0, &breaks);
    refused("entities nobody belongs to", 3, &breaks);
    refused("shapes nobody has", 1, &breaks);
    // One shape naming far more fields than a container may have.
    let many = format!("[{}]", (0..10_000).map(|i| format!("\"k{i:05}\"")).collect::<Vec<_>>().join(","));
    refused("a shape of ten thousand fields", 1, many.as_bytes());
    // More names than the declared bytes could hold, within the count of events.
    let wide = format!("[{}]", (0..100).map(|i| format!("\"k{i:03}\"")).collect::<Vec<_>>().join(","));
    refused("a shape wider than the record", 1, wide.as_bytes());
}

/// Bytes that no record uses are not carried along unseen.
#[test]
fn a_container_with_something_left_over_is_refused() {
    let source = b"{\"g\":1,\"n\":5,\"s\":\"A\"}\n{\"g\":1,\"n\":6,\"s\":\"B\"}\n";
    let (container, packed) = pack(source, &Layout { symbol_field: "s".into(), time_field: None, group_field: Some("g".into()) }).unwrap();
    assert_eq!(unpack(&container, 1 << 20).unwrap(), source);

    // Bytes slipped in after one column's compressed data.
    let (mut header, start) = header(&container).unwrap();
    let first = header.columns[0].stored as usize;
    header.columns[0].stored += 3;
    let text = serde_json::to_vec(&header).unwrap();
    let old_header = container.len() - packed.header.columns.iter().map(|c| c.stored as usize).sum::<usize>();
    assert_eq!(old_header, start);
    let mut changed = kute_events::MAGIC.to_vec();
    changed.extend((text.len() as u32).to_le_bytes());
    changed.extend(text);
    changed.extend(&container[start..start + first]);
    changed.extend(b"xyz");
    changed.extend(&container[start + first..]);
    let error = unpack(&changed, 1 << 20).unwrap_err().to_string();
    assert!(error.contains("after its compressed data"), "{error}");
}

/// A build without Zstandard writes zlib, reads it back, and says what
/// is missing when asked for the other.
#[cfg(not(feature = "zstd"))]
#[test]
fn without_zstandard_pack_writes_zlib_and_the_other_codec_is_refused_by_name() {
    let source = "{\"event\":\"a\",\"id\":\"n\",\"t\":1}\n".repeat(50);
    let (container, report) = pack(source.as_bytes(), &layout()).unwrap();
    assert!(report.header.columns.iter().all(|c| c.codec == kute_events::Codec::Zlib));
    assert_eq!(unpack(&container, LIMIT).unwrap(), source.as_bytes());
    let refused = kute_events::pack_with(source.as_bytes(), &layout(), kute_events::Codec::Zstd).unwrap_err().to_string();
    assert!(refused.contains("zstd"), "{refused}");
}

#[cfg(feature = "zstd")]
#[test]
fn both_codecs_give_the_same_records_and_an_unknown_one_is_refused() {
    let mut source = String::new();
    for i in 0..5000u32 {
        source.push_str(&format!("{{\"event\":\"e{}\",\"id\":\"n{}\",\"t\":{},\"v\":\"value {}\"}}\n", i % 7, i % 13, i * 2, i % 17));
    }
    let (zstd, with_zstd) = kute_events::pack_with(source.as_bytes(), &layout(), kute_events::Codec::Zstd).unwrap();
    let (zlib, with_zlib) = kute_events::pack_with(source.as_bytes(), &layout(), kute_events::Codec::Zlib).unwrap();
    assert_eq!(pack(source.as_bytes(), &layout()).unwrap().0, zstd, "zstd is what pack writes");
    assert_eq!(unpack(&zstd, LIMIT).unwrap(), source.as_bytes());
    assert_eq!(unpack(&zlib, LIMIT).unwrap(), source.as_bytes());
    assert_eq!(with_zstd.header.sha256, with_zlib.header.sha256);
    assert!(with_zstd.header.columns.iter().all(|c| c.codec == kute_events::Codec::Zstd));
    assert_ne!(zstd, zlib);

    // The columns under a header that names another codec: one this
    // reader does not have, and each of the two declared as the other.
    let relabel = |container: &[u8], report: &kute_events::Packed, from: &str, to: &str| -> Vec<u8> {
        let (_, start) = header(container).unwrap();
        let text = serde_json::to_string(&report.header).unwrap().replace(from, to);
        let mut out = Vec::new();
        out.extend_from_slice(kute_events::MAGIC);
        out.extend_from_slice(&(text.len() as u32).to_le_bytes());
        out.extend_from_slice(text.as_bytes());
        out.extend_from_slice(&container[start..]);
        out
    };
    assert!(unpack(&relabel(&zstd, &with_zstd, "\"zstd\"", "\"lzma\""), LIMIT).is_err());
    assert!(unpack(&relabel(&zstd, &with_zstd, "\"zstd\"", "\"zlib\""), LIMIT).is_err());
    assert!(unpack(&relabel(&zlib, &with_zlib, "\"zlib\"", "\"zstd\""), LIMIT).is_err());
}

/// The flag is true only when `unpack` gives the source back byte for
/// byte. Each row is a source of canonical records with something around
/// them that `unpack` does not keep.
#[test]
fn byte_exact_is_false_whenever_the_bytes_differ() {
    let a = "{\"event\":\"x\",\"id\":\"a\",\"t\":1}\n";
    let b = "{\"event\":\"y\",\"id\":\"a\",\"t\":2}\n";
    let exact = [String::new(), a.to_string(), format!("{a}{b}")];
    let not_exact = [
        format!("{a}\n{b}"),          // an empty line between two records
        format!("\n{a}{b}"),          // one before the first
        format!("{a}{b}\n"),          // one after the last
        format!("{a}\n\n\n{b}"),      // several
        "\n".to_string(),             // nothing but an empty line
        format!("{a}\n{}", b.trim_end()), // an empty line, and no last line break: the same length as canonical
        format!("{a}  \n{b}"),        // a line of spaces
        format!("{a}{}", b.trim_end()), // no last line break
        format!("{}\r\n{b}", a.trim_end()), // a Windows line end
    ];
    for (sources, want) in [(&exact[..], true), (&not_exact[..], false)] {
        for source in sources {
            let (container, report) = pack(source.as_bytes(), &layout()).unwrap();
            let back = unpack(&container, LIMIT).unwrap();
            assert_eq!(back == source.as_bytes(), want, "{source:?}");
            assert_eq!(report.header.byte_exact, want, "{source:?}: the header says byte_exact is {}", report.header.byte_exact);
            assert_eq!(header(&container).unwrap().0.byte_exact, want, "{source:?}");
        }
    }
}

fn rebuilt(container: &[u8], change: impl Fn(String) -> String) -> Vec<u8> {
    let (h, start) = header(container).unwrap();
    let text = change(serde_json::to_string(&h).unwrap());
    let mut out = kute_events::MAGIC.to_vec();
    out.extend((text.len() as u32).to_le_bytes());
    out.extend(text.as_bytes());
    out.extend(&container[start..]);
    out
}

fn id_events(count: u32) -> String {
    // Ids handed out in order, several entities open at once, as a log of
    // sessions and workflows has them.
    let mut source = String::new();
    for i in 0..count {
        let workflow = 33_000 + i / 5 + (i * 7 % 3);
        source.push_str(&format!("{{\"agent\":\"a{:02}\",\"event\":\"e{}\",\"id\":\"w{workflow:07}\",\"n\":{},\"session\":\"s{:06}\",\"t\":{}}}\n", workflow % 40, i % 4, i % 9, 6000 + workflow / 3, i * 1000 + (i * i) % 977));
    }
    source
}

/// Names that are one text followed by a number are stored as numbers,
/// the header says so, and the same bytes come back.
#[test]
fn ids_that_end_in_numbers_are_stored_as_numbers_and_come_back_exactly() {
    let source = id_events(2000);
    let (container, report) = pack(source.as_bytes(), &layout()).unwrap();
    assert_eq!(unpack(&container, LIMIT).unwrap(), source.as_bytes());
    assert_eq!(report.header.format, 2);
    let column = |name: &str| report.header.columns.iter().find(|c| c.name == name).unwrap().clone();
    let entities = column("@entities");
    assert!(matches!(entities.kind, Kind::Delta | Kind::Whole));
    assert_eq!(entities.text, Some(kute_events::Affix { prefix: "w".into(), width: 7 }));
    assert_eq!(column("f:session").text, Some(kute_events::Affix { prefix: "s".into(), width: 6 }));
    assert_eq!(column("f:agent").text, Some(kute_events::Affix { prefix: "a".into(), width: 2 }));
    assert_eq!(column("f:n").text, None);

    // What KUTE 0.10 reads: format 1, nothing new in it, larger, the same records.
    let options = kute_events::PackOptions { old_format: true, ..Default::default() };
    let (old, old_report) = kute_events::pack_options(source.as_bytes(), &layout(), options).unwrap();
    assert_eq!(old_report.header.format, 1);
    assert!(old_report.header.columns.iter().all(|c| c.text.is_none() && c.kind != Kind::Whole));
    assert_eq!(old_report.header.columns.iter().find(|c| c.name == "@entity").unwrap().kind, Kind::Varint);
    assert_eq!(unpack(&old, LIMIT).unwrap(), source.as_bytes());
    assert_eq!(old_report.header.sha256, report.header.sha256);
    assert!(container.len() < old.len(), "{} against {}", container.len(), old.len());
}

/// Every way a column of names can fail to be "one text and a number
/// that can be written back" leaves it as text, and all of them, and the
/// ones that do qualify, come back exactly.
#[test]
fn names_are_numbers_only_when_they_can_be_written_back() {
    let plain = Layout { symbol_field: "event".into(), time_field: None, group_field: None };
    let pack_values = |value: &dyn Fn(u32) -> String| {
        let source: String = (0..600u32).map(|i| format!("{{\"event\":\"e\",\"v\":{}}}\n", value(i))).collect();
        let (container, report) = pack(source.as_bytes(), &plain).unwrap();
        assert_eq!(unpack(&container, LIMIT).unwrap(), source.as_bytes());
        report.header.columns.iter().find(|c| c.name == "f:v").unwrap().clone()
    };
    // Numbers without padding, of several widths.
    assert_eq!(pack_values(&|i| format!("\"n{}\"", i * 3)).text, Some(kute_events::Affix { prefix: "n".into(), width: 0 }));
    // A text of several characters, not all ASCII, before the number.
    assert_eq!(pack_values(&|i| format!("\"job é-{:05}\"", i * 3)).text, Some(kute_events::Affix { prefix: "job é-".into(), width: 5 }));
    // Nothing before the number.
    assert_eq!(pack_values(&|i| format!("\"{:04}\"", i)).text, Some(kute_events::Affix { prefix: String::new(), width: 4 }));
    let stays_text: [&dyn Fn(u32) -> String; 10] = [
        &|i| if i % 2 == 0 { format!("\"n{:02}\"", i % 50) } else { format!("\"n{}\"", 100 + i) }, // padded and of two widths
        &|i| format!("\"{}{}\"", if i % 2 == 0 { "a" } else { "b" }, i),                           // two texts
        &|i| format!("\"n\\\\{}\"", i),                                                             // a backslash in the text
        &|i| format!("\"n\u{7f}{:04}\"", i),                                                       // DEL in the text: JSON leaves it as it is
        &|i| format!("\"n\u{85}{:04}\"", i),                                                       // a C1 control character, the same
        &|i| format!("\"\u{9f}{}\"", i),                                                           // nothing but one before the number
        &|i| format!("\"n{}x\"", i),                                                                // no number at the end
        &|i| format!("\"n{}\"", 1_000_000_000_000_000_000u64 + u64::from(i)),                      // nineteen digits
        &|i| if i == 599 { "\"n\"".to_string() } else { format!("\"n{i}\"") },                     // one without a number
        &|i| if i == 599 { "7".to_string() } else { format!("\"n{i}\"") },                         // one that is not a string
    ];
    for (n, value) in stays_text.iter().enumerate() {
        let column = pack_values(*value);
        assert_eq!((column.kind, column.text), (Kind::Json, None), "case {n}");
    }
    // Whole numbers that do not grow are stored each by itself.
    assert_eq!(
        pack_values(&|i| {
            let mut x = i + 1;
            for _ in 0..3 {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
            }
            (x % 50).to_string()
        })
        .kind,
        Kind::Whole
    );
    // Entities that are plain numbers, and ones that are names of two
    // kinds, and names with a control character JSON does not escape:
    // whatever `pack` returns, `unpack` reads.
    let grouped = Layout { symbol_field: "event".into(), time_field: None, group_field: Some("id".into()) };
    let ids: [(&dyn Fn(u32) -> String, bool); 5] = [
        (&|i| (i / 3 + 5000).to_string(), true),
        (&|i| format!("\"w{}\"", i / 3), true),
        (&|i| if i % 2 == 0 { format!("\"w{i}\"") } else { i.to_string() }, false),
        (&|i| format!("\"a\u{7f}{:04}\"", i / 3), false),
        (&|i| format!("\"a\u{85}{:04}\"", i / 3), false),
    ];
    for (n, (id, as_numbers)) in ids.iter().enumerate() {
        let source: String = (0..900u32).map(|i| format!("{{\"event\":\"e\",\"id\":{}}}\n", id(i))).collect();
        let (container, report) = pack(source.as_bytes(), &grouped).unwrap();
        assert_eq!(unpack(&container, LIMIT).unwrap(), source.as_bytes(), "case {n}");
        assert!(report.header.byte_exact, "case {n}");
        let entities = report.header.columns.iter().find(|c| c.name == "@entities").unwrap();
        assert_eq!(entities.kind != Kind::Json, *as_numbers, "case {n}");
    }
}

/// A header that claims what its format does not have, or a prefix that
/// could not be written back, is refused; a changed prefix or width gives
/// other records and is caught by the digest.
#[test]
fn a_changed_description_of_a_number_column_is_refused() {
    let source = id_events(500);
    let (container, report) = pack(source.as_bytes(), &layout()).unwrap();
    assert_eq!(report.header.format, 2);
    let changes: [(&str, &str); 6] = [
        ("\"format\":2", "\"format\":1"),
        ("\"format\":2", "\"format\":3"),
        ("\"prefix\":\"w\"", "\"prefix\":\"x\""),
        ("\"prefix\":\"w\"", "\"prefix\":\"w\\\"\""),
        ("\"width\":7", "\"width\":8"),
        ("\"width\":7", "\"width\":19"),
    ];
    for (from, to) in changes {
        let changed = rebuilt(&container, |text| {
            assert!(text.contains(from), "{from}");
            text.replacen(from, to, 1)
        });
        assert!(unpack(&changed, LIMIT).is_err(), "{from} to {to}");
    }
    // A prefix on a column of text.
    let changed = rebuilt(&container, |text| text.replacen("\"name\":\"@names\",\"kind\":\"json\"", "\"name\":\"@names\",\"kind\":\"json\",\"text\":{\"prefix\":\"a\",\"width\":1}", 1));
    assert!(unpack(&changed, LIMIT).unwrap_err().to_string().contains("holds no numbers"));
}

/// Containers written by the KUTE 0.10.0 release itself (`kute events
/// pack --symbol-field state --time-field t --group-field workflow`, with
/// `--codec zlib` and with the default), kept as files. They are read to
/// the records they were packed from, and `old_format` still writes the
/// same bytes: "format 1 is still read" and "`--old-format` is what 0.10
/// wrote" are checked against what 0.10 made, not against this build.
///
/// The bytes of a column come from the compression library. If a later
/// version of zlib or Zstandard packs differently, the byte-for-byte
/// half of this test changes with it and the reading half must not.
#[test]
fn containers_written_by_kute_0_10_are_read_and_old_format_still_writes_them() {
    let source: &[u8] = include_bytes!("fixtures/events.jsonl");
    let layout = Layout { symbol_field: "state".into(), time_field: Some("t".into()), group_field: Some("workflow".into()) };
    #[cfg_attr(not(feature = "zstd"), allow(unused_mut))]
    let mut recorded: Vec<(Codec, &[u8])> = vec![(Codec::Zlib, include_bytes!("fixtures/events-0.10.0-zlib.kev"))];
    #[cfg(feature = "zstd")]
    recorded.push((Codec::Zstd, include_bytes!("fixtures/events-0.10.0-zstd.kev")));
    for (codec, container) in recorded {
        let (header, _) = kute_events::header(container).unwrap();
        assert_eq!((header.format, header.events, header.byte_exact), (1, 240, true), "{codec:?}");
        assert!(header.columns.iter().all(|c| c.codec == codec && c.text.is_none() && c.kind != Kind::Whole), "{codec:?}");
        assert_eq!(unpack(container, source.len() as u64).unwrap(), source, "{codec:?}");
        let (again, report) = kute_events::pack_options(source, &layout, kute_events::PackOptions { codec, old_format: true }).unwrap();
        assert_eq!(report.header, header, "{codec:?}: the header 0.10 wrote");
        assert_eq!(again, container, "{codec:?}: the bytes 0.10 wrote");
        // Without `old_format` the same records make a format 2 container,
        // which 0.10 does not read, and which is smaller.
        let (new, report) = kute_events::pack_with(source, &layout, codec).unwrap();
        assert_eq!(report.header.format, 2, "{codec:?}");
        assert!(new.len() < container.len(), "{codec:?}: {} against {}", new.len(), container.len());
        assert_eq!(unpack(&new, source.len() as u64).unwrap(), source, "{codec:?}");
    }
}
