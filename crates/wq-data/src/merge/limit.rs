//! The limit check's rows (wequant.rules.tables.check_store, rules.check.limit_issues): each bar outside its limits
//! before any void, with what it was measured on; they replace every limit_breach row of the version.

use wq_rules::RULES_TOML;
use wq_store::pytext::{Json, dumps};
use wq_store::roles::Issue;
use wq_store::sha256_hex;

use super::audit::Version;
use super::issues::{int, issue};
use crate::Breach;

/// The kind of the check's rows.
pub const KIND: &str = "limit_breach";

/// The source the check's rows carry: limit_check@ and the rule book's digest, cut to 12.
pub fn source() -> String {
    format!("limit_check@{}", &sha256_hex(RULES_TOML.as_bytes())[..12])
}

/// One bars / limits_voided row per breach.
pub fn rows(version: &Version, breaches: &[Breach]) -> Vec<Issue> {
    let source = source();
    breaches
        .iter()
        .map(|b| {
            let (row, col) = b.cell;
            let grids = version.grids;
            let rows = &version.bar_rows[col];
            let at = rows.binary_search(&row).expect("a breach is on a bar");
            let gap = at.checked_sub(1).map(|i| (row - rows[i] - 1) as i64);
            let st = grids.st.get(row, col);
            let price = |value: i32| int(Some(value));
            let preclose = grids.preclose.get(row, col);
            let detail = dumps(&[
                ("ex_date", Json::Bool(after_event(version, col, row))),
                ("gap_days", gap.map_or(Json::Null, Json::Int)),
                ("high", price(grids.high.get(row, col))),
                ("is_st", if st < 0 { Json::Null } else { Json::Bool(st == 1) }),
                ("limit_down", b.down.map_or(Json::Null, Json::Int)),
                ("limit_rule", b.rule.map_or(Json::Null, |r| Json::Str(r.into()))),
                ("limit_up", b.up.map_or(Json::Null, Json::Int)),
                ("low", price(grids.low.get(row, col))),
                (
                    "preclose",
                    int((preclose != wq_store::fields::NA_I32).then_some(preclose)),
                ),
                (
                    "preclose_derived",
                    Json::Bool(version.exchange_preclose(row, col) != Some(true)),
                ),
            ]);
            issue(
                "bars",
                &version.axis[col],
                version.calendar[row],
                KIND,
                "limits_voided",
                Some(detail),
                &source,
            )
        })
        .collect()
}

/// Whether the bar is the first on or after an adjustment event after its code's first factor row
/// (wequant.rules.tables._events).
fn after_event(version: &Version, col: usize, row: usize) -> bool {
    let rows = &version.bar_rows[col];
    version.factors[col].iter().skip(1).any(|&(ex_date, _)| {
        let first = rows.partition_point(|&r| version.calendar[r] < ex_date);
        rows.get(first) == Some(&row)
    })
}
