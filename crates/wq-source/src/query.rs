//! The queries WeQuant sends, with their request bodies and where their replies keep the data.
//!
//! Parameter names and order follow the baostock 0.9.4 functions, so a query's label reads like the Python call. The
//! client fills in no defaults: every date is given by the caller.

use crate::error::{Error, Result};
use crate::protocol::{Cut, PAGE_ROWS, SPLIT, msg_type, py_strip};

/// The fields WeQuant asks query_history_k_data_plus for, per stock (wequant.data.sources.baostock.HISTORY_FIELDS).
pub const HISTORY_FIELDS: &str = "date,code,open,high,low,close,preclose,volume,amount,turn,tradestatus,isST";
/// The fields WeQuant asks query_history_k_data_plus for, per index (INDEX_FIELDS).
pub const INDEX_FIELDS: &str = "date,code,open,high,low,close,volume,amount";

/// One BaoStock query. Dates are `YYYY-MM-DD`; codes are BaoStock's, such as `sh.600000`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Query {
    /// query_trade_dates: `calendar_date`, `is_trading_day` of every calendar day in the range.
    TradeDates { start_date: String, end_date: String },
    /// query_stock_basic: every security when both are empty; `code_name` matches names loosely.
    StockBasic { code: String, code_name: String },
    /// query_all_stock: every code listed on `day`, with its trade status and name.
    AllStock { day: String },
    /// query_history_k_data_plus: one code's bars over a range. `fields` is comma-separated; `frequency` `d`,
    /// `adjustflag` `3` (unadjusted) in WeQuant.
    HistoryKDataPlus {
        code: String,
        fields: String,
        start_date: String,
        end_date: String,
        frequency: String,
        adjustflag: String,
    },
    /// query_daily_history_k_AStock: every SH/SZ stock's bar on one day, in one reply of any length.
    DailyHistoryKAStock { date: String },
    /// query_adjust_factor: one code's adjustment events over a range of ex-dates.
    AdjustFactor {
        code: String,
        start_date: String,
        end_date: String,
    },
    /// query_daily_adjust_factor: every adjustment event on one day, in one reply of any length.
    DailyAdjustFactor { date: String },
    /// query_hs300_stocks: the CSI 300 members as of `date` (empty: the latest list).
    Hs300Stocks { date: String },
    /// query_zz500_stocks: the CSI 500 members as of `date` (empty: the latest list).
    Zz500Stocks { date: String },
}

/// Where a query's reply keeps its parts, after the body is cut and split on \x01.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Layout {
    pub request_type: &'static str,
    /// The reply is paged: a page of exactly PAGE_ROWS rows asks for the next one. The two whole-market queries are
    /// answered in one reply however long.
    pub paged: bool,
    pub cut: Cut,
    pub data: usize,
    pub fields: usize,
}

/// The reply field with the page number, on paged queries.
pub(crate) const REPLY_PAGE: usize = 4;

impl Query {
    pub fn trade_dates(start_date: &str, end_date: &str) -> Query {
        Query::TradeDates {
            start_date: start_date.into(),
            end_date: end_date.into(),
        }
    }

    /// The last day a query is about; None for the list of all stocks, as of now.
    pub fn last_day(&self) -> Option<&str> {
        match self {
            Query::StockBasic { .. } => None,
            Query::TradeDates { end_date, .. }
            | Query::HistoryKDataPlus { end_date, .. }
            | Query::AdjustFactor { end_date, .. } => Some(end_date),
            Query::AllStock { day: date }
            | Query::DailyHistoryKAStock { date }
            | Query::DailyAdjustFactor { date }
            | Query::Hs300Stocks { date }
            | Query::Zz500Stocks { date } => Some(date),
        }
    }

    /// The same query up to another day; None for one that is not about a stock's days or factors.
    pub fn until(&self, end: &str) -> Option<Query> {
        let mut query = self.clone();
        match &mut query {
            Query::HistoryKDataPlus { end_date, .. } | Query::AdjustFactor { end_date, .. } => *end_date = end.into(),
            _ => return None,
        }
        Some(query)
    }

    /// Every security BaoStock knows (query_stock_basic with no code and no name).
    pub fn stock_basic() -> Query {
        Query::StockBasic {
            code: String::new(),
            code_name: String::new(),
        }
    }

    pub fn all_stock(day: &str) -> Query {
        Query::AllStock { day: day.into() }
    }

    /// Daily unadjusted bars (frequency `d`, adjustflag `3`), as WeQuant fetches them.
    pub fn daily_bars(code: &str, fields: &str, start_date: &str, end_date: &str) -> Query {
        Query::HistoryKDataPlus {
            code: code.into(),
            fields: fields.into(),
            start_date: start_date.into(),
            end_date: end_date.into(),
            frequency: "d".into(),
            adjustflag: "3".into(),
        }
    }

    pub fn daily_snapshot(date: &str) -> Query {
        Query::DailyHistoryKAStock { date: date.into() }
    }

    pub fn adjust_factor(code: &str, start_date: &str, end_date: &str) -> Query {
        Query::AdjustFactor {
            code: code.into(),
            start_date: start_date.into(),
            end_date: end_date.into(),
        }
    }

    pub fn daily_adjust_factor(date: &str) -> Query {
        Query::DailyAdjustFactor { date: date.into() }
    }

    pub fn hs300_stocks(date: &str) -> Query {
        Query::Hs300Stocks { date: date.into() }
    }

    pub fn zz500_stocks(date: &str) -> Query {
        Query::Zz500Stocks { date: date.into() }
    }

    /// The baostock function name, which is also the first field of the request body.
    pub fn method(&self) -> &'static str {
        match self {
            Query::TradeDates { .. } => "query_trade_dates",
            Query::StockBasic { .. } => "query_stock_basic",
            Query::AllStock { .. } => "query_all_stock",
            Query::HistoryKDataPlus { .. } => "query_history_k_data_plus",
            Query::DailyHistoryKAStock { .. } => "query_daily_history_k_AStock",
            Query::AdjustFactor { .. } => "query_adjust_factor",
            Query::DailyAdjustFactor { .. } => "query_daily_adjust_factor",
            Query::Hs300Stocks { .. } => "query_hs300_stocks",
            Query::Zz500Stocks { .. } => "query_zz500_stocks",
        }
    }

    /// The parameters by their Python names, in the Python signature's order.
    pub fn params(&self) -> Vec<(&'static str, &str)> {
        match self {
            Query::TradeDates { start_date, end_date } => vec![("start_date", start_date), ("end_date", end_date)],
            Query::StockBasic { code, code_name } => vec![("code", code), ("code_name", code_name)],
            Query::AllStock { day } => vec![("day", day)],
            Query::HistoryKDataPlus {
                code,
                fields,
                start_date,
                end_date,
                frequency,
                adjustflag,
            } => vec![
                ("code", code),
                ("fields", fields),
                ("start_date", start_date),
                ("end_date", end_date),
                ("frequency", frequency),
                ("adjustflag", adjustflag),
            ],
            Query::DailyHistoryKAStock { date } => vec![("date", date)],
            Query::AdjustFactor {
                code,
                start_date,
                end_date,
            } => {
                vec![("code", code), ("start_date", start_date), ("end_date", end_date)]
            }
            Query::DailyAdjustFactor { date } | Query::Hs300Stocks { date } | Query::Zz500Stocks { date } => {
                vec![("date", date)]
            }
        }
        .into_iter()
        .map(|(name, value)| (name, value.as_str()))
        .collect()
    }

    /// `method(name=value, ...)`, as the Python raw layer labels its requests.
    pub fn label(&self) -> String {
        let params: Vec<String> = self
            .params()
            .iter()
            .map(|(name, value)| format!("{name}={value}"))
            .collect();
        format!("{}({})", self.method(), params.join(", "))
    }

    /// The query a method name and its parameters stand for (the inverse of `method` and `params`).
    pub fn from_parts(method: &str, params: &[(String, String)]) -> Result<Query> {
        let get = |name: &str| -> Result<String> {
            params
                .iter()
                .find(|(key, _)| key == name)
                .map(|(_, value)| value.clone())
                .ok_or_else(|| Error::InvalidRequest(format!("{method} needs {name}")))
        };
        let query = match method {
            "query_trade_dates" => Query::TradeDates {
                start_date: get("start_date")?,
                end_date: get("end_date")?,
            },
            "query_stock_basic" => Query::StockBasic {
                code: get("code")?,
                code_name: get("code_name")?,
            },
            "query_all_stock" => Query::AllStock { day: get("day")? },
            "query_history_k_data_plus" => Query::HistoryKDataPlus {
                code: get("code")?,
                fields: get("fields")?,
                start_date: get("start_date")?,
                end_date: get("end_date")?,
                frequency: get("frequency")?,
                adjustflag: get("adjustflag")?,
            },
            "query_daily_history_k_AStock" => Query::DailyHistoryKAStock { date: get("date")? },
            "query_adjust_factor" => Query::AdjustFactor {
                code: get("code")?,
                start_date: get("start_date")?,
                end_date: get("end_date")?,
            },
            "query_daily_adjust_factor" => Query::DailyAdjustFactor { date: get("date")? },
            "query_hs300_stocks" => Query::Hs300Stocks { date: get("date")? },
            "query_zz500_stocks" => Query::Zz500Stocks { date: get("date")? },
            other => return Err(Error::InvalidRequest(format!("wq-source does not send {other}"))),
        };
        if query.params().len() != params.len() {
            return Err(Error::InvalidRequest(format!(
                "{method}: unexpected parameters in {params:?}"
            )));
        }
        Ok(query)
    }

    pub(crate) fn layout(&self) -> Layout {
        let paged = |request_type, fields| Layout {
            request_type,
            paged: true,
            cut: Cut::DropLast,
            data: 6,
            fields,
        };
        let whole = |request_type| Layout {
            request_type,
            paged: false,
            cut: Cut::Keep,
            data: 4,
            fields: 5,
        };
        match self {
            Query::TradeDates { .. } => paged(msg_type::TRADE_DATES_REQUEST, 9),
            Query::StockBasic { .. } => paged(msg_type::STOCK_BASIC_REQUEST, 9),
            Query::AllStock { .. } => paged(msg_type::ALL_STOCK_REQUEST, 8),
            Query::HistoryKDataPlus { .. } => paged(msg_type::K_DATA_PLUS_REQUEST, 8),
            Query::DailyHistoryKAStock { .. } => whole(msg_type::DAILY_K_ASTOCK_REQUEST),
            Query::AdjustFactor { .. } => paged(msg_type::ADJUST_FACTOR_REQUEST, 10),
            Query::DailyAdjustFactor { .. } => whole(msg_type::DAILY_ADJUST_FACTOR_REQUEST),
            Query::Hs300Stocks { .. } => paged(msg_type::HS300_REQUEST, 8),
            Query::Zz500Stocks { .. } => paged(msg_type::ZZ500_REQUEST, 8),
        }
    }

    /// The request body for `page` (counted from 1; ignored by the two unpaged queries), byte for byte as baostock
    /// 0.9.4 builds it: most bodies go through `organize_msg_body` (comma-joined, then split on commas, each part
    /// stripped, joined with \x01); query_history_k_data_plus and query_daily_history_k_AStock are joined with \x01
    /// directly, so their comma-separated fields stay one part.
    pub fn body(&self, user_id: &str, page: u64) -> String {
        let method = self.method();
        let rows = PAGE_ROWS;
        match self {
            Query::TradeDates { start_date, end_date } => {
                organize(&format!("{method},{user_id},{page},{rows},{start_date},{end_date}"))
            }
            Query::StockBasic { code, code_name } => {
                organize(&format!("{method},{user_id},{page},{rows},{code},{code_name}"))
            }
            Query::AllStock { day } => organize(&format!("{method},{user_id},{page},{rows},{day}")),
            Query::HistoryKDataPlus {
                code,
                fields,
                start_date,
                end_date,
                frequency,
                adjustflag,
            } => [
                method,
                user_id,
                &page.to_string(),
                &rows.to_string(),
                code,
                fields,
                start_date,
                end_date,
                frequency,
                adjustflag,
            ]
            .join(&SPLIT.to_string()),
            Query::DailyHistoryKAStock { date } => [method, user_id, date].join(&SPLIT.to_string()),
            Query::AdjustFactor {
                code,
                start_date,
                end_date,
            } => organize(&format!(
                "{method},{user_id},{page},{rows},{code},{start_date},{end_date}"
            )),
            Query::DailyAdjustFactor { date } => organize(&format!("{method},{user_id},{date}")),
            Query::Hs300Stocks { date } | Query::Zz500Stocks { date } => {
                organize(&format!("{method},{user_id},{page},{rows},{date}"))
            }
        }
    }

    /// Refuses what the client will not send: dates that are not `YYYY-MM-DD` (or that run backwards), codes not
    /// shaped `sh.600000`, empty or odd parameters, and any text that would break the message format.
    pub fn check(&self) -> Result<()> {
        let bad = |what: String| Err(Error::InvalidRequest(format!("{}: {what}", self.label())));
        for (name, value) in self.params() {
            if value.contains([SPLIT, '\n', '\r']) {
                return bad(format!("{name} holds a separator"));
            }
        }
        let date = |value: &str, optional: bool| optional && value.is_empty() || is_date(value);
        let code = |value: &str, optional: bool| optional && value.is_empty() || is_code(value);
        let word = |value: &str| !value.is_empty() && value.chars().all(|c| c.is_ascii_alphanumeric());
        let ok = match self {
            Query::TradeDates { start_date, end_date } => date(start_date, false) && date(end_date, false),
            Query::StockBasic { code: c, code_name } => {
                code(c, true) && !code_name.contains(',') && py_strip(code_name) == code_name
            }
            Query::AllStock { day } => date(day, false),
            Query::HistoryKDataPlus {
                code: c,
                fields,
                start_date,
                end_date,
                frequency,
                adjustflag,
            } => {
                code(c, false)
                    && !fields.is_empty()
                    && fields.split(',').all(word)
                    && date(start_date, false)
                    && date(end_date, false)
                    && start_date <= end_date
                    && word(frequency)
                    && word(adjustflag)
            }
            Query::DailyHistoryKAStock { date: d } | Query::DailyAdjustFactor { date: d } => date(d, false),
            Query::AdjustFactor {
                code: c,
                start_date,
                end_date,
            } => code(c, false) && date(start_date, false) && date(end_date, false),
            Query::Hs300Stocks { date: d } | Query::Zz500Stocks { date: d } => date(d, true),
        };
        if ok { Ok(()) } else { bad("bad parameters".into()) }
    }
}

/// strutil.organize_msg_body: split on commas, strip each part, join with \x01.
fn organize(text: &str) -> String {
    text.split(',')
        .map(py_strip)
        .collect::<Vec<_>>()
        .join(&SPLIT.to_string())
}

/// `sh.600000`: two lowercase letters, a dot, six digits.
pub fn is_code(code: &str) -> bool {
    let b = code.as_bytes();
    b.len() == 9 && b[..2].iter().all(u8::is_ascii_lowercase) && b[2] == b'.' && b[3..].iter().all(u8::is_ascii_digit)
}

/// A real calendar day written `YYYY-MM-DD`.
pub fn is_date(text: &str) -> bool {
    let b = text.as_bytes();
    let digits = |r: std::ops::Range<usize>| b[r.clone()].iter().all(u8::is_ascii_digit).then(|| &text[r]);
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return false;
    }
    let (Some(y), Some(m), Some(d)) = (digits(0..4), digits(5..7), digits(8..10)) else {
        return false;
    };
    let (y, m, d): (u32, u32, u32) = (y.parse().unwrap_or(0), m.parse().unwrap_or(0), d.parse().unwrap_or(0));
    (1..=12).contains(&m) && d >= 1 && d <= days_in_month(y, m)
}

pub(crate) fn days_in_month(year: u32, month: u32) -> u32 {
    match month {
        2 if year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400)) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIELDS: &str = "date,code,open,high,low,close,preclose,volume,amount,turn,tradestatus,isST";

    #[test]
    fn bodies_match_baostock() {
        // The bodies baostock 0.9.4 builds for the same calls with user anonymous.
        let a = "anonymous";
        assert_eq!(
            Query::trade_dates("2024-01-01", "2024-12-31").body(a, 1),
            "query_trade_dates\x01anonymous\x011\x012000\x012024-01-01\x012024-12-31"
        );
        assert_eq!(
            Query::stock_basic().body(a, 3),
            "query_stock_basic\x01anonymous\x013\x012000\x01\x01"
        );
        assert_eq!(
            Query::daily_bars("sh.600000", FIELDS, "2024-01-01", "2024-12-31").body(a, 2),
            format!(
                "query_history_k_data_plus\x01anonymous\x012\x012000\x01sh.600000\x01{FIELDS}\x012024-01-01\x012024-12-31\x01d\x013"
            )
        );
        assert_eq!(
            Query::daily_snapshot("2024-03-01").body(a, 1),
            "query_daily_history_k_AStock\x01anonymous\x012024-03-01"
        );
        assert_eq!(
            Query::daily_adjust_factor("2024-03-01").body(a, 1),
            "query_daily_adjust_factor\x01anonymous\x012024-03-01"
        );
        assert_eq!(
            Query::hs300_stocks("").body(a, 1),
            "query_hs300_stocks\x01anonymous\x011\x012000\x01"
        );
        assert_eq!(
            Query::adjust_factor("sz.000001", "1990-12-19", "2026-12-11").body(a, 1),
            "query_adjust_factor\x01anonymous\x011\x012000\x01sz.000001\x011990-12-19\x012026-12-11"
        );
    }

    #[test]
    fn parts_round_trip() {
        let queries = [
            Query::trade_dates("2024-01-01", "2024-12-31"),
            Query::stock_basic(),
            Query::all_stock("2024-03-01"),
            Query::daily_bars("sh.600000", FIELDS, "2024-01-01", "2024-12-31"),
            Query::daily_snapshot("2024-03-01"),
            Query::adjust_factor("sh.600000", "1990-12-19", "2026-12-11"),
            Query::daily_adjust_factor("2024-03-01"),
            Query::hs300_stocks("2024-03-01"),
            Query::zz500_stocks(""),
        ];
        for query in queries {
            query.check().unwrap();
            let params: Vec<(String, String)> = query
                .params()
                .into_iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect();
            assert_eq!(Query::from_parts(query.method(), &params).unwrap(), query);
        }
        assert!(Query::from_parts("query_dividend_data", &[]).is_err());
    }

    #[test]
    fn checks() {
        assert!(
            Query::daily_bars("600000.SH", FIELDS, "2024-01-01", "2024-12-31")
                .check()
                .is_err()
        );
        assert!(
            Query::daily_bars("sh.600000", FIELDS, "2024-12-31", "2024-01-01")
                .check()
                .is_err()
        );
        assert!(
            Query::daily_bars("sh.600000", "date,,code", "2024-01-01", "2024-12-31")
                .check()
                .is_err()
        );
        assert!(Query::daily_snapshot("2023-02-29").check().is_err());
        assert!(Query::daily_snapshot("2024-02-29").check().is_ok());
        assert!(Query::daily_snapshot("").check().is_err());
        assert!(Query::trade_dates("2024-1-1", "2024-12-31").check().is_err());
        assert!(
            Query::StockBasic {
                code: String::new(),
                code_name: "a,b".into()
            }
            .check()
            .is_err()
        );
        assert!(
            Query::StockBasic {
                code: String::new(),
                code_name: "a\x01".into()
            }
            .check()
            .is_err()
        );
        assert_eq!(
            Query::daily_snapshot("2024-03-01").label(),
            "query_daily_history_k_AStock(date=2024-03-01)"
        );
    }
}
