//! The App's limits on an execution's costs, which Python does not have (its fractions are unbounded): the commission
//! rate at most 18 decimal places, slippage at most 14 in basis points, the minimum commission at most 1e12 yuan. Each
//! limit takes its last value and refuses the next, and takes every value the backtest form can send in its range.

use wq_core::account::Execution;
use wq_core::expr::Value;
use wq_core::strategy::FormError;

fn read(field: &str, x: f64) -> Result<Execution, FormError> {
    Execution::from_form(&Value::Dict(vec![(field.into(), Value::Float(x))]))
}

/// The one error's code and field when the App refuses x for field.
fn refusal(field: &str, x: f64) -> Option<(String, String)> {
    match read(field, x) {
        Ok(_) => None,
        Err(FormError::Spec(errors)) => {
            assert_eq!(errors.errors.len(), 1, "{field} {x}");
            let error = &errors.errors[0];
            Some((
                error.code.to_string(),
                error.loc.iter().map(ToString::to_string).collect(),
            ))
        }
        Err(other) => panic!("{field} {x}: {other:?}"),
    }
}

fn refused_for_its_digits(field: &str, x: f64) -> bool {
    refusal(field, x) == Some(("out_of_range".into(), field.into()))
}

#[test]
fn each_limit_takes_its_last_value_and_refuses_the_next() {
    for (field, last, next) in [
        ("commission_rate", 1e-18, 1.5e-18),              // 18 and 19 decimal places
        ("commission_rate", 0.012345678901234568, 1e-19), // 17 digits, 18 places; 19 places
        ("slippage_bps", 1e-14, 1.5e-14),                 // 14 and 15 decimal places
        ("slippage_bps", 9999.99999999999, 1e-15),        // 11 places, 15 places
        ("min_commission", 1e12, 1_000_000_000_000.01),   // 1 万亿元, and one fen more
    ] {
        assert!(read(field, last).is_ok(), "{field} {last}");
        assert!(refused_for_its_digits(field, next), "{field} {next}");
    }
}

#[test]
fn a_commission_rate_python_reads_as_one_over_ten_to_the_300_is_refused() {
    assert!(refused_for_its_digits("commission_rate", 1e-300));
    assert!(refused_for_its_digits("slippage_bps", 1e-300));
}

/// Every value of 12 significant digits (what the form's NumInput sends) from low up to high, by its decimal
/// exponent: low is the smallest decimal exponent whose 12 digits stay within the limit.
fn form_values(low: i32, high: i32) -> impl Iterator<Item = f64> {
    let mantissas = [
        "1",
        "1.00000000001",
        "1.23456789012",
        "9.99999999999",
        "3.14159265359",
        "5",
    ];
    (low..high).flat_map(move |exponent| mantissas.map(|m| format!("{m}e{exponent}").parse::<f64>().unwrap()))
}

#[test]
fn every_value_the_backtest_form_sends_in_range_is_taken() {
    // a rate of 1e-7 (万分之 0.001) or more at 12 digits has at most 18 decimal places
    for x in form_values(-7, 0) {
        assert!(read("commission_rate", x).is_ok(), "commission_rate {x}");
    }
    // slippage of 0.001 basis points or more at 12 digits has at most 14
    for x in form_values(-3, 4) {
        assert!(read("slippage_bps", x).is_ok(), "slippage_bps {x}");
    }
}

#[test]
fn a_rate_below_the_forms_range_with_all_its_digits_is_refused() {
    // 1.23456789012e-8 has 19 decimal places: the form can send it, the App refuses it with a hint
    assert!(refused_for_its_digits("commission_rate", 1.23456789012e-8));
    assert!(refused_for_its_digits("slippage_bps", 1.23456789012e-4));
}

#[test]
fn the_largest_trade_at_the_limits_costs_without_overflow() {
    let rate = read("commission_rate", 0.012345678901234568).unwrap().costs();
    let slippage = read("slippage_bps", 9999.99999999999).unwrap().costs();
    // Python's Execution, with exact fractions: i64::MAX 厘 × 0.012345678901234568 is 11386878955363491.001... fen
    assert_eq!(rate.commission(i64::MAX), 113_868_789_553_634_910);
    // and × 0.999999999999999 (9999.99999999999 bps) is 922337203685476658.36... fen
    assert_eq!(slippage.slippage(i64::MAX), 9_223_372_036_854_766_580);
}
