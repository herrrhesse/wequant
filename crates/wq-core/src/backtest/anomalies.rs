//! Which anomalous data a run or a screen used, and what that comes to (wequant/backtest/anomalies.py): read by a
//! decision's signals, traded on, or valued on. A decision counts by its own stock's cells; a ranking reads the other
//! stocks' too, which is not tracked.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use wq_store::date::iso;
use wq_store::issue_kinds::Anomaly;

use crate::account::{Ledger, Status};
use crate::expr::{Expr, Value, fields, lookback};
use crate::panel::{AnomalyCell, Panel, PanelError};
use crate::record::Use;
use crate::strategy::compile::Roots;
use crate::strategy::{Choice, Section, SelectError, Strategy};
use crate::warning::Warning;

const PRICES: [&str; 5] = ["open", "high", "low", "close", "preclose"];
const LIMIT_PRICES: [&str; 2] = ["limit_up_price", "limit_down_price"];
const LIMITS: [&str; 4] = ["limit_up", "limit_down", "limit_locked", "limit_known"];

/// A decision with a consequence: its row on the panel, the stock's column, and what was decided.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Decided {
    pub row: usize,
    pub col: usize,
    /// buy, keep or sell of a run; target, backup or candidate of a screen.
    pub decision: &'static str,
}

/// The scored stocks of a screen, each by its role.
pub fn screened(section: &Section, choices: &[Choice]) -> Vec<Decided> {
    let scored = section.scored.indexed_iter().filter(|&(_, &scored)| scored);
    let decided = scored.map(|((i, col), _)| Decided {
        row: section.rows[i],
        col,
        decision: match (choices[i].target[col], choices[i].backup[col]) {
            (true, _) => "target",
            (_, true) => "backup",
            _ => "candidate",
        },
    });
    decided.collect()
}

/// The stocks a run's decisions bought, kept or sold.
pub fn acted(section: &Section, choices: &[Choice]) -> Vec<Decided> {
    let mut decided = Vec::new();
    for (i, choice) in choices.iter().enumerate() {
        for col in 0..choice.held.len() {
            let decision = match (choice.target[col], choice.held[col]) {
                (true, true) => "keep",
                (true, false) => "buy",
                (false, true) if section.traded[(i, col)] => "sell",
                _ => continue,
            };
            let row = section.rows[i];
            decided.push(Decided { row, col, decision });
        }
    }
    decided
}

/// The cells the signals of some decisions read, by day, stock, the cell's day and kind: a cell counts when the window
/// of one of the strategy's expressions holds it and the expression reads what it taints. The panel has every day the
/// signals read. A window counts bars, so one that skips missing values reaches further than told here.
pub fn signal_uses(strategy: &Strategy, panel: &Panel, decided: &[Decided]) -> Result<Vec<Use>, SelectError> {
    let mut cells: HashMap<usize, Vec<&AnomalyCell>> = HashMap::new();
    for cell in used_cells(panel)? {
        cells.entry(cell.col).or_default().push(cell);
    }
    let cols: BTreeSet<usize> = decided
        .iter()
        .map(|one| one.col)
        .filter(|col| cells.contains_key(col))
        .collect();
    let cols: Vec<usize> = cols.into_iter().collect();
    if cols.is_empty() {
        return Ok(Vec::new());
    }
    let roots = Roots::of(strategy)?;
    let roots: Vec<Reads> = roots
        .all()
        .iter()
        .filter(|(name, _)| *name != "pool")
        .map(Reads::of)
        .collect();
    let few = panel.stocks(&cols)?;
    let bars = Bars::of(&few)?;
    let mut found = Vec::new();
    for one in decided {
        let Ok(at) = cols.binary_search(&one.col) else {
            continue;
        };
        for cell in cells[&one.col].iter().filter(|cell| cell.row <= one.row) {
            let window = Window {
                last: bars.until(one.row, at),
                cell: bars.until(cell.row, at),
                before: cell.row.checked_sub(1).map_or(0, |row| bars.until(row, at)),
            };
            let Some(root) = roots.iter().find(|root| root.reads(cell.class, &window)) else {
                continue;
            };
            found.push(Use {
                root: Some((*root.name).into()),
                full_history: Some(root.reach.is_none()),
                decision: Some(one.decision.into()),
                ..a_use(one.row, "signal", cell)
            });
        }
    }
    found.sort_by(|a, b| (a.row, a.col, a.anomaly_date, &a.kind).cmp(&(b.row, b.col, b.anomaly_date, &b.kind)));
    Ok(found)
}

/// The cells a run's orders were filled on or refused at, and those its holdings were valued on. The ledger's rows are
/// the panel's.
pub fn account_uses(panel: &Panel, ledger: &Ledger) -> Result<Vec<Use>, PanelError> {
    use Anomaly::{Adjustment, Bar, Gap, Limits, Price, Status as St, Volume};
    let mut cells: HashMap<(usize, usize), Vec<&AnomalyCell>> = HashMap::new();
    for cell in used_cells(panel)? {
        cells.entry((cell.row, cell.col)).or_default().push(cell);
    }
    let on = |row, col| cells.get(&(row, col)).into_iter().flatten().copied();
    let mut found = Vec::new();
    for (seq, order) in ledger.orders.iter().enumerate().filter(|(_, order)| !order.forced()) {
        let executed = order.status != Status::Rejected;
        let status = order
            .reason
            .filter(|_| !executed)
            .map_or(order.status.name(), |reason| reason.name());
        let read = |cell: &&AnomalyCell| match cell.class {
            Price | Bar | Gap | Limits | St => true,
            Volume => executed,
            Adjustment => false,
        };
        found.extend(on(order.row, order.col).filter(read).map(|cell| Use {
            order_status: Some(status.into()),
            seq: seq as u32,
            ..a_use(order.row, "fill", cell)
        }));
    }
    let equity: HashMap<usize, f64> = ledger.daily.iter().map(|day| (day.row, day.equity)).collect();
    let next: HashMap<usize, usize> = ledger.daily.windows(2).map(|two| (two[0].row, two[1].row)).collect();
    for held in &ledger.positions {
        let valued = |row, cell: &AnomalyCell| Use {
            value: Some(held.value),
            share: Some(held.value / equity[&held.row]),
            ..a_use(row, "valuation", cell)
        };
        let today = on(held.row, held.col).filter(|cell| matches!(cell.class, Price | Bar | Gap | St));
        found.extend(today.map(|cell| valued(held.row, cell)));
        // an adjustment changes what is held across the next day's open
        if let Some(&row) = next.get(&held.row) {
            let adjusted = on(row, held.col).filter(|cell| cell.class == Adjustment);
            found.extend(adjusted.map(|cell| valued(row, cell)));
        }
    }
    Ok(found)
}

/// The anomalous cells whose values are read as they are.
fn used_cells<'p>(panel: &'p Panel) -> Result<impl Iterator<Item = &'p AnomalyCell>, PanelError> {
    Ok(panel.anomalies()?.iter().filter(|cell| !cell.excluded))
}

fn a_use(row: usize, channel: &'static str, cell: &AnomalyCell) -> Use {
    Use {
        row,
        col: cell.col,
        channel: channel.into(),
        anomaly_date: cell.date,
        kind: cell.kind.as_str().into(),
        class: cell.class.name().into(),
        level: cell.level.name().expect("an anomaly has a level").into(),
        root: None,
        full_history: None,
        decision: None,
        order_status: None,
        seq: 0,
        value: None,
        share: None,
    }
}

/// How many bars each stock has up to each day.
struct Bars(Vec<Vec<usize>>);

impl Bars {
    fn of(panel: &Panel) -> Result<Bars, PanelError> {
        let traded = panel.traded()?;
        let counted = |col: usize| {
            let bars = traded.column(col).iter().scan(0, |bars, &bar| {
                *bars += usize::from(bar);
                Some(*bars)
            });
            bars.collect()
        };
        Ok(Bars((0..traded.cols()).map(counted).collect()))
    }

    fn until(&self, row: usize, col: usize) -> usize {
        self.0[col][row]
    }
}

/// A stock's bars up to a decision, up to an anomalous day, and before that day.
struct Window {
    last: usize,
    cell: usize,
    before: usize,
}

/// What one expression of a strategy reads.
struct Reads<'e> {
    name: &'e str,
    /// Bars back; None for the whole history.
    reach: Option<usize>,
    prices: bool,
    volume: bool,
    limits: bool,
    adjusted: bool,
    any: bool,
}

impl<'e> Reads<'e> {
    fn of((name, expr): &(&'e str, &Expr)) -> Reads<'e> {
        let read = fields(expr);
        let reads = |names: &[&str]| read.iter().any(|field| names.contains(&field.as_str()));
        let adjusted = read.iter().any(|field| field.starts_with("adj_"));
        Reads {
            name,
            reach: lookback(expr).map(|bars| usize::try_from(bars).unwrap_or(usize::MAX)),
            prices: adjusted || reads(&PRICES) || reads(&LIMIT_PRICES) || reads(&LIMITS),
            volume: reads(&["volume", "amount"]),
            limits: reads(&LIMIT_PRICES) || reads(&LIMITS),
            adjusted: adjusted || reads(&["factor"]),
            any: !read.is_empty(),
        }
    }

    fn reads(&self, class: Anomaly, window: &Window) -> bool {
        let first = self.reach.map_or(1, |reach| window.last.saturating_sub(reach).max(1));
        let holds = window.cell >= first;
        match class {
            Anomaly::Price => self.prices && holds,
            Anomaly::Volume => self.volume && holds,
            Anomaly::Limits => self.limits && holds,
            Anomaly::Bar | Anomaly::Status => self.any && holds,
            // it moves what lies before it against what lies after
            Anomaly::Adjustment => self.adjusted && window.before >= first && window.last > window.before,
            Anomaly::Gap => false,
        }
    }
}

/// How much anomalous data a run used. A cell is a stock's day with a kind of anomaly.
#[derive(Clone, Debug, PartialEq)]
pub struct Used<'u> {
    pub codes: usize,
    pub cells: usize,
    /// The cells of each level and of each kind that was used.
    pub levels: BTreeMap<&'u str, usize>,
    pub kinds: BTreeMap<&'u str, usize>,
    /// Decisions whose signals read one.
    pub decisions: usize,
    /// Orders on one.
    pub fills: usize,
    /// The largest share of the equity held on one, and the first day of it; None when none was held.
    pub largest: Option<(f64, usize)>,
    /// Uses of an excluded level: what leaving out a day cannot take back.
    pub unavoidable: usize,
}

/// What uses come to in a run that leaves out the days of the excluded levels.
pub fn used<'u>(uses: &'u [Use], excluded: &[&str]) -> Used<'u> {
    let of = |channel: &'static str| uses.iter().filter(move |used| &*used.channel == channel);
    let cells: HashSet<_> = uses
        .iter()
        .map(|u| (u.col, u.anomaly_date, &*u.kind, &*u.level))
        .collect();
    let shares = of("valuation").filter_map(|used| Some((used.share?, used.row)));
    Used {
        codes: uses.iter().map(|used| used.col).collect::<HashSet<_>>().len(),
        cells: cells.len(),
        levels: counted(cells.iter().map(|&(.., level)| level)),
        kinds: counted(cells.iter().map(|&(.., kind, _)| kind)),
        decisions: of("signal")
            .map(|used| (used.row, used.col))
            .collect::<HashSet<_>>()
            .len(),
        fills: of("fill").count(),
        largest: shares.max_by(|a, b| a.0.total_cmp(&b.0).then(b.1.cmp(&a.1))),
        unavoidable: uses.iter().filter(|used| excluded.contains(&&*used.level)).count(),
    }
}

/// The warning that a run or a screen used anomalous data; None without a use. The uses' rows are days of dates.
pub fn data_anomaly(uses: &[Use], excluded: &[&str], dates: &[i32]) -> Option<Warning> {
    if uses.is_empty() {
        return None;
    }
    let found = used(uses, excluded);
    let level = |name: &str| found.levels.get(name).copied().unwrap_or(0);
    let (error, suspicious, notice) = (level("error"), level("suspicious"), level("notice"));
    let held = found.largest.map(|(share, row)| (share, iso(dates[row])));
    let unavoidable = (!excluded.is_empty()).then_some(found.unavoidable);
    let mut text = format!(
        "{} codes, {} anomalous cells used ({error} error, {suspicious} suspicious, {notice} notice): {} decisions \
         read them in signal windows, {} orders on them, ",
        found.codes, found.cells, found.decisions, found.fills
    );
    text += &match &held {
        None => "no holding valued on them".to_string(),
        Some((share, day)) => format!("holdings on them peaked at {:.1}% of equity on {day}", share * 100.0),
    };
    if let Some(uses) = unavoidable {
        text += &format!("; {uses} uses of excluded levels no missing day removes");
    }
    let count = |name: &str, n: usize| (name.to_string(), Value::Int(n as i64));
    let (share, day) = held.map_or((Value::Null, Value::Null), |(share, day)| {
        (Value::Float(share), Value::Str(day))
    });
    Some(Warning {
        code: "data_anomaly",
        text,
        params: vec![
            count("codes", found.codes),
            count("cells", found.cells),
            count("error_cells", error),
            count("suspicious_cells", suspicious),
            count("notice_cells", notice),
            count("decisions", found.decisions),
            count("fills", found.fills),
            ("max_share".into(), share),
            ("max_share_day".into(), day),
            (
                "unavoidable".into(),
                unavoidable.map_or(Value::Null, |n| Value::Int(n as i64)),
            ),
        ],
    })
}

/// How often each name comes.
pub fn counted<'n>(names: impl Iterator<Item = &'n str>) -> BTreeMap<&'n str, usize> {
    let mut counts = BTreeMap::new();
    for name in names {
        *counts.entry(name).or_default() += 1;
    }
    counts
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a_use(row: usize, channel: &str, kind: &str, level: &str, share: Option<f64>) -> Use {
        Use {
            row,
            col: 0,
            channel: channel.into(),
            anomaly_date: 100,
            kind: kind.into(),
            class: "price".into(),
            level: level.into(),
            root: None,
            full_history: None,
            decision: None,
            order_status: None,
            seq: 0,
            value: None,
            share,
        }
    }

    /// Of two days with the same share the earlier one is told, in whichever order they come.
    #[test]
    fn the_largest_holding_is_of_its_first_day() {
        let held = |row, share| a_use(row, "valuation", "stale_volume", "error", Some(share));
        let uses = [held(3, 0.5), held(1, 0.25), held(2, 0.5)];
        assert_eq!(used(&uses, &[]).largest, Some((0.5, 2)));
        assert_eq!(
            used(&[a_use(1, "fill", "stale_volume", "error", None)], &[]).largest,
            None
        );
    }

    /// Seen twice, by two channels or on two days, a cell counts once; each use of an excluded level counts.
    #[test]
    fn a_cell_counts_once_and_every_use_of_an_excluded_level() {
        let uses = [
            a_use(1, "signal", "stale_volume", "error", None),
            a_use(2, "signal", "stale_volume", "error", None),
            a_use(2, "fill", "stale_volume", "error", None),
            a_use(2, "signal", "amount_carried", "notice", None),
        ];
        let found = used(&uses, &["error"]);
        assert_eq!((found.codes, found.cells, found.decisions, found.fills), (1, 2, 2, 1));
        assert_eq!(found.levels, BTreeMap::from([("error", 1), ("notice", 1)]));
        assert_eq!(
            found.kinds,
            BTreeMap::from([("amount_carried", 1), ("stale_volume", 1)])
        );
        assert_eq!(found.unavoidable, 3);
    }
}
