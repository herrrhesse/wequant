//! The market condition: a condition on an index's own bars that has to be met for a strategy to buy, and may have it
//! sell everything while it is not.

use std::collections::HashMap;

use crate::expr::vocab::{CROSS_SECTIONAL, INDEXES, of_index_bars};
use crate::expr::{Arg, Expr, Node, Value, evaluate, lookback};
use crate::formula::names::FIELD_NAMES;
use crate::panel::Panel;
use crate::strategy::checks::{choice, condition};
use crate::strategy::errors::SpecError;
use crate::strategy::form::{Described, Fields, Read, Sourced, read_bool, read_expr, read_str, text};
use crate::strategy::select::SelectError;

/// What a strategy does while its condition is not met: it buys nothing on a decision day, or it does that and sells
/// all it holds too, looking at every close.
pub const NO_BUYS: &str = "no_buys";
pub const SELL_ALL: &str = "sell_all";
pub const OTHERWISE: &[&str] = &[NO_BUYS, SELL_ALL];

/// A condition on an index at a day's close; a disabled one is kept but not applied.
#[derive(Clone, Debug, PartialEq)]
pub struct MarketCondition {
    /// One of INDEXES.
    pub index: &'static str,
    /// On the index's bars: points, unadjusted.
    pub expr: Sourced,
    /// One of OTHERWISE.
    pub otherwise: &'static str,
    pub enabled: bool,
}

/// What a market condition says at a close. One without a value is neither met nor not met: it lets nothing be bought,
/// and nothing is sold because of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Met,
    NotMet,
    Unknown(Unknown),
}

/// Why it has no value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unknown {
    /// The index has no bar that day.
    NoBar,
    /// The formula looks back further than the index has bars.
    TooFewBars,
    /// It has bars enough and still no value, as a division by 0 has none.
    NoValue,
}

impl Verdict {
    /// None without a value.
    pub fn holds(self) -> Option<bool> {
        match self {
            Verdict::Met => Some(true),
            Verdict::NotMet => Some(false),
            Verdict::Unknown(_) => None,
        }
    }

    pub fn unknown(self) -> Option<Unknown> {
        match self {
            Verdict::Unknown(why) => Some(why),
            _ => None,
        }
    }
}

impl Unknown {
    pub const ALL: [Unknown; 3] = [Unknown::NoBar, Unknown::TooFewBars, Unknown::NoValue];

    pub fn name(self) -> &'static str {
        match self {
            Unknown::NoBar => "no_bar",
            Unknown::TooFewBars => "too_few_bars",
            Unknown::NoValue => "no_value",
        }
    }
}

impl MarketCondition {
    pub fn form(&self) -> Value {
        Fields::default()
            .put("index", text(self.index))
            .put("expr", self.expr.form())
            .unless(self.otherwise == NO_BUYS, "otherwise", || text(self.otherwise))
            .unless(self.enabled, "enabled", || Value::Bool(self.enabled))
            .done()
    }

    pub fn sells(&self) -> bool {
        self.otherwise == SELL_ALL
    }

    /// What it says at the close of each of panel's days; no_index_bars when the data has none of its index then.
    pub fn verdicts(&self, panel: &Panel) -> Result<Vec<Verdict>, SelectError> {
        let Some(index) = panel.of_index(self.index)? else {
            let message = format!("the data has no daily bars of the index {}", self.index);
            return Err(SpecError::new("no_index_bars", vec!["market".into(), "index".into()], message).into());
        };
        let (expr, bars) = (&self.expr.expr, index.traded()?);
        let (values, reach) = (evaluate(expr, &index, &HashMap::new())?, lookback(expr));
        let (mut before, mut valued) = (0, false);
        let verdict = |row| {
            if !bars.get(row, 0) {
                return Verdict::Unknown(Unknown::NoBar);
            }
            before += 1;
            let value = values.view()[(row, 0)];
            if !value.is_nan() {
                valued = true;
                return if value > 0.0 { Verdict::Met } else { Verdict::NotMet };
            }
            let too_few = reach.map_or(!valued, |reach| before <= reach);
            Verdict::Unknown(if too_few { Unknown::TooFewBars } else { Unknown::NoValue })
        };
        Ok((0..index.dates().len()).map(verdict).collect())
    }
}

/// expr, which reads nothing that only a stock has.
fn on_index(sourced: Sourced) -> Read<Sourced> {
    let Some(name) = stocks_alone(&sourced.expr) else {
        return Ok(sourced);
    };
    let message = format!("{name} is of stocks: an index has only its own bars");
    Err(SpecError::here("not_on_index", message).into())
}

/// The first thing expr reads or does that an index has not, as a formula writes it.
fn stocks_alone(expr: &Expr) -> Option<String> {
    match expr.node() {
        Node::Codes(_) => Some("CODES".into()),
        Node::Field { name, .. } if of_index_bars(name) => None,
        Node::Field { name, .. } => Some(written(name)),
        Node::Op { name, .. } if CROSS_SECTIONAL.contains(name) => Some((*name).into()),
        Node::Op { args, .. } => args.iter().find_map(|arg| match arg {
            Arg::Expr(child) => stocks_alone(child),
            _ => None,
        }),
    }
}

/// A field as a formula writes it: HSL for turn, BOARD for board@main.
fn written(field: &str) -> String {
    let family = field.split('@').next().unwrap_or(field);
    let named = FIELD_NAMES.iter().find(|(_, reads)| reads.field() == Some(field));
    named.map_or_else(|| family.to_uppercase(), |(name, _)| (*name).into())
}

#[derive(Default)]
pub(crate) struct MarketForm {
    index: Option<&'static str>,
    expr: Option<Sourced>,
    otherwise: Option<&'static str>,
    enabled: Option<bool>,
}

impl Described for MarketCondition {
    const NAME: &'static str = "MarketCondition";
    const FIELDS: &'static [(&'static str, bool)] = &[
        ("index", true),
        ("expr", true),
        ("otherwise", false),
        ("enabled", false),
    ];
    type Partial = MarketForm;

    fn read(p: &mut MarketForm, field: &str, value: &Value) -> Read<()> {
        match field {
            "index" => p.index = Some(choice(INDEXES, &read_str(value)?)?),
            "expr" => p.expr = Some(on_index(condition(read_expr(value)?)?)?),
            "otherwise" => p.otherwise = Some(choice(OTHERWISE, &read_str(value)?)?),
            _ => p.enabled = Some(read_bool(value)?),
        }
        Ok(())
    }

    fn build(p: MarketForm) -> Read<MarketCondition> {
        Ok(MarketCondition {
            index: p.index.expect("a required field"),
            expr: p.expr.expect("a required field"),
            otherwise: p.otherwise.unwrap_or(NO_BUYS),
            enabled: p.enabled.unwrap_or(true),
        })
    }
}
