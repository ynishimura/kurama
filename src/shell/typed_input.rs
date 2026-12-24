//! Reads the answer to a question of the command line, a key or an MFA code.
//!
//! The read has a thread of its own, so Ctrl-C ends the run. Where that leads
//! back to the home screen the thread is gone a moment later, and takes none
//! of the keys that are for the screen.

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::io::Errno;
use tokio::sync::oneshot;
use zeroize::Zeroizing;

/// An answer is some hundred bytes; the buffer does not move while it is
/// filled, which would leave a copy behind.
const ROOM: usize = 64 * 1024;

/// How long a question that was given up can wait for a key yet.
const A_MOMENT: Timespec = Timespec {
    tv_sec: 0,
    tv_nsec: 50_000_000,
};

/// What the person types until `add`, which gets the answer so far and the
/// next bytes, says that it is complete, or until the input ends.
pub async fn read_typed(add: fn(&mut Vec<u8>, &[u8]) -> bool) -> Zeroizing<Vec<u8>> {
    let (sender, typed) = oneshot::channel();
    std::thread::spawn(move || {
        let mut typed = Zeroizing::new(Vec::with_capacity(ROOM));
        let mut chunk = Zeroizing::new([0; 4096]);
        let stdin = std::io::stdin();
        loop {
            let ready = poll(&mut [PollFd::new(&stdin, PollFlags::IN)], Some(&A_MOMENT));
            // The question was given up: the keys are for someone else now.
            if sender.is_closed() {
                return;
            }
            if matches!(ready, Ok(0) | Err(Errno::INTR)) {
                continue;
            }
            // Not through `Stdin`, whose buffer would keep a copy.
            match rustix::io::read(&stdin, chunk.as_mut_slice()) {
                Ok(0) => break,
                Ok(length) if add(&mut typed, &chunk[..length]) => break,
                Ok(_) | Err(Errno::INTR) => {}
                Err(_) => break,
            }
        }
        let _ = sender.send(typed);
    });
    typed.await.expect("the thread sends what it read")
}
