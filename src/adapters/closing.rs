//! What the exit waits for, at most a moment (`shell/way_out.rs`): the end of
//! work that outlives its command or screen, because it takes the network or
//! another thread to close what it holds.

use std::sync::Mutex;
use std::time::Duration;

use tokio::task::JoinHandle;

static CLOSING: Mutex<Vec<JoinHandle<()>>> = Mutex::new(Vec::new());

/// Run `work` beside whatever comes next.
pub fn finish_before_exit(work: impl Future<Output = ()> + Send + 'static) {
    let task = tokio::spawn(work);
    let mut closing = CLOSING.lock().expect("nothing panics here");
    closing.retain(|task| !task.is_finished());
    closing.push(task);
}

/// Wait at most `limit` for all of it, and for what that leaves in turn.
pub async fn wait_for_closings(limit: Duration) {
    let next = || CLOSING.lock().expect("nothing panics here").pop();
    let _ = tokio::time::timeout(limit, async {
        while let Some(task) = next() {
            let _ = task.await;
        }
    })
    .await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Instant;

    #[tokio::test]
    #[serial_test::serial]
    async fn what_a_closing_leaves_is_waited_for_too() {
        let closed = Arc::new(AtomicBool::new(false));
        let mark = Arc::clone(&closed);
        finish_before_exit(async move {
            finish_before_exit(async move {
                tokio::time::sleep(Duration::from_millis(100)).await;
                mark.store(true, Ordering::SeqCst);
            });
        });
        wait_for_closings(Duration::from_secs(20)).await;
        assert!(closed.load(Ordering::SeqCst));
    }

    #[tokio::test]
    #[serial_test::serial]
    async fn a_closing_that_hangs_is_given_up() {
        let started = Instant::now();
        finish_before_exit(std::future::pending());
        wait_for_closings(Duration::from_millis(100)).await;
        assert!(started.elapsed() < Duration::from_secs(20));
    }
}
