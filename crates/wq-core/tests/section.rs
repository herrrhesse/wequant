//! How one day's stocks pass the steps of a strategy, are scored and ranked, and what the tables say of it: one day of
//! eight stocks worked out by hand, and a strategy's pool on a small home.

mod common;

use common::home::{Home, Stock, weekdays};
use common::{stored, value};
use serde_json::json;
use wq_core::formula::compile_formula;
use wq_core::panel::{Load, Panel};
use wq_core::strategy::compile::comparison;
use wq_core::strategy::{
    Choice, Evaluated, Int, Named, Section, SelectError, SellReason, Strategy, Way, choose, cross_section,
    decision_rows, detail, funnel, percentiles, picks, py_sum, rejects, select, upcoming,
};
use wq_kernels::ndarray::Array2;
use wq_store::Store;

/// No value.
const N: f64 = f64::NAN;

fn day<T: Clone, const COLS: usize>(cells: [T; COLS]) -> Array2<T> {
    Array2::from_shape_vec((1, COLS), cells.to_vec()).unwrap()
}

fn row(grid: &Array2<f64>) -> Vec<f64> {
    grid.iter().copied().collect()
}

/// A close below 20, one of two things, then the best two by x and, three times as heavy, by a low y.
fn strategy() -> Strategy {
    let form = json!({
        "filters": [
            {"name": "cheap", "expr": ["LT", "close", 20]},
            {"name": "either", "mode": "any", "conditions": [
                {"name": "up", "expr": ["GT", "close", "open"]}, {"name": "busy", "expr": ["GT", "volume", 100]}]},
        ],
        "factors": [{"name": "x", "expr": "close"}, {"name": "y", "expr": "high", "prefer": "low", "weight": 3}],
        "top_n": 2, "backups": 1,
    });
    Strategy::from_form(&value(&form)).unwrap()
}

/// Stock 0 is too dear, 3 has no bar, 4 no value of y, 6 is not listed and 7 neither up nor busy; 1, 2 and 5 are
/// scored.
fn evaluated() -> Evaluated {
    let verdicts: Named<i8> = vec![
        ("universe".into(), day([1, 1, 1, -1, 1, 1, -1, 1])),
        ("cheap".into(), day([0, 1, 1, -1, 1, 1, -1, 1])),
        ("up".into(), day([1, 1, 0, -1, 1, 1, -1, 0])),
        ("busy".into(), day([1, 0, 1, -1, 1, 1, -1, -1])),
    ];
    let factors: Named<f64> = vec![
        ("x".into(), day([1.0, 10.0, 20.0, N, 5.0, 30.0, N, 2.0])),
        ("y".into(), day([1.0, 1.0, 3.0, N, N, 2.0, N, 1.0])),
    ];
    Evaluated {
        rows: vec![7],
        verdicts,
        factors,
        formula: None,
        values: vec![("cheap".into(), day([25.0, 10.0, 11.0, N, 12.0, 13.0, N, 14.0]))],
        listed: day([true, true, true, true, true, true, false, true]),
        traded: day([true, true, true, false, true, true, false, true]),
    }
}

/// Of the three scored, x ranks 5 over 2 over 1 and y ranks 1 over 5 over 2: the percentiles are thirds, and y counts
/// three times.
#[test]
fn stocks_are_scored_by_their_place_among_those_that_pass() {
    let strategy = strategy();
    let section = cross_section(&strategy, evaluated());
    let step = |name: &str| {
        let (_, verdict) = section.steps.iter().find(|(step, _)| step == name).unwrap();
        verdict.iter().copied().collect::<Vec<i8>>()
    };
    assert_eq!(step("either"), [1, 1, 1, 0, 1, 1, 0, 0]);
    let passing = |mask: &Array2<bool>| -> Vec<usize> { (0..8).filter(|&col| mask[(0, col)]).collect() };
    assert_eq!(passing(&section.eligible), [1, 2, 4, 5]);
    assert_eq!(passing(&section.scored), [1, 2, 5]);
    assert_eq!(section.ranked(0), [1, 5, 2]);
    assert_eq!(
        section.rank.iter().copied().collect::<Vec<_>>(),
        [0, 1, 3, 0, 0, 2, 0, 0]
    );
    let near = |found: f64, expected: f64| assert!((found - expected).abs() < 1e-12, "{found}, not {expected}");
    near(section.score[(0, 1)], (1.0 / 3.0 + 3.0 * 1.0) / 4.0);
    near(section.score[(0, 5)], (1.0 + 3.0 * 2.0 / 3.0) / 4.0);
    near(section.score[(0, 2)], (2.0 / 3.0 + 3.0 * 1.0 / 3.0) / 4.0);
    assert!(section.score[(0, 4)].is_nan());
    let shares = percentiles(&strategy, &section);
    let third = 1.0 / 3.0;
    assert_eq!(shares[1].name, "y");
    let known = |cells: &Array2<f64>| [1, 2, 5].map(|col| row(cells)[col]);
    assert_eq!(known(&shares[1].value), [third, 1.0, 2.0 * third]);
    assert_eq!(known(&shares[1].ranked), [1.0, third, 2.0 * third]);
}

/// Stocks with the same score rank by their column: 200 of them share four values.
#[test]
fn equal_scores_rank_the_lower_column_first() {
    let form = json!({"factors": [{"name": "x", "expr": "close"}], "top_n": 60});
    let strategy = Strategy::from_form(&value(&form)).unwrap();
    let all = Array2::from_elem((1, 200), true);
    let found = Evaluated {
        rows: vec![0],
        verdicts: vec![("universe".into(), Array2::ones((1, 200)))],
        factors: vec![("x".into(), Array2::from_shape_fn((1, 200), |(_, col)| (col % 4) as f64))],
        formula: None,
        values: Vec::new(),
        listed: all.clone(),
        traded: all,
    };
    let section = cross_section(&strategy, found);
    let best_first: Vec<usize> = (0..4).flat_map(|k| (0..50).map(move |i| 4 * i + 3 - k)).collect();
    assert_eq!(section.ranked(0), best_first);
}

/// By x, which counts twice, the first is second and by y the best; the second is the best and the last: 2 × 2 + 3 and
/// 2 × 3 + 1 are the same, though not as sums of thirds in floating point.
#[test]
fn stocks_of_one_score_by_different_factors_rank_the_lower_column_first() {
    let form = json!({
        "factors": [{"name": "x", "expr": "close", "weight": 2}, {"name": "y", "expr": "high"}],
        "top_n": 1,
    });
    let strategy = Strategy::from_form(&value(&form)).unwrap();
    let found = Evaluated {
        rows: vec![0],
        verdicts: vec![("universe".into(), day([1, 1, 1]))],
        factors: vec![("x".into(), day([2.0, 3.0, 1.0])), ("y".into(), day([3.0, 1.0, 2.0]))],
        formula: None,
        values: Vec::new(),
        listed: day([true; 3]),
        traded: day([true; 3]),
    };
    assert_eq!(cross_section(&strategy, found).ranked(0), [0, 1, 2]);
}

/// The day of the strategy with 0, 2, 3, 4, 5 and 7 held: 1 and 5 are chosen, 2 is next.
fn decided() -> (Strategy, Section, Choice) {
    let strategy = strategy();
    let section = cross_section(&strategy, evaluated());
    let held = [true, false, true, true, true, true, false, true];
    let choice = choose(&strategy, &section, 0, &held);
    (strategy, section, choice)
}

#[test]
fn the_picks_are_the_targets_then_the_backups_by_rank() {
    let (_, section, choice) = decided();
    let picks = picks(&section, &[choice]);
    let found: Vec<_> = picks.iter().map(|p| (p.row, p.col, p.role, p.rank, p.weight)).collect();
    assert_eq!(
        found,
        [
            (7, 1, "target", 1, Some(0.5)),
            (7, 5, "target", 2, Some(0.5)),
            (7, 2, "backup", 3, None)
        ]
    );
}

/// Each step counts who passes it alone and who is left after it; a condition inside a group leaves nobody out.
#[test]
fn the_funnel_counts_who_passes_and_who_is_left() {
    let (strategy, section, choice) = decided();
    let choices = [choice];
    let rows = funnel(&strategy, &section, &choices);
    let found: Vec<_> = rows.iter().map(|f| (f.step, f.passed, f.left)).collect();
    assert_eq!(
        found,
        [
            ("listed", 7, Some(7)),
            ("bar", 6, Some(6)),
            ("universe", 6, Some(6)),
            ("cheap", 5, Some(5)),
            ("up", 4, None),
            ("busy", 4, None),
            ("either", 5, Some(4)),
            ("scored", 3, Some(3)),
            ("targets", 2, Some(2)),
            ("backups", 1, Some(1)),
        ]
    );
}

#[test]
fn every_stock_held_or_considered_has_what_becomes_of_it_and_why() {
    let (strategy, section, choice) = decided();
    let choices = [choice];
    let found = detail(&strategy, &section, &choices);
    let cols: Vec<usize> = found.cells.iter().map(|&(_, col)| col).collect();
    assert_eq!(cols, [0, 1, 2, 3, 4, 5, 7]); // the one without a bar only as it is held
    assert_eq!(found.action, ["sell", "buy", "sell", "wait", "sell", "keep", "sell"]);
    let failed = |kind, step| {
        Some(SellReason {
            kind,
            step: Some(step),
            rank: None,
            limit: None,
        })
    };
    let two = Int::from(2);
    let beyond = Some(SellReason {
        kind: "rank",
        step: None,
        rank: Some(3),
        limit: Some(&two),
    });
    let reasons = [
        failed("filter", "cheap"),
        None,
        beyond,
        None,
        failed("no_score", "y"),
        None,
        failed("filter", "either"),
    ];
    assert_eq!(found.sell, reasons);
    let (name, busy) = &found.verdicts[3];
    assert_eq!(*name, "busy");
    let (yes, no) = (Some(true), Some(false));
    assert_eq!(*busy, [yes, no, yes, None, yes, yes, None]);
}

#[test]
fn a_stock_is_turned_away_at_the_first_step_it_fails() {
    let (strategy, section, _) = decided();
    let rejects = rejects(&strategy, &section, 0);
    let found: Vec<_> = rejects
        .iter()
        .map(|r| (r.col, r.step, r.kind, r.passed, r.value, r.missing))
        .collect();
    assert_eq!(
        found,
        [
            (0, "cheap", "condition", Some(false), Some(25.0), None),
            (3, "bar", "bar", Some(false), None, None),
            (4, "scored", "scored", None, None, Some("y")),
            (7, "either", "group", Some(false), None, None),
        ]
    );
}

/// Trading days from Monday 26 January 2026: the weeks end on rows 4, 9, 14, 19 and 24, the months on 4 and 24.
#[test]
fn a_strategy_decides_on_its_first_day_then_as_often_as_it_says() {
    let days = weekdays("2026-01-26", 30);
    let rows = |period: &str, every: i64| decision_rows(&days, 0, 29, period, &Int::from(every));
    assert_eq!(rows("day", 10), [0, 10, 20]);
    assert_eq!(rows("week", 1), [0, 4, 9, 14, 19, 24]);
    assert_eq!(rows("week", 2), [0, 9, 19]);
    assert_eq!(rows("month", 1), [0, 4, 24]);
    assert_eq!(upcoming(&days, "week", &Int::from(1), 10, 2), [14, 19]);
    assert!(upcoming(&[], "week", &Int::from(1), 0, 3).is_empty());
}

fn whole(store: &Store) -> Panel<'_> {
    Panel::load(store, Load::default()).unwrap()
}

const WAY: Way = Way {
    cache: None,
    go_on: &|_| true,
};

/// Of five stocks one is ST, one of another board, one listed too late and one not on the list.
#[test]
fn a_pool_leaves_the_stocks_it_describes() {
    let plain = |code| Stock {
        listed_before: 100,
        ..Stock::new(code, "甲", &[10.0, 11.0, 12.0])
    };
    let stocks = vec![
        plain("000001.SZ"),
        Stock {
            st: true,
            ..plain("000002.SZ")
        },
        Stock {
            board: "chinext",
            ..plain("300001.SZ")
        },
        Stock::new("600001.SH", "新", &[10.0, 11.0, 12.0]),
        plain("600002.SH"),
    ];
    let (_folder, store) = stored(&Home::new(weekdays("2026-01-05", 3), stocks), "pool");
    let panel = whole(&store);
    let form = json!({"pool": {
        "exclude_st": true, "boards": ["main"], "min_list_days": 60,
        "stocks": {"codes": ["000001.SZ", "000002.SZ", "300001.SZ", "600001.SH"]},
    }});
    let strategy = Strategy::from_form(&value(&form)).unwrap();
    let (section, _) = select(&strategy, &panel, &[2], false, &[], WAY).unwrap();
    let verdicts = section.steps.iter().map(|(name, verdict)| {
        let passing: Vec<usize> = (0..5).filter(|&col| verdict[(0, col)] == 1).collect();
        (name.as_str(), passing)
    });
    assert_eq!(
        verdicts.collect::<Vec<_>>(),
        [
            ("universe", vec![0, 1, 2, 3]), // the stocks of a list are the universe themselves
            ("boards", vec![0, 1, 3, 4]),
            ("exclude_st", vec![0, 2, 3, 4]),
            ("min_list_days", vec![0, 1, 2, 4]),
        ]
    );
    assert_eq!(section.ranked(0), [0]);
}

/// The trading rules know no Beijing stock, so a strategy that could choose one says how to leave them out.
#[test]
fn a_strategy_that_admits_a_beijing_stock_is_refused() {
    let stock = Stock {
        board: "bse",
        ..Stock::new("920020.BJ", "北", &[10.0, 11.0])
    };
    let (_folder, store) = stored(&Home::new(weekdays("2026-01-05", 2), vec![stock]), "beijing");
    let form = json!({"universe": ["GT", "close", 0]});
    let strategy = Strategy::from_form(&value(&form)).unwrap();
    let Err(SelectError::Spec(error)) = select(&strategy, &whole(&store), &[1], false, &[], WAY) else {
        panic!("selected");
    };
    assert_eq!(error.code, "admits_beijing");
    let told = "admits 920020.BJ on 2026-01-06: the rule book has no Beijing rules; add ~exchange@BJ";
    assert_eq!(error.message, told);
}

#[test]
fn a_simple_comparison_has_its_constant_on_the_right() {
    let read = |formula: &str| {
        let expr = compile_formula(formula, "day", None).unwrap().expr;
        comparison(&expr).map(|c| (c.side.to_string(), c.op, c.threshold, c.threshold_hi))
    };
    let close = |op, constant| Some(("adj_close".to_string(), op, constant, None));
    assert_eq!(read("C>10"), close("gt", 10.0));
    assert_eq!(read("10>=C"), close("le", 10.0));
    assert_eq!(read("C=10"), close("eq", 10.0));
    let between = Some(("adj_close".to_string(), "between", 10.0, Some(12.0)));
    assert_eq!(read("BETWEEN(C,12,10)"), between);
    assert_eq!(read("C>O"), None);
    assert_eq!(read("NOT(C>10)"), None);
}

/// Shares of the whole come to the whole: what rounding loses on the way is added at the end.
#[test]
fn weights_are_added_without_losing_the_small_ones() {
    assert_eq!(py_sum([0.1; 10]), 1.0);
    assert_eq!(py_sum([1e16, 1.0, -1e16]), 1.0);
    assert_eq!(py_sum([]), 0.0);
    assert!(py_sum([f64::INFINITY, f64::NEG_INFINITY]).is_nan());
}
