//! What `kute decode` and `kute events unpack` do with no limit given, and
//! what `kute decode` does with a token container that was changed after
//! it was written. Drives the real `kute` binary.

use kute::{TokenPayload, TokenSequence};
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
    let dir = std::env::temp_dir().join(format!("kute-limits-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    ok(&dir, &["sample-data", "--output", "data"]);
    dir
}

fn read(dir: &Path, name: &str) -> Vec<u8> {
    std::fs::read(dir.join(name)).unwrap()
}

#[test]
fn the_default_output_limit_follows_the_size_of_the_container() {
    use kute_cli::default_output_limit as limit;
    assert_eq!(limit(0), 1 << 20);
    assert_eq!(limit(363), 1 << 20);
    assert_eq!(limit(1048), 1 << 20);
    assert_eq!(limit(1049), 1_049_000);
    assert_eq!(limit(1 << 20), 1000 << 20);
    assert_eq!(limit(2 << 20), 1 << 30);
    assert_eq!(limit(u64::MAX), 1 << 30);
}

/// A few kilobytes that claim millions of copies of the longest token.
#[test]
fn decode_refuses_a_small_container_that_asks_for_tens_of_megabytes_unless_told() {
    let dir = workdir("decode");
    ok(&dir, &["train", "--input", "data/words-train.txt", "--id", "example:words", "--vocab-size", "2000", "--output", "words.kvf"]);
    ok(&dir, &["encode", "--vocab", "words.kvf", "--input", "data/words-eval.txt", "--output", "honest.kute", "--compress"]);
    // The honest file decodes with no option given, as it always did.
    let report = ok(&dir, &["decode", "--vocab", "words.kvf", "--input", "honest.kute", "--output", "honest.out"]);
    assert_eq!(read(&dir, "honest.out"), read(&dir, "data/words-eval.txt"));
    assert_eq!(report["max_bytes"], kute_cli::default_output_limit(read(&dir, "honest.kute").len() as u64));

    let vocabulary = kute::vocab::load(dir.join("words.kvf")).unwrap();
    let (longest, length) = vocabulary
        .tokens
        .iter()
        .filter_map(|t| match &t.payload {
            TokenPayload::Bytes(b) => Some((t.id, b.len() as u64)),
            TokenPayload::Symbols(_) => None,
        })
        .max_by_key(|&(_, n)| n)
        .unwrap();
    let mut sequence = TokenSequence::from_bytes(&read(&dir, "honest.kute")).unwrap();
    let copies = 3_000_000u64;
    sequence.ids = vec![longest; copies as usize];
    let bomb = sequence.to_bytes_compressed().unwrap();
    let output = copies * length;
    assert!(bomb.len() < 64 << 10 && output > 20_000_000, "{} bytes of container for {output} bytes of output", bomb.len());
    assert!(output > kute_cli::default_output_limit(bomb.len() as u64));
    std::fs::write(dir.join("bomb.kute"), &bomb).unwrap();

    // To a file and to standard output alike.
    for args in [&["decode", "--vocab", "words.kvf", "--input", "bomb.kute", "--output", "bomb.out"][..], &["decode", "--vocab", "words.kvf", "--input", "bomb.kute"][..]] {
        let refused = fails(&dir, args);
        assert!(refused.contains("limit exceeded") && refused.contains("--max-bytes") && refused.contains("the default"), "{refused}");
    }
    assert!(!dir.join("bomb.out").exists(), "a refused decode must write nothing");
    // A unit limit alone does not lift the byte limit.
    let refused = fails(&dir, &["decode", "--vocab", "words.kvf", "--input", "bomb.kute", "--output", "bomb.out", "--max-units", "1000000000"]);
    assert!(refused.contains("--max-bytes") && refused.contains("as given"), "{refused}");
    // The caller may ask for it.
    let allowed = ok(&dir, &["decode", "--vocab", "words.kvf", "--input", "bomb.kute", "--output", "bomb.out", "--max-bytes", "1000000000"]);
    assert_eq!(allowed["bytes"], output);
    assert_eq!(std::fs::metadata(dir.join("bomb.out")).unwrap().len(), output);
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn events_unpack_refuses_a_small_container_that_asks_for_megabytes_unless_told() {
    let dir = workdir("unpack");
    let source: String = (0..150_000).map(|_| "{\"event\":\"x\",\"id\":\"a\",\"t\":1}\n").collect();
    std::fs::write(dir.join("same.jsonl"), &source).unwrap();
    let packed = ok(&dir, &["events", "pack", "same.jsonl", "--output", "same.kev", "--symbol-field", "event", "--time-field", "t", "--group-field", "id"]);
    let container = packed["report"]["container_bytes"].as_u64().unwrap();
    assert!(source.len() as u64 > kute_cli::default_output_limit(container), "{container} bytes of container");
    let refused = fails(&dir, &["events", "unpack", "same.kev", "--output", "same.back"]);
    assert!(refused.contains("limit exceeded") && refused.contains("--max-bytes") && refused.contains("the default"), "{refused}");
    assert!(!dir.join("same.back").exists());
    ok(&dir, &["events", "unpack", "same.kev", "--output", "same.back", "--max-bytes", "10000000"]);
    assert_eq!(read(&dir, "same.back"), source.as_bytes());

    // An ordinary file needs no option.
    let ordinary: String = (0..2000).map(|i| format!("{{\"event\":\"e{}\",\"id\":\"w{}\",\"n\":{},\"t\":{}}}\n", i % 7, i % 31, i * 7919 % 1000, 1000 + i * 13)).collect();
    std::fs::write(dir.join("ordinary.jsonl"), &ordinary).unwrap();
    ok(&dir, &["events", "pack", "ordinary.jsonl", "--output", "ordinary.kev", "--symbol-field", "event", "--time-field", "t", "--group-field", "id"]);
    ok(&dir, &["events", "unpack", "ordinary.kev", "--output", "ordinary.back"]);
    assert_eq!(read(&dir, "ordinary.back"), ordinary.as_bytes());
    std::fs::remove_dir_all(dir).ok();
}

/// The two cases `examples/ui-events` found accepted: one id changed to
/// another valid id, and a header rewritten to name the reader's
/// vocabulary. And what a file in the old format still cannot promise.
#[test]
fn decode_refuses_a_changed_id_and_a_rewritten_header() {
    let dir = workdir("checksum");
    let train = |size: &str, output: &str| {
        ok(&dir, &[
            "train", "--input", "data/alarms-train.jsonl", "--id", "kute:industrial:events", "--algorithm", "sequence-bpe",
            "--adapter", "jsonl-events", "--adapter-option", "field=tag", "--vocab-size", size, "--output", output,
        ]);
        kute::vocab::load(dir.join(output)).unwrap().digest().unwrap()
    };
    // The same id and version, other content.
    let (writer, reader) = (train("64", "writer.kvf"), train("48", "reader.kvf"));
    assert!(writer != reader && writer.len() == reader.len());
    let rewrite = |from: &str, to: &str| {
        let bytes = read(&dir, from);
        let at = bytes.windows(writer.len()).position(|w| w == writer.as_bytes()).expect("the header names the writer's vocabulary");
        let mut out = bytes.clone();
        out[at..at + reader.len()].copy_from_slice(reader.as_bytes());
        std::fs::write(dir.join(to), out).unwrap();
    };
    let flip_last_id = |from: &str, to: &str, trailer: usize| {
        let mut bytes = read(&dir, from);
        let at = bytes.len() - trailer - 1;
        bytes[at] ^= 1;
        std::fs::write(dir.join(to), bytes).unwrap();
    };

    let encoded = ok(&dir, &["encode", "--vocab", "writer.kvf", "--input", "data/alarms-eval.jsonl", "--output", "new.kute"]);
    assert_eq!(encoded["container"]["number"], 3);
    assert_eq!(encoded["container"]["checked"], true);
    let decoded = ok(&dir, &["decode", "--vocab", "writer.kvf", "--input", "new.kute", "--output", "new.out", "--require-checksum"]);
    assert_eq!(decoded["container"]["checked"], true);

    flip_last_id("new.kute", "new-flipped.kute", 8);
    rewrite("new.kute", "new-rewritten.kute");
    for (input, vocabulary) in [("new-flipped.kute", "writer.kvf"), ("new-rewritten.kute", "reader.kvf")] {
        let refused = fails(&dir, &["decode", "--vocab", vocabulary, "--input", input, "--output", "refused.out"]);
        assert!(refused.contains("checksum does not match"), "{input}: {refused}");
        assert!(!dir.join("refused.out").exists());
    }
    // The compressed container's header is bound in the same way.
    assert_eq!(ok(&dir, &["encode", "--vocab", "writer.kvf", "--input", "data/alarms-eval.jsonl", "--output", "new.c.kute", "--compress"])["container"]["number"], 4);
    rewrite("new.c.kute", "new-rewritten.c.kute");
    assert!(fails(&dir, &["decode", "--vocab", "reader.kvf", "--input", "new-rewritten.c.kute", "--output", "refused.out"]).contains("checksum does not match"));

    // The old format is still written when asked for, and still read. It
    // decodes to the same bytes, and the report says it was not checked.
    let old = ok(&dir, &["encode", "--vocab", "writer.kvf", "--input", "data/alarms-eval.jsonl", "--output", "old.kute", "--old-format"]);
    assert_eq!(old["container"]["number"], 1);
    assert_eq!(old["serialized_bytes"].as_u64().unwrap() + 8, encoded["serialized_bytes"].as_u64().unwrap());
    let decoded = ok(&dir, &["decode", "--vocab", "writer.kvf", "--input", "old.kute", "--output", "old.out"]);
    assert_eq!(decoded["container"]["checked"], false);
    assert_eq!(read(&dir, "old.out"), read(&dir, "new.out"));
    // A checked container can be made into an unchecked one: its last
    // eight bytes taken off and its format number changed from 3 to 1.
    // After that an id can be changed and nothing in the file shows it.
    // It is read, with a warning on standard error; only
    // --require-checksum refuses it.
    let mut downgraded = read(&dir, "new.kute");
    downgraded.truncate(downgraded.len() - 8);
    assert_eq!(downgraded[4], 3);
    downgraded[4] = 1;
    assert_eq!(downgraded, read(&dir, "old.kute"), "a format 3 container is a format 1 container and a checksum");
    let last = downgraded.len() - 1;
    downgraded[last] ^= 1;
    std::fs::write(dir.join("downgraded.kute"), downgraded).unwrap();
    let out = kute(&dir, &["decode", "--vocab", "writer.kvf", "--input", "downgraded.kute"]);
    assert!(out.status.success());
    assert!(out.stdout != read(&dir, "new.out"), "other events, written without complaint");
    let warning = String::from_utf8_lossy(&out.stderr);
    assert!(warning.contains("warning") && warning.contains("no checksum") && warning.contains("--require-checksum"), "{warning}");
    assert!(fails(&dir, &["decode", "--vocab", "writer.kvf", "--input", "downgraded.kute", "--output", "refused.out", "--require-checksum"]).contains("no checksum"));
    assert!(!dir.join("refused.out").exists());
    // A checked container is read without a word on standard error.
    assert!(kute(&dir, &["decode", "--vocab", "writer.kvf", "--input", "new.kute"]).stderr.is_empty());
    let refused = fails(&dir, &["decode", "--vocab", "writer.kvf", "--input", "old.kute", "--output", "refused.out", "--require-checksum"]);
    assert!(refused.contains("no checksum"), "{refused}");
    // What it cannot promise: both changes are read as other events.
    flip_last_id("old.kute", "old-flipped.kute", 0);
    ok(&dir, &["decode", "--vocab", "writer.kvf", "--input", "old-flipped.kute", "--output", "old-flipped.out"]);
    assert_ne!(read(&dir, "old-flipped.out"), read(&dir, "old.out"));
    rewrite("old.kute", "old-rewritten.kute");
    let accepted = kute(&dir, &["decode", "--vocab", "reader.kvf", "--input", "old-rewritten.kute", "--output", "old-rewritten.out"]);
    if accepted.status.success() {
        assert_ne!(read(&dir, "old-rewritten.out"), read(&dir, "old.out"));
    } else {
        // Only because an id happened to fall outside the smaller vocabulary.
        assert!(String::from_utf8_lossy(&accepted.stderr).contains("unknown token id"));
    }
    // With the option, neither is read at all.
    for input in ["old-flipped.kute", "old-rewritten.kute"] {
        assert!(fails(&dir, &["decode", "--vocab", "reader.kvf", "--input", input, "--output", "refused.out", "--require-checksum"]).contains("no checksum"));
    }
    std::fs::remove_dir_all(dir).ok();
}
