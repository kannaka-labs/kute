//! Grouped event records: which events belong together, and in what order,
//! read from the events themselves and never from where they happen to sit
//! in a file.
//!
//! The `jsonl-events` adapter reads a file as one long sequence. When two
//! workflows are interleaved in it, or merely follow one another, a learned
//! run can start in one and end in the other. [`read_grouped`] gives every
//! workflow a record of its own, and [`GroupedEventsAdapter`] takes those
//! records to training and encoding. It is opt-in: a vocabulary trained
//! through another adapter is not affected.
//!
//! * **Membership** is the value of every group field together. Two
//!   sessions may both have a workflow `A`; those are two records. The
//!   number 1 and the string "1" are different values.
//! * **Order** is the sequence field when there is one, so the lines of a
//!   file may be stored in any order. Without it, it is the order of lines.
//! * **Gaps** in the sequence numbers are marked and end a [`Slice`]. A
//!   slice is what a learner may look at as one piece; nothing is known
//!   about what happened between two slices.
//! * **Times** are kept as they were read, next to their events. A
//!   difference is worked out only inside a slice.
//! * **Places** are kept too: every event knows the line it came from, so
//!   a learned run can be led back to its source and the selected fields
//!   can be put back in the order of the file.
//!
//! What is wrong with the input is refused, never repaired. All problems
//! are counted and the first few are named by line. A limit that is
//! reached is an error at once: records are not cut short to fit.
//!
//! The selected fields are all that is kept. Whatever else a line carried
//! is not in the result and cannot be had back from it; `kute events pack`
//! keeps whole records.

use kute_types::event::{TimeUnit, MAX_EVENT_LINE};
use kute_core::{AdapterCapabilities, ModalityAdapter};
use kute_types::event::{EventRecord, EventSchema, EventStream};
use kute_types::vocab::AdapterSpec;
use kute_types::{AdapterConfig, CanonicalInput, KuteError, Modality, Payload, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::io::BufRead;

/// Problems named in one error. The rest are counted.
const SHOWN_PROBLEMS: usize = 8;
/// Bytes of a value from the input repeated in an error.
const SHOWN_VALUE: usize = 40;

/// Which fields say what an event is, where it belongs and when it was.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GroupedSchema {
    /// Field holding the event name: a non-empty string.
    pub symbol_field: String,
    /// Fields that together name a record. Each a string, a number or a
    /// boolean, required on every line. At least one.
    pub group_fields: Vec<String>,
    /// Field holding the place of an event in its record: a whole number
    /// from 0. Without it nothing can be said about gaps.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sequence_field: Option<String>,
    /// The number every record starts with. When given, a record that
    /// starts later has a gap before its first slice.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sequence_start: Option<u64>,
    /// Field holding the time: a whole number of `time_unit`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_field: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_unit: Option<TimeUnit>,
    /// Event names that end a record. When any are given, a record is
    /// complete only if its last event is one of them. When none are,
    /// nobody can tell, and [`GroupedRecord::closed`] is `None`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub closing_symbols: Vec<String>,
}

impl GroupedSchema {
    /// Read a schema from JSON. A key that is not one of its fields is an
    /// error, so that a misspelled `closing_symbols` is not passed over.
    pub fn from_json(text: &[u8]) -> Result<Self> {
        let schema: Self = serde_json::from_slice(text).map_err(|e| KuteError::InvalidConfig(format!("grouped event schema: {e}")))?;
        schema.validate()?;
        Ok(schema)
    }

    /// The options that make the `grouped-events` adapter read this way.
    pub fn adapter_config(&self, allow_open: bool) -> Result<AdapterConfig> {
        let config = AdapterConfig::default().with("schema", &serde_json::to_string(self)?);
        Ok(if allow_open { config.with("allow_open", "true") } else { config })
    }

    /// The schema and options held in an adapter configuration.
    pub fn from_adapter_config(config: &AdapterConfig) -> Result<(Self, GroupedOptions)> {
        let bad = |why: String| KuteError::InvalidConfig(format!("{} adapter: {why}", crate::GROUPED_EVENTS));
        if let Some(other) = config.options.keys().find(|k| !["schema", "allow_open"].contains(&k.as_str())) {
            return Err(bad(format!("unknown option {other:?}")));
        }
        let schema = config.get("schema").ok_or_else(|| bad("the option schema is needed".into()))?;
        let allow_open = match config.get("allow_open") {
            None | Some("false") => false,
            Some("true") => true,
            Some(other) => return Err(bad(format!("allow_open must be true or false, not {other:?}"))),
        };
        Ok((Self::from_json(schema.as_bytes())?, GroupedOptions { allow_open, ..GroupedOptions::default() }))
    }

    /// The fields of one line that this schema names: for a reader that
    /// takes events as they come and keeps no records.
    pub fn select(&self, line: &[u8]) -> std::result::Result<SelectedEvent, String> {
        let (key, event) = select(self, line)?;
        Ok(SelectedEvent { record: Value::Array(key).to_string(), symbol: event.symbol, sequence: event.sequence, time: event.time })
    }

    pub fn validate(&self) -> Result<()> {
        let bad = |why: &str| Err(KuteError::InvalidConfig(format!("grouped event schema: {why}")));
        if self.group_fields.is_empty() {
            return bad("at least one group field is needed; without one, use the jsonl-events adapter");
        }
        let mut fields: Vec<&String> = self.group_fields.iter().chain([&self.symbol_field]).chain(&self.sequence_field).chain(&self.time_field).collect();
        if fields.iter().any(|f| f.is_empty() || f.len() > 256) {
            return bad("field names must be 1 to 256 bytes");
        }
        let named = fields.len();
        fields.sort();
        fields.dedup();
        if fields.len() != named {
            return bad("each field can have one role only");
        }
        if self.time_field.is_some() != self.time_unit.is_some() {
            return bad("a time field and a time unit come together or not at all");
        }
        if self.sequence_start.is_some() && self.sequence_field.is_none() {
            return bad("a first sequence number needs a sequence field");
        }
        if self.closing_symbols.iter().any(|s| s.is_empty()) {
            return bad("a closing event name is empty");
        }
        Ok(())
    }
}

/// One event read on its own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SelectedEvent {
    /// The values of the group fields as a JSON array.
    pub record: String,
    pub symbol: String,
    /// 0 when the schema has no sequence field.
    pub sequence: u64,
    /// 0 when the schema has no time field.
    pub time: i64,
}

/// What is accepted and how much of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GroupedOptions {
    /// Keep records that have not reached a closing event, marked
    /// `closed: false`, instead of refusing the input. Every other problem
    /// is refused either way.
    pub allow_open: bool,
    /// Most records that may be waiting for their closing event at once.
    /// Without closing names every record waits until the input ends.
    pub max_open_records: usize,
    /// Most bytes of names and keys held, with 24 bytes for every event.
    pub max_bytes: u64,
}

impl Default for GroupedOptions {
    fn default() -> Self {
        GroupedOptions { allow_open: false, max_open_records: 1 << 20, max_bytes: 1 << 30 }
    }
}

/// Sequence numbers that should be there and are not.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Gap {
    /// First missing number.
    pub from: u64,
    /// Last missing number.
    pub to: u64,
}

/// Events of one record with nothing known to be missing between them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Slice {
    /// What is missing just before this slice.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gap_before: Option<Gap>,
    pub symbols: Vec<String>,
    /// The line each event came from, counting from 1.
    pub lines: Vec<u64>,
    /// The sequence number of each event; empty without a sequence field.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sequence: Vec<u64>,
    /// The time of each event as it was read; empty without a time field.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub times: Vec<i64>,
}

impl Slice {
    /// Time since the event before, 0 for the first of the slice. Empty
    /// without a time field.
    pub fn deltas(&self) -> Vec<i64> {
        // Never negative and never too large: reading checked both.
        let first = self.times.first().map(|_| 0);
        first.into_iter().chain(self.times.windows(2).map(|w| w[1] - w[0])).collect()
    }

    /// The slice as a tokenizer takes it.
    pub fn input(&self) -> CanonicalInput {
        CanonicalInput { modality: Modality::Events, payload: Payload::Symbols(self.symbols.clone()) }
    }

    /// The slice as a document the `jsonl-events` adapter reads with its
    /// default field.
    pub fn document(&self) -> Result<Vec<u8>> {
        let mut out = Vec::new();
        for s in &self.symbols {
            out.extend_from_slice(&serde_json::to_vec(&serde_json::json!({ crate::DEFAULT_FIELD: s }))?);
            out.push(b'\n');
        }
        Ok(out)
    }
}

/// All events of one record.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GroupedRecord {
    /// The values of the group fields, in the order of the schema.
    pub key: Vec<Value>,
    /// Whether the last event is a closing one. `None` when the schema
    /// names no closing events.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub closed: Option<bool>,
    /// In order; at least one.
    pub slices: Vec<Slice>,
}

/// One event led back to its line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SourceEvent {
    pub line: u64,
    /// Index into [`GroupedEvents::records`].
    pub record: usize,
    /// Index into [`GroupedRecord::slices`].
    pub slice: usize,
    /// Index into the slice.
    pub position: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GroupedEvents {
    pub schema: GroupedSchema,
    /// In order of the first line of each.
    pub records: Vec<GroupedRecord>,
}

impl GroupedEvents {
    /// Every slice, record by record: the pieces a learner may count in.
    pub fn slices(&self) -> impl Iterator<Item = &Slice> {
        self.records.iter().flat_map(|r| &r.slices)
    }

    pub fn events(&self) -> u64 {
        self.slices().map(|s| s.symbols.len() as u64).sum()
    }

    /// Every event in the order of the file.
    pub fn in_source_order(&self) -> Vec<SourceEvent> {
        let mut out = Vec::new();
        for (record, r) in self.records.iter().enumerate() {
            for (slice, s) in r.slices.iter().enumerate() {
                out.extend(s.lines.iter().enumerate().map(|(position, &line)| SourceEvent { line, record, slice, position }));
            }
        }
        out.sort_by_key(|e| e.line);
        out
    }

    /// The first records and the last `fraction` of them. Records are not
    /// cut: the slices of one are all on the same side.
    pub fn split_last(mut self, fraction: f64) -> Result<(Self, Self)> {
        if !(fraction > 0.0 && fraction < 1.0) {
            return Err(KuteError::InvalidConfig("the held-out fraction must be between 0 and 1".into()));
        }
        if self.records.len() < 2 {
            return Err(KuteError::InvalidInput("splitting needs at least two records, one for each side".into()));
        }
        let cut = ((self.records.len() as f64) * (1.0 - fraction)).round() as usize;
        let records = self.records.split_off(cut.clamp(1, self.records.len() - 1));
        let schema = self.schema.clone();
        Ok((self, Self { schema, records }))
    }

    /// As an [`EventStream`] with one record per slice, for code that
    /// takes those. The key is the record's as a JSON array, and the number
    /// of the slice after the first one.
    pub fn event_stream(&self, id: &str) -> Result<EventStream> {
        let mut stream = EventStream::new(EventSchema {
            id: id.to_string(),
            version: 1,
            symbol_field: self.schema.symbol_field.clone(),
            time_field: self.schema.time_field.clone(),
            time_unit: self.schema.time_unit,
            group_field: Some(self.schema.group_fields.join("+")),
        })?;
        for record in &self.records {
            let name = Value::Array(record.key.clone()).to_string();
            for (n, slice) in record.slices.iter().enumerate() {
                let key = if n == 0 { name.clone() } else { format!("{name}#{n}") };
                stream.records.push(EventRecord { key: Some(key), symbols: slice.symbols.clone(), times: slice.times.clone() });
            }
        }
        stream.validate()?;
        Ok(stream)
    }

    /// The selected fields of every event as canonical JSON Lines, in the
    /// order of the file.
    pub fn selected_jsonl(&self) -> Result<Vec<u8>> {
        let mut out = Vec::new();
        for e in self.in_source_order() {
            let record = &self.records[e.record];
            let slice = &record.slices[e.slice];
            let mut line = serde_json::Map::new();
            for (field, value) in self.schema.group_fields.iter().zip(&record.key) {
                line.insert(field.clone(), value.clone());
            }
            line.insert(self.schema.symbol_field.clone(), slice.symbols[e.position].clone().into());
            if let Some(field) = &self.schema.sequence_field {
                line.insert(field.clone(), slice.sequence[e.position].into());
            }
            if let Some(field) = &self.schema.time_field {
                line.insert(field.clone(), slice.times[e.position].into());
            }
            out.extend_from_slice(&crate::canonical(&Value::Object(line))?);
            out.push(b'\n');
        }
        Ok(out)
    }
}

/// The `grouped-events` adapter: every slice is a record of its own.
///
/// Options: `schema`, a [`GroupedSchema`] as JSON, and `allow_open`
/// (default `false`). A document is one input: a workflow whose events are
/// spread over two documents gives a record in each.
#[derive(Default)]
pub struct GroupedEventsAdapter;

impl ModalityAdapter for GroupedEventsAdapter {
    fn modality(&self) -> Modality {
        Modality::Events
    }

    /// Only for a document that holds one slice. Joining several is what
    /// this adapter exists to prevent.
    fn ingest(&self, input: &[u8], config: &AdapterConfig) -> Result<CanonicalInput> {
        let mut records = self.ingest_records(input, config)?;
        match records.len() {
            0 => Ok(CanonicalInput { modality: Modality::Events, payload: Payload::Symbols(Vec::new()) }),
            1 => Ok(records.remove(0)),
            n => Err(KuteError::Unsupported(format!(
                "the input holds {n} separate runs of events and this operation makes one token sequence; joining them would let a token span two. Encode them one by one, as kute events encode does"
            ))),
        }
    }

    fn ingest_records(&self, input: &[u8], config: &AdapterConfig) -> Result<Vec<CanonicalInput>> {
        let (schema, options) = GroupedSchema::from_adapter_config(config)?;
        Ok(read_grouped(input, &schema, &options)?.slices().map(Slice::input).collect())
    }

    fn reconstruct(&self, input: &CanonicalInput, config: &AdapterConfig) -> Result<Vec<u8>> {
        let (schema, _) = GroupedSchema::from_adapter_config(config)?;
        crate::JsonlEventsAdapter.reconstruct(input, &AdapterConfig::default().with("field", &schema.symbol_field))
    }

    fn capabilities(&self) -> AdapterCapabilities {
        crate::caps(crate::GROUPED_EVENTS, Modality::Events, false, "Reads events into one record per workflow, ordered by sequence number and cut where numbers are missing (options: schema, a JSON object; allow_open, default false). Only the event names are given back.")
    }

    /// The schema is written one way, whatever spacing it was given with,
    /// so that the same reading gives the same digest.
    fn spec(&self, config: &AdapterConfig) -> AdapterSpec {
        let plain = GroupedSchema::from_adapter_config(config).and_then(|(schema, options)| schema.adapter_config(options.allow_open));
        AdapterSpec { name: crate::GROUPED_EVENTS.to_string(), options: plain.unwrap_or_else(|_| config.clone()).options, lossless: false }
    }
}

/// Counts every problem and keeps the first few.
#[derive(Default)]
struct Problems {
    count: u64,
    shown: Vec<String>,
}

impl Problems {
    fn add(&mut self, line: u64, why: impl FnOnce() -> String) {
        self.count += 1;
        if self.shown.len() < SHOWN_PROBLEMS {
            self.shown.push(format!("line {line}: {}", why()));
        }
    }
}

fn short(value: &str) -> String {
    if value.len() <= SHOWN_VALUE {
        return value.to_string();
    }
    let mut end = SHOWN_VALUE;
    while !value.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}...", &value[..end])
}

struct Event {
    symbol: String,
    line: u64,
    sequence: u64,
    time: i64,
}

struct Open {
    key: Vec<Value>,
    waiting: bool,
    events: Vec<Event>,
}

/// The selected fields of one line.
fn select(schema: &GroupedSchema, line: &[u8]) -> std::result::Result<(Vec<Value>, Event), String> {
    let value = crate::parse(line, "not usable JSON", &AdapterConfig::default()).map_err(|e| e.to_string())?;
    let object = value.as_object().ok_or("not a JSON object")?;
    let get = |field: &str| object.get(field).ok_or_else(|| format!("no field {field:?}"));
    let mut key = Vec::with_capacity(schema.group_fields.len());
    for field in &schema.group_fields {
        match get(field)? {
            v @ (Value::String(_) | Value::Number(_) | Value::Bool(_)) => key.push(v.clone()),
            _ => return Err(format!("group field {field:?} must be a string, a number or a boolean")),
        }
    }
    let symbol = match get(&schema.symbol_field)? {
        Value::String(s) if !s.is_empty() && s.len() <= kute_types::vocab::MAX_SYMBOL_BYTES => s.clone(),
        _ => return Err(format!("event field {:?} must be a string of 1 to {} bytes", schema.symbol_field, kute_types::vocab::MAX_SYMBOL_BYTES)),
    };
    let sequence = match &schema.sequence_field {
        Some(field) => get(field)?.as_u64().ok_or_else(|| format!("sequence field {field:?} must be a whole number from 0"))?,
        None => 0,
    };
    let time = match &schema.time_field {
        Some(field) => get(field)?.as_i64().ok_or_else(|| format!("time field {field:?} must be a whole number"))?,
        None => 0,
    };
    Ok((key, Event { symbol, line: 0, sequence, time }))
}

/// Read JSON Lines, one event per line, into records. Blank lines are
/// passed over but counted as lines.
pub fn read_grouped(mut reader: impl BufRead, schema: &GroupedSchema, options: &GroupedOptions) -> Result<GroupedEvents> {
    schema.validate()?;
    let mut problems = Problems::default();
    let mut index: HashMap<String, usize> = HashMap::new();
    let mut open: Vec<Open> = Vec::new();
    let (mut waiting, mut held) = (0usize, 0u64);
    let mut buffer: Vec<u8> = Vec::new();
    let mut line = 0u64;
    loop {
        // One byte past the limit at most, so a source without line breaks
        // is not pulled into memory.
        buffer.clear();
        if std::io::Read::take(&mut reader, MAX_EVENT_LINE as u64 + 1).read_until(b'\n', &mut buffer)? == 0 {
            break;
        }
        line += 1;
        if buffer.last() == Some(&b'\n') {
            buffer.pop();
        }
        if buffer.len() > MAX_EVENT_LINE {
            return Err(KuteError::LimitExceeded(format!("line {line} is longer than {MAX_EVENT_LINE} bytes")));
        }
        if buffer.iter().all(u8::is_ascii_whitespace) {
            continue;
        }
        let (key, mut event) = match select(schema, &buffer) {
            Ok(selected) => selected,
            Err(why) => {
                problems.add(line, || why);
                continue;
            }
        };
        event.line = line;
        let name = serde_json::to_string(&key)?;
        held += event.symbol.len() as u64 + 24;
        let slot = match index.get(&name) {
            Some(&slot) => slot,
            None => {
                held += 2 * name.len() as u64;
                waiting += 1;
                index.insert(name, open.len());
                open.push(Open { key, waiting: true, events: Vec::new() });
                open.len() - 1
            }
        };
        let record = &mut open[slot];
        if record.waiting && schema.closing_symbols.contains(&event.symbol) {
            record.waiting = false;
            waiting -= 1;
        }
        record.events.push(event);
        if waiting > options.max_open_records {
            return Err(KuteError::LimitExceeded(format!("line {line}: more than {} records are open at once", options.max_open_records)));
        }
        if held > options.max_bytes {
            return Err(KuteError::LimitExceeded(format!("line {line}: more than {} bytes of events are held", options.max_bytes)));
        }
    }
    drop(index);
    let mut records = Vec::with_capacity(open.len());
    for group in open {
        records.push(finish(schema, options, group, &mut problems));
    }
    if problems.count > 0 {
        let more = problems.count - problems.shown.len() as u64;
        let tail = if more > 0 { format!("; and {more} more") } else { String::new() };
        return Err(KuteError::InvalidInput(format!("grouped events, {} problem(s): {}{tail}", problems.count, problems.shown.join("; "))));
    }
    Ok(GroupedEvents { schema: schema.clone(), records })
}

/// Order one record, check it and cut it at its gaps.
fn finish(schema: &GroupedSchema, options: &GroupedOptions, group: Open, problems: &mut Problems) -> GroupedRecord {
    let Open { key, mut events, .. } = group;
    let name = || short(&Value::Array(key.clone()).to_string());
    if schema.sequence_field.is_some() {
        // Stable, so of two events with one number the later line is named.
        events.sort_by_key(|e| e.sequence);
    }
    let last = events.len() - 1;
    let closed = (!schema.closing_symbols.is_empty()).then(|| schema.closing_symbols.contains(&events[last].symbol));
    if closed == Some(false) && !options.allow_open {
        problems.add(events[last].line, || format!("record {} ends without a closing event", name()));
    }
    let mut slices: Vec<Slice> = Vec::new();
    let mut before: Option<(u64, i64, u64)> = None;
    for (i, event) in events.into_iter().enumerate() {
        let Event { symbol, line, sequence, time } = event;
        let mut gap = None;
        match before {
            None => {
                if let Some(start) = schema.sequence_start {
                    if sequence < start {
                        problems.add(line, || format!("record {} has sequence number {sequence}, before the first one, {start}", name()));
                    } else if sequence > start {
                        gap = Some(Gap { from: start, to: sequence - 1 });
                    }
                }
            }
            Some((sequence_before, time_before, line_before)) => {
                if schema.sequence_field.is_some() {
                    if sequence == sequence_before {
                        problems.add(line, || format!("record {} already has sequence number {sequence}, on line {line_before}", name()));
                    } else if sequence - sequence_before > 1 {
                        gap = Some(Gap { from: sequence_before + 1, to: sequence - 1 });
                    }
                }
                if time < time_before {
                    problems.add(line, || format!("record {} goes back in time, from {time_before} on line {line_before} to {time}", name()));
                } else if time.checked_sub(time_before).is_none() {
                    problems.add(line, || format!("record {} has a step in time too large for 64 bits", name()));
                }
            }
        }
        if i < last && schema.closing_symbols.contains(&symbol) {
            problems.add(line, || format!("record {} goes on after its closing event {:?}", name(), short(&symbol)));
        }
        if slices.is_empty() || gap.is_some() {
            slices.push(Slice { gap_before: gap, ..Slice::default() });
        }
        let slice = slices.last_mut().expect("just pushed");
        slice.symbols.push(symbol);
        slice.lines.push(line);
        if schema.sequence_field.is_some() {
            slice.sequence.push(sequence);
        }
        if schema.time_field.is_some() {
            slice.times.push(time);
        }
        before = Some((sequence, time, line));
    }
    GroupedRecord { key, closed, slices }
}
