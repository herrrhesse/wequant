//! A run's record read and written again.

mod common;

use std::fs;

use common::{frames, homes};
use wq_core::record::parts;
use wq_service::runs::Archive;
use wq_store::RecordFile;

/// Nothing of a run is lost in its record: the tables read from it make the same bytes again.
#[test]
fn the_tables_of_a_record_make_the_same_record_again() {
    let home = homes::demo("records");
    let archive = Archive::new(&home);
    let runs: Vec<_> = fs::read_dir(home.join("runs"))
        .unwrap()
        .map(|run| run.unwrap().path())
        .collect();
    assert_eq!(runs.len(), 5);
    for path in runs {
        let run = archive.open(path.file_stem().unwrap().to_str().unwrap()).unwrap();
        let made = parts(&frames(run.tables().unwrap())).unwrap();
        let file = RecordFile::open(&path).unwrap();
        let tables = file.parts().iter().filter(|part| !part.name.ends_with(".json"));
        let there: Vec<_> = tables
            .map(|part| (part.name.as_str(), file.part(&part.name).unwrap().unwrap().into_owned()))
            .collect();
        assert!(made == there, "{}", path.display());
    }
}
