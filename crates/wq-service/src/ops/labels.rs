//! labels (labels.py; F-19, R-10, R-11): the Chinese name and sentence of every code the operations return. English
//! stays in the text fields, for logs and the command line.
//!
//! The tables are labels.py's, in its order, the Chinese copied as it is but for source_missing: here it is a build that
//! never connects, not a Python package to install.

use indexmap::IndexMap;
use serde_json::Value;
use wq_store::version::Reason;

use crate::hints;
use crate::models::{
    IssueKindLabel, Label, Labels, LabelsRequest, OrderCause, ScopeKind, ScopeLabel, TemplateLabel, UpdateResult,
    WarningLabel,
};
use crate::operations::Answer;
use crate::pyfmt::grouped;
use crate::types::{Date, Param, Params};
use crate::{Context, Exit};

/// (code, name, template, optional clauses by param, repeat separator).
pub type Warning = (
    &'static str,
    &'static str,
    &'static str,
    &'static [(&'static str, &'static str)],
    Option<&'static str>,
);
/// (code, Chinese name, Chinese sentence or template).
pub type Entry = (&'static str, &'static str, &'static str);

pub const WARNINGS: &[Warning] = &[
    (
        "limits_unchecked",
        "涨跌停未核对",
        "这个数据版本没有核对过涨跌停价，判断涨跌停的结果可能不准",
        &[],
        None,
    ),
    (
        "st_unknown",
        "ST 状态缺失",
        "决策日的股票里只有 {known_share:.1%} 知道是否为 ST，不知道的按非 ST 处理",
        &[],
        None,
    ),
    (
        "turnover_unknown",
        "换手率缺失",
        "决策日有成交的股票里只有 {known_share:.1%} 有换手率。没有的不算 0：用到换手率的条件不成立，也不能按它打分",
        &[],
        None,
    ),
    (
        "st_band_fills",
        "按 ST 涨跌幅成交",
        "不知道是否 ST 的股票里，有 {buys} 笔买入按 ST 涨停价、{sells} 笔卖出按 ST 跌停价成交",
        &[],
        None,
    ),
    (
        "stale_holdings",
        "持有停牌过久的股票",
        "{codes} 只股票在最后一根 K 线之后又持有了 {stale_days} 个交易日以上，按最后收盘价估值：最多时占权益 {worst_share:.1%}（{worst_day}），最后一天 {day} 占 {share:.1%}",
        &[],
        None,
    ),
    (
        "market_no_bar",
        "大盘条件缺指数日线",
        "大盘条件有 {days} 天算不出来（{first} 到 {last}）：{name}那天没有日线。算不出来的时候不买，也不因为它卖出",
        &[],
        None,
    ),
    (
        "market_too_few_bars",
        "大盘条件需要更早的日线",
        "大盘条件有 {days} 天算不出来（{first} 到 {last}）：公式要用到更早的{name}日线，数据里还不够多。算不出来的时候不买，也不因为它卖出",
        &[],
        None,
    ),
    (
        "market_no_value",
        "大盘条件没有值",
        "大盘条件有 {days} 天算不出来（{first} 到 {last}）：{name}有日线，但公式没有结果，例如除以了 0。算不出来的时候不买，也不因为它卖出",
        &[],
        None,
    ),
    (
        "market_never_met",
        "大盘条件从没满足",
        "{days} 个调仓日的收盘，{name}都不满足大盘条件或者算不出来，所以一只股票也没有买",
        &[],
        None,
    ),
    (
        "market_day_no_bar",
        "大盘条件缺当天的指数日线",
        "数据里没有{name} {day} 的日线，大盘条件算不出来，所以不买。指数的日线有时比个股晚到，再更新一次数据就会补上",
        &[],
        None,
    ),
    (
        "market_day_too_few_bars",
        "大盘条件需要更早的日线",
        "大盘条件的公式要用到更早的{name}日线，到 {day} 为止数据里还不够多，算不出来，所以不买",
        &[],
        None,
    ),
    (
        "market_day_no_value",
        "大盘条件没有值",
        "{name} {day} 有日线，但大盘条件的公式没有结果，例如除以了 0，所以不买",
        &[],
        None,
    ),
    ("no_picks", "没有选出股票", "所有决策日都没有选出股票", &[], None),
    (
        "delisting_unknown",
        "认不出退市整理期",
        "这份数据没有股票名称，认不出退市整理期，“剔除退市整理期”没有生效",
        &[],
        None,
    ),
    (
        "legacy_index",
        "旧的范围选项",
        "{name}是旧的范围选项，新建策略不再提供；这个策略照样能校验和运行",
        &[],
        None,
    ),
    (
        "index_not_in_data",
        "没有成分股名单",
        "这份数据里没有{name}的成分股名单，用它做范围一只股票也选不出来，请换一个范围",
        &[],
        None,
    ),
    (
        "scope_beyond_data",
        "范围超出数据",
        "这份数据只有{data}的股票，选“{scope}”实际只在这些股票里选。可以在数据页扩大数据范围",
        &[],
        None,
    ),
    (
        "scope_beyond_data_before",
        "早期范围超出数据",
        "{since} 之前只有{data}的数据，选“{scope}”在那之前只在这些股票里选。可以在数据页扩大数据范围",
        &[],
        None,
    ),
    (
        "stocks_not_in_data",
        "名单里有数据中没有的股票",
        "自定义名单里有 {count} 只股票不在这个数据库里：{codes}；选股时它们不会入选",
        &[],
        None,
    ),
    (
        "index_uncovered",
        "指数成分数据不全",
        "{index}：{days} 个决策日不在成分股数据覆盖的范围内",
        &[("first", "（成分数据从 {first} 开始）")],
        Some("；"),
    ),
    (
        "list_days_approximate",
        "上市天数是估算的",
        "有 {codes_at_calendar_start} 只股票不知道上市日期或在数据的日历之前上市，上市天数按下限估算，最少上市天数因此可能多排除了 {cells} 个决策日的股票",
        &[],
        None,
    ),
    (
        "max_weight_cash",
        "单股上限留下现金",
        "{days} 个决策日因为单股权重上限，平均有 {mean_share:.1%} 的权益留作现金",
        &[],
        None,
    ),
    (
        "delisted_holdings",
        "持仓退市",
        "{codes} 只持仓在退市日开盘时清掉，按最后收盘价值 {amount:,.2f} 元，最大一笔占前一日权益的 {max_share:.1%}；其中 {mergers} 只归为吸收合并或私有化",
        &[],
        None,
    ),
    (
        "delisting_approximate",
        "退市日是估算的",
        "退市日取自证券表的最后交易日，不是官方日期：{earlier_codes} 只持仓在它之后的第一个交易日按零减记，可能早于官方退市，也可能只是停牌；其中 {maybe_suspended} 只看不出是强制退市",
        &[],
        None,
    ),
    (
        "data_anomaly",
        "用到了异常数据",
        "用到 {codes} 只股票的 {cells} 个异常数据（错误 {error_cells}、可疑 {suspicious_cells}、提示 {notice_cells}）：{decisions} 次决策在信号窗口里读到，{fills} 笔订单落在上面",
        &[
            ("max_share_day", "；持仓最高时占权益 {max_share:.1%}（{max_share_day}）"),
            (
                "unavoidable",
                "；被排除的级别里还有 {unavoidable} 处用到的数据无法靠剔除当天去掉",
            ),
        ],
        None,
    ),
    (
        "strategy_version_changed",
        "策略格式版本变了",
        "这个版本按策略格式 {saved} 保存，现在按格式 {current} 读取，含义可能有变化",
        &[],
        None,
    ),
    (
        "meta_rebuilt",
        "策略索引已重建",
        "meta.json 和 {versions} 个版本文件不一致，已按版本文件读取",
        &[],
        None,
    ),
    (
        "meta_unreadable",
        "策略索引现在读不了",
        "meta.json 现在读不了（{reason}）：名称先显示为编号，备注和归档状态看不到，保存时间取自版本文件。这个文件本身\
         可能没有问题，请检查它的权限，或者关掉正在使用它的程序",
        &[],
        None,
    ),
    (
        "pool_unreadable",
        "股票池现在读不出来",
        "这个策略引用的股票池{pool}现在读不出来（{reason}），没法比较名单有没有变化；策略仍用它自己存的那份名单",
        &[],
        None,
    ),
    (
        "version_unreadable",
        "版本文件读不出来",
        "版本 {versions} 的文件读不出来，已略过这些版本，其余版本照常读取",
        &[],
        None,
    ),
    (
        "fees_unknown",
        "当时的费率没有记下来",
        "这次回测当时用的费率没有记下来，结果不受影响",
        &[],
        None,
    ),
    (
        "run_replaced",
        "替换了以前的结果",
        "同样的回测以前存过一次，这次算出来的结果不一样，已经换成这次的：{what}",
        &[],
        None,
    ),
    (
        "formula_recompiled",
        "公式编译结果变了",
        "这个版本保存以后，公式按现在的规则编译出来不一样了：策略的哈希从 {saved} 变成了 {now}，回测结果可能不同",
        &[],
        None,
    ),
    (
        "screen_without_holdings",
        "没有持仓的选股",
        "这个策略只按卖出规则卖，要知道持仓才能判断今天卖什么；这里按没有持仓选股，可以打开模拟持仓",
        &[],
        None,
    ),
    (
        "week_open",
        "本周的周线还没算进去",
        "{day} 是数据的最后一天，还不知道下一个交易日是不是在下周，周线条件用的是截至 {end} 的上一周的值",
        &[],
        None,
    ),
    (
        "month_open",
        "本月的月线还没算进去",
        "{day} 是数据的最后一天，还不知道下一个交易日是不是在下个月，月线条件用的是截至 {end} 的上个月的值",
        &[],
        None,
    ),
];

pub const ISSUE_KIND_TEXT: &[Entry] = &[
    (
        "own_row_dropped",
        "自己的数据里有行没有导入",
        "自己的数据里这一行有数字读不出来，或者价格不大于 0，没有导入",
    ),
    (
        "own_price_order",
        "自己的数据价格不合理",
        "自己的数据里这根 K 线的开高低收对不上（最高价低于其他价格，或者最低价高于其他价格），按原样导入",
    ),
    (
        "off_scale",
        "量额与价格不符",
        "种子数据的成交量、成交额和价格对不上，这根 K 线没有导入",
    ),
    (
        "removed_security",
        "整只股票被删除",
        "这只股票每根 K 线都量额与价格不符，整只没有导入",
    ),
    (
        "adj_blip",
        "复权价尖峰",
        "种子数据的复权价出现尖峰，复权因子和推算的昨收绕开了它",
    ),
    (
        "invalid_member_code",
        "成分代码无效",
        "指数成分里的这个代码不是股票，这段成分记录没有导入",
    ),
    (
        "bar_added",
        "仅 BaoStock 有的 K 线",
        "这根 K 线只有 BaoStock 有，整根只有一个来源",
    ),
    (
        "bar_unconfirmed",
        "BaoStock 缺的 K 线",
        "种子有、BaoStock 没有的 K 线，已删除，这一天按缺数据处理",
    ),
    (
        "duplicate_code",
        "重复的代码",
        "新代码复制了旧代码的 K 线，重复的那份已删除",
    ),
    (
        "price_mismatch",
        "价格不一致（已改正）",
        "两个来源的开高低收不一致，按批准的处理和核实记录改正了",
    ),
    (
        "average_price",
        "均价超出区间（已处理）",
        "成交额除以成交量落在当天最高最低价之外，按批准的处理取种子、置空或改正",
    ),
    (
        "amount_carried",
        "成交额沿用前一天（已改正）",
        "BaoStock 的成交额照搬了前一根 K 线而成交量不同，按批准的处理改正了",
    ),
    (
        "stale_volume",
        "停牌日的旧成交量（已处理）",
        "停牌那天的行带着旧的成交量，按批准的处理不建 K 线",
    ),
    (
        "volume_truncated",
        "快照截断（已改正）",
        "BaoStock 当天的快照在收盘前截断，按批准的处理改正了成交量和成交额",
    ),
    (
        "preclose_odd",
        "昨收不是整分（已处理）",
        "BaoStock 的交易所昨收不是整分，按批准的处理保留或改正",
    ),
    (
        "price_noted",
        "价格已核实，仅记录",
        "按批准的处理定了价格，核实后保留的就是对的值，只做记录",
    ),
    (
        "price_unverified",
        "价格未经外部核实",
        "按批准的处理定了价格，只有内部证据，没有外部来源核对",
    ),
    (
        "volume_noted",
        "量额已核实，仅记录",
        "按批准的处理定了成交量或成交额，核实后保留的就是对的值，只做记录",
    ),
    (
        "volume_unverified",
        "量额未经外部核实",
        "按批准的处理定了成交量或成交额，只有内部证据，没有外部来源核对",
    ),
    (
        "close_preclose_off",
        "收盘价与次日昨收不符",
        "收盘价不等于下一交易日的交易所昨收，中间也没有除权，收盘价可疑",
    ),
    (
        "snapshot_truncated",
        "当天快照疑似截断",
        "当天很多收盘价对不上次日昨收，数据源的快照可能在收盘前截断，量额可能偏少",
    ),
    (
        "volume_mismatch",
        "成交量不一致",
        "两个来源的成交量相差超过一手，保留 BaoStock 的值",
    ),
    (
        "amount_mismatch",
        "成交额不一致",
        "两个来源的成交额不一致，保留 BaoStock 的值",
    ),
    (
        "preclose_mismatch",
        "昨收不一致",
        "BaoStock 的交易所昨收和库里原来的不同，已替换",
    ),
    (
        "tradestatus_conflict",
        "交易状态与 K 线矛盾",
        "交易状态说停牌却有 K 线，或说交易却没有 K 线",
    ),
    (
        "before_first_bar",
        "首根 K 线之前的状态",
        "这只股票第一根 K 线之前的状态行，已删除",
    ),
    (
        "event_unconfirmed",
        "未证实的除权事件",
        "种子有、BaoStock 没有的除权事件，已删除",
    ),
    ("event_added", "新增的除权事件", "只有 BaoStock 有的除权事件"),
    ("step_mismatch", "除权幅度不一致", "两个来源的复权跳变幅度不同，已替换"),
    (
        "event_missing",
        "复权因子缺事件",
        "交易所昨收显示这天除权，复权因子里却没有",
    ),
    (
        "event_unimplied",
        "复权跳变没有依据",
        "复权因子在这天跳变，交易所昨收却看不出除权",
    ),
    (
        "event_step_off",
        "复权跳变幅度不符",
        "复权因子的跳变幅度和交易所昨收推出的不一样",
    ),
    ("no_bars", "没有 K 线的代码", "这个代码没有任何 K 线，已从证券表删除"),
    (
        "limit_breach",
        "超出涨跌停",
        "这根 K 线超出了它的涨跌停价，当天的涨跌停按未知处理",
    ),
];

/// The names and sentences of the kinds only the App's merge records, in the order of wq_store::issue_kinds'
/// APP_ISSUE_KINDS, which gives their table, class and level.
pub const APP_ISSUE_KIND_TEXT: &[Entry] = &[
    (
        "price_order",
        "价格不合理",
        "BaoStock 这根 K 线的开高低收对不上（有价格不大于 0，或最高价低于其他价格、最低价高于其他价格），按原样保留",
    ),
    (
        "price_differs",
        "补数据时价格不一致",
        "补数据时 BaoStock 的开高低收和已存的不一样，保留已存的值，不知道哪边对",
    ),
    (
        "volume_differs",
        "补数据时成交量不一致",
        "补数据时 BaoStock 的成交量和已存的相差超过容差，保留已存的值，不知道哪边对",
    ),
    (
        "amount_differs",
        "补数据时成交额不一致",
        "补数据时 BaoStock 的成交额和已存的相差超过容差，保留已存的值，不知道哪边对",
    ),
    (
        "source_differs",
        "补数据时昨收不一致",
        "已存的昨收本来就来自 BaoStock，和这次补数据的昨收不一样，保留已存的值",
    ),
    (
        "row_malformed",
        "行读不出来",
        "BaoStock 这一行的价格、昨收、成交量或成交额读不出来，没有导入，那天读成缺数据",
    ),
    (
        "price_missing",
        "缺价格",
        "BaoStock 这一行的开高低收或成交额是空的，没有导入，那天读成缺数据",
    ),
    (
        "outside_span",
        "区间外有成交",
        "这一行在股票已有 K 线的区间之外（第一根之前、最后一根之后，或代码不在已有的股票里），没有导入；可能是区间本身不对",
    ),
    (
        "duplicate_row",
        "同一天重复的行",
        "BaoStock 同一只股票同一天有不止一行：内容相同只留一行，内容不同整天都不导入",
    ),
    (
        "status_malformed",
        "交易状态读不出来",
        "BaoStock 这一行的交易状态或 ST 标记读不出来，没有导入，那天的停牌和 ST 读成未知",
    ),
    (
        "index_row_malformed",
        "指数日线的行读不出来",
        "指数日线这一行的日期、代码或数字读不出来，或者同一天有两行内容不同，没有导入，那天读成缺数据",
    ),
    (
        "members_unusable",
        "成分名单没用上",
        "BaoStock 给的成分名单是空的，或者名单里的更新日期读不出来，没有用上。这段时间沿用上一份名单，成分可能过时；没有上一份的，这段时间没有成分股",
    ),
    (
        "member_count_off",
        "成分名单只数不对",
        "BaoStock 给的这份指数成分名单，只数和应有的相差超过 1%。名单照样用了，所以这段时间的成分可能多了或者少了",
    ),
    (
        "basic_malformed",
        "股票资料读不出来",
        "这只股票的上市或退市日期读不出来，或者同一只股票出现两次而内容不同，名称和日期沿用已有的",
    ),
    (
        "factor_unusable",
        "复权因子没用上",
        "BaoStock 的复权因子读不出来、缺失或互相冲突，保留已存的因子；如果因此漏了除权，会另外记一条除权事件缺失",
    ),
    (
        "code_malformed",
        "不是沪深股票的行",
        "这一行的代码读不出来，或者是 B 股、基金等不是沪深股票的代码，没有导入，不碰任何股票的数据",
    ),
    (
        "turn_malformed",
        "换手率读不出来",
        "BaoStock 这一行的换手率读不出来，换手率留空，这根 K 线照常导入",
    ),
    (
        "own_not_joined",
        "自己的数据没有接上新数据",
        "导入的这只股票没有接着更新，停在导入的最后一天：它没有复权因子，或者 BaoStock 没有它（比如北京的股票），或者 BaoStock 的前收盘价和导入的最后一个收盘价对不上。回测里按停牌算，不当成退市",
    ),
];

pub const ISSUE_ACTION_TEXT: &[Entry] = &[
    (
        "row_dropped",
        "没有采用这行",
        "这行数据没有进库；除非状态表说停牌，这天按缺数据处理",
    ),
    ("security_removed", "删除该代码", "这个代码从证券表删除"),
    (
        "excluded_from_adj_factor_and_preclose",
        "复权时绕开",
        "算复权因子和推算昨收时跳过这个值",
    ),
    ("span_dropped", "删除该段", "这段成分记录没有进库"),
    ("row_added", "新增该行", "这行数据只来自一个来源"),
    ("duplicate_dropped", "删除重复", "重复的那份已删除"),
    (
        "resolved_baostock",
        "按处理取 BaoStock",
        "按批准的处理保留 BaoStock 的值",
    ),
    ("resolved_seed", "按处理取种子", "按批准的处理采用库里原来（种子）的值"),
    ("resolved_null", "按处理置空", "按批准的处理把成交额置为未知，K 线保留"),
    (
        "resolved_no_bar",
        "按处理不建 K 线",
        "按批准的处理不建这根 K 线，这天按停牌处理",
    ),
    (
        "resolved_corrected",
        "按核实记录改正",
        "按批准的处理，用核实记录里的值改正",
    ),
    ("flagged", "仅标记", "数据没有改动，只是标出来供查看"),
    ("value_replaced", "替换为新值", "库里的值换成了新来源的值"),
    ("bar_kept", "保留 K 线", "保留这根 K 线"),
    ("no_bar", "没有 K 线", "这天没有 K 线"),
    ("status_dropped", "删除状态行", "这行状态没有进库"),
    ("event_dropped", "删除事件", "这个除权事件没有进库"),
    ("event_added", "新增事件", "这个除权事件只来自 BaoStock"),
    ("limits_voided", "涨跌停置为未知", "这天的涨跌停按未知处理"),
];

/// What the App's merge does.
pub const APP_ISSUE_ACTION_TEXT: &[Entry] = &[
    (
        "not_joined",
        "没有接着更新",
        "这只股票已有的数据不变，以后的更新不再加它",
    ),
    (
        "value_dropped",
        "该值留空",
        "只有这个值没有进库，这一行的其他数据照常导入",
    ),
    ("stored_kept", "保留已有的", "取到的没有用上，库里已有的不变"),
    (
        "spans_kept",
        "不用这份名单",
        "这份成分名单没有用上；有上一份名单的沿用上一份，没有的这段时间没有成分股",
    ),
];

pub const METRICS: &[Entry] = &[
    ("trading_days", "交易日数", "回测覆盖的交易日个数"),
    ("total_return", "总收益", "期末权益相对期初的涨幅"),
    ("annual_return", "年化收益", "按每年交易日数折算的复合收益率"),
    ("annual_volatility", "年化波动", "日收益率标准差按年折算"),
    ("sharpe", "夏普比率", "超出无风险利率的收益除以波动，按年折算"),
    (
        "annual_return_ex_best",
        "去掉最好几天的年化收益",
        "去掉收益最高的一部分交易日后的年化收益，看收益是否靠少数几天",
    ),
    ("max_drawdown", "最大回撤", "权益从高点回落的最大幅度"),
    ("max_drawdown_peak", "最大回撤起点", "最大回撤开始前的权益高点日期"),
    ("max_drawdown_trough", "最大回撤低点", "最大回撤的最低点日期"),
    ("max_drawdown_recovery", "最大回撤恢复日", "权益重新回到高点的日期"),
    ("max_drawdown_days", "最大回撤持续天数", "从高点到恢复所用的交易日数"),
    (
        "max_days_without_new_high",
        "最长未创新高天数",
        "权益连续没有创新高的最长交易日数",
    ),
    ("win_rate_daily", "日胜率", "收益为正的交易日占比"),
    ("win_rate_weekly", "周胜率", "收益为正的周占比"),
    ("win_rate_monthly", "月胜率", "收益为正的月占比"),
    ("excess_win_rate_daily", "日超额胜率", "跑赢基准的交易日占比"),
    ("excess_win_rate_weekly", "周超额胜率", "跑赢基准的周占比"),
    ("excess_win_rate_monthly", "月超额胜率", "跑赢基准的月占比"),
    ("benchmark_missing_days", "基准缺失天数", "基准没有行情的交易日数"),
    ("tracking_error", "跟踪误差", "相对基准的超额收益的年化波动"),
    ("information_ratio", "信息比率", "年化超额收益除以跟踪误差"),
    ("turnover", "年化换手率", "每年买卖金额相对权益的倍数"),
    ("avg_holding_days", "平均持有天数", "每次持有一只股票的平均交易日数"),
    (
        "executable_order_share",
        "可成交订单占比",
        "调仓订单里成交（含部分成交）的比例",
    ),
    ("capacity_max", "容量占比最大值", "单笔成交额占当天该股成交额的最大比例"),
    (
        "capacity_p95",
        "容量占比 95 分位",
        "单笔成交额占当天该股成交额比例的 95 分位",
    ),
    (
        "capacity_unknown_fills",
        "容量未知的成交",
        "当天成交额未知、算不出容量占比的成交笔数",
    ),
];

pub const METRIC_REASONS: &[Entry] = &[
    ("too_few_periods", "周期太少", "交易日太少，算不出这个指标"),
    ("zero_volatility", "波动为零", "收益没有波动，比率无法计算"),
    ("no_benchmark", "没有基准", "这次回测没有设置基准"),
    ("too_few_benchmark_days", "基准天数太少", "基准有行情的交易日太少"),
    ("no_periods", "没有完整周期", "没有一个完整的周或月"),
    ("no_drawdown", "没有回撤", "权益从未回落"),
    ("not_recovered", "尚未恢复", "回测结束时还没有回到之前的高点"),
    ("no_trade_values", "没有成交金额", "没有成交，算不出换手率"),
    ("no_positions", "没有持仓", "从未持有股票"),
    ("never_held", "从未持有", "没有一次完整的持有"),
    ("no_orders", "没有订单", "回测中没有任何订单"),
    ("no_rebalance_orders", "没有调仓订单", "只有退市处理，没有调仓订单"),
    ("no_order_amounts", "没有订单金额", "订单没有成交金额"),
    ("no_fills", "没有成交", "没有任何成交"),
    ("no_day_amounts", "缺当天成交额", "成交的股票当天成交额未知"),
];

/// Why only the App leaves a metric out.
pub const APP_METRIC_REASON_TEXT: &[Entry] = &[(
    "too_large",
    "数太大，算不出来",
    "结果超出了程序能表示的范围，其他指标不受影响",
)];

pub const UNITS: &[Entry] = &[
    ("fraction", "比例", "0 到 1 之间的比例，显示为百分比"),
    ("ratio", "比率", "无单位的比值"),
    ("days", "天", "交易日数"),
    ("date", "日期", "一个日期"),
    ("count", "个数", "计数"),
];

pub const FUNNEL_KINDS: &[Entry] = &[
    ("listed", "在市", "决策日已上市、未退市"),
    ("bar", "有 K 线", "决策日有 K 线（没有停牌、不缺数据）"),
    (
        "universe",
        "范围",
        "在策略的范围里：沪深全部或自定义名单，以及自定义的范围条件",
    ),
    ("pool", "股票池", "股票池的一项：指数成分、板块、剔除 ST、上市天数"),
    ("condition", "条件", "一个筛选条件"),
    ("group", "条件组", "一组条件，全部或任一满足"),
    ("scored", "打分", "所有因子都有值、参与排名"),
    ("targets", "入选", "排名进入持仓数"),
    ("backups", "备选", "排名在入选之后的备选"),
];

pub const ORDER_STATUSES: &[Entry] = &[
    ("filled", "全部成交", "按要求的股数全部成交"),
    ("partial", "部分成交", "现金不够，只成交了一部分"),
    ("rejected", "未成交", "订单被拒，原因见订单原因"),
];

pub const ORDER_REASONS: &[Entry] = &[
    ("no_position", "没有持仓", "要卖的股票并没有持仓"),
    ("no_bar", "当天没有 K 线", "成交日停牌或缺数据，无法成交"),
    ("limit_unknown", "涨跌停未知", "当天涨跌停价未知，保守起见不成交"),
    ("limit_up", "涨停买不进", "开盘即涨停封板，买单无法成交"),
    ("limit_down", "跌停卖不出", "开盘即跌停封板，卖单无法成交"),
    ("t1", "T+1 限制", "当天买入的股票不能当天卖出"),
    ("lot", "不足一手", "按手数取整后不足一手"),
    ("cash", "现金不足", "现金不够买入一手"),
    ("delist_write_down", "退市减记", "退市日按规则把持仓减记"),
    ("delist_exit", "退市按收盘价清仓", "退市日按最后收盘价把持仓换成现金"),
];

pub const SELL_KINDS: &[Entry] = &[
    ("universe", "调出范围", "不再满足策略的范围或股票池"),
    ("filter", "未通过筛选", "没有通过某个筛选条件"),
    ("no_score", "没有分数", "某个因子没有值，无法排名"),
    ("rank", "排名下降", "跌出持有范围"),
    ("slots", "名额已满", "排名靠前的股票占满了持仓名额"),
];

pub const DELISTING_TREATMENTS: &[Entry] = &[
    ("write_down", "减记", "退市日把持仓按回收比例减记为现金（默认为零）"),
    ("exit", "按最后收盘价卖出", "退市日按最后收盘价把持仓换成现金"),
    ("hold", "继续持有", "退市后照旧持有，按最后收盘价估值"),
];

pub const DELISTING_KINDS: &[Entry] = &[
    ("forced", "强制退市", "名称带“退”或最后收盘价低于 1 元"),
    ("merger", "吸收合并或私有化", "有官方退市日和名称，不是强制退市"),
    (
        "suspension",
        "长期停牌",
        "官方日期显示仍然上市，或者是导入以后没有接上新数据的股票",
    ),
    ("unknown", "原因不明", "数据里看不出退市原因"),
];

pub const ANOMALY_CLASSES: &[Entry] = &[
    ("price", "价格", "开高低收或昨收"),
    ("volume", "量额", "成交量或成交额"),
    ("bar", "整根 K 线", "整根 K 线只有一个来源"),
    ("gap", "缺数据", "应有 K 线的一天没有 K 线"),
    ("limits", "涨跌停", "当天的涨跌停价"),
    ("status", "交易状态", "停牌或交易的状态"),
    ("adjustment", "复权", "复权因子或除权事件"),
];

pub const ANOMALY_LEVELS: &[Entry] = &[
    ("error", "错误", "和交易所数据矛盾，已经改正"),
    ("suspicious", "可疑", "内部有矛盾，没有外部核实"),
    ("notice", "提示", "口径不同，或者数据其实没错"),
];

pub const ERROR_CODES: &[Entry] = &[
    ("admits_beijing", "包含北交所", "范围会包含北交所股票，需要显式写明"),
    ("bad_arity", "参数个数不对", "函数的参数个数不对"),
    ("bad_constant", "常数不合法", "常数不是有限的数"),
    (
        "bad_file",
        "文件无法导入",
        "这个文件不是 WeQuant 导出的回测、数据版本或策略文件，或者内容被改过",
    ),
    ("bad_ref", "引用无效", "引用的名称或编号不存在"),
    (
        "cannot_vary",
        "不能试这个数字",
        "这一项不能用来试几组：只能选策略和成交设置里填的数字，停用的条件和因子里的不行",
    ),
    (
        "code_has_errors",
        "策略代码有错",
        "策略代码还有错误，没有保存：先按检查结果改好",
    ),
    (
        "descriptive_field",
        "不能用描述字段",
        "这个字段只用来展示，不能用在信号里，否则会用到未来信息",
    ),
    ("duplicate_name", "名称重复", "同一层里的名称重复了"),
    ("duplicate_value", "取值重复", "列表里有重复的值"),
    (
        "file_has_errors",
        "策略文件有错",
        "策略文件本身有错误，没有导入任何策略",
    ),
    ("file_too_large", "文件太大", "策略文件超过 2 MB，没有导入"),
    (
        "file_in_use",
        "文件被占用",
        "有文件正被别的程序打开，这次没有做任何改动；关掉那个程序后再试",
    ),
    (
        "formula_needs_bool",
        "需要条件",
        "这里要一个真或假的条件，公式的输出却是数值",
    ),
    ("formula_no_data", "没有这项数据", "公式用的函数要一项数据里没有的数据"),
    ("formula_no_output", "公式没有输出", "公式里没有输出行"),
    ("formula_not_constant", "参数要是常数", "函数的周期参数要是常数"),
    ("formula_redefined", "名字定义了两次", "同一个变量名定义了两次"),
    ("formula_syntax", "公式写法有误", "公式的写法不对，例如少了括号或分号"),
    ("formula_too_long", "公式太长", "公式的字数超过了上限"),
    ("formula_unknown_name", "不认识的名字", "公式里用了不认识的函数或变量"),
    ("formula_unsupported", "暂不支持的函数", "这个通达信函数暂时还不能用"),
    ("future_function", "用到未来数据", "这个写法会读到决策日之后的数据"),
    ("hash_mismatch", "文件被改动", "保存后的策略版本文件被手工改过"),
    ("job_unfinished", "任务还没完成", "任务完成后才有结果"),
    ("missing_key", "缺少字段", "缺少必填字段"),
    (
        "mode_mismatch",
        "编辑方式不同",
        "这个策略是用另一种方式编辑的：表单和代码的策略不能互相保存为新版本，请另存为新策略",
    ),
    ("needs_condition", "需要条件表达式", "这里需要一个真或假的条件"),
    ("needs_integer", "需要整数", "这里需要一个整数"),
    ("needs_series", "需要序列", "这里需要一个随日期变化的序列"),
    ("negative_window", "窗口不能为负", "窗口长度不能是负数"),
    ("no_data", "没有数据", "所选范围内没有数据"),
    ("no_job_queue", "没有任务队列", crate::jobs::NONE),
    ("no_resolutions", "没有裁决文件", "数据目录里没有裁决文件"),
    (
        "no_route",
        "没有这个接口",
        "这个地址上没有操作，操作是 POST /api/<操作名>",
    ),
    ("no_file", "没有这个文件", "要导入的文件不存在"),
    (
        "own_data",
        "自己导入的数据做不了",
        "数据是自己导入的，里面没有这一步要用的东西；数据没有改动",
    ),
    (
        "no_stock_basic",
        "没有股票基础信息",
        "还没有从 BaoStock 取过股票基础信息（stock_basic）",
    ),
    (
        "source_unreachable",
        "连不上 BaoStock",
        "BaoStock 无法访问或登录失败，数据库没有改动",
    ),
    (
        "source_no_network",
        "没有联网",
        "查不到 BaoStock 的地址，多半是这台电脑没有联网；已经下载的都还在",
    ),
    (
        "source_no_connection",
        "连不上 BaoStock 的服务器",
        "网络是通的，但 BaoStock 的服务器不接受连接：可能在维护，也可能被防火墙或代理挡住了；已经下载的都还在",
    ),
    (
        "source_no_answer",
        "BaoStock 没有回答",
        "连上了 BaoStock，但它不回答，或者说到一半断开了；已经下载的都还在",
    ),
    (
        "source_garbled",
        "BaoStock 的回答读不出来",
        "BaoStock 传来的内容不完整或者格式不对，没有用上；已经下载的都还在",
    ),
    (
        "source_server_error",
        "BaoStock 自己出错了",
        "BaoStock 的服务器说它那边出了错，只能等它恢复；已经下载的都还在",
    ),
    (
        "source_blocked",
        "BaoStock 封了你的网络地址",
        "BaoStock 把你的网络地址放进了黑名单，WeQuant 已经停下，不再发请求；已经下载的都还在",
    ),
    (
        "source_login_full",
        "BaoStock 的登录数满了",
        "BaoStock 说现在登录的人太多，要过几分钟再登录；已经下载的都还在",
    ),
    (
        "source_login_refused",
        "BaoStock 不让登录",
        "BaoStock 拒绝了登录，再试也没有用；已经下载的都还在",
    ),
    (
        "source_outdated",
        "BaoStock 要求新版本",
        "BaoStock 换了新的接口，要先更新 WeQuant 才能下载；已经下载的都还在",
    ),
    (
        "source_taken_over",
        "别的程序也在用 BaoStock",
        "BaoStock 同一时间只让一个程序用，别的程序抢走了登录；已经下载的都还在",
    ),
    (
        "source_many_logins",
        "登录太频繁，歇一会儿",
        "十分钟里已经登录了 10 次，再登录可能被 BaoStock 封掉，所以先歇一会儿",
    ),
    (
        "source_day_limit",
        "今天的次数快用完了",
        "BaoStock 每天允许的请求次数今天快用完了，明天接着下；已经下载的都还在",
    ),
    (
        "source_too_many_missing",
        "缺的股票太多",
        "没有取到的股票太多，用这样的数据回测会不准，所以没有存成数据；已经下载的都还在",
    ),
    (
        "source_bad_request",
        "BaoStock 不接受这个请求",
        "BaoStock 说请求不对，再试也没有用：可能它的接口变了，请看看 WeQuant 有没有新版本",
    ),
    (
        "source_missing",
        "这个试用版不连接 BaoStock，不能更新",
        "这个试用版不连接 BaoStock，没法下载数据；数据库没有改动",
    ),
    (
        "store_exists",
        "已经有数据",
        "这个数据目录里已经有数据：请换一个空的数据目录再导入",
    ),
    (
        "store_busy",
        "数据库正在被占用",
        "另一个写入或 BaoStock 任务正在进行，请稍后再试；数据库没有改动",
    ),
    ("no_store", "没有数据库", "数据目录里还没有数据库"),
    ("no_directory", "没有这个文件夹", "这个文件夹不存在"),
    ("no_access", "没有权限", "没有权限打开或写入这个文件夹"),
    ("bad_name", "名称不能用", "文件夹名称为空，或者含有不能用的字符"),
    ("exists", "已经存在", "同名的文件夹已经存在"),
    ("not_a_data_root", "不是数据目录", "这个文件夹里没有 WeQuant 数据"),
    ("python_data_root", "Python 版的数据", crate::folders::PYTHON_DATA),
    (
        "data_root_incomplete",
        "数据不完整",
        "数据版本记录不完整，缺少文件或者读不出来",
    ),
    (
        "not_empty",
        "文件夹不是空的",
        "新位置要是一个空文件夹，或者还不存在的文件夹",
    ),
    (
        "inside",
        "位置互相包含",
        "新位置不能在当前数据目录里面，当前数据目录也不能在新位置里面",
    ),
    (
        "inside_app_folder",
        "在程序自己的目录里",
        "这个文件夹在 WeQuant 自己的目录里，卸载或更新时可能被一起删掉：请换一个位置",
    ),
    (
        "home_is_given",
        "打开时指定了数据文件夹",
        "这次打开时已经指定了数据文件夹，换了位置，下次打开还是会去找原来的",
    ),
    ("not_a_setting", "不是可改的设置", "这一项由 App 自己决定，不能改"),
    (
        "versions_changed",
        "数据版本变了",
        "数据版本刚刚变了，请看过现在的版本再选",
    ),
    ("change_not_possible", "这一版不能这样改", "这个数据版本不能这样改"),
    (
        "job_result_unreadable",
        "任务做完了，结果读不出来",
        crate::jobs::UNREADABLE,
    ),
    ("no_space", "空间不够", "新位置所在的磁盘可用空间不够放下这些数据"),
    (
        "copy_mismatch",
        "复制结果不一致",
        "复制后的数据和原来的对不上，已经清理掉复制的部分，原数据没有变",
    ),
    ("not_a_choice", "不在可选值里", "取值不在允许的选项里"),
    ("not_a_decision_day", "不是决策日", "这一天不是这次运行的决策日或成交日"),
    ("not_a_form", "不是表达式", "不是合法的表达式写法"),
    ("not_a_trading_day", "不是交易日", "这一天不是交易日"),
    ("not_json", "不是 JSON", "内容不是合法的 JSON"),
    ("not_utf8", "不是 UTF-8 文字", "文件不是 UTF-8 编码的文字"),
    (
        "number_changed",
        "公式改过了",
        "公式改过以后，这个位置上已经不是原来那个数字：请重新选要试的数字",
    ),
    ("out_of_range", "超出范围", "数值超出允许的范围"),
    (
        "pick_has_errors",
        "选中的策略有错",
        "选中的策略有错误，没有导入任何策略",
    ),
    ("pick_twice", "选了两次", "同一个策略选了两次，没有导入"),
    (
        "period_cross_section",
        "周期里不能排名",
        "周线、月线里不能用横截面排名，排名要在决策日的股票池里排",
    ),
    (
        "period_field",
        "周期里不能用这个字段",
        "周线、月线里只能用开高低收、昨收、成交量和成交额",
    ),
    ("period_nested", "周期不能嵌套", "周线、月线里不能再套周线或月线"),
    (
        "outside_data_root",
        "数据目录指向外部",
        "数据目录里有文件夹指向数据目录之外，为避免改动其他位置的数据，拒绝写入和清理；只读操作照常可用",
    ),
    ("requires", "缺少前提", "这个设置需要另一个设置一起出现"),
    ("reserved_name", "保留名称", "这个名称是保留字，不能用"),
    (
        "saved_by_newer",
        "更新版本保存的",
        "这个文件是用更新版本的 WeQuant 保存的，它没有坏：把 WeQuant 更新到最新版就能打开",
    ),
    (
        "run_outdated",
        "计算规则改过了",
        "这次回测以后，计算规则改过了，重新计算会得到别的结果",
    ),
    (
        "too_many_sets",
        "组数太多",
        "一次最多试 30 组，两个数字就是两两组合：请少填几个值",
    ),
    ("too_many_strategies", "策略太多", "一个文件最多 500 个策略，没有导入"),
    ("too_deep", "嵌套太深", "表达式嵌套层数太多"),
    ("too_large", "表达式太大", "表达式的节点太多"),
    ("undetermined", "无法批准", "这条处理需要外部证据，不能直接批准"),
    ("unknown_code", "没有这只股票", "数据里没有这个代码"),
    ("unknown_field", "没有这个字段", "表达式里用了不存在的字段"),
    ("unknown_job", "没有这个任务", "没有这个任务，或者它已经被清理"),
    ("unknown_pick", "没有这一项", "文件里没有选中的这个策略，没有导入"),
    ("unknown_pool", "没有这个股票池", "没有这个股票池，可能已经删除"),
    ("unknown_key", "多余的字段", "出现了不认识的字段"),
    ("unknown_operator", "没有这个函数", "表达式里用了不存在的函数"),
    ("unknown_run", "没有这次运行", "回测记录里没有这个编号"),
    ("unknown_strategy", "没有这个策略", "没有保存过这个策略"),
    ("unknown_version", "没有这个版本", "这个策略没有这个版本"),
    ("version_not_kept", "数据版本已清理", "这个数据版本已经不在了"),
    (
        "wrong_content_type",
        "不是 JSON 请求",
        "提交的内容不是 JSON，服务没有处理这个请求",
    ),
    (
        "wrong_host",
        "地址不对",
        "请求不是发给本机的 WeQuant 地址，服务没有处理这个请求",
    ),
    (
        "wrong_token",
        "口令不对",
        "请求没有带访问口令，或者口令已经过期，服务没有处理这个请求",
    ),
    ("wrong_type", "类型不对", "取值的类型不对"),
];

pub const EXITS: &[Entry] = &[
    ("OK", "成功", "操作成功"),
    ("PROBLEMS", "发现问题", "检查完成并发现了需要处理的问题"),
    ("USAGE", "请求有误", "参数或输入不合法"),
    ("NOT_FOUND", "找不到", "没有这个数据库、版本、代码、交易日、策略或运行"),
    ("UNREACHABLE", "连不上数据源", "数据源无法访问"),
    ("LOCKED", "正在被占用", "另一个写入正在进行，请稍后再试"),
    ("INTERNAL", "程序错误", "程序内部出错"),
    ("INTERRUPTED", "已中断", "按了 Ctrl-C，或任务被取消"),
];

pub const VERSION_REASONS: &[Entry] = &[
    ("seed_import", "导入种子数据", "导入种子数据"),
    (
        "baostock_merge",
        "合并 BaoStock",
        "合并 BaoStock 的 {days} 个交易日，应用 {resolutions} 条已批准的数据问题处理",
    ),
    ("limit_check", "提交涨跌停检查", "提交涨跌停检查"),
    ("daily_update", "每日更新", "每日更新，补了 {days} 个交易日"),
    ("refill", "用原始数据补全", "用原始数据补全 {days} 个交易日的格子"),
    ("rederive", "重新计算派生数据", "按当前规则和覆盖文件重新计算派生数据"),
    ("first_build", "首次建库", "首次建库，从 BaoStock 取了 {days} 个交易日"),
    (
        "history_backfill",
        "补齐历史",
        "补齐历史 {first_year}–{last_year}，{days} 个交易日",
    ),
    ("own_import", "导入自己的数据", "导入自己的数据，{days} 个交易日"),
    (
        "scope_extend",
        "扩大数据范围",
        "扩大数据范围：{name}（{first_year}–{last_year}），{days} 个交易日",
    ),
    ("members_joined", "补新调入成分股", "补新调入的成分股 {count} 只的历史"),
    (
        "late_rows",
        "补上缺的行情",
        "补上 {count} 只股票之前缺的行情，涉及 {days} 个交易日",
    ),
    ("stock_again", "重新下载一只股票", "重新下载了 {code} 的行情"),
    ("names", "补充股票名称", "补充股票名称"),
    ("version_import", "从文件导入", "从文件导入（原版本 {name}）"),
    ("demo", "生成演示数据", "生成演示数据"),
    ("unspecified", "未注明原因", "未注明原因"),
    ("legacy", "早期版本", "早期版本"),
    (
        "pipeline_export",
        "从 Python 版导出",
        "从 Python 版的数据版本 {store_version} 导出",
    ),
];

pub const ORDER_CAUSES: &[Entry] = &[
    ("enter", "新进买入", "新进入持有名单买入（排第 {rank} 名）"),
    ("backup", "备选递补", "备选递补买入（排第 {rank} 名）"),
    (
        "rebalance",
        "权重调整",
        "权重偏离目标 {drift:+.1%}，调整到 {weight:.1%}",
    ),
    ("exit_pool", "调出股票池", "调出股票池卖出（{step}）"),
    ("exit_filter", "不再满足条件", "不再满足条件卖出（{step}）"),
    ("exit_no_score", "缺少因子值", "缺少因子值卖出（{step}）"),
    (
        "exit_rank",
        "跌出持有范围",
        "跌出持有范围卖出（排第 {rank} 名，持有前 {limit} 名）",
    ),
    (
        "exit_slots",
        "名额已满",
        "持有名额已满，被排名更前的股票替换卖出（排第 {rank} 名，名额 {limit} 个）",
    ),
    ("delisting", "退市处理", "按退市规则处理"),
    (
        "stop_loss",
        "止损",
        "止损：较成本下跌 {drop:.1%}（成本 {cost:.2f}，{first} 收盘 {close:.2f}）",
    ),
    (
        "take_profit",
        "止盈",
        "止盈：较成本上涨 {gain:.1%}（成本 {cost:.2f}，{first} 收盘 {close:.2f}）",
    ),
    (
        "trailing_stop",
        "移动止损",
        "移动止损：较持有以来最高收盘回落 {drop:.1%}（最高 {peak:.2f}，{first} 收盘 {close:.2f}）",
    ),
    (
        "max_hold",
        "持满卖出",
        "持满卖出：到 {first} 已持有 {days} 个交易日（上限 {limit} 天）",
    ),
    ("sell_formula", "卖出公式", "卖出公式：{name}（{period}，{first} 成立）"),
    ("market", "大盘条件", "大盘条件：{index}在 {first} 收盘不满足，全部卖出"),
    ("unrecorded", "未记录", "这笔订单没有可对应的决策记录，原因未记录"),
];

pub const TRADE_EXITS: &[Entry] = &[
    ("rebalance", "调仓", "调仓时不再入选，全部卖出"),
    ("stop_loss", "止损", "止损规则卖出"),
    ("take_profit", "止盈", "止盈规则卖出"),
    ("trailing_stop", "移动止损", "移动止损规则卖出"),
    ("max_hold", "持满卖出", "持有满最长天数卖出"),
    ("sell_formula", "卖出公式", "卖出公式成立后卖出"),
    ("market", "大盘条件", "大盘条件不满足，全部卖出"),
    ("delisting", "退市处理", "按退市规则处理"),
    ("unrecorded", "未记录", "没有可对应的决策记录，原因未记录"),
];

pub const FORMULA_WARNINGS: &[Entry] = &[
    (
        "adjusted_level",
        "复权价和固定价位比较",
        "公式里的价格是后复权价，和固定价位比较会偏离实际价格",
    ),
    (
        "formula_shadows",
        "变量用了内置名字",
        "这一行的名字和内置名字相同，从这一行起这个名字指这个变量",
    ),
];

pub const FORMULA_CATEGORIES: &[Entry] = &[
    ("price", "价格", "开高低收和复权因子"),
    ("volume", "成交量", "成交量和成交额"),
    ("status", "状态", "ST、涨跌停、上市天数、退市整理期"),
    ("membership", "成分和名单", "指数成分、板块、交易所、自定义名单"),
    ("reference", "引用", "之前某根 K 线上的值"),
    ("average", "均线", "各种移动平均"),
    ("statistics", "统计", "最高最低、合计、标准差等"),
    ("logic", "逻辑", "条件、计数、交叉"),
    ("math", "数学", "最大最小、绝对值、对数"),
    ("cross_section", "横截面", "当天在股票池里的排名"),
    ("period", "周期", "在周线、月线上算"),
];

pub const PERIOD_TEXT: &[Entry] = &[
    ("day", "日线", "日线"),
    ("week", "周线", "周线（截至 {end} 那周）"),
    ("month", "月线", "月线（截至 {end} 那月）"),
];

pub const SELL_MODES: &[Entry] = &[
    (
        "rebalance",
        "调仓时不再入选就卖",
        "每次调仓时，不再入选的持仓卖出；卖出规则另外按天检查",
    ),
    (
        "rules",
        "入选只决定买入",
        "入选只决定买入，持仓只按卖出规则卖；持仓满了不买，空出位置时调仓日按排名补",
    ),
];

pub const MARKET_ACTIONS: &[Entry] = &[
    (
        "no_buys",
        "不买新的",
        "调仓日收盘不满足就不买，手里的照常：该卖的卖，不加仓",
    ),
    (
        "sell_all",
        "全部卖出",
        "每天收盘都看，不满足就在下一个交易日把手里的全部卖出；重新满足以后，到下一个调仓日再买",
    ),
];

pub const SELL_RULES: &[Entry] = &[
    ("stop_loss", "止损", "收盘价（后复权）较持仓成本下跌到这个比例就卖"),
    ("take_profit", "止盈", "收盘价（后复权）较持仓成本上涨到这个比例就卖"),
    (
        "trailing_stop",
        "移动止损",
        "收盘价（后复权）较持有以来最高收盘回落到这个比例就卖",
    ),
    ("max_hold", "持满卖出", "持有满这么多个交易日就卖，买入那天算第 1 天"),
    ("sell_formula", "卖出公式", "公式成立就卖，可以选周期"),
    (
        "keep_formula",
        "不卖公式",
        "公式成立时不卖：挡住卖出公式和调仓卖出；打开“也挡止损”时止损类规则也挡",
    ),
    (
        "min_hold",
        "最短持有",
        "持有不满这么多个交易日时，调仓不卖；止损、止盈和卖出公式照常",
    ),
    ("cooldown", "冷却期", "卖出后这么多个交易日内不再买回"),
];

pub const DAY_SOURCES: &[Entry] = &[
    ("stored", "交易日", "本地数据里的交易日"),
    ("calendar", "交易日历", "BaoStock 已公布的交易日"),
    ("estimated", "估算", "按工作日估算，节假日可能调整"),
];

pub const JOB_KINDS: &[Entry] = &[
    ("backtest", "回测", "按策略回测一段区间，结果存进回测记录"),
    (
        "backtest_sweep",
        "试几组参数",
        "把策略里的一两个数字换成几个值，各回测一次来比较；不会存成记录",
    ),
    (
        "runs_rerun",
        "重跑核对",
        "用当时的数据把一次回测再算一遍，看结果是不是一样；不会存成新的记录",
    ),
    ("data_update", "每日更新", "从 BaoStock 补齐本地数据之后已收盘的交易日"),
    (
        "data_relocate",
        "更换数据目录",
        "把数据移动或复制到新的文件夹，检查无误后改用它",
    ),
    ("data_build", "首次建库", "从 BaoStock 建好最近几年的数据"),
    ("data_backfill", "补齐历史", "在后台把更早的历史一段一段补进来"),
    (
        "data_own_import",
        "导入自己的数据",
        "把自己的数据文件导入成一个数据版本",
    ),
    (
        "data_extend",
        "扩大数据范围",
        "在后台把更多股票补进来，一直补到数据的起始日",
    ),
    (
        "data_fill",
        "补齐缺的行情",
        "查整份数据缺哪些股票的哪些天，只向 BaoStock 要缺的，补成一个新版本",
    ),
    (
        "data_refetch",
        "重新下载一只股票",
        "向 BaoStock 重新要一只股票的全部行情和复权因子，和已有的不同就存成一个新版本",
    ),
];

pub const JOB_STATES: &[Entry] = &[
    ("queued", "排队中", "等前面的任务结束后开始"),
    ("running", "进行中", "任务正在执行，可以取消"),
    ("succeeded", "已完成", "任务完成，可以查看结果"),
    ("failed", "失败", "任务没有完成，原因见说明"),
    ("cancelled", "已取消", "任务被取消，没有留下结果"),
];

pub const JOB_STAGES: &[Entry] = &[
    ("queued", "排队中", "排队中，排在第 {position} 位"),
    ("start", "启动中", "正在启动"),
    ("load", "读取数据", "正在读取数据"),
    ("signals", "计算信号", "正在计算选股信号"),
    (
        "backtest",
        "回测中",
        "正在回测 {day}：第 {done}/{total} 个交易日，总资产 {equity:,.2f} 元",
    ),
    ("sweep", "逐组回测", "正在回测第 {n} 组，共 {total} 组"),
    ("run_save", "保存结果", "正在保存结果"),
    ("run_compare", "比较结果", "正在和原来的结果比较"),
    ("giving_way", "先做别的任务", "先{first}，做完接着{what}"),
    ("source_wait", "等 BaoStock", "{why}，{wait}后再试；已经下载的不会丢"),
    ("cancelling", "取消中", "正在取消，没做完的部分不会保存"),
    ("done", "已完成", "已完成"),
    ("failed", "失败", "失败：{reason}"),
    ("cancelled", "已取消", "已取消，没有留下结果"),
    ("crashed", "意外停止", "任务意外停止了，没有做完，请再试一次"),
    ("interrupted", "已中断", "WeQuant 关闭时任务还没有做完{more}"),
    ("update_calendar", "读取交易日历", "正在读取交易日历"),
    (
        "update_snapshot",
        "下载行情",
        "正在下载行情：第 {day_n}/{days} 天（{day}），已下载 {rows:,} / 约 {rows_total:,} 条",
    ),
    (
        "update_stocks",
        "下载行情",
        "正在下载 {code} 的行情（已完成 {done}/{total} 只）",
    ),
    (
        "update_factors",
        "下载复权因子",
        "正在下载复权因子（已完成 {done}/{total} 只）",
    ),
    ("update_indexes", "下载指数", "正在下载指数行情"),
    ("update_merge", "检查合并", "正在检查和合并新数据"),
    ("update_commit", "写入版本", "正在写入新版本"),
    (
        "update_join",
        "补成分股历史",
        "正在补新调入成分股的历史：{code}（已完成 {done}/{total} 只）",
    ),
    (
        "update_late",
        "找晚到的行情",
        "正在找前几天没有取到的行情（已完成 {done}/{total} 次查询）",
    ),
    ("fill_find", "找缺的行情", "正在查数据缺哪些股票的哪些天"),
    (
        "fill_stocks",
        "下载缺的行情",
        "正在下载 {code} 缺的行情（已完成 {done}/{total} 只）",
    ),
    (
        "fill_factors",
        "下载复权因子",
        "正在下载这些股票的复权因子（已完成 {done}/{total} 只）",
    ),
    ("refetch_stock", "重新下载", "正在重新下载 {code} 的行情"),
    ("build_calendar", "读取交易日历", "正在读取交易日历"),
    (
        "build_stocks",
        "下载行情",
        "正在下载 {code} 的行情（已完成 {done}/{total} 只）",
    ),
    (
        "build_factors",
        "下载复权因子",
        "正在下载复权因子（已完成 {done}/{total} 只）",
    ),
    ("build_indexes", "下载指数", "正在下载沪深300和中证500的行情和成分"),
    ("build_merge", "检查合并", "正在检查数据、整理成表"),
    ("build_commit", "写入版本", "正在写入数据版本"),
    (
        "build_reconnect",
        "等待重连",
        "BaoStock 连接中断，{seconds} 秒后重新连接（第 {attempt}/{of} 次），已下载的部分不会重下",
    ),
    (
        "backfill_floor",
        "成分名单最早到这里",
        "{name}的成分名单最早到 {date}，更早的历史补不了；要补更早的历史，请把数据范围扩大到沪深全部",
    ),
    ("own_read", "读取并检查文件", "正在读取并检查自己的数据"),
    ("own_commit", "写入版本", "正在把自己的数据写成数据版本"),
    ("relocate_check", "检查目标位置", "正在检查目标文件夹和可用空间"),
    (
        "relocate_copy",
        "复制数据",
        "正在复制数据（已复制 {done_mb}/{total_mb} MB）",
    ),
    (
        "relocate_compare",
        "核对数据",
        "正在核对复制好的数据（已核对 {done_mb}/{total_mb} MB）",
    ),
    (
        "relocate_switch",
        "切换目录",
        "正在切换到新的数据文件夹，这时保存要等一下",
    ),
    ("relocate_remove", "删除旧目录", "正在删除旧位置的数据"),
];

pub const POOL_ITEMS: &[Entry] = &[
    ("index", "指数成分", "只留指数在决策日的成分股"),
    ("boards", "板块", "只留选中板块（主板、创业板、科创板）的股票"),
    ("exclude_st", "剔除 ST", "当天是 ST 的股票不参与"),
    (
        "exclude_delisting",
        "剔除退市整理期",
        "退市前最后一段交易日（简称里带“退”）的股票不参与。因股价、市值或成交量不达标退市的没有整理期，这个选项挡不住",
    ),
    ("min_list_days", "剔除次新股", "上市不足设定天数的股票不参与"),
    ("stocks", "自定义名单", "只留名单里的股票"),
];

pub const OWN_RULES: &[Entry] = &[
    (
        "missing_columns",
        "缺少必需的列",
        "日线文件要有这几列：代码、日期、开高低收、成交量、成交额；缺了就不能导入",
    ),
    (
        "unreadable",
        "读不出来的行",
        "代码、日期或数字读不出来，或者价格不大于 0，这些行不会导入",
    ),
    (
        "not_a_stock",
        "不是 A 股的行",
        "这些代码是指数、基金或 B 股，不是 A 股股票，这些行不会导入",
    ),
    ("duplicate", "重复的行", "和前面一行的代码、日期相同，只导入前一行"),
    (
        "price_order",
        "价格不合理",
        "开高低收对不上（最高价低于其他价格，或者最低价高于其他价格），按原样导入并标记",
    ),
    (
        "price_decimals",
        "价格多于两位小数",
        "A 股的价格最多两位小数，多出来的多半是复权价。导入要用不复权的价格，用复权价时涨跌停、手续费和股数都会算错；这些行会导入，价格保留到三位小数",
    ),
    (
        "average_price",
        "成交均价不对",
        "成交额除以成交量，不在当天最低价和最高价之间：可能是单位不对（成交量用股，成交额用元），也可能用了复权价。按原样导入",
    ),
    (
        "factor_gap",
        "复权因子空着",
        "这些行没有复权因子，按这只股票前一行的因子算；最前面的几行空着时，用它后面的第一个因子",
    ),
];

pub const BUILD_STATUSES: &[Entry] = &[
    ("built", "已建好", "已经建好一个新的数据版本"),
    ("exists", "已经有数据", "这个数据目录里已经有数据，没有新建版本"),
    ("complete", "历史已补齐", "更早的历史已经补齐，没有可以再补的了"),
    (
        "not_published",
        "数据未发布",
        "BaoStock 还没有这段时间的数据，请稍后再试",
    ),
];

pub const INDICATOR_CATEGORIES: &[Entry] = &[
    ("price", "价格", "当天的开盘、最高、最低、收盘价，不复权"),
    ("adjusted_price", "复权价格", "按后复权调整过的价格和复权因子"),
    ("volume", "成交", "成交量、成交额和换手率"),
    ("momentum", "动量", "一段时间的涨跌幅"),
    ("volatility", "波动", "涨跌的剧烈程度"),
    ("trend", "趋势", "和均线、近期高点的距离"),
    ("limit", "涨跌停", "涨跌停价和是否涨跌停"),
    ("status", "状态", "ST 等交易状态"),
    ("classification", "板块与交易所", "所在的板块和交易所"),
    ("membership", "指数成分", "是不是某个指数的成分股"),
    ("listing", "上市", "上市了多久"),
];

pub const PARSE_REASONS: &[Entry] = &[
    ("not_found", "找不到", "数据里没有这个代码或名称的股票"),
    (
        "ambiguous",
        "有歧义",
        "这个名称或代码对应不止一只股票，请改用带交易所的代码，例如 600000.SH",
    ),
    ("beijing", "北交所暂不支持", "北交所的股票暂时没有数据"),
    ("not_a_stock", "不是股票", "这是指数或基金的代码，不是股票"),
    ("header", "表头", "像是表头（例如“代码”“名称”），已跳过"),
];

pub const UPDATE_STATUSES: &[Entry] = &[
    ("updated", "已更新", "更新完成：新增 {days} 个交易日，数据到 {last_day}"),
    ("up_to_date", "已是最新", "已是最新，没有新的已收盘交易日"),
    (
        "not_published",
        "数据未发布",
        "{waiting} 的数据还没有发布，请收盘几小时后再试",
    ),
    (
        "conflicts",
        "等待处理",
        "有 {unresolved} 个冲突需要先在数据页处理（新提议 {proposed} 条），这次没有更新",
    ),
    (
        "rejected",
        "数据未通过检查",
        "BaoStock 的数据没有通过检查，这次没有更新",
    ),
];

pub const STRATEGY_FIELDS: &[Entry] = &[
    (
        "universe",
        "股票全集",
        "最外层的范围：一个条件，成立的股票才参与；不写就是沪深两市的全部股票（不含北交所）",
    ),
    (
        "filters",
        "筛选条件",
        "一项一项往下筛的条件和条件组，股票要全部通过；按写的顺序组成漏斗",
    ),
    (
        "filters[]",
        "条件或条件组",
        "一个条件写 name 和 expr；一个条件组写 name 和 conditions",
    ),
    (
        "filters[].name",
        "名字",
        "条件或条件组的名字，显示在漏斗和判断链里；整份策略里不能重名",
    ),
    (
        "filters[].expr",
        "条件",
        "这个条件的公式，结果要是成立或不成立，例如 CLOSE > MA(CLOSE, 20)",
    ),
    ("filters[].enabled", "启用", "false 时这一项保留在策略里，但不起作用"),
    (
        "filters[].conditions",
        "组里的条件",
        "条件组里的条件，至少一个；按 mode 组合",
    ),
    (
        "filters[].mode",
        "组合方式",
        "all：组里的条件全部成立；any：任一成立就算通过",
    ),
    (
        "filters[].conditions[]",
        "组里的一个条件",
        "写 name 和 expr，可以加 enabled",
    ),
    (
        "filters[].conditions[].name",
        "名字",
        "组里这个条件的名字；整份策略里不能重名",
    ),
    (
        "filters[].conditions[].expr",
        "条件",
        "组里这个条件的公式，结果要是成立或不成立",
    ),
    (
        "filters[].conditions[].enabled",
        "启用",
        "false 时这个条件保留，但不参与组合",
    ),
    (
        "factors",
        "打分因子",
        "给通过筛选的股票排名用的数值；多个因子按权重合成总分",
    ),
    (
        "factors[]",
        "一个因子",
        "写 name 和 expr，可以加 prefer、weight 和 enabled",
    ),
    ("factors[].name", "名字", "因子的名字；整份策略里不能重名"),
    (
        "factors[].expr",
        "因子公式",
        "算出一个数值，例如 20 日涨幅 C / REF(C, 20) - 1",
    ),
    ("factors[].prefer", "方向", "high：数值越大排名越前；low：越小越前"),
    (
        "factors[].weight",
        "权重",
        "这个因子在总分里的相对权重，各个启用的因子按权重比例合成",
    ),
    ("factors[].enabled", "启用", "false 时这个因子保留，但不参与排名"),
    (
        "top_n",
        "持有只数",
        "按排名买前几只；不写就是通过筛选的全部股票，这时不需要因子",
    ),
    (
        "backups",
        "备选只数",
        "排在持有只数后面的几只，前面的买不进（停牌、涨停）时顶上；要先设持有只数",
    ),
    (
        "period",
        "调仓周期",
        "多久调一次仓：每天、每周最后一个交易日或每月最后一个交易日",
    ),
    ("every", "调仓间隔", "每隔几个周期调一次，1 就是每个周期都调"),
    (
        "weighting",
        "加权方式",
        "equal：等权；score：按总分加权；formula：按权重公式",
    ),
    (
        "formula",
        "权重公式",
        "只在 weighting 为 formula 时写：算出每只股票的权重数值，按比例分配",
    ),
    (
        "band",
        "偏离阈值",
        "已持有的股票，权重偏离目标超过这个比例才调整，例如 0.2 是偏离 20%；不写就是不调整",
    ),
    (
        "anchor",
        "调仓锚点日",
        "公式从这一天开始算（年-月-日）；不写就是数据的第一天",
    ),
    (
        "hold_rank",
        "持有缓冲",
        "已持有的股票排名在这个名次以内就继续持有，要大于持有只数，减少来回换手",
    ),
    (
        "max_weight",
        "单股上限",
        "一只股票最多占多少仓位，例如 0.1 是 10%；超出的部分分给其他股票",
    ),
    ("pool", "股票池", "在股票全集上再加的范围：指数成分、板块、剔除 ST 等"),
    ("pool.index", "指数成分", "只留这个指数在决策日的成分股；不写就是不限"),
    (
        "pool.boards",
        "板块",
        "只留这些板块的股票：main 主板、chinext 创业板、star 科创板；不写就是不限",
    ),
    ("pool.exclude_st", "剔除 ST", "true 时，决策日是 ST 的股票不参与"),
    (
        "pool.exclude_delisting",
        "剔除退市整理期",
        "true 时，退市前最后一段交易日（简称里带“退”）的股票不参与；因股价、市值或成交量不达标退市的没有整理期，挡不住",
    ),
    (
        "pool.min_list_days",
        "剔除次新股",
        "上市不足这么多个交易日的股票不参与，至少 2",
    ),
    ("pool.stocks", "自定义名单", "只在这份固定名单里选，和指数二选一"),
    (
        "pool.stocks.codes",
        "代码",
        "股票代码，6 位数字加交易所，例如 600000.SH",
    ),
    (
        "pool.stocks.pool_id",
        "来自的股票池",
        "名单从哪个股票池复制来的，只用来显示",
    ),
    (
        "pool.stocks.pool_name",
        "股票池名字",
        "复制时那个股票池的名字，只用来显示",
    ),
    ("sell", "卖出规则", "什么时候卖：不写就是调仓时不再入选就卖"),
    (
        "sell.mode",
        "卖出方式",
        "rebalance：调仓时不再入选就卖；rules：入选只决定买入，持仓只按卖出规则卖",
    ),
    (
        "sell.stop_loss",
        "止损",
        "收盘价比持仓成本跌了这个比例就卖，例如 0.08 是跌 8%",
    ),
    (
        "sell.take_profit",
        "止盈",
        "收盘价比持仓成本涨了这个比例就卖，例如 0.2 是涨 20%",
    ),
    (
        "sell.trailing_stop",
        "移动止损",
        "收盘价比买入以来的最高收盘回落这个比例就卖，例如 0.1 是回落 10%",
    ),
    (
        "sell.max_hold_days",
        "持满卖出",
        "持有满这么多个交易日就卖，买入那天算第 1 天",
    ),
    ("sell.sell_when", "卖出公式", "这个条件成立就卖，可以是周线公式"),
    ("sell.sell_when.name", "名字", "卖出公式的名字，也是这笔卖出的原因"),
    ("sell.sell_when.expr", "条件", "卖出公式，结果要是成立或不成立"),
    ("sell.sell_when.enabled", "启用", "false 时卖出公式保留，但不起作用"),
    (
        "sell.keep_when",
        "不卖公式",
        "这个条件成立时不卖：挡住卖出公式和调仓卖出",
    ),
    ("sell.keep_when.name", "名字", "不卖公式的名字"),
    ("sell.keep_when.expr", "条件", "不卖公式，结果要是成立或不成立"),
    ("sell.keep_when.enabled", "启用", "false 时不卖公式保留，但不起作用"),
    (
        "sell.keep_over_stops",
        "也挡止损",
        "true 时不卖公式也挡住止损、止盈、移动止损和持满卖出",
    ),
    (
        "sell.min_hold_days",
        "最短持有",
        "持有不满这么多个交易日时调仓不卖；止损等规则照常",
    ),
    (
        "sell.cooldown_days",
        "冷却期",
        "卖出后这么多个交易日内不再买回，0 就是不冷却",
    ),
    ("market", "大盘条件", "看一个指数，满足才买；不写就是不看大盘"),
    ("market.index", "指数", "看哪个指数，数据里要有它的日线"),
    (
        "market.expr",
        "条件",
        "写在这个指数的日线上的公式，C 是指数的收盘点位，结果要是成立或不成立",
    ),
    (
        "market.otherwise",
        "不满足时",
        "no_buys：调仓日不买新的，手里的照常；sell_all：每天都看，不满足就在下一个交易日全部卖出",
    ),
    ("market.enabled", "启用", "false 时大盘条件保留，但不起作用"),
    ("<formula>.text", "公式文字", "通达信写法的公式，多行时换行写成 \\n"),
    (
        "<formula>.period",
        "公式周期",
        "day、week 或 month：公式里的数据按日线、周线还是月线读，不写就是日线",
    ),
    (
        "<formula>.tree",
        "编译结果",
        "保存后带回的编译结果；写了也不用，按 text 重新编译",
    ),
];

pub const CODE_ISSUES: &[Entry] = &[
    (
        "json_empty",
        "代码是空的",
        "代码是空的：策略要写成一个用大括号包起来的 JSON 对象，可以从示例开始",
    ),
    (
        "json_code_fence",
        "代码块标记",
        "{fence} 是聊天里代码块的标记，不是 JSON：请删掉这一行",
    ),
    (
        "json_wide_punctuation",
        "全角标点",
        "这里是全角的“{char}”，JSON 要用半角的“{ascii}”",
    ),
    (
        "json_wide_space",
        "全角空格",
        "这里是全角空格或不换行空格，JSON 只认普通空格",
    ),
    (
        "json_comment",
        "注释",
        "JSON 里不能写注释：请删掉；想留说明，可以写进条件的名字，或者写在公式文字的注释里",
    ),
    (
        "json_trailing_comma",
        "多余的逗号",
        "最后一项后面多了逗号：JSON 里最后一项后面不能有逗号，请删掉",
    ),
    (
        "json_single_quote",
        "单引号",
        "JSON 的文字要用双引号括起来，不能用单引号",
    ),
    (
        "json_unquoted_key",
        "字段名没加引号",
        "字段名要用双引号括起来：{word} 写成 \"{word}\"",
    ),
    (
        "json_unquoted_text",
        "文字没加引号",
        "文字要用双引号括起来：{word} 写成 \"{word}\"",
    ),
    (
        "json_bad_literal",
        "不是 JSON 的写法",
        "{word} 不是 JSON 的写法：{advice}",
    ),
    (
        "json_missing_comma",
        "少了逗号",
        "这一项前面少了逗号：两项之间要用 , 隔开",
    ),
    ("json_missing_colon", "少了冒号", "字段名 \"{key}\" 后面少了冒号 :"),
    (
        "json_raw_newline",
        "文字里直接换行",
        "双引号里的文字在这里直接换行了：多行公式的换行要写成 \\n；如果是忘了写右边的双引号，请补上",
    ),
    (
        "json_control_char",
        "控制字符",
        "双引号里不能直接放制表符这类控制字符：请写成转义，例如制表符写成 \\t",
    ),
    (
        "json_bad_escape",
        "反斜杠写法不对",
        "{escape} 不是 JSON 的转义：反斜杠后面只能跟 \" \\ / b f n r t 或 u 加 4 位十六进制；要写反斜杠本身，写两个 \\\\",
    ),
    (
        "json_bad_number",
        "数字写法不对",
        "{number} 不是 JSON 的数字写法：{advice}",
    ),
    (
        "json_unclosed_string",
        "文字没有结束",
        "这段文字没有结束：少了右边的双引号",
    ),
    (
        "json_unclosed",
        "括号没有配对",
        "这里的 {bracket} 一直没有配对的 {closer}：请在它结束的地方补上 {closer}",
    ),
    ("json_unfinished", "代码没写完", "代码在这里就结束了，还缺{wanted}"),
    (
        "json_mismatched",
        "括号不配对",
        "这里应该是 {closer}，结束第 {line} 行的 {bracket}，写成了 {found}",
    ),
    ("json_unexpected", "看不懂的字符", "这里看不懂“{char}”：{advice}"),
    (
        "json_extra",
        "多余的内容",
        "策略在第 {line} 行已经结束，后面还有内容：代码里只能有一个策略对象",
    ),
    (
        "json_duplicate_key",
        "字段名重复",
        "{key} 写了两次，第 {first_line} 行已经有了：同一层里只能留一个",
    ),
    (
        "json_too_deep",
        "嵌套太深",
        "括号嵌套超过了 {max} 层：请检查是不是多写了括号",
    ),
    ("code_too_long", "代码太长", "代码有 {n} 个字符，最多 {max} 个"),
    (
        "not_an_object",
        "不是策略对象",
        "策略代码要是一个用大括号包起来的对象，这里写的是{value}",
    ),
    (
        "no_strategies",
        "文件里没有策略",
        "文件里没有策略：要么写一个策略对象（大括号），要么写策略的数组（方括号），写法见 docs/strategy-json.md 的\"策略文件\"一节",
    ),
    (
        "not_a_strategy",
        "不是策略",
        "第 {n} 项不是策略：数组里的每一项要是一个策略对象，或者带 name 和 strategy 的包装对象，这里写的是{value}",
    ),
    ("bad_wrapper", "包装写法不对", "{key}：{advice}"),
    (
        "code_differs",
        "代码和策略对不上",
        "旧策略文件里第 {version} 个版本的代码和它的策略对不上：文件可能被改过",
    ),
    (
        "weight_cap_cash",
        "永远满不了仓",
        "单股上限 {max_weight:.1%} × 持有 {top_n} 只 = {invested:.1%}：永远满不了仓，至少 {cash:.1%} 一直是现金",
    ),
    (
        "filters_all_disabled",
        "条件都停用了",
        "{count} 个筛选条件全部停用了：等于不筛选",
    ),
    (
        "group_all_disabled",
        "组里的条件都停用了",
        "条件组“{name}”里的条件全部停用了：这个组不起作用",
    ),
    (
        "factors_all_disabled",
        "因子都停用了",
        "{count} 个因子全部停用了：没法排名",
    ),
    (
        "period_slower_than_rebalance",
        "公式比调仓慢",
        "“{name}”用的是{period_name}，调仓却是{rebalance_name}：它的值到{period_end}才变，中间几次调仓看到的是同一个值",
    ),
    (
        "min_hold_not_below_max",
        "最短持有不起作用",
        "最短持有 {min} 天不少于持满卖出 {max} 天：持满先卖了，最短持有不起作用",
    ),
    (
        "keep_blocks_nothing",
        "不卖公式挡不住什么",
        "按规则卖时，不卖公式“{name}”只挡卖出公式，这里没有启用的卖出公式；要它挡止损类规则，把 keep_over_stops 设为 true",
    ),
    (
        "keep_over_stops_alone",
        "也挡止损不起作用",
        "keep_over_stops 只在写了启用的不卖公式 keep_when 时起作用",
    ),
    (
        "stop_tight",
        "止损太近",
        "{rule_name} {value:.1%} 比一天的正常波动还小，大多数股票买进后几天内就会被卖掉",
    ),
    (
        "stop_loose",
        "止损太远",
        "{rule_name} {value:.1%}：要跌掉一半以上才卖，基本不起作用",
    ),
    (
        "take_profit_tight",
        "止盈太近",
        "止盈 {value:.1%}：涨一点就卖，手续费和滑点可能比赚的还多",
    ),
    (
        "take_profit_as_percent",
        "止盈像百分数",
        "止盈 {value} 表示涨 {value:.0%} 才卖：想涨 {value}% 卖，请写 {fixed}",
    ),
    (
        "band_large",
        "偏离阈值太大",
        "偏离阈值 {value} 表示偏离超过目标的 {value:.0%} 才调整，等于几乎不调：想偏离 {value}% 调整，请写 {fixed}",
    ),
    (
        "bars_beyond_data",
        "数据不够长",
        "“{name}”要 {needed} 个交易日的数据，这份数据只有 {have} 个交易日：它会一直是空值，一只股票也选不出来",
    ),
    (
        "trial_none_left",
        "一只不剩",
        "{date} 到“{step}”这一步一只股票都不剩：后面的条件和排名都没有股票可用",
    ),
    (
        "trial_short",
        "入选不足",
        "{date} 只选出 {chosen} 只，不到持有只数 {top_n}",
    ),
    (
        "trial_no_effect",
        "条件没剔除股票",
        "“{step}”在 {date} 一只都没剔除：看看是不是阈值太松，或者写反了",
    ),
    (
        "trial_factor_missing",
        "因子缺值多",
        "因子“{name}”在 {date} 有 {missing} / {scored} 只股票没有值：没有值的排在最后",
    ),
    ("trial_failed", "试跑没完成", "试跑没能完成：{reason}"),
    (
        "trial_no_data",
        "没有数据",
        "这个数据目录里还没有数据，没法试跑；静态检查照常",
    ),
];

pub const CODE_LAYERS: &[Entry] = &[
    ("syntax", "语法", "是不是合法的 JSON"),
    ("structure", "结构", "字段名、类型、取值范围和必填项"),
    ("rules", "规则", "字段之间的规则，例如设了持有只数就要有启用的因子"),
    ("formulas", "公式", "每段公式能不能编译"),
    ("sanity", "合理性", "合法、但很可能不是本意的写法"),
    ("trial", "试跑", "在数据的最后一天选一次股"),
];

pub const WEIGHTINGS: &[Entry] = &[
    ("equal", "等权", "每只股票一样多"),
    ("score", "按总分加权", "总分越高买得越多"),
    ("formula", "按公式", "按权重公式算出的数值分配"),
];

pub const PREFERS: &[Entry] = &[
    ("high", "越大越好", "数值越大排名越前"),
    ("low", "越小越好", "数值越小排名越前"),
];

pub const GROUP_MODES: &[Entry] = &[
    ("all", "全部满足", "组里的条件全部成立才通过"),
    ("any", "任一满足", "组里任一条件成立就通过"),
];

pub const REBALANCE_PERIODS: &[Entry] = &[
    ("day", "每天", "每个交易日调仓"),
    ("week", "每周", "每周最后一个交易日调仓"),
    ("month", "每月", "每月最后一个交易日调仓"),
];

pub const BOARDS: &[Entry] = &[
    ("main", "主板", "沪深主板"),
    ("chinext", "创业板", "深市创业板"),
    ("star", "科创板", "沪市科创板"),
];

/// The scopes a new strategy offers, in this order: (code, name, sentence, kind).
pub const SCOPES: &[(&str, &str, &str, ScopeKind)] = &[
    ("all", "沪深全部", "沪深两市的全部股票", ScopeKind::All),
    ("000300.SH", "沪深300", "沪深300指数在决策日的成分股", ScopeKind::Index),
    ("000905.SH", "中证500", "中证500指数在决策日的成分股", ScopeKind::Index),
    (
        "stocks",
        "自定义名单",
        "从自己的股票池复制的一份固定名单",
        ScopeKind::Stocks,
    ),
];

/// Older index options existing strategies still read: (code, name, sentence).
pub const LEGACY_SCOPES: &[Entry] = &[
    (
        "000906.SH",
        "中证800",
        "中证800指数在决策日的成分股；旧选项，新建策略不再提供",
    ),
    (
        "000852.SH",
        "中证1000",
        "中证1000指数在决策日的成分股；旧选项，新建策略不再提供",
    ),
    (
        "000985.SH",
        "中证全指",
        "中证全指在决策日的成分股；旧选项，新建策略不再提供",
    ),
];

/// The Chinese sentence of a version's reason (labels.reason_text): its name when the params lack a value of the
/// sentence, 未注明原因 for a code the table lacks.
pub fn reason_text(reason: &Reason) -> String {
    let known = |code: &str| VERSION_REASONS.iter().find(|(c, ..)| *c == code);
    let (_, name, template) = known(&reason.code)
        .or_else(|| known("unspecified"))
        .expect("the table has unspecified");
    let params = reason.params.as_object().into_iter().flatten();
    let words: Vec<(String, Option<String>)> = params
        .filter_map(|(key, value)| match value {
            Value::Null => Some((key.clone(), None)),
            Value::String(text) => Some((key.clone(), Some(text.clone()))),
            Value::Number(n) => Some((key.clone(), Some(n.to_string()))),
            Value::Bool(_) | Value::Array(_) | Value::Object(_) => None,
        })
        .collect();
    hints::format(template, &words).unwrap_or_else(|_| name.to_string())
}

/// The Chinese sentence of one of strategy code-check's own codes (CODE_ISSUES) with params (S4.9).
pub fn code_issue_text(code: &str, params: &Params) -> String {
    let found = CODE_ISSUES.iter().find(|(c, ..)| *c == code);
    fill(found.expect("one of code-check's own codes").2, params)
}

/// The Chinese sentence of a warning (WARNINGS) with params; only of one without optional clauses or repeated items.
pub fn warning_text(code: &str, params: &Params) -> String {
    let found = WARNINGS.iter().find(|(c, ..)| *c == code);
    let (_, _, template, optional, repeat) = found.expect("a warning's code");
    assert!(
        optional.is_empty() && repeat.is_none(),
        "{code} has more than its template"
    );
    fill(template, params)
}

/// What a job does and where it is, for the log.
pub fn job_place(kind: &str, stage: &str) -> String {
    let name = |table: &'static [Entry], code: &str| {
        let found = table.iter().find(|(known, ..)| *known == code);
        found.map_or_else(|| code.to_string(), |(_, name, _)| name.to_string())
    };
    format!("{}（{}）：", name(JOB_KINDS, kind), name(JOB_STAGES, stage))
}

/// The Chinese sentence of a job's stage (labels.job_text); its name where params lack one the sentence needs, the code
/// of a stage the table lacks, which a newer WeQuant's job has.
pub fn job_text(stage: &str, params: &Params) -> String {
    match JOB_STAGES.iter().find(|(code, ..)| *code == stage) {
        Some((_, name, template)) => hints::format(template, &words(params)).unwrap_or_else(|_| name.to_string()),
        None => stage.to_string(),
    }
}

/// The Chinese sentence of a data update's status, from the result's fields (labels.update_text).
pub fn update_text(result: &UpdateResult) -> String {
    let status = result.status.as_str();
    let (_, _, template) = UPDATE_STATUSES
        .iter()
        .find(|(code, ..)| *code == status)
        .expect("every status has a sentence");
    let day = |day: Option<&Date>| day.map(|day| Param::Str(day.to_string()));
    let params = [
        ("days", Some(result.days.len().into())),
        ("last_day", day(result.days.last())),
        ("waiting", day(result.waiting.as_ref())),
        ("proposed", Some(Param::Int(result.proposed))),
        ("unresolved", Some(Param::Int(result.unresolved))),
    ];
    fill(template, &params.map(|(name, value)| (name.to_string(), value)).into())
}

/// The Chinese sentence of why an order was placed (ORDER_CAUSES), as the page has it: — for what a run does not know.
pub fn order_cause_text(cause: OrderCause, params: &Params) -> String {
    let found = ORDER_CAUSES.iter().find(|(code, ..)| *code == cause.as_str());
    let (_, _, template) = found.expect("every cause has a sentence");
    let mut words = words(params);
    for (name, _) in params.iter().filter(|(_, value)| value.is_none()) {
        let unknown = ["", ":.1%", ":+.1%", ":.2f"].map(|form| (format!("{name}{form}"), Some("—".to_string())));
        words.splice(0..0, unknown);
    }
    hints::format(template, &words).expect("a cause is given its params")
}

/// The Chinese sentence of an exit.
pub fn exit_text(exit: Exit) -> &'static str {
    let found = EXITS.iter().find(|(name, ..)| *name == exit.name());
    found.expect("every exit has a sentence").2
}

/// template with its params.
fn fill(template: &str, params: &Params) -> String {
    hints::format(template, &words(params)).expect("a sentence is given its params")
}

/// The params as the templates write them, a number also as a percent, with commas, and with commas and two decimal
/// places: {x}, {x:.1%}, {x:+.1%}, {x:.0%}, {x:,}, {x:.2f} and {x:,.2f}.
fn words(params: &Params) -> Vec<(String, Option<String>)> {
    let mut words: Vec<(String, Option<String>)> = Vec::new();
    for (name, value) in params {
        words.push((name.clone(), value.as_ref().map(Param::to_string)));
        if let Some(x) = value.as_ref().and_then(Param::as_f64) {
            words.push((format!("{name}:.1%"), Some(format!("{:.1}%", x * 100.0))));
            words.push((format!("{name}:+.1%"), Some(format!("{:+.1}%", x * 100.0))));
            words.push((format!("{name}:.0%"), Some(format!("{:.0}%", x * 100.0))));
            words.push((format!("{name}:.2f"), Some(format!("{x:.2}"))));
            words.push((format!("{name}:,.2f"), Some(grouped(&format!("{x:.2}")))));
        }
        if let Some(Param::Int(n)) = value {
            words.push((format!("{name}:,"), Some(grouped(&n.to_string()))));
        }
    }
    words
}

/// Every label table; the same for the same code.
pub fn labels(_: LabelsRequest, _: &Context) -> Answer<Labels> {
    let templates = |table: &[Entry]| table.iter().map(|&(c, n, t)| template(c, n, t)).collect();
    let scopes = SCOPES
        .iter()
        .map(|&(code, name, help, kind)| scope(code, name, help, kind, false))
        .chain(
            LEGACY_SCOPES
                .iter()
                .map(|&(code, name, help)| scope(code, name, help, ScopeKind::Index, true)),
        )
        .collect();
    Ok(Labels {
        warnings: WARNINGS.iter().map(warning).collect(),
        issue_kinds: ISSUE_KIND_TEXT
            .iter()
            .map(|&(code, name, help)| issue_kind(code, name, help))
            .chain(APP_ISSUE_KIND_TEXT.iter().map(app_issue_kind))
            .collect(),
        issue_actions: labelled(&[ISSUE_ACTION_TEXT, APP_ISSUE_ACTION_TEXT].concat()),
        metrics: labelled(METRICS),
        metric_reasons: labelled(&[METRIC_REASONS, APP_METRIC_REASON_TEXT].concat()),
        units: labelled(UNITS),
        funnel_kinds: labelled(FUNNEL_KINDS),
        order_statuses: labelled(ORDER_STATUSES),
        order_reasons: labelled(ORDER_REASONS),
        sell_kinds: labelled(SELL_KINDS),
        delisting_treatments: labelled(DELISTING_TREATMENTS),
        delisting_kinds: labelled(DELISTING_KINDS),
        anomaly_classes: labelled(ANOMALY_CLASSES),
        anomaly_levels: labelled(ANOMALY_LEVELS),
        error_codes: labelled(ERROR_CODES),
        exits: labelled(EXITS),
        version_reasons: templates(VERSION_REASONS),
        job_kinds: labelled(JOB_KINDS),
        job_states: labelled(JOB_STATES),
        job_stages: templates(JOB_STAGES),
        update_statuses: templates(UPDATE_STATUSES),
        order_causes: templates(ORDER_CAUSES),
        trade_exits: labelled(TRADE_EXITS),
        day_sources: labelled(DAY_SOURCES),
        scopes,
        pool_items: labelled(POOL_ITEMS),
        parse_reasons: labelled(PARSE_REASONS),
        indicator_categories: labelled(INDICATOR_CATEGORIES),
        own_rules: labelled(OWN_RULES),
        build_statuses: labelled(BUILD_STATUSES),
        periods: templates(PERIOD_TEXT),
        formula_warnings: labelled(FORMULA_WARNINGS),
        formula_categories: labelled(FORMULA_CATEGORIES),
        sell_modes: labelled(SELL_MODES),
        sell_rules: labelled(SELL_RULES),
        market_actions: labelled(MARKET_ACTIONS),
        code_issues: templates(CODE_ISSUES),
        strategy_fields: labelled(STRATEGY_FIELDS),
        code_layers: labelled(CODE_LAYERS),
        weightings: labelled(WEIGHTINGS),
        prefers: labelled(PREFERS),
        group_modes: labelled(GROUP_MODES),
        rebalance_periods: labelled(REBALANCE_PERIODS),
        boards: labelled(BOARDS),
    })
}

/// The parameter names in template, in order, once each (string.Formatter().parse's field names).
pub fn placeholders(template: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    let mut chars = template.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '{' if chars.peek() == Some(&'{') => {
                chars.next();
            }
            '{' => {
                let mut field = String::new();
                let mut depth = 1;
                let mut in_name = true;
                for c in chars.by_ref() {
                    match c {
                        '{' => depth += 1,
                        '}' => {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        ':' | '!' if depth == 1 => in_name = false,
                        _ => {}
                    }
                    if in_name && depth == 1 {
                        field.push(c);
                    }
                }
                if !field.is_empty() && !found.contains(&field) {
                    found.push(field);
                }
            }
            _ => {}
        }
    }
    found
}

fn warning(&(code, name, template, optional, repeat): &Warning) -> WarningLabel {
    let all: String = std::iter::once(template)
        .chain(optional.iter().map(|(_, clause)| *clause))
        .collect();
    WarningLabel {
        code: code.into(),
        label: name.into(),
        template: template.into(),
        params: placeholders(&all),
        optional: optional
            .iter()
            .map(|&(p, c)| (p.to_string(), c.to_string()))
            .collect::<IndexMap<_, _>>(),
        repeat: repeat.map(str::to_string),
    }
}

fn template(code: &str, name: &str, template: &str) -> TemplateLabel {
    TemplateLabel {
        code: code.into(),
        label: name.into(),
        template: template.into(),
        params: placeholders(template),
    }
}

fn app_issue_kind(&(code, name, help): &Entry) -> IssueKindLabel {
    let kind = wq_store::issue_kinds::APP_ISSUE_KINDS
        .iter()
        .find(|k| k.kind == code)
        .expect("every App issue kind with a text is one of wq-store's");
    issue_kind_label(kind, name, help)
}

fn issue_kind(code: &str, name: &str, help: &str) -> IssueKindLabel {
    let kind = wq_store::issue_kinds::ISSUE_KINDS
        .iter()
        .find(|k| k.kind == code)
        .expect("every issue kind with a text is a kind of data/schema.py");
    issue_kind_label(kind, name, help)
}

fn issue_kind_label(kind: &wq_store::issue_kinds::IssueKind, name: &str, help: &str) -> IssueKindLabel {
    IssueKindLabel {
        code: kind.kind.into(),
        label: name.into(),
        help: help.into(),
        table: kind.table.into(),
        state: kind.state,
        anomaly: kind.anomaly.map(|a| a.name().to_string()),
        level: kind.level.name().map(str::to_string),
    }
}

fn scope(code: &str, name: &str, help: &str, kind: ScopeKind, legacy: bool) -> ScopeLabel {
    ScopeLabel {
        code: code.into(),
        label: name.into(),
        help: help.into(),
        kind,
        legacy,
    }
}

fn labelled(table: &[Entry]) -> Vec<Label> {
    table
        .iter()
        .map(|&(code, name, help)| Label {
            code: code.into(),
            label: name.into(),
            help: help.into(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn placeholders_are_the_format_fields_once_each() {
        assert_eq!(placeholders("{a} {b:.1%} {a} {{c}} {d!r}"), ["a", "b", "d"]);
        assert!(placeholders("no fields").is_empty());
    }

    /// The sentences are what Python's job_text answers.
    #[test]
    fn numbers_have_a_comma_between_each_three_digits_before_the_point() {
        let params = |numbers: &[(&str, Param)]| {
            let numbers = numbers.iter().map(|(name, n)| (name.to_string(), Some(n.clone())));
            numbers.chain([("day".into(), Some("2024-01-02".into()))]).collect()
        };
        for (equity, written) in [
            (-999.999, "-1,000.00"),
            (-123456.789, "-123,456.79"),
            (999.5, "999.50"),
            (1234567.0, "1,234,567.00"),
        ] {
            let counts = [
                ("done", Param::Int(1)),
                ("total", Param::Int(2)),
                ("equity", Param::Float(equity)),
            ];
            assert_eq!(
                job_text("backtest", &params(&counts)),
                format!("正在回测 2024-01-02：第 1/2 个交易日，总资产 {written} 元")
            );
        }
        for (rows, total, written) in [
            (0, 999, "已下载 0 / 约 999 条"),
            (1000, -1234567, "已下载 1,000 / 约 -1,234,567 条"),
            (-999, 100000, "已下载 -999 / 约 100,000 条"),
        ] {
            let counts = [("day_n", 1), ("days", 2), ("rows", rows), ("rows_total", total)];
            assert_eq!(
                job_text(
                    "update_snapshot",
                    &params(&counts.map(|(name, n)| (name, Param::Int(n))))
                ),
                format!("正在下载行情：第 1/2 天（2024-01-02），{written}")
            );
        }
    }

    #[test]
    fn a_version_s_reason_is_its_sentence_filled_from_the_params() {
        let text = |code: &str, params: Value| {
            let code = code.to_string();
            reason_text(&Reason { code, params })
        };
        assert_eq!(text("daily_update", json!({"days": 3})), "每日更新，补了 3 个交易日");
        assert_eq!(
            text("pipeline_export", json!({"store_version": 4})),
            "从 Python 版的数据版本 4 导出"
        );
        // the exporter's params of a part of the data
        let part = json!({"store_version": 4, "subset": {"end": "2026-11-06"}});
        assert_eq!(text("pipeline_export", part), "从 Python 版的数据版本 4 导出");
        assert_eq!(
            text("version_import", json!({"name": null})),
            "从文件导入（原版本 None）"
        ); // as Python writes None
        assert_eq!(text("daily_update", json!({})), "每日更新"); // a value missing: the reason's name
        assert_eq!(text("pipeline_export", Value::Null), "从 Python 版导出");
        assert_eq!(text("from_the_future", json!({"days": 3})), "未注明原因");
    }
}
