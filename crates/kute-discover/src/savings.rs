//! Order discovered patterns by what they save on data they were not found
//! in, after paying for the dictionary that names them.
//!
//! Support times cohesion, the order [`crate::discover`] uses, puts many
//! versions of one habit at the top: each is counted as if the others were
//! not there. Here a pattern is worth only what it adds to those before it.
//!
//! Costs are code lengths in bits, from training counts alone. A symbol or a
//! pattern seen `c` times costs `log2(N / (c + 1))`, with `N` the training
//! symbols plus the alphabet; a dictionary entry costs its symbols and
//! `log2(max_length)` for its length. Nothing is tuned.

use crate::{by_length, coverage, index_corpus, observe, Discovery, Observation, PatternKind};
use kute_types::{KuteError, Result};
use rustc_hash::{FxHashMap, FxHashSet};
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::collections::BinaryHeap;

/// Stands for a place an earlier pattern has taken.
const TAKEN: u32 = u32::MAX - 1;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Saving {
    /// Index into [`Discovery::patterns`].
    pub pattern: usize,
    /// Places in the validation data it takes, not overlapping, that no
    /// pattern before it took.
    pub uses: u64,
    /// Validation records with at least one of those places.
    pub records: u64,
    /// What naming the pattern saves over naming its symbols, in all uses.
    pub saved_bits: f64,
    /// What its dictionary entry costs, once.
    pub entry_bits: f64,
    /// `saved_bits - entry_bits`: the ranking key.
    pub net_bits: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Savings {
    pub validation: Observation,
    /// A pattern has to be used in this many validation records.
    pub min_records: u64,
    /// Validation data with every symbol named by itself.
    pub plain_bits: f64,
    /// The same data with the patterns below, without their dictionary.
    pub encoded_bits: f64,
    pub dictionary_bits: f64,
    /// Patterns that save something, best first. They are the first
    /// patterns of the discovery, in this order.
    pub chosen: Vec<Saving>,
    /// Contiguous patterns that save nothing more, or are used in too few
    /// records. They follow in their old order.
    pub not_chosen: u64,
}

struct Candidate {
    net: f64,
    index: usize,
    length: usize,
}

impl Ord for Candidate {
    // The heap gives the greatest: most net bits, then longest, then first.
    fn cmp(&self, other: &Self) -> Ordering {
        self.net.total_cmp(&other.net).then_with(|| self.length.cmp(&other.length)).then_with(|| other.index.cmp(&self.index))
    }
}
impl PartialOrd for Candidate {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl PartialEq for Candidate {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}
impl Eq for Candidate {}

/// Put the contiguous patterns of `discovery` in order of what each saves on
/// `validation` beyond those before it, and keep the first `keep` of each
/// kind. `training` is the data the patterns were found in. Data used here
/// has helped to choose: check the result on other held-out data.
///
/// Discover with a large `max_patterns` first; a pattern that was cut off
/// there cannot be ranked. Gapped pairs stay in their order: they are not
/// tokens, so they save nothing in this sense.
pub fn rank_by_savings(discovery: &mut Discovery, training: &[Vec<String>], validation: &[Vec<String>], min_records: u64, keep: usize) -> Result<Savings> {
    if validation.iter().all(Vec::is_empty) {
        return Err(KuteError::InvalidInput("no validation data to rank on".into()));
    }
    if training.iter().chain(validation).flatten().any(|s| s.is_empty()) {
        return Err(KuteError::InvalidInput("symbols must not be empty".into()));
    }
    let trained = index_corpus(training, None);
    let mut contiguous: Vec<(usize, Vec<u32>)> = Vec::new();
    for (i, p) in discovery.patterns.iter().enumerate().filter(|(_, p)| p.kind == PatternKind::Contiguous) {
        let ids: Option<Vec<u32>> = p.symbols.iter().map(|s| trained.index.get(s).copied()).collect();
        contiguous.push((i, ids.ok_or_else(|| KuteError::InvalidInput("a pattern has a symbol that is not in the training data".into()))?));
    }
    let place: FxHashMap<&[u32], usize> = contiguous.iter().enumerate().map(|(c, (_, seq))| (seq.as_slice(), c)).collect();
    let mut lengths: Vec<usize> = contiguous.iter().map(|(_, s)| s.len()).collect();
    lengths.sort_unstable();
    lengths.dedup();

    // Training uses that do not overlap each other, for each pattern alone.
    let mut uses = vec![0u64; contiguous.len()];
    let mut free: Vec<(usize, usize)> = vec![(usize::MAX, 0); contiguous.len()];
    for (r, record) in trained.records.iter().enumerate() {
        for &n in &lengths {
            for (offset, w) in record.windows(n).enumerate() {
                if let Some(&c) = place.get(w) {
                    if free[c].0 != r || free[c].1 <= offset {
                        uses[c] += 1;
                        free[c] = (r, offset + n);
                    }
                }
            }
        }
    }
    let total = (trained.total + trained.names.len() as u64) as f64;
    let bits = |count: u64| (total / (count + 1) as f64).log2();
    let symbol = |id: u32| bits(trained.counts.get(id as usize).copied().unwrap_or(0));
    let parts: Vec<f64> = contiguous.iter().map(|(_, s)| s.iter().map(|&id| symbol(id)).sum()).collect();
    let gain: Vec<f64> = uses.iter().zip(&parts).map(|(&u, p)| p - bits(u)).collect();
    let length_bits = (discovery.params.max_length as f64).log2();

    let held = index_corpus(validation, Some(&trained.index));
    let mut records = held.records;
    let plain_bits: f64 = records.iter().flatten().map(|&id| symbol(id)).sum();
    let mut found_in: Vec<Vec<u32>> = vec![Vec::new(); contiguous.len()];
    for (r, record) in records.iter().enumerate() {
        for &n in &lengths {
            for w in record.windows(n) {
                if let Some(&c) = place.get(w) {
                    if found_in[c].last() != Some(&(r as u32)) {
                        found_in[c].push(r as u32);
                    }
                }
            }
        }
    }
    let measure = |c: usize, records: &[Vec<u32>]| {
        let seq = &contiguous[c].1;
        let (mut uses, mut in_records) = (0u64, 0u64);
        for &r in &found_in[c] {
            let here = places(&records[r as usize], seq).count() as u64;
            uses += here;
            in_records += (here > 0) as u64;
        }
        let (saved, entry) = (uses as f64 * gain[c], parts[c] + length_bits);
        let net = if in_records < min_records { f64::NEG_INFINITY } else { saved - entry };
        Saving { pattern: contiguous[c].0, uses, records: in_records, saved_bits: saved, entry_bits: entry, net_bits: net }
    };
    let candidate = |c: usize, net: f64| Candidate { net, index: c, length: contiguous[c].1.len() };
    let mut heap: BinaryHeap<Candidate> = (0..contiguous.len()).map(|c| candidate(c, measure(c, &records).net_bits)).filter(|c| c.net > 0.0).collect();
    // Taking places only ever lowers what is left for the others, so a
    // candidate that is still first after being measured again is the best.
    let (mut chosen, mut order) = (Vec::new(), Vec::new());
    while let Some(best) = heap.pop() {
        let now = measure(best.index, &records);
        if now.net_bits < best.net {
            if now.net_bits > 0.0 {
                heap.push(candidate(best.index, now.net_bits));
            }
            continue;
        }
        let seq = &contiguous[best.index].1;
        for &r in &found_in[best.index] {
            let taken: Vec<usize> = places(&records[r as usize], seq).collect();
            for at in taken {
                records[r as usize][at..at + seq.len()].fill(TAKEN);
            }
        }
        order.push(best.index);
        chosen.push(now);
    }
    let not_chosen = (contiguous.len() - chosen.len()) as u64;
    // Each was measured after those before it, so a shorter list stands.
    chosen.truncate(keep);
    let encoded_bits = plain_bits - chosen.iter().map(|s| s.saved_bits).sum::<f64>();
    let dictionary_bits = chosen.iter().map(|s| s.entry_bits).sum();

    let first: FxHashSet<usize> = order.iter().copied().collect();
    order.extend((0..contiguous.len()).filter(|c| !first.contains(c)));
    order.truncate(keep);
    for (i, s) in chosen.iter_mut().enumerate() {
        s.pattern = i;
    }
    let mut patterns: Vec<_> = order.iter().map(|&c| discovery.patterns[contiguous[c].0].clone()).collect();
    patterns.extend(discovery.patterns.iter().filter(|p| p.kind == PatternKind::Gapped).take(keep).cloned());
    let listed: Vec<Vec<u32>> = order.iter().map(|&c| contiguous[c].1.clone()).collect();
    discovery.coverage = coverage(&trained.records, &by_length(&listed), trained.total);
    discovery.patterns = patterns;
    discovery.params.max_patterns = keep;
    Ok(Savings { validation: observe(validation), min_records, plain_bits, encoded_bits, dictionary_bits, chosen, not_chosen })
}

/// Offsets of `seq` in `record` from the left, not overlapping.
fn places<'a>(record: &'a [u32], seq: &'a [u32]) -> impl Iterator<Item = usize> + 'a {
    let mut at = 0;
    std::iter::from_fn(move || {
        while at + seq.len() <= record.len() {
            if record[at..at + seq.len()] == *seq {
                at += seq.len();
                return Some(at - seq.len());
            }
            at += 1;
        }
        None
    })
}
