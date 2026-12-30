//! Why a merge stops: an input it cannot use as a whole, or the store refusing. Nothing is written then.

use std::fmt;
use std::path::PathBuf;

use wq_store::date::iso;

/// A whole input the merge cannot use (one row or one stock's problem is skipped and recorded instead).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stop {
    /// No day to merge.
    NoDays,
    /// A raw table's fields are not the ones its query asks for.
    Fields { table: String, found: Vec<String> },
    /// A day's snapshot is missing or has no row.
    SnapshotMissing { day: i32 },
    /// No stock to build has a bar in the days.
    NoBars,
    /// A snapshot holds a row of another day.
    SnapshotDate { day: i32, found: String },
    /// The days leave out trading days the version has between them.
    CalendarHole { days: Vec<i32> },
    /// The version already has some of the days.
    DayPresent { days: Vec<i32> },
    /// Some days to refill are not in the version's calendar.
    DayAbsent { days: Vec<i32> },
    /// The version changed after the merge was planned.
    StalePlan { planned: u64, current: u64 },
    /// The data directory's overrides file cannot be read or holds a mistake.
    Overrides { problem: String },
    /// A file of the data directory has another format number than this WeQuant reads and writes.
    OtherFormat { path: PathBuf, found: u64, reads: u32 },
    /// The data directory holds versions but no manifest.json.
    NoManifest { root: PathBuf },
    /// manifest.json or a folder of the data directory is a link.
    Linked { path: PathBuf },
    /// None of the user's own stocks can go on with BaoStock's prices: none has a factor.
    NoFactors,
    /// None of so many does: BaoStock's closes before the new days are others.
    NotJoined { stocks: usize },
}

impl Stop {
    /// The stop's name.
    pub fn kind(&self) -> &'static str {
        match self {
            Stop::NoDays => "no_days",
            Stop::Fields { .. } => "fields",
            Stop::SnapshotMissing { .. } => "snapshot_missing",
            Stop::NoBars => "no_bars",
            Stop::SnapshotDate { .. } => "snapshot_date",
            Stop::CalendarHole { .. } => "calendar_hole",
            Stop::DayPresent { .. } => "day_present",
            Stop::DayAbsent { .. } => "day_absent",
            Stop::StalePlan { .. } => "stale_plan",
            Stop::Overrides { .. } => "overrides",
            Stop::OtherFormat { .. } => "other_format",
            Stop::NoManifest { .. } => "no_manifest",
            Stop::Linked { .. } => "linked",
            Stop::NoFactors => "no_factors",
            Stop::NotJoined { .. } => "not_joined",
        }
    }
}

impl fmt::Display for Stop {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Stop::NoDays => write!(f, "没有指定要合并的交易日"),
            Stop::Fields { table, found } => write!(
                f,
                "{table} 的列和请求的字段对不上（收到 {}），BaoStock 的数据格式可能变了",
                found.join(",")
            ),
            Stop::SnapshotMissing { day } => write!(f, "{} 的全市场行情快照缺失或一行都没有", iso(*day)),
            Stop::NoBars => write!(
                f,
                "选中的股票在这段时间里没有一根日线：可能一直停牌或还没有上市，也可能 BaoStock 还没有发布这几天的数据"
            ),
            Stop::SnapshotDate { day, found } => {
                write!(
                    f,
                    "{} 的行情快照里有日期为 {found} 的行，BaoStock 给错了日子",
                    iso(*day)
                )
            }
            Stop::CalendarHole { days } => {
                write!(
                    f,
                    "要合并的日子跳过了版本日历里的 {} 个交易日（{}）",
                    days.len(),
                    listed(days)
                )
            }
            Stop::DayPresent { days } => {
                write!(
                    f,
                    "版本里已经有 {} 个要合并的交易日（{}），不能重复合并",
                    days.len(),
                    listed(days)
                )
            }
            Stop::DayAbsent { days } => {
                write!(
                    f,
                    "要补格的日子里有 {} 天不在版本日历里（{}），补格只改版本已有的交易日",
                    days.len(),
                    listed(days)
                )
            }
            Stop::StalePlan { planned, current } => write!(
                f,
                "合并按版本 {planned} 计算，但数据目录已经是版本 {current}，请重新开始这次更新"
            ),
            Stop::Overrides { problem } => write!(f, "{problem}。改好后再运行一次刚才的建库、更新、补格或重新计算"),
            Stop::OtherFormat { path, found, reads } if *found < u64::from(*reads) => write!(
                f,
                "这个数据目录是旧格式（{} 是格式 {found}，这个 WeQuant 读写格式 {reads}），不能在上面更新：请重新导出，或者选一个空文件夹重新建库",
                path.display()
            ),
            Stop::OtherFormat { path, found, reads } => write!(
                f,
                "这个数据目录是更新的 WeQuant 写的（{} 是格式 {found}，这个 WeQuant 读写格式 {reads}），不能在上面更新：请先更新 WeQuant",
                path.display()
            ),
            Stop::NoManifest { root } => write!(
                f,
                "数据文件夹 {} 里有数据，但是 manifest.json 不见了，分不出哪些数据要保留：请先从备份恢复 manifest.json；确定不要这些数据，就换一个空文件夹重新建库",
                root.display()
            ),
            Stop::Linked { path } => write!(
                f,
                "{} 是指向别处的链接，这样的数据文件夹只能读，不能更新或清理，以免改动或删掉别处的文件：请把链接换成它指向的文件或文件夹本身",
                path.display()
            ),
            Stop::NoFactors => write!(
                f,
                "你导入的股票没有一只能接上 BaoStock 的新数据：它们没有复权因子，或者 BaoStock 没有它们（比如北京的股票）。\
                 没有因子硬接上去，复权价会在接缝处跳一下，涨跌幅就算错了。要接着更新，请给日线文件加上 factor 列（后复权因子），再导入到一个空文件夹"
            ),
            Stop::NotJoined { stocks } => write!(
                f,
                "你导入的数据接不上 BaoStock 的新数据：对了 {stocks} 只股票，BaoStock 给的前收盘价和你最后一天的收盘价都对不上。\
                 多半是文件里用了复权价，或者最后几天的数据不全。请换成不复权的价格，再导入到一个空文件夹"
            ),
        }?;
        f.write_str("；数据库没有改动")
    }
}

/// A merge's failure: a stop, or the store refusing to read or write (a held write lock among them).
#[derive(Debug)]
pub enum MergeError {
    Stop(Stop),
    Store(wq_store::Error),
}

impl fmt::Display for MergeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MergeError::Stop(stop) => stop.fmt(f),
            MergeError::Store(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for MergeError {}

impl From<Stop> for MergeError {
    fn from(stop: Stop) -> MergeError {
        MergeError::Stop(stop)
    }
}

impl From<wq_store::Error> for MergeError {
    fn from(error: wq_store::Error) -> MergeError {
        match error {
            wq_store::Error::OtherFormat { path, found, reads, .. } => Stop::OtherFormat { path, found, reads }.into(),
            wq_store::Error::NoManifest { root } => Stop::NoManifest { root }.into(),
            wq_store::Error::Linked { path } => Stop::Linked { path }.into(),
            error => MergeError::Store(error),
        }
    }
}

pub type Result<T> = std::result::Result<T, MergeError>;

/// Up to five days, then how many more.
fn listed(days: &[i32]) -> String {
    let shown: Vec<String> = days.iter().take(5).map(|&d| iso(d)).collect();
    let more = days.len().saturating_sub(5);
    if more > 0 {
        format!("{} 等，另有 {more} 天", shown.join("、"))
    } else {
        shown.join("、")
    }
}
