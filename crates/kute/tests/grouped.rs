//! Boundaries of grouped records through training and encoding. The data is
//! made so that a learner that ignores them crosses them: every workflow is
//! one of two, and what one ends with and the next begins with is the most
//! common pair of all.

use kute::adapters::grouped::GroupedSchema;
use kute::{AdapterConfig, Engine, TokenPayload, TrainingConfig, UnknownPolicy, Vocabulary, VocabularyId};
use std::collections::HashSet;

const SHAPES: [&[&str]; 2] = [&["open", "a", "b", "close"], &["open", "c", "d", "e", "close"]];

/// (workflow, number, event), one workflow after another.
fn events(workflows: usize) -> Vec<(usize, usize, &'static str)> {
    (0..workflows).flat_map(|w| SHAPES[w * 7 % 3 % 2].iter().enumerate().map(move |(n, e)| (w, n, *e))).collect()
}

fn text(events: &[(usize, usize, &str)]) -> Vec<u8> {
    events.iter().map(|(w, n, e)| format!("{{\"w\":{w},\"n\":{n},\"event\":\"{e}\"}}\n")).collect::<String>().into_bytes()
}

fn reading() -> AdapterConfig {
    GroupedSchema::from_json(br#"{"symbol_field":"event","group_fields":["w"],"sequence_field":"n"}"#).unwrap().adapter_config(false).unwrap()
}

fn train(adapter: &str, reading: &AdapterConfig, document: Vec<u8>, longest: Option<usize>) -> kute::Result<Vocabulary> {
    let mut config = TrainingConfig::new(VocabularyId::parse("test:grouped").unwrap(), 64);
    config.max_token_length = longest;
    Engine::new().train("sequence-bpe", adapter, reading, &[document], &config)
}

fn learned(vocabulary: &Vocabulary) -> Vec<Vec<String>> {
    let symbols = |p: &TokenPayload| match p {
        TokenPayload::Symbols(s) => s.clone(),
        TokenPayload::Bytes(_) => panic!("bytes"),
    };
    vocabulary.tokens.iter().map(|t| symbols(&t.payload)).filter(|s| s.len() > 1).collect()
}

/// Whether some workflow holds these events side by side.
fn real(run: &[String]) -> bool {
    SHAPES.iter().any(|shape| shape.windows(run.len()).any(|w| w == run))
}

#[test]
fn no_learned_run_spans_two_workflows_in_either_order_of_the_file() {
    let by_workflow = events(300);
    // Interleaved: the first event of every workflow, then the second, ...
    let mut by_place = by_workflow.clone();
    by_place.sort_by_key(|&(w, n, _)| (n, w));
    let mut backwards = by_workflow.clone();
    backwards.reverse();

    let whole = train("jsonl-events", &AdapterConfig::default(), text(&by_workflow), None).unwrap();
    assert!(learned(&whole).iter().any(|run| !real(run)), "the data no longer tempts a learner to cross");

    let first = train("grouped-events", &reading(), text(&by_workflow), None).unwrap();
    assert!(!learned(&first).is_empty());
    for order in [&by_place, &backwards] {
        let other = train("grouped-events", &reading(), text(order), None).unwrap();
        assert_eq!((&other.tokens, &other.merges), (&first.tokens, &first.merges));
    }
    assert!(learned(&first).iter().all(|run| real(run)));
    assert_eq!(first.statistics["corpus_records"], 300);
}

#[test]
fn nothing_is_learned_over_missing_events() {
    // Number 2 is missing everywhere: a and close, c and e are neighbours
    // in the file and not in any workflow.
    let mut events = events(100);
    events.retain(|e| e.1 != 2);
    let runs: HashSet<Vec<String>> = learned(&train("grouped-events", &reading(), text(&events), None).unwrap()).into_iter().collect();
    let expected = [["open", "a"], ["open", "c"], ["e", "close"]].map(|r| r.map(str::to_string).to_vec());
    assert_eq!(runs, HashSet::from(expected));
}

#[test]
fn the_length_limit_holds_and_keeps_a_workflow_from_being_one_token() {
    let none = learned(&train("grouped-events", &reading(), text(&events(100)), None).unwrap());
    assert!(none.iter().any(|run| run.len() == 5));
    let limited = learned(&train("grouped-events", &reading(), text(&events(100)), Some(3)).unwrap());
    assert_eq!(limited.iter().map(Vec::len).max(), Some(3));
}

#[test]
fn encoding_keeps_the_records_apart_and_gives_every_name_back() {
    let engine = Engine::new();
    let vocabulary = train("grouped-events", &reading(), text(&events(100)), None).unwrap();
    let tokenizer = engine.tokenizer(vocabulary.clone()).unwrap();
    let mut source = events(7);
    source.push((7, 0, "never seen"));
    source.push((7, 1, "close"));
    let sequences = engine.encode_records(tokenizer.as_ref(), &text(&source), UnknownPolicy::Escape).unwrap();
    assert_eq!(sequences.len(), 8);
    for (w, sequence) in sequences.iter().enumerate() {
        let expected: String = source.iter().filter(|e| e.0 == w).map(|e| format!("{{\"event\":\"{}\"}}\n", e.2)).collect();
        assert_eq!(engine.decode_raw(tokenizer.as_ref(), sequence).unwrap(), expected.as_bytes());
    }
    assert!(engine.encode_records(tokenizer.as_ref(), &text(&source), UnknownPolicy::Strict).is_err());

    // One sequence for several workflows is refused, not made by joining.
    let why = engine.encode_raw(tokenizer.as_ref(), &text(&events(2))).unwrap_err().to_string();
    assert!(why.contains("holds 2 separate runs"), "{why}");
    assert_eq!(engine.encode_raw(tokenizer.as_ref(), &text(&events(1))).unwrap(), sequences[0]);

    // An adapter that reads a document as one record still gives one.
    let whole = engine.tokenizer(train("jsonl-events", &AdapterConfig::default(), text(&events(100)), None).unwrap()).unwrap();
    let one = engine.encode_records(whole.as_ref(), &text(&events(2)), UnknownPolicy::Strict).unwrap();
    assert_eq!(one, [engine.encode_raw(whole.as_ref(), &text(&events(2))).unwrap()]);
}

#[test]
fn a_file_of_workflows_is_not_read_in_pieces() {
    let dir = std::env::temp_dir().join(format!("kute-grouped-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("events.jsonl");
    std::fs::write(&path, text(&events(10))).unwrap();
    let mut config = TrainingConfig::new(VocabularyId::parse("test:grouped").unwrap(), 64);
    let run = |config: &TrainingConfig| Engine::new().train_paths("sequence-bpe", "grouped-events", &reading(), std::slice::from_ref(&path), config);
    assert!(run(&config).is_ok());
    config.stream_bytes = Some(4096);
    assert!(run(&config).unwrap_err().to_string().contains("middle of a workflow"));
    std::fs::remove_dir_all(&dir).unwrap();
}
