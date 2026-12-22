//! strategy templates (wequant/service/templates.py, S3.8): starting points for a new strategy, built from prices and
//! volumes only, each with a plain Chinese name and what it does, when it may work and when it may not; no returns are
//! promised or shown.

use wq_core::strategy::Strategy;
use wq_core::strategy::summary::{sentence, summary};

use crate::Context;
use crate::json::{JsonValue, form_of};
use crate::models::{Template, Templates, TemplatesRequest};
use crate::operations::Answer;
use crate::ops::strategies::spec_of;

/// The templates in the order to show: id, Chinese name, description and form.
const TEMPLATES: &[(&str, &str, &str, &str)] = &[
    (
        "momentum",
        "20 日动量",
        "买入最近 20 个交易日涨得最多的 20 只股票，每周调仓。趋势延续的行情里可能有效；行情突然反转时，前面涨得多的股票往往跌得也多。",
        r#"{
  "pool": {"exclude_st": true, "exclude_delisting": true, "min_list_days": 60},
  "factors": [
    {"name": "20 日涨跌幅", "expr": ["SUB", ["DIV", "adj_close", ["REF", "adj_close", 20]], 1]}
  ],
  "top_n": 20,
  "period": "week"
}"#,
    ),
    (
        "low_volatility",
        "低波动",
        "买入最近 60 个交易日涨跌最平稳的 30 只股票，每月调仓。市场震荡或下跌时可能更抗跌；单边快速上涨的行情里往往涨得比大盘慢。",
        r#"{
  "pool": {"exclude_st": true, "exclude_delisting": true, "min_list_days": 120},
  "factors": [
    {"name": "60 日波动率", "expr": ["STD", ["SUB", ["DIV", "adj_close", ["REF", "adj_close", 1]], 1], 60], "prefer": "low"}
  ],
  "top_n": 30,
  "period": "month"
}"#,
    ),
    (
        "short_reversal",
        "短期反转",
        "在成交比较活跃的股票里，买入最近 5 个交易日跌得最多的 20 只，每周调仓，等短期超跌后的反弹。震荡市里可能有效；遇到一路下跌的股票会继续亏，换手也比较高。",
        r#"{
  "pool": {"exclude_st": true, "exclude_delisting": true, "min_list_days": 60},
  "filters": [
    {"name": "成交活跃", "expr": ["GT", ["MA", "amount", 20], 50000000.0]}
  ],
  "factors": [
    {"name": "5 日涨跌幅", "expr": ["SUB", ["DIV", "adj_close", ["REF", "adj_close", 5]], 1], "prefer": "low"}
  ],
  "top_n": 20,
  "period": "week"
}"#,
    ),
    (
        "liquid_momentum",
        "成交活跃的动量股",
        "先挑出最近 20 个交易日平均成交额超过 1 亿元的股票，再买其中最近 60 个交易日涨得最多的 20 只，每周调仓。只买成交活跃的股票，买卖更容易成交；趋势反转时一样会回撤。",
        r#"{
  "pool": {"exclude_st": true, "exclude_delisting": true, "min_list_days": 60},
  "filters": [
    {"name": "日均成交额过亿", "expr": ["GT", ["MA", "amount", 20], 100000000.0]}
  ],
  "factors": [
    {"name": "60 日涨跌幅", "expr": ["SUB", ["DIV", "adj_close", ["REF", "adj_close", 60]], 1]}
  ],
  "top_n": 20,
  "period": "week"
}"#,
    ),
    (
        "trend_momentum",
        "长期均线之上的动量股",
        "只看收盘价在 120 日均线之上的股票，买其中最近 20 个交易日涨得最多的 20 只，每周调仓。均线把处在下跌趋势里的股票挡在外面；行情来回震荡时可能频繁进出。",
        r#"{
  "pool": {"exclude_st": true, "exclude_delisting": true, "min_list_days": 60},
  "filters": [
    {"name": "在 120 日均线之上", "expr": ["GT", "adj_close", ["MA", "adj_close", 120]]}
  ],
  "factors": [
    {"name": "20 日涨跌幅", "expr": ["SUB", ["DIV", "adj_close", ["REF", "adj_close", 20]], 1]}
  ],
  "top_n": 20,
  "period": "week"
}"#,
    ),
    (
        "csi300_low_volatility",
        "沪深300里的低波动",
        "在沪深300成分股里，买最近 60 个交易日涨跌最平稳的 30 只，每月调仓。大盘股成交活跃、波动较小；市场偏爱小盘股或单边上涨时可能落后。",
        r#"{
  "pool": {"index": "000300.SH", "exclude_st": true, "exclude_delisting": true},
  "factors": [
    {"name": "60 日波动率", "expr": ["STD", ["SUB", ["DIV", "adj_close", ["REF", "adj_close", 1]], 1], 60], "prefer": "low"}
  ],
  "top_n": 30,
  "period": "month"
}"#,
    ),
];

/// The strategy templates, each a whole valid strategy with its summary.
pub fn strategy_templates(_: TemplatesRequest, _: &Context) -> Answer<Templates> {
    let template = |&(id, name, description, form): &(&str, &str, &str, &str)| {
        let form = form_of(&JsonValue::parse(form).expect("a template is JSON"));
        let strategy = Strategy::from_form(&form).expect("a template is a valid strategy");
        Ok(Template {
            id: id.into(),
            name: name.into(),
            description: description.into(),
            strategy: spec_of(&strategy)?,
            summary: sentence(&summary(&strategy)),
        })
    };
    Ok(Templates {
        rows: TEMPLATES.iter().map(template).collect::<Answer<_>>()?,
    })
}
