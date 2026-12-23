//! Which days a first build is of: those of the build cut short before it, where its downloads are still of use, else
//! the years up to yesterday.

use std::fs;
use std::path::Path;

use wq_source::RawCache;
use wq_store::date::{civil_from_days, days_from_civil, iso, timestamp};
use wq_store::{BuildPlan, TradingDays, Unfinished};

use super::Asked;
use crate::merge::{HISTORY_FIELDS, from_baostock};
use crate::update::{calendar, source};

/// So many trading days after a build's last one it begins anew: an update would add them all at once, in memory.
const TOO_MANY: usize = 250;

/// Why the downloads of a build cut short are not used, though the same years are asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Restarted {
    /// Its build.json is gone or does not read: its days are not known.
    Lost,
    /// Too many trading days have closed since.
    Old,
}

/// The plan of a build asked for at now, in seconds since 1970, after the one before was cut short.
pub fn plan(root: &Path, before: Option<Unfinished>, asked: &Asked, now: i64) -> (BuildPlan, Option<Restarted>) {
    let anew = BuildPlan {
        first: first_day(calendar::today(now), asked.years),
        last: calendar::today(now) - 1,
        years: asked.years,
        scope: asked.scope.clone(),
        pool_name: asked.pool_name.clone(),
        started_at: timestamp(now),
    };
    let before = match before {
        Some(Unfinished::Downloading(Some(before))) => before,
        Some(Unfinished::Downloading(None)) => return (anew, Some(Restarted::Lost)),
        _ => return (anew, None),
    };
    if before.years != asked.years || !has_a_history(root, &before) {
        return (anew, None);
    }
    let published = TradingDays::read(root).ok().flatten();
    if calendar::closed_since(published.as_ref(), before.last, now) >= TOO_MANY {
        return (anew, Some(Restarted::Old));
    }
    let kept = BuildPlan {
        first: before.first,
        last: before.last,
        started_at: before.started_at,
        ..anew
    };
    (kept, None)
}

/// The trading days of the plan among those published.
pub fn days(plan: &BuildPlan, published: &[i32]) -> Vec<i32> {
    let within = |day: &i32| (plan.first..=plan.last).contains(day);
    published.iter().copied().filter(within).collect()
}

/// The first of the days that are years up to today, today included.
fn first_day(today: i32, years: u32) -> i32 {
    let (year, month, day) = civil_from_days(today);
    let day = if (month, day) == (2, 29) { 28 } else { day }; // the year before has none
    days_from_civil(year - years as i32, month, day) + 1
}

/// Whether any stock's history over the plan's days is downloaded. An index's has other fields, and so another name.
fn has_a_history(root: &Path, plan: &BuildPlan) -> bool {
    let files = RawCache::in_data_dir(root);
    let (first, last) = (iso(plan.first), iso(plan.last));
    let folders = fs::read_dir(files.root().join("history"))
        .into_iter()
        .flatten()
        .flatten();
    let mut codes = folders.filter_map(|folder| from_baostock(folder.file_name().to_str()?));
    codes.any(|code| files.has(&source::bars(&code, &HISTORY_FIELDS, &first, &last)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::merge::INDEX_FIELDS;
    use wq_store::date::parse_iso;
    use wq_store::scope::Scope;

    #[test]
    fn a_build_is_of_whole_years_up_to_today() {
        for (today, years, first) in [
            ("2026-12-23", 1, "2025-12-24"),
            ("2026-12-23", 3, "2023-12-24"),
            ("2026-12-31", 5, "2022-01-01"),
            ("2024-02-29", 3, "2021-03-01"),
            ("2025-02-28", 1, "2024-02-29"),
        ] {
            assert_eq!(
                iso(first_day(parse_iso(today).unwrap(), years)),
                first,
                "{years} up to {today}"
            );
        }
    }

    /// No calendar is there: every weekday counts. The build before ended on a Monday; 50 weeks later there are 250.
    #[test]
    fn a_build_keeps_its_days_while_an_update_can_add_those_since_and_its_downloads_are_of_the_years() {
        const DAY: i64 = 86_400;
        let root = std::env::temp_dir().join(format!("wq-plan-{}", std::process::id()));
        let monday = parse_iso("2026-01-05").unwrap();
        let noon = |days: i32| i64::from(monday + days) * DAY + 4 * 3600;
        let asked = |years| Asked {
            years,
            scope: Scope::new(true, &[], &[]).unwrap(),
            pool_name: None,
        };
        let (before, _) = plan(&root, None, &asked(1), noon(1));
        assert_eq!(before.last, monday);
        let after = |years, days: i32| {
            let left = Some(Unfinished::Downloading(Some(before.clone())));
            let (plan, restarted) = plan(&root, left, &asked(years), noon(days));
            (plan.last - monday, plan.first == before.first, restarted)
        };
        let (first, last) = (iso(before.first), iso(before.last));
        let download = |code, fields: &[&str]| {
            let files = RawCache::in_data_dir(&root);
            files.put(&source::bars(code, fields, &first, &last), &[]).unwrap();
        };
        download("000300.SH", &INDEX_FIELDS);
        assert_eq!(after(1, 2), (1, false, None), "no stock is downloaded yet");
        download("600000.SH", &HISTORY_FIELDS);
        assert_eq!(after(1, 2), (0, true, None));
        assert_eq!(after(3, 2), (1, false, None), "of other years");
        assert_eq!(
            after(1, 350),
            (0, true, None),
            "249 days have closed: the 350th has not"
        );
        assert_eq!(after(1, 351), (350, false, Some(Restarted::Old)));
        fs::remove_dir_all(&root).unwrap();
    }
}
