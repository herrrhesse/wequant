//! Weeks and months in a decision (S4.8): which one a weekly or monthly value came from, and the warning when the
//! data's last day leaves one open.

use wq_core::expr::{Expr, periods};
use wq_core::panel::{Panel, PanelError, Period, period_ends};
use wq_core::strategy::Strategy;
use wq_store::date::iso;

use crate::library::warning;
use crate::models::{LongPeriod, PeriodValue, Warning};
use crate::ops::data::day_of;
use crate::types::Param;

fn known(period: &str) -> (Period, LongPeriod) {
    match period {
        "week" => (Period::Week, LongPeriod::Week),
        _ => (Period::Month, LongPeriod::Month),
    }
}

/// The periods the strategy reads bars of.
pub fn read_by(strategy: &Strategy) -> Vec<&'static str> {
    let conditions = strategy.steps().into_iter().filter_map(|step| step.expr);
    let factors = strategy.ranking().into_iter().map(|factor| &factor.expr.expr);
    let formula = strategy.formula.iter().map(|formula| &formula.expr);
    let all = conditions
        .chain(factors)
        .chain(formula)
        .chain([&strategy.universe.expr])
        .chain(strategy.market().map(|market| &market.expr.expr));
    let found: Vec<&str> = all.flat_map(periods).collect();
    ["week", "month"]
        .into_iter()
        .filter(|period| found.contains(period))
        .collect()
}

/// The week or month each period of expr reads on the panel's last day: the last that has ended.
pub fn period_values(expr: &Expr, panel: &Panel) -> Vec<PeriodValue> {
    let read = periods(expr).into_iter().map(known);
    let value = |(period, name)| PeriodValue {
        period: name,
        end: panel.periods(period).dates().last().copied().map(day_of),
    };
    read.map(value).collect()
}

/// The same for the panel's one stock: the last that has ended and the stock traded in.
pub fn stock_period_values(expr: &Expr, stock: &Panel) -> Result<Vec<PeriodValue>, PanelError> {
    let mut found = Vec::new();
    for (period, name) in periods(expr).into_iter().map(known) {
        let view = stock.periods(period);
        let bar = view.sources()?.column(0).last().copied().unwrap_or(-1);
        let end = usize::try_from(bar).ok().map(|bar| day_of(view.dates()[bar]));
        found.push(PeriodValue { period: name, end });
    }
    Ok(found)
}

/// week_open and month_open on the panel's last day: the trading day after it is only estimated, as next, which falls
/// in the same period; its bars wait, so the values are the period's before.
pub fn left_open(strategy: &Strategy, panel: &Panel, next: i32) -> Vec<Warning> {
    let day = iso(*panel.dates().last().expect("a panel has a day"));
    let open = |&name: &&'static str| {
        let ends = period_ends(panel.dates(), known(name).0, Some(next));
        !ends.last().copied().unwrap_or(true)
    };
    let said = |name: &'static str| {
        let end = panel.periods(known(name).0).dates().last().copied().map(iso);
        let text = format!(
            "{day} is the store's last day and whether the next trading day starts a new {name} is unknown: the \
             {name}ly values are those of the {name} ended {}",
            end.as_deref().unwrap_or("None")
        );
        let mut found = warning(&format!("{name}_open"), text, [("day", Param::Str(day.clone()))]);
        found.params.insert("end".into(), end.map(Param::Str));
        found
    };
    read_by(strategy).into_iter().filter(open).map(said).collect()
}
