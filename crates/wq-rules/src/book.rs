//! The rule book: exchange trading rules by board (or exchange) and effective date, read from rules.toml
//! (wequant.rules.book). A row applies from its `since` until the next row of its table for the same board or exchange.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fmt;
use std::sync::OnceLock;

use crate::date::{days_from_civil, iso};
use crate::decimal::{Fraction, exact};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Board {
    Main,
    Chinext,
    Star,
    Bse,
}

impl Board {
    pub const ALL: [Board; 4] = [Board::Main, Board::Chinext, Board::Star, Board::Bse];

    pub fn name(self) -> &'static str {
        match self {
            Board::Main => "main",
            Board::Chinext => "chinext",
            Board::Star => "star",
            Board::Bse => "bse",
        }
    }

    pub fn parse(name: &str) -> Option<Board> {
        Board::ALL.into_iter().find(|b| b.name() == name)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Exchange {
    Sh,
    Sz,
    Bj,
}

impl Exchange {
    pub const ALL: [Exchange; 3] = [Exchange::Sh, Exchange::Sz, Exchange::Bj];

    pub fn name(self) -> &'static str {
        match self {
            Exchange::Sh => "SH",
            Exchange::Sz => "SZ",
            Exchange::Bj => "BJ",
        }
    }

    pub fn parse(name: &str) -> Option<Exchange> {
        Exchange::ALL.into_iter().find(|e| e.name() == name)
    }
}

/// The daily price band around the preclose, in basis points: normal, and st for ST and *ST stocks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Band {
    pub id: String,
    pub board: Board,
    pub since: i32,
    pub normal_bp: i64,
    pub st_bp: i64,
    pub confirm: Option<String>,
}

/// The band of a new listing: free_days trading days without a limit, or a first-day band (free_days 0).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewListing {
    pub id: String,
    pub board: Board,
    pub since: i32,
    pub free_days: i64,
    pub first_up_bp: Option<i64>,
    pub first_down_bp: Option<i64>,
    pub confirm: Option<String>,
}

/// Order sizes in shares and the price tick in 厘.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lot {
    pub id: String,
    pub board: Board,
    pub since: i32,
    pub min_qty: i64,
    pub step: i64,
    pub tick: i64,
    pub confirm: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Basis {
    Amount,
    Par,
}

/// A stamp-tax or transfer-fee rate of each side, on the trade's amount or its par value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rate {
    pub id: String,
    pub exchanges: Vec<Exchange>,
    pub since: i32,
    pub buy: Fraction,
    pub sell: Fraction,
    pub basis: Basis,
    pub confirm: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FeeTable {
    StampTax,
    TransferFee,
}

/// A fee rule in force on some day of a span, and the day before the next rule for one of its exchanges when that
/// comes inside the span.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FeeSpan<'a> {
    pub table: FeeTable,
    pub rule: &'a Rate,
    pub until: Option<i32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleBook {
    pub band: Vec<Band>,
    pub new_listing: Vec<NewListing>,
    pub lot: Vec<Lot>,
    pub stamp_tax: Vec<Rate>,
    pub transfer_fee: Vec<Rate>,
}

/// Why a rule book was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BookError(pub String);

impl fmt::Display for BookError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for BookError {}

type Result<T> = std::result::Result<T, BookError>;

const TABLES: [&str; 5] = ["band", "new_listing", "lot", "stamp_tax", "transfer_fee"];

impl RuleBook {
    /// The packaged rule book (wequant/rules/rules.toml), read once.
    pub fn packaged() -> &'static RuleBook {
        static BOOK: OnceLock<RuleBook> = OnceLock::new();
        BOOK.get_or_init(|| RuleBook::parse(crate::RULES_TOML).expect("the packaged rules.toml is a valid rule book"))
    }

    /// Read and check a rule book as wequant.rules.book.load_book does, but stricter on types (on purpose: the app's
    /// books are compiled in): numbers must be TOML numbers, not strings or booleans, and ids and confirm notes strings.
    pub fn parse(text: &str) -> Result<RuleBook> {
        let raw: toml::Table = text.parse().map_err(|e| BookError(format!("rules.toml: {e}")))?;
        if let Some(unknown) = raw.keys().find(|k| !TABLES.contains(&k.as_str())) {
            return Err(BookError(format!("unknown rule table {unknown:?}")));
        }
        let book = RuleBook {
            band: rows(&raw, "band", band)?,
            new_listing: rows(&raw, "new_listing", new_listing)?,
            lot: rows(&raw, "lot", lot)?,
            stamp_tax: rows(&raw, "stamp_tax", stamp_tax)?,
            transfer_fee: rows(&raw, "transfer_fee", transfer_fee)?,
        };
        book.check_ids()?;
        book.check_order()?;
        Ok(book)
    }

    pub fn band(&self, board: Board, day: i32) -> Option<&Band> {
        in_force(&self.band, |r| r.board == board, |r| r.since, day)
    }

    pub fn new_listing(&self, board: Board, day: i32) -> Option<&NewListing> {
        in_force(&self.new_listing, |r| r.board == board, |r| r.since, day)
    }

    pub fn lot(&self, board: Board, day: i32) -> Option<&Lot> {
        in_force(&self.lot, |r| r.board == board, |r| r.since, day)
    }

    pub fn stamp_tax(&self, exchange: Exchange, day: i32) -> Option<&Rate> {
        in_force(&self.stamp_tax, |r| r.exchanges.contains(&exchange), |r| r.since, day)
    }

    pub fn transfer_fee(&self, exchange: Exchange, day: i32) -> Option<&Rate> {
        in_force(
            &self.transfer_fee,
            |r| r.exchanges.contains(&exchange),
            |r| r.since,
            day,
        )
    }

    /// Each stamp-tax and transfer-fee rule in force on a day of [start, end], by table then since
    /// (wequant.rules.book.fees_in_force).
    pub fn fees_in_force(&self, start: i32, end: i32) -> Vec<FeeSpan<'_>> {
        let mut found = Vec::new();
        for (table, rows) in [
            (FeeTable::StampTax, &self.stamp_tax),
            (FeeTable::TransferFee, &self.transfer_fee),
        ] {
            for (i, rule) in rows.iter().enumerate() {
                let following = rows[i + 1..]
                    .iter()
                    .filter(|r| r.exchanges.iter().any(|e| rule.exchanges.contains(e)))
                    .map(|r| r.since)
                    .min();
                if rule.since <= end && following.is_none_or(|f| f > start) {
                    let until = following.filter(|&f| f <= end).map(|f| f - 1);
                    found.push(FeeSpan { table, rule, until });
                }
            }
        }
        found
    }

    fn check_ids(&self) -> Result<()> {
        let mut seen = HashSet::new();
        for (table, id) in self.ids() {
            if !seen.insert(id) {
                return Err(BookError(format!("{table} {id}: duplicate id")));
            }
        }
        Ok(())
    }

    fn check_order(&self) -> Result<()> {
        let board = |id: &'_ str, since: i32, board: Board| (id.to_string(), since, vec![board.name()]);
        ordered("band", self.band.iter().map(|r| board(&r.id, r.since, r.board)))?;
        ordered(
            "new_listing",
            self.new_listing.iter().map(|r| board(&r.id, r.since, r.board)),
        )?;
        ordered("lot", self.lot.iter().map(|r| board(&r.id, r.since, r.board)))?;
        ordered("stamp_tax", self.stamp_tax.iter().map(exchanges))?;
        ordered("transfer_fee", self.transfer_fee.iter().map(exchanges))
    }

    fn ids(&self) -> impl Iterator<Item = (&'static str, &str)> {
        let band = self.band.iter().map(|r| ("band", r.id.as_str()));
        let listing = self.new_listing.iter().map(|r| ("new_listing", r.id.as_str()));
        let lot = self.lot.iter().map(|r| ("lot", r.id.as_str()));
        let stamp = self.stamp_tax.iter().map(|r| ("stamp_tax", r.id.as_str()));
        let transfer = self.transfer_fee.iter().map(|r| ("transfer_fee", r.id.as_str()));
        band.chain(listing).chain(lot).chain(stamp).chain(transfer)
    }
}

fn exchanges(rate: &Rate) -> (String, i32, Vec<&'static str>) {
    (
        rate.id.clone(),
        rate.since,
        rate.exchanges.iter().map(|e| e.name()).collect(),
    )
}

/// Each key's rows (id, since, the boards or exchanges it applies to) come in increasing since.
fn ordered(table: &str, rows: impl Iterator<Item = (String, i32, Vec<&'static str>)>) -> Result<()> {
    let mut last: BTreeMap<&str, i32> = BTreeMap::new();
    for (id, since, keys) in rows {
        for key in keys {
            if last.get(key).is_some_and(|&l| since <= l) {
                let since = iso(since);
                return Err(BookError(format!(
                    "{table} {id}: since {since} does not follow the previous {key} row"
                )));
            }
            last.insert(key, since);
        }
    }
    Ok(())
}

/// The last row for its key whose since is on or before day; the rows of a key are in increasing since (check_order).
fn in_force<T>(rows: &[T], key: impl Fn(&T) -> bool, since: impl Fn(&T) -> i32, day: i32) -> Option<&T> {
    rows.iter().filter(|r| key(r)).take_while(|r| since(r) <= day).last()
}

/// The rows of one table, each checked for its keys and parsed; none when the book has no such table.
fn rows<T>(raw: &toml::Table, table: &'static str, parse: fn(&Row) -> Result<T>) -> Result<Vec<T>> {
    let Some(value) = raw.get(table) else {
        return Ok(Vec::new());
    };
    let items = value
        .as_array()
        .ok_or_else(|| BookError(format!("{table} is not an array of tables")))?;
    items
        .iter()
        .map(|item| {
            let values = item
                .as_table()
                .ok_or_else(|| BookError(format!("{table}: a row is not a table")))?;
            let row = Row { table, values };
            row.check_keys()
                .and_then(|()| parse(&row))
                .map_err(|e| BookError(format!("{}: {e}", row.name())))
        })
        .collect()
}

/// One row of a table, for parsing; its errors leave out the row's name, which rows() puts in front.
struct Row<'a> {
    table: &'static str,
    values: &'a toml::Table,
}

impl Row<'_> {
    fn name(&self) -> String {
        let id = self.values.get("id").and_then(toml::Value::as_str).unwrap_or("<no id>");
        format!("{} {id}", self.table)
    }

    fn check_keys(&self) -> Result<()> {
        let (required, optional) = keys(self.table);
        let missing: BTreeSet<_> = required.iter().filter(|k| !self.values.contains_key(**k)).collect();
        if !missing.is_empty() {
            return Err(BookError(format!("missing {missing:?}")));
        }
        let unknown: BTreeSet<_> = self
            .values
            .keys()
            .filter(|k| !required.contains(&k.as_str()) && !optional.contains(&k.as_str()))
            .collect();
        if !unknown.is_empty() {
            return Err(BookError(format!("unknown keys {unknown:?}")));
        }
        Ok(())
    }

    fn get(&self, key: &str) -> &toml::Value {
        &self.values[key] // check_keys found every required key; optional ones go through has()
    }

    fn has(&self, key: &str) -> bool {
        self.values.contains_key(key)
    }

    fn id(&self) -> Result<String> {
        self.get("id")
            .as_str()
            .map(str::to_string)
            .ok_or_else(|| BookError("id is not a string".into()))
    }

    fn confirm(&self) -> Result<Option<String>> {
        match self.values.get("confirm") {
            None => Ok(None),
            Some(v) => v
                .as_str()
                .map(|s| Some(s.to_string()))
                .ok_or_else(|| BookError("confirm is not a string".into())),
        }
    }

    fn board(&self) -> Result<Board> {
        let value = self.get("board");
        value
            .as_str()
            .and_then(Board::parse)
            .ok_or_else(|| BookError(format!("board {value} is not among the boards")))
    }

    fn since(&self) -> Result<i32> {
        let value = self.get("since");
        match value.as_datetime() {
            Some(toml::value::Datetime {
                date: Some(d),
                time: None,
                offset: None,
            }) => Ok(days_from_civil(i32::from(d.year), u32::from(d.month), u32::from(d.day))),
            _ => Err(BookError(format!("since {value} is not a date"))),
        }
    }

    /// A band: a whole number of basis points strictly between 0 and 1.
    fn bp(&self, key: &str) -> Result<i64> {
        let value = self.get(key);
        let refused = || {
            BookError(format!(
                "band {value} is not a whole number of basis points between 0 and 1"
            ))
        };
        let f = exact(value).ok_or_else(refused)?;
        let scaled = i128::from(f.num) * 10_000;
        let bp = scaled / i128::from(f.den);
        if scaled % i128::from(f.den) != 0 || !(1..10_000).contains(&bp) {
            return Err(refused());
        }
        Ok(bp as i64)
    }

    /// A rate in [0, 1).
    fn rate(&self, key: &str) -> Result<Fraction> {
        let value = self.get(key);
        match exact(value) {
            Some(f) if f.num >= 0 && f.num < f.den => Ok(f),
            _ => Err(BookError(format!("rate {value} is not in [0, 1)"))),
        }
    }

    /// An integer of at least minimum.
    fn count(&self, key: &str, minimum: i64) -> Result<i64> {
        let value = self.get(key);
        match value.as_integer() {
            Some(n) if n >= minimum => Ok(n),
            _ => Err(BookError(format!("{key} {value} is not an integer >= {minimum}"))),
        }
    }
}

/// The required and the optional keys of a table's rows.
fn keys(table: &str) -> (&'static [&'static str], &'static [&'static str]) {
    match table {
        "band" => (&["id", "board", "since", "normal"], &["st", "confirm"]),
        "new_listing" => (
            &["id", "board", "since", "free_days"],
            &["first_day_up", "first_day_down", "confirm"],
        ),
        "lot" => (&["id", "board", "since", "min_qty", "step", "tick"], &["confirm"]),
        "stamp_tax" => (&["id", "since", "buy", "sell"], &["confirm"]),
        _ => (&["id", "exchanges", "since", "rate", "basis"], &["confirm"]),
    }
}

fn band(row: &Row) -> Result<Band> {
    let normal_bp = row.bp("normal")?;
    let st_bp = if row.has("st") { row.bp("st")? } else { normal_bp };
    Ok(Band {
        id: row.id()?,
        board: row.board()?,
        since: row.since()?,
        normal_bp,
        st_bp,
        confirm: row.confirm()?,
    })
}

fn new_listing(row: &Row) -> Result<NewListing> {
    let free_days = row.count("free_days", 0)?;
    let (first_up_bp, first_down_bp) = match (row.has("first_day_up"), row.has("first_day_down")) {
        (false, false) => (None, None),
        (true, true) if free_days != 0 => return Err(BookError("a first-day band needs free_days 0".into())),
        (true, true) => (Some(row.bp("first_day_up")?), Some(row.bp("first_day_down")?)),
        _ => return Err(BookError("first_day_up and first_day_down go together".into())),
    };
    Ok(NewListing {
        id: row.id()?,
        board: row.board()?,
        since: row.since()?,
        free_days,
        first_up_bp,
        first_down_bp,
        confirm: row.confirm()?,
    })
}

fn lot(row: &Row) -> Result<Lot> {
    let (min_qty, step) = (row.count("min_qty", 1)?, row.count("step", 1)?);
    if step > min_qty {
        return Err(BookError("step exceeds min_qty".into()));
    }
    let tick = row.count("tick", 1)?;
    Ok(Lot {
        id: row.id()?,
        board: row.board()?,
        since: row.since()?,
        min_qty,
        step,
        tick,
        confirm: row.confirm()?,
    })
}

fn stamp_tax(row: &Row) -> Result<Rate> {
    let (buy, sell) = (row.rate("buy")?, row.rate("sell")?);
    let exchanges = Exchange::ALL.to_vec();
    Ok(Rate {
        id: row.id()?,
        exchanges,
        since: row.since()?,
        buy,
        sell,
        basis: Basis::Amount,
        confirm: row.confirm()?,
    })
}

fn transfer_fee(row: &Row) -> Result<Rate> {
    let rate = row.rate("rate")?;
    let basis = match row.get("basis").as_str() {
        Some("amount") => Basis::Amount,
        Some("par") => Basis::Par,
        _ => return Err(BookError(format!("basis {} is not amount or par", row.get("basis")))),
    };
    let value = row.get("exchanges");
    let refused = || BookError(format!("exchanges {value} are not among SH, SZ, BJ"));
    let exchanges: Vec<Exchange> = value
        .as_array()
        .ok_or_else(refused)?
        .iter()
        .map(|e| e.as_str().and_then(Exchange::parse).ok_or_else(refused))
        .collect::<Result<_>>()?;
    if exchanges.is_empty() {
        return Err(refused());
    }
    Ok(Rate {
        id: row.id()?,
        exchanges,
        since: row.since()?,
        buy: rate,
        sell: rate,
        basis,
        confirm: row.confirm()?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const ONE_BAND: &str = "[[band]]\nid = \"b\"\nboard = \"main\"\nsince = 2020-01-01\nnormal = 0.1\n";

    fn refusal(text: &str) -> String {
        RuleBook::parse(text).unwrap_err().0
    }

    #[test]
    fn a_rule_applies_from_its_since_until_the_next_rule_of_its_board() {
        let text = format!("{ONE_BAND}[[band]]\nid = \"c\"\nboard = \"main\"\nsince = 2021-01-01\nnormal = 0.2\n");
        let book = RuleBook::parse(&text).unwrap();
        let day = |y, m, d| days_from_civil(y, m, d);
        assert_eq!(book.band(Board::Main, day(2019, 12, 31)), None);
        assert_eq!(book.band(Board::Main, day(2020, 1, 1)).unwrap().id, "b");
        assert_eq!(book.band(Board::Main, day(2020, 12, 31)).unwrap().id, "b");
        assert_eq!(book.band(Board::Main, day(2021, 1, 1)).unwrap().id, "c");
        assert_eq!(book.band(Board::Star, day(2021, 1, 1)), None);
    }

    #[test]
    fn st_defaults_to_the_normal_band() {
        let book = RuleBook::parse(ONE_BAND).unwrap();
        assert_eq!((book.band[0].normal_bp, book.band[0].st_bp), (1000, 1000));
    }

    #[test]
    fn a_band_must_be_whole_basis_points_inside_zero_and_one() {
        for normal in ["0.12345", "1", "0", "1.5"] {
            assert!(
                refusal(&ONE_BAND.replace("0.1", normal)).contains("basis points"),
                "{normal}"
            );
        }
    }

    #[test]
    fn a_row_needs_its_keys_and_no_others() {
        assert!(refusal(&ONE_BAND.replace("normal = 0.1\n", "")).contains("missing"));
        assert!(refusal(&format!("{ONE_BAND}colour = \"red\"\n")).contains("unknown keys"));
    }

    #[test]
    fn since_must_be_a_date_without_a_time() {
        assert!(refusal(&ONE_BAND.replace("2020-01-01", "2020-01-01T09:30:00")).contains("is not a date"));
    }

    #[test]
    fn rows_of_a_board_must_come_in_increasing_since() {
        let text = format!("{ONE_BAND}[[band]]\nid = \"c\"\nboard = \"main\"\nsince = 2020-01-01\nnormal = 0.2\n");
        assert!(refusal(&text).contains("does not follow"));
    }

    #[test]
    fn ids_are_unique_across_tables() {
        let text = format!(
            "{ONE_BAND}[[lot]]\nid = \"b\"\nboard = \"main\"\nsince = 2020-01-01\nmin_qty = 100\nstep = 100\ntick = 10\n"
        );
        assert!(refusal(&text).contains("duplicate id"));
    }

    #[test]
    fn an_unknown_table_is_refused() {
        assert!(refusal("[[fee]]\nid = \"x\"\n").contains("unknown rule table"));
    }
}
