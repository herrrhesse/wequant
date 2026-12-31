//! What the log says of a job that downloads: what it begins with, what came of it, and which stocks it did not get
//! whole. A few lines however long it takes, for whoever reads the log of a user something went wrong for. No line
//! says where the data is.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use wq_data::merge;
use wq_source::Ledger;
use wq_store::Store;
use wq_store::scope;

use super::info::{GO_ON, reason};
use super::{End, Job, Stop};
use crate::ops::data::{day_of, trading_range};
use crate::ops::scopes::scope_label;
use crate::ops::update::some_of;

/// A job from where it begins to ask BaoStock until it ends or gives way.
pub(crate) struct Run {
    home: PathBuf,
    /// Counts what it asks.
    ledger: Ledger,
    began: Instant,
    before: Held,
}

/// The data's version, as far as the log tells of it; nothing where there is none.
#[derive(Default)]
struct Held {
    version: Option<(u64, String)>,
    /// 沪深300，2016-01-04 到 2026-01-09
    what: Option<String>,
    /// The stocks it lacks days of.
    lacking: Vec<String>,
}

impl Held {
    fn of(home: &Path) -> Held {
        let Ok(store) = Store::open(home) else {
            return Held::default();
        };
        let lacking = merge::lacking(&store).unwrap_or_default();
        Held {
            version: Some((store.id(), store.doc().name.clone())),
            what: what(&store),
            lacking: lacking.into_iter().map(|stock| stock.code).collect(),
        }
    }
}

fn what(store: &Store) -> Option<String> {
    let scope = scope_label(&scope::held(store.doc()).ok()?.first()?.scope);
    let (first, last) = trading_range(store).ok()?;
    Some(format!("{scope}，{} 到 {}", day_of(first), day_of(last)))
}

impl Run {
    /// Begins to ask BaoStock, counted by a ledger, for the data at home.
    pub fn begin(home: &Path, ledger: Ledger) -> Run {
        Run {
            home: home.into(),
            ledger,
            began: Instant::now(),
            before: Held::of(home),
        }
    }

    /// The line it begins with. auto: WeQuant started it by itself; asked is what the user wants, where that is not the
    /// whole data.
    pub fn first_line(&self, auto: bool, asked: Option<String>) -> String {
        let there = self.before.what.as_ref().map(|what| format!("现有数据 {what}"));
        let today = format!("今天已经问了 {} 次", self.ledger.today());
        let parts: Vec<String> = asked.into_iter().chain(there).chain([today]).collect();
        let how = if auto { "自动开始" } else { "开始" };
        format!("{how}：{}", parts.join("；"))
    }

    /// The lines it ends with.
    pub(super) fn last_lines(&self, job: &Job, stop: Option<Stop>, end: &End) -> Vec<String> {
        let now = Held::of(&self.home);
        let why = match end {
            End::Failed(error) => format!("。原因：{}", self.without_home(&reason(error))),
            _ => String::new(),
        };
        let ended = format!(
            "{}：用了 {}，问了 {} 次，{}{why}",
            how(&job.kind, stop, end),
            in_words(self.began.elapsed()),
            self.ledger.asked(),
            self.saved(&now)
        );
        [ended].into_iter().chain(self.missed(job, &now)).collect()
    }

    fn saved(&self, now: &Held) -> String {
        let before = self.before.version.as_ref().map_or(0, |(id, _)| *id);
        match &now.version {
            Some((id, name)) if *id == before + 1 => format!("存成版本 {name}"),
            Some((id, name)) if *id > before => format!("存成 {} 个版本，最后是 {name}", id - before),
            _ => "没有存新版本".into(),
        }
    }

    /// The stocks it did not get whole: those that ended it, else those the data lacks, unless they are the same as
    /// before it.
    fn missed(&self, job: &Job, now: &Held) -> Option<String> {
        if let Some(missing) = job.source.as_ref().and_then(|source| source.missing.as_ref()) {
            let codes: Vec<&str> = missing.stocks.iter().map(|stock| stock.code.as_str()).collect();
            return Some(format!("没有取全的股票 {} 只：{}", missing.count, some_of(&codes)));
        }
        let codes: Vec<&str> = now.lacking.iter().map(String::as_str).collect();
        let is_news = !codes.is_empty() && now.lacking != self.before.lacking;
        is_news.then(|| format!("没有取全的股票 {} 只：{}", codes.len(), some_of(&codes)))
    }

    fn without_home(&self, text: &str) -> String {
        text.replace(&self.home.display().to_string(), "数据文件夹")
    }
}

fn how(kind: &str, stop: Option<Stop>, end: &End) -> &'static str {
    match (end, stop) {
        (End::Failed(_), _) => "失败",
        (End::Crashed(_), _) => "程序出错，停下了",
        (End::Done, None | Some(Stop::GivesWay)) => "完成",
        (End::Done, _) => "停下了，做完的已经存好",
        (_, Some(Stop::GivesWay)) => "先停下，让别的任务做",
        (End::Interrupted, _) | (_, Some(Stop::Closing)) => "停下了，WeQuant 要关闭",
        (End::Cancelled, _) if GO_ON.contains(&kind) => "暂停了",
        (End::Cancelled, _) => "取消了",
    }
}

/// 8 秒, 3 分 12 秒, 10 小时 5 分.
fn in_words(time: Duration) -> String {
    let seconds = time.as_secs();
    match seconds {
        ..60 => format!("{seconds} 秒"),
        60..3600 => format!("{} 分 {} 秒", seconds / 60, seconds % 60),
        _ => format!("{} 小时 {} 分", seconds / 3600, seconds / 60 % 60),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_run_took_seconds_minutes_or_hours() {
        let times = [8, 192, 36_300].map(|seconds| in_words(Duration::from_secs(seconds)));
        assert_eq!(times, ["8 秒", "3 分 12 秒", "10 小时 5 分"]);
    }

    #[test]
    fn the_log_does_not_say_where_the_data_is() {
        let run = Run::begin(Path::new("/mnt/me/data"), Ledger::default());
        assert_eq!(run.without_home("/mnt/me/data/raw 写不进去"), "数据文件夹/raw 写不进去");
    }

    /// The user pauses history and cancels an update; both are stopped as well for another job and as WeQuant closes.
    #[test]
    fn a_job_that_was_stopped_says_what_for() {
        let of = |kind, stop| how(kind, Some(stop), &End::Cancelled);
        assert_eq!(of("data_backfill", Stop::Cancelled), "暂停了");
        assert_eq!(of("data_update", Stop::Cancelled), "取消了");
        assert_ne!(of("data_backfill", Stop::GivesWay), of("data_backfill", Stop::Closing));
        assert_ne!(
            how("data_update", Some(Stop::Cancelled), &End::Done),
            how("data_update", None, &End::Done)
        );
    }
}
