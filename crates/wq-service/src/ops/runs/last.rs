//! The run opened last stays in memory. A run of 300 stocks traded every day for 15 years takes seconds to read, and
//! its page asks for its orders and days one after the other. No other run is kept, and no file held open.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::SystemTime;

use super::opened::Opened;
use crate::runs::{Archive, NotRead, Written};

static LAST: Mutex<Option<Last>> = Mutex::new(None);

struct Last {
    path: PathBuf,
    written: Written,
    run: Arc<Opened>,
}

/// Keeps none, before what needs much memory itself.
pub fn let_go() {
    let run = LAST.lock().unwrap_or_else(PoisonError::into_inner).take();
    drop(run); // not under the lock: a large one takes a while
}

/// The run id, its record checked: the one kept where its file is the same still.
pub fn open(archive: &Archive, id: &str, now: SystemTime) -> Result<Arc<Opened>, NotRead> {
    let last = || LAST.lock().unwrap_or_else(PoisonError::into_inner);
    let (path, written) = (archive.path(id), archive.written(id));
    let is_same = |last: &&Last| last.path == path && Some(&last.written) == written.as_ref();
    if let Some(found) = last().as_ref().filter(is_same) {
        return Ok(Arc::clone(&found.run));
    }
    let run = Arc::new(archive.load(id).and_then(Opened::of)?); // never under the lock: a drive may not answer
    *last() = written.filter(|written| written.is_settled(now)).map(|written| Last {
        path,
        written,
        run: Arc::clone(&run),
    });
    Ok(run)
}
