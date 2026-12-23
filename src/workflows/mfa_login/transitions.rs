//! Pure state transitions of the MFA login workflow.

use super::types::*;
use crate::domain::functions::error_mapping::StsErrorKind;
use crate::workflows::common::{FailureKind, LogLevel, NextCode, SentCode};

pub fn step(state: LoginState, event: LoginEvent) -> (LoginState, Vec<LoginEffect>) {
    use LoginEvent as Event;
    use LoginState as State;
    match (state, event) {
        (State::Initial, Event::Start { input }) if input.force => wait_for_mfa(input, 0),
        (State::Initial, Event::Start { input }) => {
            let mfa_serial = input.mfa_serial.clone();
            (
                State::LoadingSession { input },
                vec![LoginEffect::LoadSession { mfa_serial }],
            )
        }
        (
            State::LoadingSession { .. },
            Event::SessionLoaded {
                session: Some(session),
            },
        ) => (
            State::Completed {
                output: LoginOutput {
                    expiration: session.expiration,
                    reused: true,
                    not_kept: None,
                },
            },
            vec![],
        ),
        (State::LoadingSession { input }, Event::SessionLoaded { session: None }) => {
            wait_for_mfa(input, 0)
        }
        (State::WaitingForMfa { input, rejected }, Event::MfaTokenReceived { token, source }) => {
            let effect = LoginEffect::GetSessionToken {
                mfa_serial: input.mfa_serial.clone(),
                token,
                duration_seconds: input.duration_seconds,
            };
            let code = SentCode {
                source,
                rejected_before: rejected,
            };
            (State::GettingSessionToken { input, code }, vec![effect])
        }
        (State::WaitingForMfa { .. }, Event::MfaTokenFailed { error }) => failed(
            format!("Failed to get MFA token: {error}"),
            FailureKind::Mfa,
        ),
        (State::GettingSessionToken { input, .. }, Event::SessionTokenReceived { session }) => (
            State::Completed {
                output: LoginOutput {
                    expiration: session.expiration,
                    reused: false,
                    not_kept: None,
                },
            },
            vec![LoginEffect::StoreSession {
                mfa_serial: input.mfa_serial,
                session,
            }],
        ),
        (
            State::GettingSessionToken { input, code },
            Event::SessionTokenFailed {
                kind: StsErrorKind::InvalidMfaToken,
                error,
            },
        ) => mfa_rejected(input, code, error),
        (State::GettingSessionToken { .. }, Event::SessionTokenFailed { error, kind }) => {
            failed(error, FailureKind::Sts(kind))
        }
        (state, _) => (state, vec![]),
    }
}

/// AWS rejected `code`: get another one, or fail with what AWS said.
fn mfa_rejected(
    input: LoginInput,
    code: SentCode,
    error: String,
) -> (LoginState, Vec<LoginEffect>) {
    let log = |level, message: &str| LoginEffect::Log {
        level,
        message: message.into(),
    };
    let first = match code.after_rejection() {
        None => return failed(error, FailureKind::Sts(StsErrorKind::InvalidMfaToken)),
        Some(NextCode::AskedAgain) => vec![],
        Some(NextCode::InTheNextWindow) => vec![
            log(
                LogLevel::Warn,
                "MFA code rejected; retrying with the next code",
            ),
            LoginEffect::WaitForNextTotpWindow,
        ],
    };
    let (state, mut effects) = wait_for_mfa(input, code.rejected_before + 1);
    effects.splice(0..0, first);
    (state, effects)
}

fn wait_for_mfa(input: LoginInput, rejected: u8) -> (LoginState, Vec<LoginEffect>) {
    let mfa_serial = input.mfa_serial.clone();
    let effect = LoginEffect::GetMfaToken {
        mfa_serial,
        rejected: rejected > 0,
    };
    (LoginState::WaitingForMfa { input, rejected }, vec![effect])
}

fn failed(error: String, kind: FailureKind) -> (LoginState, Vec<LoginEffect>) {
    (
        LoginState::Failed {
            error: error.clone(),
            kind,
        },
        vec![LoginEffect::Log {
            level: LogLevel::Warn,
            message: error,
        }],
    )
}
