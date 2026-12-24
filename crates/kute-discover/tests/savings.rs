use kute_discover::savings::rank_by_savings;
use kute_discover::{discover, shuffled, Discovery, Params, PatternKind};

fn rows(text: &str, times: usize) -> Vec<Vec<String>> {
    let one: Vec<Vec<String>> = text.split('|').map(|r| r.split_whitespace().map(str::to_string).collect()).collect();
    (0..times).flat_map(|_| one.clone()).collect()
}

fn all(records: &[Vec<String>], window: usize) -> Discovery {
    discover(records, &Params { max_patterns: usize::MAX, window, min_cohesion_bits: 0.1, ..Params::default() }).unwrap()
}

fn names(d: &Discovery) -> Vec<String> {
    d.patterns.iter().filter(|p| p.kind == PatternKind::Contiguous).map(|p| p.symbols.join(" ")).collect()
}

const DATA: &str = "a b c d x|a b c d y|a b c z|p q x|p q y|x y z|z y x|y z x";

#[test]
fn a_pattern_is_worth_what_it_adds_to_those_before_it() {
    let training = rows(DATA, 10);
    let mut found = all(&training, 0);
    let before = names(&found);
    let s = rank_by_savings(&mut found, &training, &rows(DATA, 3), 2, usize::MAX).unwrap();
    let after = names(&found);
    // The same patterns in another order.
    let (mut x, mut y) = (before.clone(), after.clone());
    x.sort();
    y.sort();
    assert_eq!(x, y);
    assert_eq!(s.chosen.len() as u64 + s.not_chosen, before.len() as u64);
    // "a b c" takes all nine places. "a b c d" is listed as a pattern of
    // its own and has nothing left to save.
    assert!(before.contains(&"a b c d".to_string()));
    let chosen = &after[..s.chosen.len()];
    assert!(chosen.contains(&"a b c".to_string()) != chosen.contains(&"a b c d".to_string()), "{chosen:?}");
    assert!(chosen.contains(&"p q".to_string()), "{chosen:?}");
    for (i, w) in s.chosen.iter().enumerate() {
        assert_eq!(w.pattern, i);
        assert!(w.net_bits > 0.0 && w.records >= 2);
        assert!((w.saved_bits - w.entry_bits - w.net_bits).abs() < 1e-9);
    }
    assert!(s.chosen.windows(2).all(|w| w[0].net_bits >= w[1].net_bits));
    let saved: f64 = s.chosen.iter().map(|c| c.saved_bits).sum();
    assert!((s.plain_bits - s.encoded_bits - saved).abs() < 1e-6 && s.encoded_bits > 0.0);
}

#[test]
fn savings_come_from_validation_and_need_several_records() {
    let training = rows(DATA, 10);
    // Used often, in one validation record only.
    let one = vec![rows("p q x p q y p q x p q y p q z p q x p q y", 1).remove(0)];
    let mut found = all(&training, 0);
    assert!(rank_by_savings(&mut found, &training, &one, 2, 50).unwrap().chosen.is_empty());
    let mut found = all(&training, 0);
    let s = rank_by_savings(&mut found, &training, &one, 1, 50).unwrap();
    assert_eq!(names(&found)[0], "p q");
    assert_eq!((s.chosen[0].uses, s.chosen[0].records), (7, 1));
    // Validation data without any of them, with a symbol training never had.
    let mut found = all(&training, 0);
    let before = found.clone();
    let s = rank_by_savings(&mut found, &training, &rows("new d a|c new b", 9), 2, usize::MAX).unwrap();
    assert!(s.chosen.is_empty() && s.encoded_bits == s.plain_bits && s.dictionary_bits == 0.0);
    assert_eq!(found, before);
    assert!(rank_by_savings(&mut found, &training, &[], 2, 50).is_err());
    assert!(rank_by_savings(&mut found, &rows("other", 1), &training, 2, 50).is_err());
}

#[test]
fn the_list_is_cut_after_ranking_and_gapped_pairs_keep_their_order() {
    let training = rows(&format!("{DATA}|k x m|k y m|k z m|g x h|g y h|g z h"), 10);
    let mut found = all(&training, 4);
    let gapped = |d: &Discovery| d.patterns.iter().filter(|p| p.kind == PatternKind::Gapped).cloned().collect::<Vec<_>>();
    let pairs = gapped(&found);
    assert!(pairs.len() > 1);
    let mut whole = found.clone();
    rank_by_savings(&mut whole, &training, &training, 2, usize::MAX).unwrap();
    let s = rank_by_savings(&mut found, &training, &training, 2, 1).unwrap();
    assert_eq!(names(&found), names(&whole)[..1]);
    assert_eq!(gapped(&found), pairs[..1]);
    assert_eq!((s.chosen.len(), found.params.max_patterns), (1, 1));
    assert!(found.coverage < whole.coverage);
}

#[test]
fn order_that_is_not_there_saves_little() {
    let (training, validation) = (rows(DATA, 40), rows(DATA, 20));
    let net = |t: &[Vec<String>], v: &[Vec<String>]| {
        let mut found = all(t, 0);
        let s = rank_by_savings(&mut found, t, v, 2, usize::MAX).unwrap();
        (s.plain_bits - s.encoded_bits - s.dictionary_bits) / s.plain_bits
    };
    let (real, chance) = (net(&training, &validation), net(&shuffled(&training, 1), &shuffled(&validation, 2)));
    assert!(real > 0.2 && chance < real / 4.0, "{real} {chance}");
}
