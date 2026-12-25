//! What a version says of an index's members follows from the lists it was given, in whatever pieces its days came:
//! every way to have six days in pieces that ask for the lists the program asks for, any of them empty.

use super::*;

const INDEX: &str = "000905.SH";

/// Trading days over the beginning of a month, from October 29th 2024 to November 5th.
const LISTED: [i32; 6] = [20_025, 20_026, 20_027, 20_028, 20_031, 20_032];

/// The days of LISTED that have a new list, the first the lowest bit. Between two days an update asks for: one new list
/// that a later day still has, one that has gone by then, one in each of two months.
const CHANGES: [usize; 4] = [0b00_0010, 0b00_0110, 0b01_0010, 0b11_0100];

/// What BaoStock says: the days of LISTED with a new list, and those as of which it gives an empty one, as bits.
#[derive(Clone, Copy)]
struct Lists {
    changes: usize,
    empty: usize,
}

impl Lists {
    /// The list as of a day: two stocks, of which the next list has one more. The one before LISTED is a week older.
    fn as_of(self, day: i32) -> Table {
        let at = LISTED.binary_search(&day).unwrap();
        let newest = (0..=at).rfind(|i| self.changes >> i & 1 == 1);
        let dated = iso(newest.map_or(LISTED[0] - 7, |i| LISTED[i]));
        let first = newest.map_or(0, |i| i + 1);
        let row = |stock: usize| vec![dated.clone(), format!("sh.{}", 600_000 + stock), String::new()];
        let is_empty = self.empty >> at & 1 == 1;
        Table {
            fields: FIELDS.map(str::to_string).to_vec(),
            rows: if is_empty {
                Vec::new()
            } else {
                vec![row(first), row(first + 1)]
            },
        }
    }
}

/// A list as a version was given it: the day it counts from there, never before the version's first day then, and its
/// stocks.
type Given = (i32, Vec<String>);

/// A version's members and issues, and the lists it was given by the day each is as of; None: an empty one.
struct Home {
    lists: Lists,
    calendar: Vec<i32>,
    spans: Vec<Span>,
    issues: Vec<Issue>,
    given: BTreeMap<i32, Option<Given>>,
}

impl Home {
    /// The first version, of days.
    fn built(lists: Lists, days: &[i32]) -> Home {
        let mut home = Home {
            lists,
            calendar: days.to_vec(),
            spans: Vec::new(),
            issues: Vec::new(),
            given: BTreeMap::new(),
        };
        let asked = home.ask(days_to_ask(None, days));
        (home.spans, home.issues) = from_lists(&BTreeMap::from([(INDEX.to_string(), asked)]), days, "");
        home
    }

    /// All the pieces, the one at base first: later ones are updates, or the versions of one update; earlier ones
    /// backfills.
    fn of(lists: Lists, pieces: &[&[i32]], base: usize, one_update: bool) -> Home {
        let mut home = Home::built(lists, pieces[base]);
        for at in base + 1..pieces.len() {
            let later = if one_update {
                pieces[at + 1..].concat()
            } else {
                Vec::new()
            };
            home.update(pieces[at], &later);
        }
        pieces[..base].iter().rev().for_each(|days| home.backfill(days));
        home
    }

    fn ask(&mut self, days: Vec<i32>) -> BTreeMap<i32, Table> {
        let first = self.calendar[0];
        let lists: BTreeMap<i32, Table> = days.into_iter().map(|day| (day, self.lists.as_of(day))).collect();
        for (&day, list) in &lists {
            let codes = || list.rows.iter().map(|row| from_baostock(&row[1]).unwrap()).collect();
            let given = list
                .rows
                .first()
                .map(|row| (parse_iso(&row[0]).unwrap().max(first), codes()));
            self.given.insert(day, given);
        }
        lists
    }

    /// Days of an update that has later ones for its next versions.
    fn update(&mut self, days: &[i32], later: &[i32]) {
        let mut asked = days_to_ask(self.calendar.last().copied(), &[days, later].concat());
        asked.truncate(asked.partition_point(|day| *day <= days[days.len() - 1]) + 1);
        let asked = self.ask(asked);
        let open = Unlisted::open(&self.issues, INDEX, &self.calendar);
        let (open, row) = open.map(|(open, row)| (open, row.clone())).unzip();
        self.issues.retain(|issue| Some(issue) != row.as_ref());
        let (spans, on) = (std::mem::take(&mut self.spans), (&self.calendar[..], days));
        let (spans, issues) = merge(spans, (INDEX, &asked), on, open, &mut HashSet::new(), "");
        self.spans = spans;
        self.issues.extend(issues);
        self.calendar.extend(days);
    }

    fn backfill(&mut self, days: &[i32]) {
        let calendar = [days, &self.calendar].concat();
        let until = self.calendar[0];
        let later = std::mem::replace(&mut self.calendar, calendar);
        let asked = self.ask(days_to_ask(None, &[days, &[until]].concat()));
        let asked = BTreeMap::from([(INDEX.to_string(), asked)]);
        let found = earlier(&asked, days, (&later, &self.issues), "");
        let stored = std::mem::take(&mut self.spans);
        self.spans = with_earlier(stored, found.spans, (days[days.len() - 1], &later), &self.issues);
        let told = |row: &Issue| found.gone.contains(row) || found.issues.iter().any(|i| i.key() == row.key());
        self.issues.retain(|row| !told(row));
        self.issues.extend(found.issues);
    }

    fn found(&self) -> Vec<(&str, i32, i32)> {
        self.spans.iter().map(|s| (s.code.as_str(), s.start, s.end)).collect()
    }

    /// The first and the last day of each run without a usable list, and what its row says of an earlier list.
    fn unlisted(&self) -> Vec<(i32, i32, bool)> {
        let kept = |row: &Issue| row.detail.as_ref().unwrap().contains(r#""kept": true"#);
        let found = Unlisted::of(&self.issues, INDEX);
        let mut found: Vec<_> = found.map(|(days, row)| (days.first, days.last, kept(row))).collect();
        found.sort();
        found
    }

    /// The stocks of the last list given that counts on day.
    fn members_on(&self, day: i32) -> &[String] {
        let usable = self
            .given
            .iter()
            .filter_map(|(asked, given)| Some((asked, given.as_ref()?)));
        let newest = usable
            .filter(|(_, (from, _))| *from <= day)
            .max_by_key(|(asked, (from, _))| (from, *asked));
        newest.map_or(&[], |(_, (_, codes))| codes)
    }

    /// The spans of the members of each day.
    fn expected(&self) -> Vec<(&str, i32, i32)> {
        let mut spans: Vec<(&str, i32, i32)> = Vec::new();
        for (at, &day) in self.calendar.iter().enumerate() {
            let before = at.checked_sub(1).map(|at| self.calendar[at]);
            for code in self.members_on(day) {
                match spans.iter_mut().find(|(c, _, end)| c == code && Some(*end) == before) {
                    Some(span) => span.2 = day,
                    None => spans.push((code, day, day)),
                }
            }
        }
        spans.sort();
        spans
    }

    /// From the day after the last one that has a usable list to the day before the next usable one counts, wherever
    /// there is an empty one between.
    fn expected_unlisted(&self) -> Vec<(i32, i32, bool)> {
        let (mut runs, mut known, mut open) = (Vec::new(), None, None);
        for (&asked, given) in &self.given {
            match given {
                Some((from, _)) => {
                    runs.extend(open.take().map(|first| (first, Some(*from))));
                    known = Some(asked);
                }
                None => open = open.or(self.calendar.iter().copied().find(|day| Some(*day) > known)),
            }
        }
        runs.extend(open.map(|first| (first, None)));
        let days = |(first, next): (i32, Option<i32>)| {
            let last = self.calendar.iter().rfind(|day| next.is_none_or(|next| **day < next))?;
            (first <= *last).then(|| (first, *last, !self.members_on(first).is_empty()))
        };
        runs.into_iter().filter_map(days).collect()
    }
}

/// LISTED cut into pieces, a cut before each day but the first whose bit is set.
fn cut(cuts: usize) -> Vec<&'static [i32]> {
    let at = (1..LISTED.len()).filter(|i| cuts >> (i - 1) & 1 == 1);
    let at: Vec<usize> = std::iter::once(0).chain(at).chain([LISTED.len()]).collect();
    at.windows(2).map(|w| &LISTED[w[0]..w[1]]).collect()
}

/// Calls check with the version made in every way.
fn in_all_ways(check: impl Fn(&Home, &str)) {
    for (changes, empty) in CHANGES
        .into_iter()
        .flat_map(|c| (0..1 << LISTED.len()).map(move |e| (c, e)))
    {
        for pieces in (0..1 << (LISTED.len() - 1)).map(cut) {
            for base in 0..pieces.len() {
                let ways = if pieces.len() - base > 2 {
                    &[false, true][..]
                } else {
                    &[false]
                };
                for &one_update in ways {
                    let home = Home::of(Lists { changes, empty }, &pieces, base, one_update);
                    let how = format!("lists {changes:06b}, empty {empty:06b}, {pieces:?} from {base}, {one_update}");
                    check(&home, &how);
                }
            }
        }
    }
}

#[test]
fn the_members_of_a_day_are_those_of_the_newest_list_given_up_to_it() {
    in_all_ways(|home, how| assert_eq!(home.found(), home.expected(), "{how}"));
}

/// They have the members of an earlier list unless they are the first of all.
#[test]
fn days_that_no_usable_list_is_sure_of_are_told_of_once() {
    in_all_ways(|home, how| assert_eq!(home.unlisted(), home.expected_unlisted(), "{how}"));
}

/// The third day has a new list, but those as of the fourth and the fifth are empty, and the version begins on the
/// fifth. Its spans do not say from which day on the list it has counts, so where the days before are brought later,
/// the third and the fourth have the members of the list before, and are told of. One build has the new ones on them.
#[test]
fn a_known_difference_a_list_from_before_a_version_that_began_without_one_counts_from_its_first_day() {
    let lists = Lists {
        changes: 0b00_0100,
        empty: 0b01_1000,
    };
    let [first, second, third, fourth, fifth, last] = LISTED;
    let one_build = Home::built(lists, &LISTED);
    let spans = |until: i32, from: i32| {
        [
            ("600000.SH", first, until),
            ("600001.SH", first, until),
            ("600003.SH", from, last),
            ("600004.SH", from, last),
        ]
    };
    assert_eq!(one_build.found(), spans(second, third));
    assert_eq!(one_build.unlisted(), [(second, second, true)]);
    let backfilled = Home::of(lists, &[&LISTED[..4], &LISTED[4..]], 1, false);
    assert_eq!(backfilled.found(), spans(fourth, fifth));
    assert_eq!(backfilled.unlisted(), [(second, fourth, true)]);
}

/// BaoStock has a list as of the version's first day after all.
#[test]
fn a_run_a_version_begins_with_goes_as_far_as_the_first_day_has_a_list_by_now() {
    for (days, left) in [
        (&LISTED[4..5], vec![]),
        (&LISTED[4..], vec![(LISTED[5], LISTED[5], true)]),
    ] {
        let (changes, empty) = (0, 0b11_0000);
        let mut home = Home::built(Lists { changes, empty }, days);
        assert_eq!(home.unlisted(), [(LISTED[4], days[days.len() - 1], false)]);
        home.lists.empty = 0;
        home.backfill(&LISTED[..4]);
        assert_eq!(home.unlisted(), left);
    }
}
