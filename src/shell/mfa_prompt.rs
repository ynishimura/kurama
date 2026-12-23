//! Asks the person at the terminal for an MFA code when no provider has one.
//!
//! The question goes to stderr, so stdout keeps only data. The terminal stays
//! in its normal mode, which hands over one line per read: what follows the
//! answer is still there for the command `exec` starts. The code is echoed, as
//! a mistyped digit should be seen and a code that was used is worth nothing;
//! and with no mode to put back, a run that ends at the question leaves the
//! terminal as it was.

use std::sync::Arc;

use async_trait::async_trait;
use tokio::signal::unix::{SignalKind, signal};
use tokio::sync::oneshot;

use crate::console::{ask, may_ask};
use crate::ports::StsOperations;
use crate::ports::mfa::{MfaError, MfaProvider};
use crate::shell::tui::terminal::can_ask_a_person;

/// Why a person is asked again, here and in the home screen's dialog.
pub const CODE_REJECTED: &str = "AWS did not accept that code; each code works once.";

/// The person at the terminal, as a source of MFA codes. It has none when
/// the run may not ask or nothing is typed.
pub struct TerminalPrompt {
    /// Reads the keys the request with the code is signed with.
    pub sts: Arc<dyn StsOperations>,
}

#[async_trait]
impl MfaProvider for TerminalPrompt {
    async fn get_token(
        &self,
        mfa_serial: &str,
        rejected: bool,
    ) -> Result<Option<String>, MfaError> {
        if !can_ask_a_person() || !may_ask() {
            return Ok(None);
        }
        let keys = self.sts.read_signing_keys().await;
        keys.map_err(MfaError::SigningKeys)?;
        let question = format!("MFA code for {mfa_serial}: ");
        if rejected {
            ask(&format!("{CODE_REJECTED} "));
        }
        ask(&question);
        loop {
            match parse_answer(read_answer().await.as_deref()) {
                Answer::Code(code) => return Ok(Some(code)),
                Answer::Nothing => return Ok(None),
                Answer::NotACode => ask(&format!("A code is six digits. {question}")),
            }
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Answer {
    Code(String),
    Nothing,
    NotACode,
}

/// The code in a typed line, wherever it holds spaces: authenticator apps
/// show `123 456`, and a paste keeps them.
fn parse_answer(line: Option<&str>) -> Answer {
    let code: String = line.unwrap_or_default().split_whitespace().collect();
    if code.is_empty() {
        Answer::Nothing
    } else if code.len() == 6 && code.bytes().all(|byte| byte.is_ascii_digit()) {
        Answer::Code(code)
    } else {
        Answer::NotACode
    }
}

/// The line the person types; `None` when they end the input, press Ctrl-C
/// in a command that catches it, or the terminal cannot be read.
///
/// The read has a thread of its own. `spawn_blocking` would keep a run that
/// stopped waiting from exiting until Enter is pressed.
async fn read_answer() -> Option<String> {
    let (sender, answer) = oneshot::channel();
    std::thread::spawn(move || {
        let mut line = String::new();
        let ended = std::io::stdin().read_line(&mut line).is_ok() && line.ends_with('\n');
        let _ = sender.send(ended.then_some(line));
    });
    let line = tokio::select! {
        line = answer => line.expect("the thread sends what it read"),
        () = caught_interrupt() => None,
    };
    if line.is_none() {
        // No Enter ended the question's line.
        ask("\n");
    }
    line
}

/// Returns on Ctrl-C in a command that catches it (`db`, `data`), so it can
/// close what it opened. In every other command Ctrl-C ends kurama itself,
/// and listening here would take that away from the rest of the run.
async fn caught_interrupt() {
    if !catches_interrupts() {
        return std::future::pending().await;
    }
    if let Ok(mut interrupt) = signal(SignalKind::interrupt()) {
        interrupt.recv().await;
    }
}

fn catches_interrupts() -> bool {
    let mut action = std::mem::MaybeUninit::<libc::sigaction>::uninit();
    // SAFETY: with no new action given, sigaction only writes the current one
    // to the pointer, which is valid for the call.
    let read = unsafe { libc::sigaction(libc::SIGINT, std::ptr::null(), action.as_mut_ptr()) };
    // SAFETY: sigaction succeeded, so it initialized the action.
    read == 0
        && !matches!(
            unsafe { action.assume_init() }.sa_sigaction,
            libc::SIG_DFL | libc::SIG_IGN
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[rstest::rstest]
    #[case(Some("123456"), Answer::Code("123456".into()))]
    #[case(Some("  123 456 \n"), Answer::Code("123456".into()))]
    #[case(Some("\n"), Answer::Nothing)]
    #[case(Some("   \n"), Answer::Nothing)]
    #[case(None, Answer::Nothing)]
    #[case(Some("12345"), Answer::NotACode)]
    #[case(Some("1234567"), Answer::NotACode)]
    #[case(Some("12a456"), Answer::NotACode)]
    #[case(Some("123\u{ff14}56"), Answer::NotACode)]
    fn an_answer_is_six_digits_wherever_it_holds_spaces(
        #[case] line: Option<&str>,
        #[case] expected: Answer,
    ) {
        assert_eq!(parse_answer(line), expected);
    }
}
