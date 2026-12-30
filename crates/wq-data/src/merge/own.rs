//! The user's own data: the first version made from it, and how BaoStock's days go on from there.
//!
//! What the user gave stays as it is. A stock goes on with BaoStock's bars where its adjusted price can: it has
//! factors, and BaoStock's close before its first new bar is the user's last one. BaoStock's later factors are then
//! scaled to the user's at that bar, whatever day each of them counts from. Any other stock ends with the user's data,
//! and a data_issues row says why.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::Path;

use serde_json::json;
use wq_source::Table;
use wq_store::date::{iso, parse_iso};
use wq_store::pytext::{Json, dumps};
use wq_store::roles::Issue;
use wq_store::scope::{DataScope, Scope};
use wq_store::version::{Reason, VersionDoc};
use wq_store::{Security, Store};

use super::audit::{in_force, is_step};
use super::codes::{from_baostock, is_beijing};
use super::error::{Result, Stop};
use super::factors::{Factors, Published, published};
use super::grid::Grids;
use super::issues::issue;
use super::{Base, Day, Merged, Plan, Written, clear_early, conclude, indexes, preclose, securities, stored_factors};
use crate::derive::inputs::NOT_JOINED;
use crate::derive::overrides::Loaded;

/// The source of the user's own rows.
pub(crate) const SOURCE: &str = "own";
/// In a version's source: the last day of the user's own data.
const KEY: &str = "own_until";

/// The last day of the user's own data in a version; None where it has none.
pub fn own_until(version: &VersionDoc) -> Option<i32> {
    parse_iso(version.source.get(KEY)?.as_str()?)
}

/// The mark of the version merged into, for the next one.
pub(super) fn carry(source: &mut serde_json::Value, until: Option<i32>) {
    if let Some(until) = until {
        source[KEY] = iso(until).into();
    }
}

/// Whether one of store's stocks is the user's own.
pub fn is_the_users(store: &Store, code: &str) -> Result<bool> {
    let stocks = store.securities()?.iter().flatten();
    Ok(stocks.filter(|stock| stock.code == code).any(is_own))
}

pub(super) fn is_own(security: &Security) -> bool {
    security.source == SOURCE
}

/// A stock's name and dates, as the user's list has them.
#[derive(Debug, Clone, Default)]
pub(crate) struct About {
    pub name: Option<String>,
    pub list_date: Option<i32>,
    pub delist_date: Option<i32>,
}

/// What the user's files hold, by day and stock; every stock has a bar.
pub(crate) struct Own {
    pub calendar: Vec<i32>,
    pub axis: Vec<String>,
    pub grids: Grids,
    pub factors: Factors,
    pub about: Vec<About>,
    /// The rows dropped and the bars flagged.
    pub issues: Vec<Issue>,
    /// The cells of the rows dropped.
    pub dropped: HashSet<(usize, usize)>,
}

/// The first version of root, from the user's data alone; its scope is a list of the stocks.
pub(crate) fn plan(root: &Path, own: Own) -> Result<Plan> {
    let overrides = Loaded::read(root).map_err(|e| Stop::Overrides { problem: e.0 })?;
    let Own {
        calendar,
        axis,
        mut grids,
        factors,
        about,
        mut issues,
        dropped,
    } = own;
    let bar_rows: Vec<Vec<usize>> = (0..axis.len()).map(|col| grids.bar_rows(col).collect()).collect();
    let spans = bar_rows
        .iter()
        .map(|rows| Some((*rows.first()?, *rows.last()?)))
        .collect();
    issues.extend(clear_early(&mut grids, &axis, &calendar, &spans, &dropped, SOURCE));
    let day = |row: usize| calendar[row];
    let stocks = axis.iter().zip(&spans).zip(about).map(|((code, span), about)| {
        let (first, last) = (*span)?;
        Some(Security {
            name: about.name,
            list_date: about.list_date.map(iso),
            delist_date: about.delist_date.map(iso),
            ..securities::spanned(None, code, day(first), day(last), SOURCE)
        })
    });
    let stocks = stocks.collect();
    let none = vec![Vec::new(); axis.len()];
    preclose::derive(&mut grids, &|_, _| true, &bar_rows, &factors, &none, &calendar);
    let (first, last) = (calendar[0], calendar[calendar.len() - 1]);
    let mut meta = json!({ "kind": SOURCE, "source": SOURCE, "first": iso(first), "last": iso(last) });
    carry(&mut meta, Some(last));
    let reason = Reason {
        code: "own_import".into(),
        params: json!({ "days": calendar.len() }),
    };
    let scope = Scope::new(false, &[], &axis).map_err(wq_store::Error::Invalid)?;
    let written = Written {
        rows: &(0..calendar.len()).collect::<Vec<_>>(),
        ranges: None,
        dropped: &dropped,
    };
    let merged = Merged {
        calendar,
        axis,
        securities: stocks,
        grids,
        factors,
        bar_rows,
        index_bars: indexes::Bars::new(),
        members: Vec::new(),
        overrides,
    };
    let mut plan = conclude(Base::none(), merged, issues, written, Some(SOURCE), (reason, meta))?;
    plan.scope = Some(DataScope {
        layers: vec![scope.layer(first)],
    });
    Ok(plan)
}

/// The first bar of each of store's stocks; for the user's own a day before all others, as BaoStock's bars never go
/// before them.
pub(super) fn first_bars(store: &Store) -> wq_store::Result<HashMap<String, i32>> {
    let first = |stock: &Security| match is_own(stock) {
        true => Some(i32::MIN),
        false => parse_iso(&stock.first_date),
    };
    let stocks = store.securities()?.iter().flatten();
    Ok(stocks
        .filter_map(|stock| Some((stock.code.clone(), first(stock)?)))
        .collect())
}

/// Why one of the user's stocks does not go on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Why {
    /// BaoStock has none of the Beijing exchange.
    Beijing,
    /// BaoStock does not know the stock.
    NotFound,
    NoFactor,
    /// The price before BaoStock's first bar is another one than the user's last.
    Price,
}

impl Why {
    fn name(self) -> &'static str {
        match self {
            Why::Beijing => "beijing",
            Why::NotFound => "not_found",
            Why::NoFactor => "no_factor",
            Why::Price => "price",
        }
    }
}

/// The user's stocks where BaoStock's days go on from them.
pub(crate) struct Seam {
    until: i32,
    /// Each stock that goes on or may, by its code.
    joining: HashMap<String, End>,
    /// Those that do not; None where the version says so already.
    out: BTreeMap<String, Option<Why>>,
    /// The version has other stocks too.
    others: bool,
}

/// A stock's last bar in the version.
struct End {
    day: i32,
    close: i32,
    /// Bars of BaoStock's came after the user's.
    joined: bool,
}

impl Seam {
    /// None for a version without the user's own data.
    pub fn of(store: &Store) -> Result<Option<Seam>> {
        let Some(until) = own_until(store.doc()) else {
            return Ok(None);
        };
        let known: HashSet<String> = store
            .issues()?
            .into_iter()
            .filter(|issue| issue.kind == NOT_JOINED)
            .map(|issue| issue.code)
            .collect();
        let factors = stored_factors(store, store.codes().len())?;
        let close = store.field::<i32>("close")?;
        let (mut joining, mut out) = (HashMap::new(), BTreeMap::new());
        for (col, stock) in store.securities()?.iter().enumerate() {
            let Some(stock) = stock.as_ref().filter(|stock| is_own(stock)) else {
                continue;
            };
            let code = stock.code.clone();
            let why = if is_beijing(&code) {
                Some(Why::Beijing)
            } else {
                factors[col].is_empty().then_some(Why::NoFactor)
            };
            if known.contains(&code) {
                out.insert(code, None);
            } else if why.is_some() {
                out.insert(code, why);
            } else if let Some(day) = parse_iso(&stock.last_date) {
                let row = store.calendar().binary_search(&day).expect("a day of the version");
                let end = End {
                    day,
                    close: close.get(row, col),
                    joined: day > until,
                };
                joining.insert(code, end);
            }
        }
        let others = store.securities()?.iter().flatten().any(|stock| !is_own(stock));
        let seam = Seam {
            until,
            joining,
            out,
            others,
        };
        Ok(Some(seam))
    }

    /// A Stop when no stock of the version can go on: an update has nothing to add then.
    pub fn check(&self) -> Result<()> {
        match self.joining.is_empty() && !self.others {
            true => Err(Stop::NoFactors.into()),
            false => Ok(()),
        }
    }

    /// Leave out each stock BaoStock does not know: neither its list nor the new days have it. A Stop when none is
    /// left.
    pub fn look_up(&mut self, basic: &Table, snapshots: &[Day]) -> Result<()> {
        let listed = basic.rows.iter().filter_map(|row| from_baostock(&row[0]));
        let given = snapshots.iter().flat_map(|day| &day.rows).map(|row| row.code.clone());
        let known: HashSet<String> = listed.chain(given).collect();
        let unknown = |(code, end): (&String, &End)| (!end.joined && !known.contains(code)).then(|| code.clone());
        let unknown: Vec<String> = self.joining.iter().filter_map(unknown).collect();
        for code in unknown {
            self.joining.remove(&code);
            self.out.insert(code, Some(Why::NotFound));
        }
        self.check()
    }

    pub fn leaves_out(&self, code: &str) -> bool {
        self.out.contains_key(code)
    }

    /// The stocks whose factors tell more than the new days' events: suspended when the user's data ended, they may
    /// have had one since.
    pub fn with_unknown_events<'a>(&'a self, given: &'a BTreeSet<String>) -> impl Iterator<Item = &'a String> {
        let unknown = |(code, end): &(&String, &End)| end.day < self.until && given.contains(*code);
        self.joining.iter().filter(unknown).map(|(code, _)| code)
    }

    /// Leave out each stock whose first new bar does not go on from the user's last one; a Stop when that is every one,
    /// and none went on before.
    pub fn compare(&mut self, days: &[i32], snapshots: &[Day], raw: Published) -> Result<()> {
        let mut compared: HashSet<&str> = HashSet::new();
        let mut off: Vec<String> = Vec::new();
        for (&day, snapshot) in days.iter().zip(snapshots) {
            for row in &snapshot.rows {
                let end = self.joining.get(&row.code).filter(|end| !end.joined);
                let (Some(end), Some(bar)) = (end, &row.bar) else {
                    continue;
                };
                if !compared.insert(&row.code) {
                    continue;
                }
                let step =
                    published(&row.code, raw).map_or(1.0, |rows| in_force(&rows, day).0 / in_force(&rows, end.day).0);
                if bar.preclose.is_some_and(|preclose| !is_step(end.close, preclose, step)) {
                    off.push(row.code.clone());
                }
            }
        }
        let none_joined = !self.joining.values().any(|end| end.joined);
        if none_joined && !off.is_empty() && off.len() == compared.len() {
            return Err(Stop::NotJoined { stocks: off.len() }.into());
        }
        for code in off {
            self.joining.remove(&code);
            self.out.insert(code, Some(Why::Price));
        }
        Ok(())
    }

    /// A row for each stock that does not go on and the version does not say so of yet, on its last day.
    pub fn issues(&self, store: &Store, source: &str) -> Result<Vec<Issue>> {
        let stocks = store.securities()?.iter().flatten();
        let last: HashMap<&str, &str> = stocks.map(|s| (s.code.as_str(), s.last_date.as_str())).collect();
        let new = self.out.iter().filter_map(|(code, why)| Some((code, (*why)?)));
        let row = |(code, why): (&String, Why)| {
            let detail = dumps(&[("reason", Json::Str(why.name().into()))]);
            let day = parse_iso(last[code.as_str()]).expect("a stored last_date");
            issue("bars", code, day, NOT_JOINED, "not_joined", Some(detail), source)
        };
        Ok(new.map(row).collect())
    }

    /// Each of the user's stocks' last own bar, by its column, for the factors.
    pub fn ends(&self, axis: &[String], calendar: &[i32], bar_rows: &[Vec<usize>]) -> HashMap<usize, i32> {
        let last = |col: usize| {
            let own = bar_rows[col]
                .iter()
                .map(|&row| calendar[row])
                .take_while(|&day| day <= self.until);
            own.last()
        };
        let own = axis
            .iter()
            .enumerate()
            .filter(|(_, code)| self.joining.contains_key(*code));
        own.filter_map(|(col, _)| Some((col, last(col)?))).collect()
    }
}
