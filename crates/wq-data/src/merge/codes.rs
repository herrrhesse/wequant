//! Codes as BaoStock writes them (sh.600000) and as the store keeps them (600000.SH), and which of them are stocks
//! (wequant.data.codes: security_type, board).

use wq_rules::Board;

/// 600000.SH from sh.600000; None unless the text is s[hz]. and six digits.
pub fn from_baostock(text: &str) -> Option<String> {
    let (exchange, digits) = text.split_once('.')?;
    let exchange = match exchange {
        "sh" => "SH",
        "sz" => "SZ",
        _ => return None,
    };
    (digits.len() == 6 && digits.bytes().all(|b| b.is_ascii_digit())).then(|| format!("{digits}.{exchange}"))
}

/// sh.600000 from 600000.SH.
pub fn to_baostock(code: &str) -> String {
    format!("{}.{}", exchange(code).to_lowercase(), digits(code))
}

/// The exchange suffix: SH, SZ or BJ.
pub fn exchange(code: &str) -> &str {
    code.rsplit_once('.').map_or("", |(_, exchange)| exchange)
}

/// Beijing Stock Exchange codes: BaoStock has none, the merge leaves them as they are.
pub fn is_beijing(code: &str) -> bool {
    exchange(code) == "BJ"
}

/// The listing board of a stock code; None for an index, a fund or a prefix no board has.
pub fn board(code: &str) -> Option<Board> {
    let digits = digits(code);
    let prefix = digits.get(..3)?;
    let board = match exchange(code) {
        "SH" if matches!(prefix, "600" | "601" | "603" | "605") => Board::Main,
        "SH" if matches!(prefix, "688" | "689") => Board::Star,
        "SZ" if matches!(prefix, "000" | "001" | "002" | "003") => Board::Main,
        "SZ" if matches!(prefix, "300" | "301" | "302") => Board::Chinext,
        "BJ" if digits.starts_with(['4', '8']) || prefix == "920" => Board::Bse,
        _ => return None,
    };
    (!is_index_or_fund(code)).then_some(board)
}

fn is_index_or_fund(code: &str) -> bool {
    let digits = digits(code);
    match exchange(code) {
        "SH" => digits.starts_with("000") || digits.starts_with('5'),
        "SZ" => digits.starts_with("399") || ["15", "16", "18"].iter().any(|p| digits.starts_with(p)),
        "BJ" => digits.starts_with("899"),
        _ => true,
    }
}

fn digits(code: &str) -> &str {
    code.split_once('.').map_or(code, |(digits, _)| digits)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn baostock_codes_become_store_codes() {
        assert_eq!(from_baostock("sh.600000").as_deref(), Some("600000.SH"));
        assert_eq!(from_baostock("sz.000001").as_deref(), Some("000001.SZ"));
        assert_eq!(from_baostock("bj.430047"), None);
        assert_eq!(from_baostock("sh.60000"), None);
        assert_eq!(from_baostock("SH.600000"), None);
        assert_eq!(to_baostock("600000.SH"), "sh.600000");
    }

    #[test]
    fn only_stocks_have_a_board() {
        assert_eq!(board("600000.SH"), Some(Board::Main));
        assert_eq!(board("688001.SH"), Some(Board::Star));
        assert_eq!(board("000001.SZ"), Some(Board::Main));
        assert_eq!(board("300750.SZ"), Some(Board::Chinext));
        assert_eq!(board("920001.BJ"), Some(Board::Bse));
        assert_eq!(board("000300.SH"), None); // index
        assert_eq!(board("399300.SZ"), None); // index
        assert_eq!(board("510300.SH"), None); // fund
        assert_eq!(board("159915.SZ"), None); // fund
        assert_eq!(board("900901.SH"), None); // B share: no board
    }
}
