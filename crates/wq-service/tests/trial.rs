//! formula_trial where the App's answer is its own: a formula that ranks among every stock. What it answers as Python
//! does is in tests/library.rs.

mod common;

use common::{call, copy, detail};
use serde_json::json;
use wq_service::Context;

/// Python ranks the stock among every stock of the version; one stock's own rank would be another number. It computes
/// every variable, so also one no output reads, and what counts is the formula as it is parsed: a remark or a name that
/// says CS_RANK ranks nothing, and TS_RANK ranks in time.
#[test]
fn a_formula_that_ranks_among_every_stock_is_refused_and_no_other() {
    let context = Context {
        home: Some(copy("kinds", "trial-ranked")),
        ..Context::default()
    };
    let ask = |text: &str| {
        let body = json!({"code": "600000.SH", "text": text});
        call(&context, "formula_trial", &body)
    };
    let hint = "这个公式要和全市场的股票比排名，桌面版的试算还不支持：请先去掉公式里比排名的函数，或者用 Python 版（wequant）试算";
    for text in [
        "CS_RANK(C)",
        "XG: CS_PCT(C)>0.5 AND C>O;",
        "XG: MA(CS_DEMEAN(C),2)>0;",
        "A:=CS_RANK(C); B:=A*2; XG: B>1;",
        "A:=CS_ZSCORE(VOL); B: C;",
    ] {
        let answer = ask(text);
        assert_eq!(answer["name"], json!("USAGE"), "{text}: {answer}");
        assert_eq!(
            detail(&answer),
            ("trial_ranks_market", &json!(["text"]), hint),
            "{text}"
        );
    }
    for text in ["{CS_RANK(C)} CS_RANKED:=C; XG: CS_RANKED>1;", "TS_RANK(C,2)"] {
        let answer = ask(text);
        assert!(!answer["rows"].as_array().unwrap().is_empty(), "{text}: {answer}");
    }
}
