//! The derivations' rules, one per test, on ten trading days of June 2024 (main board: a 10% band, five free days for
//! a new listing). Every expectation is worked out by hand from the rule it states.

use wq_rules::Board;
use wq_store::Matrix;
use wq_store::date::days_from_civil;
use wq_store::fields::{FREE, LIMITED, MISSING, NA_I32, NO_BAR, NOT_LISTED, SUSPENDED, TRADED, UNKNOWN};

use super::{Inputs, Listed, derive};

const ROWS: usize = 10;

/// Monday 2024-06-03 to Friday 2024-06-14, weekdays.
fn calendar() -> Vec<i32> {
    let monday = days_from_civil(2024, 6, 3);
    let days: Vec<i32> = (0..14)
        .map(|k| monday + k)
        .filter(|d| (d + 3).rem_euclid(7) < 5)
        .collect();
    assert_eq!(days.len(), ROWS);
    days
}

/// cols main-board SZ codes with data on every day and a listing long before, no bars and no daily_status rows yet.
fn market(cols: usize) -> Inputs {
    let calendar = calendar();
    let listed = Listed {
        exchange: "SZ".into(),
        board: Some(Board::Main),
        first_date: calendar[0],
        last_date: calendar[ROWS - 1],
        list_date: Some(days_from_civil(2010, 1, 4)),
        delist_date: None,
        name: Some("平安银行".into()),
    };
    let na = Matrix::filled(ROWS, cols, NA_I32);
    Inputs {
        calendar,
        securities: vec![Some(listed); cols],
        close: na.clone(),
        high: na.clone(),
        low: na.clone(),
        preclose: na,
        tradestatus: Matrix::filled(ROWS, cols, -1),
        st: Matrix::filled(ROWS, cols, -1),
        dropped: Vec::new(),
        voided: Vec::new(),
        overrides: vec![None; cols],
    }
}

/// A bar at 10.00 元 after a 10.00 元 close, ranging 9.50 to 10.50: inside its 9.00 to 11.00 limits.
fn bar(inputs: &mut Inputs, row: usize, col: usize) {
    inputs.close.set(row, col, 10_000);
    inputs.preclose.set(row, col, 10_000);
    inputs.high.set(row, col, 10_500);
    inputs.low.set(row, col, 9_500);
}

fn listed(inputs: &mut Inputs, col: usize) -> &mut Listed {
    inputs.securities[col].as_mut().unwrap()
}

#[test]
fn a_bar_reads_as_traded_even_when_daily_status_says_suspended() {
    let mut inputs = market(1);
    bar(&mut inputs, 2, 0);
    inputs.tradestatus.set(2, 0, 0);
    assert_eq!(derive(&inputs).status.get(2, 0), TRADED);
}

#[test]
fn a_dropped_bar_reads_as_missing_where_the_span_alone_says_suspended() {
    let mut inputs = market(1);
    inputs.dropped.push((4, 0));
    let status = derive(&inputs).status;
    assert_eq!((status.get(4, 0), status.get(5, 0)), (MISSING, SUSPENDED));
}

#[test]
fn daily_status_suspended_outranks_a_dropped_bar() {
    let mut inputs = market(1);
    inputs.dropped.push((4, 0));
    inputs.tradestatus.set(4, 0, 0);
    assert_eq!(derive(&inputs).status.get(4, 0), SUSPENDED);
}

#[test]
fn a_reported_trading_day_without_a_bar_is_missing() {
    let mut inputs = market(1);
    inputs.tradestatus.set(3, 0, 1);
    assert_eq!(derive(&inputs).status.get(3, 0), MISSING);
}

#[test]
fn a_day_outside_the_data_span_is_not_listed() {
    let mut inputs = market(1);
    listed(&mut inputs, 0).first_date = inputs.calendar[3];
    listed(&mut inputs, 0).last_date = inputs.calendar[6];
    let status = derive(&inputs).status;
    let column: Vec<i8> = status.column(0).to_vec();
    let s = SUSPENDED;
    assert_eq!(
        column,
        [
            NOT_LISTED, NOT_LISTED, NOT_LISTED, s, s, s, s, NOT_LISTED, NOT_LISTED, NOT_LISTED
        ]
    );
}

#[test]
fn list_days_count_every_trading_day_from_the_listing_day_suspensions_included() {
    let mut inputs = market(1);
    listed(&mut inputs, 0).list_date = Some(inputs.calendar[2]);
    bar(&mut inputs, 2, 0); // traded on the listing day, suspended after it
    let derived = derive(&inputs);
    assert_eq!(derived.list_days.column(0), [0, 0, 1, 2, 3, 4, 5, 6, 7, 8]);
    assert!(!derived.list_days_bound[0]);
}

#[test]
fn an_unknown_list_date_counts_from_first_date_as_a_lower_bound() {
    let mut inputs = market(1);
    listed(&mut inputs, 0).list_date = None;
    listed(&mut inputs, 0).first_date = inputs.calendar[3];
    let derived = derive(&inputs);
    assert_eq!(derived.list_days.column(0), [0, 0, 0, 1, 2, 3, 4, 5, 6, 7]);
    assert!(derived.list_days_bound[0]);
}

#[test]
fn a_delisting_period_numbers_the_last_bars_and_suspended_days_do_not_count() {
    let mut inputs = market(1);
    listed(&mut inputs, 0).name = Some("退市股票".into());
    listed(&mut inputs, 0).delist_date = Some(days_from_civil(2024, 6, 20));
    for row in (0..ROWS).filter(|&r| r != 8) {
        bar(&mut inputs, row, 0);
    }
    // the last bar, 2024-06-14, falls under the 2020 rules: 15 days, so all nine bars are in the period
    let derived = derive(&inputs);
    assert_eq!(derived.delisting.column(0), [7, 8, 9, 10, 11, 12, 13, 14, 0, 15]);
    assert_eq!(derived.delisting_days, [15]);
}

#[test]
fn a_delisting_period_needs_both_a_tui_name_and_a_delist_date() {
    let mut inputs = market(2);
    listed(&mut inputs, 0).name = Some("退市股票".into());
    listed(&mut inputs, 1).delist_date = Some(days_from_civil(2024, 6, 20));
    for row in 0..ROWS {
        bar(&mut inputs, row, 0);
        bar(&mut inputs, row, 1);
    }
    let derived = derive(&inputs);
    assert!(derived.delisting.data().iter().all(|&d| d == 0));
    assert_eq!(derived.delisting_days, [0, 0]);
}

#[test]
fn a_recorded_breach_is_found_before_its_void_and_voids_its_own_day() {
    let mut inputs = market(1);
    bar(&mut inputs, 3, 0);
    inputs.high.set(3, 0, 11_010); // above the 11.00 元 upper limit
    inputs.voided.push((3, 0)); // the check recorded it
    let derived = derive(&inputs);
    assert_eq!(derived.breaches.iter().map(|b| b.cell).collect::<Vec<_>>(), [(3, 0)]);
    let limits = (
        derived.limit_state.get(3, 0),
        derived.limit_up.get(3, 0),
        derived.limit_down.get(3, 0),
    );
    assert_eq!(limits, (UNKNOWN, NA_I32, NA_I32));
}

#[test]
fn a_void_on_a_bar_inside_its_limits_voids_it_without_a_breach() {
    let mut inputs = market(1);
    bar(&mut inputs, 3, 0);
    bar(&mut inputs, 4, 0);
    inputs.voided.push((3, 0));
    let derived = derive(&inputs);
    assert!(derived.breaches.is_empty());
    assert_eq!(derived.limit_state.get(3, 0), UNKNOWN);
    let next = (
        derived.limit_state.get(4, 0),
        derived.limit_up.get(4, 0),
        derived.limit_down.get(4, 0),
    );
    assert_eq!(next, (LIMITED, 11_000, 9_000));
}

#[test]
fn new_listing_days_count_from_first_date_unless_it_is_the_exchanges_earliest() {
    let mut inputs = market(2);
    listed(&mut inputs, 1).first_date = inputs.calendar[1]; // later than column 0's: its first bar is listing day 1
    bar(&mut inputs, 1, 0);
    bar(&mut inputs, 1, 1);
    let derived = derive(&inputs);
    assert_eq!(derived.limit_state.get(1, 0), LIMITED);
    assert_eq!(derived.limit_state.get(1, 1), FREE); // ipo-main-2023: five free days, whatever list_date says
}

#[test]
fn a_cell_without_a_bar_has_no_limits() {
    let inputs = market(1);
    let derived = derive(&inputs);
    let limits = (
        derived.limit_state.get(0, 0),
        derived.limit_up.get(0, 0),
        derived.limit_down.get(0, 0),
    );
    assert_eq!(limits, (NO_BAR, NA_I32, NA_I32));
}
