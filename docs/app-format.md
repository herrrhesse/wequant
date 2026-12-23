# App 本地数据格式（版本格式 6，manifest 格式 2）

App 的数据目录按计算时的形状存放：每个字段一个“交易日 × 股票”矩阵，按年分块，用 mmap 只读打开。读写和校验的实现在 `crates/wq-store`，Python 专家管线的导出器在 `tools/app_export`，两边写出的字节相同。内置 BaoStock 更新、自备数据导入和专家管线导出，三者都写这一种格式，都必须通过同一个校验器（`wq validate <目录>`）。

所有整数和浮点数都是小端序。日期一律存为 i32“1970-01-01 以来的天数”（numpy 的 `datetime64[D]`），JSON 里写成 `YYYY-MM-DD`。

## 目录布局

```
<数据目录>/
  manifest.json                     四个角色：当前版、上一版、候选版、可靠版；提交和改角色的最后一步原子替换
  versions/<id>.json                每个版本：名字、文件清单、sha256、形状、来源、原因
  axis/calendar.<sha256>.bin        交易日（表文件，一列 date）
  axis/codes.<sha256>.bin           代码轴：代码 → 列号，只追加（表文件，一列 code）
  grid/<字段>/<年>.<sha256>.bin     一个字段一年：当年交易日数 × 列数（网格文件）
  meta/securities.<sha256>.json     名称、交易所、板块、上市退市日期，按代码轴的列排列
  meta/factors.<sha256>.bin         复权事件：列号、除权日、因子（表文件）
  meta/members.<sha256>.bin         指数成分区间（表文件）
  meta/index_bars.<sha256>.bin      指数日线（表文件）
  issues/<sha256>.jsonl             data_issues，一行一条
  checks/<id>.json                  版本的校验记录（可改，不属于版本）；随版本删除
  build.json                        首次建库的打算；只在第一个版本提交之前有，见“建库任务和 build.json”
  trading_days.json                 已公布的交易日历（可选，所有版本共用，不属于任何版本），见“交易日历”
  overrides/delisting.toml          用户写的退市类型覆盖文件（可选，不属于任何版本），见“退市类型和覆盖文件”
  .lock                             写锁
  readers/<id>.lock                 读者锁：打开某个版本的进程对它持共享锁
  tmp/                              写入中的临时文件；只有写锁的持有者会动它
  raw/baostock/...                  原始响应缓存（P3），可随时删除，不属于任何版本
  raw/baostock/tmp/                 正在写的原始响应；中断留下的，一小时以后的下一次更新会删掉
  strategies/<id>/meta.json         保存的策略的索引：名称、归档、各版本的哈希和保存时间
  strategies/<id>/<n>.json          策略的第 n 版，只写一次
  strategies/<id>/<n>.code.json     按代码写的版本的原文（可选）
  strategies/<id>/.lock             保存和归档时持的锁
  pools/<id>.json                   股票池：名称和代码
```

数据文件名里的 sha256 是整个文件内容（含文件头）的 sha256，64 位小写十六进制。同样的内容永远是同一个文件名，所以各版本共用没变的文件。

strategies/ 和 pools/ 是用户文件，不属于任何版本，清理和校验都不碰。它们的布局和每个文件的字节都和 Python 版的策略库、股票池（wequant/strategy/library.py、wequant/pools/book.py）一样，两个版本可以互相读。读的时候不拿锁：保存和归档拿着 .lock，每个文件都先在旁边写好临时文件，再依次改名（代码、版本、meta.json），每次都整个替换。版本文件只写一次，从不覆盖。

- 版本文件为准，meta.json 只是索引：meta.json 没有列出的版本文件按文件重建，它列出、文件却已不在的版本略过，两种都算进 meta_rebuilt 提示的个数。
- WeQuant 从来不会写出的文件按损坏处理，哪怕 Python 碰巧读得通，但不丢数据：
  - 读不出来的 meta.json（不是 JSON、缺键、值的类型不对，比如 n 写成 1.0）当作没有，各版本从版本文件重建，并给 meta_rebuilt 提示。
  - meta.json 的 format 是大于 1 的整数，说明是更新版本的 WeQuant 保存的：这个策略不出现在 saved_as 里，直接读它时报 bad_file，请用户更新 WeQuant。
  - 读不出来的版本文件（不是 UTF-8 的 JSON、有 NaN 或孤立代理字符、超过 500 层、文件名里的数字超出 i64）：请求的正是这一版时报 hash_mismatch；meta.json 没列出的，这一版当作没有，saved_as 里也没有，读这个策略时给 version_unreadable 提示，列出读不出来的版本号。
  - 版本文件一个都读不出来的策略（按代码写的版本，原文读不出来也算），不管 meta.json 读不读得出来：strategy_list 把它放进 unreadable，不放进 rows，saved_as 里没有它，直接读它时报 hash_mismatch，列出读不出来的版本号。只要有一版读得出来，它就留在 rows 里。文件夹和文件都还在，所以不报“没有这个策略”。
  - 保存和归档时，读不出来的 meta.json 先改名成 meta.damaged-1.json（已有就用 2、3……），再写重建的；读不出来的版本文件内容不动，编号也不再用。
  - 读不出来的股票池文件（不是 UTF-8 的 JSON、缺键、值的类型不对、format 不是 1）：打开、保存、删除和导出都拒绝，报 bad_file，文件不动；pools_list 把它放进 unreadable，其余照常列出。引用它的策略不给 pool_drift，改给 pool_unreadable 提示。
- 股票池的编号就是文件名：p- 加 8 位小写十六进制，别的写法都答 unknown_pool，不去找文件；文件里写的编号和文件名不同时，以文件名为准。pools/ 里别的 p-*.json（比如系统复制出来的副本）放进 pools_list 的 unreadable。
- 系统不让读的（没有权限、正被别的程序打开、磁盘读错误）不算损坏，它可能是完整的：文件夹列不出来时，这个策略的读和写都拒绝，不当成没有；meta.json 读不了时，保存、归档和导出都拒绝，什么都不写，显示时按版本文件读取并给 meta_unreadable 提示（strategy_list 的那一行和 strategy_versions 也带着它，因为名称、备注和归档状态这时都不知道）。股票池一样：打开、保存、删除和导出都拒绝并说明原因，引用它的策略给 pool_unreadable 提示；pools/ 列不出来时 pools_list 拒绝，不答成没有股票池。

## .bin 文件头

每个 .bin 文件以 64 字节的文件头开始：

| 偏移 | 长度 | 类型 | 内容 |
| ---: | ---: | --- | --- |
| 0 | 8 | 字节 | 魔数 `WQSTORE\0` |
| 8 | 2 | u16 | 格式版本，现在是 1 |
| 10 | 1 | u8 | 种类：1 网格，2 表 |
| 11 | 1 | u8 | 网格的数据类型代码；表为 0 |
| 12 | 4 | | 0 |
| 16 | 8 | u64 | 行数：网格是当年交易日数，表是记录数 |
| 24 | 8 | u64 | 列数：网格是代码数，表是列数 |
| 32 | 8 | i64 | 起始日：网格是本块第一个交易日（1970-01-01 以来的天数）；表为 0 |
| 40 | 8 | u64 | 文件头之后的字节数 |
| 48 | 16 | | 0 |

数据类型代码：1 `i8`，2 `i16`，3 `i32`，4 `i64`，5 `f64`，6 `u32`，7 `s16`（16 字节 ASCII，右侧补 0，用于代码）。

起始日存的是日期本身而不是日历行号：日历向前补历史时，已有的年块内容不变，文件名和 sha256 也不变，可以直接复用。读者用日历把起始日换成行号。

### 网格文件

文件头之后是 行数 × 列数 个元素，列优先：第 c 列第 r 行在第 `c × 行数 + r` 个元素。同一只股票一年的各天在文件里连续，时间序列算子按列读正好顺序访问。数据从第 64 字节开始，mmap 的基址按页对齐，所以 8 字节类型也是对齐的。

### 表文件

文件头之后是列目录，每列 32 字节：列名（16 字节 ASCII，右侧补 0）、数据类型代码（1 字节）、7 字节 0、该列数据从文件开头算起的偏移（u64）。列目录之后依次是各列的数据，每列从 8 的倍数开始，末尾补 0 到 8 的倍数，文件在最后一列补齐处结束。偏移必须正好是这个排法算出的值，所以同样内容的表只有一种写法。

## 网格字段

一个版本有下面 17 个字段，每个字段覆盖整个日历和整个代码轴。“无值”是没有数据的格子读出的值，也是块外的列读出的值。

| 字段 | 类型 | 单位 | 无值 | 其余取值 | 来源 |
| --- | --- | --- | --- | --- | --- |
| open, high, low, close | i32 | 厘（0.001 元） | i32::MIN | > 0 | bars |
| preclose | i32 | 厘 | i32::MIN | > 0 | bars；首日等没有昨收时无值 |
| preclose_source | i8 | | -1 | 0 来源值，1 上一根的收盘，2 上一根的收盘除以复权因子之比，3 上一根的收盘（有除权事件但缺因子） | 昨收从哪来；-1 是没有昨收（没有行情，或没有上一根） |
| volume | i64 | 股 | i64::MIN | ≥ 0 | bars |
| amount | f64 | 元 | NaN | ≥ 0，有限 | bars；未知记 NaN，绝不记 0 |
| turn | f64 | 流通股的百分比 | NaN | ≥ 0，有限 | bars；没有来源时 NaN |
| tradestatus | i8 | | -1 | 1 交易，0 停牌 | daily_status；-1 是没有来源说明 |
| st | i8 | | -1 | 1 是 ST，0 不是 | daily_status；-1 是没有来源说明 |
| status | i8 | | 0 | 1 交易，2 停牌，3 缺数据 | 提交时算好；0 是未上市或已退市 |
| list_days | i16 | 交易日 | 0 | ≥ 0 | 提交时算好：上市当天记 1，停牌日也计数 |
| delisting | i16 | 交易日 | 0 | ≥ 0 | 提交时算好：退市整理期的第几天 |
| limit_state | i8 | | 0 | 1 有涨跌幅，2 无涨跌幅，3 未知 | 提交时算好；0 是当天没有行情 |
| limit_up, limit_down | i32 | 厘 | i32::MIN | > 0 | 提交时算好；只在 limit_state 为 1 时有值 |

有行情的格子：close 有值，open、high、low、volume 也一定有值，status 为 1，limit_state 不为 0。没有行情的格子：这些价格和成交量都是无值，amount、turn 是 NaN，preclose 无值。preclose 有值的格子 preclose_source 是 0 到 3，无值的格子是 -1；推算的昨收（1 到 3）一定是整分。校验器逐格检查这几条。

以上字段是 Python panel（`wequant/panel`）实际读到的全部逐格数据：`Panel.raw` 的 7 个字段、`status` 及其派生的掩码、`st` 和 `st_known`、`list_days`、`delisting`、涨跌停价（由 `load_limits` 得来），再加 panel 还没用但计划要求的 `turn` 和 `tradestatus`。bars 表里的 `source` 和 bars 自带的 `tradestatus`、`is_st` 不存：panel 不读它们，涨跌停在提交时已经用它们算完。`preclose_derived` 细化成 `preclose_source` 存下来：panel 不读它，但检查只看来源值，数据页要汇总哪些昨收是推算的。

### 昨收的来源

用户定的规则（2026-12-13）：缺少来源值时自动推算，并标出哪些是推算的。

- **来源值**（0）：BaoStock 快照给的昨收，或用户自己数据里的昨收。来源值总会替换推算值，推算值永远不能覆盖来源值。
- **推算**：取同一只股票的上一根 bar（跳过停牌日）的收盘价。两根 bar 之间（不含上一根当天，含这一天）复权因子表有除权事件，就除以因子之比（这一天的因子 ÷ 上一根那天的因子），四舍五入到分（2）；没有事件就是上一根的收盘（1）；当天的复权因子表列出了事件，而合并后的因子表没有它（比如这只股票的因子不可用、沿用了旧的），也取上一根的收盘，记 3，单独统计。没有上一根时昨收留空（-1）。
- 四舍五入到分是"半分进一"：`floor(厘 / 10 + 0.5) × 10`，在 f64 上按这个顺序算。推算值因此总是整分；来源值可以是厘（除权后交易所给的昨收）。
- **检查只看来源值**：复权检查（`event_missing`、`event_unimplied`、`event_step_off`）、`close_preclose_off` 和 `snapshot_truncated` 的计数都只用 preclose_source 为 0 的 bar。涨跌停照常用推算的昨收算，`limit_breach` 的 detail 里 `preclose_source` 记着它的来源。
- **每日合并**：快照的昨收为空或不是正数，这根 bar 照样合并，昨收按上面的规则推算（以前这样的行记 `price_missing` 并丢弃）。开高低收或成交额缺失仍记 `price_missing`。已经存下的格子以后的每日合并不再改：后来补齐的因子不会改写以前推算的昨收和它的来源码（补格例外，见下一节）。
- **导出种子数据**：Python 数据目录只有 `preclose_derived`。导出时 `preclose_derived` 为假记 0；为真时，上一根之后到这一天有除权事件记 2，否则记 1；昨收为空记 -1。种子没有 3。数值原样导出，不按上面的规则重算；和规则不一致的格子列在导出报告里。
- **北交所**：BaoStock 没有北交所数据，北交所的昨收都是种子推算的，以后也一样。

### 首次建库

首次建库（`wq_data::merge::Histories::first_build`）从每只股票自己的历史日线（`query_history_k_data_plus`）做出空文件夹的第一个版本，和 Python 的 `wequant.data.build` 逐字节相同。版本的 `reason.code` 是 `first_build`，`params` 是 `{"days": 天数}`，`source` 是 `{"kind": "baostock", "source": "baostock@<客户端版本>", "first": 第一天, "last": 最后一天}`，建库任务再写上 `"years": 用户选的年数`；`scope` 是用户选的范围，只有一层，`since` 是日历的第一天。

- **选哪些股票**（同 `wequant.data.scope.needed`）：全部股票，就是股票基本资料里在这段日子的某一天上市着的沪深股票（B 股、指数不算，重复的只算一次）；否则是范围里的指数在这段日子里任何一天的成分股，加上名单里的股票。北交所股票 BaoStock 没有，跳过。
- **日历**：从第一个有股票有行的交易日，到最后一个这样的交易日，行是不是合规都算。最后一天还没有发布，日历就到前一天为止，指数日线和成分区间也截到那里；开头没有任何行的日子也不算。中间谁都没有行的交易日照样算，和每日更新一样；Python 会漏掉这样的日子。
- **逐行检查**：和每日合并的快照相同，另外两条记 `row_malformed`（row_dropped）：日期不是日期的行（`check` 是 `date`，记在最后一天）、代码不是这只股票的行（`check` 是 `code`）。那一天不在日历里（还没有发布，或者谁都没有行）时，记在它之前最近的一个交易日，之前没有就记在第一个。同一只股票同一天同一种类只记第一条。日期不在这段交易日里的行不读。
- **代码轴**：有 bar 的股票，按第一根 bar 的日子、再按代码排。一直停牌、没有一根 bar 的股票不进版本，它的状态行记 `before_first_bar`。
- **复权因子**：每只有行的股票各取一次完整历史；没取到或不能用的记 `factor_unusable`，这只股票的因子从第一天起是 1.0。昨收、复权检查和涨跌停都和每日合并相同。
- **整次停下、什么都不写**：没有交易日、某张表的列和请求对不上、覆盖文件有错，或者选中的股票一根 bar 都没有（`no_bars`）。
- **内存**：各股票的历史一只一只地读，内存里不放第二只的原文。合成的全市场（5600 只，1215 天）建库最多用约 0.7 GB（`crates/wq-data/examples/whole_market.rs`）。

### 建库任务和 build.json

建库任务（`wq_data::build`，操作 `data_build`）把首次建库要的东西下载下来，做出第一个版本，再补上这之后的交易日。每只股票要两个请求，一次要几个小时，所以停在哪里都能接着建，结果和一次建好的逐字节相同。

第一次连 BaoStock 之前，先写好 `build.json`：

```json
{"format": 1, "first": "2023-12-24", "last": "2026-12-22", "years": 3,
 "scope": {"all": false, "indexes": ["000300.SH"], "stocks": []}, "pool_name": null,
 "started_at": "2026-12-23T01:00:00+00:00"}
```

`last` 先是上海时间的昨天，取到交易日历后改成它或它之前最近的一个交易日；`first` 是 `years` 年前的今天再加一天，不一定是交易日。下载的文件用这两个日期命名，所以日期不变，下载过的就不再下载；以后补历史，也靠 `last` 是交易日找到这些因子表。`pool_name` 是名单要存成的股票池的名字。

**任务的次序**：

1. **上次只差最后一步**：版本 1 的文件都在，只缺 `manifest.json`。每个文件的 sha256 都对，就写好 `manifest.json`，不管这次选了什么；有一个不对，就从下载重做，没有 `build.json` 时拒绝。
2. **覆盖文件**：写错了就停下，一次都不连。然后定好日期，写 `build.json`。
3. **日历和最后一天**：取交易日历，再取 `last` 或它之前最近一个交易日的全市场快照。还没有行，就说明 BaoStock 晚了，最后一天改成前一个交易日，写进 `build.json`；最后 5 个交易日都没有，就不建。**最后一天的行是一起发布的，看到有了才下载第一只股票**，所以不会有的股票有这一天、有的没有。
4. **下载**：股票基本资料、指数日线和成分名单；每只股票的历史日线；有行的股票的复权因子表，截到最后一天。
5. **合并、提交**，见“首次建库”。
6. **之后的日子**：已经收盘、还没有的交易日，照每日更新补上，是另一个版本；没有这样的日子就只检查版本 1。版本 1 提交以后，取消、关窗口、断网、登录被挤掉，建库都算成功，`text` 写明还差什么，下次更新接着补。

连不上 BaoStock 时，等 60 秒再连，连续 5 次都没有回答才停下；有一个回答就重新数。等的时候可以取消。

**接着建**时用哪两个日期：

| 上次留下的 | 日期 |
| --- | --- |
| 年数和这次一样，而且已经有股票的历史日线 | 沿用上次的；范围和股票池名字用这次的 |
| 年数不一样，或者还没有股票的历史日线 | 按今天算 |
| 上次的最后一天以后，已经有 250 个以上交易日收盘 | 按今天算：一次补这么多天太占内存，也不比重新下载快 |
| `build.json` 没有了或者坏了，下载还在 | 按今天算 |

不再用的下载不删。

**没建完的文件夹**（`folder_check` 的 `unfinished_build`）：没有 `manifest.json`，不是 Python 版的数据，而且是下面一种。在这样的文件夹里可以接着建，`data_use_home` 带 `empty_ok` 时也收。

- 有读得出的 `build.json`，没有别的版本文件，或者只有首次建库写的版本 1；
- `build.json` 坏了，但 `raw/baostock/` 里有下载；
- 没有 `build.json`，只有首次建库写的版本 1，它的文件都在；
- 没有 `build.json`、版本文件和数据文件，只有 `raw/baostock/` 里的下载。

只有 `.lock` 和 `tmp/` 里半写的文件，是建库还没写下 `build.json` 就停了，算空文件夹。

有数据文件，却既没有版本文件也没有 `build.json`，是版本记录丢了，不是没建完：在那里建库会被拒绝，什么都不写。格式号更新的 `build.json` 也一样，要先更新 WeQuant。`build.json` 只是现在读不了（没有权限，或者正被别的程序打开）时，也拒绝，不当成坏了：读得了以后照样接着建。

### 补历史、新成分股、扩大范围

这三种合并（`wq_data::merge::Histories` 的 `earlier`、`joining`、`widening`）和首次建库是同一段程序，读的也是每只股票自己的历史日线。规则只有一条：**分几次补出来的数据，和一次建好同样的日子、同样的范围完全一样**。

- **哪些股票补哪些天**：范围的每一层，从它的 `since` 到版本的最后一天里任何一天当过它的成分股的股票，还有名单里的股票，都要有从 `since` 起的全部日子。一次合并让某只股票该有的日子变早了，就从新的那一天补到它第一根 bar 的前一天；还没有 bar 的补到版本的最后一天。股票基本资料里在这些日子里一天都没有上市的，不请求。所以库里已有的股票，补历史时不管那几年是不是成分股都补；那几年才出现的股票，一直补到最后一天。
- **补历史**：加上版本第一天之前的一段交易日，范围里最早一层（最后一层）的 `since` 改成新的第一天。成分股名单问这一段每月第一个交易日的，还要问版本第一天的那份，版本开头的名单从哪天起有效由它决定；这一段最后一天的不问，一次建好时也不问，问了，年底的调整就会从另一天算起。
- **新成分股**：每日更新带来了新的成分股之后，补它们之前的日子。日历、范围和成分区间都不变；没有新成分股就不写版本。
- **补到一半停下**：每日更新提交时，如果有股票还缺第一根 bar 之前的日子，版本的 `source` 里多一个 `joining_since`，是缺之前的最后一天（一般是更新前的最后一天）。以后的更新把它原样带过去，重新计算和补格也是；补历史和扩大范围重新算一遍，都不缺了就去掉。补新成分股的那次合并提交后没有它；BaoStock 一行都没有的股票也算补过，不会每次都再问。所以断在更新和补历史之间，下一次更新会接着补，结果和没断过一样。
- **一份股票名单的更新**：范围只有名单、没有指数时，可以不取全市场快照，改读每只股票自己的历史日线（`RawInput::histories`）。中间某个交易日谁都没有行，那天照样进日历。
- **扩大范围**：从某一天起加上一个指数或一份名单，日历不变，`scope` 按 `wequant.data.scope.widen` 的规则改。
- **日历**：补历史加上从第一个有行的交易日到版本第一天之前的所有交易日。
- **代码轴**：版本里已有的股票不动，新股票接在后面，按第一根 bar 的日子、再按代码排。所以分几次补出来的版本，股票的先后可能和一次建好的不同。
- **成分区间**：补历史时，补的最后一天和版本第一天都是成分股的，两段接成一段，别的区间不动。首次建库或补历史的头几天可能谁都没有行：那几天不进日历，成分区间却照样存着（和 Python 一样）。以后补到那几天，以那次的名单为准，版本里原来存的不再用。
- **复权因子**：有行的股票都用这次取到的完整因子表，不只是这几天里除权的：补进来的 bar 会让以前落在第一根 bar 之前的除权事件生效。
- **昨收**：补进来的最后一根 bar 后面那一根，昨收如果不是来源值，按新的上一根重新推算。
- **数据问题**：新的 bar 到了，以前记的 `before_first_bar` 如果已经不成立就去掉，那一天的状态写进版本。
- **版本的说明**：`source` 和首次建库相同，再加 `base_version`。`reason`：补历史是 `history_backfill`，`{"first_year": …, "last_year": …, "days": 天数}`；新成分股是 `members_joined`，`{"count": 有行的股票数}`；扩大范围是 `scope_extend`，`{"name": 名字, "first_year": …, "last_year": …, "days": 天数}`。
- **整次停下**：和首次建库相同；要补的日子里谁都没有行，也是 `no_bars`。扩大范围例外：新股票在那些日子里都没有行，范围照样改。

数据问题表和一次建好的可以不同，因为它记的是每次合并当时看到的情况。只有这几种：

| 种类 | 分几次补 | 一次建好 |
|---|---|---|
| `event_added` 和 `step_mismatch` | 除权日停牌时，事件记在下一根 bar 上；后来补进更早的 bar、或者因子表变长，事件换了位置，记 `step_mismatch` | 只记最后的 `event_added` |
| `before_first_bar` | 当时还没有 bar，`first_date` 是空 | `first_date` 是第一根 bar 的日子 |
| `amount_carried` 和 `average_price` | 后一段先到，它的第一根 bar 没有上一根可比，成交额重复看不出来，只查均价 | 成交额和上一根重复，记 `amount_carried` |
| `factor_unusable`、`basic_malformed`，成分股名单的问题 | 每次合并各记一次，日期是当时的最后一天 | 只记一次 |

### 补历史任务

`data_backfill`（`wq_data::backfill`）把版本第一天之前的年份补进来，一段一段从新到旧，每段是一个版本：

- **一段**：最多 5 个日历年，从某年 1 月 1 日开始，到版本第一天的前一天为止。停在哪里，已经写成版本的段都留着，下次从那里接着往前补。
- **补到哪里**：请求里的 `oldest`（默认 2000 年）的 1 月 1 日；范围最早一层里有指数的，补到最晚的那份“第一份成分名单”为止。
- **一段里谁都没有行**：不写版本，这几年并进更早的一段。最早的几年都没有行，就到有行的那天为止。
- **复权因子表**：一只股票只取一次，里面是它所有年份的除权。以后的段和以后的任务接着用，条件是取表之后版本里的每个交易日都有当日除权的回答（`query_daily_adjust_factor`），而且都没有这只股票。哪天的回答缺了、字段不对或者读不出来，就当作不知道，不当作没有除权；缺的那几天补问一次，补问比重取这些表还贵时就直接重取。
- **停了几天再补**：只有早年才有的股票要一直补到版本的最后一天，更新把最后一天往后推了，就只再问新的那几天，两份接起来用；已经退市的不再问。

### 每日更新

每日更新（`wq_data::update`，操作 `data_update`）把数据补到最近一个已收盘的交易日。上海时间 18:00 以后，当天才算已收盘。次序是固定的：

1. **覆盖文件**：先读一遍 `overrides/delisting.toml`。写错了就停下，一次都不连 BaoStock；合并时再读一次。
2. **交易日历**：取回来，写好 `trading_days.json`，再从里面算出要补哪几天。
3. **新的日子**：逐日取全市场快照和当天的除权事件，直到第一个还没有行的日子；再取股票基本资料、指数的成分和日线、有除权或新出现的股票的因子表。每个指数的日线从它缺的第一天问起，一个请求问到最后一天，以前缺的一起补上；它的第一根日线以前不算缺，一根都没有时从数据的第一天问起。只为补指数不会存新版本：没有新的日子就不问。范围只有名单、而且逐只取更快时，改取每只股票这几天的日线。合并成一个版本，`reason.code` 是 `daily_update`。
4. **新成分股的历史**：版本里有 `joining_since` 就补，存成另一个版本（见“补历史、新成分股、扩大范围”一节）。
5. **没有新版本时**，看程序自带的规则和覆盖文件是不是当前版本用的那些；不是就重新计算，存成新版本。
6. **检查**当前版本并记下结果，推进四个角色，清理旧文件。已经有检查记录就不再查，角色和清理照做；所以上一次更新存好版本以后、检查或推进角色之前停下时，这一次会补上，没有新的日子也一样。检查没做成，更新仍然算成功。

每个响应取到就写进 `raw/baostock/`，中断后不再取一次；没有行的响应不存。响应的字段或日期不对时，这次取的都删掉，下次重取。任何一步停下，数据目录里都只有完整的版本：写数据文件时停下，删掉这一次新建的文件；从写版本文件到换掉 `manifest.json` 这一段不能停。第 3 步的版本提交以后，后面的步骤没做完也算更新成功，下一次更新接着做。

**内存**：新日子的快照都放在内存里，直到合并完。合成的全市场（5600 只，1216 天，`crates/wq-data/examples/whole_market.rs`）更新 1 天最多用约 1.0 GB，20 天 1.2 GB，60 天 1.5 GB，240 天 2.9 GB，720 天 6.6 GB。

`data_status` 的 `update_due`：日历里有已收盘、数据还没有的交易日，就是 true；日历没有覆盖到今天（或者没有日历）时，没覆盖的周一到周五也算。有 `joining_since` 时也是 true；日历文件读不出来时也是，因为更新一次会重新写好它。估计错了没有关系：更新一次就有了新的日历。

### 补格

补格（`wq_data::merge::Refill`）把 BaoStock 快照写进版本**已有**的交易日，版本的 `reason.code` 是 `refill`，`params` 是 `{"days": 天数}`，`source` 是 `{"kind": "baostock", "source": "baostock@<客户端版本>", "base_version": …, "first": 第一天, "last": 最后一天}`。日历、代码轴、各股票的区间（first_date 到 last_date）和复权因子都不变。规则只有一条：来源值可以填空格、可以替换推算值，不能覆盖已有的来源值；检查只标记，不阻塞。

- **已有 bar**：
  - 昨收：推算值（1/2/3）或空（-1）换成快照的昨收，来源码改 0；已有来源值和快照不同时保留原值，记 `source_differs`（flagged，detail 是 `preclose` 和 `store_preclose`）。
  - 开高低收、成交量、成交额保留原值，和快照不同时各记一条 flagged：`price_differs`（开高低收任一不同，按厘比较；detail 是快照的四个价和 `store_` 开头的原值）、`volume_differs`（相对差 > 1e-6 且绝对差 > 100 股）、`amount_differs`（相对差 > 1e-5）。容差和 Python 合并的核对相同。
  - 换手率为空时填快照的值。
- **区间内没有 bar、快照有成交**：加上这根 bar，记 `bar_added`（row_added，detail `{"position": "inside"}`）。快照没给昨收时按上一节的规则推算；它后面那根 bar 的昨收如果仍是推算值（1/2/3），按新的上一根重新推算。
- **区间外有成交的行**（第一根之前、最后一根之后、代码不在轴上）：不加，记 `outside_span`（bars，row_dropped，detail 的 `position` 是 `before_first`、`after_last` 或 `new_code`）。
- **状态行**（tradestatus 和 st）：从第一根 bar 起（最后一根之后也算）填进空格，已有的不改；第一根之前和代码不在轴上的状态行丢掉，记 `before_first_bar`，和每日合并相同。
- 写进来的来源值照每日合并的规则检查：交易所昨收不是整分记 `preclose_odd`；新加的 bar 再查 `stale_volume`、`amount_carried`、`average_price`。快照的逐行检查（`row_malformed`、`price_missing`、`status_malformed` 等）也和每日合并相同。
- 补过的日子的 `tradestatus_conflict` 重新计算（旧的去掉），每次合并都重算的检查和涨跌停照常重算。
- 快照所在日子的当日复权因子表如果有，只用来判断推算昨收记 1 还是 3。
- 用户现有的 Python raw 层用 `tools/app_raw` 转成文本表，再用 `cargo run --release -p wq-data --example refill -- <数据目录> <文本表目录>` 提交；Python 参考实现是 `tools/app_merge/refill.py`。

### 按年分块和代码轴

- 每个字段每个日历年一个块，块的行数是当年的交易日数，起始日是当年第一个交易日。块按年份连续排列，正好覆盖整个日历。
- 代码轴只追加：新股拿到下一个列号，已有代码的列号永远不变。一个块只存从第 0 列到当年最后一个有值的列，后面的列按无值读。写入方必须这样裁剪（校验器对没裁剪的块给出警告），这样同样的数据总是同样的字节。
- 首次导出时，代码轴按 (first_date, code) 排列，即按首次有数据的日期，日期相同再按代码。早年的块因此只有当时已有的代码，宽度随年份增长。之后的版本只在末尾追加新代码。代码轴的顺序只是存储的顺序，panel 不用它，见下面的“Panel 的行和列”。
- 一个版本不再持有的代码（比如被剔除的股票）仍留在代码轴上，`meta/securities` 里该位置为 null，各字段该列全是无值。

**没有变的年份**：`open`、`volume`、`amount`、`turn` 这四个字段，合并只读很少几格，所以按年处理（`merge/years.rs`）：

- 某年的交易日和上一版完全一样，这次也没有往这一年写过一格，新版本就直接用上一版的那个文件，不读进内存，也不重写。是不是这样由程序自己判断，每日更新、补历史、扩大范围、补格和重新计算都一样。
- 新股只在上市那年以后才有值，往年的块按宽度裁剪，内容不变，所以往年的文件照样能用。
- 沿用的文件要先核对 sha256。文件不见了、大小不对或者内容变了，这次提交就停下，说出是哪个文件，不写新版本。
- 其余字段的检查和推算要看每一年，还是整个读进内存；内容没变时，文件名不变，也不重写。

### 存盘与按需计算的分界

需要交易规则或多张表才能得到的结果，在提交版本时算好存盘：

- status：由 bars、daily_status、被剔除的行情（data_issues 的 row_dropped）和数据区间决定（`wequant.panel.status.classify`）。
- list_days：由上市日（list_date，未知时用 first_date）和日历决定；上市早于日历时加上下界估计（`earlier_days`）。
- delisting：由名称里的“退”、退市日期和 `delisting.toml` 的整理期天数决定。
- limit_state、limit_up、limit_down：由规则书（`rules.toml`）的涨跌幅、最小价位、新股规则，板块、ST、上市第几天、昨收，以及 limit_breach 作废记录决定。计划原文把“涨跌停价”列为按需计算，但它需要规则书和四张表，按计划自己的分界标准属于存盘一类，所以存厘价；按需的只是换成元以及无涨跌幅时的 ±inf。
- 每只股票的退市整理期天数（delisting_days），以及 list_days 是否只是下界（list_days_bound：上市日未知或早于算 list_days 时的日历首日），存进 `meta/securities`。list_days_bound 和 list_days 一起算：日历向前延长后两者都要重算。
- 每只股票的退市类型（delisting），存进 `meta/securities`，见“退市类型和覆盖文件”。

版本文件的 `derived` 记录这些结果用什么算的：规则书摘要、涨跌停格式号、panel 缓存格式号、`delisting.toml` 的 sha256，以及覆盖文件的 sha256（`overrides`，没有覆盖文件时是 null）。其中任何一项变了，就要重新提交一个版本。

逐格换算的结果在读取时计算，`crates/wq-store/src/views.rs` 给出与 Python panel 逐位相同的算法：

| 读取结果 | 算法 | 对应的 Python |
| --- | --- | --- |
| 价格（元） | 无值为 NaN，否则 `f64::from(v) / 1000.0` | `Panel.raw(price)` |
| 成交量（f64） | 无值为 NaN，否则 `v as f64` | `Panel.raw("volume")` |
| 涨跌停价（元） | limit_state 1：价格 / 1000.0；2：+inf / -inf；其余 NaN | `limit_up_price`、`limit_down_price` |
| 复权因子 | 每只股票的事件按除权日排序，除权日不是交易日时从下一个交易日起生效，同一天的多个事件取最后一个，第一个事件之前为 1.0 | `Panel.factor` |
| 复权价 | 价格（元）× 复权因子 | `Panel.adjusted` |
| 指数成分 | 区间内为 1，指数已存区间内的其他日子为 0，区间外为 -1；不在本版本的代码不计 | `Panel.member` |
| 指数收盘（点） | 收盘 / 1000.0，没有行情的日子 NaN | `Panel.index_close` |
| named | name 不为空 | `Panel.named` |

### Panel 的行和列

`wq_core::panel::Panel` 是一个版本的“日期 × 股票”矩阵，和 Python 的 `wequant.panel.Panel` 逐位相同：

- **行**：起止日之间（两端都含）的交易日，哪一端没给就到日历的那一头。一个交易日都没有时报 `not_a_trading_day`。
- **列**：给了代码就按给的顺序，重复的代码和本版本不持有的代码（`meta/securities` 里为 null，或不在代码轴上）照 Python 的原话报错；没给代码时是本版本持有的全部代码，**按代码排序**（字节序），和 Python 的 panel 按 securities 表排序一样。按列序取值的地方（排序并列时的次序、按列求和的次序）因此和 Python 相同。测试 `crates/wq-core/tests/panel.rs` 在整个演示数据目录的导出上逐个比较 Python 的 panel，其中“全部代码”的 panel 证明它的列序和 Python 的相同而和代码轴的不同。
- **after**：最后一行之后的交易日：版本的日历里有就用它的，没有就用调用方给的（见“交易日历”），都没有是无。
- 掩码：traded、listed、suspended、missing 由 status 得出；st 是 st 网格为 1，st_known 是不为 -1；limit_known 是涨停价不是 NaN；limit_up / limit_down 是收盘价等于涨 / 跌停价；limit_locked 是最高价等于最低价且收在涨跌停。`on_bars` 把掩码变成有 bar 的格子上的 1.0/0.0，其余 NaN。
- **异常日**（`Panel::anomalies`，Python 的 `Panel.anomalies`）：data_issues 里 bars、adj_factor、daily_status 三张表、日期在 panel 首末交易日之间（两端都含）的行，去掉 action 为 `NOT_ANOMALOUS_ACTIONS` 之一的。每行按 `issue_kinds` 的表得到类别和级别，落在它的日期所在的行（不是交易日就算下一个交易日）和它的代码所在的列；不在本 panel 的代码不算。结果按行、列、种类排序。
  - 种类没有类别时：不认识的种类和 wequant 自己的无类别种类照 Python 的原话报错（“data_issues has anomaly rows of kinds ISSUE_KINDS does not classify: [...]”），读异常日和读受排除影响的矩阵时才报，不在 panel 里的代码也算；只有 App 会记的无类别种类（`code_malformed`、`turn_malformed`、`members_unusable`、`basic_malformed`）不碰任何股票会读的格子，不算异常日，也不报错。Python 读不到 App 的数据目录，这些种类只在 App 的数据里出现，所以这不是和 Python 不同的回答。
- **排除异常日**（`Load::exclude`，Python 的 `exclude`）：给出的级别按 error、suspicious、notice 的顺序记下，不是这三者之一照 Python 的原话报错（先查日期和代码）。级别在内、类别是 price、volume、bar、limits、status 之一的格子读成没有数据：status 为 MISSING，七个行情字段和涨跌停价为 NaN；复权因子、ST 和上市天数不变，复权价、掩码随之变化。
- **周线和月线**（`Panel::periods`，Python 的 `Panel.periods`）：自然周（周一到周日）和自然月。一个周期在下一个交易日落进别的周期的那一行结束；最后一行的下一个交易日用 after，没有 after 时估成下一个工作日（numpy 的 `busday_offset`），所以最后一个周期可能还没结束，没结束的周期不算。每只股票在一个周期里有 bar 的日子（status 为 TRADED）合成一根 bar：开盘取第一天，最高取最大，最低取最小，收盘取最后一天，成交量和成交额求和（有一天没有值就是 NaN）；一天都没有就是 NaN。昨收是上一根 bar 的收盘，没有上一根时取这个周期第一天的日线昨收。复权价由复权后的日线合成。`sources` 是每个交易日读哪根 bar：这一天或之前结束的周期里这只股票最近的一根，没有为 -1；`to_days` 把每根 bar 的值放回读它的交易日，这一天自己没有 bar 时为 NaN。
  - 求和照 numpy 的 `add.reduceat` 的次序：第一天的值加上其余几天的 pairwise 和（少于 8 个从 -0.0 逐个加，否则 8 路累加、两两合并、再加零头），所以和 Python 逐位相同。
  - Python 从整个日历的缓存里取大多数周期，panel 从周期中间开始时再用自己的日子重算第一个；它取到的每个周期和 panel 自己的日子完全相同，所以 App 全部用 panel 自己的日子合成，结果逐位相同（测试在九个 panel 上比较，包括从周中、月中开始的）。

## 其他文件

### axis/calendar、axis/codes

表文件，各一列：`date`（i32，严格递增）、`code`（s16，不重复）。

### meta/securities

```json
{"format":6,"securities":[{"code":"000001.SZ","exchange":"SZ","board":"main","first_date":"2000-01-04","last_date":"2026-11-06","list_date":"1991-04-03","delist_date":null,"name":"平安银行","source":"investment_data@2026-11-08","delisting_days":0,"list_days_bound":true,"delisting":null}, null, ...]}
```

数组与代码轴一一对应，null 表示本版本不持有该代码。字段与 Python 的 securities 表相同，外加提交时算好的 `delisting_days`、`list_days_bound` 和 `delisting`。

每日合并用 stock_basic 更新本版本持有的股票（`wequant.data.names.with_basic`）：名称不为空时换成新名称，上市、退市日期照 stock_basic（空就是无）。某只股票的上市或退市日期不是日期，或者它在 stock_basic 里出现两次而内容不同，它的名称和日期沿用已有的，记一行 `basic_malformed` / `stored_kept`（table 为 securities，日期取合并的最后一天）。

### 交易日历

`trading_days.json` 是 BaoStock 公布的交易日，比数据的最后一天更远，所有版本共用一份。`axis/calendar` 只有数据里的交易日。

```json
{"format": 1, "source": "baostock", "fetched_at": "2026-01-04T10:00:00+00:00", "until": "2026-01-09",
 "days": ["2023-01-02", "...", "2026-01-09"]}
```

- `days` 是全部交易日，从小到大；`until` 是日历覆盖到的最后一天，不一定是交易日；`fetched_at` 是取回的时间。
- 某个版本最后一天之后的交易日：先用 `days` 里比它晚的，再从 `until` 和版本最后一天中较晚的那天往后，按周一到周五估计 400 天。没有这个文件，或者日历比数据旧，就全靠估计，假日可能估错。和 Python 的 `schedule.known_days` 相同。
- 用它的有：周线、月线（最后一周、最后一月走完没有，看下一个交易日在不在同一周、同一月）、调仓日程、`data_status` 的 `next_trading_day`。
- 文件在、却读不出来时，周线和月线的公式试算、调仓日程答 `data_root_incomplete`；`data_status` 照常回答，`next_trading_day` 是 null；`folder_check` 在 `unreadable` 里列出它。
- 写入方持写锁，原子替换。数据更新每次都先取回日历、写好它，再取别的：取回的是数据最后一天所在年的第一天到下一年的最后一天，更早的日子用已有那份的和当前版本日历里的；已有的那份读不出来时整个重写。`tools/app_export` 导出时写它，`python -m tools.app_export.trading_days` 只写它。
- 已有的那份取回时间更晚时不覆盖；数据更新另外看它覆盖到哪天，比刚取回的短时照样换掉（电脑时间调错过时，取回时间不可信）。
- 清理不删它，它也不算数据文件：只有它一个文件的文件夹不是数据目录。

### 退市类型和覆盖文件

`meta/securities` 每项的 `delisting`：这只股票还没离开市场时（没有退市日期，数据也一直到日历最后一天）是 null；离开了是 `{"kind", "by", "evidence", "source"}`：

- `kind` 是 `forced`、`merger`、`suspension`、`unknown` 之一，`by` 是 `rule`（按规则）或 `override`（按覆盖文件）。`evidence`（依据）和 `source`（依据从哪来）只在 `by` 为 `override` 时有值。
- 规则和 Python 的 `wequant.data.delistings.classify` 相同：覆盖文件里有这只股票就用它的类型；否则正式日期显示仍在上市的是 `suspension`；名称里有“退”或最后收盘低于面值的是 `forced`；有名称的正式退市是 `merger`；其余是 `unknown`。导出器用 Python 的 classify 算，两边逐只相同。

覆盖文件是数据目录下的 `overrides/delisting.toml`，格式和 Python 版的相同：每只股票一节，写 `kind`（`forced`、`merger`、`suspension` 之一）、`evidence` 和 `source`。它由用户维护，不属于任何版本；导出器把 Python 数据目录里的这个文件一起复制过来。

- **每次提交都按当时的文件算**：每日合并、补格和重新计算都先读覆盖文件，按它算退市类型，并把它的 sha256 记进版本的 `derived.overrides`。所以改了覆盖文件以后，下一次更新会自动带上；不想等更新时用重新计算。
- **文件写错时停下**（`overrides`）：中文说明指出错在第几项、哪个字段，以及改好后再运行哪一步。这属于“整份输入不能用”，什么都不写，当前版本不变。
- **校验器**：当前覆盖文件的 sha256 和当前版本记的不一样时，给一条警告（不算错误，退出码不变），提示运行重新计算或等下一次更新。
- **重新计算**（`wq_data::merge::rederive`，开发命令 `wq rederive <目录>`；App 里的按钮以后接）：用当前版本自己的数据、程序自带的规则和当前的覆盖文件，重算全部派生字段（状态、上市天数、退市整理期、涨跌停、退市类型）和涨跌停核对，提交一个新版本。版本的 `reason.code` 是 `rederive`，`params` 是 `{}`，`source` 是 `{"kind": "rederive", "base_version": …}`。不重跑任何数据检查，已有的问题行原样保留，只有涨跌停核对的行随派生字段重算。结果是新版本号、父版本号和退市类型变了的股票数。新版本照常走四个角色的保留规则；它不是内置原因，不会自动成为候选。

### meta/factors

表文件：`col`（u32，代码轴列号）、`ex_date`（i32）、`factor`（f64，有限且大于 0）。按 (col, ex_date) 严格递增。包括每只股票第一天的那一行。

### meta/members

表文件：`index`（s16，指数代码）、`code`（s16，成分代码）、`start`、`end`（i32，两端都含）。按 (index, code, start) 严格递增。保留全部区间，包括代码轴上没有的代码：指数的已存区间由它的全部成分决定。

首次建库由多份名单得出区间（`wequant.data.members.spans_from_lists`）：每月第一个交易日和最后一天各取一份。名单的日期取 updateDate 的最大值；每份从它的日期算起，晚于取它的那天就从那天算起；每个交易日的成分是日期不晚于这一天的最新一份，第一份之前没有成分。空名单和不能用的名单当作没有取到，不能用的记在取它的那天。

每日合并的规则相同，只看新的日子：每月第一个交易日和最后一天各取一份，第一份算起之前，成分是版本最后一天的那些。版本最后一天还在的区间，代码一直在名单里就接着延长，不在了就截到换名单之前的最后一个交易日。一份都不能用时区间不变。新的日子都在一个月里时只有最后一天那一份，和 Python 的 `wequant.data.members.member_rows` 逐字节相同；跨月份时 Python 仍然只问最后一天，会漏掉中间的变化。

- 名单里的代码不是股票：不建区间，记一行 `invalid_member_code` / `span_dropped`。这一行的 code 是 BaoStock 给的原文，日期取合并的最后一天，detail 是 `{"check": "code", "code": 原文}`；同一段原文在几份名单里出现也只记一行。种子导入的同类行不一样：按区间记，日期是区间起点，detail 是 `{"list", "end_date"}`。合并时这样的代码还没有区间，所以没法照那样记。
- 名单里有 updateDate 不是日期的行：整份名单不用，这个指数的区间不变，记一行 `members_unusable` / `spans_kept`（code 是指数代码）。

### meta/index_bars

表文件：`code`（s16）、`date`（i32，必须是交易日）、`open`、`high`、`low`、`close`（i32，0.001 点）、`volume`（i64）、`amount`（f64）。按 (code, date) 严格递增。计划的目录图里没有这一项，但 panel 的 `index_close` 和 `data_index_bars` 要用，所以加上。

每日合并把提供的指数在合并日子里的行加进来（`wequant.data.sources.baostock.parse_index`）：价格四舍五入到 0.001 点（逢五取偶），成交量截去小数。没有收盘价的行算当天没数据；别的日子的行不读。日期不是日期、代码不是这个指数、数字读不出来，或者同一天有两行内容不同，这一行不存，记一行 `index_row_malformed` / `row_dropped`。同一个指数同一天只记一行，记先发现的那条；日期不是日期的行记在合并的最后一天。

### issues

data_issues 的 JSON 行：`{"table","code","date","kind","action","detail","source"}`，`detail` 是 JSON 文本或 null，按 (table, code, date, kind) 严格递增。

## 版本

`manifest.json`：

```json
{
 "format": 2, "current": 16, "previous": 15,
 "marks": {
  "candidate": {"version": 15, "by": "auto", "at": "2026-12-11T09:01:00+00:00"},
  "reliable": {"version": 8, "by": "auto", "at": "2026-12-11T09:00:00+00:00"}
 },
 "ruled_out": [{"version": 11, "why": "error_issue", "detail": "version 14 recorded error-level data issues on its days: price_mismatch 600000.SH 2026-11-27", "at": "2026-12-09T09:00:00+00:00"}],
 "last_id": 16
}
```

- `current`：读者默认打开的版本；`previous`：它之前的那个，没有时为 null。
- `marks`：别的角色，角色名 → 标记：`candidate`（候选版）和 `reliable`（可靠版）。标记有 `version`、`by`（`user` 或 `auto`；候选只能是 auto）、`at`（什么时候定的，UTC）。
- `ruled_out`：不能再被自动选为候选、也不会升为可靠版的版本，和原因：`error_issue`（作为候选时，之后的版本新增了日期不晚于它最后一个交易日的 error 级问题）、`rolled_back`（作为候选时，用户回滚到了比它早的版本）、`marked_bad`（用户标为有问题）。保留着的版本的条目都在；已删除的版本只留最近 16 条，供界面说明候选去哪了。这就是判定结果的存放处：版本文件和 issues 文件都不可变。
- `last_id`：这个目录用过的最大版本号。版本号不复用：删掉的版本号不会再给别的版本，按版本号记的回测不会读到别的数据。
- 再加一个角色时，在 `marks` 里加一个名字，manifest 格式号不变：不认识它的写入方照样保留它指的版本、原样带过它的标记；校验器对不认识的角色只给警告。

`versions/<id>.json`：

```json
{
 "format": 6, "id": 7, "name": "20261106.3", "parent": 6, "created_at": "2026-12-12T20:00:00+00:00",
 "reason": {"code": "pipeline_export", "params": {"store_version": 4}},
 "source": {"kind": "wequant", "manifest": {...}, "tables_digest": "...", "code_version": "..."},
 "derived": {"rules": "...", "limits_format": 1, "panel_format": 2, "delisting_toml": "...", "overrides": null},
 "scope": {"layers": [{"all": true, "indexes": [], "stocks": [], "since": "2024-03-01"}, {"all": false, "indexes": ["000300.SH", "000905.SH"], "stocks": [], "since": "2000-01-04"}]},
 "calendar": {"days": 6504, "first": "2000-01-04", "last": "2026-11-06"},
 "codes": 6168,
 "files": {"axis/calendar": {"path": "axis/calendar.<sha>.bin", "sha256": "...", "bytes": 26176, "rows": 6504}, "...": {}},
 "grid": {"close": {"dtype": "i32", "blocks": [{"year": 2000, "start": "2000-01-04", "rows": 239, "cols": 1086, "path": "grid/close/2000.<sha>.bin", "sha256": "...", "bytes": 1038280}]}}
}
```

版本号是正整数，每次提交取已用过的最大号（`last_id`、磁盘上和 manifest 里的版本号，取最大）加 1。`parent` 是提交时的当前版本。`source` 和 `derived` 由写入方填写，`wq-store` 不解释它们；`data_status` 原样给出，并拿 `derived` 的规则书摘要（`rules`）和涨跌停格式号（`limits_format`）和现在的比，说明这个版本的涨跌停检查是否还有效。

### 版本名（`name`）

`name` 是给用户看的版本名，`YYYYMMDD.N`：数据的最后一个交易日，和它是那一天的第几版。它在提交时写下，以后不再改，回答里的 `data_version_name` 就是它。规则和 Python 版的存储一样（`wequant.data.store` 的 `_name_day`、`_next_name`、`version_name`）：

- 日期：日历的最后一个交易日；没有交易日就用 `created_at` 的那一天。
- N：磁盘上的版本（保留的，加上还有读者的）里，同一天最大的号加 1，没有就是 1。版本文件读不出来的不算，它的名字没人知道。每日更新、补格、重新计算都这样取名（`wq_store::Writer::commit`）。
- 导出照抄这个版本在 Python 版里的名字（`version_name(manifest)`；没有 `name` 的旧版本是“日期.版本号”）。磁盘上已经有版本叫这个名字时，取那一天的下一个号，和 Python 导入别处的版本（`Store.add`）一样；原来的名字在 `source.manifest` 里。只导出一部分（`--codes`、`--start`、`--end`）时也照抄。
- 校验（写入方提交时和校验器）：前 8 位是合法日期，N 是 1 到 4294967295 的整数，没有前导零。校验器还查保留的版本之间没有同名的。日期不必等于日历的最后一天：只导出一部分时可以不同。

Python 版更新一次提交两个版本（合并，再查一遍涨跌停价），App 只提交一个，所以两边各自更新出来的版本，日期相同，N 可以不同。

### 数据范围（`scope`）

`scope` 说明这个版本存了哪些股票的行情，结构和含义与 Python 版 manifest 的 `scope` 键完全一样（`wequant.data.scope`），读法也逐字照它（`wq_store::scope`）：

- `layers`：一层或多层，最宽的在前。每层是一个范围和它的起始日 `since`：从 `since` 起，这一层的股票都有行情。范围是 `all: true`（沪深全部股票，这时 `indexes`、`stocks` 都为空），或者 `indexes`（`000300.SH`、`000905.SH` 中的几个：这些指数任何时候的成分股）加上 `stocks`（一份股票名单）。读的时候 `indexes` 按上面的顺序排、去重，`stocks` 排序、去重；缺的 `all`、`indexes`、`stocks` 按 false 和空读。
- 没有 `scope` 键，或者它的值在 Python 里读作假（`null`、`{}`、`[]`、`false`、`0`、`""`）：从第一个交易日起持有沪深全部股票，和 Python 的 `layers` 一样。`{"layers": []}` 不算假，读出来没有一层，写入方不提交它。
- 某个策略范围（沪深全部、一个指数、或旧指数 `000906.SH`、`000852.SH`、`000985.SH`）从哪天起被数据覆盖：取能覆盖它的各层里最早的 `since`；旧指数只有 `all` 的层能覆盖（范围只能列上面两个指数）。
- 每日更新只合并数据范围里的股票：有一层是全部股票就全要；否则要两种：库里已经有的，和各层该有历史的（“补历史、新成分股、扩大范围”一节：从这一层的 `since` 起任何一天当过它的成分股的，和名单里的）。Python 的 `wequant.data.update._in_scope` 只看最宽一层在新的最后一天的成分股。别的股票的快照行不进版本，它们的问题也不记；代码读不出是哪只股票的行分不清是不是范围里的，照记 `code_malformed`。
- 写入方：导出照抄 Python manifest 的 `scope`，Python 没有这个键（或它读作假）就不写；每日更新、补格、重新计算原样带上基础版本的 `scope`，和 Python 的提交带上 manifest 的其他键一样；首次建库写用户选的范围，补历史和扩大范围改它。写入方不提交读不了的 `scope`。
- 校验（写入方提交时和校验器，只对读作真的 `scope`）：至少一层；每层的范围能读（Python 会报 ValueError 的，例如全部股票又列了指数、指数不在上面两个里、代码不合法），`since` 是日期；各层的 `since` 从前往后严格变早，后一层的股票都在前一层里。后两条是 App 自己的要求，Python 的写法总是满足。

### 格式号

| 格式号 | 在哪里 | 现在 | 管什么 |
| --- | --- | ---: | --- |
| 文件头格式 | 每个 .bin 文件头第 8 字节 | 1 | 文件头和网格、表文件的排法 |
| manifest 格式 | `manifest.json` 的 `format` | 2 | manifest 的字段 |
| 校验记录格式 | `checks/<id>.json` 的 `format` | 1 | 校验记录的字段 |
| 建库记录格式 | `build.json` 的 `format` | 1 | `build.json` 的字段 |
| 版本格式 | `versions/<id>.json` 的 `format`，`meta/securities` 重复同一个号 | 6 | 版本文件和它列出的一切：版本名、数据范围、表的列、17 个网格字段、securities 的字段、取值的含义 |

- 版本里存的东西有任何变化，版本格式就取下一个号，写入方和读者（`wq-store` 的 `VERSION_FORMAT`、`tools/app_export/appfmt.py` 的 `VERSION_FORMAT`）一起改。历史：1 是最初的格式；2 在 `meta/securities` 里加了 `list_days_bound`；3 加了网格字段 `preclose_source`，`limit_breach` 的 detail 里 `preclose_derived` 换成 `preclose_source`；4 在 `meta/securities` 里加了 `delisting`（退市类型），版本的 `derived` 里加了 `overrides`；5 在版本文件里加了 `scope`（数据范围）；6 在版本文件里加了 `name`（版本名）。格式 4 和 5 不迁移，它们是桌面版发布前的格式：这样的目录重新导出或重新建库。manifest 格式同样：1 是最初的；2 加了 `marks`、`ruled_out` 和 `last_id`。
- 读者先读格式号，再读别的字段。号不对，就报“某某 of format N, this reader reads format M”，并说明是旧格式（要重新导出或更新）还是更新的程序写的；不会报笼统的“缺某个字段”。
- 写入方不在别的格式的版本上提交：打开当前版本失败，就什么都不写、什么都不删，并用中文说明（`wq_data::merge::Stop::OtherFormat`）：旧格式的目录请重新导出，或者选一个空文件夹重新建库；更新的程序写的目录，请先更新 WeQuant。选数据文件夹时（`folder_check`、`data_use_home`）同样用中文说明。

## 写入

### 不可变文件和原子提交

数据文件写入后不再修改。一次提交按这个顺序进行：

1. 取得写锁 `.lock`（独占文件锁：Linux 上是 flock，Windows 上是 LockFileEx），拿不到就报“被占用”，不排队。
2. 清理上次中断留下的东西（见下面的清理）。
3. 每个新文件先写到 `tmp/`，fsync，再改名为 `<名字>.<sha256>.<扩展名>`，再 fsync 所在目录。同名的文件已经在，内容也相同，就不再写；大小相同、只是现在读不出来（别的程序正开着它）的，也不再写。没有变的年块不用重写，直接记上一版的文件（见“没有变的年份”），记之前核对它的 sha256。
4. 写 `versions/<id>.json`（同样：临时文件、fsync、改名、fsync 目录）。
5. 首次建库：删掉 `build.json`。删不掉也照样提交，下次提交时再删。
6. 最后替换 `manifest.json`：`current` 为新版本，`previous` 为原来的当前版本，`marks` 和 `ruled_out` 带过来，`last_id` 为新版本号，再以新版本的 `created_at` 为时间推进一次角色（见下）。这一步之前读者看到的都是旧版本。
7. 清理，释放写锁。

在第 6 步之前任何地方中断，`manifest.json` 不变，留下的只是没有版本引用的文件，下一个写入方在第 2 步删掉。不会留下半个版本。首次建库断在第 4 步和第 6 步之间，留下的是一个完整的版本 1，下次建库补上 `manifest.json` 就行（见“建库任务和 build.json”）；有 `manifest.json` 的文件夹因此从来不会留着写入方自己的 `build.json`，两个都在时以 `manifest.json` 为准。

写到一半停下（用户取消、磁盘满、出错）时，写入方自己马上收拾：先删刚写的 `versions/<id>.json`，再删这次新写的数据文件，然后才释放写锁。写之前同名文件已经在的，不算这次写的，不删，哪怕它大小不对、这次重写过。换 `manifest.json` 时系统报错，要重新读一遍它：确实没换，才收拾，并把 `build.json` 写回去；已经换成新版本，就算提交成功（网络盘会这样）；读不出来，就什么都不删，留给下一个写入方。

### 保留的版本：当前版、上一版、候选版、可靠版

- 只保留 `manifest.json` 里各角色指的版本，最多 4 个；角色落在同一个版本上时更少。其余版本在没有读者时删除，删法见下面的清理。
- 提交：新版本成为当前版，原来的当前版成为上一版，候选和可靠标记带过来，然后推进角色。原来的上一版不再有角色就被删除。
- 读者打开一个版本时，对 `readers/<id>.lock` 持共享锁，直到关闭。清理只删除拿得到这个文件独占锁（即没有读者）的版本；有读者的版本连同它的文件一起留到下次清理。正在跑的回测因此一直能读它打开的版本。读者拿到共享锁后再读 `versions/<id>.json`，读不到就说明清理刚删掉它，重新读 `manifest.json`。
- 在只读介质上建不了锁文件时，读者不加锁照常读取。
- 能打开的版本（`Store::open_version`）就是这 4 个角色的版本。P5 的 runs_rerun 能重跑的回测记录也就是这些版本上的；别的版本照旧返回 `version_not_kept`。

### 候选和可靠版本（`wq_store::roles`）

**选候选。** 没有候选时，看当前版能不能当候选（`candidacy`，每条都给出结果和原因）：

1. 由内置 BaoStock 更新提交：版本的 `reason.code` 是 `first_build`、`daily_update`、`history_backfill`、`scope_extend`、`members_joined` 之一。专家管线导出（`pipeline_export`）、自备数据和其他来源的版本只能由用户手动标为可靠，自动规则不选它们；
2. 不在 `ruled_out` 里；
3. 比可靠版新（可靠版本身不当候选）；
4. 这次更新没有新增 error 级 data_issues：它的 issues 里没有父版本（提交时的当前版）没有的 error 级行（按 table、code、date、kind 比）。父版本已删除时，它的任何 error 级行都算新增。data_issues 是累积的，error 级问题被核实的更正一直留在后来的版本里，所以按“新增”算：记录了更正的那个版本本身不当候选，下一个干净的更新可以；
5. 通过 `wq validate`：有它的校验记录（下一节），校验了 sha256 和取值，0 个错误。

**data_issues 的级别。** App 里级别只起这一个作用：error 级的问题决定候选能不能当、会不会作废。其余三级（suspicious、notice、none）只用来显示。

- wequant 有的种类，级别和异常类别照 `wequant.data.schema.ISSUE_KINDS`，一个不改。`wq-store` 里有同一张表（`issue_kinds::ISSUE_KINDS`：记在哪张表、是不是状态、异常类别、级别），tools 的测试核对两边逐项相同。`close_preclose_off`、`event_missing` 这类单只股票、单个格子的问题是 suspicious，只标记，不作废候选。
- 只有 App 的合并会记的种类，另列在 `issue_kinds::APP_ISSUE_KINDS`，和 wequant 的种类不重名。每种按意思最接近的 wequant 种类定级别和异常类别（类别决定 panel 排除异常日时这一格算不算，见“Panel 的行和列”）：

| 种类 | 级别 | 类别 | 理由 |
| --- | --- | --- | --- |
| `price_order` | error | price | 开高低收互相矛盾、原样保留，至少一个价格是错的，同 `own_price_order` |
| `price_differs`、`source_differs` | suspicious | price | 补数据时 BaoStock 的价格和已存的不一致，保留已存的值，不知道哪边对，同 `preclose_mismatch` |
| `volume_differs`、`amount_differs` | suspicious | volume | 补数据时 BaoStock 的成交量、成交额和已存的不一致，保留已存的值，不知道哪边对，同 `volume_mismatch` |
| `row_malformed`、`price_missing` | suspicious | gap | 行被丢掉，那天读成缺数据，同 `off_scale` |
| `outside_span` | suspicious | gap | 股票存续区间外有成交的行被丢掉，可能是区间本身不对 |
| `duplicate_row` | suspicious | gap | 同一天重复的行，内容不同时整天丢掉，同 `own_row_dropped` |
| `status_malformed` | suspicious | status | 状态行读不出被丢掉，那天的停牌和 ST 读成未知 |
| `index_row_malformed` | suspicious | gap | 指数日线的行被丢掉，那天读成缺数据，同 `off_scale` |
| `members_unusable` | suspicious | 无 | 成分名单没用上，成分区间可能过时 |
| `basic_malformed` | notice | 无 | 保留已存的值，什么都没算错 |
| `factor_unusable` | notice | adjustment | 保留已存的值，什么都没算错；如果因此漏了除权，`event_missing` 会另外记下 |
| `code_malformed` | none | 无 | 不是沪深股票的行（代码读不出，或是 B 股、基金），不碰任何股票的格子，同 `invalid_member_code` |
| `turn_malformed` | none | 无 | 换手率还不是回测会读的字段 |

wq-data 的测试保证合并能记的每一种都有级别；wq-store 的测试把这张表和 `issue_kinds::APP_ISSUE_KINDS` 逐项核对，改级别或类别要两边一起改。不认识的 kind 级别未知，按 error 级算（比如更新的 WeQuant 写的种类）。

**作废。** 候选出了下面任一情况，就记进 `ruled_out`，去掉候选标记，它不再有角色就被删除，然后马上按上面的规则重新选：

- 新增 error 级问题：候选等待的 7 天里，之后的更新新增了 error 级问题，而且问题的日期不晚于候选版本的最后一个交易日（`calendar.last`）。也就是比候选新的保留版本里，有候选的 issues 里没有的 error 级行，行的 `date` ≤ 候选的 `calendar.last`。判断的是“不晚于最后一个交易日”，不是“落在候选的日期范围内”：比候选第一天还早的日期也算；日期晚于候选最后一个交易日、只涉及之后新数据的问题不算。只看 error 级。每次推进角色都对当前保留的、比候选新的版本检查；提交时的那次推进保证每个新版本都被检查过。第 t 天的候选在第 t+1 天作废时，它还是上一版，留到下一次提交后才删除；
- 被回滚：用户回滚到比候选早的版本（上一版或可靠版，版本号小于候选）。回滚到候选本身或比候选新的版本，候选保留；
- 被标为有问题：`mark_bad(id)`。

**候选读不出来。** 推进角色要读候选的版本文件和 issues 文件，读不出来时分两种：

- 确定坏了：文件不在，内容不合格式，或者 issues 文件的哈希对不上。去掉候选标记，不记进 `ruled_out`，然后马上按上面的规则重新选；它不再有角色，由平常的清理删掉。
- 也许只是现在读不到：没有权限、正被别的程序占用、磁盘读错，或者格式号和这个 App 的不同（别的 WeQuant 写的）。所有角色都不动，下次推进再看。

**升级。** 候选从提交（版本的 `created_at`）起满 7 天（`MIN_AGE_DAYS`），而且没有被作废，就升为可靠版（`by: auto`）。原来的可靠版不再有角色就被删除。然后再选候选：当前版就是刚升级的版本（期间没有新提交）时，它已是可靠版，不当候选，等下一个版本。用户手动标记的可靠版在时，不升级（候选照常选、照常作废）。

**推进的时机。** 每次提交时（以新版本的 `created_at` 为当前时间），以及调用 `advance(目录, 现在)` 时：更新流程在 `record_check` 校验完新版本之后调一次（新版本这时才有校验记录，才能当候选），App 打开数据目录时调一次。所有操作都以参数传入当前时间（秒），测试用注入的时钟模拟每天一次的更新。

**用户操作**（都在写锁下改 `manifest.json`，再推进一次角色，再按新角色清理；返回写下的 manifest 和这次推进做了什么）：

| 操作 | 做什么 |
| --- | --- |
| `rollback(目录, Previous / Candidate / Reliable, 现在)` | 目标成为当前版，被回滚掉的版本成为上一版。目标比候选早就作废候选。不再有角色的版本被删除（有读者时等读者释放）。回滚到上一版可以撤销一次回滚。目标就是当前版时报错。 |
| `set_reliable(id, 现在)` | 用户把一个保留着的版本标为可靠。原来的可靠版失去角色、被删除；候选保留但暂停升级。标的正是候选时，它直接成为可靠版，不再是候选。 |
| `clear_reliable(现在)` | 取消可靠标记，也就是恢复自动：被取消的版本失去可靠角色；候选已满 7 天就立即升级。 |
| `mark_bad(id, 现在)` | 标为有问题：记进 `ruled_out`，以后不当候选、不升可靠。它是候选就立即作废；它是可靠版就失去可靠角色（用户的标记也一样，自动升级随即恢复），到下一次升级之前没有可靠版（见下）。只能标保留着的版本。 |

**没有可靠版的时候。** 第一次升级之前、可靠版被标为有问题之后到下一次升级之前、只有专家管线版本而用户没标过时，都没有可靠版：`manifest.json` 的 `marks` 里没有 `reliable`，`Manifest::reliable()` 返回 `None`，`rollback(Reliable)` 报错。读取端不拿别的版本（候选、上一版）顶替；界面据此显示“暂无可靠版本”。

用户不在时（每天一次更新、没有问题），可靠版的年龄从第一次升级（第 7 天）起一直在 7 到 14 天之间：候选满 7 天升级时，可靠版正好 7 天，下一个候选再过 7 天升级。候选作废会让可靠版超过 14 天（测试里候选在第 3 天作废时最多 17.5 天）。

### 校验记录

版本文件不可变，校验结果放在旁边的 `checks/<id>.json`：

```json
{"format": 1, "version": 7, "checked_at": "2026-12-12T20:00:00+00:00", "hashes": true, "values": true,
 "errors": 0, "warnings": 0, "first_errors": [], "checker": "wq-store 0.1.0"}
```

`record_check(目录, id, 选项)` 对一个保留着的版本做 `wq validate` 对每个版本做的检查（文件、文件头、取值、字段之间、表），持读者锁防止它被清理，再在写锁下写入记录，覆盖旧的。`first_errors` 最多 20 条。记录随版本删除；读不出的记录算没有校验。

### 清理

在写锁下进行（`wq_store::gc`，每次提交前后、改角色之后也做）。先把要删的文件全部列出来，再动手删；列名单时遇到下面任何一种情况就停止，一个文件都不删，写入也一样拒绝：

- `manifest.json`、`versions/`、`axis/`、`grid/`、`meta/`、`issues/`、`checks/`、`readers/`、`tmp/` 里有一个是链接（Windows 的目录联接也算）：链接后面可能是别的程序或别的数据目录的文件。这样的目录只能读。数据目录本身可以是链接。
- 有版本文件，却没有 `manifest.json`：分不出要保留哪些。应当先从备份恢复 `manifest.json`。首次建库恰好断在写完版本文件、还没写 `manifest.json` 的时候也是这样：接着建库就会补上。
- 有角色的版本（当前、上一、`marks` 里的每一个：候选、可靠，以及不认识的角色）或者正被读着的版本，版本文件读不出来：不知道它用哪些文件。只有这一种不影响提交：提交前后的清理都不做，照样写入新版本（当前版读不出来时仍然拒绝，新版本要接着它写）。等这个版本读得出来，或者不再保留，清理照常进行：上一版到下一次提交为止，可靠版到候选升级为止，确定坏了的候选在下一次提交时失去资格。用户自己标的可靠版会一直占着，直到用户取消标记。

`wq_store::gc` 还多查两条，遇到了也一个文件都不删，因为修复数据时可能还用得上：

- 保留的版本缺了数据文件，或者那个位置上是文件夹。
- `manifest.json` 和版本文件都没有，数据文件却在：看不出哪些还要用，应当先从备份恢复 `manifest.json` 和 `versions/`。

提交和改角色时做的清理不查这两条：否则一个坏了的旧版本会让更新一直做不成，中断过的首次建库也再建不成。第一个版本提交之前，提交前的清理不删数据文件，只删下面的第 3 种：可能是版本记录丢了，也可能是上次建库写好、这次还用得上的。

名单里有：

1. 没有角色、也没有读者的版本的 `versions/<id>.json`。有读者的保留，它的文件算作仍被引用。
2. `axis/`、`grid/`、`meta/`、`issues/` 里没有被引用的数据文件。
3. `tmp/` 里写到一半的临时文件。
4. 既不保留也没有读者的版本的 `checks/<id>.json`，以及已删版本的读者锁文件。

只删名字是写入方会写的样子的文件：数据文件的名字以内容的 sha256 结尾（见“目录布局”），版本、校验记录和读者锁是不带前导零的 `<id>`，临时文件是 `<进程号>-<序号>-<时间>.tmp`（导出工具写的是 `<进程号>-py-<随机数>.tmp`）。用户放进来的别的文件都留着，`validate` 会列出它们。

预览（`wq_store::removable`）和占用空间（`wq_store::usage`）用同一个函数列名单，不拿锁，也不写任何文件。所以更新正在进行时，它还没提交的文件也算在可清理的里面；真正清理要拿写锁，那时会重新列一遍。

按上面的顺序删，所以中途断电只会留下没有版本引用的文件，下次清理掉。系统不让删的（Windows 上被映射的文件）留到下次；版本文件删不掉时，它的数据文件也留着。`tools/app_export` 的写入方按同样的规则清理，只是有版本读不出来时它拒绝写入。

## 校验

`validate` 检查 manifest 各角色的版本（当前、上一、候选、可靠，重合的只查一次）：

- 文件：存在，大小与版本记录一致，sha256 一致（可关），文件名就是内容的 sha256；
- 文件头：魔数、格式版本、种类、数据类型、保留字节为 0、行列数和起始日与版本记录一致、长度与形状一致；表文件的列名、类型和偏移是规范排法；
- 版本：manifest、版本文件和 securities 的格式号对（不对就只报这一条，不再逐个报它的文件）；必需的文件和 17 个字段都在，字段类型对，每个字段的块正好是日历的各年，块宽不超过代码轴；`name` 和 `scope` 合乎“版本名”“数据范围”两节的要求，保留的版本之间不重名；
- manifest：`previous` 不等于 `current`；标记和 `ruled_out` 的 `at` 是时间；候选是 auto 定的、不是可靠版、不在 `ruled_out` 里；`last_id` 不小于保留的版本号；
- 轴：日历严格递增并与版本记录的首尾日一致；代码不重复、格式合法；各版本之间代码轴只追加；
- 取值：每个格子都在字段的取值范围内；本版本不持有的代码没有值；
- 字段之间：有行情的格子各价格、成交量、status、limit_state 一致，涨跌停价只在 limit_state 为 1 时有值；preclose_source 只在 preclose 有值时取 0 到 3，否则是 -1，推算的昨收是整分；
- 表：复权事件的列号在轴内、排序、因子有限且为正；成分区间代码合法、起止有序、排序；指数日线排序且都在交易日；securities 与代码轴对齐、日期合法；issues 每行是一条 data_issues 并且排序；
- 警告（不算错误）：没有版本引用的文件、`tmp/` 里的文件、这些文件夹里不是 WeQuant 写的文件、不再保留但仍有读者的版本、没裁剪的块、不认识的角色、`checks/` 里读不出或版本已不在的记录。

## 待定

- 保留 4 个版本比只留 1 个多占的磁盘见 P2 报告的实测表。
- 撤销 `mark_bad` 的操作还没有：用户标错了，只能等这个版本被删除。
- 体积实测见 P2 报告；计划的备选方案“每个块只存当年有行情的代码”在报告里给出对比数字，没有采用。
