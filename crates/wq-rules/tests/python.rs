//! wq-rules against what wequant.rules answers for the same inputs (tools/diff/rules_fixtures.py): every value equal.

mod common;

use common::{day, maybe_day, section};
use serde_json::{Value as Json, json};
use wq_rules::book::{Band, FeeTable, Lot, NewListing, Rate};
use wq_rules::date::iso;
use wq_rules::decimal::{Fraction, exact};
use wq_rules::fees::{Side, trade_fees};
use wq_rules::limits::{Bar, down_price, price_limit, up_price};
use wq_rules::{Board, Exchange, RULES_TOML, RuleBook, check, delisting, lots};

fn book() -> &'static RuleBook {
    RuleBook::packaged()
}

fn fraction(f: Fraction) -> Json {
    json!([f.num, f.den])
}

fn band(r: &Band) -> Json {
    json!({"id": r.id, "board": r.board.name(), "since": iso(r.since), "normal_bp": r.normal_bp, "st_bp": r.st_bp,
           "confirm": r.confirm})
}

fn new_listing(r: &NewListing) -> Json {
    json!({"id": r.id, "board": r.board.name(), "since": iso(r.since), "free_days": r.free_days,
           "first_up_bp": r.first_up_bp, "first_down_bp": r.first_down_bp, "confirm": r.confirm})
}

fn lot(r: &Lot) -> Json {
    json!({"id": r.id, "board": r.board.name(), "since": iso(r.since), "min_qty": r.min_qty, "step": r.step,
           "tick": r.tick, "confirm": r.confirm})
}

fn rate(r: &Rate) -> Json {
    let basis = if r.basis == wq_rules::Basis::Par {
        "par"
    } else {
        "amount"
    };
    let exchanges: Vec<&str> = r.exchanges.iter().map(|e| e.name()).collect();
    json!({"id": r.id, "exchanges": exchanges, "since": iso(r.since), "buy": fraction(r.buy), "sell": fraction(r.sell),
           "basis": basis, "confirm": r.confirm})
}

#[test]
fn the_rule_book_reads_as_python_reads_it() {
    let expected = &common::cases()["book"];
    let b = book();
    assert_eq!(json!(b.band.iter().map(band).collect::<Vec<_>>()), expected["band"]);
    assert_eq!(
        json!(b.new_listing.iter().map(new_listing).collect::<Vec<_>>()),
        expected["new_listing"]
    );
    assert_eq!(json!(b.lot.iter().map(lot).collect::<Vec<_>>()), expected["lot"]);
    assert_eq!(
        json!(b.stamp_tax.iter().map(rate).collect::<Vec<_>>()),
        expected["stamp_tax"]
    );
    assert_eq!(
        json!(b.transfer_fee.iter().map(rate).collect::<Vec<_>>()),
        expected["transfer_fee"]
    );
}

#[test]
fn the_delisting_periods_read_as_python_reads_them() {
    let found: Vec<Json> = delisting::periods()
        .iter()
        .map(|p| json!({"id": p.id, "since": iso(p.since), "days": p.days, "source": p.source}))
        .collect();
    assert_eq!(json!(found), common::cases()["delisting"]);
}

#[test]
fn every_decimal_is_the_fraction_of_pythons_decimal() {
    let raw: toml::Table = RULES_TOML.parse().unwrap();
    let floats = raw
        .values()
        .flat_map(|t| t.as_array().unwrap())
        .flat_map(|row| row.as_table().unwrap().values());
    let cases = section("decimals");
    assert_eq!(
        cases.len(),
        floats.filter(|v| v.is_float()).count(),
        "Python and Rust see the same decimals"
    );
    for case in cases {
        let rows = raw[case["table"].as_str().unwrap()].as_array().unwrap();
        let row = rows.iter().find(|r| r["id"].as_str() == case["id"].as_str()).unwrap();
        let expected = Fraction {
            num: case["num"].as_i64().unwrap(),
            den: case["den"].as_i64().unwrap(),
        };
        assert_eq!(exact(&row[case["key"].as_str().unwrap()]), Some(expected), "{case}");
    }
}

#[test]
fn a_book_is_refused_where_python_refuses_it() {
    for case in section("refused") {
        let text = case["text"].as_str().unwrap();
        assert_eq!(
            RuleBook::parse(text).is_err(),
            case["refused"].as_bool().unwrap(),
            "{text}"
        );
    }
}

#[test]
fn the_rule_in_force_is_pythons() {
    for case in section("in_force") {
        let (key, on) = (case["key"].as_str().unwrap(), day(case["day"].as_str().unwrap()));
        let board = || Board::parse(key).unwrap();
        let exchange = || Exchange::parse(key).unwrap();
        let id = match case["table"].as_str().unwrap() {
            "band" => book().band(board(), on).map(|r| &r.id),
            "new_listing" => book().new_listing(board(), on).map(|r| &r.id),
            "lot" => book().lot(board(), on).map(|r| &r.id),
            "stamp_tax" => book().stamp_tax(exchange(), on).map(|r| &r.id),
            _ => book().transfer_fee(exchange(), on).map(|r| &r.id),
        };
        assert_eq!(json!(id), case["id"], "{case}");
    }
}

#[test]
fn the_fee_rules_of_a_span_are_pythons() {
    for case in section("fees_in_force") {
        let (start, end) = (day(case["start"].as_str().unwrap()), day(case["end"].as_str().unwrap()));
        let spans: Vec<Json> = book()
            .fees_in_force(start, end)
            .iter()
            .map(|s| {
                let table = if s.table == FeeTable::StampTax {
                    "stamp_tax"
                } else {
                    "transfer_fee"
                };
                json!({"table": table, "id": s.rule.id, "until": s.until.map(iso)})
            })
            .collect();
        assert_eq!(json!(spans), case["spans"], "{case}");
    }
}

#[test]
fn up_and_down_prices_are_pythons() {
    for case in section("prices") {
        let [pre, bp, tick] = ["pre", "bp", "tick"].map(|k| case[k].as_i64().unwrap());
        assert_eq!(up_price(pre, bp, tick), case["up"].as_i64().unwrap(), "{case}");
        assert_eq!(down_price(pre, bp, tick), case["down"].as_i64().unwrap(), "{case}");
    }
}

#[test]
fn price_limits_and_the_limit_check_are_pythons() {
    for case in section("limits") {
        let int = |k: &str| case[k].as_i64().map(|v| i32::try_from(v).unwrap());
        let bar = Bar {
            board: case["board"].as_str().map(|b| Board::parse(b).unwrap()),
            date: day(case["date"].as_str().unwrap()),
            preclose: int("preclose"),
            is_st: case["is_st"].as_bool(),
            list_date: maybe_day(&case["list_date"]),
            listing_day: int("listing_day"),
        };
        let limit = price_limit(book(), &bar);
        let found = json!({"limit_up": limit.up, "limit_down": limit.down, "limit_rule": limit.rule,
                           "limit_state": limit.state});
        let expected = json!({"limit_up": case["limit_up"], "limit_down": case["limit_down"],
                              "limit_rule": case["limit_rule"], "limit_state": case["limit_state"]});
        assert_eq!(found, expected, "{case}");
        let flagged = check::breaches(&limit, case["high"].as_i64(), case["low"].as_i64());
        assert_eq!(flagged, case["flagged"].as_bool().unwrap(), "{case}");
    }
}

#[test]
fn order_sizes_are_pythons() {
    for case in section("lots") {
        let rule = book()
            .lot
            .iter()
            .find(|l| l.id == case["lot"].as_str().unwrap())
            .unwrap();
        let (qty, position) = (case["qty"].as_f64().unwrap(), case["position"].as_f64().unwrap());
        assert_eq!(
            lots::max_buy(rule, qty as i64),
            case["max_buy"].as_i64().unwrap(),
            "{case}"
        );
        let sell = lots::max_sell(rule, qty, position);
        assert_eq!(sell.to_bits(), case["max_sell"].as_f64().unwrap().to_bits(), "{case}");
    }
}

#[test]
fn trade_fees_are_pythons() {
    for case in section("fees") {
        let exchange = Exchange::parse(case["exchange"].as_str().unwrap()).unwrap();
        let side = if case["side"] == "buy" { Side::Buy } else { Side::Sell };
        let (shares, price) = (case["shares"].as_i64().unwrap(), case["price"].as_i64().unwrap());
        let fees = trade_fees(
            book(),
            exchange,
            day(case["day"].as_str().unwrap()),
            side,
            shares,
            price,
        );
        let found = fees.map(|f| json!({"stamp_tax": f.stamp_tax, "transfer_fee": f.transfer_fee}));
        assert_eq!(json!(found), case["fees"], "{case}");
    }
}

#[test]
fn delisting_periods_are_pythons() {
    for case in section("periods") {
        let days = delisting::period_days(day(case["day"].as_str().unwrap()));
        assert_eq!(days, case["days"].as_i64().unwrap(), "{case}");
    }
}
