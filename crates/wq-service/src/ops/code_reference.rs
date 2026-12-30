//! strategy code-reference (wequant/service/code_reference.py, S4.9): every field of a strategy's JSON in Chinese, read
//! from the models' schemas, and complete examples that pass strategy code-check.

use wq_store::pytext::quoted;

use crate::Context;
use crate::code::texts::{choices_at, field_at};
use crate::json::JsonValue;
use crate::models::{CodeChoice, CodeExample, CodeField, CodeReference, CodeReferenceRequest, FieldType};
use crate::operations::Answer;
use crate::ops::formula_vocab;
use crate::ops::labels::{Entry, STRATEGY_FIELDS};

/// How an expression is written.
const EXPRESSIONS: &str = concat!(
    r#"表达式（条件、因子、权重公式、股票全集、卖出和不卖公式）有三种写法。推荐写公式对象 {"text": "CLOSE > MA(CLOSE, 20)", "period": "day"}："#,
    r#"text 是通达信写法的公式，多行时换行写成 \n；period 是公式读日线、周线还是月线（day、week、month），不写就是日线。也可以只写一个字段名，例如 "close"，"#,
    r#"表示这个数值本身：字符串只能是字段名，公式要用 {"text": …}，写成 "CLOSE / REF(CLOSE, 20)" 这样的字符串会被当成一个不存在的字段；"#,
    r#"或者写表达式树 ["GT", "close", ["MA", "close", 20]]，这是 wequant 内部的写法，一般不用手写。"#,
    "公式里的涨跌幅是小数，5% 写 0.05；换手率（公式里的 HSL，字段 turn）是百分数，5% 写 5。",
    "公式能用的函数和字段见公式说明（formula vocab）。",
);

/// How a strategy file holds one strategy or several (S4.10).
const FILES: &str = concat!(
    "策略文件就是普通的 JSON 文件（扩展名 .json，UTF-8）。一个策略时，文件内容可以是策略对象本身，和代码窗口里的文字一样，导入后是代码策略，名字取文件名；",
    "也可以是一个包装对象，带着名字和模式：",
    r#"{"name": 名字, "strategy": 策略对象, "mode": "form" 或 "code", "note": 说明, "history": [{"note": …, "strategy": …}]}，"#,
    "其中 mode、note、history 都可以不写，mode 不写就是 code，history 从旧到新排，不含当前版本。用代码写的策略单个导出时是前一种，用表单做的是后一种，",
    "所以再导入时名字不变，表单策略还能用表单改。多个策略时写成一个数组，每一项是策略对象本身（名字是“文件名 #序号”）或者包装对象。",
    "导入时先列出文件里的每个策略和它的检查结果，再选导入哪些；",
    "选中的有一个有错，就一个都不保存。一个文件最多 2 MB、500 个策略。以前导出的 .wqstrategy 文件照样能导入。",
);

/// What the examples of files show.
const FILE_ONE: &str = "文件内容就是策略对象本身，可以直接拖进代码窗口，也可以发给 agent 改。";
const FILE_MANY: &str = "第一项是策略对象本身；第二项是包装对象，带名字、模式、说明和一个历史版本。";

/// Each field with a small piece of JSON showing it.
const FIELD_EXAMPLES: &[(&str, &str)] = &[
    ("universe", r#""universe": {"text": "NOT EXCHANGE('BJ')"}"#),
    (
        "filters",
        r#""filters": [{"name": "站上均线", "expr": {"text": "CLOSE > MA(CLOSE, 20)"}}]"#,
    ),
    (
        "filters[]",
        r#"{"name": "量价", "mode": "any", "conditions": [{"name": "放量", "expr": {"text": "VOL > 2 * MA(VOL, 5)"}}]}"#,
    ),
    ("filters[].name", r#""name": "站上均线""#),
    ("filters[].expr", r#""expr": {"text": "CLOSE > MA(CLOSE, 20)"}"#),
    ("filters[].enabled", r#""enabled": false"#),
    (
        "filters[].conditions",
        r#""conditions": [{"name": "放量", "expr": {"text": "VOL > 2 * MA(VOL, 5)"}}]"#,
    ),
    ("filters[].mode", r#""mode": "any""#),
    (
        "filters[].conditions[]",
        r#"{"name": "放量", "expr": {"text": "VOL > 2 * MA(VOL, 5)"}}"#,
    ),
    ("filters[].conditions[].name", r#""name": "放量""#),
    (
        "filters[].conditions[].expr",
        r#""expr": {"text": "VOL > 2 * MA(VOL, 5)"}"#,
    ),
    ("filters[].conditions[].enabled", r#""enabled": false"#),
    (
        "factors",
        r#""factors": [{"name": "20 日涨幅", "expr": {"text": "C / REF(C, 20) - 1"}}]"#,
    ),
    (
        "factors[]",
        r#"{"name": "20 日涨幅", "expr": {"text": "C / REF(C, 20) - 1"}, "prefer": "high"}"#,
    ),
    ("factors[].name", r#""name": "20 日涨幅""#),
    ("factors[].expr", r#""expr": {"text": "C / REF(C, 20) - 1"}"#),
    ("factors[].prefer", r#""prefer": "low""#),
    ("factors[].weight", r#""weight": 2"#),
    ("factors[].enabled", r#""enabled": false"#),
    ("top_n", r#""top_n": 10"#),
    ("backups", r#""backups": 3"#),
    ("period", r#""period": "month""#),
    ("every", r#""every": 2"#),
    ("weighting", r#""weighting": "score""#),
    ("formula", r#""formula": {"text": "MA(AMOUNT, 20)"}"#),
    ("band", r#""band": 0.2"#),
    ("anchor", r#""anchor": "2024-01-02""#),
    ("hold_rank", r#""hold_rank": 15"#),
    ("max_weight", r#""max_weight": 0.1"#),
    ("pool", r#""pool": {"index": "000300.SH", "exclude_st": true}"#),
    ("pool.index", r#""index": "000905.SH""#),
    ("pool.boards", r#""boards": ["main", "chinext"]"#),
    ("pool.exclude_st", r#""exclude_st": true"#),
    ("pool.exclude_delisting", r#""exclude_delisting": true"#),
    ("pool.min_list_days", r#""min_list_days": 120"#),
    ("pool.stocks", r#""stocks": {"codes": ["600000.SH", "000001.SZ"]}"#),
    ("pool.stocks.codes", r#""codes": ["600000.SH", "000001.SZ"]"#),
    ("pool.stocks.pool_id", r#""pool_id": "p-1a2b3c4d""#),
    ("pool.stocks.pool_name", r#""pool_name": "自选""#),
    ("sell", r#""sell": {"stop_loss": 0.08}"#),
    ("sell.mode", r#""mode": "rules""#),
    ("sell.stop_loss", r#""stop_loss": 0.08"#),
    ("sell.take_profit", r#""take_profit": 0.2"#),
    ("sell.trailing_stop", r#""trailing_stop": 0.1"#),
    ("sell.max_hold_days", r#""max_hold_days": 20"#),
    (
        "sell.sell_when",
        r#""sell_when": {"name": "跌破均线", "expr": {"text": "CLOSE < MA(CLOSE, 10)"}}"#,
    ),
    ("sell.sell_when.name", r#""name": "跌破均线""#),
    ("sell.sell_when.expr", r#""expr": {"text": "CLOSE < MA(CLOSE, 10)"}"#),
    ("sell.sell_when.enabled", r#""enabled": false"#),
    (
        "sell.keep_when",
        r#""keep_when": {"name": "还在涨", "expr": {"text": "CLOSE > REF(CLOSE, 1)"}}"#,
    ),
    ("sell.keep_when.name", r#""name": "还在涨""#),
    ("sell.keep_when.expr", r#""expr": {"text": "CLOSE > REF(CLOSE, 1)"}"#),
    ("sell.keep_when.enabled", r#""enabled": false"#),
    ("sell.keep_over_stops", r#""keep_over_stops": true"#),
    ("sell.min_hold_days", r#""min_hold_days": 5"#),
    ("sell.cooldown_days", r#""cooldown_days": 10"#),
    (
        "market",
        r#""market": {"index": "000300.SH", "expr": {"text": "C > MA(C, 60)"}, "otherwise": "sell_all"}"#,
    ),
    ("market.index", r#""index": "000300.SH""#),
    ("market.expr", r#""expr": {"text": "C > MA(C, 60)"}"#),
    ("market.otherwise", r#""otherwise": "sell_all""#),
    ("market.enabled", r#""enabled": false"#),
    ("<formula>.text", r#""text": "N:=20;\nXG: CLOSE > MA(CLOSE, N);""#),
    ("<formula>.period", r#""period": "week""#),
    ("<formula>.tree", r#""tree": null"#),
];

/// The complete examples: id, title, what it does and its JSON text, a formula of formula vocab's written as
/// {its title}.
const EXAMPLES: &[(&str, &str, &str, &str)] = &[
    (
        "weekly-kdj-rules",
        "周线 KDJ 形态，按规则卖出",
        concat!(
            "每周最后一个交易日，选出周线 KDJ 形态成立的股票，按 20 日涨幅买前 10 只；买进后只按规则卖：周线 J 下穿 K、跌 8% 止损。KDJ 公式原样贴进来，它定义了变量 C，",
            "检查会提醒一句：之后 C 指这个变量，不再是收盘价，这里本来就是这个意思。",
        ),
        r#"{
  "filters": [
    {
      "name": "周线 KDJ 形态",
      "expr": {
        "text": "{周线 KDJ 形态}",
        "period": "week"
      }
    }
  ],
  "factors": [
    {
      "name": "20 日涨幅",
      "expr": {
        "text": "C / REF(C, 20) - 1"
      }
    }
  ],
  "top_n": 10,
  "period": "week",
  "pool": {
    "exclude_st": true,
    "min_list_days": 120
  },
  "sell": {
    "mode": "rules",
    "stop_loss": 0.08,
    "sell_when": {
      "name": "J 下穿 K",
      "expr": {
        "text": "{J 下穿 K}",
        "period": "week"
      }
    }
  }
}"#,
    ),
    (
        "momentum-multi",
        "沪深 300 多因子动量",
        "每月月末在沪深 300 成分股里，按 60 日涨幅（权重 2）和 20 日波动（越小越好）打分，等权买前 10 只，单股不超过 15%。",
        r#"{
  "factors": [
    {
      "name": "60 日涨幅",
      "expr": {
        "text": "C / REF(C, 60) - 1"
      },
      "weight": 2
    },
    {
      "name": "20 日波动",
      "expr": {
        "text": "STD(C / REF(C, 1) - 1, 20)"
      },
      "prefer": "low"
    }
  ],
  "top_n": 10,
  "period": "month",
  "max_weight": 0.15,
  "pool": {
    "index": "000300.SH",
    "exclude_st": true
  }
}"#,
    ),
    (
        "volume-price-any",
        "量价任一满足",
        "每周调仓：股价站上 20 日均线，并且放量或突破 60 日新高任一成立；按 5 日平均成交额排名买前 8 只，按总分加权。",
        r#"{
  "filters": [
    {
      "name": "站上均线",
      "expr": {
        "text": "CLOSE > MA(CLOSE, 20)"
      }
    },
    {
      "name": "量价",
      "mode": "any",
      "conditions": [
        {
          "name": "放量",
          "expr": {
            "text": "VOL > 2 * MA(VOL, 5)"
          }
        },
        {
          "name": "突破新高",
          "expr": {
            "text": "CLOSE >= HHV(HIGH, 60)"
          }
        }
      ]
    }
  ],
  "factors": [
    {
      "name": "5 日成交额",
      "expr": {
        "text": "MA(AMOUNT, 5)"
      }
    }
  ],
  "top_n": 8,
  "weighting": "score"
}"#,
    ),
    (
        "formula-weights",
        "按成交额加权，带止损",
        "每周调仓，买 20 日涨幅前 20 只，按 20 日平均成交额分配权重；已持有的偏离目标 20% 以上才调整，跌 10% 止损。",
        r#"{
  "factors": [
    {
      "name": "20 日涨幅",
      "expr": {
        "text": "C / REF(C, 20) - 1"
      }
    }
  ],
  "top_n": 20,
  "weighting": "formula",
  "formula": {
    "text": "MA(AMOUNT, 20)"
  },
  "band": 0.2,
  "sell": {
    "stop_loss": 0.1
  }
}"#,
    ),
];

/// Every field of a strategy's JSON with its type, default, range and choices, and the examples.
pub fn strategy_code_reference(_: CodeReferenceRequest, _: &Context) -> Answer<CodeReference> {
    let examples = EXAMPLES.iter().map(|&(id, title, text, code)| CodeExample {
        id: id.into(),
        title: title.into(),
        text: text.into(),
        code: with_formulas(code),
    });
    Ok(CodeReference {
        fields: STRATEGY_FIELDS.iter().map(field).collect(),
        expressions: EXPRESSIONS.into(),
        examples: examples.collect(),
        files: FILES.into(),
        file_examples: file_examples(),
    })
}

/// code with the formulas of formula vocab it names by title.
fn with_formulas(code: &str) -> String {
    let named = |code: String, (title, _, text, ..): &(&str, &str, &str, _, _, _)| {
        code.replace(&format!("\"{{{title}}}\""), &quoted(text))
    };
    formula_vocab::EXAMPLES.iter().fold(code.to_string(), named)
}

/// A file of one strategy and a file of several, built from the examples.
fn file_examples() -> Vec<CodeExample> {
    let code = |id: &str| {
        EXAMPLES
            .iter()
            .find(|example| example.0 == id)
            .expect("an example's id")
            .3
    };
    let strategy = |id: &str| JsonValue::parse(code(id)).expect("an example is JSON");
    let current = strategy("formula-weights");
    let mut earlier = current.clone();
    earlier
        .as_object_mut()
        .expect("a strategy is an object")
        .insert("top_n".into(), 5.into());
    let old = object([("note", "第一版".into()), ("strategy", earlier)]);
    let wrapper = object([
        ("name", "按成交额加权".into()),
        ("mode", "code".into()),
        ("note", "持有改成 20 只".into()),
        ("strategy", current),
        ("history", vec![old].into()),
    ]);
    let many = JsonValue::from(vec![strategy("volume-price-any"), wrapper]);
    let many = serde_json::to_string_pretty(&many).expect("JSON serializes");
    let example = |id: &str, title: &str, text: &str, code: String| CodeExample {
        id: id.into(),
        title: title.into(),
        text: text.into(),
        code,
    };
    vec![
        example("file-one", "一个策略", FILE_ONE, code("momentum-multi").into()),
        example("file-many", "多个策略", FILE_MANY, many),
    ]
}

fn object<const N: usize>(pairs: [(&str, JsonValue); N]) -> JsonValue {
    JsonValue::Object(pairs.map(|(key, value)| (key.to_string(), value)).into_iter().collect())
}

/// A field's entry, read from the schema of the model that has it; for a list's items (filters[]), what the list holds.
fn field(&(path, label, text): &Entry) -> CodeField {
    let (bare, is_item) = path.strip_suffix("[]").map_or((path, false), |list| (list, true));
    let (parent, key) = bare.rsplit_once('.').unwrap_or(("", bare));
    let (schema, required) = field_at(parent, key);
    let (inner, nullable) = without_null(schema);
    let found = field_type(if is_item {
        inner.get("items").expect("a list's items")
    } else {
        inner
    });
    let offered = Some(choices_at(path))
        .filter(|c| !c.is_empty())
        .unwrap_or_else(|| choices_at(&format!("{path}[]")));
    let offered = offered.into_iter().map(|(value, label)| CodeChoice {
        value: value.into(),
        label: label.into(),
    });
    let example = FIELD_EXAMPLES.iter().find(|(place, _)| *place == path);
    CodeField {
        path: path.into(),
        key: key.into(),
        label: label.into(),
        r#type: found,
        required: required && !is_item,
        nullable,
        default: if is_item { JsonValue::Null } else { default(schema) },
        range: if is_item { None } else { range(schema, inner, found) },
        choices: Some(offered.collect()).filter(|choices: &Vec<_>| !choices.is_empty()),
        text: text.into(),
        example: example.expect("each field has an example").1.into(),
        see: (found == FieldType::Expression).then(|| "formula_vocab".into()),
    }
}

/// A field's default; of an object, only what differs from its own fields' defaults: nothing.
fn default(schema: &JsonValue) -> JsonValue {
    match schema.get("default") {
        Some(JsonValue::Object(_)) => object([]),
        Some(value) => value.clone(),
        None => JsonValue::Null,
    }
}

/// A nullable field's schema without its null, and whether it is one.
fn without_null(schema: &JsonValue) -> (&JsonValue, bool) {
    let any = schema.get("anyOf").and_then(JsonValue::as_array).into_iter().flatten();
    let (nulls, others): (Vec<_>, Vec<_>) = any.partition(|one| type_of(one) == Some("null"));
    match others[..] {
        [only] if !nulls.is_empty() => (only, true),
        _ => (schema, !nulls.is_empty()),
    }
}

fn type_of(schema: &JsonValue) -> Option<&str> {
    schema.get("type").and_then(JsonValue::as_str)
}

fn field_type(schema: &JsonValue) -> FieldType {
    if schema.get("x-check").and_then(JsonValue::as_str) == Some("expr_form") {
        return FieldType::Expression;
    }
    match type_of(schema) {
        Some("integer") => FieldType::Integer,
        Some("number") => FieldType::Number,
        Some("boolean") => FieldType::Boolean,
        Some("array") => FieldType::List,
        Some("string") if schema.get("format").is_some() => FieldType::Date,
        Some("string") => FieldType::String,
        _ => FieldType::Object,
    }
}

/// A field's bounds and sizes in words: 大于 0、小于 1; 至少 1 个字符. As in Python, not a nullable text's size.
fn range(schema: &JsonValue, inner: &JsonValue, found: FieldType) -> Option<String> {
    let unit = if found == FieldType::String {
        " 个字符"
    } else {
        " 项"
    };
    let bounds = [
        ("exclusiveMinimum", "大于", ""),
        ("minimum", "至少", ""),
        ("exclusiveMaximum", "小于", ""),
        ("maximum", "最多", ""),
        ("minLength", "至少", unit),
        ("minItems", "至少", unit),
        ("maxLength", "最多", unit),
        ("maxItems", "最多", unit),
    ];
    let said = |&(name, words, unit): &(&str, &str, &str)| {
        inner
            .get(name)
            .map(|bound| format!("{words} {}{unit}", bound.to_json()))
    };
    let nullable_text = found == FieldType::String && !std::ptr::eq(schema, inner);
    let words: Vec<String> = bounds.iter().filter_map(said).collect();
    (!nullable_text && !words.is_empty()).then(|| words.join("、"))
}
