//! Exact fractions of the rule books' decimals.
//!
//! The Python version reads them as Decimal (tomllib's parse_float). toml gives an f64 instead, whose shortest
//! decimal form is the decimal written whenever that has at most 15 significant digits; a test holds every decimal of
//! both books to that.

/// num / den in lowest terms, den > 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fraction {
    pub num: i64,
    pub den: i64,
}

impl Fraction {
    pub fn new(num: i64, den: i64) -> Fraction {
        let g = gcd(num.unsigned_abs(), den.unsigned_abs()).max(1) as i64;
        let sign = if den < 0 { -1 } else { 1 };
        Fraction {
            num: sign * num / g,
            den: sign * den / g,
        }
    }
}

/// The exact value of a TOML number: an integer, or a float's shortest decimal form. None for anything else, and for
/// a value too large for i64 fractions.
pub fn exact(value: &toml::Value) -> Option<Fraction> {
    match value {
        toml::Value::Integer(n) => Some(Fraction::new(*n, 1)),
        toml::Value::Float(x) if x.is_finite() => parse(&format!("{x}")),
        _ => None,
    }
}

/// The fraction of a plain decimal: digits, at most one point, an optional leading minus (Rust's f64 Display form).
fn parse(text: &str) -> Option<Fraction> {
    let (negative, digits) = text.strip_prefix('-').map_or((false, text), |rest| (true, rest));
    let (whole, part) = digits.split_once('.').unwrap_or((digits, ""));
    let num: i64 = format!("{whole}{part}").parse().ok()?;
    let den = 10i64.checked_pow(u32::try_from(part.len()).ok()?)?;
    Some(Fraction::new(if negative { -num } else { num }, den))
}

fn gcd(a: u64, b: u64) -> u64 {
    if b == 0 { a } else { gcd(b, a % b) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn float(text: &str) -> Option<Fraction> {
        exact(&toml::Value::Float(text.parse().unwrap()))
    }

    #[test]
    fn a_short_decimal_comes_back_exactly_in_lowest_terms() {
        assert_eq!(float("0.10"), Some(Fraction::new(1, 10)));
        assert_eq!(
            float("0.0000255"),
            Some(Fraction {
                num: 51,
                den: 2_000_000
            })
        );
        assert_eq!(float("0.000375"), Some(Fraction { num: 3, den: 8000 }));
    }

    #[test]
    fn an_integer_is_its_own_fraction() {
        assert_eq!(exact(&toml::Value::Integer(0)), Some(Fraction { num: 0, den: 1 }));
    }

    #[test]
    fn a_string_is_not_a_number() {
        assert_eq!(exact(&toml::Value::String("0.1".into())), None);
    }
}
