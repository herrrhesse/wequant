//! What a strategy's decisions relied on that the data do not vouch for (wequant/backtest/warnings.py's part that needs
//! no holdings).

use std::collections::BTreeSet;

use wq_store::date::iso;

use crate::expr::vocab::stored_as;
use crate::expr::{ExprError, Value, fields};
use crate::panel::{Panel, PanelError};
use crate::record::MarketDay;
use crate::strategy::choose::Choice;
use crate::strategy::compile::Roots;
use crate::strategy::market::{MarketCondition, Unknown};
use crate::strategy::section::Section;
use crate::strategy::select::SelectError;
use crate::strategy::strategy::Strategy;
use crate::strategy::summary::index_name;
use crate::warning::Warning;

/// Each warning that applies to the decisions of section, whose rows are panel's. The App works out the price limits
/// itself, so limits_unchecked never applies.
pub fn decision_warnings(
    strategy: &Strategy,
    panel: &Panel,
    section: &Section,
    choices: &[Choice],
) -> Result<Vec<Warning>, SelectError> {
    let read = read_fields(strategy)?;
    let reads = |field: &str| read.contains(field);
    let mut found = Vec::new();
    if reads("st") || reads("st_known") {
        found.extend(st_unknown(panel, section)?);
    }
    if reads("turn") {
        found.extend(turnover_unknown(panel, section)?);
    }
    // where nothing may be bought, the market condition is why, not the stocks
    let mut open = choices.iter().filter(|choice| !choice.sells_only).peekable();
    if open.peek().is_some() && !open.any(|choice| choice.target.contains(&true)) {
        found.push(Warning {
            code: "no_picks",
            text: "no decision day selected a stock".into(),
            params: vec![],
        });
    }
    if reads("delisting") && !panel.named().contains(&true) {
        found.push(Warning {
            code: "delisting_unknown",
            text: "the data names no stock, so no delisting period can be told and none is left out".into(),
            params: vec![],
        });
    }
    found.extend(index_uncovered(&read, panel, section)?);
    found.extend(list_days_approximate(panel, section));
    found.extend(max_weight_cash(choices));
    Ok(found)
}

/// The days a market condition was looked at and had no value, by what it lacked, and one that let nothing be bought on
/// any of the decision days of choices. dates are those of the days' rows.
pub fn market_warnings(
    market: &MarketCondition,
    days: &[MarketDay],
    choices: &[Choice],
    dates: &[i32],
) -> Vec<Warning> {
    let of_index = || {
        let text = |text: &str| Value::Str(text.into());
        [
            ("index".to_string(), text(market.index)),
            ("name".into(), text(index_name(market.index))),
        ]
    };
    let looked: Vec<&MarketDay> = days.iter().filter(|day| day.looked).collect();
    let lacking = |why: Unknown| {
        let of = |day: &&&MarketDay| day.reason.as_deref() == Some(why.name());
        let rows: Vec<usize> = looked.iter().filter(of).map(|day| day.row).collect();
        let (first, last) = (iso(dates[*rows.first()?]), iso(dates[*rows.last()?]));
        let (code, what) = match why {
            Unknown::NoBar => ("market_no_bar", "the index has no bar"),
            Unknown::TooFewBars => (
                "market_too_few_bars",
                "the formula looks back further than the index has bars",
            ),
            Unknown::NoValue => ("market_no_value", "the formula has no value"),
        };
        Some(Warning {
            code,
            text: format!(
                "the market condition on {} is unknown on {} of the days looked at, {first} to {last}: {what}; \
                 nothing is bought then",
                market.index,
                rows.len()
            ),
            params: of_index()
                .into_iter()
                .chain([
                    ("days".into(), Value::Int(rows.len() as i64)),
                    ("first".into(), Value::Str(first)),
                    ("last".into(), Value::Str(last)),
                ])
                .collect(),
        })
    };
    let mut found: Vec<Warning> = Unknown::ALL.into_iter().filter_map(lacking).collect();
    if !choices.is_empty() && choices.iter().all(|choice| choice.sells_only) {
        found.push(Warning {
            code: "market_never_met",
            text: format!("the market condition on {} was met on no decision day", market.index),
            params: of_index()
                .into_iter()
                .chain([("days".into(), Value::Int(choices.len() as i64))])
                .collect(),
        });
    }
    found
}

/// The fields any of the strategy's expressions reads.
fn read_fields(strategy: &Strategy) -> Result<BTreeSet<String>, ExprError> {
    let roots = Roots::of(strategy)?;
    Ok(roots.all().into_iter().flat_map(|(_, expr)| fields(expr)).collect())
}

/// The share of the universe's cells whose ST state is known, when it is not all of them.
fn st_unknown(panel: &Panel, section: &Section) -> Result<Option<Warning>, PanelError> {
    let (known, universe) = (panel.st_known()?, &section.steps[0].1);
    let cells = universe.indexed_iter().filter(|&(_, &verdict)| verdict == 1);
    let (mut all, mut told) = (0usize, 0usize);
    for ((i, col), _) in cells {
        all += 1;
        told += usize::from(known.get(section.rows[i], col));
    }
    if told == all {
        return Ok(None);
    }
    let share = told as f64 / all as f64;
    Ok(Some(Warning {
        code: "st_unknown",
        text: format!(
            "ST state known on {:.1}% of the universe cells on decision days; unknown reads as not ST",
            share * 100.0
        ),
        params: vec![("known_share".into(), Value::Float(share))],
    }))
}

/// The share of the stocks trading on decision days whose turnover rate is known, when it is not all of them.
fn turnover_unknown(panel: &Panel, section: &Section) -> Result<Option<Warning>, PanelError> {
    let (turn, traded) = (panel.raw("turn")?, panel.traded()?);
    let (mut all, mut told) = (0usize, 0usize);
    for &row in &section.rows {
        for col in (0..turn.cols()).filter(|&col| traded.get(row, col)) {
            all += 1;
            told += usize::from(!turn.get(row, col).is_nan());
        }
    }
    if told == all {
        return Ok(None);
    }
    let share = told as f64 / all as f64;
    Ok(Some(Warning {
        code: "turnover_unknown",
        text: format!(
            "the turnover rate is known on {:.1}% of the bars of decision days; no condition on an unknown one is met",
            share * 100.0
        ),
        params: vec![("known_share".into(), Value::Float(share))],
    }))
}

/// Each index read whose stored members do not reach some decision day: index, days and first, then index_2 and so on.
fn index_uncovered(read: &BTreeSet<String>, panel: &Panel, section: &Section) -> Result<Option<Warning>, PanelError> {
    let (mut texts, mut params) = (Vec::new(), Vec::new());
    for index in read.iter().filter_map(|field| field.strip_prefix("member@")) {
        let member = panel.member(stored_as(index))?;
        let outside = |&&row: &&usize| (0..member.cols()).all(|col| member.get(row, col) == -1);
        let days = section.rows.iter().filter(outside).count();
        if days == 0 {
            continue;
        }
        let first = panel.index_span(stored_as(index))?.map(|(first, _)| iso(first));
        let span = first
            .as_ref()
            .map_or(", which is empty".into(), |first| format!(" from {first}"));
        texts.push(format!(
            "member@{index}: {days} decision days outside its index_members span{span}"
        ));
        let nth = match texts.len() {
            1 => String::new(),
            n => format!("_{n}"),
        };
        params.push((format!("index{nth}"), Value::Str(index.into())));
        params.push((format!("days{nth}"), Value::Int(days as i64)));
        params.push((format!("first{nth}"), first.map_or(Value::Null, Value::Str)));
    }
    Ok((!texts.is_empty()).then(|| Warning {
        code: "index_uncovered",
        text: texts.join("; "),
        params,
    }))
}

/// The stocks min_list_days left out whose days since listing are only a lower bound.
fn list_days_approximate(panel: &Panel, section: &Section) -> Option<Warning> {
    let (_, verdict) = section.steps.iter().find(|(name, _)| name == "min_list_days")?;
    let bound = panel.list_days_bound();
    let left = |col: usize| verdict.column(col).iter().filter(|&&verdict| verdict == 0).count();
    let left: Vec<usize> = (0..bound.len()).filter(|&col| bound[col]).map(left).collect();
    let (codes, cells) = (left.iter().filter(|&&n| n > 0).count(), left.iter().sum::<usize>());
    (cells > 0).then(|| Warning {
        code: "list_days_approximate",
        text: format!(
            "list_days is a lower bound for {codes} codes whose listing day is unknown or before the calendar, which \
             min_list_days left out of {cells} decision-day cells"
        ),
        params: vec![
            ("codes_at_calendar_start".into(), Value::Int(codes as i64)),
            ("cells".into(), Value::Int(cells as i64)),
        ],
    })
}

/// The days max_weight left cash no target could take, and how much on average.
fn max_weight_cash(choices: &[Choice]) -> Option<Warning> {
    let kept: Vec<f64> = choices
        .iter()
        .map(|choice| choice.cash)
        .filter(|&cash| cash > 0.0)
        .collect();
    if kept.is_empty() {
        return None;
    }
    let (days, share) = (kept.len(), kept.iter().sum::<f64>() / kept.len() as f64);
    Some(Warning {
        code: "max_weight_cash",
        text: format!(
            "{days} decision days kept {:.1}% of equity in cash on average: max_weight capped every target",
            share * 100.0
        ),
        params: vec![
            ("days".into(), Value::Int(days as i64)),
            ("mean_share".into(), Value::Float(share)),
        ],
    })
}
