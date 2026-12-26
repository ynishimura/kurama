use super::*;
use crate::domain::functions::error_mapping::StsErrorKind;
use crate::domain::types::CachedSession;
use crate::domain::types::Timestamp;

const SERIAL: &str = "arn:aws:iam::123456789012:mfa/user";

fn input(force: bool) -> LoginInput {
    LoginInput {
        profile: "ops".into(),
        mfa_serial: SERIAL.into(),
        duration_seconds: 43200,
        force,
    }
}

fn session() -> CachedSession {
    CachedSession {
        access_key_id: "ASIASESSION123".into(),
        secret_access_key: "secret-value".into(),
        session_token: "session-token-value".into(),
        expiration: Timestamp::from_timestamp(1_800_000_000, 0).unwrap(),
    }
}

fn start(force: bool) -> (LoginState, Vec<LoginEffect>) {
    step(
        LoginState::Initial,
        LoginEvent::Start {
            input: input(force),
        },
    )
}

fn sent(source: MfaCodeSource, rejected_before: u8) -> LoginState {
    sent_by(input(false), source, rejected_before)
}

fn sent_by(input: LoginInput, source: MfaCodeSource, rejected_before: u8) -> LoginState {
    LoginState::GettingSessionToken {
        input,
        code: SentCode {
            source,
            rejected_before,
        },
    }
}

#[test]
fn start_loads_the_cached_session() {
    let (state, effects) = start(false);
    assert!(matches!(state, LoginState::LoadingSession { .. }));
    assert!(matches!(
        effects.as_slice(),
        [LoginEffect::LoadSession { mfa_serial }] if mfa_serial == SERIAL
    ));
}

#[test]
fn force_skips_the_cache_and_asks_for_a_code() {
    let (state, effects) = start(true);
    assert!(matches!(
        state,
        LoginState::WaitingForMfa { rejected: 0, .. }
    ));
    assert!(matches!(
        effects.as_slice(),
        [LoginEffect::GetMfaToken { mfa_serial, rejected: false }] if mfa_serial == SERIAL
    ));
}

#[test]
fn usable_cached_session_completes_without_sts_or_mfa() {
    let (state, _) = start(false);
    let (state, effects) = step(
        state,
        LoginEvent::SessionLoaded {
            session: Some(session()),
        },
    );
    assert!(effects.is_empty());
    assert!(matches!(
        state,
        LoginState::Completed { output: LoginOutput { reused: true, expiration } }
            if expiration == session().expiration
    ));
}

#[test]
fn missing_session_asks_for_a_code_then_requests_and_stores_a_session() {
    let (state, _) = start(false);
    let (state, effects) = step(state, LoginEvent::SessionLoaded { session: None });
    assert!(matches!(
        effects.as_slice(),
        [LoginEffect::GetMfaToken { .. }]
    ));

    let (state, effects) = step(
        state,
        LoginEvent::MfaTokenReceived {
            token: "654321".into(),
            source: MfaCodeSource::Provider,
        },
    );
    assert!(matches!(
        effects.as_slice(),
        [LoginEffect::GetSessionToken { mfa_serial, token, duration_seconds: 43200 }]
            if mfa_serial == SERIAL && token == "654321"
    ));

    let (state, effects) = step(
        state,
        LoginEvent::SessionTokenReceived { session: session() },
    );
    assert!(matches!(
        effects.as_slice(),
        [LoginEffect::StoreSession { mfa_serial, .. }] if mfa_serial == SERIAL
    ));
    assert!(matches!(
        state,
        LoginState::Completed {
            output: LoginOutput { reused: false, .. }
        }
    ));
}

fn reject(state: LoginState) -> (LoginState, Vec<LoginEffect>) {
    step(
        state,
        LoginEvent::SessionTokenFailed {
            error: "invalid".into(),
            kind: StsErrorKind::InvalidMfaToken,
        },
    )
}

#[test]
fn first_invalid_code_waits_for_the_next_window_and_retries_once() {
    let (state, effects) = reject(sent(MfaCodeSource::Provider, 0));
    assert!(matches!(
        effects.as_slice(),
        [
            LoginEffect::WaitForNextTotpWindow,
            LoginEffect::LoadSession { .. }
        ]
    ));
    let (state, effects) = step(state, LoginEvent::SessionLoaded { session: None });
    assert!(matches!(
        effects.as_slice(),
        [LoginEffect::GetMfaToken { rejected: true, .. }]
    ));
    assert!(matches!(
        state,
        LoginState::WaitingForMfa { rejected: 1, .. }
    ));

    let forced = sent_by(input(true), MfaCodeSource::Provider, 0);
    let (state, effects) = reject(forced);
    assert!(matches!(
        effects.as_slice(),
        [
            LoginEffect::WaitForNextTotpWindow,
            LoginEffect::GetMfaToken { .. }
        ]
    ));
    assert!(matches!(
        state,
        LoginState::WaitingForMfa { rejected: 1, .. }
    ));

    let last = sent_by(input(true), MfaCodeSource::Provider, 1);
    let (state, effects) = reject(last);
    assert_invalid_code(state);
    assert!(matches!(effects.as_slice(), [LoginEffect::Log { .. }]));
}

fn assert_invalid_code(state: LoginState) {
    assert!(matches!(
        state,
        LoginState::Failed {
            kind: FailureKind::Sts(StsErrorKind::InvalidMfaToken),
            ..
        }
    ));
}

/// The last code goes to a run beside this one too, which has a session then.
#[test]
fn the_last_rejected_code_is_an_error_only_where_no_session_came() {
    for last in [
        sent(MfaCodeSource::Provider, 1),
        sent(MfaCodeSource::Person, 2),
    ] {
        let (looking, effects) = reject(last);
        assert!(matches!(
            effects.as_slice(),
            [
                LoginEffect::WaitForAnotherRun,
                LoginEffect::LoadSession { .. }
            ]
        ));
        let loaded = |session| step(looking.clone(), LoginEvent::SessionLoaded { session }).0;
        assert_invalid_code(loaded(None));
        assert!(matches!(
            loaded(Some(session())),
            LoginState::Completed {
                output: LoginOutput { reused: true, .. }
            }
        ));
    }
}

#[test]
fn a_typed_code_aws_rejects_is_asked_for_again_without_a_wait() {
    let (state, effects) = reject(sent(MfaCodeSource::Person, 0));
    assert!(
        matches!(
            effects.as_slice(),
            [LoginEffect::GetMfaToken { rejected: true, .. }]
        ),
        "{effects:?}"
    );
    assert!(matches!(
        state,
        LoginState::WaitingForMfa { rejected: 1, .. }
    ));
}

#[test]
fn rejected_session_request_fails_with_the_sts_kind() {
    let (state, _) = step(
        sent(MfaCodeSource::Provider, 0),
        LoginEvent::SessionTokenFailed {
            error: "denied".into(),
            kind: StsErrorKind::AccessDenied,
        },
    );
    assert!(matches!(
        state,
        LoginState::Failed { kind: FailureKind::Sts(StsErrorKind::AccessDenied), error } if error == "denied"
    ));
}

#[test]
fn mfa_provider_failure_fails_the_login() {
    let (state, _) = step(
        LoginState::WaitingForMfa {
            input: input(false),
            rejected: 0,
        },
        LoginEvent::MfaTokenFailed {
            error: "op not signed in".into(),
        },
    );
    assert!(matches!(
        state,
        LoginState::Failed { kind: FailureKind::Mfa, error } if error.contains("op not signed in")
    ));
}

#[test]
fn unexpected_events_leave_the_state_unchanged() {
    let (state, effects) = step(
        LoginState::Initial,
        LoginEvent::SessionLoaded { session: None },
    );
    assert!(matches!(state, LoginState::Initial));
    assert!(effects.is_empty());
}

#[test]
fn debug_output_redacts_the_mfa_code_and_session() {
    let effect = LoginEffect::GetSessionToken {
        mfa_serial: SERIAL.into(),
        token: "effect-mfa-token".into(),
        duration_seconds: 900,
    };
    let event = LoginEvent::MfaTokenReceived {
        token: "event-mfa-token".into(),
        source: MfaCodeSource::Person,
    };
    let stored = LoginEffect::StoreSession {
        mfa_serial: SERIAL.into(),
        session: session(),
    };
    assert!(!format!("{effect:?}").contains("effect-mfa-token"));
    assert!(!format!("{event:?}").contains("event-mfa-token"));
    assert!(!format!("{stored:?}").contains("secret-value"));
}
