//! A strategy's cross-section from its evaluated roots (wequant/strategy/section.py): who passes, how they score and
//! how they rank.

use wq_kernels::cs_pct;
use wq_kernels::ndarray::parallel::prelude::*;
use wq_kernels::ndarray::{Array2, ArrayView2, Axis, Slice, Zip};

use crate::strategy::strategy::Strategy;

/// Arrays by name, in the strategy's order.
pub type Named<T> = Vec<(String, Array2<T>)>;

/// A strategy's roots on its decision rows. Every array is (R, N) over the rows and the panel's columns.
#[derive(Clone, Debug)]
pub struct Evaluated {
    /// The panel's rows, in time order.
    pub rows: Vec<usize>,
    /// Of "universe", each pool item and each enabled condition: 1 passes, 0 fails, -1 no value.
    pub verdicts: Named<i8>,
    /// Each enabled factor's value, in factor order.
    pub factors: Named<f64>,
    /// The weight formula's value, for weighting "formula".
    pub formula: Option<Array2<f64>>,
    /// The value side of each simple-comparison condition, when select keeps it.
    pub values: Named<f64>,
    /// The code is in its listed span on the decision row (descriptive).
    pub listed: Array2<bool>,
    /// A bar on the decision row.
    pub traded: Array2<bool>,
}

/// A strategy's cross-section on its decision rows; every array is (R, N) as in Evaluated.
#[derive(Clone, Debug)]
pub struct Section {
    pub rows: Vec<usize>,
    /// Verdicts as in Evaluated: "universe", each pool item, then each enabled step, a group after its members.
    pub steps: Named<i8>,
    pub factors: Named<f64>,
    pub formula: Option<Array2<f64>>,
    pub values: Named<f64>,
    pub listed: Array2<bool>,
    pub traded: Array2<bool>,
    /// The universe, every pool item and every chain step pass.
    pub eligible: Array2<bool>,
    /// Eligible, traded, every factor finite, a finite positive formula.
    pub scored: Array2<bool>,
    /// In (0, 1] where scored, NaN elsewhere.
    pub score: Array2<f64>,
    /// From 1 among the scored, by score, the lower column first among equals; 0 elsewhere.
    pub rank: Array2<u32>,
    /// The columns by rank, the scored first.
    pub order: Array2<u32>,
}

impl Section {
    /// The same decisions, their rows counted from first on: those of a panel that starts there.
    pub fn from_row(mut self, first: usize) -> Section {
        for row in &mut self.rows {
            *row -= first;
        }
        self
    }

    /// The scored columns of decision row i, best rank first.
    pub fn ranked(&self, i: usize) -> Vec<usize> {
        let scored = self.scored.row(i).iter().filter(|&&s| s).count();
        self.order.row(i).iter().take(scored).map(|&col| col as usize).collect()
    }
}

/// The Section of a strategy's roots.
pub fn cross_section(strategy: &Strategy, mut found: Evaluated) -> Section {
    let factors = std::mem::take(&mut found.factors);
    let values: Vec<&Array2<f64>> = factors.iter().map(|(_, value)| value).collect();
    let section = section_by(strategy, found, &values);
    Section { factors, ..section }
}

/// The Section of a strategy's roots by its enabled factors' values, which it does not keep: found has none.
pub fn section_by(strategy: &Strategy, found: Evaluated, factors: &[&Array2<f64>]) -> Section {
    let steps = steps(strategy, found.verdicts);
    let eligible = eligible(strategy, &steps, found.listed.dim());
    let scored = scored(&eligible, &found.traded, factors, found.formula.as_ref());
    let score = score(strategy, factors, &scored);
    let order = order(&score);
    Section {
        rank: rank(&order, &scored),
        rows: found.rows,
        factors: found.factors,
        formula: found.formula,
        values: found.values,
        listed: found.listed,
        traded: found.traded,
        steps,
        eligible,
        scored,
        score,
        order,
    }
}

/// verdicts with each group's own after its members'.
fn steps(strategy: &Strategy, mut verdicts: Named<i8>) -> Named<i8> {
    let own = strategy.steps();
    let conditions = own.iter().filter(|step| step.expr.is_some()).count();
    let mut conditions = verdicts.split_off(verdicts.len() - conditions).into_iter();
    let mut steps = verdicts;
    for step in own {
        let verdict = match step.expr {
            Some(_) => conditions.next().expect("a verdict for each condition").1,
            None => group(&steps[steps.len() - step.members.len()..], step.mode),
        };
        steps.push((step.name.to_string(), verdict));
    }
    steps
}

/// A group's verdict: its members' pass and fail combined, a member without a value failing.
fn group(members: &[(String, Array2<i8>)], mode: &str) -> Array2<i8> {
    Array2::from_shape_fn(members[0].1.dim(), |cell| {
        let mut passes = members.iter().map(|(_, member)| member[cell] == 1);
        i8::from(if mode == "all" {
            passes.all(|p| p)
        } else {
            passes.any(|p| p)
        })
    })
}

/// Every step passes but a group's members, which count through their group.
fn eligible(strategy: &Strategy, steps: &[(String, Array2<i8>)], shape: (usize, usize)) -> Array2<bool> {
    let members: Vec<&str> = strategy.steps().iter().filter(|s| !s.chain).map(|s| s.name).collect();
    let mut eligible = Array2::from_elem(shape, true);
    for (_, verdict) in steps.iter().filter(|(name, _)| !members.contains(&name.as_str())) {
        eligible.zip_mut_with(verdict, |e, &v| *e = *e && v == 1);
    }
    eligible
}

fn scored(
    eligible: &Array2<bool>,
    traded: &Array2<bool>,
    factors: &[&Array2<f64>],
    formula: Option<&Array2<f64>>,
) -> Array2<bool> {
    let mut scored = eligible & traded;
    for value in factors {
        scored.zip_mut_with(value, |s, v| *s = *s && v.is_finite());
    }
    if let Some(formula) = formula {
        scored.zip_mut_with(formula, |s, &v| *s = *s && v.is_finite() && v > 0.0);
    }
    scored
}

/// Scores are kept to this fraction: two that are the same must not differ by how their sums rounded, as the lower
/// column is then to be first. Different ones are much further apart, by about a weight over the number of stocks.
const SCORE_UNITS: f64 = 1e12;

/// Decision days ranked together by one thread.
const DAYS: usize = 16;

/// The weighted mean of the factors' percentiles among the scored stocks; 1.0 for each without a factor.
fn score(strategy: &Strategy, factors: &[&Array2<f64>], scored: &Array2<bool>) -> Array2<f64> {
    let ranking = strategy.ranking();
    if ranking.is_empty() {
        return scored.mapv(|s| if s { 1.0 } else { f64::NAN });
    }
    let weights = py_sum(ranking.iter().map(|f| f.weight));
    let mut score = Array2::zeros(scored.dim());
    let days = score.axis_chunks_iter_mut(Axis(0), DAYS).into_par_iter();
    days.enumerate().for_each(|(k, mut total)| {
        let these = Slice::from(k * DAYS..k * DAYS + total.nrows());
        let scored = scored.slice_axis(Axis(0), these);
        for (factor, value) in ranking.iter().zip(factors) {
            let percentile = percentile(value.slice_axis(Axis(0), these), scored, factor.prefer == "low");
            total.zip_mut_with(&percentile, |t, &p| *t += factor.weight * p);
        }
        total.mapv_inplace(|t: f64| (t / weights * SCORE_UNITS).round() / SCORE_UNITS);
    });
    score
}

/// value's percentile among the scored stocks, or -value's, for a factor preferring low values; NaN where not scored.
fn percentile(value: ArrayView2<f64>, scored: ArrayView2<bool>, low: bool) -> Array2<f64> {
    let ranked = Zip::from(value).and(scored).map_collect(|&v, &s| match (s, low) {
        (false, _) => f64::NAN,
        (true, false) => v,
        (true, true) => -v,
    });
    cs_pct(ranked.view())
}

/// Each row's columns by score, highest first and NaN last, equal ones in column order: the sort is stable.
fn order(score: &Array2<f64>) -> Array2<u32> {
    let mut order = Array2::from_shape_fn(score.dim(), |(_, col)| u32::try_from(col).expect("a column"));
    Zip::from(order.rows_mut())
        .and(score.rows())
        .par_for_each(|mut columns, score| {
            let columns = columns.as_slice_mut().expect("a row lies together");
            columns.sort_by(|&a, &b| {
                let (a, b) = (score[a as usize], score[b as usize]);
                b.partial_cmp(&a).unwrap_or_else(|| a.is_nan().cmp(&b.is_nan()))
            });
        });
    order
}

fn rank(order: &Array2<u32>, scored: &Array2<bool>) -> Array2<u32> {
    let mut rank = Array2::zeros(order.dim());
    for ((i, k), &col) in order.indexed_iter() {
        let col = col as usize;
        if scored[[i, col]] {
            rank[[i, col]] = u32::try_from(k + 1).expect("a rank");
        }
    }
    rank
}

/// A factor's percentiles among the scored stocks: of its value, and of what the score ranks (the value, or -value for
/// prefer low); NaN where not scored.
#[derive(Clone, Debug)]
pub struct Percentiles {
    pub name: String,
    pub value: Array2<f64>,
    pub ranked: Array2<f64>,
}

/// Each enabled factor's percentiles.
pub fn percentiles(strategy: &Strategy, section: &Section) -> Vec<Percentiles> {
    let factors = strategy.ranking().into_iter().zip(&section.factors);
    factors
        .map(|(factor, (name, value))| Percentiles {
            name: name.clone(),
            value: percentile(value.view(), section.scored.view(), false),
            ranked: percentile(value.view(), section.scored.view(), factor.prefer == "low"),
        })
        .collect()
}

/// Each enabled factor's weight / the enabled factors' total weight, in factor order: its share of the score.
pub fn weight_shares(strategy: &Strategy) -> Vec<(String, f64)> {
    let enabled = strategy.ranking();
    let total = py_sum(enabled.iter().map(|f| f.weight));
    enabled.iter().map(|f| (f.name.clone(), f.weight / total)).collect()
}

/// sum() of floats as CPython 3.12 adds them: 0 + the first, then Neumaier's compensated sum of the rest, the
/// compensation added at the end when it is finite and not zero.
pub fn py_sum(values: impl IntoIterator<Item = f64>) -> f64 {
    let mut values = values.into_iter();
    let Some(first) = values.next() else {
        return 0.0;
    };
    let (mut sum, mut compensation) = (0.0 + first, 0.0);
    for x in values {
        let t = sum + x;
        compensation += if sum.abs() >= x.abs() {
            (sum - t) + x
        } else {
            (x - t) + sum
        };
        sum = t;
    }
    if compensation != 0.0 && compensation.is_finite() {
        sum += compensation;
    }
    sum
}
