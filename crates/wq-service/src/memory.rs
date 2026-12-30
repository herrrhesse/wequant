//! Memory the program no longer uses. The C library of Linux keeps what is freed for later: after a large backtest that
//! is gigabytes, which other programs then lack. Windows and macOS take large blocks back as they are freed.

use std::time::Duration;

/// An operation that took less has not used enough to look for.
pub(crate) const LONG: Duration = Duration::from_millis(100);

/// Large blocks go back to the system as they are freed. For the program to call as it starts.
pub fn keep_little() {
    glibc::keep_little();
}

/// Gives the system what small blocks have left free.
pub(crate) fn give_back() {
    glibc::give_back();
}

#[cfg(all(target_os = "linux", target_env = "gnu"))]
#[allow(unsafe_code)]
mod glibc {
    use std::ffi::c_int;

    const M_MMAP_THRESHOLD: c_int = -3;
    /// In bytes. Left alone, the C library raises it to 32 MB, and what each thread frees below that it keeps.
    const LARGE: c_int = 4 << 20;

    unsafe extern "C" {
        fn mallopt(what: c_int, value: c_int) -> c_int;
        fn malloc_trim(pad: usize) -> c_int;
    }

    pub fn keep_little() {
        // SAFETY: a setting of malloc's, which any thread may change at any time.
        unsafe { mallopt(M_MMAP_THRESHOLD, LARGE) };
    }

    pub fn give_back() {
        // SAFETY: any thread may call it at any time; it touches only what nobody has allocated.
        unsafe { malloc_trim(0) };
    }
}

#[cfg(not(all(target_os = "linux", target_env = "gnu")))]
mod glibc {
    pub fn keep_little() {}
    pub fn give_back() {}
}
