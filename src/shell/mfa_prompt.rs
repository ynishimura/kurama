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
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::io::Errno;
use tokio::sync::oneshot;

use crate::console::{ask, may_ask};
use crate::ports::StsOperations;
use crate::ports::mfa::{MfaError, MfaProvider};
use crate::shell::tui::terminal::can_ask_a_person;

/// Why a person is asked again, here and in the home screen's dialog.
pub const CODE_REJECTED: &str = "AWS did not accept that code; each code works once.";

/// How long a question that was given up can wait for a line yet.
const A_MOMENT: Timespec = Timespec {
    tv_sec: 0,
    tv_nsec: 50_000_000,
};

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

/// The line the person types; `None` when they end the input or the terminal
/// cannot be read. The read has a thread of its own, so Ctrl-C ends the run.
async fn read_answer() -> Option<String> {
    let (sender, answer) = oneshot::channel();
    std::thread::spawn(move || {
        let stdin = std::io::stdin();
        loop {
            let typed = poll(&mut [PollFd::new(&stdin, PollFlags::IN)], Some(&A_MOMENT));
            // Ctrl-C led back to the home screen: the keys are for that now.
            if sender.is_closed() {
                return;
            }
            if !matches!(typed, Ok(0) | Err(Errno::INTR)) {
                break;
            }
        }
        let mut line = String::new();
        let ended = stdin.read_line(&mut line).is_ok() && line.ends_with('\n');
        let _ = sender.send(ended.then_some(line));
    });
    let line = answer.await.expect("the thread sends what it read");
    if line.is_none() {
        // No Enter ended the question's line.
        ask("\n");
    }
    line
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
