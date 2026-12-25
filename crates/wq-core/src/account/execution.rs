//! How orders fill (wequant/account/execution.py): the price model and the trading costs a run assumes.
//!
//! Python reads each rate exactly as written (0.0003 is 3/10000) with unbounded integers. Here amounts are i64 厘 and
//! products i128, so the App also refuses a rate or minimum it could not compute with: the commission rate at most
//! MAX_RATE_PLACES decimal places, slippage at most MAX_BPS_PLACES, the minimum commission at most
//! MAX_MIN_COMMISSION yuan. Python accepts these (a commission rate of 1e-300 is 1/10^300 there).

use crate::expr::Value;
use crate::strategy::errors::SpecError;
use crate::strategy::form::{
    AsRun, Described, Read, choose, float, parse_form, read_float, read_str, repr_tuple, text,
};
use wq_store::pytext::{repr_float, repr_str};

/// Bump when an execution rule, a default, a reason or a status changes meaning.
pub const EXECUTION_VERSION: i64 = 3;
pub const PRICES: &[&str] = &["open", "close"];
/// What happens to a holding at its delisting day.
pub const DELISTING: &[&str] = &["auto", "write_down", "sell_at_last_close", "hold"];
/// The delisting rules that write down, so failure_recovery means something.
pub const RECOVERING: &[&str] = &["auto", "write_down"];
/// 厘 per fen.
pub const FEN: i64 = 10;
/// 厘 per yuan.
pub const LI: i64 = 1000;
/// The App's limit on the commission rate's decimal places: 10^18 times an i64 trade value in 厘 fits i128.
pub const MAX_RATE_PLACES: i32 = 18;
/// The App's limit on slippage's decimal places, in basis points: the rate (bps / 10000) has 4 more.
pub const MAX_BPS_PLACES: i32 = 14;
/// The App's limit on the minimum commission, in yuan: 1 万亿元, far inside i64 厘.
pub const MAX_MIN_COMMISSION: f64 = 1e12;
/// The App's limit on a run's initial cash, in yuan: 1 万亿元, which leaves its equity room to grow 9,000 times in i64 厘.
pub const MAX_CASH: f64 = 1e12;

/// Fill price, trading costs and delisted holdings of a run.
#[derive(Clone, Debug, PartialEq)]
pub struct Execution {
    /// The fill day's raw open; "close" fills at its raw close.
    pub price: &'static str,
    /// Of the whole-share trade value, both sides.
    pub commission_rate: f64,
    /// Yuan per order that trades whole shares; a whole number of fen.
    pub min_commission: f64,
    /// Per side: a cost on the whole-share trade value; price and limits unmoved.
    pub slippage_bps: f64,
    /// One of DELISTING.
    pub delisting: &'static str,
    /// In [0, 1]: the share of its last close a written-down holding returns as cash.
    pub failure_recovery: f64,
}

impl Default for Execution {
    fn default() -> Execution {
        Execution {
            price: "open",
            commission_rate: 0.0003,
            min_commission: 5.0,
            slippage_bps: 10.0,
            delisting: "auto",
            failure_recovery: 0.0,
        }
    }
}

impl Execution {
    /// Every field, numbers as float: the form a run archive and a spec store.
    pub fn form(&self) -> Value {
        Value::Dict(vec![
            ("price".into(), text(self.price)),
            ("commission_rate".into(), float(self.commission_rate)),
            ("min_commission".into(), float(self.min_commission)),
            ("slippage_bps".into(), float(self.slippage_bps)),
            ("delisting".into(), text(self.delisting)),
            ("failure_recovery".into(), float(self.failure_recovery)),
        ])
    }

    /// The costs of its trades.
    pub fn costs(&self) -> Costs {
        let (slippage, places) = exact(self.slippage_bps);
        Costs {
            rate: exact(self.commission_rate),
            minimum: whole_li(self.min_commission),
            slippage: (slippage, places + 4),
        }
    }

    /// The checks of __post_init__, in its order.
    fn checked(self) -> Result<Execution, SpecError> {
        for (field, x) in [
            ("commission_rate", self.commission_rate),
            ("min_commission", self.min_commission),
            ("slippage_bps", self.slippage_bps),
            ("failure_recovery", self.failure_recovery),
        ] {
            if !x.is_finite() {
                return Err(SpecError::at(
                    "out_of_range",
                    field,
                    format!("{} is not finite", repr_float(x)),
                ));
            }
        }
        let out = |field: &str, message: String| Err(SpecError::at("out_of_range", field, message));
        let rate = self.commission_rate;
        if !(0.0..1.0).contains(&rate) {
            return out("commission_rate", format!("{} is not in [0, 1)", repr_float(rate)));
        }
        let minimum = self.min_commission;
        if minimum < 0.0 || places(minimum) > 2 {
            return out(
                "min_commission",
                format!("{} is not a non-negative whole number of fen", repr_float(minimum)),
            );
        }
        if !(0.0..10000.0).contains(&self.slippage_bps) {
            return out(
                "slippage_bps",
                format!("{} is not in [0, 10000)", repr_float(self.slippage_bps)),
            );
        }
        if !(0.0..=1.0).contains(&self.failure_recovery) {
            return out(
                "failure_recovery",
                format!("{} is not in [0, 1]", repr_float(self.failure_recovery)),
            );
        }
        if self.failure_recovery != 0.0 && !RECOVERING.contains(&self.delisting) {
            let message = format!(
                "applies to delisting {}, not {}",
                RECOVERING.join(" or "),
                self.delisting
            );
            return Err(SpecError::at("requires", "failure_recovery", message));
        }
        Ok(self)
    }

    /// The App's limits, which Python does not have.
    fn within_limits(self) -> Result<Execution, SpecError> {
        let out = |field: &str, message: String| Err(SpecError::at("out_of_range", field, message));
        let (rate, minimum) = (self.commission_rate, self.min_commission);
        if places(rate) > MAX_RATE_PLACES {
            return out(
                "commission_rate",
                format!("{} has more than {MAX_RATE_PLACES} decimal places", repr_float(rate)),
            );
        }
        if places(self.slippage_bps) > MAX_BPS_PLACES {
            let message = format!(
                "{} has more than {MAX_BPS_PLACES} decimal places",
                repr_float(self.slippage_bps)
            );
            return out("slippage_bps", message);
        }
        if minimum > MAX_MIN_COMMISSION {
            return out(
                "min_commission",
                format!("{} is more than 1e12 yuan", repr_float(minimum)),
            );
        }
        Ok(self)
    }
}

/// An execution's rates as exact fractions, num / 10^places, read once for all of a run's trades.
#[derive(Clone, Copy, Debug)]
pub struct Costs {
    rate: (i128, i32),
    /// 厘.
    minimum: i64,
    slippage: (i128, i32),
}

impl Costs {
    /// Commission in 厘 on a trade value in 厘: the rate half up to the fen, at least the minimum.
    pub fn commission(&self, value: i64) -> i64 {
        to_fen(value, self.rate).max(self.minimum)
    }

    /// Slippage in 厘 on a trade value in 厘, half up to the fen.
    pub fn slippage(&self, value: i64) -> i64 {
        to_fen(value, self.slippage)
    }
}

/// Why a run cannot start with yuan, in Python's words: not a positive whole number of fen.
pub fn check_cash(yuan: f64) -> Result<(), String> {
    if !yuan.is_finite() {
        return Err(format!("{} is not finite", repr_float(yuan)));
    }
    if yuan <= 0.0 || places(yuan) > 2 {
        return Err(format!("{} is not a positive whole number of fen", repr_float(yuan)));
    }
    Ok(())
}

/// The App's limit on initial cash, which Python does not have.
pub fn limit_cash(yuan: f64) -> Result<(), String> {
    if yuan > MAX_CASH {
        return Err(format!("{} is more than 1e12 yuan", repr_float(yuan)));
    }
    Ok(())
}

/// Initial cash in 厘.
pub fn initial_cash(yuan: f64) -> Result<i64, String> {
    check_cash(yuan)?;
    limit_cash(yuan)?;
    Ok(whole_li(yuan))
}

/// The decimal a float is written as (exact): repr's digits as an integer, and the decimal places after the point
/// (negative for trailing zeros before it); 0.0003 is (3, 4), 1e+16 is (1, -16), 5.0 is (5, 0).
pub fn decimal(x: f64) -> (u64, i32) {
    let repr = repr_float(x.abs());
    let (mantissa, exponent) = match repr.split_once('e') {
        Some((m, e)) => (m, e.parse::<i32>().expect("repr's exponent is an int")),
        None => (repr.as_str(), 0),
    };
    let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    let digits = format!("{whole}{fraction}");
    let trimmed = digits.trim_end_matches('0');
    if trimmed.is_empty() {
        return (0, 0);
    }
    let zeros = i32::try_from(digits.len() - trimmed.len()).expect("repr is short");
    let places = i32::try_from(fraction.len()).expect("repr is short") - exponent - zeros;
    (trimmed.parse().expect("repr has at most 17 digits"), places)
}

/// The decimal places of x as written, 0 for a whole number.
fn places(x: f64) -> i32 {
    decimal(x).1.max(0)
}

/// x as an exact fraction num / 10^places of a non-negative rate under 10^4 within the App's limits.
fn exact(x: f64) -> (i128, i32) {
    let (digits, places) = decimal(x);
    let num = i128::from(digits) * 10i128.pow(u32::try_from(-places).unwrap_or(0));
    (num, places.max(0))
}

/// An amount in 厘, a whole number of fen and at most 1e12 yuan.
fn whole_li(yuan: f64) -> i64 {
    let (digits, places) = decimal(yuan);
    let li = i128::from(digits) * 10i128.pow(u32::try_from(3 - places).expect("a whole number of fen"));
    i64::try_from(li).expect("at most 1e12 yuan")
}

/// value × num / 10^places in 厘, half up to the fen.
fn to_fen(value: i64, (num, places): (i128, i32)) -> i64 {
    let den = 10i128.pow(u32::try_from(places).expect("places are not negative")) * i128::from(FEN);
    let fen = (2 * i128::from(value) * num + den) / (2 * den);
    i64::try_from(fen * i128::from(FEN)).expect("a cost below the trade value")
}

#[derive(Default)]
pub(crate) struct ExecutionForm {
    price: Option<String>,
    commission_rate: Option<f64>,
    min_commission: Option<f64>,
    slippage_bps: Option<f64>,
    delisting: Option<String>,
    failure_recovery: Option<f64>,
}

impl Described for Execution {
    const NAME: &'static str = "Execution";
    const FIELDS: &'static [(&'static str, bool)] = &[
        ("price", false),
        ("commission_rate", false),
        ("min_commission", false),
        ("slippage_bps", false),
        ("delisting", false),
        ("failure_recovery", false),
    ];
    type Partial = ExecutionForm;

    fn read(p: &mut ExecutionForm, field: &str, value: &Value) -> Read<()> {
        match field {
            "price" => p.price = Some(read_str(value)?),
            "commission_rate" => p.commission_rate = Some(read_float(value)?),
            "min_commission" => p.min_commission = Some(read_float(value)?),
            "slippage_bps" => p.slippage_bps = Some(read_float(value)?),
            "delisting" => p.delisting = Some(read_str(value)?),
            _ => p.failure_recovery = Some(read_float(value)?),
        }
        Ok(())
    }

    fn build(p: ExecutionForm) -> Read<Execution> {
        Ok(p.built()?.within_limits()?)
    }
}

impl Described for AsRun<Execution> {
    const NAME: &'static str = Execution::NAME;
    const FIELDS: &'static [(&'static str, bool)] = Execution::FIELDS;
    type Partial = ExecutionForm;

    fn read(p: &mut ExecutionForm, field: &str, value: &Value) -> Read<()> {
        Execution::read(p, field, value)
    }

    fn build(p: ExecutionForm) -> Read<AsRun<Execution>> {
        Ok(AsRun(p.built()?))
    }
}

impl ExecutionForm {
    /// SpecError for a price or delisting outside its choices or a number out of range.
    fn built(self) -> Result<Execution, SpecError> {
        let defaults = Execution::default();
        let pick = |field: &str, choices: &[&'static str], given: Option<String>, default: &'static str| {
            let Some(given) = given else {
                return Ok(default);
            };
            choose(choices, &Value::Str(given.clone())).ok_or_else(|| {
                let message = format!("{} is not one of {}", repr_str(&given), repr_tuple(choices));
                SpecError::at("not_a_choice", field, message)
            })
        };
        let price = pick("price", PRICES, self.price, defaults.price)?;
        let delisting = pick("delisting", DELISTING, self.delisting, defaults.delisting)?;
        let execution = Execution {
            price,
            commission_rate: self.commission_rate.unwrap_or(defaults.commission_rate) + 0.0,
            min_commission: self.min_commission.unwrap_or(defaults.min_commission) + 0.0,
            slippage_bps: self.slippage_bps.unwrap_or(defaults.slippage_bps) + 0.0,
            delisting,
            failure_recovery: self.failure_recovery.unwrap_or(defaults.failure_recovery) + 0.0,
        };
        execution.checked()
    }
}

impl Execution {
    /// The execution a form describes.
    pub fn from_form(form: &Value) -> Result<Execution, crate::strategy::FormError> {
        parse_form(form).map_err(|raised| raised.into_form_error())
    }
}
