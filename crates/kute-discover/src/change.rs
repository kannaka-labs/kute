//! Has a stream of workflows changed, and in what: the order of events, the
//! time between them, or how fast workflows arrive?
//!
//! Three questions with an answer each, because one number for all three
//! says that something is different and not what.
//!
//! * **Order**: which event follows which, and which begin and end a
//!   workflow. Times play no part.
//! * **Timing**: given one event after another, how long that step took, in
//!   duration bins fitted on earlier data ([`DurationBins`]). A step that is
//!   merely taken more often changes the order and not this.
//! * **Rate**: how fast workflows start, against stretches of the reference
//!   with as many workflows.
//!
//! How unusual a difference is comes from the reference itself. For order
//! and timing, workflows are drawn at random from both streams, whole, as
//! the events of one depend on each other. Workflows are taken as
//! exchangeable: slow drift that is normal for a stream will be reported as
//! change, correctly and perhaps not usefully.

use kute_types::{KuteError, Result};
use rustc_hash::FxHashMap;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Most bins for one step.
pub const MAX_BINS: usize = 64;

/// Events of a workflow with nothing known to be missing between them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Run {
    pub symbols: Vec<String>,
    /// One for each event, never going back; empty when there are none.
    pub times: Vec<i64>,
    /// The first event is the first of the workflow.
    pub begins: bool,
    /// The last event is the last of the workflow.
    pub ends: bool,
}

/// The runs of one workflow, in order.
pub type Workflow = Vec<Run>;

/// The bins of one step, from one event to the next.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StepBins {
    pub from: String,
    pub to: String,
    /// Times this step was seen when fitting.
    pub count: u64,
    pub median: i64,
    /// Rising. Bin 0 holds durations up to and including the first edge,
    /// the last bin those above the last edge.
    pub edges: Vec<i64>,
}

/// Duration bins for each step, fitted on one body of data and then fixed.
/// A bin is a loss: the durations themselves are not in it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DurationBins {
    /// The unit of all durations here, as the schema of the events names it.
    pub time_unit: String,
    /// Bins asked for. A step whose durations repeat may have fewer.
    pub bins: usize,
    /// Steps seen fewer times than this were left out.
    pub min_count: u64,
    /// Always `"no step over missing events"`.
    pub gap_policy: String,
    /// Workflows and steps fitted on.
    pub workflows: u64,
    pub steps_seen: u64,
    pub steps_left_out: u64,
    /// By `from`, then `to`.
    pub steps: Vec<StepBins>,
}

const GAP_POLICY: &str = "no step over missing events";

fn check(workflows: &[Workflow]) -> Result<bool> {
    let runs = || workflows.iter().flatten();
    if runs().any(|r| r.symbols.is_empty() || r.symbols.iter().any(String::is_empty)) {
        return Err(KuteError::InvalidInput("a run of events is empty or has an event without a name".into()));
    }
    let timed = runs().next().is_some_and(|r| !r.times.is_empty());
    for r in runs() {
        if r.times.len() != if timed { r.symbols.len() } else { 0 } {
            return Err(KuteError::InvalidInput("either every event has a time or none has".into()));
        }
        if r.times.windows(2).any(|w| w[1].checked_sub(w[0]).is_none_or(|d| d < 0)) {
            return Err(KuteError::InvalidInput("times go back or are too far apart for 64 bits".into()));
        }
    }
    Ok(timed)
}

fn median(values: &mut [i64]) -> i64 {
    values.sort_unstable();
    values[(values.len() - 1) / 2]
}

impl DurationBins {
    /// Edges that put about the same number of the given durations in each
    /// bin, step by step.
    pub fn fit(workflows: &[Workflow], time_unit: &str, bins: usize, min_count: u64) -> Result<Self> {
        if !(2..=MAX_BINS).contains(&bins) {
            return Err(KuteError::InvalidConfig(format!("the number of duration bins must be between 2 and {MAX_BINS}")));
        }
        if min_count < bins as u64 {
            return Err(KuteError::InvalidConfig("a step must be seen at least as often as there are bins".into()));
        }
        if !check(workflows)? {
            return Err(KuteError::InvalidInput("duration bins need events with times".into()));
        }
        let mut seen: BTreeMap<(&str, &str), Vec<i64>> = BTreeMap::new();
        for run in workflows.iter().flatten() {
            for i in 1..run.symbols.len() {
                seen.entry((&run.symbols[i - 1], &run.symbols[i])).or_default().push(run.times[i] - run.times[i - 1]);
            }
        }
        let steps_seen = seen.values().map(|v| v.len() as u64).sum();
        let mut steps_left_out = 0;
        let mut steps = Vec::new();
        for ((from, to), mut durations) in seen {
            let count = durations.len() as u64;
            if count < min_count {
                steps_left_out += count;
                continue;
            }
            let median = median(&mut durations);
            let mut edges: Vec<i64> = (1..bins).map(|b| durations[(b * durations.len()).div_ceil(bins) - 1]).collect();
            edges.dedup();
            // Nothing lies above the greatest duration, so it is no edge.
            edges.retain(|e| e < durations.last().expect("counted"));
            steps.push(StepBins { from: from.into(), to: to.into(), count, median, edges });
        }
        Ok(Self { time_unit: time_unit.into(), bins, min_count, gap_policy: GAP_POLICY.into(), workflows: workflows.len() as u64, steps_seen, steps_left_out, steps })
    }

    /// Read bins from JSON and check them.
    pub fn from_json(text: &[u8]) -> Result<Self> {
        let bins: Self = serde_json::from_slice(text).map_err(|e| KuteError::InvalidConfig(format!("duration bins: {e}")))?;
        let rising = bins.steps.iter().all(|s| s.edges.len() < MAX_BINS && s.edges.windows(2).all(|w| w[0] < w[1]));
        let ordered = bins.steps.windows(2).all(|w| (&w[0].from, &w[0].to) < (&w[1].from, &w[1].to));
        if !rising || !ordered || bins.gap_policy != GAP_POLICY {
            return Err(KuteError::InvalidConfig("duration bins: edges must rise, steps must be in order and each there once, and the gap policy must be known".into()));
        }
        Ok(bins)
    }

    fn step(&self, from: &str, to: &str) -> Option<usize> {
        self.steps.binary_search_by(|s| (s.from.as_str(), s.to.as_str()).cmp(&(from, to))).ok()
    }

    /// The bin of a step, or `None` when the step was not fitted.
    pub fn bin(&self, from: &str, to: &str, duration: i64) -> Option<usize> {
        self.step(from, to).map(|s| self.steps[s].edges.partition_point(|&e| e < duration))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ChangeParams {
    /// Random draws behind the order and timing answers.
    pub draws: u32,
    pub seed: u64,
    /// A question is answered yes when a difference this large or larger is
    /// at most this likely without a change. For each question on its own.
    pub alpha: f64,
    /// Steps named under an answer.
    pub top: usize,
}

impl Default for ChangeParams {
    fn default() -> Self {
        Self { draws: 999, seed: 0, alpha: 0.01, top: 5 }
    }
}

/// One step that differs. `None` stands for the edge of a workflow.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct StepChange {
    pub from: Option<String>,
    pub to: Option<String>,
    /// Its part of the statistic.
    pub part: f64,
    /// Order: share of what follows `from`. Timing: median duration.
    pub reference: f64,
    pub new: f64,
    pub new_count: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Answer {
    /// `None` when there is too little to say either way.
    pub changed: Option<bool>,
    /// Order and timing: likelihood ratio (G) of two streams against one.
    /// Rate: new workflows per unit of time over the reference's.
    pub statistic: f64,
    pub p_value: f64,
    /// The least `p_value` this comparison could have given.
    pub least_p_value: f64,
    pub steps: Vec<StepChange>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Change {
    pub reference_workflows: u64,
    pub new_workflows: u64,
    pub order: Answer,
    /// `None` without times. So is `rate`.
    pub timing: Option<Answer>,
    /// Steps of the new stream that have no bins, so timing says nothing
    /// about them.
    pub new_steps_without_bins: u64,
    pub rate: Option<Answer>,
}

/// A table of counts: cell `c` belongs to row `row[c]`, and a workflow is
/// the list of cells it adds one to.
#[derive(Default)]
struct Table {
    row: Vec<u32>,
    rows: usize,
    workflows: Vec<Vec<u32>>,
    total: Vec<u64>,
}

impl Table {
    fn add(&mut self, cells: Vec<u32>) {
        for &c in &cells {
            self.total[c as usize] += 1;
        }
        self.workflows.push(cells);
    }

    fn part(&self, part: &[u64]) -> Vec<f64> {
        let (mut in_part, mut in_all) = (vec![0u64; self.rows], vec![0u64; self.rows]);
        for (c, &r) in self.row.iter().enumerate() {
            in_part[r as usize] += part[c];
            in_all[r as usize] += self.total[c];
        }
        let term = |n: u64, of: u64, all: u64, whole: u64| if n == 0 { 0.0 } else { n as f64 * (n as f64 * whole as f64 / (of as f64 * all as f64)).ln() };
        self.row.iter().enumerate().map(|(c, &r)| {
            let (r, n, all) = (r as usize, part[c], self.total[c]);
            2.0 * (term(n, in_part[r], all, in_all[r]) + term(all - n, in_all[r] - in_part[r], all, in_all[r]))
        }).collect()
    }

    /// The statistic of the last `new` workflows against the rest, how
    /// likely one as large is in a random draw, and its parts by cell.
    fn compare(&self, new: usize, params: &ChangeParams) -> (Answer, Vec<f64>, Vec<u64>) {
        let count = |which: &mut dyn Iterator<Item = usize>| {
            let mut counts = vec![0u64; self.total.len()];
            for w in which {
                for &c in &self.workflows[w] {
                    counts[c as usize] += 1;
                }
            }
            counts
        };
        let all = self.workflows.len();
        let counts = count(&mut (all - new..all));
        let parts = self.part(&counts);
        let statistic: f64 = parts.iter().sum();
        let mut order: Vec<usize> = (0..all).collect();
        let mut state = params.seed ^ 0x9e37_79b9_7f4a_7c15;
        let mut as_large = 0u32;
        for _ in 0..params.draws {
            for i in 0..new {
                // splitmix64, then a place in what is left.
                state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
                let mut z = state;
                z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
                z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
                z ^= z >> 31;
                order.swap(i, i + ((z as u128 * (all - i) as u128) >> 64) as usize);
            }
            let drawn: f64 = self.part(&count(&mut order[..new].iter().copied())).iter().sum();
            as_large += (drawn >= statistic - 1e-9) as u32;
        }
        (answer(statistic, (1 + as_large) as f64, (1 + params.draws) as f64, params.alpha), parts, counts)
    }
}

fn answer(statistic: f64, as_large: f64, of: f64, alpha: f64) -> Answer {
    let (p_value, least_p_value) = (as_large / of, 1.0 / of);
    Answer { changed: (least_p_value <= alpha).then_some(p_value <= alpha), statistic, p_value, least_p_value, steps: Vec::new() }
}

/// Places of the greatest parts, those above zero.
fn greatest(parts: &[f64], top: usize) -> Vec<usize> {
    let mut places: Vec<usize> = (0..parts.len()).filter(|&i| parts[i] > 1e-9).collect();
    places.sort_by(|&a, &b| parts[b].total_cmp(&parts[a]).then(a.cmp(&b)));
    places.truncate(top);
    places
}

/// Compare a new stream with a reference. `bins` are for the timing answer;
/// fit them on the reference or, better, on data before it.
///
/// The order of the workflows in the arguments does not matter.
pub fn compare(reference: &[Workflow], new: &[Workflow], bins: Option<&DurationBins>, params: &ChangeParams) -> Result<Change> {
    if !(params.alpha > 0.0 && params.alpha < 1.0) || params.draws == 0 {
        return Err(KuteError::InvalidConfig("alpha must be between 0 and 1 and at least one draw is needed".into()));
    }
    if reference.iter().chain(new).any(Vec::is_empty) || reference.is_empty() || new.is_empty() {
        return Err(KuteError::InvalidInput("both streams need workflows, and every workflow events".into()));
    }
    let timed = check(reference)?;
    if timed != check(new)? {
        return Err(KuteError::InvalidInput("one stream has times and the other has none".into()));
    }
    if timed && bins.is_none() {
        return Err(KuteError::InvalidConfig("streams with times need duration bins".into()));
    }
    // One order for the same workflows however they were stored.
    let sorted = |workflows| {
        let mut out: Vec<&Workflow> = Vec::from_iter(workflows);
        out.sort_by_cached_key(|w: &&Workflow| w.iter().map(|r| (r.times.clone(), r.symbols.clone())).collect::<Vec<_>>());
        out
    };
    let (reference, new): (Vec<&Workflow>, Vec<&Workflow>) = (sorted(reference), sorted(new));

    let mut order = Table::default();
    let mut rows: FxHashMap<Option<&str>, u32> = FxHashMap::default();
    let mut cells: FxHashMap<(Option<&str>, Option<&str>), u32> = FxHashMap::default();
    let mut steps: Vec<(Option<&str>, Option<&str>)> = Vec::new();
    for w in reference.iter().chain(&new) {
        let mut used = Vec::new();
        for run in w.iter() {
            let names = || run.symbols.iter().map(|s| Some(s.as_str()));
            let edge = |is: bool| is.then_some(None);
            for (from, to) in edge(run.begins).into_iter().chain(names()).zip(edge(run.begins).into_iter().chain(names()).chain(edge(run.ends)).skip(1)) {
                let next = rows.len() as u32;
                let row = *rows.entry(from).or_insert(next);
                used.push(*cells.entry((from, to)).or_insert_with(|| {
                    order.row.push(row);
                    order.total.push(0);
                    steps.push((from, to));
                    steps.len() as u32 - 1
                }));
            }
        }
        order.rows = rows.len();
        order.add(used);
    }
    let (mut order_answer, parts, counts) = order.compare(new.len(), params);
    let (mut of_new, mut of_all) = (vec![0u64; order.rows], vec![0u64; order.rows]);
    for (c, &r) in order.row.iter().enumerate() {
        of_new[r as usize] += counts[c];
        of_all[r as usize] += order.total[c];
    }
    let share = |n: u64, of: u64| if of == 0 { 0.0 } else { n as f64 / of as f64 };
    order_answer.steps = greatest(&parts, params.top).into_iter().map(|c| {
        let r = order.row[c] as usize;
        StepChange {
            from: steps[c].0.map(str::to_string), to: steps[c].1.map(str::to_string), part: parts[c],
            reference: share(order.total[c] - counts[c], of_all[r] - of_new[r]), new: share(counts[c], of_new[r]), new_count: counts[c],
        }
    }).collect();

    let (mut timing, mut without, mut rate) = (None, 0, None);
    if let (true, Some(bins)) = (timed, bins) {
        // Every step has room for as many cells as any may use.
        let width = bins.steps.iter().map(|s| s.edges.len() + 1).max().unwrap_or(1);
        let mut table = Table { row: (0..bins.steps.len() * width).map(|c| (c / width) as u32).collect(), rows: bins.steps.len(), total: vec![0; bins.steps.len() * width], ..Table::default() };
        let mut durations: Vec<[Vec<i64>; 2]> = vec![Default::default(); bins.steps.len()];
        for (n, w) in reference.iter().chain(&new).enumerate() {
            let is_new = n >= reference.len();
            let mut used = Vec::new();
            for run in w.iter() {
                for i in 1..run.symbols.len() {
                    let duration = run.times[i] - run.times[i - 1];
                    match bins.step(&run.symbols[i - 1], &run.symbols[i]) {
                        Some(s) => {
                            used.push((s * width + bins.steps[s].edges.partition_point(|&e| e < duration)) as u32);
                            durations[s][is_new as usize].push(duration);
                        }
                        None => without += is_new as u64,
                    }
                }
            }
            table.add(used);
        }
        let (mut found, parts, _) = table.compare(new.len(), params);
        let by_step: Vec<f64> = parts.chunks(width).map(|c| c.iter().sum()).collect();
        found.steps = greatest(&by_step, params.top).into_iter().map(|s| {
            let new_count = durations[s][1].len() as u64;
            let [before, after] = &mut durations[s];
            StepChange { from: Some(bins.steps[s].from.clone()), to: Some(bins.steps[s].to.clone()), part: by_step[s], reference: median(before) as f64, new: median(after) as f64, new_count }
        }).collect();
        if durations.iter().all(|d| d[1].is_empty() || d[0].is_empty()) {
            found.changed = None;
        }
        timing = Some(found);
        rate = arrivals(&reference, &new, params.alpha);
    }
    Ok(Change { reference_workflows: reference.len() as u64, new_workflows: new.len() as u64, order: order_answer, timing, new_steps_without_bins: without, rate })
}

/// How fast the new workflows start, against stretches of the reference
/// that follow one another and hold as many. Neighbours come in bursts, so
/// single waits cannot be drawn at random. Both are in order of time.
fn arrivals(reference: &[&Workflow], new: &[&Workflow], alpha: f64) -> Option<Answer> {
    let speed = |w: &[&Workflow]| {
        let (first, last) = (w[0][0].times[0], w[w.len() - 1][0].times[0]);
        ((w.len() - 1) as f64 / (last as f64 - first as f64).max(1.0)).ln()
    };
    if new.len() < 2 || reference.len() < new.len() {
        return None;
    }
    let mut stretches: Vec<f64> = reference.chunks_exact(new.len()).map(speed).collect();
    stretches.sort_by(f64::total_cmp);
    let n = stretches.len();
    let middle = (stretches[(n - 1) / 2] + stretches[n / 2]) / 2.0;
    let new = speed(new) - middle;
    let as_far = stretches.iter().filter(|s| (*s - middle).abs() >= new.abs() - 1e-12).count();
    Some(answer(new.exp(), (1 + as_far) as f64, (1 + n) as f64, alpha))
}
