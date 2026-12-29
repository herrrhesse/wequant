//! What the user changes about the versions kept: what is refused, what stands when a version does not read, and what
//! the manifest remembers of a version gone back from.

use std::collections::BTreeSet;

use super::*;
use crate::version::{FileEntry, Manifest, Rollback, Why};

/// v1 reliable, v8 the candidate, v9 previous, v10 current.
pub(super) fn four(name: &str) -> Sim {
    let mut sim = Sim::new(name);
    sim.days(10);
    let m = sim.manifest();
    assert_eq!(
        (m.current, m.previous, m.candidate(), m.reliable()),
        (10, Some(9), Some(8), Some(1))
    );
    sim
}

type Damage = fn(&Path, u64);

/// What keeps a version from being used: its record cut or gone, a data file gone or of another size.
const DAMAGES: [(&str, Damage); 4] = [
    ("record cut", |root, id| {
        fs::write(root.join(format!("versions/{id}.json")), b"{").unwrap();
    }),
    ("record gone", |root, id| {
        fs::remove_file(root.join(format!("versions/{id}.json"))).unwrap();
    }),
    ("data file gone", |root, id| {
        fs::remove_file(own_file(root, id)).unwrap()
    }),
    ("data file cut", |root, id| {
        fs::write(own_file(root, id), b"WQ").unwrap()
    }),
];

/// A data file of version id that no other version on disk has.
pub(super) fn own_file(root: &Path, id: u64) -> PathBuf {
    let files = |id| -> Vec<String> {
        let doc = read_version(root, id).unwrap();
        doc.all_files().iter().map(|file| file.0.to_string()).collect()
    };
    let others: Vec<String> = on_disk(root).into_iter().filter(|&v| v != id).flat_map(files).collect();
    let own = files(id).into_iter().find(|rel| !others.contains(rel));
    root.join(own.expect("a file of its own"))
}

pub(super) fn on_the_disk(root: &Path) -> BTreeMap<String, Vec<u8>> {
    super::clean::files(root)
}

#[test]
fn a_current_version_that_does_not_read_can_be_left_for_any_other() {
    for (damage, apply) in DAMAGES {
        for target in [9, 8, 1] {
            let sim = four("leave-damaged");
            apply(sim.root(), 10);

            act(sim.root(), Action::Use, target, sim.at(9, 22)).unwrap();

            let m = sim.manifest();
            assert_eq!((m.current, m.previous), (target, Some(10)), "{damage}");
            assert_eq!(Store::open(sim.root()).unwrap().id(), target, "{damage}");
        }
    }
}

/// The candidate, 8, is 7 days old by then: where all versions read, clearing the mark promotes it at once. One whose
/// record is gone would lose its role, were the current one there to be weighed instead.
#[test]
fn where_a_version_does_not_read_a_change_stands_and_the_roles_stay() {
    for damaged in [&[][..], &[12], &[12, 8]] {
        let mut sim = four("stands");
        act(sim.root(), Action::MarkReliable, 1, sim.at(9, 22)).unwrap();
        sim.days(2);
        for (&id, (_, apply)) in damaged.iter().zip(DAMAGES) {
            apply(sim.root(), id);
        }

        act(sim.root(), Action::ClearReliable, 1, sim.at(16, 0)).unwrap();

        let m = sim.manifest();
        let expected = match damaged {
            [] => (Some(8), Some(12)),
            _ => (None, Some(8)),
        };
        assert_eq!((m.reliable(), m.candidate()), expected, "{damaged:?}");
    }
}

#[test]
fn a_candidate_marked_reliable_is_none_any_more_though_another_version_does_not_read() {
    let sim = four("marked-candidate");
    DAMAGES[0].1(sim.root(), 10);
    act(sim.root(), Action::MarkReliable, 8, sim.at(9, 22)).unwrap();
    let m = sim.manifest();
    assert_eq!((m.reliable(), m.candidate()), (Some(8), None));
}

#[test]
fn a_version_marked_reliable_is_no_longer_bad_and_others_are() {
    let sim = four("bad-others");
    for id in [8, 9] {
        act(sim.root(), Action::MarkBad, id, sim.at(9, 22)).unwrap();
    }
    act(sim.root(), Action::MarkReliable, 9, sim.at(9, 23)).unwrap();
    let m = sim.manifest();
    assert_eq!([8, 9].map(|id| m.is_ruled_out_as(id, Why::MarkedBad)), [true, false]);
}

#[test]
fn a_version_that_cannot_be_used_is_neither_gone_back_to_nor_marked_reliable() {
    for (damage, apply) in DAMAGES {
        for action in [Action::Use, Action::MarkReliable] {
            let sim = four("damaged-target");
            apply(sim.root(), 9);
            let before = on_the_disk(sim.root());

            let error = act(sim.root(), action, 9, sim.at(9, 22)).unwrap_err();

            assert!(error.path().is_some(), "{damage}: {error}");
            assert_eq!(on_the_disk(sim.root()), before, "{damage}, {action:?}");
        }
    }
}

/// Of a newer WeQuant, which the validator warns of.
#[test]
fn a_version_with_a_file_nobody_here_knows_can_be_used() {
    let sim = four("unknown-file");
    let sha256 = sha256_hex(b"later");
    let path = fields::file_path("meta/later", &sha256);
    fs::write(sim.root().join(&path), b"later").unwrap();
    let mut doc = read_version(sim.root(), 9).unwrap();
    doc.files.insert(
        "meta/later".into(),
        FileEntry {
            path,
            sha256,
            bytes: 5,
            rows: None,
        },
    );
    fs::write(sim.root().join("versions/9.json"), serde_json::to_vec(&doc).unwrap()).unwrap();
    act(sim.root(), Action::Use, 9, sim.at(9, 22)).unwrap();
    assert_eq!(sim.manifest().current, 9);
}

#[test]
fn a_change_is_refused_once_the_versions_are_not_those_the_user_saw() {
    let mut sim = four("seen");
    let seen = sim.manifest().state();
    assert_eq!(sim.manifest().state(), seen);
    sim.update(&[]);
    let before = on_the_disk(sim.root());
    let asked = Change {
        action: Action::Use,
        version: 1,
        seen: &seen,
        dry_run: false,
    };

    let outcome = change(sim.root(), asked, sim.at(10, 22));

    assert_eq!(refused(outcome), Refusal::VersionsChanged);
    assert_eq!(on_the_disk(sim.root()), before);
}

#[test]
fn the_state_is_another_once_a_role_or_a_reason_changes_though_the_same_versions_are_kept() {
    let sim = four("state");
    let before = sim.manifest();
    act(sim.root(), Action::MarkBad, 9, sim.at(9, 22)).unwrap();
    let marked = sim.manifest();
    act(sim.root(), Action::MarkReliable, 9, sim.at(9, 22)).unwrap();
    assert_eq!(marked.kept(), before.kept());
    let states = [before, marked, sim.manifest()].map(|m| m.state());
    assert_eq!(BTreeSet::from(states.clone()).len(), 3, "{states:?}");
}

#[test]
fn a_change_that_makes_no_sense_is_refused_and_says_why() {
    use Action::{ClearReliable, MarkBad, MarkReliable, Use};
    let sim = four("refusals");
    act(sim.root(), MarkBad, 9, sim.at(9, 22)).unwrap();
    for (action, version, why) in [
        (Use, 7, Refusal::NotKept),
        (Use, 10, Refusal::InUse),
        (MarkBad, 10, Refusal::InUse),
        (MarkBad, 9, Refusal::Already),
        (ClearReliable, 9, Refusal::NotReliable),
        (ClearReliable, 1, Refusal::ChosenAutomatically),
    ] {
        let before = on_the_disk(sim.root());
        assert_eq!(
            refused(act(sim.root(), action, version, sim.at(9, 23))),
            why,
            "{action:?}"
        );
        assert_eq!(on_the_disk(sim.root()), before, "{action:?}");
    }
    // The reliable version the rules chose can be marked, to keep it; once.
    act(sim.root(), MarkReliable, 1, sim.at(9, 23)).unwrap();
    let again = act(sim.root(), MarkReliable, 1, sim.at(9, 23));
    assert_eq!(refused(again), Refusal::Already);
}

#[test]
fn a_dry_run_answers_what_the_change_does_and_writes_nothing() {
    for (action, version) in [
        (Action::Use, 1),
        (Action::MarkReliable, 9),
        (Action::MarkBad, 8),
        (Action::MarkBad, 1),
    ] {
        let sim = four("dry");
        let mark = serde_json::json!({"format": 1, "from": "/elsewhere"}); // never used yet: a change counts as use
        fs::write(sim.root().join(crate::relocate::MARK), mark.to_string()).unwrap();
        let before = on_the_disk(sim.root());
        let seen = sim.manifest().state();
        let asked = |dry_run| Change {
            action,
            version,
            seen: &seen,
            dry_run,
        };

        let dry = change(sim.root(), asked(true), sim.at(9, 22)).unwrap();

        assert_eq!(on_the_disk(sim.root()), before, "{action:?} {version}");
        let done = change(sim.root(), asked(false), sim.at(9, 22)).unwrap();
        assert_eq!(dry, done, "{action:?} {version}");
        assert_eq!(done.manifest, sim.manifest(), "{action:?} {version}");
    }
}

/// The way it is used most: go back, then mark the version gone back from, the candidate until then.
#[test]
fn a_version_ruled_out_by_going_back_can_still_be_marked_bad() {
    let mut sim = Sim::new("back-then-bad");
    sim.days(1);
    sim.commit(&[]);
    act(sim.root(), Action::MarkBad, 1, sim.at(1, 10)).unwrap();
    crate::check::record_check(sim.root(), 2, Options::default()).unwrap();
    crate::roles::advance(sim.root(), sim.at(1, 11)).unwrap();
    assert_eq!(sim.manifest().candidate(), Some(2));

    act(sim.root(), Action::Use, 1, sim.at(1, 12)).unwrap();
    act(sim.root(), Action::MarkBad, 2, sim.at(1, 13)).unwrap();

    let reasons = |id| -> Vec<Why> {
        let m = sim.manifest();
        m.ruled_out.iter().filter(|r| r.version == id).map(|r| r.why).collect()
    };
    assert_eq!(reasons(2), [Why::RolledBack, Why::MarkedBad]);
    // Marked reliable instead: the user's own reason goes, the other stays.
    act(sim.root(), Action::MarkReliable, 2, sim.at(1, 14)).unwrap();
    assert_eq!(reasons(2), [Why::RolledBack]);
}

// ------------------------------------------------------------------ names

/// The sample's first so many days, as an update leaves them.
fn commit_days(root: &Path, days: usize) -> String {
    let id = Sample::new(3).first(days).commit(root, "daily_update");
    read_version(root, id).unwrap().name
}

#[test]
fn a_name_is_never_given_twice_however_often_the_user_goes_back() {
    let dir = TempDir::new("names-twice");
    let root = dir.path();
    commit_days(root, 20);
    act(root, Action::MarkReliable, 1, NOW).unwrap();
    commit_days(root, 21);
    let gone = commit_days(root, 22);
    act(root, Action::Use, 2, NOW).unwrap();
    act(root, Action::Use, 1, NOW).unwrap();
    assert_eq!(on_disk(root), [1, 2]);

    let made = commit_days(root, 22);

    assert_eq!((gone.ends_with(".1"), made), (true, gone.replace(".1", ".2")));
}

/// The version gone back from is dropped by a backfill, whose version has the older day, before an update comes to its
/// day again.
#[test]
fn a_name_is_not_given_again_after_history_was_added_in_between() {
    let dir = TempDir::new("names-backfill");
    let root = dir.path();
    commit_days(root, 20);
    let gone = commit_days(root, 21);
    act(root, Action::Use, 1, NOW).unwrap();
    commit_days(root, 20);
    assert_eq!(on_disk(root), [1, 3]);

    let made = commit_days(root, 21);

    assert_eq!((gone.ends_with(".1"), made), (true, gone.replace(".1", ".2")));
}

/// Version 3 adds history to 1, so that both end on the same day, and goes on from the time the user went back to 1.
#[test]
fn going_back_to_a_version_made_since_keeps_what_it_was_made_after() {
    let dir = TempDir::new("back-to-made-since");
    let root = dir.path();
    commit_days(root, 20);
    commit_days(root, 21);
    act(root, Action::Use, 1, NOW).unwrap();
    commit_days(root, 20);
    commit_days(root, 21);
    act(root, Action::Use, 3, NOW + 60).unwrap();
    let m = read_manifest(root).unwrap().unwrap();
    assert_eq!(
        m.rollbacks_of(3).map(|r| (r.to, r.last_id)).collect::<Vec<_>>(),
        [(1, 2), (3, 4)]
    );
    assert!(!m.is_built_on(3, 2));
}

/// Answers downloaded until the first time are still from before it.
#[test]
fn a_clock_set_back_between_two_times_to_the_same_version_keeps_the_later_one() {
    let dir = TempDir::new("back-clock");
    let root = dir.path();
    commit_days(root, 20);
    commit_days(root, 21);
    act(root, Action::Use, 1, NOW).unwrap();
    commit_days(root, 21);
    act(root, Action::Use, 1, NOW - 60).unwrap();
    let m = read_manifest(root).unwrap().unwrap();
    let at: Vec<_> = m
        .rollbacks_of(1)
        .map(|r| crate::date::parse_timestamp(&r.at).unwrap())
        .collect();
    assert_eq!(at, [NOW, NOW - 60]);
}

/// As a manifest written before names were recorded; the older version has the higher number, as an export may.
#[test]
fn the_names_on_the_disk_count_where_the_manifest_has_none() {
    let dir = TempDir::new("names-older");
    let root = dir.path();
    let first = commit_days(root, 20);
    commit_days(root, 20);
    let path = root.join("versions/1.json");
    let doc = fs::read_to_string(&path).unwrap();
    fs::write(&path, doc.replace(&first, &first.replace(".1", ".5"))).unwrap();
    let mut manifest: Value = serde_json::from_slice(&fs::read(root.join("manifest.json")).unwrap()).unwrap();
    manifest.as_object_mut().unwrap().remove("names").expect("names");
    fs::write(root.join("manifest.json"), manifest.to_string()).unwrap();

    let next = commit_days(root, 20);

    assert_eq!((first.ends_with(".1"), next), (true, first.replace(".1", ".6")));
}

#[test]
fn names_of_days_before_the_oldest_kept_version_are_forgotten() {
    let mut sim = four("names-old");
    let days = |sim: &Sim| sim.manifest().names.len();
    assert_eq!(days(&sim), 10, "from version 1's day on");
    sim.days(5); // day 14: version 8 is reliable, version 1 gone
    assert_eq!((sim.manifest().kept().first().copied(), days(&sim)), (Some(8), 8));
}

// ------------------------------------------------------------------ going back

/// Of each time the user went back: to, last_id and the versions that go on from it.
fn rollbacks(m: &Manifest) -> Vec<(u64, u64, Vec<u64>)> {
    let of = |r: &Rollback| (r.to, r.last_id, r.versions.iter().copied().collect());
    m.rollbacks.iter().map(of).collect()
}

#[test]
fn going_back_is_recorded_for_the_versions_that_go_on_from_there() {
    let mut sim = four("back-recorded");
    act(sim.root(), Action::Use, 9, sim.at(9, 22)).unwrap();
    let recorded = sim.manifest().rollbacks;
    let expected = Rollback {
        to: 9,
        last_id: 10,
        after: sim.last_day(9),
        at: crate::date::timestamp(sim.at(9, 22)),
        versions: [9].into(),
    };
    assert_eq!(recorded, [expected]);

    sim.days(2);
    assert_eq!(
        rollbacks(&sim.manifest()),
        [(9, 10, vec![11, 12])],
        "9 is no longer kept"
    );
}

/// The days of 10 are not in 9 either.
#[test]
fn going_on_to_a_version_between_the_two_is_going_back_too() {
    let sim = four("between");
    for (n, (action, version)) in [(Action::MarkReliable, 9), (Action::Use, 8), (Action::Use, 9)]
        .into_iter()
        .enumerate()
    {
        act(sim.root(), action, version, sim.at(9, 21 + n as i64)).unwrap();
    }
    assert_eq!(rollbacks(&sim.manifest()), [(8, 10, vec![8]), (9, 10, vec![9])]);
}

#[test]
fn undoing_it_leaves_nothing_recorded_for_the_version_gone_back_from() {
    let mut sim = four("back-undone");
    act(sim.root(), Action::Use, 9, sim.at(9, 22)).unwrap();

    act(sim.root(), Action::Use, 10, sim.at(9, 23)).unwrap();

    assert_eq!(sim.manifest().rollbacks_of(10).count(), 0);
    sim.days(1);
    assert_eq!(sim.manifest().rollbacks_of(11).count(), 0, "nor for one made from it");
}

/// 10 is bad: back to 9, and 11 made from it. Then back to 1 and that undone: 11 still goes on from 9.
#[test]
fn going_further_back_and_undoing_that_keeps_the_earlier_time() {
    let mut sim = four("back-further");
    act(sim.root(), Action::Use, 9, sim.at(9, 22)).unwrap();
    sim.days(1);
    act(sim.root(), Action::Use, 1, sim.at(10, 22)).unwrap();
    act(sim.root(), Action::Use, 11, sim.at(10, 23)).unwrap();

    let m = sim.manifest();
    let of_11: Vec<_> = m.rollbacks_of(11).map(|r| (r.to, r.last_id)).collect();

    assert_eq!(of_11, [(9, 10)]);
}

/// Back to the same version again and again: the last time says all the earlier ones did.
#[test]
fn a_time_goes_once_the_user_goes_back_to_that_version_again() {
    let mut sim = four("back-covered");
    act(sim.root(), Action::MarkReliable, 1, sim.at(9, 21)).unwrap();
    for _ in 0..4 {
        act(sim.root(), Action::Use, 1, sim.at(sim.day, 0)).unwrap();
        sim.days(2);
    }
    act(sim.root(), Action::Use, 1, sim.at(sim.day, 0)).unwrap();
    let last_id = sim.manifest().last_id;
    for version in [last_id, 1] {
        act(sim.root(), Action::Use, version, sim.at(sim.day, 0)).unwrap(); // in the same second
    }
    assert_eq!(rollbacks(&sim.manifest())[1..], [(1, last_id, vec![1])]);
    assert_eq!(
        sim.manifest().rollbacks.len(),
        2,
        "that of the version gone back from, and this one"
    );
}

#[test]
fn a_version_is_built_on_the_older_ones_but_those_gone_back_behind() {
    let mut sim = four("built-on");
    let on = |sim: &Sim, id, older| sim.manifest().is_built_on(id, older);
    act(sim.root(), Action::Use, 8, sim.at(9, 20)).unwrap();
    act(sim.root(), Action::Use, 10, sim.at(9, 20)).unwrap();
    assert_eq!((on(&sim, 10, 9), on(&sim, 8, 7)), (true, true), "that was undone");
    act(sim.root(), Action::MarkReliable, 10, sim.at(9, 21)).unwrap(); // kept, to come back to
    act(sim.root(), Action::Use, 8, sim.at(9, 22)).unwrap();
    sim.days(1); // 11, made from 8
    assert_eq!(
        (on(&sim, 11, 8), on(&sim, 11, 10), on(&sim, 8, 11)),
        (true, false, false)
    );
    act(sim.root(), Action::Use, 10, sim.at(10, 22)).unwrap();
    assert!(!on(&sim, 11, 10), "11 is still there, made from 8");
    sim.days(1); // 12, made from 10
    assert_eq!((on(&sim, 12, 10), on(&sim, 12, 11)), (true, false));
    sim.days(1); // 13, made from 12
    assert_eq!(
        (on(&sim, 13, 12), on(&sim, 13, 10), on(&sim, 13, 11)),
        (true, true, false),
        "12 came after the user had gone back"
    );
}

/// 3 is made from 1, to which the user went back from 2: 2 and 3 have the stocks of 1, and each one of its own.
#[test]
fn a_version_has_the_code_axis_of_each_it_is_built_on_and_of_no_other() {
    let dir = TempDir::new("axes-apart");
    let (root, base) = (dir.path(), Sample::new(3));
    base.commit(root, "first_build");
    base.with("920001.BJ").commit(root, "extend");
    act(root, Action::MarkReliable, 2, NOW).unwrap();
    act(root, Action::Use, 1, NOW).unwrap();
    base.with("920002.BJ").commit(root, "extend");
    let report = validate(root);
    assert_eq!(BTreeSet::from_iter(report.versions.clone()), BTreeSet::from([1, 2, 3]));
    clean(&report);

    rewrite(root, &role(root, "axis/codes"), |bytes| {
        let codes = bytes.len() - 16 * CODES.len();
        bytes[codes..].rotate_left(16);
    });
    let report = validate(root);
    let of_the_axis = report.errors().filter(|problem| problem.message.contains("code axis"));
    let apart: Vec<&str> = of_the_axis.map(|problem| problem.path.as_str()).collect();
    assert_eq!(apart, ["versions/2.json", "versions/3.json"], "{report}");
}

#[test]
fn a_rollback_without_a_time_or_a_day_and_a_name_without_a_date_are_errors() {
    let sim = four("remembered-wrong");
    act(sim.root(), Action::Use, 9, sim.at(9, 22)).unwrap();
    clean(&validate(sim.root()));
    let path = sim.root().join("manifest.json");
    let sound: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    type Spoil = fn(&mut Value);
    let wrong: [Spoil; 4] = [
        |m| m["rollbacks"][0]["at"] = "yesterday".into(),
        |m| m["rollbacks"][0]["after"] = "Friday".into(),
        |m| m["names"]["20261131"] = 1.into(),
        |m| m["names"]["20261130"] = 0.into(),
    ];
    for (n, spoil) in wrong.iter().enumerate() {
        let mut manifest = sound.clone();
        spoil(&mut manifest);
        fs::write(&path, manifest.to_string()).unwrap();
        assert!(!validate(sim.root()).ok(), "case {n}");
    }
}
