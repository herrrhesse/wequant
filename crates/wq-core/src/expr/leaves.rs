//! The leaves of an expression on a panel (vocab.py's FIELDS and FAMILIES, evaluate.py's _leaf): fields as (T, N)
//! grids, NaN where the stock has no bar; conditions 1.0/0.0 on bars.

use wq_store::Matrix;

use super::grid::{Grid, computed};
use super::vocab::stored_as;
use crate::panel::{PRICE_FIELDS, Panel, PanelError, PeriodView, RAW_FIELDS, Result};

/// Where leaves are read: the panel, or its weekly or monthly bars (which have prices, volume and amount only).
#[derive(Clone, Copy)]
pub(crate) enum Bars<'a, 'p, 's> {
    Panel(&'a Panel<'s>),
    Period(&'a PeriodView<'p, 's>),
}

impl<'a> Bars<'a, '_, '_> {
    /// The field or family member name (name@param) as a grid.
    pub(crate) fn field(self, name: &str) -> Result<Grid<'a>> {
        let adjusted = name.strip_prefix("adj_").filter(|field| PRICE_FIELDS.contains(field));
        match (self, adjusted) {
            (Bars::Panel(panel), Some(field)) => Ok(Grid::Panel(panel.adjusted(field)?)),
            (Bars::Period(view), Some(field)) => Ok(Grid::Panel(view.adjusted(field)?)),
            (Bars::Panel(panel), None) if RAW_FIELDS.contains(&name) => Ok(Grid::Panel(panel.raw(name)?)),
            (Bars::Period(view), None) if RAW_FIELDS.contains(&name) => Ok(Grid::Panel(view.raw(name)?)),
            (Bars::Panel(panel), None) => panel_field(panel, name),
            (Bars::Period(_), None) => Err(PanelError::Invalid(format!("{name} is not a field of a period's bars"))),
        }
    }

    /// CODES: 1.0 on the bars of the listed codes, 0.0 on other bars.
    pub(crate) fn codes(self, codes: &[String]) -> Result<Grid<'a>> {
        let Bars::Panel(panel) = self else {
            return Err(PanelError::Invalid("CODES is not a field of a period's bars".into()));
        };
        let listed: Vec<bool> = panel.codes().iter().map(|code| codes.contains(code)).collect();
        on_bars(panel, |_, col| listed[col])
    }
}

/// The values of a field (or name@param) on a panel, as an expression reads them.
pub fn field<'a>(panel: &'a Panel, name: &str) -> Result<Grid<'a>> {
    Bars::Panel(panel).field(name)
}

/// The fields besides the bars: factor, limits, masks, list_days, delisting and the families.
fn panel_field<'a>(panel: &'a Panel, name: &str) -> Result<Grid<'a>> {
    match name {
        "factor" => {
            let factor = panel.factor()?;
            where_traded(panel, |row, col| Some(factor.get(row, col)))
        }
        "limit_up_price" => Ok(Grid::Panel(panel.limit_up_price()?)),
        "limit_down_price" => Ok(Grid::Panel(panel.limit_down_price()?)),
        "limit_up" => mask(panel, panel.limit_up()?),
        "limit_down" => mask(panel, panel.limit_down()?),
        "limit_locked" => mask(panel, panel.limit_locked()?),
        "limit_known" => mask(panel, panel.limit_known()?),
        "st" => mask(panel, panel.st()?),
        "st_known" => mask(panel, panel.st_known()?),
        "list_days" => {
            let days = panel.list_days()?;
            where_traded(panel, |row, col| {
                let n = days.get(row, col);
                (n > 0).then_some(f64::from(n))
            })
        }
        "delisting" => {
            let delisting = panel.delisting()?;
            on_bars(panel, |row, col| delisting.get(row, col) > 0)
        }
        _ => family(panel, name),
    }
}

/// board@, exchange@ and member@.
fn family<'a>(panel: &'a Panel, name: &str) -> Result<Grid<'a>> {
    let unknown = || PanelError::Invalid(format!("{name} is not a field"));
    let (family, param) = name.split_once('@').ok_or_else(unknown)?;
    match family {
        "board" | "exchange" => {
            let values = if family == "board" {
                panel.boards()
            } else {
                panel.exchanges()
            };
            let equal: Vec<bool> = values.iter().map(|value| *value == param).collect();
            on_bars(panel, |_, col| equal[col])
        }
        "member" => {
            let member = panel.member(stored_as(param))?;
            where_traded(panel, |row, col| match member.get(row, col) {
                -1 => None,
                state => Some(f64::from(u8::from(state == 1))),
            })
        }
        _ => Err(unknown()),
    }
}

/// A mask as a condition (Panel.on_bars).
fn mask<'a>(panel: &'a Panel, mask: &Matrix<bool>) -> Result<Grid<'a>> {
    Ok(computed(panel.on_bars(mask)?))
}

/// The condition true(row, col) on the panel's bars: 1.0/0.0 on traded cells, NaN elsewhere.
fn on_bars<'a>(panel: &'a Panel, truth: impl Fn(usize, usize) -> bool + Sync) -> Result<Grid<'a>> {
    where_traded(panel, |row, col| Some(f64::from(u8::from(truth(row, col)))))
}

/// value(row, col) on traded cells where it is Some, NaN elsewhere; the columns in parallel.
fn where_traded<'a>(panel: &'a Panel, value: impl Fn(usize, usize) -> Option<f64> + Sync) -> Result<Grid<'a>> {
    let traded = panel.traded()?;
    let grid = Matrix::from_columns(traded.rows(), traded.cols(), |col, cells| {
        for (row, (&bar, cell)) in traded.column(col).iter().zip(cells).enumerate() {
            *cell = if bar {
                value(row, col).unwrap_or(f64::NAN)
            } else {
                f64::NAN
            };
        }
    });
    Ok(computed(grid))
}
