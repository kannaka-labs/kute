use kute_discover::change::{Change, ChangeParams, DurationBins, Reference, Run, Workflow};

fn run(names: &str, start: i64, deltas: &[i64]) -> Run {
    let times = deltas.iter().scan(start, |t, d| {
        *t += d;
        Some(*t)
    });
    Run { symbols: names.split(' ').map(str::to_string).collect(), times: times.collect(), begins: true, ends: true }
}

/// Workflows that differ from each other the same way in every stream:
/// every fifth fails, steps take 10 to 49.
fn stream(n: usize, salt: u64) -> Vec<Workflow> {
    let mut state = salt;
    let mut next = |of: u64| {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (state >> 33) % of
    };
    let mut at = 0;
    (0..n).map(|_| {
        at += next(200) as i64;
        let last = if next(5) == 0 { "failed" } else { "ready" };
        vec![run(&format!("queued building {last}"), at, &[0, 10 + next(40) as i64, 10 + next(40) as i64])]
    }).collect()
}

fn ask(reference: &[Workflow], new: &[Workflow]) -> Change {
    let bins = DurationBins::fit(reference, "milliseconds", 4, 20).unwrap();
    Reference::new(reference, Some(bins)).unwrap().compare(new, &ChangeParams::default()).unwrap()
}

fn answers(c: &Change) -> [Option<bool>; 3] {
    [c.order.changed, c.timing.as_ref().unwrap().changed, c.rate.as_ref().unwrap().changed]
}

fn retimed(stream: &[Workflow], start: impl Fn(i64) -> i64, step: impl Fn(i64) -> i64) -> Vec<Workflow> {
    stream.iter().map(|w| w.iter().map(|r| {
        let first = r.times[0];
        Run { times: r.times.iter().map(|t| start(first) + step(t - first)).collect(), ..r.clone() }
    }).collect()).collect()
}

#[test]
fn each_change_is_seen_by_its_own_question() {
    let (reference, new) = (stream(30_000, 1), stream(150, 2));
    assert_eq!(answers(&ask(&reference, &new)), [Some(false); 3]);

    let slow = ask(&reference, &retimed(&new, |s| s, |d| d * 2));
    assert_eq!(answers(&slow), [Some(false), Some(true), Some(false)]);
    let step = &slow.timing.as_ref().unwrap().steps[0];
    assert!(step.new > 1.5 * step.reference, "{step:?}");

    let fast = ask(&reference, &retimed(&new, |s| s / 3, |d| d));
    assert_eq!(answers(&fast), [Some(false), Some(false), Some(true)]);
    assert!((2.0..4.5).contains(&fast.rate.unwrap().statistic));

    // Failing more often, each step as quick as ever.
    let mut failing = new.clone();
    for w in failing.iter_mut().step_by(2) {
        w[0].symbols[2] = "failed".into();
    }
    let failing = ask(&reference, &failing);
    assert_eq!(answers(&failing), [Some(true), Some(false), Some(false)]);
    let step = &failing.order.steps[0];
    assert_eq!((step.from.as_deref(), step.to.as_deref()), (Some("building"), Some("failed")));
    assert!((step.reference - 0.2).abs() < 0.02 && step.new > 0.5);
}

#[test]
fn storage_order_changes_nothing() {
    let (reference, new) = (stream(3_000, 1), stream(100, 2));
    let back = |s: &[Workflow]| s.iter().rev().cloned().collect::<Vec<_>>();
    assert_eq!(ask(&reference, &new), ask(&back(&reference), &back(&new)));
}

#[test]
fn false_alarms_are_about_as_rare_as_asked_for() {
    let reference = stream(4_000, 1);
    let bins = DurationBins::fit(&stream(4_000, 7), "milliseconds", 4, 20).unwrap();
    let reference = Reference::new(&reference, Some(bins)).unwrap();
    let params = ChangeParams { alpha: 0.05, ..ChangeParams::default() };
    let mut alarms = [0; 3];
    for salt in 0..200 {
        let c = reference.compare(&stream(40, 1000 + salt), &params).unwrap();
        for (n, a) in alarms.iter_mut().zip(answers(&c)) {
            *n += (a == Some(true)) as u32;
        }
    }
    // Ten each are expected of 200.
    assert!(alarms.iter().all(|&n| (1..=24).contains(&n)), "{alarms:?}");
}

#[test]
fn bins_are_fitted_by_step_and_never_over_a_gap() {
    let mut data: Vec<Workflow> = (1..=40).map(|d| vec![run("a b", 0, &[0, d])]).collect();
    // The same event after missing ones: not a step, and not a beginning.
    data.push(vec![run("a", 0, &[0]), Run { begins: false, ..run("b", 9_000, &[0]) }]);
    data.push(vec![run("a c", 0, &[0, 5])]);
    let bins = DurationBins::fit(&data, "seconds", 4, 20).unwrap();
    assert_eq!((bins.steps.len(), bins.steps_seen, bins.steps_left_out, bins.workflows), (1, 41, 1, 42));
    assert_eq!((bins.steps[0].count, bins.steps[0].median, bins.steps[0].edges.clone()), (40, 20, vec![10, 20, 30]));
    let of = |d| bins.bin("a", "b", d);
    assert_eq!([of(0), of(10), of(11), of(30), of(31), of(9_000)], [Some(0), Some(0), Some(1), Some(2), Some(3), Some(3)]);
    assert_eq!((bins.bin("a", "c", 5), bins.bin("b", "a", 5)), (None, None));
    let text = serde_json::to_vec(&bins).unwrap();
    assert_eq!(DurationBins::from_json(&text).unwrap(), bins);
    let broken = String::from_utf8(text).unwrap().replace("[10,20,30]", "[10,10,30]");
    assert!(DurationBins::from_json(broken.as_bytes()).is_err());
    // All alike: one bin, and nothing to tell apart.
    let same: Vec<Workflow> = (0..30).map(|_| vec![run("a b", 0, &[0, 7])]).collect();
    assert!(DurationBins::fit(&same, "seconds", 4, 20).unwrap().steps[0].edges.is_empty());
}

#[test]
fn neighbours_that_resemble_each_other_are_no_alarm() {
    // Failures come in spells of about a hundred workflows. Drawn one by
    // one, workflows would make almost every stretch look unusual.
    let spells = |n: usize, salt: u64| {
        let mut out = stream(n, salt);
        for (i, w) in out.iter_mut().enumerate() {
            let spell = (i as u64 / 100 + salt).wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 61;
            w[0].symbols[2] = if (i as u64 % 8) < spell { "failed" } else { "ready" }.into();
        }
        out
    };
    let bins = DurationBins::fit(&spells(10_000, 1), "milliseconds", 4, 20).unwrap();
    let reference = Reference::new(&spells(10_000, 1), Some(bins)).unwrap();
    let alarms = (0..100).filter(|salt| reference.compare(&spells(100, 50 + salt), &ChangeParams::default()).unwrap().order.changed.unwrap()).count();
    assert!(alarms <= 15, "{alarms}");
}

#[test]
fn a_slow_stretch_does_not_hide_a_fast_stream() {
    let mut reference = stream(30_000, 1);
    // Nothing starts for a long time in the middle.
    for w in &mut reference[15_050..] {
        w[0].times.iter_mut().for_each(|t| *t += 1_000_000_000);
    }
    let fast = retimed(&stream(150, 2), |s| s / 3, |d| d);
    assert_eq!(answers(&ask(&reference, &fast)), [Some(false), Some(false), Some(true)]);
}

#[test]
fn too_little_is_not_an_answer_and_bad_input_is_an_error() {
    let (reference, new) = (stream(300, 1), stream(100, 2));
    let c = ask(&reference, &new);
    // Three stretches of the reference cannot show one in a hundred.
    assert_eq!((answers(&c), c.stretches), ([None; 3], 3));
    assert_eq!((c.order.least_p_value, c.rate.unwrap().least_p_value), (0.25, 0.5));
    assert!(ask(&new, &reference).rate.is_none());
    let bins = DurationBins::fit(&reference, "milliseconds", 4, 20).unwrap();
    let earlier = Reference::new(&reference, Some(bins.clone())).unwrap();
    let often = ChangeParams { alpha: 0.1, ..ChangeParams::default() };
    let other: Vec<Workflow> = (0..20).map(|i| vec![run("x y", i, &[0, 3])]).collect();
    let c = earlier.compare(&other, &often).unwrap();
    assert_eq!((c.order.changed, c.timing.unwrap().changed, c.new_steps_without_bins), (Some(true), None, 20));
    assert_eq!(c.order.steps[0].reference, 0.0);

    let untimed = |s: &[Workflow]| s.iter().map(|w| vec![Run { times: vec![], ..w[0].clone() }]).collect::<Vec<_>>();
    let c = Reference::new(&untimed(&reference), None).unwrap().compare(&untimed(&new[..10]), &often).unwrap();
    assert!(c.order.changed.is_some() && c.timing.is_none() && c.rate.is_none());
    let fails = |new: &[Workflow]| earlier.compare(new, &often).is_err();
    assert!(fails(&untimed(&new)) && fails(&[]) && fails(&[vec![]]) && fails(&[vec![run("a b", 5, &[0, -1])]]));
    assert!(earlier.compare(&new, &ChangeParams { alpha: 1.0, top: 5 }).is_err());
    assert!(Reference::new(&reference, None).is_err() && Reference::new(&[], Some(bins)).is_err());
    assert!(DurationBins::fit(&reference, "s", 1, 20).is_err() && DurationBins::fit(&untimed(&reference), "s", 4, 20).is_err());
}
