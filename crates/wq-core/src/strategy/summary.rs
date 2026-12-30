//! A strategy in one Chinese sentence (wequant/strategy/summary.py), fragment by fragment, each pointing at the fields
//! it describes.

use crate::strategy::form::Int;
use crate::strategy::market::MarketCondition;
use crate::strategy::section::weight_shares;
use crate::strategy::strategy::{Condition, Filter, SH_SZ, Stocks, Strategy};

const INDEX_NAMES: [(&str, &str); 5] = [
    ("000300.SH", "沪深300"),
    ("000905.SH", "中证500"),
    ("000906.SH", "中证800"),
    ("000852.SH", "中证1000"),
    ("000985.SH", "中证全指"),
];
const BOARD_NAMES: [(&str, &str); 3] = [("main", "主板"), ("chinext", "创业板"), ("star", "科创板")];
/// Each period after a count, and with every 1.
const PERIOD_NAMES: [(&str, &str, &str); 3] = [
    ("day", "个交易日", "每个交易日"),
    ("week", "周最后一个交易日", "每周最后一个交易日"),
    ("month", "个月最后一个交易日", "每月最后一个交易日"),
];

/// The fields of a strategy's form a fragment describes, each by its keys.
pub type Fields = Vec<Vec<&'static str>>;

/// One fragment: the fields it describes, its text without punctuation, and its numbers.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub loc: Fields,
    pub text: String,
    pub params: Vec<(String, Number)>,
}

/// A fragment's number; a date is its text.
#[derive(Clone, Debug, PartialEq)]
pub enum Number {
    Int(Int),
    Float(f64),
    Text(String),
}

impl Part {
    fn new(loc: &[&[&'static str]], text: impl Into<String>) -> Part {
        let loc = loc.iter().map(|keys| keys.to_vec()).collect();
        Part {
            loc,
            text: text.into(),
            params: Vec::new(),
        }
    }

    fn with(mut self, name: &str, number: Number) -> Part {
        self.params.push((name.into(), number));
        self
    }

    fn count(self, name: &str, n: &Int) -> Part {
        self.with(name, Number::Int(n.clone()))
    }
}

/// The fragments joined by commas, a parenthesised one attached to the one before, then a full stop.
pub fn sentence(parts: &[Part]) -> String {
    let mut text = String::new();
    for (i, part) in parts.iter().enumerate() {
        if i > 0 && !part.text.starts_with('（') {
            text.push('，');
        }
        text.push_str(&part.text);
    }
    text + "。"
}

/// The fragments of the sentence in order; unset and disabled items leave theirs out.
pub fn summary(s: &Strategy) -> Vec<Part> {
    let mut parts = vec![scope(s)];
    if let Some(boards) = &s.pool.boards {
        let names: Vec<&str> = boards.iter().map(|board| named(&BOARD_NAMES, board)).collect();
        parts.push(Part::new(&[&["pool", "boards"]], format!("（仅{}）", and(&names))));
    }
    parts.push(excluded(s));
    parts.push(filters(s));
    parts.extend(scoring(s));
    parts.push(holding(s));
    if let Some(rank) = &s.hold_rank {
        let text = format!("持有中的股票排名跌出前{rank}才卖出");
        parts.push(Part::new(&[&["hold_rank"]], text).count("hold_rank", rank));
    }
    parts.push(weighting(s));
    if let Some(most) = s.max_weight {
        let text = format!("单股不超过{}", percent(most));
        parts.push(Part::new(&[&["max_weight"]], text).with("max_weight", Number::Float(most)));
    }
    if let Some(band) = s.band {
        let text = format!("权重偏离超过{}才调整", percent(band));
        parts.push(Part::new(&[&["band"]], text).with("band", Number::Float(band)));
    }
    parts.push(rebalances(s));
    parts.extend(s.market().map(market));
    if let Some(anchor) = s.anchor {
        let text = format!("（指标从{}起算）", anchor.iso());
        parts.push(Part::new(&[&["anchor"]], text).with("anchor", Number::Text(anchor.iso())));
    }
    parts
}

fn scope(s: &Strategy) -> Part {
    let custom = s.universe.expr != *SH_SZ;
    if let Some(stocks) = &s.pool.stocks {
        return stock_list(stocks, custom);
    }
    match (s.pool.index.map(|index| named(&INDEX_NAMES, index)), custom) {
        (Some(index), true) => Part::new(
            &[&["pool", "index"], &["universe"]],
            format!("在{index}成分股中、满足自定义范围的股票里"),
        ),
        (Some(index), false) => Part::new(&[&["pool", "index"]], format!("在{index}成分股中")),
        (None, true) => Part::new(&[&["universe"]], "在自定义范围内"),
        (None, false) => Part::new(&[&["universe"]], "在沪深全部股票中"),
    }
}

fn stock_list(stocks: &Stocks, custom: bool) -> Part {
    let name = match stocks.pool_name.as_deref() {
        Some(name) if !name.is_empty() => format!("自定义股票池“{name}”"),
        _ => "自定义名单".to_string(),
    };
    let count = stocks.codes.len();
    let text = format!("在{name}（{count} 只）中");
    let part = if custom {
        Part::new(&[&["pool", "stocks"], &["universe"]], text + "、满足自定义范围的股票里")
    } else {
        Part::new(&[&["pool", "stocks"]], text)
    };
    part.with("stocks", Number::Int(Int::Small(count as i64)))
}

fn excluded(s: &Strategy) -> Part {
    let mut items = vec!["停牌股".to_string()];
    let mut loc: Vec<&[&'static str]> = Vec::new();
    if s.pool.exclude_st {
        items.push("ST 股".into());
        loc.push(&["pool", "exclude_st"]);
    }
    if s.pool.exclude_delisting {
        items.push("退市整理期的股票".into());
        loc.push(&["pool", "exclude_delisting"]);
    }
    if let Some(days) = &s.pool.min_list_days {
        items.push(format!("上市不足{days}个交易日的次新股"));
        loc.push(&["pool", "min_list_days"]);
    }
    let part = Part::new(&loc, format!("剔除{}", items.join("、")));
    match &s.pool.min_list_days {
        Some(days) => part.count("min_list_days", days),
        None => part,
    }
}

fn filters(s: &Strategy) -> Part {
    let names: Vec<String> = s.filters.iter().filter_map(filter_name).collect();
    let text = if names.is_empty() {
        "不设筛选条件".to_string()
    } else {
        format!("选出{}的股票", names.join("、"))
    };
    Part::new(&[&["filters"]], text)
}

/// An enabled filter's name: a condition's own, a group's enabled conditions joined; None for one that filters nothing.
fn filter_name(filter: &Filter) -> Option<String> {
    let enabled = |c: &&Condition| c.enabled;
    match filter {
        Filter::Condition(condition) => Some(condition).filter(enabled).map(|c| c.name.clone()),
        Filter::Group(group) if group.enabled => {
            let names: Vec<&str> = group
                .conditions
                .iter()
                .filter(enabled)
                .map(|c| c.name.as_str())
                .collect();
            let joined = names.join(if group.mode == "all" { "且" } else { "或" });
            (!names.is_empty()).then(|| format!("（{joined}）"))
        }
        Filter::Group(_) => None,
    }
}

/// None without an enabled factor.
fn scoring(s: &Strategy) -> Option<Part> {
    let shares = weight_shares(s);
    let high = |name: &str| s.factors.iter().any(|f| f.name == name && f.prefer == "high");
    let text = match shares.as_slice() {
        [] => return None,
        [(name, _)] if high(name) => name.clone(),
        [(name, _)] => format!("{name}（越小越好）"),
        _ => {
            let better = |name: &str| if high(name) { "越大越好" } else { "越小越好" };
            let items = shares
                .iter()
                .map(|(n, x)| format!("{n}（{}，{}）", percent(*x), better(n)));
            items.collect::<Vec<_>>().join("、")
        }
    };
    let part = Part::new(&[&["factors"]], format!("按{text}打分"));
    Some(
        shares
            .iter()
            .fold(part, |part, (name, share)| part.with(name, Number::Float(*share))),
    )
}

fn holding(s: &Strategy) -> Part {
    let Some(top) = &s.top_n else {
        return Part::new(&[&["top_n"]], "持有全部入选股票");
    };
    if s.backups == 0 {
        return Part::new(&[&["top_n"]], format!("持有前{top}只")).count("top_n", top);
    }
    let text = format!("持有前{top}只，备选{}只", s.backups);
    Part::new(&[&["top_n"], &["backups"]], text)
        .count("top_n", top)
        .count("backups", &s.backups)
}

fn weighting(s: &Strategy) -> Part {
    match s.weighting {
        "formula" => Part::new(&[&["weighting"], &["formula"]], "按公式加权"),
        "equal" => Part::new(&[&["weighting"]], "等权"),
        _ => Part::new(&[&["weighting"]], "按得分加权"),
    }
}

/// An index of INDEXES by its Chinese name.
pub fn index_name(code: &str) -> &'static str {
    named(&INDEX_NAMES, code)
}

fn market(market: &MarketCondition) -> Part {
    let then = match market.sells() {
        true => "全部卖出",
        false => "不买新的",
    };
    let text = format!("{}不满足大盘条件时{then}", index_name(market.index));
    Part::new(&[&["market"]], text)
}

fn rebalances(s: &Strategy) -> Part {
    let (_, after_a_count, every_one) = PERIOD_NAMES
        .iter()
        .find(|(period, ..)| *period == s.period)
        .expect("a period of PERIODS");
    let every = if s.every == 1 {
        every_one.to_string()
    } else {
        format!("每{}{after_a_count}", s.every)
    };
    Part::new(&[&["period"], &["every"]], every + "调仓").count("every", &s.every)
}

/// A share as a percentage with at most one decimal and no trailing zero: 0.15 -> 15%, 1/3 -> 33.3%.
fn percent(share: f64) -> String {
    let text = format!("{:.1}", share * 100.0);
    format!("{}%", text.trim_end_matches('0').trim_end_matches('.'))
}

fn and(names: &[&str]) -> String {
    match names {
        [one] => one.to_string(),
        [first @ .., last] => format!("{}和{last}", first.join("、")),
        [] => String::new(),
    }
}

fn named(names: &[(&'static str, &'static str)], code: &str) -> &'static str {
    names
        .iter()
        .find(|(c, _)| *c == code)
        .expect("a code the strategy's checks take")
        .1
}
