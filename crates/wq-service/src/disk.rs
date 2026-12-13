//! The free space of a disk (Python's shutil.disk_usage), which std cannot tell: statvfs on Unix, GetDiskFreeSpaceExW
//! on Windows.

use std::io;
use std::path::Path;

/// The bytes the user may still write on the disk of path's nearest existing folder (path, or a parent of it); None
/// when the system does not say.
pub fn free_bytes(path: &Path) -> Option<u64> {
    let existing = path.ancestors().find(|folder| folder.is_dir())?;
    free(existing).ok()
}

#[cfg(unix)]
fn free(folder: &Path) -> io::Result<u64> {
    let found = rustix::fs::statvfs(folder)?;
    Ok(found.f_bavail.saturating_mul(found.f_frsize))
}

#[cfg(windows)]
#[allow(unsafe_code)]
fn free(folder: &Path) -> io::Result<u64> {
    use std::os::windows::ffi::OsStrExt;

    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;

    let name: Vec<u16> = folder.as_os_str().encode_wide().chain([0]).collect();
    let mut available = 0u64;
    // SAFETY: name is NUL-terminated UTF-16 that outlives the call, available is a u64 it may write, and the two
    // outputs it allows to be null are null.
    let done = unsafe {
        GetDiskFreeSpaceExW(
            name.as_ptr(),
            &mut available,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    if done == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(available)
}

#[cfg(not(any(unix, windows)))]
fn free(_: &Path) -> io::Result<u64> {
    Err(io::ErrorKind::Unsupported.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_not_made_yet_has_the_free_space_of_its_disk() {
        let missing = std::env::temp_dir().join("wq-disk-no-such-folder").join("deeper");
        assert!(free_bytes(&missing).is_some_and(|free| free > 0));
    }
}
