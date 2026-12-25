//! pools list | show | save | delete | parse | from-index | export | import (wequant/service/pools.py): the user's
//! stock pools, and how a strategy that copied one compares with it now.
//!
//! Where the data does not read, what only names the stocks of a pool answers as without data; what needs the data's
//! stocks is refused (app_only::DIFFERENT_ANSWERS, data_root_incomplete).

use std::collections::HashSet;
use std::path::Path;

use wq_core::expr::vocab::stored_as;
use wq_core::strategy::Strategy;
use wq_data::listing;
use wq_store::fields::MEMBERS;
use wq_store::{Code, Store, code_str};

use super::data::{day_of, kept, open, reading, trading_range};
use super::homes::home;
use super::listing::listed_today;
use super::strategies::spec_details;
use crate::Context;
use crate::error::{closed, not_deleted, not_written, usage};
use crate::library::warning;
use crate::models::{
    ErrorBody, ErrorDetail, IndexPool, IndexPoolRequest, ParseRequest, ParsedStocks, PoolCsv, PoolDrift,
    PoolImportRequest, PoolImported, PoolList, PoolOut, PoolRequest, PoolRow, PoolSaveRequest, PoolStock,
    PoolsListRequest, UnparsedItem, UnreadablePool, Warning,
};
use crate::operations::Answer;
use crate::pools::parse::{Parsed, Stocks, parse};
use crate::pools::{NotRead, NotSaved, PoolBook, StockPool};
use crate::types::{Exit, Loc, Param};

/// The stock pools, oldest first, and the files the App cannot open as one.
pub fn pools_list(_: PoolsListRequest, context: &Context) -> Answer<PoolList> {
    let (home, _) = home(context)?;
    let listed = PoolBook::new(&home).listed().map_err(|why| located(why, vec![]))?;
    let row = |pool: StockPool| PoolRow {
        count: pool.codes.len() as i64,
        id: pool.id,
        name: pool.name,
        created_at: pool.created_at,
        modified_at: pool.modified_at,
    };
    Ok(PoolList {
        rows: listed.pools.into_iter().map(row).collect(),
        unreadable: listed.unreadable.into_iter().map(unreadable_pool).collect(),
    })
}

/// A file that is no pool, with the code and hint pools_show refuses it with.
fn unreadable_pool((file, why): (String, NotRead)) -> UnreadablePool {
    let refusal = located(why, vec![]);
    let detail = refusal
        .detail
        .into_iter()
        .next()
        .expect("a pool's refusal has a detail");
    UnreadablePool {
        file,
        code: detail.code,
        hint: detail.hint.expect("a hint for every file the App cannot open"),
    }
}

/// One stock pool with its stocks' names.
pub fn pools_show(request: PoolRequest, context: &Context) -> Answer<PoolOut> {
    let (home, _) = home(context)?;
    let pool = PoolBook::new(&home).load(&request.id).map_err(at_id)?;
    Ok(pool_out(pool, &names(&home)))
}

/// Save a new stock pool, or rename and refill one; strategies that copied it keep their copies.
pub fn pools_save(request: PoolSaveRequest, context: &Context) -> Answer<PoolOut> {
    let (home, _) = home(context)?;
    let codes = request.codes.iter().map(|code| code.0.clone()).collect();
    let pool = save(&home, &request.name, codes, request.id.as_deref(), context)?;
    Ok(pool_out(pool, &names(&home)))
}

pub(super) fn save(
    home: &Path,
    name: &str,
    codes: Vec<String>,
    id: Option<&str>,
    context: &Context,
) -> Answer<StockPool> {
    let (now, token) = ((context.fresh.now)(), context.fresh.token);
    let saved = PoolBook::new(home).save(name, codes, id, &now, token);
    saved.map_err(|why| not_saved(why, |error| not_written(error, Vec::new())))
}

/// Delete a stock pool; strategies that copied it keep their copies.
pub fn pools_delete(request: PoolRequest, context: &Context) -> Answer<PoolOut> {
    let (home, _) = home(context)?;
    let deleted = PoolBook::new(&home).delete(&request.id);
    let pool = deleted.map_err(|why| not_saved(why, not_deleted))?;
    Ok(pool_out(pool, &names(&home)))
}

/// Each item of a pasted list or file resolved to a stock of the data, or the reason it names none.
pub fn pools_parse(request: ParseRequest, context: &Context) -> Answer<ParsedStocks> {
    let (home, _) = home(context)?;
    let stocks = market(&home, context)?;
    Ok(parsed_stocks(parse(&request.text, &stocks), &stocks))
}

/// The index's members on the data's last day with members.
pub fn pools_from_index(request: IndexPoolRequest, context: &Context) -> Answer<IndexPool> {
    let (home, _) = home(context)?;
    let store = open(&home, request.data_version)?;
    let index = request.index.as_str();
    let spans = reading(&home, &store, |store| members(store, index))?;
    let Some(until) = spans.iter().map(|span| span.end).max() else {
        let message = format!("store version {} has no {index} members", store.id());
        let detail = ErrorDetail::new("no_data", message.clone(), vec!["index".into()]);
        return Err(ErrorBody::new(Exit::NotFound, message, vec![detail], true));
    };
    let day = reading(&home, &store, trading_range)?.1.min(until);
    let on_day = spans.into_iter().filter(|span| span.start <= day && day <= span.end);
    let mut codes: Vec<String> = on_day.map(|span| span.code).collect();
    codes.sort();
    let names = stocks_of(&home)?;
    Ok(IndexPool {
        index: index.to_string(),
        date: day_of(day),
        data_version: store.id() as i64,
        data_version_name: store.doc().name.clone(),
        stocks: codes.into_iter().map(|code| pool_stock(code, &names)).collect(),
    })
}

/// A stock's days in an index.
struct Span {
    code: String,
    start: i32,
    end: i32,
}

fn members(store: &Store, index: &str) -> wq_store::Result<Vec<Span>> {
    let table = store.table(MEMBERS.role)?;
    let (indexes, codes) = (table.column::<Code>("index")?, table.column::<Code>("code")?);
    let (starts, ends) = (table.column::<i32>("start")?, table.column::<i32>("end")?);
    let rows = (0..table.rows()).filter(|&k| code_str(&indexes[k]) == stored_as(index));
    Ok(rows
        .map(|k| Span {
            code: code_str(&codes[k]).to_string(),
            start: starts[k],
            end: ends[k],
        })
        .collect())
}

/// A stock pool as CSV text, code and name per row.
pub fn pools_export(request: PoolRequest, context: &Context) -> Answer<PoolCsv> {
    let (home, _) = home(context)?;
    let pool = PoolBook::new(&home).load(&request.id).map_err(at_id)?;
    let names = stocks_of(&home)?;
    let mut csv = "\u{feff}代码,名称\n".to_string();
    for code in &pool.codes {
        let name = names.get(code).and_then(Option::as_deref).unwrap_or_default();
        csv.push_str(&format!("{code},{name}\n"));
    }
    Ok(PoolCsv {
        file_name: format!("{}.csv", pool.name),
        csv,
    })
}

/// A new stock pool of the stocks a CSV or TXT file names, with the items that named none.
pub fn pools_import(request: PoolImportRequest, context: &Context) -> Answer<PoolImported> {
    let (home, _) = home(context)?;
    let stocks = market(&home, context)?;
    let parsed = parse(&request.text, &stocks);
    let pool = save(&home, &request.name, parsed.codes.clone(), None, context)?;
    let ParsedStocks {
        unparsed, duplicates, ..
    } = parsed_stocks(parsed, &stocks);
    Ok(PoolImported {
        pool: pool_out(pool, &names(&home)),
        unparsed,
        duplicates,
    })
}

/// How the strategy's copied list differs from its stock pool now: None without a pool or without a difference, and
/// for a pool that does not read, with a warning that says why.
pub fn pool_drift(strategy: &Strategy, home: &Path) -> (Option<PoolDrift>, Option<Warning>) {
    let Some(stocks) = &strategy.pool.stocks else {
        return (None, None);
    };
    let Some(id) = &stocks.pool_id else {
        return (None, None);
    };
    let (name, now) = match PoolBook::new(home).load(id) {
        Ok(pool) => (Some(pool.name), pool.codes),
        Err(NotRead::Unknown(_)) => (None, Vec::new()),
        Err(why) => return (None, Some(pool_unreadable(&why, stocks.pool_name.as_deref()))),
    };
    let (copied, listed): (HashSet<_>, HashSet<_>) = (stocks.codes.iter().collect(), now.iter().collect());
    if name.is_some() && copied == listed {
        return (None, None);
    }
    let drift = PoolDrift {
        pool_id: id.clone(),
        pool_name: name,
        added: now.iter().filter(|code| !copied.contains(code)).cloned().collect(),
        removed: stocks
            .codes
            .iter()
            .filter(|code| !listed.contains(code))
            .cloned()
            .collect(),
    };
    (Some(drift), None)
}

/// Why a strategy's pool cannot be compared with its copy, the pool named as the copy names it.
fn pool_unreadable(why: &NotRead, name: Option<&str>) -> Warning {
    let reason = match why {
        NotRead::Newer(..) => "它是用更新版本的 WeQuant 保存的".to_string(),
        NotRead::Closed(closed) => closed.reason(),
        _ => "它的文件坏了".to_string(),
    };
    let pool = name.map_or_else(String::new, |name| format!("「{name}」"));
    let text =
        format!("the strategy's stock pool {pool} cannot be read now ({reason}); its own copy of the list is used");
    let params = [("pool", Param::Str(pool)), ("reason", Param::Str(reason))];
    warning("pool_unreadable", text, params)
}

// ------------------------------------------------------------ the data's stocks

/// code -> name of each stock of the current version; none without data.
fn stocks_of(home: &Path) -> Answer<Stocks> {
    let Some(store) = kept(home, None)? else {
        return Ok(Stocks::new());
    };
    reading(home, &store, |store| {
        let stocks = store.securities()?.iter().flatten();
        Ok(stocks.map(|s| (s.code.clone(), s.name.clone())).collect())
    })
}

/// The stocks as far as the data reads: enough for the names of a pool's, and for a list of the user's.
fn names(home: &Path) -> Stocks {
    stocks_of(home).unwrap_or_default()
}

/// The stocks a list is read against: the data's, and those BaoStock lists whatever the data's scope, as its downloads
/// have it; without either, as BaoStock says now. Data that does not read is as good as none: the user may be about to
/// build elsewhere because of it.
fn market(home: &Path, context: &Context) -> Answer<Stocks> {
    let mut stocks = names(home);
    let listed = match listing::kept(home) {
        Some(listed) => listed,
        None if stocks.is_empty() => listed_today(context)?,
        None => return Ok(stocks),
    };
    let says_more = |(code, name): &(String, Option<String>)| name.is_some() || !stocks.contains_key(code);
    let more: Vec<_> = listed.into_iter().filter(says_more).collect();
    stocks.extend(more);
    Ok(stocks)
}

fn pool_stock(code: String, names: &Stocks) -> PoolStock {
    let name = names.get(&code).cloned().flatten();
    PoolStock { code, name }
}

fn pool_out(pool: StockPool, names: &Stocks) -> PoolOut {
    let is_missing = |code: &&String| !names.is_empty() && !names.contains_key(*code);
    PoolOut {
        missing: pool.codes.iter().filter(is_missing).cloned().collect(),
        stocks: pool.codes.into_iter().map(|code| pool_stock(code, names)).collect(),
        id: pool.id,
        name: pool.name,
        created_at: pool.created_at,
        modified_at: pool.modified_at,
    }
}

fn parsed_stocks(parsed: Parsed, names: &Stocks) -> ParsedStocks {
    let named = |codes: Vec<String>| codes.into_iter().map(|code| pool_stock(code, names)).collect();
    let unparsed = parsed.unparsed.into_iter().map(|item| UnparsedItem {
        item: item.item,
        reason: item.reason,
        candidates: named(item.candidates),
    });
    ParsedStocks {
        unparsed: unparsed.collect(),
        stocks: named(parsed.codes),
        duplicates: parsed.duplicates,
    }
}

// ------------------------------------------------------------ refusals

fn at_id(why: NotRead) -> ErrorBody {
    located(why, vec!["id".into()])
}

/// The pool book's refusal to read as the service's, at loc.
fn located(why: NotRead, loc: Vec<Loc>) -> ErrorBody {
    let refused = |code: &str, path: &Path, why: &str, hint: String| {
        let detail = ErrorDetail::new(code, format!("{}: {why}", path.display()), loc.clone());
        usage(
            vec![ErrorDetail {
                hint: Some(hint),
                ..detail
            }],
            true,
        )
    };
    match why {
        NotRead::Unknown(message) => {
            let detail = ErrorDetail::new("unknown_pool", message.clone(), loc);
            ErrorBody::new(Exit::NotFound, message, vec![detail], true)
        }
        NotRead::Damaged(path) => {
            let hint = format!(
                "股票池文件 {} 坏了，读不出来，没有改动它：可以用备份替换它，不要了就把它删掉",
                path.display()
            );
            refused("bad_file", &path, "not a stock pool as WeQuant writes it", hint)
        }
        NotRead::Newer(path, format) => {
            let why = format!("saved by a newer WeQuant: a stock pool of format {format}");
            let hint = "这个股票池是用更新版本的 WeQuant 保存的，它没有坏：把 WeQuant 更新到最新版就能看";
            refused("saved_by_newer", &path, &why, hint.into())
        }
        NotRead::Misnamed(path) => {
            let name = path.file_name().unwrap_or_default().display();
            let hint = format!("文件名 “{name}” 不是 WeQuant 的写法，没有当作股票池：不要了就把它删掉");
            refused("bad_name", &path, "no file name of a stock pool", hint)
        }
        NotRead::Closed(what) => closed(what, loc),
    }
}

/// The pool book's refusal to write or delete, failed saying what the system refused.
fn not_saved(why: NotSaved, failed: fn(&crate::files::NotWritten) -> ErrorBody) -> ErrorBody {
    match why {
        NotSaved::Refused(why) => at_id(why),
        NotSaved::Spec(error) => usage(spec_details(&error.into(), &[]), true),
        NotSaved::Outside(message) => ErrorBody::one(Exit::Usage, "outside_data_root", message),
        NotSaved::Failed(error) => failed(&error),
    }
}
