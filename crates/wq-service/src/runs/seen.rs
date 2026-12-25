//! What a process keeps of the records it has listed, so that the page of 3,000 runs does not read each file every
//! time: nearly all of them never change. In memory only, and for that page only: what opens, compares or deletes a run
//! reads its file.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime};

use super::{Archive, Found, Listed, NotRead, Summary};

/// Some drives note times by 2 seconds: a file may be written again this soon and have the same.
const SETTLED: Duration = Duration::from_secs(3);

/// The records of the runs folder listed last.
#[derive(Default)]
pub struct Seen(Mutex<Option<Arc<Folder>>>);

struct Folder {
    root: PathBuf,
    records: HashMap<String, Read>,
}

struct Read {
    bytes: u64,
    modified: SystemTime,
    run: Arc<Summary>,
}

impl Seen {
    pub const fn new() -> Seen {
        Seen(Mutex::new(None))
    }

    /// Never held while a file is read: a drive that does not answer would stop the list of every other data root.
    fn folder(&self) -> MutexGuard<'_, Option<Arc<Folder>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Archive {
    /// As listed, but a record in seen is read again only where its file has another length or time by now. One that
    /// the system does not let be read any more stays as it was, for its file is the same: what opens it says why it
    /// does not. What did not read is read every time: the system may let it be read by then, and neither changes.
    pub fn listed_again(&self, seen: &Seen, now: SystemTime) -> Result<Listed, NotRead> {
        let before = seen.folder().clone().filter(|folder| folder.root == self.root);
        let known = |file: &Found| {
            let read = before.as_ref()?.records.get(&file.name)?;
            let same = read.bytes == file.bytes && Some(read.modified) == file.modified;
            same.then(|| Arc::clone(&read.run))
        };
        let is_settled = |time: &SystemTime| now.duration_since(*time).is_ok_and(|age| age > SETTLED);
        let mut records = HashMap::new();
        let listed = self.list(|file| {
            let run = known(file).map_or_else(|| self.read(file), Ok)?;
            if let Some(modified) = file.modified.filter(is_settled) {
                let (bytes, run) = (file.bytes, Arc::clone(&run));
                records.insert(file.name.clone(), Read { bytes, modified, run });
            }
            Ok(run)
        })?;
        let root = self.root.clone();
        *seen.folder() = Some(Arc::new(Folder { root, records }));
        Ok(listed)
    }
}
