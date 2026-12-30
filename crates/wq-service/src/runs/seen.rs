//! What a process keeps of the records it has listed, so that the page of 3,000 runs does not read each file every
//! time: nearly all of them never change. In memory only, and for that page only: what opens, compares or deletes a run
//! reads its file.

use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime};

use super::{Archive, Found, Listed, NotRead, Summary};

/// Some drives note times by 2 seconds: a file may be written again this soon and have the same.
const SETTLED: Duration = Duration::from_secs(3);

/// What tells that a file is the one that was read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Written {
    bytes: u64,
    modified: SystemTime,
}

impl Written {
    /// Whether a file written again since would have another time.
    pub fn is_settled(&self, now: SystemTime) -> bool {
        now.duration_since(self.modified).is_ok_and(|age| age > SETTLED)
    }
}

impl Found {
    /// None where the system does not say when it was.
    fn written(&self) -> Option<Written> {
        let bytes = self.bytes;
        self.modified.map(|modified| Written { bytes, modified })
    }
}

/// The records of the runs folder listed last.
#[derive(Default)]
pub struct Seen(Mutex<Option<Arc<Folder>>>);

struct Folder {
    root: PathBuf,
    records: HashMap<String, Read>,
}

struct Read {
    written: Written,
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
    /// What tells that the file of the run id is the one that was read; None without a file, or where the system does
    /// not say.
    pub fn written(&self, id: &str) -> Option<Written> {
        let about = fs::metadata(self.path(id)).ok()?;
        let (bytes, modified) = (about.len(), about.modified().ok()?);
        Some(Written { bytes, modified })
    }

    /// As listed, but a record in seen is read again only where its file has another length or time by now. One that
    /// the system does not let be read any more stays as it was, for its file is the same: what opens it says why it
    /// does not. What did not read is read every time: the system may let it be read by then, and neither changes.
    pub fn listed_again(&self, seen: &Seen, now: SystemTime) -> Result<Listed, NotRead> {
        let before = seen.folder().clone().filter(|folder| folder.root == self.root);
        let known = |file: &Found| {
            let read = before.as_ref()?.records.get(&file.name)?;
            (Some(&read.written) == file.written().as_ref()).then(|| Arc::clone(&read.run))
        };
        let mut records = HashMap::new();
        let listed = self.list(|file| {
            let run = known(file).map_or_else(|| self.read(file), Ok)?;
            if let Some(written) = file.written().filter(|written| written.is_settled(now)) {
                let run = Arc::clone(&run);
                records.insert(file.name.clone(), Read { written, run });
            }
            Ok(run)
        })?;
        let root = self.root.clone();
        *seen.folder() = Some(Arc::new(Folder { root, records }));
        Ok(listed)
    }
}
