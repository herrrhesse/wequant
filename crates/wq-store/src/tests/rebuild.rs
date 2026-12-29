//! manifest.json made anew from the version files: the roles come back as they were, a damaged version is told and
//! passed over, and where it cannot be done nothing changes.

use super::changes::{four, on_the_disk, own_file};
use super::*;
use crate::rebuild_manifest;

fn roles(m: &crate::version::Manifest) -> (u64, Option<u64>, Option<u64>, Option<u64>) {
    (m.current, m.previous, m.candidate(), m.reliable())
}

fn change_byte(path: &Path) {
    let mut bytes = fs::read(path).unwrap();
    let middle = bytes.len() / 2;
    bytes[middle] ^= 1;
    fs::write(path, bytes).unwrap();
}

#[test]
fn a_manifest_gone_or_damaged_comes_back_with_the_same_roles() {
    for left in ["gone", "", "{\"format\": 2, \"curr"] {
        let mut sim = four("rebuild");
        let path = sim.root().join("manifest.json");
        match left {
            "gone" => fs::remove_file(&path).unwrap(),
            text => fs::write(&path, text).unwrap(),
        }
        let before = on_the_disk(sim.root());
        let now = sim.at(sim.day, 9);
        let seen = rebuild_manifest(sim.root(), now, |_| false).unwrap();
        assert_eq!(on_the_disk(sim.root()), before, "only looked at");
        let made = rebuild_manifest(sim.root(), now, |_| true).unwrap();
        assert_eq!(made.manifest, seen.manifest);
        assert_eq!(roles(&sim.manifest()), (10, Some(9), Some(8), Some(1)), "{left:?}");
        assert!(made.found.iter().all(|version| version.problem.is_none()));
        clean(&validate(sim.root()));
        let copy = made.copy.map(|name| fs::read_to_string(sim.root().join(name)).unwrap());
        assert_eq!(copy.as_deref(), (left != "gone").then_some(left));
        assert_eq!(sim.update(&[]), 11);
    }
}

/// An error the first build recorded is in every later version. Of 2 and 9 the version before is gone, so nothing shows
/// that the error was no new one of theirs, but that they are still there.
#[test]
fn versions_with_errors_from_before_them_come_back_with_their_roles() {
    let mut sim = Sim::new("rebuild-errors");
    sim.update(&[error_issue("2023-12-01")]);
    sim.days(10);
    let before = roles(&sim.manifest());
    assert_eq!(before, (11, Some(10), Some(9), Some(2)));
    fs::remove_file(sim.root().join("manifest.json")).unwrap();
    rebuild_manifest(sim.root(), sim.at(sim.day, 9), |_| true).unwrap();
    assert_eq!(roles(&sim.manifest()), before);
}

#[test]
fn a_damaged_newest_version_is_told_and_the_one_before_it_is_used() {
    type Damage = fn(&Path) -> PathBuf;
    let damages: [(&str, Damage); 3] = [
        ("a file gone", |root| {
            let path = own_file(root, 10);
            fs::remove_file(&path).unwrap();
            path
        }),
        ("a byte changed", |root| {
            let path = own_file(root, 10);
            change_byte(&path);
            path
        }),
        ("its record cut", |root| {
            let path = root.join("versions/10.json");
            fs::write(&path, "{").unwrap();
            path
        }),
    ];
    for (damage, apply) in damages {
        let mut sim = four("rebuild-older");
        let name = read_version(sim.root(), 10).unwrap().name;
        let broken = apply(sim.root());
        fs::remove_file(sim.root().join("manifest.json")).unwrap();
        let made = rebuild_manifest(sim.root(), sim.at(sim.day, 9), |_| true).unwrap();
        let problem = made.found[0].problem.as_ref().expect(damage);
        assert_eq!(
            (made.found[0].id, sim.root().join(&problem.path)),
            (10, broken),
            "{damage}"
        );
        let m = sim.manifest();
        assert_eq!((m.current, m.reliable(), m.last_id), (9, Some(1), 10), "{damage}");
        assert_eq!(on_disk(sim.root()), [1, 8, 9, 10], "nothing is deleted");
        // the next version takes neither its number nor, where that is known, its name
        assert_eq!(sim.commit(&[]), 11);
        if damage != "its record cut" {
            assert_ne!(read_version(sim.root(), 11).unwrap().name, name);
        }
    }
}

#[test]
fn where_no_version_is_whole_or_one_is_a_newer_wequant_s_nothing_changes() {
    let sim = four("rebuild-none");
    fs::remove_file(sim.root().join("manifest.json")).unwrap();
    let newer = sim.root().join("versions/8.json");
    let text = fs::read_to_string(&newer).unwrap();
    fs::write(&newer, text.replacen("\"format\": ", "\"format\": 9", 1)).unwrap();
    let before = on_the_disk(sim.root());
    let refused = rebuild_manifest(sim.root(), sim.at(20, 9), |_| true);
    assert!(matches!(refused, Err(Error::OtherFormat { .. })), "{refused:?}");
    assert_eq!(on_the_disk(sim.root()), before);

    fs::write(&newer, text).unwrap();
    for id in on_disk(sim.root()) {
        change_byte(&own_file(sim.root(), id));
    }
    let before = on_the_disk(sim.root());
    let made = rebuild_manifest(sim.root(), sim.at(20, 9), |_| true).unwrap();
    assert!(made.manifest.is_none() && made.found.iter().all(|version| version.problem.is_some()));
    assert_eq!(on_the_disk(sim.root()), before);
}

/// Version 4 was made from 2, which its record says; 3, gone back from, was kept as the user's reliable one, which only
/// manifest.json said.
#[test]
fn a_version_gone_back_from_gets_no_role_and_stays_until_the_next_commit() {
    let mut sim = Sim::new("rebuild-back");
    sim.days(3);
    act(sim.root(), Action::MarkReliable, 3, sim.at(3, 1)).unwrap();
    act(sim.root(), Action::Use, 2, sim.at(3, 2)).unwrap();
    assert_eq!(sim.commit(&[]), 4);
    assert_eq!(sim.manifest().reliable(), Some(3));
    fs::remove_file(sim.root().join("manifest.json")).unwrap();
    rebuild_manifest(sim.root(), sim.at(4, 9), |_| true).unwrap();
    let m = sim.manifest();
    assert_eq!((m.current, m.previous), (4, Some(2)));
    assert!(m.is_built_on(4, 2) && !m.is_built_on(4, 3));
    assert!(on_disk(sim.root()).contains(&3) && !m.kept().contains(&3));
    sim.commit(&[]);
    assert!(!on_disk(sim.root()).contains(&3));
}
