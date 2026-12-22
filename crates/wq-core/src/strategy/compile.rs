//! A strategy as the roots select evaluates (wequant/strategy/compile.py): the pool is the universe and the pool
//! items, and every cross-sectional operator in a condition, factor or formula ranks within it. A simple comparison
//! also names the side whose value a screen shows.

use crate::expr::vocab::CROSS_SECTIONAL;
use crate::expr::{Arg, Expr, ExprError, Input, Node, Value};
use crate::strategy::strategy::Strategy;

/// The set pool items as conditions, in the order index, boards, exclude_st, exclude_delisting, min_list_days; a fixed
/// list of stocks is part of the scope instead.
pub fn pool_items(strategy: &Strategy) -> Result<Vec<(&'static str, Expr)>, ExprError> {
    let pool = &strategy.pool;
    let not = |name: &str| Expr::op("NOT", vec![Input::Expr(Expr::field(name)?)]);
    let mut items = Vec::new();
    if let Some(index) = pool.index {
        items.push(("index", Expr::field(&format!("member@{index}"))?));
    }
    if let Some(boards) = &pool.boards {
        let mut fields = boards.iter().map(|board| Expr::field(&format!("board@{board}")));
        let first = fields.next().expect("a pool lists one board at least")?;
        let any = fields.try_fold(first, |any, board| {
            Expr::op("OR", vec![Input::Expr(any), Input::Expr(board?)])
        })?;
        items.push(("boards", any));
    }
    if pool.exclude_st {
        items.push(("exclude_st", not("st")?));
    }
    if pool.exclude_delisting {
        items.push(("exclude_delisting", not("delisting")?));
    }
    if let Some(days) = &pool.min_list_days {
        let listed = Input::Expr(Expr::field("list_days")?);
        items.push((
            "min_list_days",
            Expr::op("GE", vec![listed, Input::Value(days.value())])?,
        ));
    }
    Ok(items)
}

/// The universe, and the fixed list of stocks when the pool has one: the funnel's first level after the bars.
pub fn scope(strategy: &Strategy) -> Result<Expr, ExprError> {
    let universe = strategy.universe.expr.clone();
    let Some(stocks) = &strategy.pool.stocks else {
        return Ok(universe);
    };
    let codes: Vec<Value> = stocks.codes.iter().map(|code| Value::Str(code.clone())).collect();
    Expr::op("AND", vec![Input::Expr(universe), Input::Expr(Expr::codes(&codes)?)])
}

/// The scope and every pool item.
pub fn pool_expr(strategy: &Strategy) -> Result<Expr, ExprError> {
    let items = pool_items(strategy)?;
    items.into_iter().try_fold(scope(strategy)?, |pool, (_, item)| {
        Expr::op("AND", vec![Input::Expr(pool), Input::Expr(item)])
    })
}

/// expr with the ranked argument x of every cross-sectional operator, nested ones too, replaced by IF(pool, x, None);
/// expr itself when it has none.
pub fn wrap(expr: &Expr, pool: &Expr) -> Result<Expr, ExprError> {
    Ok(wrapped(expr, pool)?.unwrap_or_else(|| expr.clone()))
}

/// wrap's expression, None when it is expr itself (a tree as deep as MAX_DEPTH recurses that deep).
fn wrapped(expr: &Expr, pool: &Expr) -> Result<Option<Expr>, ExprError> {
    let Node::Op { name, args, .. } = expr.node() else {
        return Ok(None);
    };
    let mut changed = false;
    let mut inputs = Vec::with_capacity(args.len());
    for arg in args {
        inputs.push(match arg {
            Arg::Expr(a) => Input::Expr(match wrapped(a, pool)? {
                Some(w) => {
                    changed = true;
                    w
                }
                None => a.clone(),
            }),
            Arg::Float(x) => Input::Value(Value::Float(*x)),
            Arg::Int(n) => Input::Value(Value::Int(*n)),
            Arg::Empty => Input::Value(Value::Null),
        });
    }
    if CROSS_SECTIONAL.contains(name) {
        let ranked = std::mem::replace(&mut inputs[0], Input::Value(Value::Null));
        let within = vec![Input::Expr(pool.clone()), ranked, Input::Value(Value::Null)];
        inputs[0] = Input::Expr(Expr::op("IF", within)?);
    } else if !changed {
        return Ok(None);
    }
    Expr::op(name, inputs).map(Some)
}

/// The expressions a strategy evaluates, by name; the conditions, factors and formula ranking within the pool.
#[derive(Clone, Debug, PartialEq)]
pub struct Roots {
    /// The scope as "universe", then each pool item.
    pub family: Vec<(String, Expr)>,
    pub pool: Expr,
    /// Each enabled step's condition.
    pub conditions: Vec<(String, Expr)>,
    /// Each enabled factor.
    pub factors: Vec<(String, Expr)>,
    pub formula: Option<Expr>,
}

impl Roots {
    pub fn of(strategy: &Strategy) -> Result<Roots, ExprError> {
        let pool = pool_expr(strategy)?;
        let within = |name: &str, expr: &Expr| Ok((name.to_string(), wrap(expr, &pool)?));
        let mut family = vec![("universe".to_string(), scope(strategy)?)];
        family.extend(
            pool_items(strategy)?
                .into_iter()
                .map(|(name, item)| (name.to_string(), item)),
        );
        let steps = strategy.steps();
        let conditions = steps.iter().filter_map(|step| Some(within(step.name, step.expr?)));
        let factors = strategy.ranking().into_iter().map(|f| within(&f.name, &f.expr.expr));
        let formula = strategy.formula.as_ref().map(|formula| wrap(&formula.expr, &pool));
        Ok(Roots {
            family,
            conditions: conditions.collect::<Result<_, _>>()?,
            factors: factors.collect::<Result<_, _>>()?,
            formula: formula.transpose()?,
            pool,
        })
    }

    /// Every root by name, in Python's order (expressions): the family, "pool", conditions, factors, "formula".
    pub fn all(&self) -> Vec<(&str, &Expr)> {
        fn named(roots: &[(String, Expr)]) -> impl Iterator<Item = (&str, &Expr)> {
            roots.iter().map(|(name, expr)| (name.as_str(), expr))
        }
        let mut all: Vec<_> = named(&self.family).collect();
        all.push(("pool", &self.pool));
        all.extend(named(&self.conditions).chain(named(&self.factors)));
        all.extend(self.formula.iter().map(|formula| ("formula", formula)));
        all
    }
}

/// The node with this key is expr or one of its subexpressions.
pub fn contains(expr: &Expr, key: &str) -> bool {
    let Node::Op { args, .. } = expr.node() else {
        return expr.key() == key;
    };
    expr.key() == key || args.iter().any(|arg| matches!(arg, Arg::Expr(a) if contains(a, key)))
}

/// A simple comparison: its expression side against a constant, or between two constants.
#[derive(Clone, Debug, PartialEq)]
pub struct Comparison {
    pub side: Expr,
    /// gt, ge, lt, le, eq or between.
    pub op: &'static str,
    pub threshold: f64,
    /// The upper constant of between.
    pub threshold_hi: Option<f64>,
}

/// expr as a simple comparison, its constant on the right; None for any other shape.
pub fn comparison(expr: &Expr) -> Option<Comparison> {
    let Node::Op { name, args, .. } = expr.node() else {
        return None;
    };
    let (side, op, threshold, threshold_hi) = match (*name, args.as_slice()) {
        ("BETWEEN", [Arg::Expr(side), Arg::Float(a), Arg::Float(b)]) => {
            let (low, high) = if b < a { (b, a) } else { (a, b) };
            (side, "between", *low, Some(*high))
        }
        (_, [Arg::Expr(side), Arg::Float(constant)]) => (side, compared(name)?.0, *constant, None),
        (_, [Arg::Float(constant), Arg::Expr(side)]) => (side, compared(name)?.1, *constant, None),
        _ => return None,
    };
    Some(Comparison {
        side: side.clone(),
        op,
        threshold,
        threshold_hi,
    })
}

/// A comparison operator's name with its constant on the right, and with it moved there from the left.
fn compared(name: &str) -> Option<(&'static str, &'static str)> {
    match name {
        "GT" => Some(("gt", "lt")),
        "GE" => Some(("ge", "le")),
        "LT" => Some(("lt", "gt")),
        "LE" => Some(("le", "ge")),
        "EQ" => Some(("eq", "eq")),
        _ => None,
    }
}
