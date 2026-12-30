//! BaoStock's list of stocks for a list of the user's, where neither the data nor its downloads name a stock: the setup
//! reads such a list before anything is built. It is asked for once a day and kept in memory alone, since the data root
//! in use may not be the folder the user is about to choose.

use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use wq_data::listing::{Named, asked};
use wq_data::update::today;
use wq_source::{Config, Error, Pause};

use super::update::{DEVELOPMENT, now, refused, source};
use crate::Context;
use crate::jobs::closing;
use crate::models::ErrorBody;
use crate::operations::Answer;
use crate::types::Exit;

/// How long BaoStock is waited for in all, from the connecting to the last row.
const PATIENCE: Duration = Duration::from_secs(20);

/// The list BaoStock gave last, and the day in Shanghai it did.
#[derive(Default)]
pub(crate) struct Listing(pub(super) Mutex<Option<(i32, Vec<Named>)>>);

/// The stocks BaoStock lists today. Asked for while no job runs, as BaoStock serves one login at a time: refused at
/// once where one does, and those started meanwhile wait.
pub(super) fn listed_today(context: &Context) -> Answer<Vec<Named>> {
    let Some(queue) = context.jobs.clone() else {
        return ask(context, PATIENCE, || false); // a caller without jobs, for one answer (wq op)
    };
    let mut last = queue.listing.0.lock().unwrap_or_else(PoisonError::into_inner);
    let day = today(now(context));
    if let Some((_, stocks)) = last.as_ref().filter(|(on, _)| *on == day) {
        return Ok(stocks.clone());
    }
    let between = queue.between_jobs(busy)?;
    let stocks = ask(context, PATIENCE, {
        let queue = queue.clone();
        move || queue.is_closed()
    })?;
    drop(between);
    *last = Some((day, stocks.clone()));
    Ok(stocks)
}

/// One try, for so long at most, and no longer than until WeQuant closes.
fn ask(
    context: &Context,
    patience: Duration,
    closes: impl Fn() -> bool + Clone + Send + Sync + 'static,
) -> Answer<Vec<Named>> {
    let (source, _alone) = source(context)?;
    let end = Instant::now() + patience;
    let config = Config {
        retries: 0,
        pause: Pause::new({
            let closes = closes.clone();
            move |time| {
                let left = end.saturating_duration_since(Instant::now());
                thread::sleep(time.min(left));
                !left.is_zero() && !closes()
            }
        }),
        ..source
    };
    asked(config).map_err(|error| if closes() { closing() } else { unlisted(error, patience) })
}

/// The refusal while a job is there: nearly every kind the App runs downloads.
fn busy() -> ErrorBody {
    refused(
        Exit::Locked,
        "store_busy",
        "a background job may be using BaoStock".into(),
        "有后台任务正在做，BaoStock 一次只能给一个任务用：等它做完，再来加名单".into(),
    )
}

/// Why there is no list, in words for the user.
fn unlisted(error: Error, patience: Duration) -> ErrorBody {
    let message = format!("BaoStock gave no list of stocks: {error}");
    let unreachable = |hint: &str| refused(Exit::Unreachable, "source_unreachable", message.clone(), hint.into());
    match error {
        Error::Refused { .. } => refused(Exit::Unreachable, "source_missing", message, DEVELOPMENT.into()),
        Error::Stopped => unreachable(&format!(
            "等了 {} 秒，BaoStock 还没有给出股票名单，请过一会儿再试",
            patience.as_secs()
        )),
        Error::NotLoggedIn { .. } => unreachable("有别的程序在用 BaoStock，请先停掉它，再来加名单"),
        error if error.is_version_expired() => unreachable("BaoStock 要求新版本，请更新 WeQuant"),
        Error::Server { code, message, .. } => unreachable(&format!(
            "BaoStock 没有给出股票名单，它说：{message}（{code}）；请过一会儿再试"
        )),
        Error::Network { .. } | Error::Protocol(_) => {
            unreachable("连不上 BaoStock，没有取到股票名单，请检查网络后再试")
        }
        error => ErrorBody::new(Exit::Internal, error.to_string(), vec![], true),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use wq_source::fake::{Action, FakeServer, Fault};

    use super::*;

    fn silent(method: &str) -> (FakeServer, Context) {
        let server = FakeServer::answering(wq_data::fake::made_up(2));
        server.fault(Fault::new(method, Action::Stall));
        let context = Context {
            baostock: Some(server.address()),
            ..Context::default()
        };
        (server, context)
    }

    /// Of a server that takes the connection and then says nothing.
    #[test]
    fn a_server_that_does_not_answer_is_waited_for_no_longer_than_the_limit() {
        for method in ["login", "query_stock_basic"] {
            let (_server, context) = silent(method);
            let began = Instant::now();
            let refused = ask(&context, Duration::from_millis(1_200), || false).unwrap_err();
            let took = began.elapsed().as_millis();
            assert!((1_200..5_000).contains(&took), "{method}: {took} ms");
            let detail = &refused.detail[0];
            assert_eq!(
                (refused.exit, detail.code.as_str()),
                (Exit::Unreachable, "source_unreachable")
            );
            assert!(detail.hint.as_ref().unwrap().contains("等了 1 秒"), "{detail:?}");
        }
    }

    #[test]
    fn a_wequant_that_closes_waits_for_no_answer() {
        let (_server, context) = silent("query_stock_basic");
        let closes = Arc::new(AtomicBool::new(false));
        let asked = thread::spawn({
            let closes = closes.clone();
            move || ask(&context, PATIENCE, move || closes.load(Ordering::SeqCst))
        });
        thread::sleep(Duration::from_millis(300));
        closes.store(true, Ordering::SeqCst);
        let began = Instant::now();
        assert_eq!(asked.join().unwrap().unwrap_err(), closing());
        assert!(began.elapsed() < Duration::from_secs(5));
    }
}
