//! What came of asking the person at this Mac whether an agent's call may go through.

use serde::{Deserialize, Serialize};
use strum::IntoStaticStr;

/// How long the question stays on the screen.
pub const ANSWER_SECONDS: u32 = 60;

/// Only `Yes` lets a call through. The audit log keeps the name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, IntoStaticStr, Serialize, Deserialize)]
#[strum(serialize_all = "snake_case")]
#[serde(rename_all = "snake_case")]
pub enum Answer {
    Yes,
    No,
    Timeout,
    /// `kurama mcp` made the call: a remote client opens no dialog here.
    Mcp,
    /// The session has no screen, as one of SSH.
    NoScreen,
    Locked,
    NoPassword,
    NotAMac,
    /// macOS did not show the question or took it away.
    NotShown,
    /// The dialog has no room for what a person has to see of the question.
    TooLong,
}

impl Answer {
    pub fn as_str(self) -> &'static str {
        self.into()
    }

    /// Said behind what the policy refuses.
    pub fn reason(self) -> &'static str {
        match self {
            Self::Yes => "the person at this Mac agreed",
            Self::No => "the person at this Mac did not agree",
            Self::Timeout => "the person at this Mac did not answer within 60 seconds",
            Self::Mcp => "a call through `kurama mcp` asks nobody",
            Self::NoScreen => {
                "nobody could be asked, because this session has no screen, as over SSH"
            }
            Self::Locked => "nobody could be asked, because the screen is locked",
            Self::NoPassword => {
                "nobody could be asked, because the user of this Mac has no password"
            }
            Self::NotAMac => {
                "nobody could be asked, because kurama asks with Touch ID, which only a Mac has"
            }
            Self::NotShown => {
                "nobody could be asked, because macOS did not show the question or took it away"
            }
            Self::TooLong => {
                "nobody was asked, because macOS shows 512 characters and the question needs more"
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_the_one_of_the_log_and_the_timeout_says_how_long_it_was() {
        for answer in [Answer::Yes, Answer::NotAMac] {
            assert_eq!(serde_json::to_value(answer).unwrap(), answer.as_str());
        }
        let limit = format!("within {ANSWER_SECONDS} seconds");
        assert!(Answer::Timeout.reason().ends_with(&limit));
    }
}
