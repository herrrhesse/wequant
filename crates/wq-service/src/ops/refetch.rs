//! data refetch: one stock of the data downloaded once more, because the user finds it wrong (wq_data::refetch), as one
//! background job.

use std::path::Path;

use wq_data::merge::is_the_users;
use wq_data::refetch::{Refetched, refetch};
use wq_store::Store;

use super::data::{damaged, day_of, open};
use super::homes::home;
use super::source::{Job, source};
use super::update::{failed, now, refused};
use crate::Context;
use crate::models::{KeptDays, RefetchDays, RefetchRequest, RefetchResult, RefetchStatus};
use crate::operations::Answer;
use crate::types::Exit;

/// The code of a refusal for a stock that the user imported.
const OWN_STOCK: &str = "own_stock";

/// Ask BaoStock for all of a stock again, and save what is different.
pub fn data_refetch(request: RefetchRequest, context: &Context) -> Answer<RefetchResult> {
    let (home, _) = home(context)?;
    let code = request.code.as_str();
    is_baostocks(&open(&home, None)?, code)?;
    let (source, _alone) = source(context)?;
    let job = Job::asks(&home, context, &source, Some(code.into()));
    let done = refetch(&home, code, source, now(context), job.clone());
    let done = done.map_err(|failure| job.failed(failure, "再下载一次"))?;
    result(&home, code, &done)
}

/// The refusal of a stock the data does not have, or has from the user.
fn is_baostocks(store: &Store, code: &str) -> Answer<()> {
    if !store.codes().iter().any(|c| c == code) {
        let message = format!("store version {} has no code {code}", store.id());
        let hint = format!("数据里没有 {code} 这只股票：要加进来，请先扩大数据范围");
        return Err(refused(Exit::NotFound, "unknown_code", message, hint));
    }
    let is_own = is_the_users(store, code).map_err(|error| failed(store.root(), error.into(), "再下载一次"))?;
    if is_own {
        let hint = format!("{code} 是你自己导入的，WeQuant 不会用 BaoStock 的行情换掉它：请改好你的文件，再重新导入");
        return Err(refused(
            Exit::Usage,
            OWN_STOCK,
            format!("{code} is the user's own"),
            hint,
        ));
    }
    Ok(())
}

fn result(home: &Path, code: &str, done: &Refetched) -> Answer<RefetchResult> {
    let current = open(home, None)?;
    let stocks = current.securities().map_err(|error| damaged(home, &error))?;
    let name = stocks.iter().flatten().find(|stock| stock.code == code);
    let name = name.and_then(|stock| stock.name.clone());
    let (changes, range) = (&done.changes, done.changes.range());
    let days = RefetchDays {
        price: changes.price.len() as i64,
        volume: changes.volume.len() as i64,
        status: changes.status.len() as i64,
    };
    let kept = done.kept.first().zip(done.kept.last());
    Ok(RefetchResult {
        status: match done.version {
            Some(_) => RefetchStatus::Changed,
            None => RefetchStatus::Same,
        },
        text: text(&format!("{code} {}", name.as_deref().unwrap_or_default()), done),
        code: code.into(),
        name,
        data_version: current.id() as i64,
        data_version_name: current.doc().name.clone(),
        days,
        factors: changes.factors,
        first: range.map(|(first, _)| day_of(first)),
        last: range.map(|(_, last)| day_of(last)),
        kept: kept.map(|(&first, &last)| KeptDays {
            days: done.kept.len() as i64,
            first: day_of(first),
            last: day_of(last),
        }),
        factors_kept: done.factors_kept,
        requests: done.requests as i64,
    })
}

/// What came of it, a sentence each.
fn text(stock: &str, done: &Refetched) -> String {
    let stock = stock.trim_end();
    let mut said = vec![match done.version {
        Some(_) => format!("{stock} 已经重新下载，存成了新版本：{}", changed(done)),
        None => format!("BaoStock 现在给的 {stock} 和已有的一样，数据没有改动"),
    }];
    if let Some((&first, &last)) = done.kept.first().zip(done.kept.last()) {
        let (days, range) = (done.kept.len(), range((first, last)));
        said.push(format!("有 {days} 天 BaoStock 这次没有给（{range}），留着原来的行情"));
    }
    if done.factors_kept {
        said.push("BaoStock 这次给的复权因子不完整，和日线对不上，留着原来的复权因子".into());
    }
    said.join("。")
}

/// 3 天的价格、复权因子变了（2025-01-02 到 2025-06-03）
fn changed(done: &Refetched) -> String {
    let changes = &done.changes;
    let days = [
        (&changes.price, "价格"),
        (&changes.volume, "成交数据"),
        (&changes.status, "停牌或 ST"),
    ];
    let days = days.into_iter().filter(|(days, _)| !days.is_empty());
    let mut parts: Vec<String> = days.map(|(days, what)| format!("{} 天的{what}", days.len())).collect();
    if changes.factors {
        parts.push("复权因子".into());
    }
    let days = changes.range().map(|days| format!("（{}）", range(days)));
    format!("{}变了{}", parts.join("、"), days.unwrap_or_default())
}

/// 2025-01-02 到 2025-06-03; one day alone as it is.
fn range((first, last): (i32, i32)) -> String {
    match first == last {
        true => day_of(first).to_string(),
        false => format!("{} 到 {}", day_of(first), day_of(last)),
    }
}
