# 策略代码（JSON）

<!-- 由 `wequant strategy code-reference --markdown` 生成，不要手改 -->

代码模式里，整个策略就是一段 JSON：下面的字段都可以不写，不写就是默认值（必填的除外）。保存前 `wequant strategy code-check` 会逐层检查，并指出每个问题在第几行第几列。

## 表达式的写法

表达式（条件、因子、权重公式、股票全集、卖出和不卖公式）有三种写法。推荐写公式对象 {"text": "CLOSE > MA(CLOSE, 20)", "period": "day"}：text 是通达信写法的公式，多行时换行写成 \n；period 是公式读日线、周线还是月线（day、week、month），不写就是日线。也可以只写一个字段名，例如 "close"，表示这个数值本身：字符串只能是字段名，公式要用 {"text": …}，写成 "CLOSE / REF(CLOSE, 20)" 这样的字符串会被当成一个不存在的字段；或者写表达式树 ["GT", "close", ["MA", "close", 20]]，这是 wequant 内部的写法，一般不用手写。公式能用的函数和字段见公式说明（formula vocab）。

## 字段

| 位置 | 名称 | 类型 | 必填 | 默认 | 取值 | 说明 | 示例 |
| --- | --- | --- | --- | --- | --- | --- | --- |
| `universe` | 股票全集 | 表达式 |  | `["NOT", "exchange@BJ"]` |  | 最外层的范围：一个条件，成立的股票才参与；不写就是沪深两市的全部股票（不含北交所） | `"universe": {"text": "NOT EXCHANGE('BJ')"}` |
| `filters` | 筛选条件 | 列表 |  | `[]` |  | 一项一项往下筛的条件和条件组，股票要全部通过；按写的顺序组成漏斗 | `"filters": [{"name": "站上均线", "expr": {"text": "CLOSE > MA(CLOSE, 20)"}}]` |
| `filters[]` | 条件或条件组 | 对象 |  |  |  | 一个条件写 name 和 expr；一个条件组写 name 和 conditions | `{"name": "量价", "mode": "any", "conditions": [{"name": "放量", "expr": {"text": "VOL > 2 * MA(VOL, 5)"}}]}` |
| `filters[].name` | 名字 | 文字 | 是 |  | 至少 1 个字符 | 条件或条件组的名字，显示在漏斗和判断链里；整份策略里不能重名 | `"name": "站上均线"` |
| `filters[].expr` | 条件 | 表达式 | 是 |  |  | 这个条件的公式，结果要是成立或不成立，例如 CLOSE > MA(CLOSE, 20) | `"expr": {"text": "CLOSE > MA(CLOSE, 20)"}` |
| `filters[].enabled` | 启用 | true 或 false |  | `true` |  | false 时这一项保留在策略里，但不起作用 | `"enabled": false` |
| `filters[].conditions` | 组里的条件 | 列表 | 是 |  | 至少 1 项 | 条件组里的条件，至少一个；按 mode 组合 | `"conditions": [{"name": "放量", "expr": {"text": "VOL > 2 * MA(VOL, 5)"}}]` |
| `filters[].mode` | 组合方式 | 文字 |  | `"all"` | `all`（全部满足）、`any`（任一满足） | all：组里的条件全部成立；any：任一成立就算通过 | `"mode": "any"` |
| `filters[].conditions[]` | 组里的一个条件 | 对象 |  |  |  | 写 name 和 expr，可以加 enabled | `{"name": "放量", "expr": {"text": "VOL > 2 * MA(VOL, 5)"}}` |
| `filters[].conditions[].name` | 名字 | 文字 | 是 |  | 至少 1 个字符 | 组里这个条件的名字；整份策略里不能重名 | `"name": "放量"` |
| `filters[].conditions[].expr` | 条件 | 表达式 | 是 |  |  | 组里这个条件的公式，结果要是成立或不成立 | `"expr": {"text": "VOL > 2 * MA(VOL, 5)"}` |
| `filters[].conditions[].enabled` | 启用 | true 或 false |  | `true` |  | false 时这个条件保留，但不参与组合 | `"enabled": false` |
| `factors` | 打分因子 | 列表 |  | `[]` |  | 给通过筛选的股票排名用的数值；多个因子按权重合成总分 | `"factors": [{"name": "20 日涨幅", "expr": {"text": "C / REF(C, 20) - 1"}}]` |
| `factors[]` | 一个因子 | 对象 |  |  |  | 写 name 和 expr，可以加 prefer、weight 和 enabled | `{"name": "20 日涨幅", "expr": {"text": "C / REF(C, 20) - 1"}, "prefer": "high"}` |
| `factors[].name` | 名字 | 文字 | 是 |  | 至少 1 个字符 | 因子的名字；整份策略里不能重名 | `"name": "20 日涨幅"` |
| `factors[].expr` | 因子公式 | 表达式 | 是 |  |  | 算出一个数值，例如 20 日涨幅 C / REF(C, 20) - 1 | `"expr": {"text": "C / REF(C, 20) - 1"}` |
| `factors[].prefer` | 方向 | 文字 |  | `"high"` | `high`（越大越好）、`low`（越小越好） | high：数值越大排名越前；low：越小越前 | `"prefer": "low"` |
| `factors[].weight` | 权重 | 数字 |  | `1.0` | 大于 0 | 这个因子在总分里的相对权重，各个启用的因子按权重比例合成 | `"weight": 2` |
| `factors[].enabled` | 启用 | true 或 false |  | `true` |  | false 时这个因子保留，但不参与排名 | `"enabled": false` |
| `top_n` | 持有只数 | 整数 |  | `null` | 至少 1 | 按排名买前几只；不写就是通过筛选的全部股票，这时不需要因子 | `"top_n": 10` |
| `backups` | 备选只数 | 整数 |  | `0` | 至少 0 | 排在持有只数后面的几只，前面的买不进（停牌、涨停）时顶上；要先设持有只数 | `"backups": 3` |
| `period` | 调仓周期 | 文字 |  | `"week"` | `day`（每天）、`week`（每周）、`month`（每月） | 多久调一次仓：每天、每周最后一个交易日或每月最后一个交易日 | `"period": "month"` |
| `every` | 调仓间隔 | 整数 |  | `1` | 至少 1 | 每隔几个周期调一次，1 就是每个周期都调 | `"every": 2` |
| `weighting` | 加权方式 | 文字 |  | `"equal"` | `equal`（等权）、`score`（按总分加权）、`formula`（按公式） | equal：等权；score：按总分加权；formula：按权重公式 | `"weighting": "score"` |
| `formula` | 权重公式 | 表达式 |  | `null` |  | 只在 weighting 为 formula 时写：算出每只股票的权重数值，按比例分配 | `"formula": {"text": "MA(AMOUNT, 20)"}` |
| `band` | 偏离阈值 | 数字 |  | `null` | 至少 0 | 已持有的股票，权重偏离目标超过这个比例才调整，例如 0.2 是偏离 20%；不写就是不调整 | `"band": 0.2` |
| `anchor` | 调仓锚点日 | 日期 |  | `null` |  | 公式从这一天开始算（年-月-日）；不写就是数据的第一天 | `"anchor": "2024-01-02"` |
| `hold_rank` | 持有缓冲 | 整数 |  | `null` | 至少 1 | 已持有的股票排名在这个名次以内就继续持有，要大于持有只数，减少来回换手 | `"hold_rank": 15` |
| `max_weight` | 单股上限 | 数字 |  | `null` | 大于 0、小于 1 | 一只股票最多占多少仓位，例如 0.1 是 10%；超出的部分分给其他股票 | `"max_weight": 0.1` |
| `pool` | 股票池 | 对象 |  | `{}` |  | 在股票全集上再加的范围：指数成分、板块、剔除 ST 等 | `"pool": {"index": "000300.SH", "exclude_st": true}` |
| `pool.index` | 指数成分 | 文字 |  | `null` | `000300.SH`（沪深300）、`000905.SH`（中证500）、`000906.SH`（中证800）、`000852.SH`（中证1000）、`000985.SH`（中证全指） | 只留这个指数在决策日的成分股；不写就是不限 | `"index": "000905.SH"` |
| `pool.boards` | 板块 | 列表 |  | `null` | `main`（主板）、`chinext`（创业板）、`star`（科创板） | 只留这些板块的股票：main 主板、chinext 创业板、star 科创板；不写就是不限 | `"boards": ["main", "chinext"]` |
| `pool.exclude_st` | 剔除 ST | true 或 false |  | `false` |  | true 时，决策日是 ST 的股票不参与 | `"exclude_st": true` |
| `pool.exclude_delisting` | 剔除退市整理期 | true 或 false |  | `false` |  | true 时，退市前最后一段交易日（简称里带“退”）的股票不参与 | `"exclude_delisting": true` |
| `pool.min_list_days` | 剔除次新股 | 整数 |  | `null` | 至少 2 | 上市不足这么多个交易日的股票不参与，至少 2 | `"min_list_days": 120` |
| `pool.stocks` | 自定义名单 | 对象 |  | `null` |  | 只在这份固定名单里选，和指数二选一 | `"stocks": {"codes": ["600000.SH", "000001.SZ"]}` |
| `pool.stocks.codes` | 代码 | 列表 | 是 |  | 至少 1 项 | 股票代码，6 位数字加交易所，例如 600000.SH | `"codes": ["600000.SH", "000001.SZ"]` |
| `pool.stocks.pool_id` | 来自的股票池 | 文字 |  | `null` |  | 名单从哪个股票池复制来的，只用来显示 | `"pool_id": "p-1a2b3c4d"` |
| `pool.stocks.pool_name` | 股票池名字 | 文字 |  | `null` |  | 复制时那个股票池的名字，只用来显示 | `"pool_name": "自选"` |
| `sell` | 卖出规则 | 对象 |  | `{}` |  | 什么时候卖：不写就是调仓时不再入选就卖 | `"sell": {"stop_loss": 0.08}` |
| `sell.mode` | 卖出方式 | 文字 |  | `"rebalance"` | `rebalance`（调仓时不再入选就卖）、`rules`（入选只决定买入） | rebalance：调仓时不再入选就卖；rules：入选只决定买入，持仓只按卖出规则卖 | `"mode": "rules"` |
| `sell.stop_loss` | 止损 | 数字 |  | `null` | 大于 0、小于 1 | 收盘价比持仓成本跌了这个比例就卖，例如 0.08 是跌 8% | `"stop_loss": 0.08` |
| `sell.take_profit` | 止盈 | 数字 |  | `null` | 大于 0 | 收盘价比持仓成本涨了这个比例就卖，例如 0.2 是涨 20% | `"take_profit": 0.2` |
| `sell.trailing_stop` | 移动止损 | 数字 |  | `null` | 大于 0、小于 1 | 收盘价比买入以来的最高收盘回落这个比例就卖，例如 0.1 是回落 10% | `"trailing_stop": 0.1` |
| `sell.max_hold_days` | 持满卖出 | 整数 |  | `null` | 至少 1 | 持有满这么多个交易日就卖，买入那天算第 1 天 | `"max_hold_days": 20` |
| `sell.sell_when` | 卖出公式 | 对象 |  | `null` |  | 这个条件成立就卖，可以是周线公式 | `"sell_when": {"name": "跌破均线", "expr": {"text": "CLOSE < MA(CLOSE, 10)"}}` |
| `sell.sell_when.name` | 名字 | 文字 | 是 |  | 至少 1 个字符 | 卖出公式的名字，也是这笔卖出的原因 | `"name": "跌破均线"` |
| `sell.sell_when.expr` | 条件 | 表达式 | 是 |  |  | 卖出公式，结果要是成立或不成立 | `"expr": {"text": "CLOSE < MA(CLOSE, 10)"}` |
| `sell.sell_when.enabled` | 启用 | true 或 false |  | `true` |  | false 时卖出公式保留，但不起作用 | `"enabled": false` |
| `sell.keep_when` | 不卖公式 | 对象 |  | `null` |  | 这个条件成立时不卖：挡住卖出公式和调仓卖出 | `"keep_when": {"name": "还在涨", "expr": {"text": "CLOSE > REF(CLOSE, 1)"}}` |
| `sell.keep_when.name` | 名字 | 文字 | 是 |  | 至少 1 个字符 | 不卖公式的名字 | `"name": "还在涨"` |
| `sell.keep_when.expr` | 条件 | 表达式 | 是 |  |  | 不卖公式，结果要是成立或不成立 | `"expr": {"text": "CLOSE > REF(CLOSE, 1)"}` |
| `sell.keep_when.enabled` | 启用 | true 或 false |  | `true` |  | false 时不卖公式保留，但不起作用 | `"enabled": false` |
| `sell.keep_over_stops` | 也挡止损 | true 或 false |  | `false` |  | true 时不卖公式也挡住止损、止盈、移动止损和持满卖出 | `"keep_over_stops": true` |
| `sell.min_hold_days` | 最短持有 | 整数 |  | `null` | 至少 1 | 持有不满这么多个交易日时调仓不卖；止损等规则照常 | `"min_hold_days": 5` |
| `sell.cooldown_days` | 冷却期 | 整数 |  | `0` | 至少 0 | 卖出后这么多个交易日内不再买回，0 就是不冷却 | `"cooldown_days": 10` |
| `<formula>.text` | 公式文字 | 文字 | 是 |  | 最多 20000 个字符 | 通达信写法的公式，多行时换行写成 \n | `"text": "N:=20;\nXG: CLOSE > MA(CLOSE, N);"` |
| `<formula>.period` | 公式周期 | 文字 |  | `"day"` | `day`（日线）、`week`（周线）、`month`（月线） | day、week 或 month：公式里的数据按日线、周线还是月线读，不写就是日线 | `"period": "week"` |
| `<formula>.tree` | 编译结果 | 对象 |  | `null` |  | 保存后带回的编译结果；写了也不用，按 text 重新编译 | `"tree": null` |

## 示例：周线 KDJ 形态，按规则卖出

每周最后一个交易日，选出周线 KDJ 形态成立的股票，按 20 日涨幅买前 10 只；买进后只按规则卖：周线 J 下穿 K、跌 8% 止损。KDJ 公式原样贴进来，它定义了变量 C，检查会提醒一句：之后 C 指这个变量，不再是收盘价，这里本来就是这个意思。

```json
{
  "filters": [
    {
      "name": "周线 KDJ 形态",
      "expr": {
        "text": "N:=9;M1:=3;M2:=3;\nRSV:=(CLOSE-LLV(LOW,N))/(HHV(HIGH,N)-LLV(LOW,N))*100;\nK:=SMA(RSV,M1,1);\nD:=SMA(K,M2,1);\nJ:=3*K-2*D;\n{本周 J>K>D}\nA:= J>K AND K>D;\n{上周（前1根周K线）}\nJ1:=REF(J,1);\nK1:=REF(K,1);\nD1:=REF(D,1);\n{两两相对差值≤10%，分母>0防除零}\nCOND_JK:= ABS(J1-K1)/MAX(J1,K1)<=0.10 AND MAX(J1,K1)>0;\nCOND_KD:= ABS(K1-D1)/MAX(K1,D1)<=0.10 AND MAX(K1,D1)>0;\nCOND_JD:= ABS(J1-D1)/MAX(J1,D1)<=0.10 AND MAX(J1,D1)>0;\nB:= COND_JK AND COND_KD AND COND_JD;\n{上上周（前2根周K线）J>K>D}\nC:= REF(J,2)>REF(K,2) AND REF(K,2)>REF(D,2);\nXG: A AND B AND C;",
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
        "text": "N:=9; M1:=3; M2:=3;\nRSV:=(CLOSE-LLV(LOW,N))/(HHV(HIGH,N)-LLV(LOW,N))*100;\nK:=SMA(RSV,M1,1);\nD:=SMA(K,M2,1);\nJ:=3*K-2*D;\nXG: CROSS(K,J);",
        "period": "week"
      }
    }
  }
}
```

## 示例：沪深 300 多因子动量

每月月末在沪深 300 成分股里，按 60 日涨幅（权重 2）和 20 日波动（越小越好）打分，等权买前 10 只，单股不超过 15%。

```json
{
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
}
```

## 示例：量价任一满足

每周调仓：股价站上 20 日均线，并且放量或突破 60 日新高任一成立；按 5 日平均成交额排名买前 8 只，按总分加权。

```json
{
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
}
```

## 示例：按成交额加权，带止损

每周调仓，买 20 日涨幅前 20 只，按 20 日平均成交额分配权重；已持有的偏离目标 20% 以上才调整，跌 10% 止损。

```json
{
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
}
```

## 策略文件

策略文件就是普通的 JSON 文件（扩展名 .json，UTF-8）。一个策略时，文件内容就是策略对象本身，和代码窗口里的文字一样，导入后的名字取文件名。多个策略时写成一个数组，每一项是策略对象本身（名字是“文件名 #序号”），或者是一个包装对象：{"name": 名字, "strategy": 策略对象, "mode": "form" 或 "code", "note": 说明, "history": [{"note": …, "strategy": …}]}，其中 mode、note、history 都可以不写，mode 不写就是 code，history 从旧到新排，不含当前版本。导入时先列出文件里的每个策略和它的检查结果，再选导入哪些；选中的有一个有错，就一个都不保存。一个文件最多 2 MB、500 个策略。以前导出的 .wqstrategy 文件照样能导入。

### 一个策略

文件内容就是策略对象本身，可以直接拖进代码窗口，也可以发给 agent 改。

```json
{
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
}
```

### 多个策略

第一项是策略对象本身；第二项是包装对象，带名字、模式、说明和一个历史版本。

```json
[
  {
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
  },
  {
    "name": "按成交额加权",
    "mode": "code",
    "note": "持有改成 20 只",
    "strategy": {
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
    },
    "history": [
      {
        "note": "第一版",
        "strategy": {
          "factors": [
            {
              "name": "20 日涨幅",
              "expr": {
                "text": "C / REF(C, 20) - 1"
              }
            }
          ],
          "top_n": 5,
          "weighting": "formula",
          "formula": {
            "text": "MA(AMOUNT, 20)"
          },
          "band": 0.2,
          "sell": {
            "stop_loss": 0.1
          }
        }
      }
    ]
  }
]
```
