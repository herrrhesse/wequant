//! Each error only the App gives has a hint of its own (S3.10): the App's refusals of an execution beyond its limits,
//! as wq-core raises them, are not left to the hint Python's errors of the same field get.

use wq_core::account::Execution;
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
        let Err(FormError::Spec(errors)) = Execution::from_form(&form) else {
            panic!("{field} {beyond} is taken");
        };
        let error = &errors.errors[0];
        let loc: Vec<Loc> = error
            .loc
            .iter()
            .map(|key| match key {
                Key::Name(name) => Loc::Key(name.clone()),
                Key::Index(i) => Loc::Index(i64::try_from(*i).unwrap()),
            })
            .collect();
        let own = hint(error.code, &loc, &error.message).expect("a hint");
        assert_ne!(Some(own), hint(error.code, &loc, python), "{field}");
    }
}
