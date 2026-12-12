//! formula vocab (formula_vocab.py, S4.1): every function and field a formula can use, in Chinese, the TDX names it
//! refuses and why, and examples, for the formula editor's completion and help.
//!
//! The tables are formula_vocab.py's and formula/names.py's, in their order, the Chinese copied as it is. The names
//! tables belong to the formula language (wq-core, P4); they move there when it is ported.

use crate::Context;
use crate::hints::MISSING;
use crate::json::JsonValue;
use crate::models::{
    FieldUnit, FormulaCategory, FormulaExample, FormulaField, FormulaFunction, FormulaRole, Period, RefusedCode,
    RefusedName, Returns, Vocab, VocabRequest,
};
use crate::operations::Answer;

use FormulaCategory as C;

/// name -> (category, args, returns, text, example).
pub const FUNCTION_TEXT: &[(&str, FormulaCategory, &str, Returns, &str, &str)] = &[
    (
        "REF",
        C::Reference,
        "X, N",
        Returns::Same,
        "N 根 K 线之前的 X",
        "REF(CLOSE, 1)",
    ),
    (
        "BARSLAST",
        C::Reference,
        "COND",
        Returns::Num,
        "上一次条件成立到现在隔了几根 K 线",
        "BARSLAST(CROSS(MA(CLOSE,5), MA(CLOSE,20)))",
    ),
    (
        "BARSCOUNT",
        C::Reference,
        "X",
        Returns::Num,
        "从数据开始到现在 X 有值的 K 线根数",
        "BARSCOUNT(CLOSE)",
    ),
    (
        "VALUEWHEN",
        C::Reference,
        "COND, X",
        Returns::Same,
        "最近一次条件成立那根 K 线上 X 的值",
        "VALUEWHEN(CROSS(CLOSE, MA(CLOSE,20)), CLOSE)",
    ),
    (
        "MA",
        C::Average,
        "X, N",
        Returns::Num,
        "最近 N 根的简单平均；不够 N 根时为空",
        "MA(CLOSE, 20)",
    ),
    (
        "EMA",
        C::Average,
        "X, N",
        Returns::Num,
        "N 根的指数平均（权重 2/(N+1)），从数据开始算起",
        "EMA(CLOSE, 12)",
    ),
    (
        "SMA",
        C::Average,
        "X, N, M",
        Returns::Num,
        "通达信 SMA：Y = (M×X + (N−M)×Y′) / N，从数据开始算起",
        "SMA(CLOSE, 3, 1)",
    ),
    (
        "WMA",
        C::Average,
        "X, N",
        Returns::Num,
        "最近 N 根的加权平均，越近权重越大",
        "WMA(CLOSE, 10)",
    ),
    (
        "SUM",
        C::Statistics,
        "X, N",
        Returns::Num,
        "最近 N 根的合计；N 为 0 时从数据开始累计",
        "SUM(VOL, 5)",
    ),
    (
        "HHV",
        C::Statistics,
        "X, N",
        Returns::Num,
        "最近 N 根里的最高值；不够 N 根时为空（通达信用已有的几根算，只差在上市后头几根）",
        "HHV(HIGH, 20)",
    ),
    (
        "LLV",
        C::Statistics,
        "X, N",
        Returns::Num,
        "最近 N 根里的最低值；不够 N 根时为空（通达信用已有的几根算，只差在上市后头几根）",
        "LLV(LOW, 20)",
    ),
    (
        "HHVBARS",
        C::Statistics,
        "X, N",
        Returns::Num,
        "最近 N 根里最高值到现在隔了几根",
        "HHVBARS(HIGH, 20)",
    ),
    (
        "LLVBARS",
        C::Statistics,
        "X, N",
        Returns::Num,
        "最近 N 根里最低值到现在隔了几根",
        "LLVBARS(LOW, 20)",
    ),
    (
        "STD",
        C::Statistics,
        "X, N",
        Returns::Num,
        "最近 N 根的样本标准差",
        "STD(CLOSE, 20)",
    ),
    (
        "STDP",
        C::Statistics,
        "X, N",
        Returns::Num,
        "最近 N 根的总体标准差",
        "STDP(CLOSE, 20)",
    ),
    (
        "AVEDEV",
        C::Statistics,
        "X, N",
        Returns::Num,
        "最近 N 根的平均绝对偏差",
        "AVEDEV(CLOSE, 14)",
    ),
    (
        "SLOPE",
        C::Statistics,
        "X, N",
        Returns::Num,
        "最近 N 根的线性回归斜率",
        "SLOPE(CLOSE, 20)",
    ),
    (
        "TS_RANK",
        C::Statistics,
        "X, N",
        Returns::Num,
        "最新一根在最近 N 根里的排名，最高为 1（通达信没有）",
        "TS_RANK(VOL, 20)",
    ),
    (
        "CORR",
        C::Statistics,
        "A, B, N",
        Returns::Num,
        "A 和 B 最近 N 根的相关系数（通达信没有）",
        "CORR(CLOSE, VOL, 20)",
    ),
    (
        "COUNT",
        C::Logic,
        "COND, N",
        Returns::Num,
        "最近 N 根里条件成立的次数；N 为 0 时从数据开始数",
        "COUNT(CLOSE > OPEN, 5)",
    ),
    (
        "EVERY",
        C::Logic,
        "COND, N",
        Returns::Bool,
        "最近 N 根条件都成立",
        "EVERY(CLOSE > MA(CLOSE,20), 3)",
    ),
    (
        "EXIST",
        C::Logic,
        "COND, N",
        Returns::Bool,
        "最近 N 根里条件至少成立一次",
        "EXIST(CLOSE > REF(CLOSE,1)*1.09, 10)",
    ),
    (
        "CROSS",
        C::Logic,
        "A, B",
        Returns::Bool,
        "A 上穿 B：这一根 A > B，上一根 A ≤ B",
        "CROSS(MA(CLOSE,5), MA(CLOSE,20))",
    ),
    (
        "IF",
        C::Logic,
        "COND, A, B",
        Returns::Same,
        "条件成立取 A，否则取 B",
        "IF(CLOSE > OPEN, 1, -1)",
    ),
    (
        "BETWEEN",
        C::Logic,
        "X, A, B",
        Returns::Bool,
        "X 在 A 和 B 之间（含两端）",
        "BETWEEN(CLOSE / MA(CLOSE,20), 0.95, 1.05)",
    ),
    (
        "NOT",
        C::Logic,
        "COND",
        Returns::Bool,
        "条件不成立",
        "NOT(CLOSE > OPEN)",
    ),
    (
        "MAX",
        C::Math,
        "A, B",
        Returns::Num,
        "A 和 B 中较大的",
        "MAX(OPEN, CLOSE)",
    ),
    (
        "MIN",
        C::Math,
        "A, B",
        Returns::Num,
        "A 和 B 中较小的",
        "MIN(OPEN, CLOSE)",
    ),
    ("ABS", C::Math, "X", Returns::Num, "绝对值", "ABS(CLOSE - OPEN)"),
    ("LN", C::Math, "X", Returns::Num, "自然对数", "LN(CLOSE)"),
    (
        "CS_RANK",
        C::CrossSection,
        "X",
        Returns::Num,
        "当天在股票池里的排名，最高为 1（通达信没有）",
        "CS_RANK(CLOSE / REF(CLOSE,20))",
    ),
    (
        "CS_PCT",
        C::CrossSection,
        "X",
        Returns::Num,
        "当天在股票池里的百分位（通达信没有）",
        "CS_PCT(AMOUNT)",
    ),
    (
        "CS_ZSCORE",
        C::CrossSection,
        "X",
        Returns::Num,
        "当天在股票池里的标准分（通达信没有）",
        "CS_ZSCORE(CLOSE / REF(CLOSE,20))",
    ),
    (
        "CS_DEMEAN",
        C::CrossSection,
        "X",
        Returns::Num,
        "减去当天股票池的平均值（通达信没有）",
        "CS_DEMEAN(CLOSE / REF(CLOSE,20))",
    ),
    (
        "WEEK",
        C::Period,
        "X",
        Returns::Same,
        "在周线上算 X，周中沿用上一周的值（通达信没有；整条公式在周线上算时直接选周期）",
        "WEEK(CLOSE > MA(CLOSE,10))",
    ),
    (
        "MONTH",
        C::Period,
        "X",
        Returns::Same,
        "在月线上算 X，月中沿用上个月的值（通达信没有）",
        "MONTH(CLOSE > MA(CLOSE,12))",
    ),
    (
        "MEMBER",
        C::Membership,
        "'代码'",
        Returns::Bool,
        "当天是这个指数的成分股（通达信没有）",
        "MEMBER('000300.SH')",
    ),
    (
        "BOARD",
        C::Membership,
        "'板块'",
        Returns::Bool,
        "在这个板块：main 主板、chinext 创业板、star 科创板（通达信没有）",
        "BOARD('chinext')",
    ),
    (
        "EXCHANGE",
        C::Membership,
        "'交易所'",
        Returns::Bool,
        "在这个交易所：SH、SZ、BJ（通达信没有）",
        "NOT EXCHANGE('BJ')",
    ),
    (
        "CODES",
        C::Membership,
        "'代码', …",
        Returns::Bool,
        "在这份名单里（通达信没有）",
        "CODES('600000.SH', '000001.SZ')",
    ),
];

/// alias -> function.
pub const ALIASES: &[(&str, &str)] = &[("EXPMA", "EMA"), ("IFF", "IF")];

/// text name -> (unit, category, sentence).
pub const FIELD_TEXT: &[(&str, FieldUnit, FormulaCategory, &str)] = &[
    ("OPEN", FieldUnit::Yuan, C::Price, "开盘价，后复权"),
    ("HIGH", FieldUnit::Yuan, C::Price, "最高价，后复权"),
    ("LOW", FieldUnit::Yuan, C::Price, "最低价，后复权"),
    (
        "CLOSE",
        FieldUnit::Yuan,
        C::Price,
        "收盘价，后复权：均线、涨幅、KDJ 这类指标用它，和通达信前复权算出的一样",
    ),
    ("PRECLOSE", FieldUnit::Yuan, C::Price, "前收盘价，后复权"),
    ("RAW_OPEN", FieldUnit::Yuan, C::Price, "开盘价，不复权"),
    ("RAW_HIGH", FieldUnit::Yuan, C::Price, "最高价，不复权"),
    ("RAW_LOW", FieldUnit::Yuan, C::Price, "最低价，不复权"),
    (
        "RAW_CLOSE",
        FieldUnit::Yuan,
        C::Price,
        "收盘价，不复权：和固定价位比较（例如低于 5 元）用它",
    ),
    (
        "RAW_PRECLOSE",
        FieldUnit::Yuan,
        C::Price,
        "交易所公布的前收盘价，不复权",
    ),
    (
        "VOL",
        FieldUnit::Lots,
        C::Volume,
        "成交量，单位手（100 股），和通达信一致",
    ),
    ("RAW_VOLUME", FieldUnit::Shares, C::Volume, "成交量，单位股"),
    ("AMOUNT", FieldUnit::Yuan, C::Volume, "成交额，单位元；个别日子可能没有"),
    (
        "FACTOR",
        FieldUnit::Ratio,
        C::Price,
        "后复权因子：后复权价等于不复权价乘以它",
    ),
    ("LIMIT_UP_PRICE", FieldUnit::Yuan, C::Status, "当天的涨停价"),
    ("LIMIT_DOWN_PRICE", FieldUnit::Yuan, C::Status, "当天的跌停价"),
    ("LIMIT_UP", FieldUnit::Bool, C::Status, "收盘涨停"),
    ("LIMIT_DOWN", FieldUnit::Bool, C::Status, "收盘跌停"),
    (
        "LIMIT_LOCKED",
        FieldUnit::Bool,
        C::Status,
        "一字板：最高等于最低，并且收在涨停或跌停",
    ),
    ("LIMIT_KNOWN", FieldUnit::Bool, C::Status, "当天的涨跌幅规则已知"),
    ("ST", FieldUnit::Bool, C::Status, "当天是 ST"),
    ("ST_KNOWN", FieldUnit::Bool, C::Status, "当天是不是 ST 有记录"),
    (
        "LIST_DAYS",
        FieldUnit::TradingDays,
        C::Status,
        "上市以来的交易日数，当天也算",
    ),
    ("DELISTING", FieldUnit::Bool, C::Status, "处于退市整理期"),
];

/// formula/names.py FIELD_NAMES: every name a formula reads a field by -> (the expression's key, its form as JSON).
pub const FIELD_NAMES: &[(&str, &str, &str)] = &[
    ("OPEN", "\"adj_open\"", "\"adj_open\""),
    ("HIGH", "\"adj_high\"", "\"adj_high\""),
    ("LOW", "\"adj_low\"", "\"adj_low\""),
    ("CLOSE", "\"adj_close\"", "\"adj_close\""),
    ("PRECLOSE", "\"adj_preclose\"", "\"adj_preclose\""),
    ("RAW_OPEN", "\"open\"", "\"open\""),
    ("RAW_HIGH", "\"high\"", "\"high\""),
    ("RAW_LOW", "\"low\"", "\"low\""),
    ("RAW_CLOSE", "\"close\"", "\"close\""),
    ("RAW_PRECLOSE", "\"preclose\"", "\"preclose\""),
    ("VOL", "[\"DIV\",\"volume\",100.0]", "[\"DIV\", \"volume\", 100.0]"),
    ("RAW_VOLUME", "\"volume\"", "\"volume\""),
    ("AMOUNT", "\"amount\"", "\"amount\""),
    ("ADJ_OPEN", "\"adj_open\"", "\"adj_open\""),
    ("ADJ_HIGH", "\"adj_high\"", "\"adj_high\""),
    ("ADJ_LOW", "\"adj_low\"", "\"adj_low\""),
    ("ADJ_CLOSE", "\"adj_close\"", "\"adj_close\""),
    ("ADJ_PRECLOSE", "\"adj_preclose\"", "\"adj_preclose\""),
    ("FACTOR", "\"factor\"", "\"factor\""),
    ("LIMIT_UP_PRICE", "\"limit_up_price\"", "\"limit_up_price\""),
    ("LIMIT_DOWN_PRICE", "\"limit_down_price\"", "\"limit_down_price\""),
    ("LIMIT_UP", "\"limit_up\"", "\"limit_up\""),
    ("LIMIT_DOWN", "\"limit_down\"", "\"limit_down\""),
    ("LIMIT_LOCKED", "\"limit_locked\"", "\"limit_locked\""),
    ("LIMIT_KNOWN", "\"limit_known\"", "\"limit_known\""),
    ("ST", "\"st\"", "\"st\""),
    ("ST_KNOWN", "\"st_known\"", "\"st_known\""),
    ("LIST_DAYS", "\"list_days\"", "\"list_days\""),
    ("DELISTING", "\"delisting\"", "\"delisting\""),
    ("O", "\"adj_open\"", "\"adj_open\""),
    ("H", "\"adj_high\"", "\"adj_high\""),
    ("L", "\"adj_low\"", "\"adj_low\""),
    ("C", "\"adj_close\"", "\"adj_close\""),
    ("V", "[\"DIV\",\"volume\",100.0]", "[\"DIV\", \"volume\", 100.0]"),
    ("VOLUME", "[\"DIV\",\"volume\",100.0]", "[\"DIV\", \"volume\", 100.0]"),
    ("AMO", "\"amount\"", "\"amount\""),
];

/// formula/names.py FUTURE_NAMES (a set: sorted where it is listed).
pub const FUTURE_NAMES: &[&str] = &[
    "BACKSET",
    "BARSNEXT",
    "CONST",
    "CURRBARSCOUNT",
    "DCLOSE",
    "DHIGH",
    "DLOW",
    "DOPEN",
    "DRAWLINE",
    "DVOL",
    "FILTERX",
    "ISLASTBAR",
    "PEAK",
    "PEAKBARS",
    "REFX",
    "REFXV",
    "TOTALBARSCOUNT",
    "TROUGH",
    "TROUGHBARS",
    "XMA",
    "ZIG",
    "ZIGA",
];

/// formula/names.py NO_DATA: name -> the data it needs (hints.MISSING says it in Chinese).
pub const NO_DATA: &[(&str, &str)] = &[
    ("FINANCE", "financial statements"),
    ("FINVALUE", "financial statements"),
    ("FINONE", "financial statements"),
    ("GPJYVALUE", "financial statements"),
    ("GPJYONE", "financial statements"),
    ("DYNAINFO", "real-time quotes"),
    ("CAPITAL", "share capital"),
    ("TOTALCAPITAL", "share capital"),
    ("INDEXC", "market index bars"),
    ("INDEXO", "market index bars"),
    ("INDEXH", "market index bars"),
    ("INDEXL", "market index bars"),
    ("INDEXV", "market index bars"),
    ("INDEXA", "market index bars"),
    ("INDEXADV", "market index bars"),
    ("INDEXDEC", "market index bars"),
    ("ADVANCE", "advancing and declining counts"),
    ("DECLINE", "advancing and declining counts"),
    ("BUYVOL", "tick trades"),
    ("SELLVOL", "tick trades"),
    ("ISBUYORDER", "tick trades"),
    ("WINNER", "chip distribution"),
    ("LWINNER", "chip distribution"),
    ("PWINNER", "chip distribution"),
    ("COST", "chip distribution"),
    ("COSTEX", "chip distribution"),
    ("PPART", "chip distribution"),
    ("HYZSCODE", "industries and sectors"),
    ("HYBLOCK", "industries and sectors"),
    ("GNBLOCK", "industries and sectors"),
    ("INBLOCK", "industries and sectors"),
    ("BLOCKSETNUM", "industries and sectors"),
    ("DATE", "dates and times"),
    ("TIME", "dates and times"),
    ("YEAR", "dates and times"),
    ("MONTH", "dates and times"),
    ("DAY", "dates and times"),
    ("WEEKDAY", "dates and times"),
    ("HOUR", "dates and times"),
    ("MINUTE", "dates and times"),
    ("PERIOD", "dates and times"),
    ("CODE", "codes and names"),
    ("SETCODE", "codes and names"),
    ("STKNAME", "codes and names"),
    ("STKINDI", "codes and names"),
];

pub const UNSUPPORTED: &[&str] = &[
    "SQRT",
    "POW",
    "EXP",
    "LOG",
    "MOD",
    "INTPART",
    "ROUND",
    "FLOOR",
    "CEILING",
    "SIN",
    "COS",
    "TAN",
    "ASIN",
    "ACOS",
    "ATAN",
    "SIGN",
    "REVERSE",
    "MEMA",
    "DMA",
    "TMA",
    "AMA",
    "TRMA",
    "FORCAST",
    "DEVSQ",
    "VAR",
    "VARP",
    "COVAR",
    "RELATE",
    "BETA",
    "RANGE",
    "LONGCROSS",
    "UPNDAY",
    "DOWNNDAY",
    "NDAY",
    "LAST",
    "TFILTER",
    "FILTER",
    "SAR",
    "SARTURN",
    "HOD",
    "LOD",
    "SUMBARS",
    "BARSSINCE",
    "BARSSINCEN",
    "ISUP",
    "ISDOWN",
    "ISEQUAL",
    "CONST2",
    "ZTPRICE",
    "DTPRICE",
];

pub const DRAWING: &[&str] = &[
    "DRAWTEXT",
    "DRAWTEXT_FIX",
    "DRAWICON",
    "DRAWKLINE",
    "DRAWBAND",
    "DRAWNUMBER",
    "DRAWNUMBER_FIX",
    "DRAWSL",
    "DRAWGBK",
    "STICKLINE",
    "POLYLINE",
    "PLOYLINE",
    "PARTLINE",
    "FILLRGN",
    "BUY",
    "SELL",
    "BUYSHORT",
    "SELLSHORT",
    "TIPS",
    "DRAWNULL",
];

pub const PERIOD_FUNCTIONS: &[&str] = &["WEEK", "MONTH"];

pub const FAMILY_FUNCTIONS: &[&str] = &["MEMBER", "BOARD", "EXCHANGE"];

/// (title, description, text, period, role, complete).
pub const EXAMPLES: &[(&str, &str, &str, Period, FormulaRole, bool)] = &[
    (
        "收盘价站上 20 日均线",
        "今天的收盘价高于最近 20 天的平均收盘价",
        "CLOSE > MA(CLOSE, 20)",
        Period::Day,
        FormulaRole::Condition,
        false,
    ),
    (
        "绝对价位",
        "不复权收盘价高于 5 元：比较固定价位要用不复权价",
        "RAW_CLOSE > 5",
        Period::Day,
        FormulaRole::Condition,
        false,
    ),
    (
        "20 日涨幅",
        "最近 20 个交易日的涨幅，越大排名越前",
        "C / REF(C, 20) - 1",
        Period::Day,
        FormulaRole::Factor,
        false,
    ),
    (
        "按 20 日平均成交额",
        "成交越活跃的股票权重越大",
        "MA(AMOUNT, 20)",
        Period::Day,
        FormulaRole::Formula,
        false,
    ),
    (
        "不含北交所",
        "沪深两市全部股票",
        "NOT EXCHANGE('BJ')",
        Period::Day,
        FormulaRole::Universe,
        false,
    ),
    (
        "J 下穿 K",
        "周线 KDJ 的 J 从上往下穿过 K 时卖出",
        "N:=9; M1:=3; M2:=3;\nRSV:=(CLOSE-LLV(LOW,N))/(HHV(HIGH,N)-LLV(LOW,N))*100;\nK:=SMA(RSV,M1,1);\nD:=SMA(K,M2,1);\nJ:=3*K-2*D;\nXG: CROSS(K,J);",
        Period::Week,
        FormulaRole::Sell,
        false,
    ),
    (
        "周线 KDJ 形态",
        "本周 J>K>D，上周 J、K、D 两两相差不到 10%，上上周 J>K>D：一条完整的周线公式，可以原样贴进来",
        "N:=9;M1:=3;M2:=3;\nRSV:=(CLOSE-LLV(LOW,N))/(HHV(HIGH,N)-LLV(LOW,N))*100;\nK:=SMA(RSV,M1,1);\nD:=SMA(K,M2,1);\nJ:=3*K-2*D;\n{本周 J>K>D}\nA:= J>K AND K>D;\n{上周（前1根周K线）}\nJ1:=REF(J,1);\nK1:=REF(K,1);\nD1:=REF(D,1);\n{两两相对差值≤10%，分母>0防除零}\nCOND_JK:= ABS(J1-K1)/MAX(J1,K1)<=0.10 AND MAX(J1,K1)>0;\nCOND_KD:= ABS(K1-D1)/MAX(K1,D1)<=0.10 AND MAX(K1,D1)>0;\nCOND_JD:= ABS(J1-D1)/MAX(J1,D1)<=0.10 AND MAX(J1,D1)>0;\nB:= COND_JK AND COND_KD AND COND_JD;\n{上上周（前2根周K线）J>K>D}\nC:= REF(J,2)>REF(K,2) AND REF(K,2)>REF(D,2);\nXG: A AND B AND C;",
        Period::Week,
        FormulaRole::Condition,
        true,
    ),
];

/// Every function and field a formula can use, the names it refuses, and examples by role.
pub fn formula_vocab(_: VocabRequest, _: &Context) -> Answer<Vocab> {
    let sorted = |mut names: Vec<&str>| -> Vec<String> {
        names.sort_unstable();
        names.into_iter().map(str::to_string).collect()
    };
    let functions = FUNCTION_TEXT
        .iter()
        .map(|&(name, category, args, returns, text, example)| FormulaFunction {
            name: name.to_string(),
            aliases: sorted(ALIASES.iter().filter(|(_, n)| *n == name).map(|(a, _)| *a).collect()),
            args: args.to_string(),
            returns,
            category,
            description: text.to_string(),
            example: example.to_string(),
            tdx: !PERIOD_FUNCTIONS.contains(&name)
                && !FAMILY_FUNCTIONS.contains(&name)
                && !["CODES", "TS_RANK", "CORR"].contains(&name)
                && category != FormulaCategory::CrossSection,
        })
        .collect();
    let field = |name: &str| {
        FIELD_NAMES
            .iter()
            .find(|(n, _, _)| *n == name)
            .expect("a field's text names a field")
    };
    let fields = FIELD_TEXT
        .iter()
        .map(|&(name, unit, category, text)| {
            let (_, key, form) = field(name);
            FormulaField {
                name: name.to_string(),
                aliases: sorted(
                    FIELD_NAMES
                        .iter()
                        .filter(|(a, k, _)| k == key && *a != name)
                        .map(|(a, _, _)| *a)
                        .collect(),
                ),
                form: JsonValue::parse(form).expect("a field's form is JSON"),
                unit,
                category,
                description: text.to_string(),
            }
        })
        .collect();
    let refused = |name: &str, code: RefusedCode, reason: String| RefusedName {
        name: name.to_string(),
        code,
        reason,
    };
    let mut unsupported: Vec<RefusedName> = FUTURE_NAMES
        .iter()
        .map(|n| refused(n, RefusedCode::FutureFunction, "未来函数：会用到之后的数据".to_string()))
        .collect();
    for (name, what) in NO_DATA {
        let chinese = MISSING
            .iter()
            .find(|(w, _)| w == what)
            .expect("hints.MISSING names every missing data")
            .1;
        unsupported.push(refused(
            name,
            RefusedCode::FormulaNoData,
            format!("要用{chinese}，数据里没有"),
        ));
    }
    unsupported.extend(
        UNSUPPORTED
            .iter()
            .map(|n| refused(n, RefusedCode::FormulaUnsupported, "暂不支持".to_string())),
    );
    unsupported.extend(
        DRAWING
            .iter()
            .map(|n| refused(n, RefusedCode::FormulaUnsupported, "画线函数，选股用不上".to_string())),
    );
    let examples = EXAMPLES
        .iter()
        .map(|&(title, description, text, period, role, complete)| FormulaExample {
            title: title.to_string(),
            description: description.to_string(),
            text: text.to_string(),
            period,
            role,
            complete,
        })
        .collect();
    Ok(Vocab {
        functions,
        fields,
        unsupported,
        examples,
    })
}
