//! Kannaka Universal Tokenization Engine.
//!
//! [`Engine`] wires the built-in algorithms and adapters into one registry and
//! offers the operations the CLI, the Python bindings and the benchmarks share:
//! train through an adapter, encode and decode raw bytes, verify a vocabulary
//! against its own test vectors.
//!
//! ```
//! use kute::{Engine, TrainingConfig, VocabularyId, Pretokenizer, AdapterConfig};
//!
//! let engine = Engine::new();
//! let mut config = TrainingConfig::new(VocabularyId::parse("example:greetings").unwrap(), 300);
//! config.pretokenizer = Pretokenizer::Gpt4;
//! let corpus = vec![b"hello hello hello world".to_vec()];
//! let vocab = engine.train("bpe", "text", &AdapterConfig::default(), &corpus, &config).unwrap();
//! let tokenizer = engine.tokenizer(vocab).unwrap();
//! let tokens = engine.encode_raw(tokenizer.as_ref(), b"hello world").unwrap();
//! assert_eq!(engine.decode_raw(tokenizer.as_ref(), &tokens).unwrap(), b"hello world");
//! ```

use rayon::prelude::*;
use serde::Serialize;
use std::path::{Path, PathBuf};

pub use kute_adapters as adapters;
pub use kute_algorithms as algorithms;
pub use kute_bpe as bpe;
pub use kute_core::{
    check_sequence, decoded_bytes_at_least, decoded_units, AdapterCapabilities, CorpusSource, FnCorpus, ModalityAdapter, Registry, Representation,
    RepresentationBackend, Tokenizer, VecCorpus,
};
pub use kute_types::*;
pub use kute_vocab as vocab;

/// The engine: a registry plus the common workflows.
#[derive(Clone)]
pub struct Engine {
    registry: Registry,
}

impl Default for Engine {
    fn default() -> Self {
        Self::new()
    }
}

/// Result of running a vocabulary's embedded test vectors.
#[derive(Clone, Debug, Serialize)]
pub struct VerifyReport {
    pub vocabulary: String,
    pub digest: String,
    pub vectors: usize,
    pub passed: usize,
    pub failures: Vec<String>,
}

impl VerifyReport {
    pub fn ok(&self) -> bool {
        self.failures.is_empty()
    }
}

/// How much of the corpus a training run re-encodes to check its result.
const SELF_CHECK_RECORDS: usize = 4;
const SELF_CHECK_BYTES: usize = 64 * 1024;
const SELF_CHECK_SYMBOLS: usize = 4096;

impl Engine {
    /// An engine with every built-in algorithm and adapter registered.
    pub fn new() -> Self {
        let mut registry = Registry::new();
        // The built-in names are distinct, so these cannot collide.
        kute_bpe::register(&mut registry).expect("built-in algorithm names are unique");
        kute_algorithms::register(&mut registry).expect("built-in algorithm names are unique");
        kute_adapters::register(&mut registry).expect("built-in adapter names are unique");
        Self { registry }
    }

    /// An engine around a caller-built registry.
    pub fn with_registry(registry: Registry) -> Self {
        Self { registry }
    }

    pub fn registry(&self) -> &Registry {
        &self.registry
    }

    /// Add algorithms or adapters without touching KUTE's own crates.
    pub fn registry_mut(&mut self) -> &mut Registry {
        &mut self.registry
    }

    /// Train `algorithm` on raw documents read through `adapter`.
    ///
    /// The adapter and its options are recorded in the vocabulary, so encoding
    /// and decoding later go through the same adapter without being told.
    pub fn train(
        &self,
        algorithm: &str,
        adapter: &str,
        adapter_config: &AdapterConfig,
        documents: &[Vec<u8>],
        config: &TrainingConfig,
    ) -> Result<Vocabulary> {
        let mut next = documents.iter();
        self.train_stream(algorithm, adapter, adapter_config, config, &mut || Ok(next.next().map(std::borrow::Cow::Borrowed)))
    }

    /// Train on documents that are produced one at a time. Only the
    /// document being read is held, so a corpus larger than memory can be
    /// trained on as long as each document fits.
    pub fn train_stream<'a>(
        &self,
        algorithm: &str,
        adapter: &str,
        adapter_config: &AdapterConfig,
        config: &TrainingConfig,
        documents: &mut dyn FnMut() -> Result<Option<std::borrow::Cow<'a, Vec<u8>>>>,
    ) -> Result<Vocabulary> {
        let adapter_impl = self.registry.adapter(adapter)?;
        let mut tokenizer = self.registry.tokenizer(algorithm)?;
        if config.resume_from.is_some() && algorithm != "bpe" && algorithm != "sequence-bpe" {
            return Err(KuteError::Unsupported(format!("resuming a training run is implemented for bpe and sequence-bpe, not {algorithm:?}")));
        }
        // The start of the first few records is kept and, after training,
        // encoded and decoded again. This happens whether or not test
        // vectors are stored in the vocabulary, and nothing of it is kept.
        let mut held: Vec<CanonicalInput> = Vec::new();
        // A document may hold several records, and each is learned from on
        // its own: nothing is counted across the edge between two.
        let mut waiting: std::collections::VecDeque<CanonicalInput> = Default::default();
        let mut corpus = FnCorpus(|| {
            while waiting.is_empty() {
                let Some(doc) = documents()? else { return Ok(None) };
                waiting.extend(adapter_impl.ingest_records(&doc, adapter_config)?);
            }
            let input = waiting.pop_front();
            if let Some(input) = &input {
                if held.len() < SELF_CHECK_RECORDS && !input.payload.is_empty() {
                    held.push(CanonicalInput {
                        modality: input.modality,
                        payload: match &input.payload {
                            Payload::Bytes(b) => Payload::Bytes(b[..b.len().min(SELF_CHECK_BYTES)].to_vec()),
                            Payload::Symbols(v) => Payload::Symbols(v[..v.len().min(SELF_CHECK_SYMBOLS)].to_vec()),
                        },
                    });
                }
            }
            Ok(input)
        });
        let mut vocabulary = tokenizer.train(&mut corpus, config)?;
        for (n, input) in held.iter().enumerate() {
            let back = tokenizer.decode(&tokenizer.encode(input)?)?;
            if back.payload != input.payload {
                return Err(KuteError::Backend(format!("trained vocabulary does not reproduce the start of training record {}", n + 1)));
            }
        }
        vocabulary.adapter = Some(adapter_impl.spec(adapter_config));
        vocabulary.manifest.modality = adapter_impl.modality();
        vocabulary.seal()?;
        // Fail here, not at first use, if the result is not self-consistent.
        let report = self.verify(&vocabulary)?;
        if !report.ok() {
            return Err(KuteError::Backend(format!("trained vocabulary fails its own test vectors: {}", report.failures.join("; "))));
        }
        Ok(vocabulary)
    }

    /// Train on files. A directory is read recursively, in sorted path order.
    pub fn train_paths(
        &self,
        algorithm: &str,
        adapter: &str,
        adapter_config: &AdapterConfig,
        paths: &[PathBuf],
        config: &TrainingConfig,
    ) -> Result<Vocabulary> {
        let mut files = Vec::new();
        for path in paths {
            files.extend(collect_files(path)?);
        }
        if files.is_empty() {
            return Err(KuteError::InvalidInput("no input files found".into()));
        }
        if config.stream_bytes.is_some() && adapter == kute_adapters::JSON {
            return Err(KuteError::InvalidConfig("the json adapter reads whole documents and cannot be streamed in pieces".into()));
        }
        if config.stream_bytes.is_some() && adapter == kute_adapters::GROUPED_EVENTS {
            return Err(KuteError::InvalidConfig("the grouped-events adapter reads whole files: a piece could end in the middle of a workflow".into()));
        }
        // Files are read one at a time, or one piece at a time, so memory
        // does not grow with the size of the corpus.
        let line_cut = adapter != kute_adapters::BINARY;
        let mut files = files.into_iter();
        let mut open: Option<Pieces> = None;
        self.train_stream(algorithm, adapter, adapter_config, config, &mut || loop {
            if let Some(pieces) = open.as_mut() {
                if let Some(piece) = pieces.next_piece()? {
                    return Ok(Some(std::borrow::Cow::Owned(piece)));
                }
                open = None;
            }
            let Some(file) = files.next() else { return Ok(None) };
            match config.stream_bytes {
                Some(size) => open = Some(Pieces::open(&file, size, line_cut)?),
                None => return Ok(Some(std::borrow::Cow::Owned(std::fs::read(&file)?))),
            }
        })
    }

    /// A tokenizer with `vocabulary` installed.
    pub fn tokenizer(&self, vocabulary: Vocabulary) -> Result<Box<dyn Tokenizer>> {
        self.registry.tokenizer_for(vocabulary)
    }

    fn adapter_of(&self, vocabulary: &Vocabulary) -> Result<(Box<dyn ModalityAdapter>, AdapterConfig)> {
        match &vocabulary.adapter {
            Some(spec) => Ok((self.registry.adapter(&spec.name)?, AdapterConfig { options: spec.options.clone() })),
            None => {
                let name = match vocabulary.manifest.payload_kind {
                    PayloadKind::Bytes => kute_adapters::BINARY,
                    PayloadKind::Symbols => kute_adapters::JSONL_EVENTS,
                };
                Ok((self.registry.adapter(name)?, AdapterConfig::default()))
            }
        }
    }

    /// Raw bytes to tokens, through the vocabulary's adapter.
    pub fn encode_raw(&self, tokenizer: &dyn Tokenizer, raw: &[u8]) -> Result<TokenSequence> {
        let vocabulary = tokenizer.vocabulary().ok_or_else(|| KuteError::NotTrained("tokenizer has no vocabulary".into()))?;
        let (adapter, config) = self.adapter_of(vocabulary)?;
        tokenizer.encode(&adapter.ingest(raw, &config)?)
    }

    /// One token sequence for every record the vocabulary's adapter finds
    /// in `raw`. No token stands for units of two records. An adapter that
    /// reads a document as one record gives one sequence.
    pub fn encode_records(&self, tokenizer: &dyn Tokenizer, raw: &[u8], policy: UnknownPolicy) -> Result<Vec<TokenSequence>> {
        let vocabulary = tokenizer.vocabulary().ok_or_else(|| KuteError::NotTrained("tokenizer has no vocabulary".into()))?;
        let (adapter, config) = self.adapter_of(vocabulary)?;
        adapter.ingest_records(raw, &config)?.par_iter().map(|record| tokenizer.encode_open(record, policy)).collect()
    }

    /// Raw bytes to tokens under an explicit policy for unknown symbols.
    pub fn encode_raw_open(&self, tokenizer: &dyn Tokenizer, raw: &[u8], policy: UnknownPolicy) -> Result<TokenSequence> {
        let vocabulary = tokenizer.vocabulary().ok_or_else(|| KuteError::NotTrained("tokenizer has no vocabulary".into()))?;
        let (adapter, config) = self.adapter_of(vocabulary)?;
        tokenizer.encode_open(&adapter.ingest(raw, &config)?, policy)
    }

    /// Like [`Engine::decode_raw`], but refuses before decoding when the
    /// sequence would expand to more than `max_units` bytes or symbols.
    ///
    /// For a symbol vocabulary this bounds the number of symbols and not
    /// their size: a symbol can be a kilobyte long, and an escaped one is
    /// chosen by whoever made the sequence. For a sequence from a party you
    /// do not trust, use [`Engine::decode_raw_within`].
    pub fn decode_raw_bounded(&self, tokenizer: &dyn Tokenizer, tokens: &TokenSequence, max_units: u64) -> Result<Vec<u8>> {
        self.decode_raw_within(tokenizer, tokens, max_units, u64::MAX)
    }

    /// Like [`Engine::decode_raw_bounded`], and also refuses before
    /// decoding when the decoded content comes to more than `max_bytes`:
    /// the bytes of a byte vocabulary, or the names of the symbols of a
    /// symbol vocabulary. What an adapter writes around each name (a few
    /// bytes of JSON, and escapes inside it) cannot be known before it is
    /// written, so the result is checked again afterwards: nothing longer
    /// than `max_bytes` is returned. While decoding, memory is bounded by
    /// the two limits together (at most six bytes written per byte of a
    /// name, plus the framing of `max_units` symbols), not by `max_bytes`
    /// alone.
    pub fn decode_raw_within(&self, tokenizer: &dyn Tokenizer, tokens: &TokenSequence, max_units: u64, max_bytes: u64) -> Result<Vec<u8>> {
        let vocabulary = tokenizer.vocabulary().ok_or_else(|| KuteError::NotTrained("tokenizer has no vocabulary".into()))?;
        let units = kute_core::decoded_units(vocabulary, tokens)?;
        if units > max_units {
            return Err(KuteError::LimitExceeded(format!("the sequence decodes to {units} units; the budget is {max_units}")));
        }
        let bytes = kute_core::decoded_bytes_at_least(vocabulary, tokens)?;
        if bytes > max_bytes {
            return Err(KuteError::LimitExceeded(format!("the sequence decodes to at least {bytes} bytes; the budget is {max_bytes}")));
        }
        let decoded = self.decode_raw(tokenizer, tokens)?;
        if decoded.len() as u64 > max_bytes {
            return Err(KuteError::LimitExceeded(format!("the sequence decodes to {} bytes; the budget is {max_bytes}", decoded.len())));
        }
        Ok(decoded)
    }

    /// Tokens back to raw bytes, through the vocabulary's adapter.
    pub fn decode_raw(&self, tokenizer: &dyn Tokenizer, tokens: &TokenSequence) -> Result<Vec<u8>> {
        let vocabulary = tokenizer.vocabulary().ok_or_else(|| KuteError::NotTrained("tokenizer has no vocabulary".into()))?;
        let (adapter, config) = self.adapter_of(vocabulary)?;
        adapter.reconstruct(&tokenizer.decode(tokens)?, &config)
    }

    /// Encode many documents in parallel. Output order matches input order.
    pub fn encode_batch(&self, tokenizer: &dyn Tokenizer, documents: &[Vec<u8>]) -> Result<Vec<TokenSequence>> {
        documents.par_iter().map(|d| self.encode_raw(tokenizer, d)).collect()
    }

    /// Run the vocabulary's embedded test vectors: each input must encode to
    /// the recorded ids and decode back to the input.
    pub fn verify(&self, vocabulary: &Vocabulary) -> Result<VerifyReport> {
        vocabulary.validate()?;
        let tokenizer = self.tokenizer(vocabulary.clone())?;
        let mut failures = Vec::new();
        let mut passed = 0;
        for (i, vector) in vocabulary.test_vectors.iter().enumerate() {
            let payload = match &vector.input {
                TokenPayload::Bytes(b) => Payload::Bytes(b.clone()),
                TokenPayload::Symbols(s) => Payload::Symbols(s.clone()),
            };
            let input = CanonicalInput { modality: vocabulary.manifest.modality, payload };
            match tokenizer.encode(&input) {
                Err(e) => failures.push(format!("vector {i}: encode failed: {e}")),
                Ok(sequence) if sequence.ids != vector.ids => failures.push(format!("vector {i}: encoded ids differ from the recorded ids")),
                Ok(sequence) => match tokenizer.decode(&sequence) {
                    Ok(back) if back.payload == input.payload => passed += 1,
                    Ok(_) => failures.push(format!("vector {i}: decode did not reproduce the input")),
                    Err(e) => failures.push(format!("vector {i}: decode failed: {e}")),
                },
            }
        }
        Ok(VerifyReport {
            vocabulary: format!("{} {}", vocabulary.id(), vocabulary.version()),
            digest: vocabulary.digest()?,
            vectors: vocabulary.test_vectors.len(),
            passed,
            failures,
        })
    }
}

/// A file read in pieces of about `size` bytes. With `line_cut`, a piece ends
/// after the last line feed within `size` bytes, or runs on to the next line
/// feed when a single line is longer than that, so no line is ever split.
struct Pieces {
    reader: std::io::BufReader<std::fs::File>,
    size: usize,
    line_cut: bool,
    carry: Vec<u8>,
    done: bool,
}

impl Pieces {
    fn open(path: &Path, size: usize, line_cut: bool) -> Result<Self> {
        Ok(Self { reader: std::io::BufReader::new(std::fs::File::open(path)?), size, line_cut, carry: Vec::new(), done: false })
    }

    fn next_piece(&mut self) -> Result<Option<Vec<u8>>> {
        use std::io::{BufRead, Read};
        if self.done && self.carry.is_empty() {
            return Ok(None);
        }
        let mut piece = std::mem::take(&mut self.carry);
        if !self.done && piece.len() < self.size {
            let want = (self.size - piece.len()) as u64;
            if (&mut self.reader).take(want).read_to_end(&mut piece)? < want as usize {
                self.done = true;
            }
        }
        if self.line_cut && !self.done {
            match piece.iter().rposition(|&b| b == b'\n') {
                Some(at) => self.carry = piece.split_off(at + 1),
                None => {
                    // One line longer than a piece: finish the line.
                    if self.reader.read_until(b'\n', &mut piece)? == 0 || piece.last() != Some(&b'\n') {
                        self.done = true;
                    }
                }
            }
        }
        Ok(if piece.is_empty() { None } else { Some(piece) })
    }
}

/// Files under `path`, recursively, in sorted order. A file path is returned
/// as is. Hidden entries (leading dot) inside directories are skipped.
pub fn collect_files(path: &Path) -> Result<Vec<PathBuf>> {
    let meta = std::fs::metadata(path).map_err(|e| KuteError::InvalidInput(format!("{}: {e}", path.display())))?;
    if meta.is_file() {
        return Ok(vec![path.to_path_buf()]);
    }
    let mut out = Vec::new();
    let mut stack = vec![path.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir)? {
            let entry = entry?;
            if entry.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            let kind = entry.file_type()?;
            if kind.is_dir() {
                stack.push(entry.path());
            } else if kind.is_file() {
                out.push(entry.path());
            }
        }
    }
    out.sort();
    Ok(out)
}
