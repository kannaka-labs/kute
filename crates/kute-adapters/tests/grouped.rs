//! Grouped event records against the two-build fixture of the
//! representation-learning directive (section 3), and what must be refused.

use kute_adapters::grouped::{read_grouped, Gap, GroupedEvents, GroupedOptions, GroupedSchema};
use kute_types::event::TimeUnit;
use kute_types::{KuteError, Result};
use serde_json::json;

const FIXTURE: &str = include_str!("fixtures/two-builds.jsonl");

fn schema() -> GroupedSchema {
    GroupedSchema {
        symbol_field: "event".into(),
        group_fields: vec!["session".into(), "workflow".into()],
        sequence_field: Some("seq".into()),
        sequence_start: Some(0),
        time_field: Some("ms".into()),
        time_unit: Some(TimeUnit::Milliseconds),
        closing_symbols: vec!["ready".into(), "failed".into()],
    }
}

fn read(text: &str) -> Result<GroupedEvents> {
    read_grouped(text.as_bytes(), &schema(), &GroupedOptions::default())
}

/// (workflow, symbols, deltas) of every slice.
fn streams(g: &GroupedEvents) -> Vec<(String, Vec<String>, Vec<i64>)> {
    let mut out: Vec<_> = g.records.iter().flat_map(|r| r.slices.iter().map(|s| (r.key[1].to_string(), s.symbols.clone(), s.deltas()))).collect();
    out.sort();
    out
}

fn problem(text: &str) -> String {
    match read(text) {
        Err(KuteError::InvalidInput(why)) => why,
        other => panic!("expected a refusal, got {other:?}"),
    }
}

fn line(workflow: &str, seq: u64, ms: i64, event: &str) -> String {
    json!({"session": "s", "workflow": workflow, "seq": seq, "ms": ms, "event": event}).to_string() + "\n"
}

#[test]
fn two_interleaved_builds_are_two_records() {
    let g = read(FIXTURE).unwrap();
    assert_eq!(g.records.len(), 2);
    let (a, b) = (&g.records[0], &g.records[1]);
    assert_eq!((&a.key, &b.key), (&vec![json!("s"), json!("A")], &vec![json!("s"), json!("B")]));
    assert_eq!((a.closed, b.closed), (Some(true), Some(true)));
    assert_eq!((a.slices.len(), b.slices.len()), (1, 1));
    assert_eq!(a.slices[0].symbols, ["queued", "building", "ready"]);
    assert_eq!(a.slices[0].deltas(), [0, 10, 80]);
    assert_eq!(a.slices[0].lines, [1, 3, 6]);
    assert_eq!(b.slices[0].symbols, ["queued", "building", "failed"]);
    assert_eq!(b.slices[0].deltas(), [0, 10, 20]);
    assert_eq!(b.slices[0].lines, [2, 4, 5]);
    // In file order the two `queued` events touch. In no slice do they.
    assert!(g.slices().all(|s| s.symbols.windows(2).all(|w| w != ["queued", "queued"])));
}

#[test]
fn a_time_moves_its_own_record_only() {
    let before = read(FIXTURE).unwrap();
    let after = read(&FIXTURE.replace("\"ms\":90", "\"ms\":190")).unwrap();
    assert_eq!(after.records[0].slices[0].deltas(), [0, 10, 180]);
    assert_eq!(after.records[1], before.records[1]);
}

#[test]
fn storage_order_does_not_matter() {
    let expected = streams(&read(FIXTURE).unwrap());
    let lines: Vec<&str> = FIXTURE.lines().collect();
    // All 720 orders of the six lines.
    fn orders(rest: Vec<usize>, taken: Vec<usize>, out: &mut Vec<Vec<usize>>) {
        if rest.is_empty() {
            out.push(taken);
            return;
        }
        for i in 0..rest.len() {
            let (mut rest, mut taken) = (rest.clone(), taken.clone());
            taken.push(rest.remove(i));
            orders(rest, taken, out);
        }
    }
    let mut all = Vec::new();
    orders((0..6).collect(), Vec::new(), &mut all);
    assert_eq!(all.len(), 720);
    for order in all {
        let text: String = order.iter().map(|&i| format!("{}\n", lines[i])).collect();
        let g = read(&text).unwrap();
        assert_eq!(streams(&g), expected, "{order:?}");
        // And the file's own order is still known.
        let sources: Vec<String> = String::from_utf8(g.selected_jsonl().unwrap()).unwrap().lines().map(str::to_string).collect();
        for (at, &i) in order.iter().enumerate() {
            assert_eq!(serde_json::from_str::<serde_json::Value>(&sources[at]).unwrap(), serde_json::from_str::<serde_json::Value>(lines[i]).unwrap());
        }
    }
}

#[test]
fn a_workflow_name_used_in_two_sessions_is_two_records() {
    let other = FIXTURE.replace("\"session\":\"s\"", "\"session\":\"t\"");
    let g = read(&format!("{FIXTURE}{other}")).unwrap();
    assert_eq!(g.records.len(), 4);
    // Values are compared as JSON values, and never glued together.
    let mut schema = schema();
    (schema.sequence_field, schema.sequence_start, schema.time_field, schema.time_unit) = (None, None, None, None);
    schema.closing_symbols.clear();
    let text = [json!({"session": 1, "workflow": "A"}), json!({"session": "1", "workflow": "A"}), json!({"session": "x", "workflow": "yA"}), json!({"session": "xy", "workflow": "A"})]
        .map(|mut v| {
            v["event"] = json!("e");
            v.to_string() + "\n"
        })
        .concat();
    let g = read_grouped(text.as_bytes(), &schema, &GroupedOptions::default()).unwrap();
    assert_eq!(g.records.len(), 4);
    // No closing names and no sequence: nothing is claimed about either.
    assert!(g.records.iter().all(|r| r.closed.is_none() && r.slices.len() == 1 && r.slices[0].sequence.is_empty() && r.slices[0].deltas().is_empty()));
}

#[test]
fn a_gap_ends_a_slice() {
    let text = line("A", 0, 0, "queued") + &line("A", 1, 10, "building") + &line("A", 4, 70, "building") + &line("A", 5, 90, "ready");
    let g = read(&text).unwrap();
    let slices = &g.records[0].slices;
    assert_eq!(slices.len(), 2);
    assert_eq!((slices[0].gap_before, slices[1].gap_before), (None, Some(Gap { from: 2, to: 3 })));
    assert_eq!(slices[0].symbols, ["queued", "building"]);
    assert_eq!(slices[1].symbols, ["building", "ready"]);
    // The step over the gap is not passed off as the time between two neighbours.
    assert_eq!(slices[1].deltas(), [0, 20]);
    assert_eq!(slices[1].times, [70, 90]);
    // A record whose start is missing says so.
    let g = read(&(line("A", 2, 5, "building") + &line("A", 3, 6, "ready"))).unwrap();
    assert_eq!(g.records[0].slices[0].gap_before, Some(Gap { from: 0, to: 1 }));
}

#[test]
fn what_is_wrong_is_refused_and_named() {
    let ok = line("A", 0, 0, "queued");
    for (text, why) in [
        (ok.clone() + &line("A", 0, 1, "ready"), "line 2: record [\"s\",\"A\"] already has sequence number 0, on line 1"),
        (line("A", 0, 9, "queued") + &line("A", 1, 8, "ready"), "line 2: record [\"s\",\"A\"] goes back in time, from 9 on line 1 to 8"),
        (ok.clone(), "line 1: record [\"s\",\"A\"] ends without a closing event"),
        (line("A", 0, 0, "ready") + &line("A", 1, 1, "failed"), "goes on after its closing event \"ready\""),
        (line("A", 0, i64::MIN, "queued") + &line("A", 1, i64::MAX, "ready"), "too large for 64 bits"),
        ("{\"session\":\"s\",\"seq\":0,\"ms\":0,\"event\":\"ready\"}\n".into(), "line 1: no field \"workflow\""),
        ("{\"session\":\"s\",\"workflow\":null,\"seq\":0,\"ms\":0,\"event\":\"ready\"}\n".into(), "group field \"workflow\" must be"),
        ("{\"session\":\"s\",\"workflow\":\"A\",\"ms\":0,\"event\":\"ready\"}\n".into(), "no field \"seq\""),
        (ok.replace("\"seq\":0", "\"seq\":-1"), "whole number from 0"),
        (ok.replace("\"ms\":0", "\"ms\":0.5"), "time field \"ms\" must be a whole number"),
        (ok.replace("\"queued\"", "\"\""), "event field \"event\" must be a string"),
        ("{\"session\":\"s\",\"workflow\":\"A\",\"workflow\":\"B\",\"seq\":0,\"ms\":0,\"event\":\"ready\"}\n".into(), "repeats the key"),
        ("{\"session\":\n".into(), "not usable JSON"),
        ("[1]\n".into(), "not a JSON object"),
    ] {
        let said = problem(&text);
        assert!(said.contains(why), "{text}: {said}");
    }
    // The lines of a record may come in any order, but its times may not
    // disagree with its numbers.
    assert!(problem(&(line("A", 1, 5, "ready") + &line("A", 0, 6, "queued"))).contains("goes back in time"));
}

#[test]
fn problems_are_all_counted_and_few_are_shown() {
    let long = "x".repeat(5000);
    let text: String = (0..1000).map(|i| line(&format!("{i}{long}"), 0, 0, "queued")).collect();
    let said = problem(&text);
    assert!(said.contains("1000 problem(s)") && said.contains("and 992 more"), "{said}");
    assert!(said.len() < 2000, "{} bytes", said.len());
    // A character that straddles the cut does not stop the report.
    assert!(problem(&line(&"é".repeat(200), 0, 0, "queued")).contains("without a closing event"));
}

#[test]
fn open_records_are_kept_only_when_asked_and_marked() {
    let options = GroupedOptions { allow_open: true, ..Default::default() };
    let g = read_grouped((line("A", 0, 0, "queued") + &line("B", 0, 0, "ready")).as_bytes(), &schema(), &options).unwrap();
    assert_eq!([g.records[0].closed, g.records[1].closed], [Some(false), Some(true)]);
    // Everything else is still refused.
    assert!(read_grouped((line("A", 0, 0, "queued") + &line("A", 0, 0, "ready")).as_bytes(), &schema(), &options).is_err());
}

#[test]
fn a_limit_is_an_error_and_not_a_cut() {
    let limited = |text: &str, options: GroupedOptions| match read_grouped(text.as_bytes(), &schema(), &options) {
        Err(KuteError::LimitExceeded(why)) => why,
        other => panic!("{other:?}"),
    };
    let one = GroupedOptions { max_open_records: 1, ..Default::default() };
    assert!(limited(FIXTURE, one.clone()).contains("line 2: more than 1 records are open"));
    // One after the other is never more than one open.
    let turns = line("A", 0, 0, "queued") + &line("A", 1, 1, "ready") + &line("B", 0, 2, "queued") + &line("B", 1, 3, "failed");
    assert_eq!(read_grouped(turns.as_bytes(), &schema(), &one).unwrap().records.len(), 2);
    assert!(limited(FIXTURE, GroupedOptions { max_bytes: 100, ..Default::default() }).contains("more than 100 bytes"));
    assert!(limited(&" ".repeat((1 << 20) + 1), GroupedOptions::default()).contains("longer than"));
}

#[test]
fn schemas_that_cannot_work_are_refused() {
    let refused = |change: &dyn Fn(&mut GroupedSchema)| {
        let mut s = schema();
        change(&mut s);
        read_grouped(FIXTURE.as_bytes(), &s, &GroupedOptions::default()).is_err_and(|e| matches!(e, KuteError::InvalidConfig(_)))
    };
    assert!(refused(&|s| s.group_fields.clear()));
    assert!(refused(&|s| s.group_fields.push("event".into())));
    assert!(refused(&|s| s.time_unit = None));
    assert!(refused(&|s| s.sequence_field = None));
    assert!(refused(&|s| s.closing_symbols.push(String::new())));
    assert!(!refused(&|_| {}));
}

#[test]
fn a_slice_reads_back_through_the_events_adapter() {
    use kute_core::ModalityAdapter;
    let g = read(FIXTURE).unwrap();
    for slice in g.slices() {
        let input = kute_adapters::JsonlEventsAdapter.ingest(&slice.document().unwrap(), &Default::default()).unwrap();
        assert_eq!(input, slice.input());
    }
}

#[test]
fn the_adapter_gives_records_and_refuses_to_join_them() {
    use kute_adapters::grouped::GroupedEventsAdapter;
    use kute_core::ModalityAdapter;
    let schema = GroupedSchema::from_json(br#"{"symbol_field":"event","group_fields":["session","workflow"],"sequence_field":"seq"}"#).unwrap();
    let config = schema.adapter_config(false).unwrap();
    let text = include_bytes!("fixtures/two-builds.jsonl");
    assert_eq!(GroupedEventsAdapter.ingest_records(text, &config).unwrap().len(), 2);
    let why = GroupedEventsAdapter.ingest(text, &config).unwrap_err().to_string();
    assert!(why.contains("holds 2 separate runs"), "{why}");

    // What a vocabulary stores does not depend on how the schema was typed.
    let spaced = kute_types::AdapterConfig::default().with("schema", r#"{ "sequence_field": "seq", "symbol_field": "event", "group_fields": ["session", "workflow"] }"#).with("allow_open", "false");
    assert_eq!(GroupedEventsAdapter.spec(&spaced), GroupedEventsAdapter.spec(&config));

    // A misspelled key or option is told, not passed over.
    assert!(GroupedSchema::from_json(br#"{"symbol_field":"event","group_fields":["w"],"closing_symbol":["end"]}"#).is_err());
    assert!(GroupedEventsAdapter.ingest_records(text, &config.with("alow_open", "true")).is_err());
}

#[test]
fn a_split_never_cuts_a_record() {
    let mut text = String::new();
    for w in 0..10 {
        for n in [0, 1, 5, 6] {
            text += &format!("{{\"w\":{w},\"n\":{n},\"event\":\"e{n}\"}}\n");
        }
    }
    let schema = GroupedSchema::from_json(br#"{"symbol_field":"event","group_fields":["w"],"sequence_field":"n"}"#).unwrap();
    let all = read_grouped(text.as_bytes(), &schema, &GroupedOptions::default()).unwrap();
    let (head, tail) = all.split_last(0.25).unwrap();
    assert_eq!((head.records.len(), tail.records.len(), tail.slices().count()), (8, 2, 4));
    let stream = tail.event_stream("test").unwrap();
    let keys: Vec<_> = stream.records.iter().map(|r| r.key.as_deref().unwrap()).collect();
    assert_eq!(keys, ["[8]", "[8]#1", "[9]", "[9]#1"]);
}
