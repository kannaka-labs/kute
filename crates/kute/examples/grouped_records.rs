//! Train one sequence vocabulary, either on a file read as one long
//! sequence or on one record per workflow, and count how many of its tokens
//! are used across the edge of a workflow.
//!
//!     cargo run --release -p kute-engine --example grouped_records -- \
//!         whole|grouped VOCAB_SIZE LONGEST|none TRAIN.jsonl OTHER.jsonl VOCAB.kvf
//!
//! LONGEST is the most events one token may stand for. OTHER is encoded
//! and never learned from: the validation or the test events.
//!
//! Each line of the inputs holds `session`, `workflow`, `t` and `event`.
//! "Whole" puts the workflows one after another, in order of their first
//! event, which is what `kute train` was given in the ui-events example.
//! "Grouped" gives the file to the `grouped-events` adapter as it is.
//! `examples/ui-events/grouped.py` runs this and keeps the results.

use kute::adapters::grouped::{read_grouped, GroupedEvents, GroupedOptions, GroupedSchema};
use kute::event::TimeUnit;
use kute::{AdapterConfig, CanonicalInput, Engine, Modality, Payload, TokenPayload, Tokenizer, TrainingConfig, VocabularyId};
use serde_json::{json, Value};
use std::time::Instant;

type Failure = Box<dyn std::error::Error>;

fn schema() -> GroupedSchema {
    GroupedSchema {
        symbol_field: "event".into(),
        group_fields: vec!["session".into(), "workflow".into()],
        sequence_field: None,
        sequence_start: None,
        time_field: Some("t".into()),
        time_unit: Some(TimeUnit::Milliseconds),
        closing_symbols: Vec::new(),
    }
}

fn read(path: &str) -> Result<GroupedEvents, Failure> {
    Ok(read_grouped(std::io::BufReader::new(std::fs::File::open(path)?), &schema(), &GroupedOptions::default())?)
}

fn whole(events: &GroupedEvents) -> CanonicalInput {
    CanonicalInput { modality: Modality::Events, payload: Payload::Symbols(events.slices().flat_map(|s| s.symbols.iter().cloned()).collect()) }
}

/// Encode, decode, and lay every token over the places it stands for.
fn audit(tokenizer: &dyn Tokenizer, lengths: &[usize], events: &GroupedEvents, by_record: bool) -> Result<Value, Failure> {
    let started = Instant::now();
    let inputs: Vec<CanonicalInput> = if by_record { events.slices().map(|s| s.input()).collect() } else { vec![whole(events)] };
    // First place of every slice in the concatenated events.
    let mut edges = vec![false; events.events() as usize + 1];
    let mut at = 0;
    for slice in events.slices() {
        edges[at] = true;
        at += slice.symbols.len();
    }
    let (mut place, mut tokens, mut crossing, mut decode_errors) = (0, 0u64, 0u64, 0u64);
    let mut uses = vec![0u64; lengths.len()];
    // Every id as a varint, and for every record the number of its ids.
    let varint = |n: u64| (64 - (n | 1).leading_zeros() as u64).div_ceil(7);
    let mut id_bytes = 0;
    for input in &inputs {
        let sequence = tokenizer.encode(input)?;
        for &id in &sequence.ids {
            let length = lengths[id as usize];
            crossing += edges[place + 1..place + length].contains(&true) as u64;
            uses[id as usize] += 1;
            place += length;
        }
        tokens += sequence.ids.len() as u64;
        id_bytes += varint(sequence.ids.len() as u64) + sequence.ids.iter().map(|&id| varint(id as u64)).sum::<u64>();
        decode_errors += (tokenizer.decode(&sequence)?.payload != input.payload) as u64;
    }
    if place != at {
        return Err("the tokens do not cover the events".into());
    }
    Ok(json!({
        "sequences": inputs.len(), "events": at, "tokens": tokens, "tokens_used_across_a_workflow_edge": crossing,
        "decode_errors": decode_errors, "id_bytes": id_bytes, "seconds": started.elapsed().as_secs_f64(), "uses": uses,
    }))
}

fn main() -> Result<(), Failure> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [mode, size, longest, train_path, other, output] = &args[..] else { return Err("whole|grouped VOCAB_SIZE LONGEST|none TRAIN OTHER VOCAB".into()) };
    let by_record = match mode.as_str() {
        "whole" => false,
        "grouped" => true,
        _ => return Err("the first argument is whole or grouped".into()),
    };
    let started = Instant::now();
    let (train, other) = (read(train_path)?, read(other)?);
    let read_seconds = started.elapsed().as_secs_f64();

    let (adapter, reading, document) = if by_record {
        ("grouped-events", schema().adapter_config(false)?, std::fs::read(train_path)?)
    } else {
        ("jsonl-events", AdapterConfig::default().with("field", "event"), train.slices().map(|s| s.document()).collect::<Result<Vec<_>, _>>()?.concat())
    };
    let engine = Engine::new();
    // The id the ui-events example uses, so that the digest can be compared with its report.
    let mut config = TrainingConfig::new(VocabularyId::parse("example:ui:events:workflow")?, size.parse()?);
    if longest != "none" {
        config.max_token_length = Some(longest.parse()?);
    }
    let started = Instant::now();
    let vocabulary = engine.train("sequence-bpe", adapter, &reading, &[document], &config)?;
    let train_seconds = started.elapsed().as_secs_f64();
    kute::vocab::save(&vocabulary, output, true)?;

    let mut lengths = Vec::with_capacity(vocabulary.tokens.len());
    for token in &vocabulary.tokens {
        lengths.push(serde_json::to_value(token)?["symbols"].as_array().map_or(1, Vec::len));
    }
    let tokenizer = engine.tokenizer(vocabulary.clone())?;
    let entire: std::collections::HashSet<&Vec<String>> = train.slices().map(|s| &s.symbols).collect();
    let mut memorised = 0;
    for token in &vocabulary.tokens {
        if let TokenPayload::Symbols(symbols) = &token.payload {
            memorised += (symbols.len() > 1 && entire.contains(symbols)) as u64;
        }
    }
    let mut audits = serde_json::Map::new();
    for (name, events) in [("train", &train), ("other", &other)] {
        for (way, by_record) in [("read as one sequence", false), ("read by record", true)] {
            audits.insert(format!("{name}, {way}"), audit(tokenizer.as_ref(), &lengths, events, by_record)?);
        }
    }
    println!("{}", json!({
        "digest": vocabulary.digest()?, "tokens": lengths.len(), "merges": vocabulary.merges.len(), "training_records": vocabulary.statistics["corpus_records"],
        "runs_that_are_a_whole_training_workflow": memorised,
        "read_seconds": read_seconds, "train_seconds": train_seconds, "encoding": audits,
    }));
    Ok(())
}
