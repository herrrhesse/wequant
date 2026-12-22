//! Each error only the App gives has a hint of its own (S3.10): the App's refusals of an execution or a cash beyond its
//! limits, as wq-core raises them, are not left to the hint Python's errors of the same field get.

use wq_core::account::Execution;
use wq_core::backtest::Backtest;
use wq_core::expr::Value;
use wq_core::strategy::{FormError, Key};
use wq_service::hints::hint;
use wq_service::types::Loc;

#[test]
fn each_execution_limit_has_its_own_hint() {
    for (field, beyond, python) in [
        ("commission_rate", 1e-300, "1.5 is not in [0, 1)"),
        ("slippage_bps", 1e-15, "10000.0 is not in [0, 10000)"),
        ("min_commission", 1e13, "-1.0 is not a non-negative whole number of fen"),
    ] {
        let form = Value::Dict(vec![(field.into(), Value::Float(beyond))]);
        let refused = Execution::from_form(&form).expect_err(field);
        has_its_own_hint(&refused, python);
    }
}

#[test]
fn the_limit_on_cash_has_its_own_hint() {
    let form = Value::Dict(vec![
        ("strategy".into(), Value::Dict(Vec::new())),
        ("cash".into(), Value::Float(1e13)),
    ]);
    let refused = Backtest::from_form(&form).expect_err("cash of 1e13 yuan");
    has_its_own_hint(&refused, "0.001 is not a positive whole number of fen");
}

/// The hint of the one error refused is another than that of python's message at the same field.
fn has_its_own_hint(refused: &FormError, python: &str) {
    let FormError::Spec(errors) = refused else {
        panic!("{refused:?}");
    };
    let error = &errors.errors[0];
    let place = error.loc.iter().map(|key| match key {
        Key::Name(name) => Loc::Key(name.clone()),
        Key::Index(i) => Loc::Index(i64::try_from(*i).unwrap()),
    });
    let loc: Vec<Loc> = place.collect();
    let own = hint(error.code, &loc, &error.message).expect("a hint");
    assert_ne!(Some(own), hint(error.code, &loc, python), "{:?}", error.loc);
}
