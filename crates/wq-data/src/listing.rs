//! The stocks BaoStock lists (query_stock_basic), whatever the data's scope: what a list of the user's is read against.

use std::path::Path;

use wq_source::{Config, Error, Query, RawCache, Result, Session, Table};

use crate::merge::codes::from_baostock;
use crate::merge::names::{FIELDS, STOCK_TYPE};

/// A stock's code and its name, None where BaoStock gives none.
pub type Named = (String, Option<String>);

/// The list among the downloads of a data root; None without one that reads.
pub fn kept(root: &Path) -> Option<Vec<Named>> {
    let files = RawCache::in_data_dir(root);
    listed(&files.get(&Query::stock_basic()).ok()??)
}

/// The list BaoStock gives now, written nowhere.
pub fn asked(config: Config) -> Result<Vec<Named>> {
    let table = Session::open(config)?.query(&Query::stock_basic())?;
    let stocks = listed(&table).filter(|stocks| !stocks.is_empty());
    stocks.ok_or_else(|| Error::Protocol("query_stock_basic lists no stock".into()))
}

/// The SH/SZ stocks of the answer, as Python's basic_rows; None for one with other fields.
fn listed(basic: &Table) -> Option<Vec<Named>> {
    let named = |row: &Vec<String>| {
        Some((
            from_baostock(&row[0])?,
            Some(row[1].clone()).filter(|name| !name.is_empty()),
        ))
    };
    let stocks = basic.rows.iter().filter(|row| row[4] == STOCK_TYPE);
    (basic.fields == FIELDS).then(|| stocks.filter_map(named).collect())
}
