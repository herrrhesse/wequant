//! formula trial (wequant/service/formula.py, S4.1): a formula's every line computed on one stock's bars, to compare
//! with TDX bar by bar.

use std::collections::HashMap;

use wq_core::expr::{
    Arg, Ask, EvalError, Expr, Grid, Node, Rankings, evaluate_all, evaluate_periods, vocab::CROSS_SECTIONAL,
};
use wq_core::formula::{CompileError, Compiled, LOT, Term, compile_formula};
use wq_core::panel::{self, Load, Panel};
use wq_store::Matrix;

use super::data::{day_of, epoch_days, names_of, open};
use super::expr::kind;
use super::formula::NESTING_HINT;
use super::homes::home;
use super::known_days::{following, published};
use super::panel::{finite, of_panel};
use crate::Context;
use crate::error::usage;
use crate::models::{ErrorDetail, Period, TdxPrices, TextPosition, Trial, TrialColumn, TrialRequest, TrialRow};
use crate::operations::Answer;

/// The formula's every variable and output on each bar of one stock from start to end, computed from the anchor.
pub fn formula_trial(request: TrialRequest, context: &Context) -> Answer<Trial> {
    let compiled = compiled(&request.text, request.period)?;
    let lines: Vec<(&str, &Expr, bool)> = compiled
        .variables
        .iter()
        .filter_map(|v| match &v.value {
            Term::Tree(expr) => Some((v.name.as_str(), expr, v.output)),
            _ => None,
        })
        .collect();
    let (home, _) = home(context)?;
    let store = open(&home, request.data_version)?;
    let code = [request.code.0.clone()];
    let after = match (request.period, store.calendar().last()) {
        (Period::Week | Period::Month, Some(&last)) => Some(following(last, published(&home)?.as_ref()).0),
        _ => None,
    };
    let load = Load {
        start: request.anchor.map(epoch_days),
        codes: Some(&code),
        after,
        ..Load::default()
    };
    let (rows, open_period) = of_panel(&home, &store, [Some("code"), Some("anchor")], |store| {
        let everyone = Panel::load(store, Load { codes: None, ..load })?;
        shown(&Panel::load(store, load)?, &everyone, &request, &lines)
    })?;
    Ok(Trial {
        data_version: store.id() as i64,
        data_version_name: store.doc().name.clone(),
        name: names_of(&home, &store, &code)?.swap_remove(&code[0]).flatten(),
        code: request.code.0,
        period: request.period,
        columns: lines
            .iter()
            .map(|&(name, expr, output)| TrialColumn {
                name: name.to_string(),
                kind: kind(expr.kind()),
                output,
            })
            .collect(),
        rows,
        open_period: open_period.map(day_of),
    })
}

/// The compiled formula; USAGE located at the text when it does not compile.
fn compiled(text: &str, period: Period) -> Answer<Compiled> {
    compile_formula(text, period.as_str(), None).map_err(|error| {
        let mut detail = ErrorDetail::new(error.code(), error.message(), vec!["text".into()]);
        if let CompileError::Formula(error) = &error {
            detail.position = error.span.as_ref().map(|span| TextPosition {
                line: span.line as i64,
                col: span.col as i64,
                end_line: span.end_line as i64,
                end_col: span.end_col as i64,
                token: error.token.clone(),
            });
            if error.is_too_nested() {
                detail.hint = Some(NESTING_HINT.to_string());
            }
        }
        usage(vec![detail], true)
    })
}

/// expr holds a cross-sectional operator.
fn ranks(expr: &Expr) -> bool {
    let Node::Op { name, args, .. } = expr.node() else {
        return false;
    };
    CROSS_SECTIONAL.contains(name) || args.iter().any(|arg| matches!(arg, Arg::Expr(expr) if ranks(expr)))
}

/// The lines' values on every day of panel, one stock's; what a line ranks is ranked among every stock the data has.
fn on_days<'p>(
    lines: &[(&str, &Expr)],
    panel: &'p Panel,
    everyone: &Panel,
) -> Result<Vec<(String, Grid<'p>)>, EvalError> {
    let days: Vec<usize> = (0..panel.dates().len()).collect();
    let ranking = lines.iter().filter(|(_, expr)| ranks(expr)).map(|&(_, expr)| Ask {
        expr,
        rows: &days,
        verdicts: false,
    });
    let ranking: Vec<Ask> = ranking.collect();
    if ranking.is_empty() {
        return evaluate_all(lines, panel, &HashMap::new());
    }
    let col = everyone
        .codes()
        .binary_search(&panel.codes()[0])
        .expect("one of every stock");
    let ranked = Rankings::of(&ranking, everyone, &|_| true)?;
    evaluate_all(lines, panel, &ranked.seed(col..col + 1))
}

/// The bars a formula reads, a day each or a week or month, of the panel's one stock.
struct Bars<'a> {
    /// The day each bar ends on.
    dates: &'a [i32],
    /// The day each starts on.
    starts: Vec<i32>,
    traded: Vec<bool>,
    /// Back-adjusted open, high, low and close.
    adjusted: [&'a Matrix<f64>; 4],
    volume: &'a Matrix<f64>,
    raw_close: &'a Matrix<f64>,
    /// Each line's name and values.
    lines: Vec<(String, Grid<'a>)>,
}

const PRICES: [&str; 4] = ["open", "high", "low", "close"];

/// The request's bars of the panel's one stock, and the panel's last day when its week or month has not ended.
fn shown(
    panel: &Panel,
    everyone: &Panel,
    request: &TrialRequest,
    lines: &[(&str, &Expr, bool)],
) -> Result<(Vec<TrialRow>, Option<i32>), EvalError> {
    let exprs: Vec<(&str, &Expr)> = lines.iter().map(|&(name, expr, _)| (name, expr)).collect();
    let period = match request.period {
        Period::Day => {
            let [open, high, low, close] = PRICES.map(|price| panel.adjusted(price));
            let bars = Bars {
                dates: panel.dates(),
                starts: panel.dates().to_vec(),
                traded: panel.traded()?.column(0).to_vec(),
                adjusted: [open?, high?, low?, close?],
                volume: panel.raw("volume")?,
                raw_close: panel.raw("close")?,
                lines: on_days(&exprs, panel, everyone)?,
            };
            return Ok((bars.rows(panel, request)?, None));
        }
        Period::Week => panel::Period::Week,
        Period::Month => panel::Period::Month,
    };
    let view = panel.periods(period);
    let [open, high, low, close] = PRICES.map(|price| view.adjusted(price));
    let bars = Bars {
        dates: view.dates(),
        starts: view.first_rows().iter().map(|&row| panel.dates()[row]).collect(),
        traded: view.traded()?.column(0).to_vec(),
        adjusted: [open?, high?, low?, close?],
        volume: view.raw("volume")?,
        raw_close: view.raw("close")?,
        lines: evaluate_periods(&exprs, &view)?,
    };
    let last = panel.dates().last().copied();
    let ended = view.dates().last().copied() == last || request.end.is_some();
    Ok((bars.rows(panel, request)?, last.filter(|_| !ended)))
}

impl Bars<'_> {
    /// The bars the stock has from start to end, the last max_bars of them.
    fn rows(&self, panel: &Panel, request: &TrialRequest) -> Result<Vec<TrialRow>, EvalError> {
        let (start, end) = (request.start.map(epoch_days), request.end.map(epoch_days));
        let within = |day: i32| start.is_none_or(|start| start <= day) && end.is_none_or(|end| day <= end);
        let picked: Vec<usize> = (0..self.dates.len())
            .filter(|&bar| self.traded[bar] && within(self.dates[bar]))
            .collect();
        let first = picked.len().saturating_sub(request.max_bars as usize);
        let base = panel.factor()?.get(panel.dates().len() - 1, 0);
        Ok(picked[first..].iter().map(|&bar| self.row(bar, base)).collect())
    }

    fn row(&self, bar: usize, base: f64) -> TrialRow {
        let [open, high, low, close] = self.adjusted.map(|price| price.get(bar, 0));
        TrialRow {
            date: day_of(self.dates[bar]),
            start: day_of(self.starts[bar]),
            open: finite(open),
            high: finite(high),
            low: finite(low),
            close: finite(close),
            volume: finite(self.volume.get(bar, 0) / LOT),
            raw_close: finite(self.raw_close.get(bar, 0)),
            tdx: TdxPrices {
                open: finite(open / base),
                high: finite(high / base),
                low: finite(low / base),
                close: finite(close / base),
            },
            values: self
                .lines
                .iter()
                .map(|(name, grid)| (name.clone(), finite(grid.view()[[bar, 0]])))
                .collect(),
        }
    }
}
