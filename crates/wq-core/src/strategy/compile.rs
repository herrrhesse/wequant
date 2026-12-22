//! A strategy as the roots select evaluates (wequant/strategy/compile.py): the pool is the universe and the pool
//! items, and every cross-sectional operator in a condition, factor or formula ranks within it.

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
