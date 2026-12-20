//! The wall clock and the local calendar date used for presets and releases.

use crate::Timestamp;

pub fn now() -> Timestamp {
    std::time::SystemTime::now().into()
}

pub fn local_date() -> String {
    let now = now();
    let seconds = now.unix_seconds() as libc::time_t;
    let mut date = std::mem::MaybeUninit::<libc::tm>::uninit();
    // SAFETY: both pointers are valid for the call. localtime_r initializes
    // the caller's tm on success, and returns null on failure.
    let result = unsafe { libc::localtime_r(&seconds, date.as_mut_ptr()) };
    if result.is_null() {
        return now.date();
    }
    // SAFETY: localtime_r returned the initialized output pointer.
    let date = unsafe { date.assume_init() };
    format!(
        "{:04}-{:02}-{:02}",
        date.tm_year + 1900,
        date.tm_mon + 1,
        date.tm_mday
    )
}
