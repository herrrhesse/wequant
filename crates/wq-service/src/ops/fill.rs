//! data fill: the bars the data lacks anywhere, asked for when the user wants it (wq_data::fill), as one background
//! job. What BaoStock does not have is written down, so that no update asks for it.

use std::collections::BTreeMap;
use std::path::Path;

use wq_data::fill::{Filled, ahead, fill};
use wq_data::merge::Lacking;
use wq_store::Store;

use super::data::open;
use super::homes::home;
use super::own::not_with_own;
use super::source::{Job, calendar_days, missing, source};
use super::update::{failed, now, some_of};
use crate::Context;
use crate::models::{FillEstimate, FillEstimateRequest, FillRequest, FillResult, FillStatus};
use crate::operations::Answer;

/// What a user is told whose data is their own.
const OWN: &str = "数据是你自己导入的，缺的行情 BaoStock 不能替你补：请把缺的行加进你的文件，再导入到一个空的文件夹";

/// The days the data lacks, and what it takes to ask for them; sends no request.
pub fn data_fill_estimate(_: FillEstimateRequest, context: &Context) -> Answer<FillEstimate> {
    let (home, _) = home(context)?;
    let store = open(&home, None)?;
    not_with_own(&store, OWN)?;
    let ahead = ahead(&store).map_err(|failure| failed(&home, failure, "查一次"))?;
    let requests = 2 * ahead.stocks as i64 + 2; // the login and the list of stocks too
    Ok(FillEstimate {
        missing: missing(&ahead.missing),
        days: ahead.days as i64,
        absent: missing(&ahead.absent),
        requests,
        seconds: ahead.seconds.round_ties_even() as i64,
        calendar_days: calendar_days(requests, context),
    })
}

/// Fill in the days the data lacks; run again, it asks once more for those BaoStock did not have.
pub fn data_fill(_: FillRequest, context: &Context) -> Answer<FillResult> {
    let (home, _) = home(context)?;
    not_with_own(&open(&home, None)?, OWN)?;
    let (source, _alone) = source(context)?;
    let job = Job::asks(&home, context, &source, None);
    let done = fill(&home, source, now(context), job.clone()).map_err(|failure| job.failed(failure, "补一次"))?;
    result(&home, &done)
}

fn result(home: &Path, done: &Filled) -> Answer<FillResult> {
    let current = open(home, None)?;
    let filled = named(&current, &done.filled)?;
    let status = match done {
        Filled { version: Some(_), .. } => FillStatus::Filled,
        Filled { absent, unanswered, .. } if absent.is_empty() && unanswered.is_empty() => FillStatus::Whole,
        _ => FillStatus::NothingCame,
    };
    Ok(FillResult {
        status,
        text: text(done, status),
        data_version: current.id() as i64,
        data_version_name: current.doc().name.clone(),
        filled: missing(&filled),
        days: done.filled.values().map(|days| days.len() as i64).sum(),
        missing: missing(&done.unanswered),
        absent: missing(&done.absent),
        requests: done.requests as i64,
    })
}

/// The stocks that got days, as an answer names them.
fn named(store: &Store, filled: &BTreeMap<String, Vec<i32>>) -> Answer<Vec<Lacking>> {
    let stocks = store
        .securities()
        .map_err(|error| super::data::damaged(store.root(), &error))?;
    let names = stocks.iter().flatten().map(|stock| (stock.code.as_str(), &stock.name));
    let names: BTreeMap<_, _> = names.collect();
    let of = |(code, days): (&String, &Vec<i32>)| Lacking {
        code: code.clone(),
        name: names.get(code.as_str()).copied().cloned().flatten(),
        first: days[0],
        last: days[days.len() - 1],
    };
    Ok(filled.iter().map(of).collect())
}

/// What came of it, a sentence each.
fn text(done: &Filled, status: FillStatus) -> String {
    let codes = |stocks: &[Lacking]| {
        let codes: Vec<&str> = stocks.iter().map(|stock| stock.code.as_str()).collect();
        some_of(&codes)
    };
    let filled: Vec<&str> = done.filled.keys().map(String::as_str).collect();
    let mut said = vec![match status {
        FillStatus::Whole => "从头到尾查了一遍，没有缺的行情".to_string(),
        FillStatus::Filled => format!("缺的行情已经补上，存成了新版本：{}", some_of(&filled)),
        FillStatus::NothingCame => "缺的行情这次没有补上，数据没有改动".to_string(),
    }];
    if !done.absent.is_empty() {
        said.push(format!(
            "BaoStock 也没有这些股票缺的那几天，已经记下来，以后更新不再问：{}",
            codes(&done.absent)
        ));
    }
    if !done.unanswered.is_empty() {
        said.push(format!(
            "这次没有取到，过一会儿可以再补一次：{}",
            codes(&done.unanswered)
        ));
    }
    said.join("。")
}
