//! Pure state transitions of the MFA login workflow.

use super::types::*;
use crate::domain::functions::error_mapping::StsErrorKind;
use crate::workflows::common::{FailureKind, LogLevel, NextCode, SentCode, WithoutSession};

pub fn step(state: LoginState, event: LoginEvent) -> (LoginState, Vec<LoginEffect>) {
    use LoginEvent as Event;
    use LoginState as State;
    match (state, event) {
        (State::Initial, Event::Start { input }) if input.force => wait_for_mfa(input, 0),
        (State::Initial, Event::Start { input }) => {
            load_session(input, WithoutSession::AskForCode { rejected: 0 })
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
                },
            },
            vec![],
        ),
        (State::LoadingSession { input, otherwise }, Event::SessionLoaded { session: None }) => {
            go_on_without_session(input, otherwise)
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

/// AWS rejected `code`: use the session of a run beside this one that sent the
/// same code, get another one, or fail with what AWS said.
fn mfa_rejected(
    input: LoginInput,
    code: SentCode,
    error: String,
) -> (LoginState, Vec<LoginEffect>) {
    let rejected = code.rejected_before + 1;
    let (wait, otherwise) = match code.after_rejection() {
        Some(NextCode::AskedAgain) => return wait_for_mfa(input, rejected),
        Some(NextCode::InTheNextWindow) => (
            LoginEffect::WaitForNextTotpWindow,
            WithoutSession::AskForCode { rejected },
        ),
        None if input.force => {
            return failed(error, FailureKind::Sts(StsErrorKind::InvalidMfaToken));
        }
        None => (
            LoginEffect::WaitForAnotherRun,
            WithoutSession::Fail { error },
        ),
    };
    // `--force` wants a session of its own.
    let (state, mut effects) = if input.force {
        go_on_without_session(input, otherwise)
    } else {
        load_session(input, otherwise)
    };
    effects.insert(0, wait);
    (state, effects)
}

fn load_session(input: LoginInput, otherwise: WithoutSession) -> (LoginState, Vec<LoginEffect>) {
    let mfa_serial = input.mfa_serial.clone();
    (
        LoginState::LoadingSession { input, otherwise },
        vec![LoginEffect::LoadSession { mfa_serial }],
    )
}

fn go_on_without_session(
    input: LoginInput,
    otherwise: WithoutSession,
) -> (LoginState, Vec<LoginEffect>) {
    match otherwise {
        WithoutSession::AskForCode { rejected } => wait_for_mfa(input, rejected),
        WithoutSession::Fail { error } => {
            failed(error, FailureKind::Sts(StsErrorKind::InvalidMfaToken))
        }
    }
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
