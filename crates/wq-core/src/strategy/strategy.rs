//! What a rebalance strategy holds and when (wequant/strategy/strategy.py): expressions and parameters, checked when
//! read, with one canonical form.

use std::sync::LazyLock;

use wq_store::pytext::repr_str;

use crate::canonical::{canonical, digest};
use crate::expr::vocab::INDEXES;
use crate::expr::{Expr, ExprError, Input, Value, fields};
use crate::strategy::checks::{at_least, boards, choice, codes, condition, count, label, name, number_where};
use crate::strategy::compile::{pool_expr, wrap};
use crate::strategy::errors::{FormError, Key, SpecError, SpecErrors};
use crate::strategy::form::{
    Date, Described, Fields, Int, Read, Sourced, float, identity, option, parse_form, read_bool, read_date, read_expr,
    read_float, read_int, read_list, read_option, read_str, text,
};
use crate::strategy::market::MarketCondition;

/// The highest number a strategy has here (Strategy::version). Bump when a strategy may hold something new, or with
/// STRATEGY_MEANING.
pub const STRATEGY_VERSION: i64 = 4;
/// The number of a strategy with nothing newer, whose meaning is the same since. Bump to STRATEGY_VERSION when a
/// field's meaning, a default, the calendar or how a cross-section is picked changes: every run is outdated then.
pub const STRATEGY_MEANING: i64 = 2;
pub const MODES: &[&str] = &["all", "any"];
pub const PREFERS: &[&str] = &["high", "low"];
pub const PERIODS: &[&str] = &["day", "week", "month"];
pub const WEIGHTINGS: &[&str] = &["equal", "score", "formula"];
/// Sold when no longer chosen at a rebalance, or only by the sell rules.
pub const SELL_MODES: &[&str] = &["rebalance", "rules"];

/// The default universe: every code the rule book can trade, NOT exchange@BJ.
pub static SH_SZ: LazyLock<Expr> = LazyLock::new(|| {
    let bj = Expr::field("exchange@BJ").expect("exchange@BJ is a field");
    Expr::op("NOT", vec![Input::Expr(bj)]).expect("NOT of a condition is a condition")
});

/// A named bool expression a stock must pass at the decision day's close; a disabled one is kept but not applied.
#[derive(Clone, Debug, PartialEq)]
pub struct Condition {
    pub name: String,
    pub expr: Sourced,
    pub enabled: bool,
}

/// Named conditions of which all ("all") or any ("any") must pass; disabled conditions are left out.
#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub name: String,
    pub conditions: Vec<Condition>,
    pub mode: &'static str,
    pub enabled: bool,
}

/// A filter: a condition or a group.
#[derive(Clone, Debug, PartialEq)]
pub enum Filter {
    Condition(Condition),
    Group(Group),
}

/// A ranking factor: its percentile among the scored stocks, the highest value best unless prefer is "low".
#[derive(Clone, Debug, PartialEq)]
pub struct Factor {
    pub name: String,
    pub expr: Sourced,
    pub prefer: &'static str,
    pub weight: f64,
    pub enabled: bool,
}

/// A fixed list of stocks (round 3), copied from a stock pool when the strategy is saved: the codes in order, and
/// the pool they came from (shown only).
#[derive(Clone, Debug, PartialEq)]
pub struct Stocks {
    pub codes: Vec<String>,
    pub pool_id: Option<String>,
    pub pool_name: Option<String>,
}

/// The items the pool adds to the universe, each a pass on the decision day; the defaults add none.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pool {
    /// One of INDEXES: a member of that index.
    pub index: Option<&'static str>,
    /// Some of POOL_BOARDS, in that order: on one of them.
    pub boards: Option<Vec<String>>,
    pub exclude_st: bool,
    /// Not in its delisting period (S2.10a).
    pub exclude_delisting: bool,
    /// Listed at least this many trading days, the day itself included.
    pub min_list_days: Option<Int>,
    /// On this fixed list; never together with index.
    pub stocks: Option<Stocks>,
}

/// When holdings are sold (S4.2): at rebalances when no longer chosen, or only by the rules.
#[derive(Clone, Debug, PartialEq)]
pub struct Sell {
    pub mode: &'static str,
    /// In (0, 1): the back-adjusted close at or below cost × (1 - x).
    pub stop_loss: Option<f64>,
    /// Positive: the back-adjusted close at or above cost × (1 + x).
    pub take_profit: Option<f64>,
    /// In (0, 1): the back-adjusted close at or below its highest since bought × (1 - x).
    pub trailing_stop: Option<f64>,
    /// At least 1: held this many trading days, the first fill's day counted as 1.
    pub max_hold_days: Option<Int>,
    pub sell_when: Option<Condition>,
    pub keep_when: Option<Condition>,
    /// keep_when holds against the stop rules too.
    pub keep_over_stops: bool,
    /// At least 1: a rebalance does not sell a holding held fewer trading days.
    pub min_hold_days: Option<Int>,
    /// A stock sold is not bought again for this many trading days after the sale's day.
    pub cooldown_days: Int,
}

impl Default for Sell {
    fn default() -> Sell {
        Sell {
            mode: "rebalance",
            stop_loss: None,
            take_profit: None,
            trailing_stop: None,
            max_hold_days: None,
            sell_when: None,
            keep_when: None,
            keep_over_stops: false,
            min_hold_days: None,
            cooldown_days: Int::Small(0),
        }
    }
}

impl Sell {
    /// A rule that sells is on: a stop, a take profit, a trailing stop, a holding period or an enabled formula.
    pub fn exits(&self) -> bool {
        self.stop_loss.is_some()
            || self.take_profit.is_some()
            || self.trailing_stop.is_some()
            || self.max_hold_days.is_some()
            || self.sell_when.as_ref().is_some_and(|c| c.enabled)
    }
}

/// A funnel step: a condition, or a group, which has no expression and combines its members by mode. Chain steps
/// narrow the funnel; a group's members do not.
#[derive(Clone, Debug, PartialEq)]
pub struct Step<'a> {
    pub name: &'a str,
    pub expr: Option<&'a Expr>,
    pub members: Vec<&'a str>,
    pub mode: &'static str,
    pub chain: bool,
}

impl<'a> Step<'a> {
    fn condition(condition: &'a Condition, chain: bool) -> Step<'a> {
        Step {
            name: &condition.name,
            expr: Some(&condition.expr.expr),
            members: Vec::new(),
            mode: "all",
            chain,
        }
    }
}

/// Who may be held, how they rank, how many, how often and at what weights.
#[derive(Clone, Debug, PartialEq)]
pub struct Strategy {
    pub universe: Sourced,
    /// Every enabled one must pass, in this order.
    pub filters: Vec<Filter>,
    pub factors: Vec<Factor>,
    /// None: every scored stock is a target.
    pub top_n: Option<Int>,
    /// Next-ranked stocks that stand in for new targets getting no shares.
    pub backups: Int,
    pub period: &'static str,
    /// Every k-th trading day, week end or month end.
    pub every: Int,
    pub weighting: &'static str,
    /// Given exactly when weighting is "formula".
    pub formula: Option<Sourced>,
    /// None: a held target is never resized; b: resized when |value - goal| > b × goal.
    pub band: Option<f64>,
    /// A trading day the expressions count from; None: the panel's first day.
    pub anchor: Option<Date>,
    /// Above top_n: a held stock stays a target while ranked this high; None: while in top_n.
    pub hold_rank: Option<Int>,
    /// In (0, 1): no target weighs more, the excess going to the others; None: no cap.
    pub max_weight: Option<f64>,
    pub pool: Pool,
    pub sell: Sell,
    /// None: it buys whatever the market does.
    pub market: Option<MarketCondition>,
}

impl Default for Strategy {
    fn default() -> Strategy {
        Strategy {
            universe: Sourced::plain(SH_SZ.clone()),
            filters: Vec::new(),
            factors: Vec::new(),
            top_n: None,
            backups: Int::Small(0),
            period: "week",
            every: Int::Small(1),
            weighting: "equal",
            formula: None,
            band: None,
            anchor: None,
            hold_rank: None,
            max_weight: None,
            pool: Pool::default(),
            sell: Sell::default(),
            market: None,
        }
    }
}

impl Strategy {
    /// The strategy a form describes: SpecErrors of every field error, else of every rule across fields broken.
    pub fn from_form(form: &Value) -> Result<Strategy, FormError> {
        parse_form(form).map_err(|raised| raised.into_form_error())
    }

    /// The enabled filter steps in funnel order: a condition, or a group's enabled conditions then the group.
    pub fn steps(&self) -> Vec<Step<'_>> {
        let mut steps = Vec::new();
        for item in &self.filters {
            match item {
                Filter::Condition(c) if c.enabled => steps.push(Step::condition(c, true)),
                Filter::Group(g) if g.enabled => {
                    let enabled: Vec<&Condition> = g.conditions.iter().filter(|c| c.enabled).collect();
                    if enabled.is_empty() {
                        continue;
                    }
                    steps.extend(enabled.iter().map(|c| Step::condition(c, false)));
                    steps.push(Step {
                        name: &g.name,
                        expr: None,
                        members: enabled.iter().map(|c| c.name.as_str()).collect(),
                        mode: g.mode,
                        chain: true,
                    });
                }
                _ => {}
            }
        }
        steps
    }

    /// The enabled factors, in order.
    pub fn ranking(&self) -> Vec<&Factor> {
        self.factors.iter().filter(|f| f.enabled).collect()
    }

    /// Its canonical form: plain JSON with defaults left out.
    pub fn form(&self) -> Value {
        let filters = || Value::List(self.filters.iter().map(Filter::form).collect());
        let factors = || Value::List(self.factors.iter().map(Factor::form).collect());
        Fields::default()
            .unless(self.universe.expr == *SH_SZ, "universe", || self.universe.form())
            .unless(self.filters.is_empty(), "filters", filters)
            .unless(self.factors.is_empty(), "factors", factors)
            .unless(self.top_n.is_none(), "top_n", || {
                option(self.top_n.as_ref().map(Int::value))
            })
            .unless(self.backups == 0, "backups", || self.backups.value())
            .unless(self.period == "week", "period", || text(self.period))
            .unless(self.every == 1, "every", || self.every.value())
            .unless(self.weighting == "equal", "weighting", || text(self.weighting))
            .unless(self.formula.is_none(), "formula", || {
                option(self.formula.as_ref().map(Sourced::form))
            })
            .unless(self.band.is_none(), "band", || option(self.band.map(float)))
            .unless(self.anchor.is_none(), "anchor", || {
                option(self.anchor.map(|d| text(&d.iso())))
            })
            .unless(self.hold_rank.is_none(), "hold_rank", || {
                option(self.hold_rank.as_ref().map(Int::value))
            })
            .unless(self.max_weight.is_none(), "max_weight", || {
                option(self.max_weight.map(float))
            })
            .unless(self.pool == Pool::default(), "pool", || self.pool.form())
            .unless(self.sell == Sell::default(), "sell", || self.sell.form())
            .unless(self.market.is_none(), "market", || {
                option(self.market.as_ref().map(MarketCondition::form))
            })
            .done()
    }

    /// The lowest STRATEGY_VERSION of a program that reads this strategy: its number where it is saved and in its runs.
    pub fn version(&self) -> i64 {
        let reads = |field: &str| self.written().any(|written| fields(&written.expr).contains(field));
        match self.market {
            Some(_) => 4,
            None if reads("turn") => 3,
            None => STRATEGY_MEANING,
        }
    }

    /// Its market condition, unless it is disabled.
    pub fn market(&self) -> Option<&MarketCondition> {
        self.market.as_ref().filter(|market| market.enabled)
    }

    /// It marks what it holds to be sold the next day: by a sell rule, or as the market condition is not met.
    pub fn marks(&self) -> bool {
        self.sell != Sell::default() || self.market().is_some_and(MarketCondition::sells)
    }

    /// Every expression in it, the disabled ones too.
    fn written(&self) -> impl Iterator<Item = &Sourced> {
        let filters = self.filters.iter().flat_map(|item| match item {
            Filter::Condition(condition) => std::slice::from_ref(condition),
            Filter::Group(group) => &group.conditions,
        });
        let sells = [&self.sell.sell_when, &self.sell.keep_when].into_iter().flatten();
        let conditions = filters.chain(sells).map(|condition| &condition.expr);
        let factors = self.factors.iter().map(|factor| &factor.expr);
        [&self.universe]
            .into_iter()
            .chain(&self.formula)
            .chain(conditions)
            .chain(factors)
    }

    /// canonical(self.form).
    pub fn key(&self) -> String {
        canonical(&self.form())
    }

    /// digest(identity(form)): what saved versions and runs are matched by; a formula's tree counts, not its text
    /// (S4.1).
    pub fn hash(&self) -> String {
        digest(&identity(&self.form()))
    }

    /// The rules across fields that are broken.
    fn check(&self) -> Vec<SpecError> {
        let mut errors = self.duplicates();
        errors.extend(self.selection());
        errors.extend(self.scope());
        errors.extend(self.compiled());
        errors
    }

    /// Each condition, group and factor name with its location, in the form's order.
    fn names(&self) -> Vec<(&str, Vec<Key>)> {
        let mut names = Vec::new();
        for (i, item) in self.filters.iter().enumerate() {
            let at = |rest: &[Key]| [&[Key::from("filters"), Key::Index(i)][..], rest].concat();
            match item {
                Filter::Condition(c) => names.push((c.name.as_str(), at(&["name".into()]))),
                Filter::Group(g) => {
                    names.push((g.name.as_str(), at(&["name".into()])));
                    for (k, member) in g.conditions.iter().enumerate() {
                        let loc = at(&["conditions".into(), Key::Index(k), "name".into()]);
                        names.push((member.name.as_str(), loc));
                    }
                }
            }
        }
        for (i, factor) in self.factors.iter().enumerate() {
            names.push((
                factor.name.as_str(),
                vec!["factors".into(), Key::Index(i), "name".into()],
            ));
        }
        for (field, formula) in [("sell_when", &self.sell.sell_when), ("keep_when", &self.sell.keep_when)] {
            if let Some(formula) = formula {
                names.push((formula.name.as_str(), vec!["sell".into(), field.into(), "name".into()]));
            }
        }
        names
    }

    /// Each expression about stocks in use, with its location: enabled conditions, factors and formula. The compiler
    /// wraps them in the pool.
    pub(super) fn formulas(&self) -> Vec<(&Sourced, Vec<Key>)> {
        let mut found = Vec::new();
        for (i, item) in self.filters.iter().enumerate() {
            match item {
                Filter::Condition(c) if c.enabled => {
                    found.push((&c.expr, vec!["filters".into(), Key::Index(i), "expr".into()]));
                }
                Filter::Group(g) if g.enabled => {
                    for (k, member) in g.conditions.iter().enumerate().filter(|(_, m)| m.enabled) {
                        let loc = vec![
                            "filters".into(),
                            Key::Index(i),
                            "conditions".into(),
                            Key::Index(k),
                            "expr".into(),
                        ];
                        found.push((&member.expr, loc));
                    }
                }
                _ => {}
            }
        }
        for (i, factor) in self.factors.iter().enumerate().filter(|(_, f)| f.enabled) {
            found.push((&factor.expr, vec!["factors".into(), Key::Index(i), "expr".into()]));
        }
        if let Some(formula) = &self.formula {
            found.push((formula, vec!["formula".into()]));
        }
        for (field, formula) in [("sell_when", &self.sell.sell_when), ("keep_when", &self.sell.keep_when)] {
            if let Some(formula) = formula.as_ref().filter(|f| f.enabled) {
                found.push((&formula.expr, vec!["sell".into(), field.into(), "expr".into()]));
            }
        }
        found
    }

    fn duplicates(&self) -> Vec<SpecError> {
        let mut seen = std::collections::HashSet::new();
        let mut errors = Vec::new();
        for (name, loc) in self.names() {
            if !seen.insert(name) {
                let message = format!("{} names more than one condition, group or factor", repr_str(name));
                errors.push(SpecError::new("duplicate_name", loc, message));
            }
        }
        errors
    }

    /// How top_n, backups, weighting, formula and hold_rank depend on each other and on the factors.
    fn selection(&self) -> Vec<SpecError> {
        let ranked = self.factors.iter().any(|f| f.enabled);
        let rules = self.sell.mode == "rules";
        let mut errors = Vec::new();
        let mut requires = |loc: &[&str], message: &str| {
            errors.push(SpecError::new(
                "requires",
                loc.iter().map(|k| Key::from(*k)).collect(),
                message,
            ));
        };
        if self.top_n.is_some() && !ranked {
            requires(&["top_n"], "an int top_n needs an enabled factor");
        }
        if self.backups != 0 && self.top_n.is_none() {
            requires(&["backups"], "backups need an int top_n");
        }
        if self.weighting == "score" && !ranked {
            requires(&["weighting"], "score weighting needs an enabled factor");
        }
        if (self.weighting == "formula") != self.formula.is_some() {
            requires(&["formula"], "a formula is given exactly when weighting is 'formula'");
        }
        if rules && self.top_n.is_none() {
            requires(
                &["sell", "mode"],
                "selling by the rules needs an int top_n: the slots to fill",
            );
        }
        if rules && !self.sell.exits() {
            requires(&["sell", "mode"], "selling by the rules needs a rule that sells");
        }
        if rules && self.hold_rank.is_some() {
            requires(
                &["hold_rank"],
                "hold_rank needs sell mode 'rebalance': the rules decide the sales",
            );
        }
        match (&self.hold_rank, &self.top_n) {
            (Some(_), None) => requires(&["hold_rank"], "hold_rank needs an int top_n"),
            (Some(rank), Some(top_n)) if rank <= top_n => {
                let message = format!("{rank} is not above top_n {top_n}");
                errors.push(SpecError::at("out_of_range", "hold_rank", message));
            }
            _ => {}
        }
        errors
    }

    /// An index and a fixed list of stocks are two scopes: one at most.
    fn scope(&self) -> Vec<SpecError> {
        if self.pool.index.is_some() && self.pool.stocks.is_some() {
            let loc = vec!["pool".into(), "stocks".into()];
            return vec![SpecError::new(
                "requires",
                loc,
                "give at most one of pool index and pool stocks",
            )];
        }
        Vec::new()
    }

    /// too_large where the pool, copied into each cross-sectional operator, makes an expression exceed MAX_NODES.
    fn compiled(&self) -> Vec<SpecError> {
        let refused = |error: ExprError, loc: Vec<Key>| SpecError::new(error.code, loc, error.message);
        let pool = match pool_expr(self) {
            Ok(pool) => pool,
            Err(error) => return vec![refused(error, vec!["pool".into()])],
        };
        let wrapped = self
            .formulas()
            .into_iter()
            .map(|(formula, loc)| (wrap(&formula.expr, &pool), loc));
        wrapped
            .filter_map(|(result, loc)| result.err().map(|error| refused(error, loc)))
            .collect()
    }
}

impl Filter {
    pub fn name(&self) -> &str {
        match self {
            Filter::Condition(c) => &c.name,
            Filter::Group(g) => &g.name,
        }
    }

    pub fn enabled(&self) -> bool {
        match self {
            Filter::Condition(c) => c.enabled,
            Filter::Group(g) => g.enabled,
        }
    }

    pub fn form(&self) -> Value {
        match self {
            Filter::Condition(c) => c.form(),
            Filter::Group(g) => g.form(),
        }
    }

    /// A condition or a group, read as the one whose fields leave fewer of the form's keys unknown (Condition when
    /// as many).
    fn read(value: &Value) -> Read<Filter> {
        let Value::Dict(pairs) = value else {
            let message = format!("{} is none of ['Condition', 'Group']", value.repr());
            return Err(SpecError::here("wrong_type", message).into());
        };
        let unknown = |fields: &[(&str, bool)]| {
            pairs
                .iter()
                .filter(|(k, _)| !fields.iter().any(|(f, _)| f == k))
                .count()
        };
        if unknown(Group::FIELDS) < unknown(Condition::FIELDS) {
            parse_form(value).map(Filter::Group)
        } else {
            parse_form(value).map(Filter::Condition)
        }
    }
}

impl Condition {
    pub fn form(&self) -> Value {
        Fields::default()
            .put("name", text(&self.name))
            .put("expr", self.expr.form())
            .unless(self.enabled, "enabled", || Value::Bool(self.enabled))
            .done()
    }
}

impl Group {
    pub fn form(&self) -> Value {
        Fields::default()
            .put("name", text(&self.name))
            .put(
                "conditions",
                Value::List(self.conditions.iter().map(Condition::form).collect()),
            )
            .unless(self.mode == "all", "mode", || text(self.mode))
            .unless(self.enabled, "enabled", || Value::Bool(self.enabled))
            .done()
    }
}

impl Factor {
    pub fn form(&self) -> Value {
        #[allow(clippy::float_cmp)] // the default is exactly 1.0
        let weight = self.weight == 1.0;
        Fields::default()
            .put("name", text(&self.name))
            .put("expr", self.expr.form())
            .unless(self.prefer == "high", "prefer", || text(self.prefer))
            .unless(weight, "weight", || float(self.weight))
            .unless(self.enabled, "enabled", || Value::Bool(self.enabled))
            .done()
    }
}

impl Stocks {
    pub fn form(&self) -> Value {
        Fields::default()
            .put("codes", Value::List(self.codes.iter().map(|c| text(c)).collect()))
            .unless(self.pool_id.is_none(), "pool_id", || {
                option(self.pool_id.as_deref().map(text))
            })
            .unless(self.pool_name.is_none(), "pool_name", || {
                option(self.pool_name.as_deref().map(text))
            })
            .done()
    }
}

impl Pool {
    pub fn form(&self) -> Value {
        let boards = |b: &Vec<String>| Value::List(b.iter().map(|b| text(b)).collect());
        Fields::default()
            .unless(self.index.is_none(), "index", || option(self.index.map(text)))
            .unless(self.boards.is_none(), "boards", || {
                option(self.boards.as_ref().map(boards))
            })
            .unless(!self.exclude_st, "exclude_st", || Value::Bool(self.exclude_st))
            .unless(!self.exclude_delisting, "exclude_delisting", || {
                Value::Bool(self.exclude_delisting)
            })
            .unless(self.min_list_days.is_none(), "min_list_days", || {
                option(self.min_list_days.as_ref().map(Int::value))
            })
            .unless(self.stocks.is_none(), "stocks", || {
                option(self.stocks.as_ref().map(Stocks::form))
            })
            .done()
    }
}

impl Sell {
    pub fn form(&self) -> Value {
        let int = |n: &Option<Int>| option(n.as_ref().map(Int::value));
        let rule = |c: &Option<Condition>| option(c.as_ref().map(Condition::form));
        Fields::default()
            .unless(self.mode == "rebalance", "mode", || text(self.mode))
            .unless(self.stop_loss.is_none(), "stop_loss", || {
                option(self.stop_loss.map(float))
            })
            .unless(self.take_profit.is_none(), "take_profit", || {
                option(self.take_profit.map(float))
            })
            .unless(self.trailing_stop.is_none(), "trailing_stop", || {
                option(self.trailing_stop.map(float))
            })
            .unless(self.max_hold_days.is_none(), "max_hold_days", || {
                int(&self.max_hold_days)
            })
            .unless(self.sell_when.is_none(), "sell_when", || rule(&self.sell_when))
            .unless(self.keep_when.is_none(), "keep_when", || rule(&self.keep_when))
            .unless(!self.keep_over_stops, "keep_over_stops", || {
                Value::Bool(self.keep_over_stops)
            })
            .unless(self.min_hold_days.is_none(), "min_hold_days", || {
                int(&self.min_hold_days)
            })
            .unless(self.cooldown_days == 0, "cooldown_days", || self.cooldown_days.value())
            .done()
    }
}

#[derive(Default)]
pub(crate) struct ConditionForm {
    name: Option<String>,
    expr: Option<Sourced>,
    enabled: Option<bool>,
}

impl Described for Condition {
    const NAME: &'static str = "Condition";
    const FIELDS: &'static [(&'static str, bool)] = &[("name", true), ("expr", true), ("enabled", false)];
    type Partial = ConditionForm;

    fn read(p: &mut ConditionForm, field: &str, value: &Value) -> Read<()> {
        match field {
            "name" => p.name = Some(name(read_str(value)?)?),
            "expr" => p.expr = Some(condition(read_expr(value)?)?),
            _ => p.enabled = Some(read_bool(value)?),
        }
        Ok(())
    }

    fn build(p: ConditionForm) -> Read<Condition> {
        Ok(Condition {
            name: p.name.expect("a required field"),
            expr: p.expr.expect("a required field"),
            enabled: p.enabled.unwrap_or(true),
        })
    }
}

#[derive(Default)]
pub(crate) struct GroupForm {
    name: Option<String>,
    conditions: Option<Vec<Condition>>,
    mode: Option<&'static str>,
    enabled: Option<bool>,
}

impl Described for Group {
    const NAME: &'static str = "Group";
    const FIELDS: &'static [(&'static str, bool)] = &[
        ("name", true),
        ("conditions", true),
        ("mode", false),
        ("enabled", false),
    ];
    type Partial = GroupForm;

    fn read(p: &mut GroupForm, field: &str, value: &Value) -> Read<()> {
        match field {
            "name" => p.name = Some(name(read_str(value)?)?),
            "conditions" => p.conditions = Some(at_least(1, "conditions", read_list(value, parse_form)?)?),
            "mode" => p.mode = Some(choice(MODES, &read_str(value)?)?),
            _ => p.enabled = Some(read_bool(value)?),
        }
        Ok(())
    }

    fn build(p: GroupForm) -> Read<Group> {
        Ok(Group {
            name: p.name.expect("a required field"),
            conditions: p.conditions.expect("a required field"),
            mode: p.mode.unwrap_or("all"),
            enabled: p.enabled.unwrap_or(true),
        })
    }
}

#[derive(Default)]
pub(crate) struct FactorForm {
    name: Option<String>,
    expr: Option<Sourced>,
    prefer: Option<&'static str>,
    weight: Option<f64>,
    enabled: Option<bool>,
}

impl Described for Factor {
    const NAME: &'static str = "Factor";
    const FIELDS: &'static [(&'static str, bool)] = &[
        ("name", true),
        ("expr", true),
        ("prefer", false),
        ("weight", false),
        ("enabled", false),
    ];
    type Partial = FactorForm;

    fn read(p: &mut FactorForm, field: &str, value: &Value) -> Read<()> {
        match field {
            "name" => p.name = Some(name(read_str(value)?)?),
            "expr" => p.expr = Some(read_expr(value)?),
            "prefer" => p.prefer = Some(choice(PREFERS, &read_str(value)?)?),
            "weight" => p.weight = Some(number_where(read_float(value)?, |x| x > 0.0, "positive")?),
            _ => p.enabled = Some(read_bool(value)?),
        }
        Ok(())
    }

    fn build(p: FactorForm) -> Read<Factor> {
        Ok(Factor {
            name: p.name.expect("a required field"),
            expr: p.expr.expect("a required field"),
            prefer: p.prefer.unwrap_or("high"),
            weight: p.weight.unwrap_or(1.0),
            enabled: p.enabled.unwrap_or(true),
        })
    }
}

#[derive(Default)]
pub(crate) struct StocksForm {
    codes: Option<Vec<String>>,
    pool_id: Option<String>,
    pool_name: Option<String>,
}

impl Described for Stocks {
    const NAME: &'static str = "Stocks";
    const FIELDS: &'static [(&'static str, bool)] = &[("codes", true), ("pool_id", false), ("pool_name", false)];
    type Partial = StocksForm;

    fn read(p: &mut StocksForm, field: &str, value: &Value) -> Read<()> {
        let label = |value: &Value| read_option(value, |v| label(read_str(v)?));
        match field {
            "codes" => p.codes = Some(codes(read_list(value, read_str)?)?),
            "pool_id" => p.pool_id = label(value)?,
            _ => p.pool_name = label(value)?,
        }
        Ok(())
    }

    fn build(p: StocksForm) -> Read<Stocks> {
        Ok(Stocks {
            codes: p.codes.expect("a required field"),
            pool_id: p.pool_id,
            pool_name: p.pool_name,
        })
    }
}

impl Described for Pool {
    const NAME: &'static str = "Pool";
    const FIELDS: &'static [(&'static str, bool)] = &[
        ("index", false),
        ("boards", false),
        ("exclude_st", false),
        ("exclude_delisting", false),
        ("min_list_days", false),
        ("stocks", false),
    ];
    type Partial = Pool;

    fn read(p: &mut Pool, field: &str, value: &Value) -> Read<()> {
        match field {
            "index" => p.index = read_option(value, |v| choice(INDEXES, &read_str(v)?))?,
            "boards" => p.boards = read_option(value, |v| boards(read_list(v, read_str)?))?,
            "exclude_st" => p.exclude_st = read_bool(value)?,
            "exclude_delisting" => p.exclude_delisting = read_bool(value)?,
            "min_list_days" => p.min_list_days = read_option(value, |v| count(2, read_int(v)?))?,
            _ => p.stocks = read_option(value, parse_form)?,
        }
        Ok(())
    }

    fn build(p: Pool) -> Read<Pool> {
        Ok(p)
    }
}

impl Described for Sell {
    const NAME: &'static str = "Sell";
    const FIELDS: &'static [(&'static str, bool)] = &[
        ("mode", false),
        ("stop_loss", false),
        ("take_profit", false),
        ("trailing_stop", false),
        ("max_hold_days", false),
        ("sell_when", false),
        ("keep_when", false),
        ("keep_over_stops", false),
        ("min_hold_days", false),
        ("cooldown_days", false),
    ];
    type Partial = Sell;

    fn read(p: &mut Sell, field: &str, value: &Value) -> Read<()> {
        let between =
            |v: &Value| number_where(read_float(v)?, |x| 0.0 < x && x < 1.0, "between 0 and 1, both excluded");
        let days = |v: &Value| count(1, read_int(v)?);
        match field {
            "mode" => p.mode = choice(SELL_MODES, &read_str(value)?)?,
            "stop_loss" => p.stop_loss = read_option(value, between)?,
            "take_profit" => {
                p.take_profit = read_option(value, |v| number_where(read_float(v)?, |x| x > 0.0, "positive"))?;
            }
            "trailing_stop" => p.trailing_stop = read_option(value, between)?,
            "max_hold_days" => p.max_hold_days = read_option(value, days)?,
            "sell_when" => p.sell_when = read_option(value, parse_form)?,
            "keep_when" => p.keep_when = read_option(value, parse_form)?,
            "keep_over_stops" => p.keep_over_stops = read_bool(value)?,
            "min_hold_days" => p.min_hold_days = read_option(value, days)?,
            _ => p.cooldown_days = count(0, read_int(value)?)?,
        }
        Ok(())
    }

    fn build(p: Sell) -> Read<Sell> {
        Ok(p)
    }
}

impl Described for Strategy {
    const NAME: &'static str = "Strategy";
    const FIELDS: &'static [(&'static str, bool)] = &[
        ("universe", false),
        ("filters", false),
        ("factors", false),
        ("top_n", false),
        ("backups", false),
        ("period", false),
        ("every", false),
        ("weighting", false),
        ("formula", false),
        ("band", false),
        ("anchor", false),
        ("hold_rank", false),
        ("max_weight", false),
        ("pool", false),
        ("sell", false),
        ("market", false),
    ];
    type Partial = Strategy;

    fn read(s: &mut Strategy, field: &str, value: &Value) -> Read<()> {
        let rank = |v: &Value| count(1, read_int(v)?);
        match field {
            "universe" => s.universe = condition(read_expr(value)?)?,
            "filters" => s.filters = read_list(value, Filter::read)?,
            "factors" => s.factors = read_list(value, parse_form)?,
            "top_n" => s.top_n = read_option(value, rank)?,
            "backups" => s.backups = count(0, read_int(value)?)?,
            "period" => s.period = choice(PERIODS, &read_str(value)?)?,
            "every" => s.every = count(1, read_int(value)?)?,
            "weighting" => s.weighting = choice(WEIGHTINGS, &read_str(value)?)?,
            "formula" => s.formula = read_option(value, read_expr)?,
            "band" => s.band = read_option(value, |v| number_where(read_float(v)?, |x| x >= 0.0, "at least 0"))?,
            "anchor" => s.anchor = read_option(value, read_date)?,
            "hold_rank" => s.hold_rank = read_option(value, rank)?,
            "max_weight" => {
                let share =
                    |v: &Value| number_where(read_float(v)?, |x| 0.0 < x && x < 1.0, "between 0 and 1, both excluded");
                s.max_weight = read_option(value, share)?;
            }
            "pool" => s.pool = parse_form(value)?,
            "sell" => s.sell = parse_form(value)?,
            _ => s.market = read_option(value, parse_form)?,
        }
        Ok(())
    }

    fn build(strategy: Strategy) -> Read<Strategy> {
        let errors = strategy.check();
        if errors.is_empty() {
            return Ok(strategy);
        }
        Err(SpecErrors { errors, complete: true }.into())
    }
}
