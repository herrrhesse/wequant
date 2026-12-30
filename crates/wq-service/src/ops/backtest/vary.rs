//! The numbers of a backtest that a sweep varies, each known by its place in the request.

use wq_core::expr::Value;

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
/// Where the conditions are: the numbers of their comparisons can be varied too.
const CONDITIONS: [&[&str]; 4] = [
    &["strategy", "filters", "#"],
    &["strategy", "filters", "#", "conditions", "#"],
    &["strategy", "sell", "sell_when"],
    &["strategy", "sell", "keep_when"],
];
const COMPARISONS: [&str; 6] = ["GT", "GE", "LT", "LE", "EQ", "BETWEEN"];
/// Every whole number below it is a float of its own.
const WHOLE: f64 = 9_007_199_254_740_992.0;

/// Whether at is the place of a number that can be varied in form, a backtest's.
pub fn varies(form: &Value, at: &[Loc]) -> bool {
    match at {
        [condition @ .., Loc::Key(expr), Loc::Index(k)] if expr == "expr" => {
            is_one_of(&CONDITIONS, condition) && compares(find(form, condition), *k)
        }
        _ => {
            let item = at.iter().rposition(|step| matches!(step, Loc::Index(_)));
            is_one_of(&NUMBERS, at) && item.is_none_or(|last| find(form, &at[..=last]).is_some())
        }
    }
}

fn is_one_of(places: &[&[&str]], at: &[Loc]) -> bool {
    let is = |(step, name): (&Loc, &&str)| match step {
        Loc::Key(key) => key == name,
        Loc::Index(_) => *name == "#",
    };
    let fits = |place: &&[&str]| place.len() == at.len() && at.iter().zip(*place).all(is);
    places.iter().any(fits)
}

/// Whether argument k of the condition's expression, a comparison, is a number.
fn compares(condition: Option<&Value>, k: i64) -> bool {
    let Some(Value::List(parts)) = condition.and_then(|condition| condition.get("expr")) else {
        return false; // a field's name, or a formula: its text is what counts
    };
    let compares = matches!(parts.first(), Some(Value::Str(op)) if COMPARISONS.contains(&op.as_str()));
    let part = usize::try_from(k).ok().and_then(|k| parts.get(k));
    compares && matches!(part, Some(Value::Int(_) | Value::Float(_)))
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
            (place, _) => unreachable!("{at:?} is no place of {place:?}"),
        };
    }
    *place = match value {
        None => Value::Null,
        Some(value) if value.fract() == 0.0 && value.abs() < WHOLE => Value::Int(value as i64),
        Some(value) => Value::Float(value),
    };
}
