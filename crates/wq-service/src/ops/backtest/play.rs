//! Playing a backtest on a version of the data, and the record of it.

use std::env::consts::{ARCH, OS};
use std::path::Path;
use std::sync::{Mutex, PoisonError};

use wq_core::account::AccountError;
use wq_core::analytics::metrics_json;
use wq_core::backtest::Backtest;
use wq_core::backtest::engine::Progress as Played;
use wq_core::backtest::play::several::{Brief, several};
use wq_core::backtest::play::{Ground, NotPlayed, Ready, Whole};
use wq_core::expr::{EvalError, GoOn, Value};
use wq_core::panel::PanelError;
use wq_core::record::parts;
use wq_core::strategy::{SelectError, SpecErrors, Way};
use wq_rules::RuleBook;
use wq_rules::book::{Basis, FeeSpan, FeeTable as Table};
use wq_rules::decimal::Fraction;
use wq_store::date::iso;
use wq_store::{Error, Store};

use super::{located_at, placed};
use crate::Context;
use crate::error::usage;
use crate::jobs::{Progress, interrupted};
use crate::models::{DaySource, ErrorBody, ErrorDetail, FeeBasis, FeeRule, FeeTable, Warning};
use crate::operations::Answer;
use crate::ops::data::{day_of, not_found, not_readable};
use crate::ops::decision::said;
use crate::ops::known_days::{following, published};
use crate::ops::runs::last;
use crate::ops::scopes::beyond_data;
use crate::ops::strategies::spec_details;
use crate::runs::{About, Made, NextOpen, Origin, Record, Whole as Detail};
use crate::types::{Loc, Param, Params};

const NO_RULE: &str = "这段日子里有股票的交易单位或者费率规则不知道，算不出成交：请把开始日期往后改";
const OVERFLOW: &str = "回测里的金额大到没法精确计算了：请减少初始资金，或者把回测的时间改短";

/// The part of a backtest's time its signals count for in its progress.
const SIGNALS: f64 = 0.4;
/// The least step of them that is reported.
const STEP: f64 = 0.01;

/// A backtest to play on an open version of home's data.
pub struct Play<'a> {
    pub home: &'a Path,
    pub store: &'a Store,
    pub backtest: &'a Backtest,
    /// Where the request has what a refusal finds at a place in the backtest.
    pub at: &'a dyn Fn(Vec<Loc>) -> Vec<Loc>,
}

impl Play<'_> {
    /// Plays it as the job of context: the run's record, which is not saved. Then is the job's stage once every day is
    /// played, as a large record takes seconds.
    pub fn record(&self, context: &Context, then: Option<&str>) -> Answer<Record> {
        last::let_go();
        let progress = &context.progress;
        let goes_on = signals(progress);
        let way = way(&goes_on);
        let mut heard = |at: Played| {
            let params = [
                ("day", iso(at.day).into()),
                ("done", at.done.into()),
                ("total", at.total.into()),
                ("equity", Param::Float(at.equity)),
            ];
            let params = params.map(|(name, value)| (name.to_string(), Some(value)));
            let done = SIGNALS + (1.0 - SIGNALS) * at.done as f64 / at.total as f64;
            progress.report("backtest", done, Params::from(params));
            if let Some(then) = then.filter(|_| at.done == at.total) {
                progress.report(then, 1.0, Params::new());
            }
            progress.check().is_ok()
        };
        let record = self.with(way, |ready| {
            let (ran, anchor) = (ready.decided_by(self.store.digest()), ready.ground.panel.dates()[0]);
            Ok(self.recorded(ran, anchor, ready.whole(&mut heard)?, context))
        })??;
        progress.check()?;
        Ok(record)
    }

    /// Plays backtests that differ from it in numbers of their strategies and execution, as the job of context: the
    /// run's days, and what each came to, or why it has no result, located in its own request. They are the last of
    /// total sets.
    pub fn several(
        &self,
        backtests: &[Backtest],
        total: usize,
        context: &Context,
    ) -> Answer<(Vec<i32>, Vec<Answer<Brief>>)> {
        last::let_go();
        let progress = &context.progress;
        let (after, _) = self.next_open()?;
        let far = Mutex::new(Far::of(backtests.len(), total));
        let goes_on = |done: f64| {
            let mut far = far.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some((_, share)) = far.evaluated(done) {
                progress.report("signals", share, Params::new());
            }
            drop(far);
            progress.check().is_ok()
        };
        goes_on(0.0);
        let heard = |at: usize, played: Played| {
            let mut far = far.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some((set, share)) = far.moves(at, played.done as f64 / played.total as f64) {
                let params = [("n", set), ("total", total)].map(|(name, n)| (name.to_string(), Some(n.into())));
                progress.report("sweep", share, Params::from(params));
            }
            drop(far);
            progress.check().is_ok()
        };
        let played = Ground::of(self.backtest, self.store, Some(after)).and_then(|ground| {
            let briefs = several(&ground, backtests, way(&goes_on), &heard)?;
            Ok((ground.days.dates().to_vec(), briefs))
        });
        let (days, briefs) = played.map_err(|why| self.refusal(why))?;
        progress.check()?;
        let alone = Play {
            at: &|loc| placed(loc, "strategy"),
            ..*self
        };
        let refused = |brief: Result<Brief, NotPlayed>| brief.map_err(|why| alone.refusal(why));
        Ok((days, briefs.into_iter().map(refused).collect()))
    }

    /// answer of the backtest, ready to be played.
    pub fn with<T>(&self, way: Way, answer: impl FnOnce(Ready) -> Result<T, NotPlayed>) -> Answer<T> {
        let (after, _) = self.next_open()?;
        let ready = Ready::of(self.backtest, self.store, Some(after), way);
        ready.and_then(answer).map_err(|why| self.refusal(why))
    }

    /// The first trading day after the data.
    fn next_open(&self) -> Answer<(i32, DaySource)> {
        let last = *self.store.calendar().last().expect("a version has a trading day");
        Ok(following(last, published(self.home)?.as_ref()))
    }

    fn refusal(&self, why: NotPlayed) -> ErrorBody {
        let at = |field: &str| (self.at)(vec![field.into()]);
        let beyond = |message: String, field: &str, hint: &str| {
            let detail = ErrorDetail::new("out_of_range", message, at(field));
            let hint = Some(hint.to_string());
            usage(vec![ErrorDetail { hint, ..detail }], true)
        };
        match why {
            NotPlayed::Cancelled => interrupted(),
            NotPlayed::Select(SelectError::Spec(error)) => {
                located_at(usage(spec_details(&SpecErrors::from(error), &[]), true), self.at)
            }
            NotPlayed::Select(SelectError::Eval(EvalError::Panel(error))) => match error {
                PanelError::NotInPanel { code, message } => not_found(code, message, at("end")),
                PanelError::Invalid(what) => not_readable(self.home, self.store, &Error::Invalid(what)),
                PanelError::Store(error) => not_readable(self.home, self.store, &error),
            },
            NotPlayed::Account(error @ AccountError::NoRule(_)) => beyond(error.to_string(), "start", NO_RULE),
            NotPlayed::Account(error @ AccountError::Overflow) => beyond(error.to_string(), "cash", OVERFLOW),
            why => unreachable!("a checked backtest on every stock of the data: {why}"),
        }
    }

    /// The record of what was found: ran decided it, anchor is the first day of the data it read.
    fn recorded(&self, ran: Value, anchor: i32, found: Whole, context: &Context) -> Answer<Record> {
        let (store, days) = (self.store, &found.frames.dates);
        let (start, end) = (days[0], days[days.len() - 1]);
        let (next, source) = self.next_open()?;
        let about = |id| About {
            id,
            anchor: day_of(anchor),
            start: day_of(start),
            end: day_of(end),
            next_open: Some(NextOpen {
                date: day_of(next),
                estimated: source == DaySource::Estimated,
            }),
            fees: Some(fees(start, end)),
            detail: Detail {
                rows: found.looked_at.rows,
                sha256: found.looked_at.sha256,
            },
        };
        let made = Made {
            from: Origin::App,
            code_version: env!("CARGO_PKG_VERSION").to_string(),
            created_at: (context.fresh.now)(),
            os: Some(OS.to_string()),
            arch: Some(ARCH.to_string()),
            store_version: store.id() as i64,
            store_version_name: Some(store.doc().name.clone()),
            warnings: beyond_data(&self.backtest.strategy, store, Some(start))
                .into_iter()
                .collect(),
            name: None,
        };
        let metrics = metrics_json(&found.metrics, &self.backtest.metrics);
        let warnings: Vec<Warning> = found.warnings.into_iter().map(said).collect();
        let tables = parts(&found.frames).expect("the tables of a run this program played");
        drop(found.frames);
        Ok(Record::new(ran, about, &made, metrics, &warnings, tables))
    }
}

/// Reports how far the signals are and says whether the job goes on; called from several threads, whose steps may come
/// out of order.
fn signals(progress: &Progress) -> impl Fn(f64) -> bool + Sync {
    let told = Mutex::new(-STEP);
    let goes_on = move |done: f64| {
        let mut told = told.lock().unwrap_or_else(PoisonError::into_inner);
        if done >= *told + STEP {
            *told = done;
            progress.report("signals", SIGNALS * done, Params::new());
        }
        drop(told);
        progress.check().is_ok()
    };
    goes_on(0.0);
    goes_on
}

fn way(go_on: GoOn<'_>) -> Way<'_> {
    Way {
        cache: None, // a run's values of every day would push out all that the screens keep
        go_on,
    }
}

/// How far some backtests are, several of which are played at a time, and perhaps before others are evaluated.
struct Far {
    /// The share of their signals that is evaluated.
    signals: f64,
    /// The share of its days that each has behind it.
    sets: Vec<f64>,
    total: usize,
    /// What was last told.
    told: (usize, f64),
}

impl Far {
    /// The others of total have ended.
    fn of(sets: usize, total: usize) -> Far {
        Far {
            signals: 0.0,
            sets: vec![0.0; sets],
            total,
            told: (0, -STEP),
        }
    }

    /// This share of the signals is evaluated: what moves says.
    fn evaluated(&mut self, share: f64) -> Option<(usize, f64)> {
        self.signals = share;
        self.news()
    }

    /// The backtest at a place has this share behind it: which set is played now, by how many have ended, and the share
    /// of all that is done, where that is news.
    fn moves(&mut self, at: usize, share: f64) -> Option<(usize, f64)> {
        self.sets[at] = share;
        self.news()
    }

    fn news(&mut self) -> Option<(usize, f64)> {
        let others = self.total - self.sets.len();
        let ended = others + self.sets.iter().filter(|share| **share >= 1.0).count();
        let now = (ended + 1).min(self.total);
        let played = (others as f64 + self.sets.iter().sum::<f64>()) / self.total as f64;
        let share = SIGNALS * self.signals + (1.0 - SIGNALS) * played;
        let news = now != self.told.0 || share >= self.told.1 + STEP;
        news.then(|| {
            self.told = (now, share);
            self.told
        })
    }
}

/// The stamp-tax and transfer-fee rules in force on some day from start to end.
fn fees(start: i32, end: i32) -> Vec<FeeRule> {
    let rule = |span: FeeSpan| {
        let (rule, stamp) = (span.rule, span.table == Table::StampTax);
        FeeRule {
            table: match stamp {
                true => FeeTable::StampTax,
                false => FeeTable::TransferFee,
            },
            id: rule.id.clone(),
            since: day_of(rule.since),
            until: span.until.map(day_of),
            exchanges: (!stamp).then(|| rule.exchanges.iter().map(|on| on.name().to_string()).collect()),
            buy_rate: rate(rule.buy),
            sell_rate: rate(rule.sell),
            basis: (!stamp).then_some(match rule.basis {
                Basis::Amount => FeeBasis::Amount,
                Basis::Par => FeeBasis::Par,
            }),
            note: rule.confirm.clone(),
        }
    };
    RuleBook::packaged()
        .fees_in_force(start, end)
        .into_iter()
        .map(rule)
        .collect()
}

fn rate(rate: Fraction) -> f64 {
    rate.num as f64 / rate.den as f64
}
