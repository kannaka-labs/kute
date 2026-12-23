//! `kute events stream` and `kute events pack --old-format`, through the
//! real `kute` binary.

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
    let dir = std::env::temp_dir().join(format!("kute-events-stream-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn read(dir: &Path, name: &str) -> Vec<u8> {
    std::fs::read(dir.join(name)).unwrap()
}

fn events(from: u32, to: u32) -> String {
    (from..to)
        .map(|i| {
            let workflow = 500 + i / 4 + i % 2;
            format!("{{\"agent\":\"a{:02}\",\"session\":\"s{:06}\",\"state\":\"{}\",\"t\":{},\"workflow\":\"w{workflow:07}\"}}\n", workflow % 30, workflow / 3, ["pending", "running", "succeeded"][(i % 3) as usize], i * 900 + i % 7)
        })
        .collect()
}

#[test]
fn a_stream_is_packed_added_to_closed_and_read_back() {
    let dir = workdir("roundtrip");
    std::fs::write(dir.join("all.jsonl"), events(0, 300)).unwrap();
    std::fs::write(dir.join("first.jsonl"), events(0, 200)).unwrap();
    std::fs::write(dir.join("one.jsonl"), events(200, 201)).unwrap();
    std::fs::write(dir.join("rest.jsonl"), events(201, 300)).unwrap();

    // One event a frame is the default.
    let packed = ok(&dir, &["events", "stream", "pack", "all.jsonl", "--output", "all.kes", "--time-field", "t"]);
    assert_eq!((packed["report"]["events"].as_u64(), packed["report"]["frames"].as_u64(), packed["report"]["closed"].as_bool()), (Some(300), Some(300), Some(true)));
    let back = ok(&dir, &["events", "stream", "unpack", "all.kes", "--output", "all.back"]);
    assert_eq!(read(&dir, "all.back"), read(&dir, "all.jsonl"));
    assert_eq!(back["bytes"].as_u64(), Some(read(&dir, "all.jsonl").len() as u64));
    let seen = ok(&dir, &["events", "stream", "inspect", "all.kes", "--frames"]);
    assert_eq!(seen["frames"].as_array().unwrap().len(), 300);
    assert!(seen["bytes_per_event"].as_f64().unwrap() < 40.0, "{}", seen["bytes_per_event"]);
    assert_eq!(seen["report"]["header"]["time_field"], "t");
    // Standard output when no file is named.
    let out = kute(&dir, &["events", "stream", "unpack", "all.kes"]);
    assert!(out.status.success());
    assert_eq!(out.stdout, read(&dir, "all.jsonl"));

    // Left open, added to twice, closed: the same stream as when the
    // frames are cut the same way in one go.
    ok(&dir, &["events", "stream", "pack", "first.jsonl", "--output", "grown.kes", "--time-field", "t", "--frame-events", "200", "--open"]);
    let open = fails(&dir, &["events", "stream", "unpack", "grown.kes", "--output", "no.back"]);
    assert!(open.contains("no closing frame"), "{open}");
    assert!(!dir.join("no.back").exists());
    ok(&dir, &["events", "stream", "unpack", "grown.kes", "--output", "open.back", "--allow-open"]);
    assert_eq!(read(&dir, "open.back"), read(&dir, "first.jsonl"));
    let added = ok(&dir, &["events", "stream", "append", "grown.kes", "one.jsonl"]);
    assert!(added["added_bytes"].as_u64().unwrap() < 60, "one more event is {} bytes", added["added_bytes"]);
    ok(&dir, &["events", "stream", "append", "grown.kes", "rest.jsonl", "--close"]);
    ok(&dir, &["events", "stream", "unpack", "grown.kes", "--output", "grown.back"]);
    assert_eq!(read(&dir, "grown.back"), read(&dir, "all.jsonl"));
    let closed = fails(&dir, &["events", "stream", "append", "grown.kes", "one.jsonl"]);
    assert!(closed.contains("closed"), "{closed}");
    assert!(fails(&dir, &["events", "stream", "append", "grown.kes"]).contains("--close"));

    // Each codec, and none.
    for codec in ["zlib", "none"] {
        ok(&dir, &["events", "stream", "pack", "all.jsonl", "--output", "c.kes", "--time-field", "t", "--frame-events", "50", "--codec", codec]);
        ok(&dir, &["events", "stream", "unpack", "c.kes", "--output", "c.back"]);
        assert_eq!(read(&dir, "c.back"), read(&dir, "all.jsonl"));
    }
    assert!(fails(&dir, &["events", "stream", "pack", "all.jsonl", "--output", "c.kes", "--codec", "lzma"]).contains("zstd, zlib or none"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_cut_damaged_or_foreign_stream_writes_nothing() {
    let dir = workdir("refusals");
    std::fs::write(dir.join("all.jsonl"), events(0, 120)).unwrap();
    ok(&dir, &["events", "stream", "pack", "all.jsonl", "--output", "all.kes", "--time-field", "t", "--frame-events", "10"]);
    ok(&dir, &["events", "stream", "pack", "all.jsonl", "--output", "other.kes", "--frame-events", "10"]);
    let stream = read(&dir, "all.kes");
    let other = read(&dir, "other.kes");
    let refused = |name: &str, bytes: &[u8], expect: &str| {
        std::fs::write(dir.join(name), bytes).unwrap();
        for allow in [false, true] {
            let mut args = vec!["events", "stream", "unpack", name, "--output", "refused.back"];
            if allow {
                args.push("--allow-open");
            }
            let said = fails(&dir, &args);
            assert!(said.contains(expect), "{name}: {said}");
            assert!(!dir.join("refused.back").exists(), "{name} left output behind");
        }
        assert!(fails(&dir, &["events", "stream", "inspect", name]).contains(expect));
    };
    refused("cut.kes", &stream[..stream.len() - 30], "ends inside frame");
    let mut damaged = stream.clone();
    let middle = damaged.len() / 2;
    damaged[middle] ^= 0x04;
    refused("damaged.kes", &damaged, "event container");
    // The frames of a stream with another header after this one's start.
    let start = 13 + u32::from_le_bytes(stream[9..13].try_into().unwrap()) as usize;
    let other_start = 13 + u32::from_le_bytes(other[9..13].try_into().unwrap()) as usize;
    let mut foreign = stream[..start].to_vec();
    foreign.extend_from_slice(&other[other_start..]);
    refused("foreign.kes", &foreign, "another stream");
    refused("not.kes", b"KUTE-EV1\n....", "not an event stream");
    // The limit, by default and as given.
    let said = fails(&dir, &["events", "stream", "unpack", "all.kes", "--output", "refused.back", "--max-bytes", "100"]);
    assert!(said.contains("--max-bytes 100 (as given)"), "{said}");
    assert!(!dir.join("refused.back").exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn pack_writes_format_2_for_ids_and_format_1_when_asked() {
    let dir = workdir("formats");
    std::fs::write(dir.join("all.jsonl"), events(0, 2000)).unwrap();
    let common = ["--symbol-field", "state", "--time-field", "t", "--group-field", "workflow"];
    let new = ok(&dir, &[&["events", "pack", "all.jsonl", "--output", "new.kev"][..], &common].concat());
    let old = ok(&dir, &[&["events", "pack", "all.jsonl", "--output", "old.kev", "--old-format"][..], &common].concat());
    assert_eq!((new["report"]["header"]["format"].as_u64(), old["report"]["header"]["format"].as_u64()), (Some(2), Some(1)));
    assert!(read(&dir, "new.kev").len() < read(&dir, "old.kev").len());
    for name in ["new", "old"] {
        ok(&dir, &["events", "unpack", &format!("{name}.kev"), "--output", &format!("{name}.back")]);
        assert_eq!(read(&dir, &format!("{name}.back")), read(&dir, "all.jsonl"));
    }
    assert_eq!(ok(&dir, &["events", "inspect", "new.kev"])["columns"].as_array().unwrap().iter().filter(|c| c["text"].is_object()).count(), 3);
    let _ = std::fs::remove_dir_all(&dir);
}
