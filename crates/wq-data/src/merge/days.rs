//! The days a merge adds (wequant.data.merge.plan._merge_days), and the calendar they make with the version's.

use super::error::Stop;

/// The days sorted; a Stop when there are none, the version has some already, or they leave out a trading day the
/// version has between them.
pub fn check(calendar: &[i32], days: &[i32]) -> Result<Vec<i32>, Stop> {
    let mut days = days.to_vec();
    days.sort_unstable();
    days.dedup();
    let (Some(&first), Some(&last)) = (days.first(), days.last()) else {
        return Err(Stop::NoDays);
    };
    let present: Vec<i32> = days
        .iter()
        .copied()
        .filter(|d| calendar.binary_search(d).is_ok())
        .collect();
    if !present.is_empty() {
        return Err(Stop::DayPresent { days: present });
    }
    let holes: Vec<i32> = calendar
        .iter()
        .copied()
        .filter(|d| (first..=last).contains(d))
        .collect();
    if !holes.is_empty() {
        return Err(Stop::CalendarHole { days: holes });
    }
    Ok(days)
}

/// The calendar with days added, and the row each of the version's days moves to.
pub fn merged(calendar: &[i32], days: &[i32]) -> (Vec<i32>, Vec<usize>) {
    let mut all: Vec<i32> = calendar.iter().chain(days).copied().collect();
    all.sort_unstable();
    let moved = calendar
        .iter()
        .map(|d| all.binary_search(d).expect("a calendar day"))
        .collect();
    (all, moved)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_are_new_and_leave_no_trading_day_out() {
        let calendar = [10, 11, 14, 15];
        assert_eq!(check(&calendar, &[17, 16]), Ok(vec![16, 17]));
        assert_eq!(check(&calendar, &[12, 13]), Ok(vec![12, 13])); // between trading days: no day left out
        assert_eq!(check(&calendar, &[]), Err(Stop::NoDays));
        assert_eq!(check(&calendar, &[15, 16]), Err(Stop::DayPresent { days: vec![15] }));
        assert_eq!(
            check(&calendar, &[13, 16]),
            Err(Stop::CalendarHole { days: vec![14, 15] })
        );
    }

    #[test]
    fn the_version_days_move_down_past_days_put_before_them() {
        assert_eq!(merged(&[10, 14], &[12, 16]), (vec![10, 12, 14, 16], vec![0, 2]));
    }
}
