//! The numbers of a backtest that a sweep varies, each known by its place in the request.

use wq_core::expr::Value;
use wq_core::formula::with_number;
use wq_core::strategy::{Number, Strategy};

use crate::Context;
use crate::models::{StrategyNumber, StrategyNumbers, StrategyRequest, Varied};
use crate::operations::Answer;
use crate::ops::homes::home;
use crate::ops::strategies::{library, resolve};
use crate::types::Loc;

/// Where the numbers are that can be varied; # is any index.
const NUMBERS: [&[&str]; 18] = [
    &["strategy", "top_n"],
    &["strategy", "backups"],
    &["strategy", "every"],
    &["strategy", "band"],
    &["strategy", "hold_rank"],
    &["strategy", "max_weight"],
    &["strategy", "pool", "min_list_days"],
    &["strategy", "factors", "#", "weight"],
    &["strategy", "sell", "stop_loss"],
    &["strategy", "sell", "take_profit"],
    &["strategy", "sell", "trailing_stop"],
    &["strategy", "sell", "max_hold_days"],
    &["strategy", "sell", "min_hold_days"],
    &["strategy", "sell", "cooldown_days"],
    &["execution", "slippage_bps"],
    &["execution", "commission_rate"],
    &["execution", "min_commission"],
    &["execution", "failure_recovery"],
];
/// Every whole number below it is a float of its own.
const WHOLE: f64 = 9_007_199_254_740_992.0;

/// The numbers that can be varied in the expressions of a strategy.
pub fn strategy_numbers(request: StrategyRequest, context: &Context) -> Answer<StrategyNumbers> {
    let (home, _) = home(context)?;
    let (strategy, _) = resolve(&request, &library(&home))?;
    let number = |number: Number| StrategyNumber {
        at: place(&number),
        value: number.written.value,
        before: number.written.before,
        written: number.written.text,
        after: number.written.after,
        whole: number.is_whole,
        fixed: number.is_fixed,
    };
    Ok(StrategyNumbers {
        numbers: strategy.numbers().into_iter().map(number).collect(),
    })
}

fn place(number: &Number) -> Vec<Loc> {
    let within = number.at.iter().map(Loc::from);
    [Loc::from("strategy")].into_iter().chain(within).collect()
}

/// The places and values of the numbers in a backtest's expressions, and the form that has its other numbers.
pub struct Numbers<'f> {
    form: &'f Value,
    expressions: Vec<(Vec<Loc>, f64)>,
}

impl Numbers<'_> {
    pub fn of<'f>(form: &'f Value, strategy: &Strategy) -> Numbers<'f> {
        let expressions = strategy.numbers();
        Numbers {
            form,
            expressions: expressions
                .iter()
                .map(|number| (place(number), number.written.value))
                .collect(),
        }
    }

    /// What keeps the number at a place from being varied: the field of varied at fault, a code and a message.
    pub fn fault(&self, varied: &Varied) -> Option<(Vec<Loc>, &'static str, String)> {
        let fault = |field: &str, code, message: String| Some((vec![field.into()], code, message));
        if is_plain(self.form, &varied.at) {
            return None;
        }
        let number = self.expressions.iter().find(|(at, _)| *at == varied.at);
        let is_in_text = matches!(varied.at.as_slice(), [.., Loc::Key(text), Loc::Index(_)] if text == "text");
        match (number, varied.now) {
            (Some((_, value)), Some(now)) if *value != now => fault(
                "now",
                "number_changed",
                format!("the number there is {value}, not {now}"),
            ),
            (None, Some(_)) if is_in_text => fault("now", "number_changed", "no number is there".into()),
            (None, _) => fault("at", "cannot_vary", "no number that can be varied is there".into()),
            (Some(_), None) if is_in_text => fault("now", "missing_key", "what the number is now is missing".into()),
            _ => {
                let k = varied.values.iter().position(Option::is_none)?;
                let message = "a number of an expression cannot be left out".into();
                Some((vec!["values".into(), k.into()], "wrong_type", message))
            }
        }
    }
}

/// Whether at is the place of one of NUMBERS in form, a backtest's.
fn is_plain(form: &Value, at: &[Loc]) -> bool {
    let is = |(step, name): (&Loc, &&str)| match step {
        Loc::Key(key) => key == name,
        Loc::Index(_) => *name == "#",
    };
    let fits = |place: &&[&str]| place.len() == at.len() && at.iter().zip(*place).all(is);
    let item = at.iter().rposition(|step| matches!(step, Loc::Index(_)));
    NUMBERS.iter().any(fits) && item.is_none_or(|last| find(form, &at[..=last]).is_some())
}

fn find<'f>(form: &'f Value, at: &[Loc]) -> Option<&'f Value> {
    at.iter().try_fold(form, |form, step| match (form, step) {
        (Value::Dict(_), Loc::Key(key)) => form.get(key),
        (Value::List(items), Loc::Index(i)) => items.get(usize::try_from(*i).ok()?),
        _ => None,
    })
}

/// Puts value at a place that varies in form, whatever is left out there.
pub fn put(form: &mut Value, at: &[Loc], value: Option<f64>) {
    let mut place = form;
    for step in at {
        place = match (place, step) {
            (Value::Dict(fields), Loc::Key(key)) => {
                let known = fields.iter().position(|(name, _)| name == key);
                let k = known.unwrap_or_else(|| {
                    fields.push((key.clone(), Value::Dict(Vec::new())));
                    fields.len() - 1
                });
                &mut fields[k].1
            }
            (Value::List(items), Loc::Index(i)) => &mut items[*i as usize],
            (Value::Str(text), Loc::Index(k)) => {
                let value = value.expect("a number of a formula is not left out");
                *text = with_number(text, *k as usize, value).expect("a formula that was read");
                return;
            }
            (place, _) => unreachable!("{at:?} is no place of {place:?}"),
        };
    }
    *place = match value {
        None => Value::Null,
        Some(value) if value.fract() == 0.0 && value.abs() < WHOLE => Value::Int(value as i64),
        Some(value) => Value::Float(value),
    };
}
