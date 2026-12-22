//! What a code such as 600000.SH is, from its digits and its exchange (wequant.data.codes: security_type, board).

use crate::Board;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecurityType {
    /// With its listing board.
    Stock(Board),
    Index,
    /// An ETF, a LOF or a closed-end fund.
    Fund,
}

/// The type of a code; None for digits no rule names.
pub fn security_type(code: &str) -> Option<SecurityType> {
    let (digits, exchange) = code.split_once('.')?;
    let prefix = digits.get(..3)?;
    let found = match (exchange, prefix) {
        ("SH", "000") | ("SZ", "399") | ("BJ", "899") => SecurityType::Index,
        ("SH", _) if digits.starts_with('5') => SecurityType::Fund,
        ("SZ", _) if ["15", "16", "18"].iter().any(|start| digits.starts_with(start)) => SecurityType::Fund,
        ("SH", "600" | "601" | "603" | "605") => SecurityType::Stock(Board::Main),
        ("SH", "688" | "689") => SecurityType::Stock(Board::Star),
        ("SZ", "000" | "001" | "002" | "003") => SecurityType::Stock(Board::Main),
        ("SZ", "300" | "301" | "302") => SecurityType::Stock(Board::Chinext),
        ("BJ", _) if digits.starts_with(['4', '8']) || prefix == "920" => SecurityType::Stock(Board::Bse),
        _ => return None,
    };
    Some(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_code_s_digits_say_what_it_is() {
        for (code, board) in [
            ("600000.SH", Board::Main),
            ("688001.SH", Board::Star),
            ("000001.SZ", Board::Main),
            ("300750.SZ", Board::Chinext),
            ("430047.BJ", Board::Bse),
            ("830001.BJ", Board::Bse),
            ("920001.BJ", Board::Bse),
        ] {
            assert_eq!(security_type(code), Some(SecurityType::Stock(board)), "{code}");
        }
        for code in ["000300.SH", "399300.SZ", "899050.BJ"] {
            assert_eq!(security_type(code), Some(SecurityType::Index), "{code}");
        }
        for code in ["510300.SH", "159915.SZ", "161725.SZ", "184801.SZ"] {
            assert_eq!(security_type(code), Some(SecurityType::Fund), "{code}");
        }
        for code in ["900901.SH", "200011.SZ", "600000", "60.SH"] {
            assert_eq!(security_type(code), None, "{code}"); // B shares, and no codes
        }
    }
}
