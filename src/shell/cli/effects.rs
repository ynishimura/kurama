//! CLI effect types ("Effects as Data").
//!
//! Command handlers return a list of effects describing *what* to do; the
//! executor in `super::executor` performs the I/O. The planning functions are
//! pure and unit-tested without mocks.
//!
//! ```ignore
//! fn plan_profile_command(config: &ProfileCommandConfig) -> Vec<ProfileEffect> {
//!     vec![
//!         ProfileEffect::info("Loading profile..."),
//!         ProfileEffect::AssumeRole { readonly: false },
//!         ProfileEffect::OutputCredentials { output_format: OutputFormat::Shell },
//!     ]
//! }
//! ```

use crate::domain::{Credentials, OutputFormat, Profile};

/// Who gets the console sign-in URL. The URL signs its holder in, so it has
/// exactly one receiver and is never a progress line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConsoleHandoff {
    /// The browser the URL opener starts.
    Browser,
    /// stdout, for a browser on another machine (`--no-browser`).
    Stdout,
}

/// Effects of `env`, `exec` and `console`, in execution order:
/// AssumeRole -> OutputCredentials + PrintSuccess | ExecCommand | OpenAwsConsole.
#[derive(Debug, Clone)]
pub enum ProfileEffect {
    /// Log a message at info level (to tracing)
    Log { message: String },

    /// Print a progress line for the user on stderr
    PrintMessage { message: String },

    /// Execute the AssumeRole workflow via Runtime
    AssumeRole { readonly: bool },

    /// Output credentials in the specified format
    OutputCredentials { output_format: OutputFormat },

    /// Replace kurama with the command, role credentials in its environment
    ExecCommand { command: Vec<String> },

    /// Sign in to the AWS console and hand the URL to the browser or stdout
    OpenAwsConsole(ConsoleHandoff),

    /// Print success message
    PrintSuccess { profile_name: String },
}

/// State accumulated while executing profile effects.
#[derive(Debug, Clone)]
pub struct ProfileEffectContext {
    /// The profile as it was when the policy was checked and the person asked: the
    /// AWS files can say something else by now. For a role that the AWS SDK gets
    /// itself, the SDK reads them again.
    pub profile: Profile,

    /// Retrieved credentials (set by AssumeRole effect)
    pub credentials: Option<Credentials>,

    /// Session name (set by AssumeRole effect)
    pub session_name: Option<String>,

    /// Whether the readonly policy was attached (set by AssumeRole effect);
    /// the export script marks the session with `AWS_READONLY_SESSION`.
    pub readonly: bool,
}

impl ProfileEffectContext {
    pub fn new(profile: Profile) -> Self {
        Self {
            profile,
            credentials: None,
            session_name: None,
            readonly: false,
        }
    }
}

impl ProfileEffect {
    pub fn info(message: impl Into<String>) -> Self {
        Self::Log {
            message: message.into(),
        }
    }

    pub fn print_stderr(message: impl Into<String>) -> Self {
        Self::PrintMessage {
            message: message.into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_profile_effect_builders() {
        assert!(matches!(
            ProfileEffect::info("test info"),
            ProfileEffect::Log { message } if message == "test info"
        ));
        assert!(matches!(
            ProfileEffect::print_stderr("user message"),
            ProfileEffect::PrintMessage { message } if message == "user message"
        ));
    }
}
