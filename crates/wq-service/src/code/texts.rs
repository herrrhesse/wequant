//! The Chinese words strategy code-check's sentences are made of (service/code_texts.py, S4.9): a field's name by its
//! place, the keys and the choices a place has, a JSON value said in words.

use crate::json::{JsonValue, Object};
use crate::ops::labels::{
    BOARDS, GROUP_MODES, LEGACY_SCOPES, MARKET_ACTIONS, PERIOD_TEXT, PREFERS, REBALANCE_PERIODS, SCOPES, SELL_MODES,
    STRATEGY_FIELDS, WEIGHTINGS,
};
use crate::pyfmt::repr_float;
use crate::pyjson::{PyValue, dumps_scalar};
use crate::types::Loc;

/// The places that hold an expression (a field name, a list or a formula object), with the role a formula there is
/// compiled for.
const EXPRESSIONS: &[(&str, Option<&str>)] = &[
    ("universe", Some("universe")),
    ("filters[].expr", Some("condition")),
    ("filters[].conditions[].expr", Some("condition")),
    ("factors[].expr", None),
    ("formula", None),
    ("sell.sell_when.expr", Some("sell")),
    ("sell.keep_when.expr", Some("keep")),
    ("market.expr", Some("market")),
];

/// How STRATEGY_FIELDS names the place of any formula object.
const FORMULA: &str = "<formula>";

/// A key some exports and other tools put at the top, and what to do with it.
const WRAPPERS: &[(&str, &str)] = &[
    (
        "strategy",
        r#"代码只写策略本身：把 "strategy" 里面的内容拿出来作为整个代码"#,
    ),
    (
        "execution",
        r#"成交价格、手续费这些属于回测设置，不写在策略里：请删掉 "execution"，到回测页设置"#,
    ),
    ("name", r#"策略的名称不写在代码里：请删掉 "name"，保存时再填名称"#),
    ("note", r#"版本说明不写在代码里：请删掉 "note"，保存时再填"#),
    ("id", r#"策略编号不写在代码里：请删掉 "id""#),
];

/// What to do with a key at the top that a strategy never has.
pub fn wrapper_text(key: &str) -> Option<&'static str> {
    WRAPPERS.iter().find(|(name, _)| *name == key).map(|(_, text)| *text)
}

/// The role a formula at place is compiled for (None inside: a value); None where no expression belongs.
pub fn expression_role(place: &str) -> Option<Option<&'static str>> {
    EXPRESSIONS
        .iter()
        .find(|(name, _)| *name == place)
        .map(|(_, role)| *role)
}

/// loc as STRATEGY_FIELDS names places: list indices as [], a formula object's keys as <formula>.key.
pub fn place(loc: &[Loc]) -> String {
    let mut found = String::new();
    for step in loc {
        found = match step {
            Loc::Index(_) => found + "[]",
            Loc::Key(key) if expression_role(&found).is_some() => format!("{FORMULA}.{key}"),
            Loc::Key(key) if found.is_empty() => key.clone(),
            Loc::Key(key) => format!("{found}.{key}"),
        };
    }
    found
}

/// The field's Chinese name, else its key.
pub fn field_label(loc: &[Loc]) -> String {
    let place = place(loc);
    match STRATEGY_FIELDS.iter().find(|(path, ..)| *path == place) {
        Some((_, name, _)) => (*name).to_string(),
        None => loc.last().map_or("策略".into(), Loc::to_string),
    }
}

/// The field as a sentence names it: its key and its Chinese name, e.g. top_n（持有只数）.
pub fn field_words(loc: &[Loc]) -> String {
    let key = match loc {
        [] => return "策略".into(),
        [.., Loc::Key(key)] => key.clone(),
        [.., before, Loc::Index(_)] => before.to_string(),
        [Loc::Index(_)] => "第 1 项".into(),
    };
    let name = field_label(loc);
    if name == key { key } else { format!("{key}（{name}）") }
}

/// The models an object at place may be of.
fn models_at(place: &str) -> &'static [&'static str] {
    match place {
        "" => &["StrategySpec"],
        "filters[]" => &["ConditionSpec", "GroupSpec"],
        "filters[].conditions[]" | "sell.sell_when" | "sell.keep_when" => &["ConditionSpec"],
        "factors[]" => &["FactorSpec"],
        "pool" => &["PoolSpec"],
        "pool.stocks" => &["StocksSpec"],
        "sell" => &["SellSpec"],
        "market" => &["MarketSpec"],
        place if place == FORMULA || expression_role(place).is_some() => &["FormulaSpec"],
        _ => &[],
    }
}

/// The fields of a model with their schemas, in its order.
fn fields(model: &str) -> &'static Object {
    let fields = crate::schema::defs()[model].get("properties");
    fields.and_then(JsonValue::as_object).expect("a model has fields")
}

/// The schema of the field key of an object at place, and whether the object must have it.
pub fn field_at(place: &str, key: &str) -> (&'static JsonValue, bool) {
    let owner = models_at(place).iter().find(|model| fields(model).contains_key(key));
    let owner = owner.expect("a field of STRATEGY_FIELDS is a model's");
    let required = crate::schema::defs()[*owner]
        .get("required")
        .and_then(JsonValue::as_array);
    let required = required.into_iter().flatten().any(|name| name.as_str() == Some(key));
    (&fields(owner)[key], required)
}

/// The keys the object at loc may have, in the model's order.
pub fn keys_at(loc: &[Loc], object: &PyValue) -> Vec<&'static str> {
    let model = match models_at(&place(loc)) {
        [_, group] if object.get("conditions").is_some() => group,
        [model, ..] => model,
        [] => return Vec::new(),
    };
    fields(model)
        .keys()
        .map(String::as_str)
        .filter(|key| *key != "tree")
        .collect()
}

/// The key of keys at loc whose Chinese name is name, to read a key written in Chinese.
pub fn key_named(loc: &[Loc], keys: &[&'static str], name: &str) -> Option<&'static str> {
    let label = |key: &str| field_label(&[loc, &[key.into()]].concat());
    keys.iter().rev().find(|key| label(key) == name).copied()
}

/// The choices of the field at loc, each with its name.
pub fn choices(loc: &[Loc]) -> Vec<(&'static str, &'static str)> {
    choices_at(&place(loc))
}

/// The choices of the field at place, each with its name.
pub fn choices_at(place: &str) -> Vec<(&'static str, &'static str)> {
    let table = match place {
        "filters[].mode" => GROUP_MODES,
        "factors[].prefer" => PREFERS,
        "period" => REBALANCE_PERIODS,
        "weighting" => WEIGHTINGS,
        "pool.boards[]" => BOARDS,
        "sell.mode" => SELL_MODES,
        "market.otherwise" => MARKET_ACTIONS,
        "<formula>.period" => PERIOD_TEXT,
        "pool.index" | "market.index" => {
            let offered = SCOPES.iter().map(|&(code, name, ..)| (code, name));
            let all = offered.chain(LEGACY_SCOPES.iter().map(|&(code, name, _)| (code, name)));
            return all.filter(|(code, _)| code.contains('.')).collect();
        }
        _ => &[],
    };
    table.iter().map(|&(code, name, _)| (code, name)).collect()
}

/// The field's choices in words: day（每天）、week（每周）、month（每月）.
pub fn choices_text(loc: &[Loc]) -> String {
    let words: Vec<String> = choices(loc)
        .iter()
        .map(|(code, name)| format!("{code}（{name}）"))
        .collect();
    words.join("、")
}

/// A JSON value said in words: 文字 "5", 数字 5.0, true, 列表, 对象.
pub fn value_words(value: &PyValue) -> String {
    match value {
        PyValue::Null | PyValue::Bool(_) => dumps_scalar(value),
        PyValue::Str(text) if text.chars().count() <= 20 => format!("文字 \"{text}\""),
        PyValue::Str(text) => format!("文字 \"{}…\"", text.chars().take(20).collect::<String>()),
        PyValue::Int(n) => format!("数字 {n}"),
        PyValue::BigInt(digits) => format!("数字 {digits}"),
        PyValue::Float(x) => format!("数字 {}", repr_float(*x)),
        PyValue::List(_) => "列表".into(),
        PyValue::Dict(_) => "对象".into(),
    }
}

/// A JSON value as written, a list or an object in words.
pub fn shown(value: &PyValue) -> String {
    match value {
        PyValue::List(_) | PyValue::Dict(_) => value_words(value),
        scalar => dumps_scalar(scalar),
    }
}
