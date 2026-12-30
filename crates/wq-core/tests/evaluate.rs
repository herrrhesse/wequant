//! What each operator, field and period of an expression gives, on a few days of two stocks worked out by hand.

mod common;

use std::collections::{BTreeSet, HashMap};

use common::home::{Home, Stock, weekdays};
use common::stored;
use wq_core::expr::{Arg, Expr, Node, evaluate, evaluate_all, vocab};
use wq_core::formula::compile_formula;
use wq_core::panel::{Load, Panel};
use wq_store::Store;

/// No value.
const N: f64 = f64::NAN;

fn tree(formula: &str) -> Expr {
    compile_formula(formula, "day", None).unwrap().expr
}

fn panel(store: &Store) -> Panel<'_> {
    Panel::load(store, Load::default()).unwrap()
}

/// The values of one stock, day by day.
fn column(expr: &Expr, panel: &Panel, col: usize) -> Vec<f64> {
    let grid = evaluate(expr, panel, &HashMap::new()).unwrap();
    grid.view().column(col).to_vec()
}

fn same(what: &str, found: &[f64], expected: &[f64]) {
    let near = |(a, b): (&f64, &f64)| a == b || (a.is_nan() && b.is_nan()) || (a - b).abs() <= 1e-12 * b.abs().max(1.0);
    assert!(
        found.len() == expected.len() && found.iter().zip(expected).all(near),
        "{what}: {found:?}, not {expected:?}"
    );
}

/// Eight days: the first stock has no bar on the sixth, which no window counts.
const CLOSES: [[f64; 8]; 3] = [
    [10.0, 11.0, 12.0, 11.0, 13.0, N, 14.0, 12.0],
    [20.0, 11.0, 14.0, 11.0, 13.0, 9.0, 14.0, 18.0],
    [15.0, 2.0, 16.0, 11.0, 7.0, 9.0, 11.0, 15.0],
];

fn eight_days() -> Home {
    let codes = ["000001.SZ", "000002.SZ", "000003.SZ"];
    let stocks = codes
        .iter()
        .zip(&CLOSES)
        .map(|(code, closes)| Stock::new(code, "甲", closes));
    Home::new(weekdays("2026-01-05", 8), stocks.collect())
}

/// Each operator on the first stock's closes.
const OPERATORS: &[(&str, [f64; 8])] = &[
    ("REF(C,1)", [N, 10.0, 11.0, 12.0, 11.0, N, 13.0, 14.0]),
    ("REF(C,0)", CLOSES[0]),
    ("MA(C,3)", [N, N, 11.0, 34.0 / 3.0, 12.0, N, 38.0 / 3.0, 13.0]),
    ("EMA(C,3)", [10.0, 10.5, 11.25, 11.125, 12.0625, N, 13.03125, 12.515625]),
    // a third of today's and two of yesterday's
    (
        "SMA(C,3,1)",
        [
            10.0,
            31.0 / 3.0,
            98.0 / 9.0,
            295.0 / 27.0,
            941.0 / 81.0,
            N,
            3016.0 / 243.0,
            8948.0 / 729.0,
        ],
    ),
    // 1, 2 and 3 sixths, today's the most
    (
        "WMA(C,3)",
        [N, N, 68.0 / 6.0, 68.0 / 6.0, 73.0 / 6.0, N, 79.0 / 6.0, 77.0 / 6.0],
    ),
    ("SUM(C,2)", [N, 21.0, 23.0, 23.0, 24.0, N, 27.0, 26.0]),
    ("SUM(C,0)", [10.0, 21.0, 33.0, 44.0, 57.0, N, 71.0, 83.0]),
    ("HHV(C,3)", [N, N, 12.0, 12.0, 13.0, N, 14.0, 14.0]),
    ("LLV(C,3)", [N, N, 10.0, 11.0, 11.0, N, 11.0, 12.0]),
    ("HHVBARS(C,3)", [N, N, 0.0, 1.0, 0.0, N, 0.0, 1.0]),
    ("LLVBARS(C,3)", [N, N, 2.0, 0.0, 1.0, N, 2.0, 0.0]), // of two equal lows the later
    // the squares of the deviations add up to 2, 2/3, 2, 14/3 and 2
    ("STD(C,3)*STD(C,3)", [N, N, 1.0, 1.0 / 3.0, 1.0, N, 7.0 / 3.0, 1.0]),
    (
        "STDP(C,3)*STDP(C,3)",
        [N, N, 2.0 / 3.0, 2.0 / 9.0, 2.0 / 3.0, N, 14.0 / 9.0, 2.0 / 3.0],
    ),
    (
        "AVEDEV(C,3)",
        [N, N, 2.0 / 3.0, 4.0 / 9.0, 2.0 / 3.0, N, 10.0 / 9.0, 2.0 / 3.0],
    ),
    ("SLOPE(C,3)", [N, N, 1.0, 0.0, 0.5, N, 1.5, -0.5]),
    ("COUNT(C>11,3)", [N, N, 1.0, 1.0, 2.0, N, 2.0, 3.0]),
    ("EVERY(C>10,2)", [N, 0.0, 1.0, 1.0, 1.0, N, 1.0, 1.0]),
    ("EXIST(C>12,2)", [N, 0.0, 0.0, 0.0, 1.0, N, 1.0, 1.0]),
    ("TS_RANK(C,3)", [N, N, 1.0, 0.5, 1.0, N, 1.0, 1.0 / 3.0]),
    ("CORR(C,20-C,3)", [N, N, -1.0, -1.0, -1.0, N, -1.0, -1.0]),
    ("CROSS(C,11.5)", [0.0, 0.0, 1.0, 0.0, 1.0, N, 0.0, 0.0]),
    ("BARSLAST(C>11)", [N, N, 0.0, 1.0, 0.0, N, 0.0, 0.0]),
    ("BARSCOUNT(C)", [1.0, 2.0, 3.0, 4.0, 5.0, N, 6.0, 7.0]),
    ("VALUEWHEN(C>11,C)", [N, N, 12.0, 12.0, 13.0, N, 14.0, 12.0]),
    ("C>11", [0.0, 0.0, 1.0, 0.0, 1.0, N, 1.0, 1.0]),
    ("C>=11", [0.0, 1.0, 1.0, 1.0, 1.0, N, 1.0, 1.0]),
    ("C<11", [1.0, 0.0, 0.0, 0.0, 0.0, N, 0.0, 0.0]),
    ("C<=11", [1.0, 1.0, 0.0, 1.0, 0.0, N, 0.0, 0.0]),
    ("C=11", [0.0, 1.0, 0.0, 1.0, 0.0, N, 0.0, 0.0]),
    ("C>10 AND C<13", [0.0, 1.0, 1.0, 1.0, 0.0, N, 0.0, 1.0]),
    ("C<11 OR C>12", [1.0, 0.0, 0.0, 0.0, 1.0, N, 1.0, 0.0]),
    ("NOT(C>11)", [1.0, 1.0, 0.0, 1.0, 0.0, N, 0.0, 0.0]),
    ("IF(C>11,C,-1)", [-1.0, -1.0, 12.0, -1.0, 13.0, N, 14.0, 12.0]),
    ("BETWEEN(C,12,11)", [0.0, 1.0, 1.0, 1.0, 0.0, N, 0.0, 1.0]),
    ("MAX(C,11.5)", [11.5, 11.5, 12.0, 11.5, 13.0, N, 14.0, 12.0]),
    ("MIN(C,11.5)", [10.0, 11.0, 11.5, 11.0, 11.5, N, 11.5, 11.5]),
    ("ABS(C-12)", [2.0, 1.0, 0.0, 1.0, 1.0, N, 2.0, 0.0]),
    ("C/(C-12)", [-5.0, -11.0, N, -11.0, 13.0, N, 7.0, N]), // nothing is divided by 0
    ("LN(C/11)*0+C", [10.0, 11.0, 12.0, 11.0, 13.0, N, 14.0, 12.0]),
    ("LN(C-11)*0", [N, N, 0.0, N, 0.0, N, 0.0, 0.0]), // only a positive number has a logarithm
    ("C+1", [11.0, 12.0, 13.0, 12.0, 14.0, N, 15.0, 13.0]),
    ("C*2-C", CLOSES[0]),
    // among the stocks with a bar on the day: the lowest is the first, equal ones share their ranks
    ("CS_RANK(C)", [1.0, 2.5, 1.0, 2.0, 2.5, N, 2.5, 1.0]),
    (
        "CS_PCT(C)",
        [
            1.0 / 3.0,
            2.5 / 3.0,
            1.0 / 3.0,
            2.0 / 3.0,
            2.5 / 3.0,
            N,
            2.5 / 3.0,
            1.0 / 3.0,
        ],
    ),
    ("CS_DEMEAN(C)", [-5.0, 3.0, -2.0, 0.0, 2.0, N, 1.0, -3.0]),
    // no spread, no score; the variance of 11, 11 and 2 is 18, that of 13, 13 and 7 is 8
    ("CS_ZSCORE(C)*CS_ZSCORE(C)", [1.5, 0.5, 1.5, N, 0.5, N, 0.5, 1.5]),
];

#[test]
fn every_operator_gives_what_it_says() {
    let (_folder, store) = stored(&eight_days(), "operators");
    let panel = panel(&store);
    let mut seen = BTreeSet::new();
    for (formula, expected) in OPERATORS {
        let expr = tree(formula);
        same(formula, &column(&expr, &panel, 0), expected);
        operators(&expr, &mut seen);
    }
    let without: Vec<&str> = vocab::OPERATORS
        .iter()
        .map(|(name, ..)| *name)
        .filter(|name| !seen.contains(name))
        .collect();
    assert!(without.is_empty(), "no example of {without:?}");
}

fn operators(expr: &Expr, seen: &mut BTreeSet<&'static str>) {
    if let Node::Op { name, args, .. } = expr.node() {
        seen.insert(name);
        for arg in args {
            if let Arg::Expr(child) = arg {
                operators(child, seen);
            }
        }
    }
}

/// A main-board stock with every kind of close, without a bar on the fifth day, its factor 2 from the third; and an ST
/// stock of another board and exchange, listed on the second. The first is a member of the index on two days only, and
/// its turnover rate is not known on the third; the second's never is.
fn fields_home() -> Home {
    let first = Stock {
        listed_before: 100,
        factors: vec![(0, 1.0), (2, 2.0)],
        turn: vec![0.5, 5.0, N, 0.0, N],
        ..Stock::new("000001.SZ", "甲", &[10.0, 11.0, 11.0, 9.9, N])
    };
    let second = Stock {
        spread: 0.5,
        board: "star",
        st: true,
        volume: 300,
        ..Stock::new("688001.SH", "ST乙", &[N, 20.0, 22.0, 21.0, 20.0])
    };
    let mut home = Home::new(weekdays("2026-01-05", 5), vec![first, second]);
    home.members = vec![("399300.SZ", "000001.SZ", 1, 2)];
    home
}

/// Each field's values for the two stocks.
const FIELDS: &[(&str, [f64; 5], [f64; 5])] = &[
    ("open", [10.0, 11.0, 11.0, 9.9, N], [N, 19.5, 21.5, 20.5, 19.5]),
    ("high", [10.0, 11.0, 11.0, 9.9, N], [N, 21.0, 23.0, 22.0, 21.0]),
    ("low", [10.0, 11.0, 11.0, 9.9, N], [N, 19.0, 21.0, 20.0, 19.0]),
    ("close", [10.0, 11.0, 11.0, 9.9, N], [N, 20.0, 22.0, 21.0, 20.0]),
    ("preclose", [N, 10.0, 11.0, 11.0, N], [N, N, 20.0, 22.0, 21.0]),
    ("volume", [1e6, 1e6, 1e6, 1e6, N], [N, 300.0, 300.0, 300.0, 300.0]),
    (
        "amount",
        [1e7, 1.1e7, 1.1e7, 9.9e6, N],
        [N, 6000.0, 6600.0, 6300.0, 6000.0],
    ),
    ("turn", [0.5, 5.0, N, 0.0, N], [N, N, N, N, N]),
    ("adj_open", [10.0, 11.0, 22.0, 19.8, N], [N, 19.5, 21.5, 20.5, 19.5]),
    ("adj_high", [10.0, 11.0, 22.0, 19.8, N], [N, 21.0, 23.0, 22.0, 21.0]),
    ("adj_low", [10.0, 11.0, 22.0, 19.8, N], [N, 19.0, 21.0, 20.0, 19.0]),
    ("adj_close", [10.0, 11.0, 22.0, 19.8, N], [N, 20.0, 22.0, 21.0, 20.0]),
    ("adj_preclose", [N, 10.0, 22.0, 22.0, N], [N, N, 20.0, 22.0, 21.0]),
    ("factor", [1.0, 1.0, 2.0, 2.0, N], [N, 1.0, 1.0, 1.0, 1.0]),
    ("limit_up_price", [N, 11.0, 12.1, 12.1, N], [N, N, 22.0, 24.2, 23.1]),
    ("limit_down_price", [N, 9.0, 9.9, 9.9, N], [N, N, 18.0, 19.8, 18.9]),
    ("limit_up", [0.0, 1.0, 0.0, 0.0, N], [N, 0.0, 1.0, 0.0, 0.0]),
    ("limit_down", [0.0, 0.0, 0.0, 1.0, N], [N, 0.0, 0.0, 0.0, 0.0]),
    ("limit_locked", [0.0, 1.0, 0.0, 1.0, N], [N, 0.0, 0.0, 0.0, 0.0]),
    ("limit_known", [0.0, 1.0, 1.0, 1.0, N], [N, 0.0, 1.0, 1.0, 1.0]),
    ("st", [0.0, 0.0, 0.0, 0.0, N], [N, 1.0, 1.0, 1.0, 1.0]),
    ("st_known", [1.0, 1.0, 1.0, 1.0, N], [N, 1.0, 1.0, 1.0, 1.0]),
    ("list_days", [101.0, 102.0, 103.0, 104.0, N], [N, 1.0, 2.0, 3.0, 4.0]),
    ("delisting", [0.0, 0.0, 0.0, 0.0, N], [N, 0.0, 0.0, 0.0, 0.0]),
    ("board@main", [1.0, 1.0, 1.0, 1.0, N], [N, 0.0, 0.0, 0.0, 0.0]),
    ("board@star", [0.0, 0.0, 0.0, 0.0, N], [N, 1.0, 1.0, 1.0, 1.0]),
    ("exchange@SZ", [1.0, 1.0, 1.0, 1.0, N], [N, 0.0, 0.0, 0.0, 0.0]),
    // unknown on the days the store has no list of the index
    ("member@000300.SH", [N, 1.0, 1.0, N, N], [N, 0.0, 0.0, N, N]),
    ("member@000905.SH", [N, N, N, N, N], [N, N, N, N, N]),
];

#[test]
fn every_field_reads_its_own_values() {
    let (_folder, store) = stored(&fields_home(), "fields");
    let panel = panel(&store);
    for (name, first, second) in FIELDS {
        let field = Expr::field(name).unwrap();
        same(name, &column(&field, &panel, 0), first);
        same(name, &column(&field, &panel, 1), second);
    }
    for (name, _) in vocab::FIELDS {
        assert!(FIELDS.iter().any(|(field, ..)| field == name), "no example of {name}");
    }
    let listed = tree("CODES('688001.SH','600000.SH')");
    same("CODES", &column(&listed, &panel, 0), &[0.0, 0.0, 0.0, 0.0, N]);
    same("CODES", &column(&listed, &panel, 1), &[N, 1.0, 1.0, 1.0, 1.0]);
}

/// Two weeks that end one month and begin the next. A week's bar is known from its last day on.
#[test]
fn a_week_or_a_month_counts_from_the_day_it_ends() {
    let closes = [10.0, 11.0, 12.0, 11.0, 13.0, N, 14.0, 12.0, 15.0, 16.0];
    let stock = Stock::new("000001.SZ", "甲", &closes);
    let (_folder, store) = stored(&Home::new(weekdays("2026-01-26", 10), vec![stock]), "weeks");
    let panel = panel(&store);
    let first = [N, N, N, N, 13.0, N, 13.0, 13.0, 13.0];
    let and = |last: f64| [&first[..], &[last]].concat();
    same("WEEK(C)", &column(&tree("WEEK(C)"), &panel, 0), &and(16.0));
    same("MONTH(C)", &column(&tree("MONTH(C)"), &panel, 0), &and(13.0));
    let average = column(&tree("WEEK(MA(C,2))"), &panel, 0);
    same("WEEK(MA(C,2))", &average, &[N, N, N, N, N, N, N, N, N, 14.5]);
    let above = column(&tree("C>WEEK(C)"), &panel, 0);
    same("C>WEEK(C)", &above, &[N, N, N, N, 0.0, N, 1.0, 0.0, 1.0, 0.0]);
}

/// Expressions evaluated together each give what they give alone, under their own names; a value already known is
/// taken as it is.
#[test]
fn expressions_evaluated_together_are_what_each_is_alone() {
    let (_folder, store) = stored(&eight_days(), "together");
    let panel = panel(&store);
    let (average, above) = (tree("MA(C,3)"), tree("C>MA(C,3)"));
    let named = [("b", &above), ("a", &average)];
    let found = evaluate_all(&named, &panel, &HashMap::new()).unwrap();
    let names: Vec<&str> = found.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, ["b", "a"]);
    for ((name, expr), (_, grid)) in named.iter().zip(&found) {
        same(name, &grid.view().column(1).to_vec(), &column(expr, &panel, 1));
    }
    let twice = evaluate(&tree("C*2"), &panel, &HashMap::new()).unwrap();
    let known = HashMap::from([(average.key(), twice)]);
    let found = evaluate(&above, &panel, &known).unwrap();
    same("C>C*2", &found.view().column(1).to_vec(), &[0.0; 8]);
}
