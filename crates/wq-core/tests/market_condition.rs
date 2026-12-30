//! The market condition of a strategy: what its formula reads, what it says of each day, and what it leaves as it was.

mod common;

use common::home::{Home, Stock, weekdays};
use common::{stored, value};
use serde_json::{Value as Json, json};
use wq_core::backtest::Backtest;
use wq_core::backtest::play::{NotPlayed, Ready, Whole};
use wq_core::canonical::canonical;
use wq_core::expr::Value;
use wq_core::strategy::{FormError, SelectError, SpecError, Strategy, Way};
use wq_store::Store;

const WAY: Way = Way {
    cache: None,
    go_on: &|_| true,
};

/// Eight days from Monday 5 January 2026: the index falls on the fourth and has no bar on the sixth.
fn home() -> Home {
    let stocks = vec![
        Stock::new("000001.SZ", "甲", &[10.0; 8]),
        Stock::new("000002.SZ", "乙", &[20.0; 8]),
    ];
    Home {
        index: vec![3000.0, 3010.0, 3020.0, 2990.0, 3030.0, f64::NAN, 3000.0, 3050.0],
        ..Home::new(weekdays("2026-01-05", 8), stocks)
    }
}

/// Every day the stock of the lowest close, with a market condition or without.
fn backtest(market: Option<Json>) -> Backtest {
    let mut strategy = json!({
        "factors": [{"name": "price", "expr": "close", "prefer": "low"}],
        "top_n": 1,
        "period": "day",
    });
    if let Some(market) = market {
        strategy["market"] = market;
    }
    Backtest::from_form(&value(&json!({"strategy": strategy, "cash": 100_000.0}))).unwrap()
}

fn ran(store: &Store, market: Option<Json>) -> Result<Whole, NotPlayed> {
    Ready::of(&backtest(market), store, None, WAY)?.whole(&mut |_| true)
}

fn refused(form: Json) -> (String, String, String) {
    match Strategy::from_form(&value(&form)) {
        Err(FormError::Spec(found)) => told(&found.errors[0]),
        other => panic!("{other:?}"),
    }
}

/// An error's code, place and words.
fn told(error: &SpecError) -> (String, String, String) {
    let loc: Vec<String> = error.loc.iter().map(ToString::to_string).collect();
    (error.code.into(), loc.join("."), error.message.clone())
}

/// Each day against the bar two before it, over the day without a bar: 3000 on the seventh is above the 2990 of the
/// fourth.
#[test]
fn it_says_of_each_day_whether_it_is_met_or_why_it_has_no_value() {
    let (_folder, store) = stored(&home(), "market-says");
    let whole = ran(
        &store,
        Some(json!({"index": "000300.SH", "expr": {"text": "C > REF(C, 2)"}})),
    )
    .unwrap();
    let days = whole.frames.market.as_ref().unwrap();
    let said: Vec<_> = days.iter().map(|day| (day.holds, day.reason.as_deref())).collect();
    let (early, met, not) = ((None, Some("too_few_bars")), (Some(true), None), (Some(false), None));
    assert_eq!(said, [early, early, met, not, met, (None, Some("no_bar")), met, met]);
    // the last day decides nothing: two days too early and one without a bar were looked at
    let warned: Vec<_> = (whole.warnings.iter())
        .filter(|warning| warning.code.starts_with("market"))
        .map(|warning| (warning.code, warning.params[2..].to_vec()))
        .collect();
    let found = |days, first: &str, last: &str| {
        let days = ("days".to_string(), Value::Int(days));
        vec![
            days,
            ("first".into(), Value::Str(first.into())),
            ("last".into(), Value::Str(last.into())),
        ]
    };
    let expected = [
        ("market_no_bar", found(1, "2026-01-12", "2026-01-12")),
        ("market_too_few_bars", found(2, "2026-01-05", "2026-01-06")),
    ];
    assert_eq!(warned, expected);
}

/// It reads the index's own bars, in points: a stock of 10 yuan has none above 3,000.
#[test]
fn a_run_on_it_buys_the_day_after_it_is_first_met() {
    let (_folder, store) = stored(&home(), "market-run");
    let fills = |market| {
        let whole = ran(&store, market).unwrap();
        let orders = whole.frames.ledger.orders.iter();
        orders.map(|order| (order.row, order.side)).collect::<Vec<_>>()
    };
    let when = |text: &str, otherwise: &str| {
        Some(json!({"index": "000300.SH", "expr": {"text": text}, "otherwise": otherwise}))
    };
    assert_eq!(fills(None), [(1, "buy")]);
    assert_eq!(fills(when("C > 3015", "no_buys")), [(3, "buy")]);
    // below on the fourth day, met on the fifth; no bar on the sixth sells nothing; below on the seventh
    let sells = [(3, "buy"), (4, "sell"), (5, "buy"), (7, "sell")];
    assert_eq!(fills(when("C > 3015", "sell_all")), sells);
}

/// A condition of nothing would look like one that is never met.
#[test]
fn a_run_that_can_never_know_it_is_refused() {
    let (_folder, store) = stored(&home(), "market-refused");
    let code = |index: &str, text: &str| match ran(&store, Some(json!({"index": index, "expr": {"text": text}}))) {
        Err(NotPlayed::Select(SelectError::Spec(error))) => told(&error),
        Err(error) => panic!("{error}"),
        Ok(_) => panic!("it ran"),
    };
    let (missing, place, _) = code("000905.SH", "C > MA(C, 2)");
    assert_eq!((&*missing, &*place), ("no_index_bars", "market.index"));
    let (unknown, place, _) = code("000300.SH", "C > MA(C, 60)");
    assert_eq!((&*unknown, &*place), ("market_unknown", "market.expr"));
}

#[test]
fn its_formula_reads_nothing_that_only_stocks_have() {
    let with = |expr: Json| json!({"market": {"index": "000300.SH", "expr": expr}});
    for (expr, named) in [
        (json!(["GT", "turn", 1]), "HSL"),
        (json!("limit_up"), "LIMIT_UP"),
        (json!(["GT", ["CS_RANK", "close"], 0.5]), "CS_RANK"),
        (json!(["CODES", "000001.SZ"]), "CODES"),
        (json!("board@main"), "BOARD"),
    ] {
        let (code, loc, message) = refused(with(expr));
        assert_eq!((&*code, &*loc), ("not_on_index", "market.expr"), "{message}");
        assert!(message.starts_with(named), "{message}");
    }
    // in a text, with the place of the word
    let written = with(json!({"text": "A := HSL;\nC > MA(C, 5) AND A > 1"}));
    match Strategy::from_form(&value(&written)) {
        Err(FormError::Spec(found)) => {
            let position = found.errors[0].position.as_ref().unwrap();
            assert_eq!(
                (found.errors[0].code, position.token.as_deref(), position.span.line),
                ("not_on_index", Some("HSL"), 1)
            );
        }
        other => panic!("{other:?}"),
    }
    let weekly = json!({"text": "C > MA(C, 5) AND V > REF(V, 1) AND AMOUNT > 0", "period": "week"});
    Strategy::from_form(&value(&with(weekly))).unwrap();
    let (code, ..) = refused(json!({"market": {"index": "600000.SH", "expr": ["GT", "close", 1]}}));
    assert_eq!(code, "not_a_choice");
}

/// Given back as it was written, defaults left out.
#[test]
fn it_is_kept_as_it_was_written() {
    let form = json!({"market": {"index": "000300.SH", "expr": {"text": "C > MA(C, 60)"}, "otherwise": "sell_all"}});
    let strategy = Strategy::from_form(&value(&form)).unwrap();
    assert_eq!(strategy.version(), 4);
    let given = strategy.form();
    let market = given.get("market").unwrap();
    assert_eq!(
        market.get("expr").unwrap().get("text"),
        Some(&Value::Str("C > MA(C, 60)".into()))
    );
    assert_eq!(market.get("otherwise"), Some(&Value::Str("sell_all".into())));
    assert!(market.get("enabled").is_none());
    assert_eq!(Strategy::from_form(&given).unwrap(), strategy);
}

/// What decided it, which its record's id is made of, is as the program before the market condition wrote it.
#[test]
fn a_run_without_one_keeps_its_id_and_one_that_is_off_trades_the_same() {
    let (_folder, store) = stored(&home(), "market-without");
    let asked = backtest(None);
    let decided = Ready::of(&asked, &store, None, WAY).unwrap().decided_by("data");
    assert_eq!(decided.get("format"), Some(&Value::Int(1)));
    let part = |name: &str| canonical(decided.get(name).unwrap());
    let description = concat!(
        r#"{"cash":100000.0,"data":{"anomalies":"flag","exclude_suspicious":false},"#,
        r#""execution":{"commission_rate":0.0003,"delisting":"auto","failure_recovery":0.0,"min_commission":5.0,"#,
        r#""price":"open","slippage_bps":10.0},"#,
        r#""metrics":{"periods_per_year":242,"risk_free_rate":0.0,"tail_fraction":0.05},"#,
        r#""strategy":{"factors":[{"expr":"close","name":"price","prefer":"low"}],"period":"day","top_n":1}}"#
    );
    assert_eq!(part("description"), description);
    let versions = r#"{"anomaly":1,"execution":3,"expr":1,"metrics":2,"rebalance":3,"strategy":2}"#;
    assert_eq!(part("versions"), versions);

    let off = json!({"index": "000905.SH", "expr": ["GT", "close", 1], "otherwise": "sell_all", "enabled": false});
    let (without, off) = (ran(&store, None).unwrap(), ran(&store, Some(off)).unwrap());
    assert!(without.frames.ledger == off.frames.ledger && without.warnings == off.warnings);
    assert_eq!((off.frames.market, off.frames.exits), (None, None));
}
