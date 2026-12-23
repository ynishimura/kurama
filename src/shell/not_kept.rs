//! What a person reads when a run keeps no session or token: the lines of `login` and `status`, and the one warning of a store that failed.

use std::sync::atomic::{AtomicBool, Ordering};

use crate::console::progress;
use crate::domain::types::NotKept;

/// Tell the person that `what` is not kept, for the source `name`.
pub fn report_not_kept(what: &str, reason: NotKept, name: &str) {
    progress!("# {what} ({reason})");
    progress!("# Next: {}", reason.next_step(name));
}

static WARNED: AtomicBool = AtomicBool::new(false);

/// A run goes on with a session or token it cannot keep. That is news only
/// to a person who asked for a store that then failed, and once per process:
/// what failed for one entry fails for the next.
pub fn log_not_kept(reason: NotKept) {
    if reason.is_failure() && !WARNED.swap(true, Ordering::Relaxed) {
        tracing::warn!(
            "sessions and tokens are used for this run only: {reason}; {}",
            reason.next_step("<name>")
        );
    } else {
        tracing::debug!("nothing is kept for the next run: {reason}");
    }
}
