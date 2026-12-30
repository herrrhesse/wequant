//! Expressions over every stock of a panel, worked through a few stocks at a time: the market's whole history never
//! lies in memory, only the rows asked for. A ranking needs all stocks of a day, so rankings go in layers: what is
//! ranked, stock by stock; the ranks, day by day; then what reads them.

use std::collections::{BTreeSet, HashMap};
use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use rayon::prelude::*;
use wq_kernels::ndarray::{Array2, ArrayView2, ArrayViewMut2, Axis, ShapeBuilder};

use super::apply::{Operand, apply};
use super::cache::{Cache, panel_key};
use super::evaluate::{EvalError, evaluate_all};
use super::grid::Grid;
use super::tree::{Arg, Expr, Node};
use super::vocab::{CROSS_SECTIONAL, SAME_DAY};
use crate::panel::Panel;

/// Stocks worked through together: few enough that their history stays in a processor's cache (measured: 16 and more
/// are slower and take more memory).
const STOCKS: usize = 8;

/// Whether to go on; asked before each few stocks, with the part of the work that is done, from 0 to 1.
pub type GoOn<'a> = &'a (dyn Fn(f64) -> bool + Sync);

/// An expression, the panel's rows its values are kept on, and whether they are kept as verdicts.
#[derive(Clone, Copy, Debug)]
pub struct Ask<'e> {
    pub expr: &'e Expr,
    pub rows: &'e [usize],
    pub verdicts: bool,
}

/// An expression's values on the rows asked for, rows × the panel's stocks.
#[derive(Clone, Debug, PartialEq)]
pub enum Cells {
    /// NaN where there is none.
    Numbers(Array2<f64>),
    /// 1 passes, 0 fails, -1 no value.
    Verdicts(Array2<i8>),
}

/// The asks' values on panel, in their order; those cache holds are read from it, the others go into it. Stopped once
/// go_on says no.
pub fn evaluate_market(
    asks: &[Ask],
    panel: &Panel,
    cache: Option<&Cache>,
    go_on: GoOn,
) -> Result<Vec<Arc<Cells>>, EvalError> {
    let ident = cache.map(|_| panel_key(panel)).unwrap_or_default();
    let key = |ask: &Ask| format!("{ident} {:?} {} {}", ask.rows, ask.verdicts, ask.expr.key());
    let mut found: Vec<Option<Arc<Cells>>> = asks.iter().map(|ask| cache?.get(&key(ask))).collect();
    let first = first_alike(asks);
    let missing: Vec<usize> = (0..asks.len())
        .filter(|&k| first[k] == k && found[k].is_none())
        .collect();
    if !missing.is_empty() {
        let asked: Vec<Ask> = missing.iter().map(|&k| asks[k]).collect();
        let ranks = Rankings::of(&asked, panel, go_on)?;
        let last = ranks.pass(&asked, panel, &ranks.after(ranks.layers, go_on))?;
        for (k, cells) in missing.into_iter().zip(last) {
            let cells = Arc::new(cells);
            if let Some(cache) = cache {
                cache.put(&key(&asks[k]), Arc::clone(&cells));
            }
            found[k] = Some(cells);
        }
    }
    let of = |&k: &usize| Arc::clone(found[k].as_ref().expect("held or computed"));
    Ok(first.iter().map(of).collect())
}

/// The bytes that evaluating an ask takes on a panel of so many days and stocks: of its values and of each ranking it
/// reads, by what they are, as several asks that share one take it once.
pub fn needs(ask: &Ask, days: usize, stocks: usize) -> Vec<(String, usize)> {
    let (one, of_ask) = match ask.verdicts {
        true => ("verdicts", size_of::<i8>()),
        false => ("numbers", size_of::<f64>()),
    };
    let own = (
        format!("{one} {} {}", ask.rows.len(), ask.expr.key()),
        ask.rows.len() * stocks * of_ask,
    );
    let mut rankings = HashMap::new();
    collect(ask.expr, Some(ask.rows), &mut rankings);
    let ranked = rankings.into_iter().map(|(key, ranking)| {
        let rows = ranking.rows.map_or(days, |rows| rows.len());
        (key, rows * stocks * size_of::<f64>())
    });
    [own].into_iter().chain(ranked).collect()
}

/// For each ask the first one that asks the same: its values are computed and kept once.
fn first_alike(asks: &[Ask]) -> Vec<usize> {
    let mut seen: HashMap<(String, bool), Vec<usize>> = HashMap::new();
    let first = |(k, ask): (usize, &Ask)| {
        let alike = seen.entry((ask.expr.key(), ask.verdicts)).or_default();
        let known = alike.iter().copied().find(|&at| asks[at].rows == ask.rows);
        known.unwrap_or_else(|| {
            alike.push(k);
            k
        })
    };
    asks.iter().enumerate().map(first).collect()
}

/// Every ranking some expressions hold, computed among all stocks of a panel.
#[derive(Default)]
pub struct Rankings {
    by_key: HashMap<String, Ranks>,
    /// The most rankings that lie one inside the other: each takes a pass over the stocks, what reads them one more.
    layers: usize,
}

/// A ranking's values on some of the panel's rows, or on every row.
struct Ranks {
    days: usize,
    rows: Option<Vec<usize>>,
    values: Array2<f64>,
}

/// A ranking to compute: where its values are read (None: on every row, as a window over it reads other days), and how
/// many rankings lie one inside the other in it.
struct Ranking<'e> {
    op: &'static str,
    ranked: &'e Expr,
    rows: Option<BTreeSet<usize>>,
    layer: usize,
}

impl Rankings {
    pub fn of(asks: &[Ask], panel: &Panel, go_on: GoOn) -> Result<Rankings, EvalError> {
        let mut wanted = HashMap::new();
        let layers = asks.iter().map(|ask| collect(ask.expr, Some(ask.rows), &mut wanted));
        let layers = layers.max().unwrap_or(0);
        let days = panel.dates().len();
        let mut found = Rankings {
            layers,
            ..Rankings::default()
        };
        let every: Vec<usize> = (0..days).collect();
        for layer_done in 0..layers {
            let inside = wanted.iter().filter(|(_, r)| r.layer == layer_done + 1);
            let layer: Vec<(&String, &Ranking)> = inside.collect();
            let rows: Vec<Option<Vec<usize>>> = layer
                .iter()
                .map(|(_, r)| r.rows.as_ref().map(|rows| rows.iter().copied().collect()))
                .collect();
            let asks: Vec<Ask> = layer
                .iter()
                .zip(&rows)
                .map(|((_, ranking), rows)| Ask {
                    expr: ranking.ranked,
                    rows: rows.as_deref().unwrap_or(&every),
                    verdicts: false,
                })
                .collect();
            let values = found.pass(&asks, panel, &found.after(layer_done, go_on))?;
            let keys: Vec<(String, &'static str)> = layer.iter().map(|(key, r)| ((*key).clone(), r.op)).collect();
            for (((key, op), rows), cells) in keys.into_iter().zip(rows).zip(values) {
                let ranked = Operand::Grid(Grid::Computed(Arc::new(cells.numbers())));
                let values = apply(op, &[ranked])?;
                found.by_key.insert(key, Ranks { days, rows, values });
            }
        }
        Ok(found)
    }

    /// The rankings of some of the stocks, as evaluate_all takes them.
    pub fn seed(&self, cols: Range<usize>) -> HashMap<String, Grid<'static>> {
        let seeds = self.by_key.iter();
        seeds
            .map(|(key, ranks)| (key.clone(), ranks.of(cols.clone())))
            .collect()
    }

    /// go_on for one of the passes, after so many.
    fn after<'g>(&self, passes: usize, go_on: GoOn<'g>) -> impl Fn(f64) -> bool + Sync + use<'g> {
        let (before, all) = (passes as f64, (self.layers + 1) as f64);
        move |done| go_on((before + done) / all)
    }

    /// The asks' values, their rankings being these.
    fn pass(&self, asks: &[Ask], panel: &Panel, go_on: GoOn) -> Result<Vec<Cells>, EvalError> {
        let stocks = panel.codes().len();
        let exprs: Vec<(&str, &Expr)> = asks.iter().map(|ask| ("", ask.expr)).collect();
        let mut found: Vec<Cells> = asks.iter().map(|ask| Cells::empty(ask, stocks)).collect();
        let mut batches: Vec<Vec<Part>> = Vec::new();
        batches.resize_with(stocks.div_ceil(STOCKS), Vec::new);
        for cells in &mut found {
            for (batch, part) in batches.iter_mut().zip(cells.parts()) {
                batch.push(part);
            }
        }
        let (begun, all) = (AtomicUsize::new(0), batches.len() as f64);
        batches.into_par_iter().enumerate().try_for_each(|(k, parts)| {
            if !go_on(begun.fetch_add(1, Ordering::Relaxed) as f64 / all) {
                return Err(EvalError::Stopped);
            }
            let cols = k * STOCKS..stocks.min((k + 1) * STOCKS);
            let few = panel.stocks(&cols.clone().collect::<Vec<_>>())?;
            let grids = evaluate_all(&exprs, &few, &self.seed(cols))?;
            for ((ask, part), (_, grid)) in asks.iter().zip(parts).zip(&grids) {
                part.keep(ask.rows, grid.view());
            }
            Ok(())
        })?;
        Ok(found)
    }
}

impl Ranks {
    /// Some stocks' values on every row, NaN where nothing reads them.
    fn of(&self, cols: Range<usize>) -> Grid<'static> {
        let mut grid = Array2::from_elem((self.days, cols.len()).f(), f64::NAN);
        for (k, values) in self.values.rows().into_iter().enumerate() {
            let row = self.rows.as_ref().map_or(k, |rows| rows[k]);
            for (at, col) in cols.clone().enumerate() {
                grid[[row, at]] = values[col];
            }
        }
        Grid::Computed(Arc::new(grid))
    }
}

/// Adds the rankings in expr to found, its values being read on rows, on every row for None; how many lie one inside
/// the other.
fn collect<'e>(expr: &'e Expr, rows: Option<&[usize]>, found: &mut HashMap<String, Ranking<'e>>) -> usize {
    let Node::Op { name, args, .. } = expr.node() else {
        return 0;
    };
    let (ranks, same_day) = (CROSS_SECTIONAL.contains(name), SAME_DAY.contains(name));
    let read = rows.filter(|_| ranks || same_day);
    let mut inside = 0;
    for arg in args {
        if let Arg::Expr(child) = arg {
            inside = inside.max(collect(child, read, found));
        }
    }
    let Some(Arg::Expr(ranked)) = args.first().filter(|_| ranks) else {
        return inside;
    };
    let ranking = found.entry(expr.key()).or_insert_with(|| Ranking {
        op: name,
        ranked,
        rows: Some(BTreeSet::new()),
        layer: inside + 1,
    });
    match (&mut ranking.rows, rows) {
        (Some(known), Some(rows)) => known.extend(rows),
        (known, _) => *known = None,
    }
    inside + 1
}

/// Some stocks' columns of Cells.
enum Part<'a> {
    Numbers(ArrayViewMut2<'a, f64>),
    Verdicts(ArrayViewMut2<'a, i8>),
}

impl Cells {
    fn empty(ask: &Ask, stocks: usize) -> Cells {
        let shape = (ask.rows.len(), stocks);
        if ask.verdicts {
            Cells::Verdicts(Array2::from_elem(shape, -1))
        } else {
            Cells::Numbers(Array2::from_elem(shape, f64::NAN))
        }
    }

    fn parts(&mut self) -> Vec<Part<'_>> {
        match self {
            Cells::Numbers(cells) => cells.axis_chunks_iter_mut(Axis(1), STOCKS).map(Part::Numbers).collect(),
            Cells::Verdicts(cells) => cells
                .axis_chunks_iter_mut(Axis(1), STOCKS)
                .map(Part::Verdicts)
                .collect(),
        }
    }

    /// Their bytes in memory.
    pub fn nbytes(&self) -> usize {
        match self {
            Cells::Numbers(cells) => size_of_val(cells.as_slice_memory_order().unwrap_or_default()),
            Cells::Verdicts(cells) => cells.len(),
        }
    }

    /// The values of an ask for verdicts, where they are.
    pub fn as_verdicts(&self) -> &Array2<i8> {
        match self {
            Cells::Verdicts(cells) => cells,
            Cells::Numbers(_) => panic!("asked for as numbers"),
        }
    }

    /// The values of an ask for numbers, where they are.
    pub fn as_numbers(&self) -> &Array2<f64> {
        match self {
            Cells::Numbers(cells) => cells,
            Cells::Verdicts(_) => panic!("asked for as verdicts"),
        }
    }

    /// The values of an ask for numbers.
    pub fn numbers(self) -> Array2<f64> {
        match self {
            Cells::Numbers(cells) => cells,
            Cells::Verdicts(_) => panic!("asked for as verdicts"),
        }
    }

    /// The values of an ask for verdicts.
    pub fn verdicts(self) -> Array2<i8> {
        match self {
            Cells::Verdicts(cells) => cells,
            Cells::Numbers(_) => panic!("asked for as numbers"),
        }
    }
}

impl Part<'_> {
    /// The rows of some stocks' grid.
    fn keep(self, rows: &[usize], grid: ArrayView2<f64>) {
        fn fill<T>(mut cells: ArrayViewMut2<T>, rows: &[usize], grid: ArrayView2<f64>, cell: fn(f64) -> T) {
            for (mut kept, &row) in cells.rows_mut().into_iter().zip(rows) {
                for (kept, &value) in kept.iter_mut().zip(grid.row(row)) {
                    *kept = cell(value);
                }
            }
        }
        match self {
            Part::Numbers(cells) => fill(cells, rows, grid, |v| v),
            Part::Verdicts(cells) => fill(cells, rows, grid, verdict),
        }
    }
}

/// A condition's value as a verdict.
fn verdict(value: f64) -> i8 {
    if value.is_nan() { -1 } else { i8::from(value == 1.0) }
}
