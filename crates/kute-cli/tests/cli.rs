//! MVP criterion: CLI training, encoding and decoding work.
//!
//! Drives the real `kute` binary through the five documented use cases
//! (docs/use-cases.md). If a command in that document changes, change it here.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn kute(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_kute")).current_dir(dir).args(args).output().expect("run kute")
}

fn ok(dir: &Path, args: &[&str]) -> serde_json::Value {
    let out = kute(dir, args);
    assert!(out.status.success(), "kute {args:?} failed: {}", String::from_utf8_lossy(&out.stderr));
    serde_json::from_slice(&out.stdout).unwrap_or_else(|e| panic!("kute {args:?} did not print JSON ({e}): {}", String::from_utf8_lossy(&out.stdout)))
}

fn fails(dir: &Path, args: &[&str]) -> String {
    let out = kute(dir, args);
    assert!(!out.status.success(), "kute {args:?} should have failed");
    assert!(out.stdout.is_empty(), "a failed command must not print a result");
    String::from_utf8_lossy(&out.stderr).to_string()
}

fn workdir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("kute-cli-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let report = ok(&dir, &["sample-data", "--output", "data"]);
    assert_eq!(report["synthetic"], true);
    dir
}

fn read(dir: &Path, name: &str) -> Vec<u8> {
    std::fs::read(dir.join(name)).unwrap()
}

#[test]
fn use_case_1_text() {
    let dir = workdir("text");
    let trained = ok(&dir, &["train", "--input", "data/words-train.txt", "--id", "example:words", "--vocab-size", "2000", "--embed-test-vectors", "--output", "words.kvf"]);
    assert_eq!(trained["summary"]["algorithm"], "bpe");
    assert_eq!(trained["summary"]["tokens"], 2000);
    let encoded = ok(&dir, &["encode", "--vocab", "words.kvf", "--input", "data/words-eval.txt", "--output", "words-eval.kute"]);
    assert!(encoded["tokens"].as_u64().unwrap() * 2 < encoded["input_bytes"].as_u64().unwrap());
    ok(&dir, &["decode", "--vocab", "words.kvf", "--input", "words-eval.kute", "--output", "words-eval.out"]);
    assert_eq!(read(&dir, "words-eval.out"), read(&dir, "data/words-eval.txt"));
    // decode to stdout is the same bytes
    let out = kute(&dir, &["decode", "--vocab", "words.kvf", "--input", "words-eval.kute"]);
    assert_eq!(out.stdout, read(&dir, "data/words-eval.txt"));

    // the compressed container is smaller and decodes to the same bytes
    let packed = ok(&dir, &["encode", "--vocab", "words.kvf", "--input", "data/words-eval.txt", "--output", "words-eval.packed.kute", "--compress"]);
    assert_eq!(packed["tokens"], encoded["tokens"]);
    assert!(packed["serialized_bytes"].as_u64().unwrap() < encoded["serialized_bytes"].as_u64().unwrap());
    ok(&dir, &["decode", "--vocab", "words.kvf", "--input", "words-eval.packed.kute", "--output", "words-eval.packed.out"]);
    assert_eq!(read(&dir, "words-eval.packed.out"), read(&dir, "data/words-eval.txt"));

    let validated = ok(&dir, &["validate", "words.kvf"]);
    assert_eq!(validated["failures"].as_array().unwrap().len(), 0);
    assert!(validated["vectors"].as_u64().unwrap() >= 1);
    let inspected = ok(&dir, &["inspect", "words.kvf", "--longest", "3"]);
    assert_eq!(inspected["summary"]["id"], "example:words");
    assert_eq!(inspected["longest_learned_tokens"].as_array().unwrap().len(), 3);
    let token = ok(&dir, &["inspect", "words.kvf", "--token", "300"]);
    assert_eq!(token["token_id"], 300);
    assert_eq!(token["vocabulary_id"], "example:words");
    assert!(token["content_hash"].as_str().unwrap().starts_with("sha256:"));

    let bench = ok(&dir, &["benchmark", "--vocab", "words.kvf", "--dataset", "data/words-eval.txt", "--iterations", "1"]);
    assert_eq!(bench["evaluation"]["round_trip_raw_exact"], true);
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn use_case_2_binary() {
    let dir = workdir("binary");
    ok(&dir, &["train", "--input", "data/frames-train.bin", "--id", "example:frames", "--adapter", "binary", "--vocab-size", "600", "--output", "frames.kvf"]);
    ok(&dir, &["encode", "--vocab", "frames.kvf", "--input", "data/frames-eval.bin", "--output", "frames.kute"]);
    ok(&dir, &["decode", "--vocab", "frames.kvf", "--input", "frames.kute", "--output", "frames.out"]);
    assert_eq!(read(&dir, "frames.out"), read(&dir, "data/frames-eval.bin"));
    // The kute binary itself is as arbitrary as binary input gets.
    std::fs::copy(env!("CARGO_BIN_EXE_kute"), dir.join("kute.bin")).unwrap();
    ok(&dir, &["encode", "--vocab", "frames.kvf", "--input", "kute.bin", "--output", "kute.kute"]);
    ok(&dir, &["decode", "--vocab", "frames.kvf", "--input", "kute.kute", "--output", "kute.out"]);
    assert_eq!(read(&dir, "kute.out"), read(&dir, "kute.bin"));
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn use_case_3_agent_messages() {
    let dir = workdir("messages");
    let trained = ok(&dir, &["train", "--input", "data/messages-train.jsonl", "--id", "example:agent:messages", "--adapter", "jsonl", "--vocab-size", "1200", "--output", "messages.kvf"]);
    assert_eq!(trained["summary"]["adapter"], "jsonl");
    assert_eq!(trained["summary"]["adapter_lossless"], false);
    ok(&dir, &["encode", "--vocab", "messages.kvf", "--input", "data/messages-eval.jsonl", "--output", "messages.kute"]);
    ok(&dir, &["decode", "--vocab", "messages.kvf", "--input", "messages.kute", "--output", "messages.out"]);
    let parse = |b: Vec<u8>| -> Vec<serde_json::Value> { String::from_utf8(b).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect() };
    assert_eq!(parse(read(&dir, "messages.out")), parse(read(&dir, "data/messages-eval.jsonl")));
    let bench = ok(&dir, &["benchmark", "--vocab", "messages.kvf", "--dataset", "data/messages-eval.jsonl", "--iterations", "1"]);
    assert_eq!(bench["evaluation"]["round_trip_canonical_exact"], true);
    assert_eq!(bench["evaluation"]["round_trip_raw_exact"], false);
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn use_case_4_industrial_events() {
    let dir = workdir("events");
    let trained = ok(&dir, &[
        "train", "--input", "data/alarms-train.jsonl", "--id", "kute:industrial:events", "--algorithm", "sequence-bpe",
        "--adapter", "jsonl-events", "--adapter-option", "field=tag", "--vocab-size", "64", "--output", "industrial.kvf",
    ]);
    assert_eq!(trained["summary"]["payload_kind"], "symbols");
    let inspected = ok(&dir, &["inspect", "industrial.kvf", "--longest", "5"]);
    let longest = inspected["longest_learned_tokens"].as_array().unwrap();
    assert!(longest.iter().any(|t| t["payload"].as_array().is_some_and(|p| p.len() >= 3)), "expected composite event tokens");
    let ids = ok(&dir, &["encode", "--vocab", "industrial.kvf", "--input", "data/alarms-eval.jsonl"]);
    assert_eq!(ids["vocabulary_id"], "kute:industrial:events");
    assert!(ids["ids"].as_array().unwrap().len() > 100);
    // A frozen vocabulary meets an event it has never seen.
    let mut novel = read(&dir, "data/alarms-eval.jsonl");
    novel.extend_from_slice(b"{\"tag\":\"VALVE_7_STUCK\"}\n");
    std::fs::write(dir.join("novel.jsonl"), &novel).unwrap();
    let refused = fails(&dir, &["encode", "--vocab", "industrial.kvf", "--input", "novel.jsonl", "--output", "novel.kute"]);
    assert!(refused.contains("VALVE_7_STUCK"), "{refused}");
    let escaped = ok(&dir, &["encode", "--vocab", "industrial.kvf", "--input", "novel.jsonl", "--output", "novel.kute", "--unknown", "escape", "--compress"]);
    assert_eq!(escaped["escaped_symbols"], 1);
    let over = fails(&dir, &["decode", "--vocab", "industrial.kvf", "--input", "novel.kute", "--output", "novel.out", "--max-units", "5"]);
    assert!(over.contains("limit exceeded"), "{over}");
    ok(&dir, &["decode", "--vocab", "industrial.kvf", "--input", "novel.kute", "--output", "novel.out"]);
    let decoded = String::from_utf8(read(&dir, "novel.out")).unwrap();
    assert!(decoded.trim_end().ends_with("VALVE_7_STUCK\"}"), "the unseen event must come back");
    // A private corpus: no excerpts in the published file.
    ok(&dir, &[
        "train", "--input", "data/alarms-train.jsonl", "--id", "kute:industrial:private", "--algorithm", "sequence-bpe",
        "--adapter", "jsonl-events", "--adapter-option", "field=tag", "--vocab-size", "64", "--output", "private.kvf",
    ]);
    let private: serde_json::Value = serde_json::from_slice(&read(&dir, "private.kvf")).unwrap();
    assert_eq!(private["test_vectors"].as_array().unwrap().len(), 0);
    // Discovery needs no vocabulary: patterns with evidence, checked on the
    // evaluation file and against a shuffled control.
    let found = ok(&dir, &[
        "discover", "--input", "data/alarms-train.jsonl", "--adapter-option", "field=tag",
        "--holdout", "data/alarms-eval.jsonl", "--control", "--top", "10", "--output", "patterns.json",
    ]);
    let patterns = found["discovery"]["patterns"].as_array().unwrap();
    assert!(!patterns.is_empty());
    assert!(patterns[0]["support"].as_u64().unwrap() >= 5);
    assert!(patterns[0]["examples"].as_array().is_some_and(|e| !e.is_empty()));
    assert!(found["discovery"]["observation"]["fingerprint"].as_str().unwrap().starts_with("sha256:"));
    assert!(found["held_out"]["confirmed"].as_u64().unwrap() >= 1);
    assert!(found["control"]["coverage"].as_f64().unwrap() < found["discovery"]["coverage"].as_f64().unwrap());
    assert!(dir.join("patterns.json").exists());
    // Evolution: the unseen event becomes a token of the next version, and
    // every old id keeps its meaning.
    let evolved = ok(&dir, &[
        "evolve", "--vocab", "industrial.kvf", "--add", "VALVE_7_STUCK", "--new-version", "0.2.0", "--output", "industrial-0.2.kvf",
    ]);
    assert_eq!(evolved["summary"]["tokens"].as_u64().unwrap(), evolved["parent"]["tokens"].as_u64().unwrap() + 1);
    ok(&dir, &["validate", "industrial-0.2.kvf"]);
    // The compact form of the same vocabulary: same digest, smaller, and
    // every command reads it in place of the JSON file.
    let converted = ok(&dir, &["convert", "--input", "industrial-0.2.kvf", "--output", "industrial-0.2.kvfb"]);
    assert_eq!(converted["digest"], evolved["summary"]["digest"]);
    assert!(converted["output"]["bytes"].as_u64().unwrap() < converted["input"]["bytes"].as_u64().unwrap());
    ok(&dir, &["validate", "industrial-0.2.kvfb"]);
    ok(&dir, &["encode", "--vocab", "industrial-0.2.kvfb", "--input", "novel.jsonl", "--output", "novel-0.2b.kute"]);
    assert_eq!(read(&dir, "novel-0.2b.kute"), {
        ok(&dir, &["encode", "--vocab", "industrial-0.2.kvf", "--input", "novel.jsonl", "--output", "novel-0.2a.kute"]);
        read(&dir, "novel-0.2a.kute")
    });
    let back = ok(&dir, &["convert", "--input", "industrial-0.2.kvfb", "--output", "industrial-0.2-back.kvf"]);
    assert_eq!(back["digest"], evolved["summary"]["digest"]);
    assert_eq!(read(&dir, "industrial-0.2-back.kvf"), read(&dir, "industrial-0.2.kvf"));
    ok(&dir, &["encode", "--vocab", "industrial-0.2.kvf", "--input", "novel.jsonl", "--output", "novel-0.2.kute"]);
    assert!(fails(&dir, &["evolve", "--vocab", "industrial.kvf", "--add", "X", "--new-version", "0.0.1", "--output", "bad.kvf"]).contains("greater"));
    // A step that takes the vocabulary past 256 tokens says so; a small one does not.
    assert_eq!(evolved["warnings"], serde_json::json!([]));
    let many: Vec<String> = (0..260).map(|i| format!("NEW_EVENT_{i}")).collect();
    let mut args = vec!["evolve", "--vocab", "industrial.kvf", "--new-version", "0.3.0", "--output", "wide.kvf"];
    for name in &many {
        args.extend_from_slice(&["--add", name]);
    }
    let wide = ok(&dir, &args);
    assert!(wide["warnings"][0].as_str().unwrap().contains("past 256"), "{}", wide["warnings"]);
    // Two processes: one serves with no vocabulary, the other shares its
    // vocabulary, proposes the new event and sends a file.
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let address = format!("127.0.0.1:{port}");
    let server = std::process::Command::new(env!("CARGO_BIN_EXE_kute"))
        .current_dir(&dir)
        .args(["peer", "serve", "--listen", &address, "--insecure-plain", "--accept-vocabularies", "--accept-proposals", "--output-dir", "received"])
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut sent = None;
    for _ in 0..100 {
        let out = kute(&dir, &[
            "peer", "send", "--connect", &address, "--insecure-plain", "--vocab", "industrial.kvf", "--input", "novel.jsonl",
            "--propose", "VALVE_7_STUCK", "--new-version", "0.2.0",
        ]);
        if out.status.success() {
            sent = Some(serde_json::from_slice::<serde_json::Value>(&out.stdout).unwrap());
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    let sent = sent.expect("the sender never connected");
    assert_eq!(sent["vocabulary_transferred"], true);
    assert_eq!(sent["sent"][0]["receipt_matches"], true);
    let served = server.wait_with_output().unwrap();
    assert!(served.status.success(), "{}", String::from_utf8_lossy(&served.stderr));
    let served: serde_json::Value = serde_json::from_slice(&served.stdout).unwrap();
    assert_eq!(served["vocabularies_received"].as_array().unwrap().len(), 2);
    assert_eq!(served["received"][0]["escaped_symbols"], 0);
    // Both processes derived the same evolved vocabulary as `kute evolve` did.
    assert_eq!(sent["vocabulary_after_proposal"], evolved["summary"]["digest"]);
    let received = String::from_utf8(read(&dir, "received/message-1.bin")).unwrap();
    assert!(received.trim_end().ends_with("VALVE_7_STUCK\"}"));
    // Typed events: two valves interleaved in one file, with times. Grouped,
    // each valve shows OPEN then CLOSE; the report says how long that takes.
    let mut lines = String::new();
    for i in 0..20 {
        for (valve, held) in [("v1", 5), ("v2", 9)] {
            lines.push_str(&format!("{{\"valve\":\"{valve}\",\"tag\":\"OPEN\",\"ms\":{}}}\n", i * 100));
            lines.push_str(&format!("{{\"valve\":\"{valve}\",\"tag\":\"CLOSE\",\"ms\":{}}}\n", i * 100 + held));
        }
    }
    std::fs::write(dir.join("valves.jsonl"), lines).unwrap();
    let timed = ok(&dir, &[
        "discover", "--input", "valves.jsonl", "--symbol-field", "tag", "--group-field", "valve", "--time-field", "ms",
        "--time-unit", "ms", "--schema-id", "kute:test:valves",
    ]);
    assert_eq!(timed["events"]["searched"]["records"], 2);
    assert_eq!(timed["events"]["schema"]["time_unit"], "milliseconds");
    let patterns = timed["discovery"]["patterns"].as_array().unwrap();
    let open_close = patterns.iter().position(|p| p["kind"] == "contiguous" && p["symbols"] == serde_json::json!(["OPEN", "CLOSE"])).unwrap();
    let duration = &timed["events"]["timing"][open_close]["duration"];
    assert_eq!((duration["occurrences"].as_u64(), duration["min"].as_i64(), duration["max"].as_i64()), (Some(40), Some(5), Some(9)));
    assert!(fails(&dir, &["discover", "--input", "valves.jsonl", "--symbol-field", "tag", "--time-field", "nope"]).contains("nope"));
    // Dictionary baseline over the same events, then compare the two.
    ok(&dir, &[
        "train", "--input", "data/alarms-train.jsonl", "--id", "kute:industrial:event-names", "--algorithm", "dictionary",
        "--adapter", "jsonl-events", "--adapter-option", "field=tag", "--vocab-size", "64", "--output", "names.kvf",
    ]);
    let compared = ok(&dir, &["compare", "industrial.kvf", "names.kvf"]);
    assert_eq!(compared["identical_content"], false);
    assert_eq!(compared["only_in_b"], 0);
    assert!(compared["shared_payloads"].as_u64().unwrap() >= 10);
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn use_case_5_tiktoken_export() {
    let dir = workdir("export");
    ok(&dir, &["train", "--input", "data/words-train.txt", "--id", "example:export", "--vocab-size", "1000", "--reserved", "<|endoftext|>", "--output", "export.kvf"]);
    let exported = ok(&dir, &["export", "--vocab", "export.kvf", "--format", "tiktoken", "--output", "export.tiktoken"]);
    assert_eq!(exported["tokens"], 1000);
    let lines = String::from_utf8(read(&dir, "export.tiktoken")).unwrap().lines().count();
    assert_eq!(lines, 999);
    let meta: serde_json::Value = serde_json::from_slice(&read(&dir, "export.tiktoken.json")).unwrap();
    assert_eq!(meta["special_tokens"]["<|endoftext|>"], 999);
    assert_eq!(meta["explicit_n_vocab"], 1000);
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn bad_input_fails_cleanly() {
    let dir = workdir("errors");
    ok(&dir, &["train", "--input", "data/words-train.txt", "--id", "example:a", "--vocab-size", "400", "--output", "a.kvf"]);
    ok(&dir, &["train", "--input", "data/frames-train.bin", "--id", "example:b", "--adapter", "binary", "--vocab-size", "400", "--output", "b.kvf"]);
    ok(&dir, &["encode", "--vocab", "a.kvf", "--input", "data/words-eval.txt", "--output", "a.kute"]);

    assert!(fails(&dir, &["train", "--input", "data/words-train.txt", "--id", "Not Valid", "--output", "x.kvf"]).contains("invalid identifier"));
    assert!(fails(&dir, &["train", "--input", "data/words-train.txt", "--id", "example:x", "--vocab-version", "1.0", "--output", "x.kvf"]).contains("version"));
    assert!(fails(&dir, &["train", "--input", "no-such-file.txt", "--id", "example:x", "--output", "x.kvf"]).contains("no-such-file"));
    assert!(fails(&dir, &["train", "--input", "data/frames-train.bin", "--id", "example:x", "--output", "x.kvf"]).contains("UTF-8"));
    // Same path, different content: refused without --force.
    assert!(fails(&dir, &["train", "--input", "data/words-train.txt", "--id", "example:a", "--vocab-size", "500", "--output", "a.kvf"]).contains("immutable"));
    ok(&dir, &["train", "--input", "data/words-train.txt", "--id", "example:a", "--vocab-size", "400", "--output", "a.kvf"]);
    // A sequence from one vocabulary is not decodable with another.
    assert!(fails(&dir, &["decode", "--vocab", "b.kvf", "--input", "a.kute"]).contains("vocabulary mismatch"));
    // Damaged and foreign files.
    std::fs::write(dir.join("junk.kute"), b"not a token sequence").unwrap();
    assert!(fails(&dir, &["decode", "--vocab", "a.kvf", "--input", "junk.kute"]).contains("not a valid .kute"));
    let mut damaged = String::from_utf8(read(&dir, "a.kvf")).unwrap();
    damaged = damaged.replacen("\"kind\":\"merge\"", "\"kind\":\"byte\"", 1);
    std::fs::write(dir.join("damaged.kvf"), damaged).unwrap();
    assert!(!fails(&dir, &["validate", "damaged.kvf"]).is_empty());
    std::fs::write(dir.join("truncated.kvf"), &read(&dir, "a.kvf")[..2000]).unwrap();
    assert!(fails(&dir, &["inspect", "truncated.kvf"]).contains("not a KVF document"));
    assert!(!fails(&dir, &["export", "--vocab", "a.kvf", "--output", "data"]).is_empty());
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn capabilities_lists_everything_registered() {
    let dir = std::env::temp_dir();
    let caps = ok(&dir, &["capabilities"]);
    let names = |key: &str, field: &str| -> Vec<String> { caps[key].as_array().unwrap().iter().map(|a| a[field].as_str().unwrap().to_string()).collect() };
    for algorithm in ["bpe", "bytes", "char", "dictionary", "sequence-bpe"] {
        assert!(names("algorithms", "algorithm").contains(&algorithm.to_string()), "{algorithm}");
    }
    for adapter in ["binary", "text", "json", "jsonl", "jsonl-events"] {
        assert!(names("adapters", "name").contains(&adapter.to_string()), "{adapter}");
    }
    // Every adapter and algorithm states whether it is lossless.
    assert!(caps["adapters"].as_array().unwrap().iter().all(|a| a["lossless"].is_boolean()));
    assert!(caps["algorithms"].as_array().unwrap().iter().all(|a| a["lossless"].is_boolean()));
}

#[test]
fn events_group_keeps_interleaved_workflows_apart() {
    let dir = workdir("events_group");
    std::fs::write(dir.join("two-builds.jsonl"), include_str!("../../kute-adapters/tests/fixtures/two-builds.jsonl")).unwrap();
    let run = |extra: &[&str]| {
        let mut args = vec!["events", "group", "two-builds.jsonl", "--symbol-field", "event", "--group-field", "session", "--group-field", "workflow"];
        args.extend(["--sequence-field", "seq", "--sequence-start", "0", "--time-field", "ms", "--time-unit", "ms", "--closing-symbol", "failed"]);
        args.extend(extra);
        kute(&dir, &args)
    };
    let out = run(&["--closing-symbol", "ready"]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let lines: Vec<serde_json::Value> = String::from_utf8(out.stdout).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    assert_eq!(
        lines,
        [
            serde_json::json!({"record": {"session": "s", "workflow": "A"}, "slice": 0, "symbols": ["queued", "building", "ready"], "lines": [1, 3, 6], "sequence": [0, 1, 2], "times": [0, 10, 90], "deltas": [0, 10, 80], "closed": true}),
            serde_json::json!({"record": {"session": "s", "workflow": "B"}, "slice": 0, "symbols": ["queued", "building", "failed"], "lines": [2, 4, 5], "sequence": [0, 1, 2], "times": [1, 11, 31], "deltas": [0, 10, 20], "closed": true}),
        ]
    );
    // Without `ready` as an ending, A is not finished: refused, and no file
    // is left, unless open records are asked for.
    let out = run(&["--output", "out.jsonl"]);
    assert!(!out.status.success() && !dir.join("out.jsonl").exists());
    assert!(String::from_utf8_lossy(&out.stderr).contains("line 6: record [\"s\",\"A\"] ends without a closing event"));
    let out = run(&["--allow-open", "--output", "out.jsonl"]);
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!([&report["records"], &report["open_records"], &report["events"]], [2, 1, 6]);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn one_grouped_schema_serves_train_encode_discover_and_live() {
    let dir = workdir("grouped_schema");
    // Forty workflows of four events, interleaved two by two; in every
    // tenth one an event is missing.
    let mut text = String::new();
    for pair in 0..20u64 {
        for n in 0..4u64 {
            for w in [2 * pair, 2 * pair + 1] {
                if w % 10 == 0 && n == 2 {
                    continue;
                }
                let name = ["queued", "building", "testing", "ready"][n as usize];
                text += &format!("{{\"session\":\"s\",\"workflow\":{w},\"seq\":{n},\"ms\":{},\"event\":\"{name}\"}}\n", 100 * pair + 10 * n + w % 2);
            }
        }
    }
    std::fs::write(dir.join("events.jsonl"), &text).unwrap();
    let mut group = vec!["events", "group", "events.jsonl", "--output", "slices.jsonl", "--write-schema", "schema.json", "--symbol-field", "event"];
    group.extend(["--group-field", "session", "--group-field", "workflow", "--sequence-field", "seq", "--time-field", "ms", "--time-unit", "ms", "--closing-symbol", "ready"]);
    let report = ok(&dir, &group);
    assert_eq!([&report["records"], &report["slices"], &report["gaps"]], [40, 44, 4]);

    ok(&dir, &["train", "--input", "events.jsonl", "--grouped-schema", "schema.json", "--id", "test:grouped", "--vocab-size", "64", "--max-token-length", "3", "--output", "v.kvf"]);
    let report = ok(&dir, &["events", "encode", "--vocab", "v.kvf", "--input", "events.jsonl", "--output", "tokens.jsonl"]);
    assert_eq!([&report["events"], &report["records"], &report["slices"]], [156, 40, 44]);
    // Every token leads back to lines that hold its events, of one workflow.
    let source: Vec<serde_json::Value> = text.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    let mut seen = 0;
    for line in String::from_utf8(read(&dir, "tokens.jsonl")).unwrap().lines() {
        let line: serde_json::Value = serde_json::from_str(line).unwrap();
        for token in line["tokens"].as_array().unwrap() {
            assert!(token["symbols"].as_array().unwrap().len() <= 3);
            for (symbol, at) in token["symbols"].as_array().unwrap().iter().zip(token["lines"].as_array().unwrap()) {
                let event = &source[at.as_u64().unwrap() as usize - 1];
                assert_eq!((symbol, &event["workflow"]), (&event["event"], &line["record"][1]));
                seen += 1;
            }
        }
    }
    assert_eq!(seen, 156);
    // The container holds one sequence, so several workflows are refused.
    assert!(fails(&dir, &["encode", "--vocab", "v.kvf", "--input", "events.jsonl"]).contains("separate runs of events"));

    let report = ok(&dir, &["discover", "--input", "events.jsonl", "--grouped-schema", "schema.json", "--window", "0", "--min-support", "2", "--min-cohesion=-100", "--holdout-fraction", "0.25"]);
    let patterns = report["discovery"]["patterns"].as_array().unwrap();
    let places = report["events"]["example_lines"].as_array().unwrap();
    assert_eq!((report["events"]["searched"]["records"].as_u64(), patterns.len()), (Some(33), places.len()));
    for (pattern, places) in patterns.iter().zip(places) {
        for place in places.as_array().unwrap() {
            let events: Vec<_> = place["lines"].as_array().unwrap().iter().map(|at| &source[at.as_u64().unwrap() as usize - 1]).collect();
            assert!(events.iter().all(|e| e["workflow"] == place["record"][1]));
            assert_eq!(events.iter().map(|e| &e["event"]).collect::<Vec<_>>(), pattern["symbols"].as_array().unwrap().iter().collect::<Vec<_>>());
        }
    }

    let live = ["live", "events.jsonl", "--grouped-schema", "schema.json", "--pane", "100000", "--min-support", "1", "--min-cohesion-bits=-100"];
    let out = kute(&dir, &live);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let lines: Vec<serde_json::Value> = String::from_utf8(out.stdout).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    let found: Vec<(Vec<&str>, u64)> = lines[0]["window"]["patterns"].as_array().unwrap().iter()
        .map(|p| (p["symbols"].as_array().unwrap().iter().map(|s| s.as_str().unwrap()).collect(), p["support"].as_u64().unwrap())).collect();
    let support = |symbols: &[&str]| found.iter().find(|(s, _)| s == symbols).map_or(0, |(_, n)| *n);
    // The four with a missing event start alike and are not joined over it.
    assert_eq!((support(&["queued", "building"]), support(&["queued", "building", "testing", "ready"])), (40, 36));
    assert!(found.iter().all(|(s, _)| !s.windows(2).any(|w| w == ["building", "ready"] || w[0] == "ready")));
    let totals = &lines[1]["summary"]["totals"];
    assert_eq!([&totals["gap_ended"], &totals["ended"]], [4, 40]);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn discover_ranks_on_validation_data_however_the_events_are_read() {
    let dir = workdir("rank_on");
    // Thirty workflows of the same three shapes, as lines and as events.
    let shapes = ["ask run run done", "ask run fail ask run done", "note run run done note"];
    let (mut lines, mut events) = (String::new(), String::new());
    for w in 0..30usize {
        lines += &format!("{}\n", shapes[w % 3]);
        for (n, e) in shapes[w % 3].split(' ').enumerate() {
            events += &format!("{{\"w\":{w},\"n\":{n},\"e\":\"{e}\"}}\n");
        }
    }
    std::fs::write(dir.join("lines.txt"), &lines).unwrap();
    std::fs::write(dir.join("events.jsonl"), &events).unwrap();
    std::fs::write(dir.join("schema.json"), r#"{"symbol_field":"e","group_fields":["w"],"sequence_field":"n"}"#).unwrap();
    let common = ["--window", "0", "--min-support", "3", "--min-cohesion=-100"];
    let run = |args: &[&str]| ok(&dir, &[&["discover"], args, &common].concat());
    let symbols = |r: &serde_json::Value| r["discovery"]["patterns"].as_array().unwrap().iter().map(|p| p["symbols"].to_string()).collect::<Vec<_>>();

    let by_lines = run(&["--lines", "--input", "lines.txt", "--rank-fraction", "0.2", "--holdout-fraction", "0.2"]);
    let grouped = run(&["--input", "events.jsonl", "--grouped-schema", "schema.json", "--allow-open", "--rank-fraction", "0.2", "--holdout-fraction", "0.2"]);
    // 6 held out, then a fifth of 24 to rank on.
    assert_eq!([&by_lines["held_out"]["held_out"]["records"], &by_lines["ranking"]["validation"]["records"], &by_lines["discovery"]["observation"]["records"]], [6, 5, 19]);
    assert_eq!(symbols(&by_lines), symbols(&grouped));
    assert_eq!(by_lines["ranking"], grouped["ranking"]);
    let chosen = by_lines["ranking"]["chosen"].as_array().unwrap();
    assert!(!chosen.is_empty() && chosen.iter().enumerate().all(|(i, c)| c["pattern"] == i && c["net_bits"].as_f64().unwrap() > 0.0));
    assert_eq!(grouped["events"]["example_lines"].as_array().unwrap().len(), symbols(&grouped).len());

    // The last groups, whole, or a file; without either, as before.
    let named = run(&["--input", "events.jsonl", "--symbol-field", "e", "--group-field", "w", "--rank-fraction", "0.4"]);
    assert_eq!(named["ranking"]["validation"]["records"], 12);
    let from_file = run(&["--lines", "--input", "lines.txt", "--rank-on", "lines.txt", "--top", "2"]);
    assert_eq!((from_file["ranking"]["validation"]["records"].as_u64(), symbols(&from_file).len()), (Some(30), 2));
    let plain = run(&["--lines", "--input", "lines.txt"]);
    assert!(plain["ranking"].is_null());
    let few = run(&["--lines", "--input", "lines.txt", "--rank-on", "lines.txt", "--rank-min-records", "31"]);
    assert_eq!((few["ranking"]["chosen"].as_array().unwrap().len(), symbols(&few)), (0, symbols(&plain)));
    assert!(fails(&dir, &["discover", "--lines", "--input", "lines.txt", "--rank-on", "lines.txt", "--rank-fraction", "0.2"]).contains("cannot be used with"));
    assert!(fails(&dir, &["discover", "--lines", "--input", "lines.txt", "--rank-fraction", "1.5"]).contains("between 0 and 1"));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn events_bins_and_compare_tell_timing_from_order() {
    let dir = workdir("events_change");
    // Workflows of three events, one started every 100, steps of 10 to 19.
    let events = |from: usize, n: usize, slow: usize, last: &str| {
        let mut lines = Vec::new();
        for w in from..from + n {
            let (a, b) = (slow * (10 + w * 7 % 10), slow * (10 + w * 3 % 10));
            for (seq, (ms, e)) in [(0, "queued"), (a, "building"), (a + b, last)].into_iter().enumerate() {
                lines.push(format!("{{\"w\":{w},\"seq\":{seq},\"ms\":{},\"e\":\"{e}\"}}\n", 100 * w + ms));
            }
        }
        lines
    };
    let write = |name: &str, lines: Vec<String>| std::fs::write(dir.join(name), lines.concat()).unwrap();
    write("before.jsonl", events(0, 6000, 1, "ready"));
    write("same.jsonl", events(6000, 30, 1, "ready"));
    // The same events, stored backwards.
    write("stored.jsonl", events(6000, 30, 1, "ready").into_iter().rev().collect());
    write("slow.jsonl", events(6000, 30, 2, "ready"));
    write("other.jsonl", events(6000, 30, 1, "failed"));
    std::fs::write(dir.join("s.json"), r#"{"symbol_field":"e","group_fields":["w"],"sequence_field":"seq","time_field":"ms","time_unit":"milliseconds"}"#).unwrap();

    let report = ok(&dir, &["events", "bins", "--input", "before.jsonl", "--grouped-schema", "s.json", "--output", "bins.json"]);
    assert_eq!([&report["workflows"], &report["steps"], &report["steps_seen"]], [6000, 2, 12000]);
    let compare = ["events", "compare", "--reference", "before.jsonl", "--grouped-schema", "s.json", "--input", "same.jsonl", "stored.jsonl", "slow.jsonl", "other.jsonl"];
    let report = ok(&dir, &[&compare[..], &["--duration-bins", "bins.json"]].concat());
    let answers = |i: usize| ["order", "timing", "rate"].map(|q| report["inputs"][i]["change"][q]["changed"].as_bool());
    assert_eq!(answers(0), [Some(false); 3]);
    assert_eq!(report["inputs"][0]["change"], report["inputs"][1]["change"]);
    assert_eq!(answers(2), [Some(false), Some(true), Some(false)]);
    assert_eq!(answers(3), [Some(true), Some(false), Some(false)]);
    // Fitted on the reference they are the same bins.
    assert_eq!(ok(&dir, &compare)["inputs"], report["inputs"]);

    let group = ["events", "group", "slow.jsonl", "--symbol-field", "e", "--group-field", "w", "--sequence-field", "seq", "--time-field", "ms", "--duration-bins", "bins.json", "--time-unit"];
    let out = kute(&dir, &[&group[..], &["ms"]].concat());
    let first: serde_json::Value = serde_json::from_slice(out.stdout.split(|b| *b == b'\n').next().unwrap()).unwrap();
    assert_eq!((&first["duration_bins"], &first["deltas"]), (&serde_json::json!([null, 3, 3]), &serde_json::json!([0, 20, 20])));
    assert!(fails(&dir, &[&group[..], &["s"]].concat()).contains("are in milliseconds"));
    std::fs::remove_dir_all(&dir).unwrap();
}
