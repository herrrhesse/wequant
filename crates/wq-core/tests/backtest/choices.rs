//! Who is chosen and at what weight when the sell rules hold on to stocks or keep some out.

use wq_core::strategy::{Choice, Int, Sell, Strategy, choose, choose_with_rules};
use wq_kernels::ndarray::Array2;

use super::{NAN, near, section, strategy, those};

/// The choice of five stocks ranked by factor, given those held, forced and blocked.
fn choice(strategy: &Strategy, factor: [f64; 5], [held, forced, blocked]: [&[usize]; 3]) -> Choice {
    let mask = |of: &[usize]| -> Vec<bool> { (0..5).map(|col| of.contains(&col)).collect() };
    let section = section(strategy, Array2::from_elem((1, 5), true), &[(0, factor)]);
    choose_with_rules(strategy, &section, 0, &mask(held), &mask(forced), &mask(blocked))
}

fn weighted(weighting: &'static str, top_n: i64) -> Strategy {
    Strategy {
        weighting,
        ..strategy(Some(top_n))
    }
}

#[test]
fn what_must_stay_takes_its_slots_first_and_the_best_held_ones_the_rest() {
    let buffered = Strategy {
        hold_rank: Some(Int::from(4)),
        ..strategy(Some(2))
    };
    // held are ranks 2, 3 and 5; the last must stay, so of the other two only the better one does
    let found = choice(&buffered, [5.0, 4.0, 3.0, 2.0, 1.0], [&[1, 2, 4], &[4], &[]]);
    assert_eq!(those(&found.target), [1, 4]);
    assert_eq!(those(&found.slots), [2]);
    assert_eq!(found.weight, [0.5, 0.5]);
    // nothing must stay: the two best held ones do, and the first of the ranking waits
    let found = choice(&buffered, [5.0, 4.0, 3.0, 2.0, 1.0], [&[1, 2, 4], &[], &[]]);
    assert_eq!((those(&found.target), those(&found.slots)), (vec![1, 2], vec![]));
}

#[test]
fn a_blocked_stock_is_no_target_and_stands_in_for_none() {
    let with_backups = Strategy {
        backups: Int::from(2),
        ..strategy(Some(2))
    };
    let found = choice(&with_backups, [5.0, 4.0, 3.0, 2.0, 1.0], [&[], &[], &[0, 3]]);
    assert_eq!((those(&found.target), those(&found.backup)), (vec![1, 2], vec![4]));
}

/// The scores of three scored stocks are 1, 2/3 and 1/3 of the best: two of the three slots are shared 3 to 2 by the two
/// best, the third is the kept one's.
#[test]
fn a_kept_stock_without_a_score_takes_a_slot_of_its_own() {
    let found = choice(&weighted("score", 3), [3.0, 2.0, 1.0, NAN, NAN], [&[3], &[3], &[]]);
    assert_eq!(those(&found.target), [0, 1, 3]);
    near(found.weight[0], 2.0 / 3.0 * 3.0 / 5.0);
    near(found.weight[1], 2.0 / 3.0 * 2.0 / 5.0);
    assert!(found.weight[2].is_nan(), "its holding is left alone");
    // of equal weights it has one as any other
    let found = choice(&weighted("equal", 3), [3.0, 2.0, 1.0, NAN, NAN], [&[3], &[3], &[]]);
    assert_eq!(found.weight, [1.0 / 3.0; 3]);
}

#[test]
fn more_than_top_n_that_must_stay_share_the_whole_equally() {
    let forced: &[usize] = &[1, 2, 3, 4];
    let found = choice(&weighted("equal", 2), [5.0, 4.0, 3.0, 2.0, 1.0], [forced, forced, &[]]);
    assert_eq!((those(&found.target), found.weight), (forced.to_vec(), vec![0.25; 4]));
}

/// A held stock out of the top is sold tomorrow. As a backup it is bought back at once, unless it must cool down.
#[test]
fn a_stock_to_be_sold_is_a_backup_only_when_it_need_not_cool_down() {
    for (cooldown_days, backups) in [(0, vec![1]), (3, vec![2])] {
        let strategy = Strategy {
            backups: Int::from(1),
            sell: Sell {
                cooldown_days: Int::from(cooldown_days),
                ..Sell::default()
            },
            ..strategy(Some(1))
        };
        let found = choice(&strategy, [5.0, 4.0, 3.0, 2.0, 1.0], [&[1], &[], &[]]);
        assert_eq!((those(&found.target), those(&found.backup)), (vec![0], backups));
    }
}

/// On every mix drawn here: the weights never add up to more than 1, no more than top_n stocks are chosen unless more
/// must stay, all that must stay do, and none that is kept out gets in. Without either it is the plain choice.
#[test]
fn no_choice_is_worth_more_than_everything() {
    let mut draw = super::whole::draws(7);
    for _ in 0..3000 {
        let mut some = |of: f64| -> Vec<usize> { (0..5).filter(|_| draw() < of).collect() };
        let (held, blocked) = (some(0.6), some(0.2));
        let forced: Vec<usize> = held.iter().copied().filter(|col| !blocked.contains(col)).collect();
        let forced: Vec<usize> = forced.into_iter().filter(|_| draw() < 0.5).collect();
        let factor: [f64; 5] = std::array::from_fn(|_| if draw() < 0.25 { NAN } else { draw() });
        let top = 1 + (draw() * 4.0) as i64;
        let strategy = Strategy {
            weighting: if draw() < 0.5 { "equal" } else { "score" },
            hold_rank: (draw() < 0.5).then(|| Int::from(top + 1)),
            max_weight: (draw() < 0.3).then_some(0.4),
            backups: Int::from(1),
            ..strategy(Some(top))
        };
        let found = choice(&strategy, factor, [&held, &forced, &blocked]);
        let total: f64 = found.weight.iter().filter(|weight| !weight.is_nan()).sum();
        let left_alone = found.weight.iter().filter(|weight| weight.is_nan()).count() as f64;
        let targets = those(&found.target);
        assert!(
            total + left_alone / (targets.len().max(top as usize) as f64) <= 1.0 + 1e-12,
            "{found:?}"
        );
        assert!(targets.len() <= forced.len().max(top as usize), "{found:?}");
        assert!(forced.iter().all(|col| targets.contains(col)), "{found:?}");
        assert!(
            !blocked.iter().any(|&col| found.target[col] || found.backup[col]),
            "{found:?}"
        );
        if forced.is_empty() && blocked.is_empty() {
            let section = section(&strategy, Array2::from_elem((1, 5), true), &[(0, factor)]);
            assert_eq!(choose(&strategy, &section, 0, &found.held).target, found.target);
        }
    }
}
