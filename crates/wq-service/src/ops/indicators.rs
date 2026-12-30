//! expr indicators (wequant/service/indicators.py): every indicator a condition or a factor can use, in Chinese, with
//! the days the data has for it: the panel fields of the expressions' vocabulary, and the common indicators built from
//! them.

use wq_core::expr::vocab::{self, FAMILIES, FIELDS, stored_as};
use wq_core::expr::{Expr, Kind, fields, lookback};
use wq_store::scope::LEGACY;
use wq_store::{Store, views};

use super::data::{day_of, kept, reading};
use super::expr::{kind, parse};
use super::homes::home;
use crate::Context;
use crate::models::{
    ExprKind, Indicator, IndicatorCategory as Category, IndicatorUnit as Unit, Indicators, IndicatorsRequest,
};
use crate::operations::Answer;
use crate::types::{Date, IndicatorForm};

/// Name, Chinese name, unit, category and one sentence of each field, in the page's order.
const TEXTS: [(&str, &str, Unit, Category, &str); 36] = [
    ("open", "开盘价", Unit::Yuan, Category::Price, "当天的开盘价，不复权"),
    ("high", "最高价", Unit::Yuan, Category::Price, "当天的最高价，不复权"),
    ("low", "最低价", Unit::Yuan, Category::Price, "当天的最低价，不复权"),
    ("close", "收盘价", Unit::Yuan, Category::Price, "当天的收盘价，不复权"),
    (
        "preclose",
        "前收盘价",
        Unit::Yuan,
        Category::Price,
        "交易所公布的前收盘价，用来算涨跌幅和涨跌停价",
    ),
    ("volume", "成交量", Unit::Shares, Category::Volume, "当天成交的股数"),
    (
        "amount",
        "成交额",
        Unit::Yuan,
        Category::Volume,
        "当天成交的金额；个别日子可能没有这项数据",
    ),
    (
        "adj_open",
        "后复权开盘价",
        Unit::Yuan,
        Category::AdjustedPrice,
        "按后复权调整过的开盘价，跨过除权日也能直接比较",
    ),
    (
        "adj_high",
        "后复权最高价",
        Unit::Yuan,
        Category::AdjustedPrice,
        "按后复权调整过的最高价",
    ),
    (
        "adj_low",
        "后复权最低价",
        Unit::Yuan,
        Category::AdjustedPrice,
        "按后复权调整过的最低价",
    ),
    (
        "adj_close",
        "后复权收盘价",
        Unit::Yuan,
        Category::AdjustedPrice,
        "按后复权调整过的收盘价，算涨跌幅时用它",
    ),
    (
        "adj_preclose",
        "后复权前收盘价",
        Unit::Yuan,
        Category::AdjustedPrice,
        "按后复权调整过的前收盘价",
    ),
    (
        "factor",
        "复权因子",
        Unit::Ratio,
        Category::AdjustedPrice,
        "后复权因子：后复权价等于原始价乘以它",
    ),
    (
        "limit_up_price",
        "涨停价",
        Unit::Yuan,
        Category::Limit,
        "按当天的涨跌幅规则算出的涨停价",
    ),
    (
        "limit_down_price",
        "跌停价",
        Unit::Yuan,
        Category::Limit,
        "按当天的涨跌幅规则算出的跌停价",
    ),
    ("limit_up", "收盘涨停", Unit::Bool, Category::Limit, "收盘价等于涨停价"),
    (
        "limit_down",
        "收盘跌停",
        Unit::Bool,
        Category::Limit,
        "收盘价等于跌停价",
    ),
    (
        "limit_locked",
        "一字板",
        Unit::Bool,
        Category::Limit,
        "全天最高价等于最低价，并且收在涨停或跌停",
    ),
    (
        "limit_known",
        "涨跌停已知",
        Unit::Bool,
        Category::Limit,
        "当天的涨跌幅规则是已知的；不知道时涨停、跌停都读作否",
    ),
    ("st", "ST", Unit::Bool, Category::Status, "当天被实施风险警示（ST）"),
    (
        "delisting",
        "退市整理期",
        Unit::Bool,
        Category::Status,
        "处于退市整理期：简称带“退”的股票退市前最后一段交易日",
    ),
    (
        "st_known",
        "ST 状态已知",
        Unit::Bool,
        Category::Status,
        "当天是不是 ST 有记录；没有记录时 ST 读作否",
    ),
    (
        "list_days",
        "上市交易日数",
        Unit::TradingDays,
        Category::Listing,
        "从上市第一天算起已经交易的天数，当天也算",
    ),
    (
        "board@main",
        "主板",
        Unit::Bool,
        Category::Classification,
        "沪深主板的股票",
    ),
    (
        "board@chinext",
        "创业板",
        Unit::Bool,
        Category::Classification,
        "创业板的股票",
    ),
    (
        "board@star",
        "科创板",
        Unit::Bool,
        Category::Classification,
        "科创板的股票",
    ),
    (
        "board@bse",
        "北交所板块",
        Unit::Bool,
        Category::Classification,
        "北京证券交易所的股票（暂时没有数据）",
    ),
    (
        "exchange@SH",
        "上交所",
        Unit::Bool,
        Category::Classification,
        "在上海证券交易所上市",
    ),
    (
        "exchange@SZ",
        "深交所",
        Unit::Bool,
        Category::Classification,
        "在深圳证券交易所上市",
    ),
    (
        "exchange@BJ",
        "北交所",
        Unit::Bool,
        Category::Classification,
        "在北京证券交易所上市（暂时没有数据）",
    ),
    (
        "member@000300.SH",
        "沪深300成分",
        Unit::Bool,
        Category::Membership,
        "当天是沪深300指数的成分股",
    ),
    (
        "member@000905.SH",
        "中证500成分",
        Unit::Bool,
        Category::Membership,
        "当天是中证500指数的成分股",
    ),
    (
        "member@000906.SH",
        "中证800成分",
        Unit::Bool,
        Category::Membership,
        "当天是中证800指数的成分股；旧选项，不再更新",
    ),
    (
        "member@000852.SH",
        "中证1000成分",
        Unit::Bool,
        Category::Membership,
        "当天是中证1000指数的成分股；旧选项，不再更新",
    ),
    (
        "member@000985.SH",
        "中证全指成分",
        Unit::Bool,
        Category::Membership,
        "当天是中证全指的成分股；旧选项，不再更新",
    ),
    (
        "turn",
        "换手率",
        Unit::Percent,
        Category::Volume,
        "当天的换手率，按流通股本算，单位是 %，5 就是 5%，和公式里的 HSL 一样。没有数据的日子不算 0，条件不成立",
    ),
];

/// Why a version without any turnover rate does not offer it.
const NO_TURNOVER: &str = "这份数据没有换手率：自己的数据要有 turn 这一列；从 BaoStock 更新的日子会有";

/// Empty until the BaoStock merge (S2.4b) fills daily_status.
const NEEDS_MERGE: [&str; 2] = ["st", "st_known"];

/// An indicator built from the fields: id, Chinese name, unit, category, one sentence and its form in JSON.
type Derived = (String, String, Unit, Category, String, String);

fn derived() -> Vec<Derived> {
    let change = |n: u32| format!(r#"["SUB",["DIV","adj_close",["REF","adj_close",{n}]],1]"#);
    let mut found = Vec::new();
    for n in [5, 20, 60, 120] {
        found.push((
            format!("change_{n}"),
            format!("{n} 日涨跌幅"),
            Unit::Fraction,
            Category::Momentum,
            format!("后复权收盘价相对 {n} 个交易日前的涨跌"),
            change(n),
        ));
    }
    for n in [20, 60] {
        found.push((
            format!("volatility_{n}"),
            format!("{n} 日波动率"),
            Unit::Fraction,
            Category::Volatility,
            format!("最近 {n} 个交易日日涨跌幅的标准差"),
            format!(r#"["STD",{},{n}]"#, change(1)),
        ));
    }
    for n in [20, 60] {
        found.push((
            format!("avg_amount_{n}"),
            format!("{n} 日平均成交额"),
            Unit::Yuan,
            Category::Volume,
            format!("最近 {n} 个交易日成交额的平均值"),
            format!(r#"["MA","amount",{n}]"#),
        ));
    }
    found.push((
        "avg_turn_20".into(),
        "20 日平均换手率".into(),
        Unit::Percent,
        Category::Volume,
        "最近 20 个交易日换手率的平均值；有一天没有换手率就没有值".into(),
        r#"["MA","turn",20]"#.into(),
    ));
    for n in [20, 60, 120] {
        found.push((
            format!("vs_ma_{n}"),
            format!("相对 {n} 日均线"),
            Unit::Fraction,
            Category::Trend,
            format!("后复权收盘价高出 {n} 日均线的比例，低于均线时为负"),
            format!(r#"["SUB",["DIV","adj_close",["MA","adj_close",{n}]],1]"#),
        ));
    }
    for n in [60, 250] {
        found.push((
            format!("from_high_{n}"),
            format!("距 {n} 日最高"),
            Unit::Fraction,
            Category::Trend,
            format!("后复权收盘价比最近 {n} 个交易日的最高价低多少，创新高时为 0"),
            format!(r#"["SUB",["DIV","adj_close",["HHV","adj_high",{n}]],1]"#),
        ));
    }
    found
}

/// The first and the last day of something, if it has any.
type Span = Option<(i32, i32)>;

/// The days a version has: of its bars, its turnover rates, its daily_status rows and each index's members, and its
/// trading days.
#[derive(Default)]
struct Spans {
    bars: Span,
    turnover: Span,
    daily_status: Span,
    members: Vec<(&'static str, Span)>,
    calendar: Vec<i32>,
}

impl Spans {
    /// Whether the data has bars and no turnover rate: files of one's own may.
    fn lack_turnover(&self) -> bool {
        self.bars.is_some() && self.turnover.is_none()
    }
}

/// Every indicator a condition or a factor can use, with the days the data has for it: none without data, and for a
/// version that is not kept.
pub fn expr_indicators(request: IndicatorsRequest, context: &Context) -> Answer<Indicators> {
    let (home, _) = home(context)?;
    let store = kept(&home, request.data_version)?;
    let spans = match &store {
        Some(store) => reading(&home, store, spans)?,
        None => Spans::default(),
    };
    let mut rows: Vec<Indicator> = TEXTS.iter().map(|text| field(text, &spans)).collect();
    for indicator in derived() {
        rows.push(built(indicator, &spans)?);
    }
    Ok(Indicators {
        data_version: store.as_ref().map(|store| store.id() as i64),
        data_version_name: store.as_ref().map(|store| store.doc().name.clone()),
        rows,
    })
}

fn spans(store: &Store) -> wq_store::Result<Spans> {
    let members = vocab::INDEXES.iter();
    Ok(Spans {
        bars: views::field_span::<i32>(store, "close")?,
        turnover: views::field_span::<f64>(store, "turn")?,
        daily_status: views::field_span::<i8>(store, "tradestatus")?,
        members: members
            .map(|&index| Ok((index, views::index_span(store, stored_as(index))?)))
            .collect::<wq_store::Result<_>>()?,
        calendar: store.calendar().to_vec(),
    })
}

fn field(&(name, label, unit, category, help): &(&str, &str, Unit, Category, &str), spans: &Spans) -> Indicator {
    let member = name.strip_prefix("member@");
    let missing = name == "turn" && spans.lack_turnover();
    let (first, last) = days(span_of(name, member, spans));
    Indicator {
        id: name.to_string(),
        form: IndicatorForm::Name(name.to_string()),
        label: label.to_string(),
        unit,
        category,
        help: help.to_string(),
        kind: kind_of(name),
        available: !missing,
        reason: missing.then(|| NO_TURNOVER.to_string()),
        needs_merge: NEEDS_MERGE.contains(&name),
        legacy: member.is_some_and(|index| LEGACY.contains(&index)),
        first,
        last,
    }
}

/// A field's kind; a planned one, which the vocabulary does not have, is a number.
fn kind_of(name: &str) -> ExprKind {
    let family = name.split_once('@').map_or("", |(family, _)| family);
    let fields = FIELDS.iter().filter(|(field, _)| *field == name).map(|&(_, kind)| kind);
    let families = FAMILIES
        .iter()
        .filter(|(known, ..)| *known == family)
        .map(|&(_, kind, _)| kind);
    kind(fields.chain(families).next().unwrap_or(Kind::Num))
}

fn built((id, label, unit, category, help, form): Derived, spans: &Spans) -> Answer<Indicator> {
    let expr = parse(&form)?;
    let of_turnover = fields(&expr).contains("turn");
    let missing = of_turnover && spans.lack_turnover();
    let span = if of_turnover { spans.turnover } else { spans.bars };
    let (first, last) = shifted(span, &spans.calendar, &expr);
    Ok(Indicator {
        id,
        form: serde_json::from_str(&expr.key()).expect("a key is JSON"),
        label,
        unit,
        category,
        help,
        kind: kind(expr.kind()),
        available: !missing,
        reason: missing.then(|| NO_TURNOVER.to_string()),
        needs_merge: false,
        legacy: false,
        first,
        last,
    })
}

/// The days the data has for an available field.
fn span_of(name: &str, member: Option<&str>, spans: &Spans) -> Span {
    if let Some(index) = member {
        return spans.members.iter().find(|(known, _)| *known == index)?.1;
    }
    match name {
        "st" | "st_known" => spans.daily_status,
        "turn" => spans.turnover,
        _ => spans.bars,
    }
}

fn days(span: Span) -> (Option<Date>, Option<Date>) {
    (span.map(|(first, _)| day_of(first)), span.map(|(_, last)| day_of(last)))
}

/// The days of span for expr, their first moved on by the trading days it looks back: its first day with a value, None
/// where the data ends before it.
fn shifted(span: Span, calendar: &[i32], expr: &Expr) -> (Option<Date>, Option<Date>) {
    let Some((first, last)) = span else {
        return (None, None);
    };
    let from = calendar.partition_point(|&day| day < first);
    let reach = usize::try_from(lookback(expr).unwrap_or(0)).unwrap_or(usize::MAX);
    let first = calendar.get(from.saturating_add(reach)).copied();
    (first.map(day_of), Some(day_of(last)))
}
