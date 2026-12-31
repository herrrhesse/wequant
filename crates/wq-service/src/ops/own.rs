//! data own-check | own-import: the user's own daily bars, from CSV files into a data root without data as its first
//! version (wq_data::own). What the files lack is told, and what does not work because of it.

use std::path::{Path, PathBuf};

use wq_data::merge::own_until;
use wq_data::own::{self, Check, Failure, Kind, Lacks, Problem, Refused, Rule, Unfit};
use wq_data::update::today;
use wq_store::Store;

use super::data::{day_of, open};
use super::folder_check::unreadable;
use super::homes::{home, refusal};
use super::source::Job;
use super::update::{self, disk_failed, failed, refused};
use crate::Context;
use crate::folders::{self, Holds};
use crate::jobs::interrupted;
use crate::models::{
    ErrorBody, OwnCaveat, OwnCaveatKind, OwnCheck, OwnExample, OwnFile, OwnFileKind, OwnImported, OwnProblem,
    OwnRequest, OwnRule,
};
use crate::operations::Answer;
use crate::types::Exit;

/// The code of what cannot be done with the user's own data.
pub(super) const OWN_DATA: &str = "own_data";

/// What the files hold and break, without writing anything; it ends once its caller does not wait for it any more.
pub fn data_own_check(request: OwnRequest, context: &Context) -> Answer<OwnCheck> {
    let mut go_on = |_| context.is_wanted().then_some(()).ok_or(Failure::Stopped);
    let check = own::check(&paths(&request), today(update::now(context)), &mut go_on).map_err(not_read)?;
    let day = |day: Option<&i32>| day.map(|&day| day_of(day));
    Ok(OwnCheck {
        ok: check.unfit.is_none(),
        reason: check.unfit.map(|unfit| why_unfit(unfit, &check)),
        files: check.files.iter().map(file).collect(),
        rows: check.rows as i64,
        suspended: check.suspended as i64,
        codes: check.stocks() as i64,
        days: check.calendar.len() as i64,
        first: day(check.calendar.first()),
        last: day(check.calendar.last()),
        optional: check.optional.iter().map(|column| column.to_string()).collect(),
        problems: problems(&check),
        caveats: caveats(&check),
    })
}

/// Import them into the data root, which must have no data, as its first version. A cancel before that is written
/// leaves nothing.
pub fn data_own_import(request: OwnRequest, context: &Context) -> Answer<OwnImported> {
    let (home, _) = home(context)?;
    without_data(&home)?;
    let imported = own::import(&home, &paths(&request), update::now(context), Job::of(&home, context));
    let imported = imported.map_err(|failure| match failure {
        Failure::Version(failure) => not_written(&home, failure),
        failure => not_read(failure),
    })?;
    let store = open(&home, Some(imported.version as i64))?;
    let days = store.calendar();
    Ok(OwnImported {
        version: imported.version as i64,
        version_name: store.doc().name.clone(),
        days: days.len() as i64,
        codes: store.codes().len() as i64,
        first: day_of(days[0]),
        last: day_of(days[days.len() - 1]),
        issues: imported.issues as i64,
        problems: problems(&imported.check),
        caveats: caveats(&imported.check),
    })
}

/// Refuses what BaoStock's data can do and the user's own cannot, with what the user is told then.
pub(super) fn not_with_own(store: &Store, hint: &str) -> Answer<()> {
    match own_until(store.doc()) {
        None => Ok(()),
        Some(_) => Err(refused(
            Exit::Usage,
            OWN_DATA,
            "the data is the user's own".into(),
            hint.into(),
        )),
    }
}

fn paths(request: &OwnRequest) -> Vec<PathBuf> {
    request.paths.iter().map(PathBuf::from).collect()
}

/// Refuses a data root that has data, or something of WeQuant's that an import would mix with.
fn without_data(home: &Path) -> Answer<()> {
    let mut refusal = match folders::holds(home) {
        Ok(Holds::Missing | Holds::Empty | Holds::Other) => return Ok(()),
        Ok(Holds::AppData) => refused(
            Exit::Usage,
            "store_exists",
            format!("{} has data already", home.display()),
            "这个数据文件夹里已经有数据，自己的数据只能导入到空的文件夹：请换一个空的文件夹再导入".into(),
        ),
        Ok(Holds::UnfinishedBuild(_)) => refused(
            Exit::Usage,
            "data_root_incomplete",
            format!("{}: its first build has not ended", home.display()),
            "这个文件夹里有一次没有做完的建库：请接着把它建完，或者换一个空的文件夹再导入".into(),
        ),
        Ok(holds) => refusal(home, &holds, true),
        Err(why) => unreadable(home, why),
    };
    for detail in &mut refusal.detail {
        detail.loc.clear(); // no field of the request names the folder
    }
    Err(refusal)
}

/// Why the files were not read, or do not do.
fn not_read(failure: Failure) -> ErrorBody {
    let hint = match &failure {
        Failure::Stopped => return interrupted(),
        Failure::Refused(Refused::Io { path, error }) => {
            let error = std::io::Error::new(error.kind(), error.to_string());
            return at_paths(disk_failed(path, error));
        }
        Failure::Refused(refused) => why_refused(refused),
        Failure::Unfit(unfit) => unfit_in_short(*unfit),
        Failure::Version(failure) => format!("{failure:?}"), // a check makes no version
    };
    let (exit, code, message) = match &failure {
        Failure::Refused(refused @ Refused::Missing(_)) => (Exit::NotFound, "no_file", refused.to_string()),
        Failure::Refused(refused) => (Exit::Usage, "bad_file", refused.to_string()),
        _ => (Exit::Usage, "bad_file", "the files cannot be imported".to_string()),
    };
    at_paths(refused(exit, code, message, hint))
}

fn at_paths(mut failure: ErrorBody) -> ErrorBody {
    for detail in &mut failure.detail {
        detail.loc = vec!["paths".into()];
    }
    failure
}

fn not_written(home: &Path, failure: wq_data::update::Failure) -> ErrorBody {
    let mut failure = failed(home, failure, "导入");
    for detail in failure.detail.iter_mut().filter(|detail| detail.code == "no_space") {
        detail.hint = Some("磁盘满了，数据没有导入；腾出空间后再导入一次".into());
    }
    failure
}

fn why_refused(refused: &Refused) -> String {
    let name = |path: &Path| {
        path.file_name()
            .unwrap_or(path.as_os_str())
            .to_string_lossy()
            .into_owned()
    };
    match refused {
        Refused::Missing(path) => format!("找不到 {}，它可能被移走、改名或者删掉了：请重新选择", path.display()),
        Refused::Parquet(path) => format!(
            "{} 是 Parquet 文件，这里只能导入 CSV 文件：请先把它另存为 CSV，再重新选择",
            name(path)
        ),
        Refused::Encoding { path, line } => format!(
            "{} 从第 {line} 行起读不出文字，它既不是 UTF-8 也不是 GBK 编码：请用原来的软件把它另存为 UTF-8 编码的 CSV，再重新选择",
            name(path)
        ),
        Refused::Changed(path) => format!("{} 在读的时候被改动了：请等它写完，再来一次", name(path)),
        Refused::Io { path, error } => format!("{} 读不出来：{error}", name(path)),
    }
}

fn unfit_in_short(unfit: Unfit) -> String {
    match unfit {
        Unfit::NoBarFile => "没有找到日线文件。日线要放在 CSV 文件里，第一行是列名，要有 code、date、open、high、low、\
                             close、volume、amount 这几列"
            .into(),
        Unfit::MissingColumns => "日线文件缺了必需的列：请补上以后再导入".into(),
        Unfit::NoBars => "没有一行能导入：代码、日期或数字读不出来，或者都不是 A 股，或者都没有成交".into(),
        Unfit::TooManyDropped(rows) => {
            format!("有 {rows} 行读不出来，多半是整个文件的写法不对：请看下面的例子，改好以后再导入")
        }
    }
}

/// With the columns that each file lacks.
fn why_unfit(unfit: Unfit, check: &Check) -> String {
    let lacking = check.problems.get(&Rule::MissingColumns);
    let Some(problem) = lacking.filter(|_| unfit == Unfit::MissingColumns) else {
        return unfit_in_short(unfit);
    };
    let first = &problem.examples[0].file;
    let columns: Vec<&str> = problem
        .examples
        .iter()
        .filter(|example| example.file == *first)
        .map(|example| example.text.as_str())
        .collect();
    let columns = columns.join("、");
    format!("{first} 缺了必需的列 {columns}：请补上以后再导入。如果它不是日线文件，请不要选它")
}

fn file(file: &own::File) -> OwnFile {
    OwnFile {
        name: file.name.clone(),
        kind: match file.kind {
            Kind::Bars => OwnFileKind::Bars,
            Kind::Securities => OwnFileKind::Securities,
            Kind::Other => OwnFileKind::Other,
        },
        rows: file.rows as i64,
    }
}

fn problems(check: &Check) -> Vec<OwnProblem> {
    let example = |example: &own::Example| OwnExample {
        file: example.file.clone(),
        line: example.line.map(|line| line as i64),
        text: example.text.clone(),
    };
    let told = |(rule, problem): (&Rule, &Problem)| OwnProblem {
        rule: named(*rule),
        kept: rule.keeps(),
        rows: problem.rows as i64,
        examples: problem.examples.iter().map(example).collect(),
    };
    check.problems.iter().map(told).collect()
}

fn named(rule: Rule) -> OwnRule {
    match rule {
        Rule::MissingColumns => OwnRule::MissingColumns,
        Rule::Unreadable => OwnRule::Unreadable,
        Rule::NotAStock => OwnRule::NotAStock,
        Rule::Duplicate => OwnRule::Duplicate,
        Rule::PriceOrder => OwnRule::PriceOrder,
        Rule::PriceDecimals => OwnRule::PriceDecimals,
        Rule::AveragePrice => OwnRule::AveragePrice,
        Rule::FactorGap => OwnRule::FactorGap,
    }
}

/// What the user is told of the data as it will be, most telling first; nothing of files that do not do.
fn caveats(check: &Check) -> Vec<OwnCaveat> {
    if check.unfit.is_some() {
        return Vec::new();
    }
    let Lacks {
        factor,
        st,
        turn,
        name,
        list_date,
        rows,
        with_rows_lacking,
        beijing,
        gap,
    } = &check.lacks;
    let of = |count: usize| match count == check.stocks() {
        true => "所有股票".to_string(),
        false => format!("{count} 只股票"),
    };
    let when = |count: &usize, text: String| (*count > 0).then_some(text);
    let told = [
        (
            OwnCaveatKind::Factor,
            when(
                factor,
                format!(
                    "{}没有复权因子（factor），价格只能按不复权的用：除权除息那天会像真的跌了一截，均线、涨跌幅和回测收益都会受影响。\
                     以后“更新到今天”也接不上它们，它们会停在导入的最后一天",
                    of(*factor)
                ),
            ),
        ),
        (
            OwnCaveatKind::Gap,
            gap.map(|(before, after)| {
                format!(
                    "{} 到 {} 之间，没有一只股票有数据，比最长的假期还长：很可能少了文件",
                    day_of(before),
                    day_of(after)
                )
            }),
        ),
        (
            OwnCaveatKind::MissingRows,
            when(
                rows,
                format!(
                    "{}在自己的第一天和最后一天之间缺了一些行，一共 {rows} 行。这些天按停牌算，不能买卖；如果是漏了，请补上再导入",
                    of(*with_rows_lacking)
                ),
            ),
        ),
        (
            OwnCaveatKind::St,
            when(
                st,
                format!(
                    "{}没有 ST 标记（st），不知道哪天是 ST，一律按不是 ST 算：涨跌停按普通股票的幅度，“剔除 ST”挡不住它们",
                    of(*st)
                ),
            ),
        ),
        (
            OwnCaveatKind::Turn,
            when(
                turn,
                format!(
                    "{}没有换手率（turn）：用到换手率的条件它们都不成立，也不能按它打分。“更新到今天”以后，新的日子会有",
                    of(*turn)
                ),
            ),
        ),
        (
            OwnCaveatKind::Name,
            when(
                name,
                format!(
                    "{}没有名称，页面上只显示代码，“剔除退市整理期”也认不出它们。“更新到今天”以后，BaoStock 有的会补上",
                    of(*name)
                ),
            ),
        ),
        (
            OwnCaveatKind::ListDate,
            when(
                list_date,
                format!(
                    "{}没有上市日期，按数据里的第一天算上市：“剔除次新股”会把老股票也当成新股挡掉一段时间；\
                     数据比别人开始得晚的，头几天按新股算涨跌停，可能没有涨跌停限制；\
                     数据比别人早结束的当成退市，回测里持仓按 0 元算，股票列表里写了上市日期的不会",
                    of(*list_date)
                ),
            ),
        ),
        (
            OwnCaveatKind::Members,
            Some("没有指数成分：选股范围不能用沪深300、中证500 这样的指数，请用全部股票或者自己的股票池".to_string()),
        ),
        (
            OwnCaveatKind::IndexBars,
            Some(
                "没有指数行情，回测要先不设基准（基准那一格留空），策略里也先不要用大盘条件：\
                 第一次“更新到今天”会把这段时间的指数行情补上，补上以后都能用"
                    .to_string(),
            ),
        ),
        (
            OwnCaveatKind::Beijing,
            when(
                beijing,
                format!(
                    "有 {beijing} 只北京的股票：BaoStock 没有它们的数据，“更新到今天”以后，它们会停在导入的最后一天"
                ),
            ),
        ),
        (
            OwnCaveatKind::NewStocks,
            Some("“更新到今天”只更新导入的这些股票，以后新上市的不会自己加进来：要加，请用“扩大数据范围”".to_string()),
        ),
    ];
    let told = told
        .into_iter()
        .filter_map(|(what, text)| Some(OwnCaveat { what, text: text? }));
    told.collect()
}
