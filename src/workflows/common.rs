//! What the workflows share: the log level of a `Log` effect, what follows an
//! MFA code AWS rejects or an empty session cache, and why a workflow stopped.
use crate::domain::functions::error_mapping::StsErrorKind;

#[derive(Debug, Clone, Copy)]
pub enum LogLevel {
    Debug,
    Info,
    Warn,
}

/// Where an MFA code came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MfaCodeSource {
    /// 1Password: it answers the same code until the next TOTP window.
    Provider,
    /// A person typed it, on the terminal or in the home screen's dialog.
    Person,
}

/// The MFA code a request carries: where it came from, and how many codes of
/// this run AWS rejected before it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SentCode {
    pub source: MfaCodeSource,
    pub rejected_before: u8,
}

/// How a run gets the code that follows a rejected one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NextCode {
    /// Read it once the next TOTP window has begun.
    InTheNextWindow,
    /// Ask the person again at once: they see for themselves when the code
    /// changes, and a mistyped one needs no wait.
    AskedAgain,
}

impl SentCode {
    /// What follows when AWS rejects this code; `None` ends the run. The
    /// provider gets one more code, a person two.
    pub fn after_rejection(self) -> Option<NextCode> {
        match self.source {
            MfaCodeSource::Provider if self.rejected_before == 0 => Some(NextCode::InTheNextWindow),
            MfaCodeSource::Person if self.rejected_before < 2 => Some(NextCode::AskedAgain),
            MfaCodeSource::Provider | MfaCodeSource::Person => None,
        }
    }
}

/// What a run does where the session cache has nothing for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WithoutSession {
    /// Ask for a code. AWS rejected this many before it.
    AskForCode { rejected: u8 },
    /// End with what AWS said of the last code.
    Fail { error: String },
}

/// Why the workflow stopped; the shell maps this to an error code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FailureKind {
    /// The profile cannot be assumed as configured (for example no role ARN).
    InvalidProfile,
    /// The MFA provider returned an error.
    Mfa,
    /// STS rejected GetSessionToken or AssumeRole.
    Sts(StsErrorKind),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[rstest::rstest]
    #[case(MfaCodeSource::Provider, 0, Some(NextCode::InTheNextWindow))]
    #[case(MfaCodeSource::Provider, 1, None)]
    #[case(MfaCodeSource::Person, 0, Some(NextCode::AskedAgain))]
    #[case(MfaCodeSource::Person, 1, Some(NextCode::AskedAgain))]
    #[case(MfaCodeSource::Person, 2, None)]
    fn a_rejected_code_is_followed_by_a_bounded_number_of_others(
        #[case] source: MfaCodeSource,
        #[case] rejected_before: u8,
        #[case] expected: Option<NextCode>,
    ) {
        let code = SentCode {
            source,
            rejected_before,
        };
        assert_eq!(code.after_rejection(), expected);
    }
}
