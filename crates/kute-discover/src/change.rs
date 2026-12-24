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
//! How unusual a difference is comes from the reference alone, cut into
//! stretches of time that hold as many workflows as the new stream: each is
//! compared with the rest of the reference, and the new stream has to differ
//! more than they do. Drawing single workflows at random instead looks
//! finer and is wrong where neighbours resemble each other, as those of one
//! session do; it gave four false alarms where one was asked for.
//!
//! The price is that the reference must be long: 99 times the new stream for
//! one false alarm in a hundred, and 199 times for the rate, which can
//! differ to two sides. With less the answer is that there is none.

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
    /// A question is answered yes when a difference this large or larger is
    /// at most this likely without a change. For each question on its own.
    pub alpha: f64,
    /// Steps named under an answer.
    pub top: usize,
}

impl Default for ChangeParams {
    fn default() -> Self {
        Self { alpha: 0.01, top: 5 }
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
    /// Rate: how fast new workflows start over how fast the middle stretch
    /// of the reference did.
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
    /// Stretches of the reference the new stream was measured against.
    pub stretches: u64,
    pub order: Answer,
    /// `None` without times. So is `rate`.
    pub timing: Option<Answer>,
    /// Steps of the new stream that have no bins, so timing says nothing
    /// about them.
    pub new_steps_without_bins: u64,
    pub rate: Option<Answer>,
}

/// Counts by cell, each cell in a row, and what each workflow of the
/// reference adds to them.
#[derive(Default)]
struct Table {
    row: Vec<u32>,
    rows: usize,
    workflows: Vec<Vec<u32>>,
    total: Vec<u64>,
}

/// The parts, by cell, of the likelihood ratio (G) between `part` and the
/// rest of `all`: do the rows of both spread over their cells alike?
fn parts(row: &[u32], rows: usize, part: &[u64], all: &[u64]) -> Vec<f64> {
    let (mut in_part, mut in_all) = (vec![0u64; rows], vec![0u64; rows]);
    for (c, &r) in row.iter().enumerate() {
        in_part[r as usize] += part[c];
        in_all[r as usize] += all[c];
    }
    let term = |n: u64, of: u64, cell: u64, whole: u64| if n == 0 { 0.0 } else { n as f64 * (n as f64 * whole as f64 / (of as f64 * cell as f64)).ln() };
    row.iter().enumerate().map(|(c, &r)| {
        let (r, n, cell) = (r as usize, part[c], all[c]);
        2.0 * (term(n, in_part[r], cell, in_all[r]) + term(cell - n, in_all[r] - in_part[r], cell, in_all[r]))
    }).collect()
}

impl Table {
    fn add(&mut self, cells: Vec<u32>) {
        for &c in &cells {
            self.total[c as usize] += 1;
        }
        self.workflows.push(cells);
    }

    /// G of each stretch of `size` workflows against the rest.
    fn stretches(&self, size: usize) -> Vec<f64> {
        self.workflows.chunks_exact(size).map(|stretch| {
            let mut counts = vec![0u64; self.total.len()];
            for &c in stretch.iter().flatten() {
                counts[c as usize] += 1;
            }
            parts(&self.row, self.rows, &counts, &self.total).iter().sum()
        }).collect()
    }
}

/// An answer when `as_far` stretches differ as much, of `of`, looking to
/// this many `sides`.
fn answer(statistic: f64, as_far: usize, of: usize, sides: f64, alpha: f64) -> Answer {
    let p = |n: usize| (sides * (1 + n) as f64 / (1 + of) as f64).min(1.0);
    Answer { changed: (p(0) <= alpha).then_some(p(as_far) <= alpha), statistic, p_value: p(as_far), least_p_value: p(0), steps: Vec::new() }
}

/// Places of the greatest parts, those above zero.
fn greatest(parts: &[f64], top: usize) -> Vec<usize> {
    let mut places: Vec<usize> = (0..parts.len()).filter(|&i| parts[i] > 1e-9).collect();
    places.sort_by(|&a, &b| parts[b].total_cmp(&parts[a]).then(a.cmp(&b)));
    places.truncate(top);
    places
}

/// A place in a workflow: an event name, or `None` for its edge.
type Place = Option<String>;

/// Every step of a workflow, its edges included where they are known.
fn steps(w: &Workflow) -> impl Iterator<Item = (Option<&str>, Option<&str>)> {
    w.iter().flat_map(|run| {
        let first = run.begins.then(|| (None, run.symbols.first().map(String::as_str)));
        let last = run.ends.then(|| (run.symbols.last().map(String::as_str), None));
        first.into_iter().chain(run.symbols.windows(2).map(|w| (Some(w[0].as_str()), Some(w[1].as_str())))).chain(last)
    })
}

/// The steps with a duration: from, to, how long.
fn timed_steps(w: &Workflow) -> impl Iterator<Item = (&str, &str, i64)> {
    w.iter().flat_map(|run| (1..run.symbols.len()).map(|i| (run.symbols[i - 1].as_str(), run.symbols[i].as_str(), run.times[i] - run.times[i - 1])))
}

/// By start, and the same for the same workflows however they were stored.
fn in_order(workflows: &[Workflow]) -> Vec<&Workflow> {
    let mut out: Vec<&Workflow> = workflows.iter().collect();
    out.sort_by_cached_key(|w| w.iter().map(|r| (r.times.clone(), r.symbols.clone())).collect::<Vec<_>>());
    out
}

fn start(w: &Workflow) -> i64 {
    w[0].times[0]
}

/// Workflows started for each unit of time, as a logarithm.
fn speed(first: i64, last: i64, workflows: usize) -> f64 {
    ((workflows - 1) as f64 / (last as f64 - first as f64).max(1.0)).ln()
}

/// Earlier workflows, counted once and compared with many new streams.
pub struct Reference {
    timed: bool,
    order: Table,
    rows: FxHashMap<Place, u32>,
    cells: FxHashMap<(Place, Place), u32>,
    /// Cells of one step in `timing`.
    width: usize,
    bins: Option<DurationBins>,
    timing: Table,
    /// Durations of each step that has bins, sorted.
    durations: Vec<Vec<i64>>,
    starts: Vec<i64>,
}

impl Reference {
    /// `bins` are for the timing answer; fit them on these workflows or on
    /// earlier ones. The order of the workflows does not matter: they are
    /// put in order of time. Without times they are taken as they come, and
    /// then stretches of them are only as good as that order.
    pub fn new(workflows: &[Workflow], bins: Option<DurationBins>) -> Result<Self> {
        if workflows.is_empty() || workflows.iter().any(Vec::is_empty) {
            return Err(KuteError::InvalidInput("a stream needs workflows, and every workflow events".into()));
        }
        let timed = check(workflows)?;
        if timed != bins.is_some() {
            return Err(KuteError::InvalidConfig("duration bins and events with times come together or not at all".into()));
        }
        let count = bins.as_ref().map_or(0, |b| b.steps.len());
        let width = bins.iter().flat_map(|b| &b.steps).map(|s| s.edges.len() + 1).max().unwrap_or(1);
        let timing = Table { row: (0..count * width).map(|c| (c / width) as u32).collect(), rows: count, total: vec![0; count * width], ..Table::default() };
        let mut out = Self { timed, order: Table::default(), rows: FxHashMap::default(), cells: FxHashMap::default(), width, bins, timing, durations: vec![Vec::new(); count], starts: Vec::new() };
        let ordered = if timed { in_order(workflows) } else { workflows.iter().collect() };
        for w in ordered {
            let mut used = Vec::new();
            for (from, to) in steps(w) {
                let key = (from.map(str::to_string), to.map(str::to_string));
                let cell = match out.cells.get(&key) {
                    Some(&cell) => cell,
                    None => {
                        let next = out.rows.len() as u32;
                        out.order.row.push(*out.rows.entry(key.0.clone()).or_insert(next));
                        out.order.total.push(0);
                        out.cells.insert(key, out.order.row.len() as u32 - 1);
                        out.order.row.len() as u32 - 1
                    }
                };
                used.push(cell);
            }
            out.order.rows = out.rows.len();
            out.order.add(used);
            if let Some(bins) = &out.bins {
                let mut used = Vec::new();
                for (from, to, duration) in timed_steps(w) {
                    if let Some(s) = bins.step(from, to) {
                        used.push((s * width + bins.steps[s].edges.partition_point(|&e| e < duration)) as u32);
                        out.durations[s].push(duration);
                    }
                }
                out.timing.add(used);
                out.starts.push(start(w));
            }
        }
        out.durations.iter_mut().for_each(|d| d.sort_unstable());
        Ok(out)
    }

    /// Does `new` differ from the reference, and in what?
    pub fn compare(&self, new: &[Workflow], params: &ChangeParams) -> Result<Change> {
        if !(params.alpha > 0.0 && params.alpha < 1.0) {
            return Err(KuteError::InvalidConfig("alpha must be between 0 and 1".into()));
        }
        if new.is_empty() || new.iter().any(Vec::is_empty) {
            return Err(KuteError::InvalidInput("a stream needs workflows, and every workflow events".into()));
        }
        if self.timed != check(new)? {
            return Err(KuteError::InvalidInput("one stream has times and the other has none".into()));
        }
        let size = new.len();
        let judge = |statistic: f64, table: &Table| {
            let stretches = table.stretches(size);
            answer(statistic, stretches.iter().filter(|&&s| s >= statistic - 1e-9).count(), stretches.len(), 1.0, params.alpha)
        };

        // Steps the reference never had get cells of their own, after its.
        let mut seen: BTreeMap<(Place, Place), u64> = BTreeMap::new();
        for (from, to) in new.iter().flat_map(steps) {
            *seen.entry((from.map(str::to_string), to.map(str::to_string))).or_default() += 1;
        }
        let (mut row, mut rows) = (self.order.row.clone(), self.rows.clone());
        let (mut counts, mut all) = (vec![0u64; row.len()], self.order.total.clone());
        let mut named: Vec<(usize, (Place, Place))> = Vec::new();
        for (key, n) in seen {
            let cell = match self.cells.get(&key) {
                Some(&cell) => cell as usize,
                None => {
                    let next = rows.len() as u32;
                    row.push(*rows.entry(key.0.clone()).or_insert(next));
                    counts.push(0);
                    all.push(0);
                    row.len() - 1
                }
            };
            counts[cell] = n;
            all[cell] += n;
            named.push((cell, key));
        }
        let by_cell = parts(&row, rows.len(), &counts, &all);
        let mut order = judge(by_cell.iter().sum(), &self.order);
        let (mut of_new, mut of_all) = (vec![0u64; rows.len()], vec![0u64; rows.len()]);
        for (c, &r) in row.iter().enumerate() {
            of_new[r as usize] += counts[c];
            of_all[r as usize] += all[c];
        }
        let names: FxHashMap<usize, &(Place, Place)> = self.cells.iter().map(|(k, &c)| (c as usize, k)).chain(named.iter().map(|(c, k)| (*c, k))).collect();
        let share = |n: u64, of: u64| if of == 0 { 0.0 } else { n as f64 / of as f64 };
        order.steps = greatest(&by_cell, params.top).into_iter().map(|c| {
            let ((from, to), r) = (names[&c], row[c] as usize);
            StepChange {
                from: from.clone(), to: to.clone(), part: by_cell[c],
                reference: share(all[c] - counts[c], of_all[r] - of_new[r]), new: share(counts[c], of_new[r]), new_count: counts[c],
            }
        }).collect();
        let mut change = Change {
            reference_workflows: self.order.workflows.len() as u64, new_workflows: size as u64, stretches: (self.order.workflows.len() / size) as u64,
            order, timing: None, new_steps_without_bins: 0, rate: None,
        };
        let Some(bins) = &self.bins else { return Ok(change) };

        let mut counts = vec![0u64; self.timing.total.len()];
        let mut durations: Vec<Vec<i64>> = vec![Vec::new(); bins.steps.len()];
        for (from, to, duration) in new.iter().flat_map(timed_steps) {
            match bins.step(from, to) {
                Some(s) => {
                    counts[s * self.width + bins.steps[s].edges.partition_point(|&e| e < duration)] += 1;
                    durations[s].push(duration);
                }
                None => change.new_steps_without_bins += 1,
            }
        }
        let all: Vec<u64> = counts.iter().zip(&self.timing.total).map(|(a, b)| a + b).collect();
        let by_cell = parts(&self.timing.row, self.timing.rows, &counts, &all);
        let by_step: Vec<f64> = by_cell.chunks(self.width).map(|c| c.iter().sum()).collect();
        let mut timing = judge(by_cell.iter().sum(), &self.timing);
        if durations.iter().zip(&self.durations).all(|(new, old)| new.is_empty() || old.is_empty()) {
            timing.changed = None;
        }
        timing.steps = greatest(&by_step, params.top).into_iter().map(|s| StepChange {
            from: Some(bins.steps[s].from.clone()), to: Some(bins.steps[s].to.clone()), part: by_step[s],
            reference: self.durations[s][(self.durations[s].len() - 1) / 2] as f64, new_count: durations[s].len() as u64, new: median(&mut durations[s]) as f64,
        }).collect();
        change.timing = Some(timing);

        let (first, last) = (new.iter().map(start).min(), new.iter().map(start).max());
        if let (Some(first), Some(last), true) = (first, last, size >= 2 && change.stretches > 0) {
            let mut speeds: Vec<f64> = self.starts.chunks_exact(size).map(|s| speed(s[0], s[size - 1], size)).collect();
            speeds.sort_by(f64::total_cmp);
            let new = speed(first, last, size);
            // Each side for itself: a stretch that was very slow says
            // nothing about how unusual it is to be fast.
            let (faster, slower) = (speeds.iter().filter(|&&s| s >= new - 1e-12).count(), speeds.iter().filter(|&&s| s <= new + 1e-12).count());
            let middle = (speeds[(speeds.len() - 1) / 2] + speeds[speeds.len() / 2]) / 2.0;
            change.rate = Some(answer((new - middle).exp(), faster.min(slower), speeds.len(), 2.0, params.alpha));
        }
        Ok(change)
    }
}
