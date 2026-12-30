//! Hints (hints.py, S3.10): the rule an error breaks, in one Chinese sentence that says what is missing and how to
//! fix it, for the codes that cover several rules (requires, out_of_range, not_a_trading_day, ...). Without one,
//! labels.error_codes' general sentence for the code says it.

use std::sync::OnceLock;

use regex::Regex;

use crate::types::Loc;

pub const NO_DAYS: &str = "所选日期范围内没有交易日：请调整开始或结束日期";
/// NOT_KEPT of hints.py, filled with 重跑 and with 按它解释.
pub const NOT_KEPT_RERUN: &str = "这次回测用的数据版本已经被清理，不能重跑；如果导出过那个数据版本，导入后可以再试";
pub const NOT_KEPT_EXPLAIN: &str =
    "这次回测用的数据版本已经被清理，不能按它解释；如果导出过那个数据版本，导入后可以再试";
pub const SEE: &str = "能用的函数和字段见公式帮助";

/// (code, field, English message pattern, hint). The field is the last name in the error's loc ("" for none, None
/// for any), the pattern a regex search on its message ("" for any); the first rule that fits wins, so a field's
/// patterns come first. The period_field rules follow from PERIOD_FIELDS (see rules()).
pub const HINTS: &[(&str, Option<&str>, &str, &str)] = &[
    (
        "out_of_range",
        None,
        "less than or equal to 9223372036854775807$",
        "这个数太大了，请改小一些",
    ),
    (
        "out_of_range",
        None,
        "greater than or equal to -9223372036854775808$",
        "这个数太小了，请改大一些",
    ),
    (
        "saved_by_newer",
        Some("id"),
        "^[a-z0-9-]+ was saved by a newer WeQuant",
        "这个策略是用更新版本的 WeQuant 保存的，它没有坏：把 WeQuant 更新到最新版就能看",
    ),
    (
        "out_of_range",
        Some("id"),
        "no later number fits 64 bits",
        "这个策略的版本号太大，存不下更新的版本；请另存为新策略",
    ),
    (
        "hash_mismatch",
        None,
        ": none of its version files can be read: ",
        "这个策略的版本文件都读不出来，打不开",
    ),
    (
        "out_of_range",
        Some("commission_rate"),
        "decimal places",
        "佣金率最多 18 位小数，例如万分之三填 0.0003",
    ),
    (
        "out_of_range",
        Some("slippage_bps"),
        "decimal places",
        "滑点最多 14 位小数（按基点计，1 基点是万分之一）",
    ),
    (
        "out_of_range",
        Some("min_commission"),
        "more than 1e12 yuan",
        "最低佣金最多 1 万亿元",
    ),
    (
        "out_of_range",
        Some("cash"),
        "more than 1e12 yuan",
        "初始资金最多 1 万亿元",
    ),
    (
        "source_missing",
        None,
        r#""#,
        "缺少 BaoStock 组件（Python 包 baostock），没法下载数据，数据库没有改动：请在 wequant 目录里运行 uv sync --extra server 装上它，再重新启动 wequant",
    ),
    ("wrong_type", Some("name"), "at most 80 characters", "名字最多 80 个字"),
    (
        "wrong_type",
        Some("values"),
        "of an expression cannot be left out",
        "公式里的数字不能不设：请填一个数",
    ),
    (
        "wrong_type",
        Some("name"),
        "should match pattern",
        "名字要写在一行里，不能有换行",
    ),
    (
        "duplicate_value",
        Some("at"),
        "varied twice",
        "两项选了同一个数字：请换一个，或者只试一项",
    ),
    (
        "requires",
        Some("scope"),
        r#"names no index"#,
        "选了沪深全部，就不用再选指数或名单",
    ),
    (
        "requires",
        Some("scope"),
        r#"needs every stock"#,
        "数据范围至少选一项：沪深全部、沪深300、中证500 或一份股票名单",
    ),
    (
        "requires",
        Some("top_n"),
        r#""#,
        "限定了持有只数，就需要至少一个启用的打分因子来排名：请添加或启用一个因子，或者选不限",
    ),
    ("requires", Some("backups"), r#""#, "备选只数需要先设持有只数"),
    (
        "requires",
        Some("weighting"),
        r#""#,
        "按综合分加权需要至少一个启用的打分因子",
    ),
    (
        "requires",
        Some("formula"),
        r#""#,
        "权重公式只在选了“按公式”加权时填写；选了按公式加权，就要填写公式",
    ),
    (
        "requires",
        Some("hold_rank"),
        r#"needs sell mode"#,
        "持有缓冲只在“调仓时不再入选就卖”时有效：按规则卖出时由规则决定卖什么",
    ),
    ("requires", Some("hold_rank"), r#""#, "持有缓冲需要先设持有只数"),
    (
        "requires",
        Some("mode"),
        r#"needs an int top_n"#,
        "“入选只决定买入”要先设持有只数：空出几个位置才知道要补几只",
    ),
    (
        "requires",
        Some("mode"),
        r#"needs a rule that sells"#,
        "“入选只决定买入”至少要开一条卖出规则（止损、止盈、移动止损、持满卖出或卖出公式），否则持仓永远不卖",
    ),
    (
        "requires",
        Some("failure_recovery"),
        r#""#,
        "减记回收比例只在退市处理选“按原因自动”或“减记”时有效",
    ),
    (
        "requires",
        Some("exclude_suspicious"),
        r#""#,
        "同时剔除可疑数据只在异常数据选“剔除当天的异常数据”时有效",
    ),
    (
        "requires",
        Some("stocks"),
        r#""#,
        "指数和自定义名单只能选一个：请去掉其中一个",
    ),
    (
        "requires",
        Some("data"),
        r#""#,
        "按一次回测解释时，异常数据的处理取自那次回测，请不要另外设置",
    ),
    (
        "requires",
        Some("data_version"),
        r#""#,
        "按一次回测解释时，数据版本取自那次回测，请不要另外指定",
    ),
    (
        "requires",
        Some(""),
        r#"^give exactly one of strategy and saved"#,
        "请二选一：直接给出策略，或者选一个已保存的策略",
    ),
    (
        "requires",
        Some(""),
        r#"^give exactly one of strategy, saved and run"#,
        "请三选一：给出策略、选已保存的策略或选一次回测",
    ),
    (
        "requires",
        Some(""),
        r#"^select entries"#,
        "请用代码、日期、日期范围、种类或类别中的至少一个选出要处理的条目",
    ),
    (
        "mode_mismatch",
        Some("id"),
        r#"saved from the form"#,
        "这是表单编辑的策略：代码只能另存为新策略",
    ),
    (
        "mode_mismatch",
        Some("id"),
        r#"written as code"#,
        "这是用代码写的策略：只能在代码窗口里保存新版本，表单里的修改请另存为新策略",
    ),
    (
        "not_utf8",
        Some("code"),
        r#"UTF-16"#,
        "这个文件是 UTF-16 编码（记事本里叫 Unicode）：请在记事本里另存为，编码选 UTF-8，再试",
    ),
    (
        "not_utf8",
        Some("code"),
        r#""#,
        "文件不是 UTF-8 编码的文字：请在编辑器里用 UTF-8 编码另存后再试（记事本另存为时选 UTF-8）",
    ),
    (
        "wrong_host",
        None,
        r#""#,
        "请用 http://127.0.0.1:端口 或 http://localhost:端口 打开 WeQuant；用别的名字访问的请求一律拒绝，以防别的网页借用这个地址",
    ),
    (
        "wrong_token",
        None,
        r#""#,
        "WeQuant 每次启动都会换一个访问口令：在页面上刷新即可；用 curl 等工具访问时，把 wequant serve 启动时打印的口令（或 GET /api/token 的结果）放在请求头 X-WeQuant-Token 里",
    ),
    (
        "wrong_content_type",
        None,
        r#""#,
        "提交内容要是 JSON：请在请求头里写 Content-Type: application/json；只有上传导入文件（PUT /api/imports/文件名）例外",
    ),
    (
        "code_has_errors",
        Some("code"),
        r#""#,
        "代码里还有错误，没有保存：先用代码检查（strategy code-check）把错误改好再保存",
    ),
    ("out_of_range", Some("top_n"), r#""#, "持有只数至少为 1"),
    ("out_of_range", Some("backups"), r#""#, "备选只数不能是负数"),
    ("out_of_range", Some("every"), r#""#, "调仓间隔至少为 1 个周期"),
    ("out_of_range", Some("band"), r#""#, "偏离阈值不能是负数"),
    (
        "out_of_range",
        Some("hold_rank"),
        r#""#,
        "持有缓冲要大于持有只数：已持有的股票排名在缓冲以内就继续持有",
    ),
    (
        "out_of_range",
        Some("max_weight"),
        r#""#,
        "单股上限要大于 0、小于 100%；不设就是不限",
    ),
    ("out_of_range", Some("boards"), r#""#, "板块至少选一个；全选等于不限"),
    (
        "out_of_range",
        Some("min_list_days"),
        r#""#,
        "剔除次新股的上市天数至少填 2",
    ),
    ("out_of_range", Some("weight"), r#""#, "因子权重要大于 0"),
    (
        "out_of_range",
        Some("stop_loss"),
        r#""#,
        "止损比例要在 0 到 1 之间，例如跌 10% 卖出填 0.1",
    ),
    (
        "out_of_range",
        Some("trailing_stop"),
        r#""#,
        "移动止损比例要在 0 到 1 之间，例如回落 8% 卖出填 0.08",
    ),
    (
        "out_of_range",
        Some("take_profit"),
        r#""#,
        "止盈比例要大于 0，例如涨 20% 卖出填 0.2",
    ),
    ("out_of_range", Some("max_hold_days"), r#""#, "持满卖出的天数至少为 1"),
    ("out_of_range", Some("min_hold_days"), r#""#, "最短持有天数至少为 1"),
    (
        "out_of_range",
        Some("cooldown_days"),
        r#""#,
        "冷却期的天数不能是负数，不要冷却就填 0",
    ),
    ("out_of_range", Some("conditions"), r#""#, "条件组里至少要有一个条件"),
    ("out_of_range", Some("name"), r#""#, "名称不能为空"),
    (
        "out_of_range",
        Some("commission_rate"),
        r#""#,
        "佣金率要大于等于 0、小于 1，例如万分之三填 0.0003",
    ),
    (
        "out_of_range",
        Some("min_commission"),
        r#""#,
        "最低佣金不能是负数，并且要精确到分",
    ),
    (
        "out_of_range",
        Some("slippage_bps"),
        r#""#,
        "滑点按基点计（1 基点是万分之一），要大于等于 0、小于 10000",
    ),
    (
        "out_of_range",
        Some("failure_recovery"),
        r#""#,
        "减记回收比例要在 0 到 1 之间，例如收回一半填 0.5",
    ),
    ("out_of_range", Some("cash"), r#""#, "初始资金要大于 0，并且精确到分"),
    ("out_of_range", Some("periods_per_year"), r#""#, "每年的周期数至少为 1"),
    ("out_of_range", Some("tail_fraction"), r#""#, "尾部比例要大于 0、小于 1"),
    (
        "out_of_range",
        Some("runs_limit_gb"),
        r#""#,
        "回测记录的空间上限要大于 0 GB",
    ),
    ("out_of_range", Some("keep_versions"), r#""#, "至少要保留 1 个数据版本"),
    ("out_of_range", Some("codes"), r#""#, "至少要选一个代码"),
    ("out_of_range", Some("fields"), r#""#, "至少要选一个字段"),
    ("out_of_range", None, r#"is after end"#, "开始日期不能晚于结束日期"),
    (
        "out_of_range",
        None,
        r#"is before the panel's first day"#,
        "开始日期早于数据的第一个交易日：请改到数据范围之内",
    ),
    (
        "out_of_range",
        None,
        r#"is before the strategy's anchor"#,
        "开始日期早于策略的调仓锚点日：请改到锚点日当天或之后",
    ),
    (
        "out_of_range",
        Some("end"),
        r#"^no run day"#,
        "回测区间太短：开始和结束日期之间至少要有两个交易日",
    ),
    (
        "out_of_range",
        None,
        r#"^argument \d+ of \S+ must be at least"#,
        "函数的周期参数太小：请改大到这个函数允许的最小值",
    ),
    (
        "out_of_range",
        None,
        r#"^argument \d+ of \S+ must be at most"#,
        "函数的周期参数太大：请改小",
    ),
    (
        "out_of_range",
        None,
        r#"must be an integer constant from 1"#,
        "权重参数要是 1 到周期之间的整数",
    ),
    (
        "not_a_trading_day",
        Some("anchor"),
        r#""#,
        "调仓锚点日要是所用数据里的一个交易日：请改成数据范围内的一个交易日",
    ),
    (
        "not_a_trading_day",
        Some("date"),
        r#"is not a day of run"#,
        "这一天不在这次回测里：请选回测期间的一个交易日",
    ),
    (
        "not_a_trading_day",
        Some("date"),
        r#""#,
        "这一天不是交易日：请选一个交易日",
    ),
    ("not_a_trading_day", None, r#"^no trading day in"#, NO_DAYS),
    (
        "no_data",
        Some("index"),
        r#""#,
        "这个数据库里没有这个指数的成分数据：请先更新数据，或者换一个指数",
    ),
    (
        "no_data",
        Some("benchmark"),
        r#""#,
        "基准指数在回测期间没有收盘价：请换一个基准，或者不设基准",
    ),
    (
        "wrong_type",
        Some("benchmark"),
        r#""#,
        "基准要填一个指数代码（例如 000300.SH），或者不设基准",
    ),
    (
        "wrong_type",
        Some("name"),
        r#"^String should have at least 1 character"#,
        "名称不能为空",
    ),
    (
        "wrong_type",
        None,
        r#"^String should have at least 1 character"#,
        "这一项不能为空",
    ),
    (
        "wrong_type",
        None,
        r#"not a date|a valid date"#,
        "日期要写成“年-月-日”，例如 2024-01-31，不带时间",
    ),
    (
        "wrong_type",
        None,
        r#"not a wequant code|is not a code such as"#,
        "代码要写成 6 位数字加交易所，例如 600000.SH",
    ),
    (
        "no_store",
        None,
        r#""#,
        "这个文件夹里还没有数据：请先完成首次设置，或者改用一个已有的数据目录",
    ),
    (
        "version_not_kept",
        Some("data_version"),
        r#""#,
        "这个数据版本已经被清理：请选一个还保留着的数据版本",
    ),
    (
        "version_not_kept",
        Some("version"),
        r#""#,
        "这一版已经不再保留了：请看看现在还有哪几版",
    ),
    ("version_not_kept", Some("id"), r#""#, NOT_KEPT_RERUN),
    ("version_not_kept", Some("run"), r#""#, NOT_KEPT_EXPLAIN),
    (
        "bad_file",
        Some("name"),
        r#""#,
        "文件名要保持导出时的名字：请不要改名后再导入",
    ),
    (
        "period_nested",
        None,
        r#""#,
        "周线和月线不能嵌套：周线里不能再套周线或月线，月线里也一样",
    ),
    (
        "period_cross_section",
        None,
        r#"inside WEEK"#,
        "周线里不能用横截面排名，请写在周线外面，例如 CS_RANK(WEEK(…))",
    ),
    (
        "period_cross_section",
        None,
        r#"inside MONTH"#,
        "月线里不能用横截面排名，请写在月线外面，例如 CS_RANK(MONTH(…))",
    ),
];

/// (field name pattern, what it is) of the fields WEEK and MONTH refuse (S4.8).
pub const PERIOD_FIELDS: &[(&str, &str)] = &[
    (r#"st(_known)?"#, " ST 标记"),
    (r#"limit_\w+"#, "涨跌停"),
    (r#"list_days"#, "上市天数"),
    (r#"delisting"#, "退市整理期"),
    (r#"member@\S+"#, "指数成分"),
    (r#"(board|exchange)@\w+"#, "板块和交易所"),
    (r#"factor"#, "复权因子"),
    (r#"CODES"#, "自定义名单"),
];

/// wequant.formula.names.NO_DATA's English -> Chinese.
pub const MISSING: &[(&str, &str)] = &[
    ("financial statements", "财务数据"),
    ("real-time quotes", "实时行情"),
    ("share capital", "股本数据"),
    ("market index bars", "大盘指数的行情"),
    ("advancing and declining counts", "涨跌家数"),
    ("tick trades", "逐笔成交"),
    ("chip distribution", "筹码分布"),
    ("industries and sectors", "行业和板块成分"),
    ("dates and times", "日期和时间"),
    ("codes and names", "证券代码和名称"),
];

/// (code, English message pattern with named groups, Chinese template over those groups), for the rules whose words
/// name a part of a formula (S4.1); the first that matches wins. Templates are Python format strings: a brace is
/// doubled.
pub const FORMATS: &[(&str, &str, &str)] = &[
    (
        "hash_mismatch",
        r"@(?P<n>\d+): its file cannot be read$",
        "这个策略的第 {n} 版读不出来，打不开。可以在「修改历史」里打开其他版本",
    ),
    (
        "saved_by_newer",
        r"@(?P<n>\d+) was saved by a newer WeQuant",
        "这个策略的第 {n} 版是用更新版本的 WeQuant 保存的，它没有坏：把 WeQuant 更新到最新版就能看。可以先在「修改历史」里打开其他版本",
    ),
    (
        "formula_syntax",
        r#"never closed"#,
        "注释少了右大括号 }}：每个 {{ 都要有一个 }} 结尾",
    ),
    (
        "formula_syntax",
        r#"unexpected character '#'"#,
        "这里不支持通达信的跨周期写法 X#WEEK：请把公式周期选成周线，或者写 WEEK(X)",
    ),
    (
        "formula_syntax",
        r#"unexpected character '(?P<char>.+)'"#,
        "看不懂字符 {char}：请检查是不是多打了符号",
    ),
    ("formula_syntax", r#"^expected ; before"#, "两行之间少了分号 ;"),
    (
        "formula_syntax",
        r#"^'(?P<token>.+)' is not a drawing style"#,
        "输出行逗号后面只能写画线属性（如 COLORRED、NODRAW），{token} 不是",
    ),
    (
        "formula_syntax",
        r#"ends where an expression"#,
        "公式在这里就结束了，后面还少一个值或者表达式",
    ),
    (
        "formula_syntax",
        r#"line (?P<line>\d+), col (?P<col>\d+)"#,
        "少了右括号 )：第 {line} 行第 {col} 列的左括号没有配上",
    ),
    (
        "formula_syntax",
        r#"^unexpected '(?P<token>.+)'"#,
        "这里多了 {token}，或者它前面少了一个值",
    ),
    (
        "formula_unknown_name",
        r#"^unknown name (?P<name>\S+); did you mean (?P<close>\S+)\?"#,
        "不认识 {name}，你是不是想用 {close}？",
    ),
    (
        "formula_unknown_name",
        r#"^unknown name (?P<name>\S+)"#,
        "不认识 {name}：请检查拼写，能用的函数和字段见公式帮助",
    ),
    (
        "formula_unknown_name",
        r#"^(?P<name>\S+) is an indicator"#,
        "{name} 是指标，不是函数：可以用 EMA、SMA、HHV、LLV 等函数写出来，例子见公式帮助",
    ),
    (
        "formula_unknown_name",
        r#"^(?P<name>\S+) is written as an operator"#,
        "{name} 在公式里直接写成运算符：比较写 > < >= <= = <>，组合写 AND、OR",
    ),
    (
        "formula_unknown_name",
        r#"^(?P<name>\S+) is a function"#,
        "{name} 是函数，要带括号和参数，例如 {name}(CLOSE, 5)",
    ),
    (
        "formula_unknown_name",
        r#"^(?P<name>\S+) is used before line (?P<line>\d+)"#,
        "{name} 到第 {line} 行才定义：要先定义再用",
    ),
    (
        "formula_no_output",
        r#""#,
        "公式没有输出：最后一行写成“XG: 条件;”，或者直接写一个不带名字的表达式",
    ),
    (
        "formula_not_constant",
        r#"^(?P<name>\S+)'s period"#,
        "{name} 的周期参数要是常数，例如先写 N:=9; 再写 {name}(CLOSE, N)",
    ),
    (
        "formula_no_data",
        r#"^(?P<name>\S+) needs share capital, which"#,
        "{name} 要用股本数据，这份数据里没有。要用换手率，直接写 HSL（百分数），不用除以股本",
    ),
    (
        "formula_no_data",
        r#"^(?P<name>INDEX[COHLVA]) needs"#,
        "{name} 不能写在公式里。要看大盘，请用策略里的「大盘条件」：选好指数，公式里的 C 就是这个指数的收盘",
    ),
    (
        "not_on_index",
        r#"^(?P<name>\S+) is of stocks"#,
        "{name} 是个股才有的，指数没有：大盘条件里只能用指数自己的开高低收、成交量和成交额",
    ),
    (
        "no_index_bars",
        r#"^the data has no daily bars of the index (?P<index>\S+)$"#,
        "这份数据里没有 {index} 的日线，大盘条件没法判断：请换成沪深300 或中证500，再在数据页点“更新到今天”，更新会带上这两个指数的日线",
    ),
    (
        "market_unknown",
        r#""#,
        "这段日子里，大盘条件没有一天算得出来：指数的日线不够长，或者这段日子没有日线。请把开始日期往后改，或者把公式里的天数改小",
    ),
    (
        "formula_no_data",
        r#"^(?P<name>\S+) needs (?P<what>.+), which"#,
        "{name} 要用{what}，这份数据里没有",
    ),
    (
        "formula_unsupported",
        r#"^(?P<name>\S+) is a drawing function"#,
        "{name} 是画线函数，选股用不上：请删掉这一行",
    ),
    (
        "formula_unsupported",
        r#"^(?P<name>\S+) is not supported"#,
        "暂时不支持 {name}：能用的函数和字段见公式帮助",
    ),
    (
        "formula_needs_bool",
        r#"^(?P<name>\S+) is a number"#,
        "这里要的是条件，但输出 {name} 是数值：请写成比较，例如 {name} > 0",
    ),
    (
        "formula_redefined",
        r#"^(?P<name>\S+) is defined twice"#,
        "{name} 定义了两次：请给其中一个换个名字",
    ),
    (
        "formula_too_long",
        r#"has (?P<n>\d+) characters, more than (?P<max>\d+)"#,
        "公式太长了：{n} 个字符，最多 {max} 个",
    ),
    (
        "future_function",
        r#"^(?P<name>\S+) is a future function"#,
        "{name} 是未来函数，会用到决策日之后的数据：选股和回测里不能用",
    ),
    (
        "needs_series",
        r#"^both sides of (?P<op>\S+) are constants"#,
        "{op} 两边都是常数：至少一边要是随日期变化的量，例如 CLOSE",
    ),
    (
        "needs_series",
        r#"^a constant (?P<value>\S+) where a series"#,
        "这里要一个随日期变化的量，不能只写常数 {value}",
    ),
    (
        "needs_series",
        r#"does not take a quoted name|cannot be computed with"#,
        "引号里的名字只能写在 MEMBER、BOARD、EXCHANGE、CODES 里",
    ),
    (
        "bad_arity",
        r#"^(?P<name>\S+) takes (?P<n>\d+) arguments?, not (?P<m>\d+)"#,
        "{name} 要 {n} 个参数，这里写了 {m} 个",
    ),
    (
        "bad_arity",
        r#"^(?P<name>\S+) takes one quoted name"#,
        "{name} 要一个带引号的名字，例如 {name}('000300.SH')",
    ),
    (
        "bad_arity",
        r#"^CODES takes quoted codes"#,
        "CODES 要带引号的代码，例如 CODES('600000.SH', '000001.SZ')",
    ),
    ("bad_constant", r#"divided by 0"#, "常数除以 0：请检查分母"),
    (
        "period_field",
        r#"^(?P<name>\S+) cannot be read in a (?P<period>week|month)ly formula"#,
        "{unit}公式里不能用 {name}：{unit}只有开高低收、成交量和成交额，请把这个条件单独写成日线条件",
    ),
    (
        "period_nested",
        r#"^(?P<name>\S+) cannot be used in a (?P<period>week|month)ly formula"#,
        "公式周期已经是{unit}，里面不能再写 WEEK 或 MONTH",
    ),
    (
        "period_cross_section",
        r#"^the cross-sectional (?P<name>\S+) cannot be used in a (?P<period>week|month)ly formula"#,
        "{unit}公式里不能用横截面排名 {name}：请把排名单独写成日线因子，例如 CS_RANK(WEEK(…))",
    ),
    (
        "adjusted_level",
        r#"constant (?P<value>\S+)$"#,
        "价格是后复权价，和固定价位 {value} 比会偏离实际价格；比较绝对价位请用 RAW_CLOSE（不复权收盘价）",
    ),
    (
        "formula_shadows",
        r#"^(?P<name>\S+) is a built-in name"#,
        "{name} 本来是内置名字，这一行以后 {name} 指这个变量",
    ),
    (
        "file_has_errors",
        r#"the file has (?P<count>\d+) error\(s\), nothing was imported; the first: (?P<first>.*)$"#,
        "策略文件本身有 {count} 个错误，没有导入任何策略：{first}",
    ),
    (
        "file_too_large",
        r#"the file has (?P<size>[\d.]+) MB of text; at most (?P<max>\d+) MB"#,
        "文件太大：最多 {max} MB，这个文件有 {size} MB，没有导入；可以分成几个文件再导入",
    ),
    (
        "too_many_strategies",
        r#"the file has (?P<count>\d+) strategies; at most (?P<max>\d+)"#,
        "一个文件最多 {max} 个策略，这个文件有 {count} 个，没有导入；可以分成几个文件再导入",
    ),
    (
        "unknown_pick",
        r#"no strategy (?P<n>\d+) in the file, which has (?P<count>\d+)"#,
        "文件里没有第 {n} 个策略，一共只有 {count} 个；没有导入任何策略",
    ),
    (
        "pick_twice",
        r#"strategy (?P<n>\d+) is picked twice"#,
        "第 {n} 个策略选了两次：每个只选一次；没有导入任何策略",
    ),
    (
        "pick_has_errors",
        r#"strategy (?P<n>\d+) \((?P<name>.*)\) has (?P<count>\d+) error\(s\), nothing was imported; the first: (?P<first>.*)$"#,
        "第 {n} 个策略“{name}”有 {count} 个错误，没有导入任何策略：{first}",
    ),
];

struct Rule {
    code: String,
    field: Option<String>,
    pattern: Regex,
    text: String,
}

/// HINTS with the period_field rules in their place: for WEEK then MONTH, each of PERIOD_FIELDS.
fn rules() -> &'static [Rule] {
    static RULES: OnceLock<Vec<Rule>> = OnceLock::new();
    RULES.get_or_init(|| {
        let rule = |code: &str, field: Option<&str>, pattern: &str, text: String| Rule {
            code: code.to_string(),
            field: field.map(str::to_string),
            pattern: Regex::new(pattern).expect("a hint pattern compiles"),
            text,
        };
        let mut found: Vec<Rule> = Vec::new();
        for &(code, field, pattern, text) in HINTS {
            if code == "period_nested" {
                for (op, unit) in [("WEEK", "周线"), ("MONTH", "月线")] {
                    for &(fields, what) in PERIOD_FIELDS {
                        let pattern = format!("^{fields} cannot be read inside {op}");
                        let text = format!("{unit}里不能用{what}，请把这个条件写在{unit}外面");
                        found.push(rule("period_field", None, &pattern, text));
                    }
                }
            }
            found.push(rule(code, field, pattern, text.to_string()));
        }
        found
    })
}

fn formats() -> &'static [(&'static str, Regex, &'static str)] {
    static FOUND: OnceLock<Vec<(&'static str, Regex, &'static str)>> = OnceLock::new();
    FOUND.get_or_init(|| {
        FORMATS
            .iter()
            .map(|&(code, pattern, template)| (code, Regex::new(pattern).expect("a format pattern compiles"), template))
            .collect()
    })
}

/// The hint of the rule an error detail's code, loc and English message tell; None without one.
///
/// hints.py fails (ValueError) where a FORMATS template is no valid format string (none is since #29 doubled the
/// unclosed comment's braces); this gives None there. try_hint reports it, for the operations that must fail as
/// Python's.
pub fn hint(code: &str, loc: &[Loc], message: &str) -> Option<String> {
    try_hint(code, loc, message).unwrap_or(None)
}

/// hint, or the ValueError of Python's str.format on a template it cannot fill.
pub fn try_hint(code: &str, loc: &[Loc], message: &str) -> Result<Option<String>, String> {
    let field = loc
        .iter()
        .rev()
        .find_map(|l| match l {
            Loc::Key(k) => Some(k.as_str()),
            Loc::Index(_) => None,
        })
        .unwrap_or("");
    let found = rules()
        .iter()
        .find(|r| r.code == code && r.field.as_deref().is_none_or(|f| f == field) && r.pattern.is_match(message));
    match found {
        Some(rule) if !rule.text.is_empty() => Ok(Some(rule.text.clone())),
        _ => formatted(code, message),
    }
}

/// The FORMATS hint of a code and message, filled from the message's words.
fn formatted(code: &str, message: &str) -> Result<Option<String>, String> {
    for (rule, pattern, template) in formats() {
        if *rule != code {
            continue;
        }
        let Some(found) = pattern.captures(message) else {
            continue;
        };
        let mut words: Vec<(String, Option<String>)> = pattern
            .capture_names()
            .flatten()
            .map(|name| (name.to_string(), found.name(name).map(|m| m.as_str().to_string())))
            .collect();
        let get = |words: &[(String, Option<String>)], key: &str| -> Option<String> {
            words.iter().find(|(k, _)| k == key).and_then(|(_, v)| v.clone())
        };
        let unit = match get(&words, "period").as_deref() {
            Some("week") => "周线",
            Some("month") => "月线",
            _ => "",
        };
        let what = get(&words, "what").map(|w| {
            MISSING
                .iter()
                .find(|(english, _)| *english == w)
                .map_or(w.clone(), |(_, chinese)| (*chinese).to_string())
        });
        words.retain(|(k, _)| k != "unit" && k != "what");
        words.push(("unit".into(), Some(unit.into())));
        words.push(("what".into(), what));
        return format(template, &words).map(Some);
    }
    Ok(None)
}

/// Python's template.format(**words) for templates of plain {name} fields; None is written None, as str(None).
pub fn format(template: &str, words: &[(String, Option<String>)]) -> Result<String, String> {
    let mut out = String::new();
    let mut chars = template.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '{' if chars.peek() == Some(&'{') => {
                chars.next();
                out.push('{');
            }
            '}' if chars.peek() == Some(&'}') => {
                chars.next();
                out.push('}');
            }
            '}' => return Err("Single '}' encountered in format string".into()),
            '{' => {
                let mut name = String::new();
                loop {
                    match chars.next() {
                        Some('}') => break,
                        Some('{') => return Err("unexpected '{' in field name".into()),
                        Some(c) => name.push(c),
                        None => return Err("expected '}' before end of string".into()),
                    }
                }
                let value = words
                    .iter()
                    .find(|(k, _)| *k == name)
                    .ok_or_else(|| format!("'{name}'"))?;
                out.push_str(value.1.as_deref().unwrap_or("None"));
            }
            c => out.push(c),
        }
    }
    Ok(out)
}
