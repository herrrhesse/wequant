//! py_sum adds floats as CPython 3.12's sum() adds them: 0 + the first (so -0.0 alone sums to 0.0), then Neumaier's
//! compensated sum of the rest, the compensation added at the end only when it is finite and not zero. Each case's
//! sum is compared with Python's bit for bit (NaN with NaN).

mod common;

use common::{fixture, report};
use wq_core::strategy::py_sum;
use wq_store::pytext::repr_float;

fn float(repr: &str) -> f64 {
    match repr {
        "nan" => f64::NAN,
        "inf" => f64::INFINITY,
        "-inf" => f64::NEG_INFINITY,
        text => text.parse().expect("a float's repr reads back"),
    }
}

#[test]
fn py_sum_adds_as_python_s_sum() {
    let cases = fixture("sums.json");
    let cases = cases.as_array().unwrap();
    let mut differences = Vec::new();
    for case in cases {
        let values: Vec<f64> = case["values"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| float(v.as_str().unwrap()))
            .collect();
        let found = py_sum(values.iter().copied());
        let expected = float(case["sum"].as_str().unwrap()); // sum([]) is the int 0, py_sum's 0.0
        let same = found.to_bits() == expected.to_bits() || (found.is_nan() && expected.is_nan());
        if !same {
            let shown: Vec<&str> = case["values"]
                .as_array()
                .unwrap()
                .iter()
                .take(8)
                .map(|v| v.as_str().unwrap())
                .collect();
            differences.push(format!(
                "{shown:?}…: python {}, rust {}",
                case["sum"],
                repr_float(found)
            ));
        }
    }
    report("sums", cases.len(), &differences);
}
