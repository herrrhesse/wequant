//! Where a version's precloses came from, summed for the data page: per source code, how many bars and stocks and
//! over which days, SH/SZ and Beijing apart (BaoStock has no Beijing data, so every Beijing preclose is derived).

use crate::fields::{
    NA_I32, PRECLOSE_FACTOR_MISSING, PRECLOSE_FROM_CLOSE, PRECLOSE_FROM_FACTOR, PRECLOSE_NONE, PRECLOSE_SOURCED,
};
use crate::write::year_ranges;
use crate::{Error, Result, Store};

/// Bars of one kind: how many, of how many stocks, first and last day.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Count {
    pub bars: u64,
    pub stocks: u64,
    pub first: Option<i32>,
    pub last: Option<i32>,
}

/// The bars of a group of codes by where their preclose came from; derived counts the three derived kinds together.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Group {
    pub sourced: Count,
    pub derived: Count,
    pub from_close: Count,
    pub from_factor: Count,
    pub factor_missing: Count,
    /// Bars without a preclose (a first bar).
    pub none: Count,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Summary {
    pub shsz: Group,
    pub beijing: Group,
}

/// The summary of store's version, read year by year.
pub fn summary(store: &Store) -> Result<Summary> {
    let (close, source) = (store.field::<i32>("close")?, store.field::<i8>("preclose_source")?);
    let codes = store.codes();
    let mut tally = [Tally::new(codes.len()), Tally::new(codes.len())]; // SH/SZ, Beijing
    for (_, rows) in year_ranges(store.calendar()) {
        let (c, s) = (close.matrix(rows.clone())?, source.matrix(rows.clone())?);
        for (col, code) in codes.iter().enumerate().take(c.cols()) {
            let group = &mut tally[usize::from(code.ends_with(".BJ"))];
            for row in (0..c.rows()).filter(|&r| c.get(r, col) != NA_I32) {
                group.add(s.get(row, col), col, store.calendar()[rows.start + row])?;
            }
        }
    }
    let [shsz, beijing] = tally.map(Tally::group);
    Ok(Summary { shsz, beijing })
}

/// Counts in the making: per kind (sourced, from close, from factor, factor missing, none, derived), the count and
/// which columns it saw.
struct Tally {
    kinds: [(Count, Vec<bool>); 6],
}

impl Tally {
    fn new(cols: usize) -> Tally {
        Tally {
            kinds: std::array::from_fn(|_| (Count::default(), vec![false; cols])),
        }
    }

    fn add(&mut self, source: i8, col: usize, day: i32) -> Result<()> {
        let kind = match source {
            PRECLOSE_SOURCED => 0,
            PRECLOSE_FROM_CLOSE => 1,
            PRECLOSE_FROM_FACTOR => 2,
            PRECLOSE_FACTOR_MISSING => 3,
            PRECLOSE_NONE => 4,
            other => {
                return Err(Error::Invalid(format!(
                    "preclose_source {other} is outside the field's range"
                )));
            }
        };
        let derived = (1..=3).contains(&kind).then_some(5);
        for k in std::iter::once(kind).chain(derived) {
            let (count, seen) = &mut self.kinds[k];
            count.bars += 1;
            count.stocks += u64::from(!std::mem::replace(&mut seen[col], true));
            count.first = Some(count.first.map_or(day, |d| d.min(day)));
            count.last = Some(count.last.map_or(day, |d| d.max(day)));
        }
        Ok(())
    }

    fn group(self) -> Group {
        let [sourced, from_close, from_factor, factor_missing, none, derived] = self.kinds.map(|k| k.0);
        Group {
            sourced,
            derived,
            from_close,
            from_factor,
            factor_missing,
            none,
        }
    }
}
