//! Numbers as people write them (jsontext/syntax.py _loose_number, _loose): JSON's own, and .5, 01, +1, 0x10 and 10%,
//! read as what they mean.

use crate::pyjson::PyValue;

/// The most digits an int's text has in Python (sys.set_int_max_str_digits); it fails on a longer one.
pub const MAX_DIGITS: usize = 4300;

/// The offset after the number that starts at at, JSON's or loosely written; None when none does.
pub fn end(text: &[char], at: usize) -> Option<usize> {
    let digits = |from: usize| run(text, from, |c| c.is_ascii_digit());
    let sign = |at: usize| at + usize::from(matches!(text.get(at), Some('+' | '-')));
    let start = sign(at);
    let mut end = digits(start);
    let hex = match (text.get(start), text.get(start + 1)) {
        (Some('0'), Some('x' | 'X')) => run(text, start + 2, |c| c.is_ascii_hexdigit()),
        _ => 0,
    };
    if hex > start + 2 {
        end = hex;
    } else {
        if text.get(end) == Some(&'.') && (end > start || digits(end + 1) > end + 1) {
            end = digits(end + 1);
        }
        if end == start {
            return None;
        }
        if matches!(text.get(end), Some('e' | 'E')) {
            let exponent = sign(end + 1);
            end = if digits(exponent) > exponent {
                digits(exponent)
            } else {
                end
            };
        }
    }
    Some(end + usize::from(text.get(end) == Some(&'%')))
}

fn run(text: &[char], from: usize, test: impl Fn(char) -> bool) -> usize {
    text[from.min(text.len())..]
        .iter()
        .position(|&c| !test(c))
        .map_or(text.len(), |n| from + n)
}

/// Whether raw is a number as JSON writes it.
pub fn is_json(raw: &str) -> bool {
    let after_digits = |s: &str| s.len() - s.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    let unsigned = raw.strip_prefix('-').unwrap_or(raw);
    let whole = after_digits(unsigned);
    if whole == 0 || (whole > 1 && unsigned.starts_with('0')) {
        return false;
    }
    let mut rest = &unsigned[whole..];
    if let Some(fraction) = rest.strip_prefix('.') {
        let n = after_digits(fraction);
        if n == 0 {
            return false;
        }
        rest = &fraction[n..];
    }
    if let Some(exponent) = rest.strip_prefix(['e', 'E']) {
        let digits = exponent.strip_prefix(['+', '-']).unwrap_or(exponent);
        return !digits.is_empty() && after_digits(digits) == digits.len();
    }
    rest.is_empty()
}

/// The value of a JSON number: an int, or a float when it has a fraction or an exponent (infinite when beyond floats).
pub fn value(raw: &str) -> PyValue {
    if raw.contains(['.', 'e', 'E']) {
        return PyValue::Float(raw.parse().expect("a JSON number reads as a float"));
    }
    int(raw)
}

/// What a loosely written number means; None when it is too large to write out.
pub fn loose(raw: &str) -> Option<PyValue> {
    let percent = raw.ends_with('%');
    let body = raw.trim_end_matches('%').trim_start_matches('+');
    let unsigned = body.trim_start_matches('-');
    if let Some(hex) = unsigned.strip_prefix("0x").or_else(|| unsigned.strip_prefix("0X")) {
        let digits = decimal(hex)?;
        let signed = if body.starts_with('-') {
            format!("-{digits}")
        } else {
            digits
        };
        return match percent {
            // the hundredth of the digits, rounded once, as Python divides two ints
            true => format!("{signed}e-2")
                .parse()
                .ok()
                .filter(|x: &f64| x.is_finite())
                .map(PyValue::Float),
            false => Some(int(&signed)),
        };
    }
    let x: f64 = body.parse().ok()?;
    Some(if percent {
        PyValue::Float(x / 100.0)
    } else if x.is_finite() && x.fract() == 0.0 && !body.contains(['.', 'e', 'E']) {
        int(&format!("{x:.0}"))
    } else {
        PyValue::Float(x)
    })
}

fn int(digits: &str) -> PyValue {
    digits
        .parse()
        .map_or_else(|_| PyValue::BigInt(digits.to_string()), PyValue::Int)
}

/// The decimal digits of a hexadecimal number; None past MAX_DIGITS of them.
fn decimal(hex: &str) -> Option<String> {
    const BASE: u64 = 1_000_000_000;
    let mut limbs: Vec<u64> = vec![0]; // nine digits each, the lowest first
    for digit in hex
        .chars()
        .map(|c| u64::from(c.to_digit(16).expect("a hexadecimal digit")))
    {
        let mut carry = digit;
        for limb in &mut limbs {
            let n = *limb * 16 + carry;
            (*limb, carry) = (n % BASE, n / BASE);
        }
        if carry > 0 {
            limbs.push(carry);
        }
        if limbs.len() > MAX_DIGITS / 9 + 1 {
            return None;
        }
    }
    let (top, rest) = limbs.split_last().expect("one limb at least");
    let digits = rest
        .iter()
        .rev()
        .fold(top.to_string(), |text, limb| text + &format!("{limb:09}"));
    (digits.len() <= MAX_DIGITS).then_some(digits)
}
