use super::*;
use crate::domain::functions::{SessionNameConfig, error_mapping::StsErrorKind};
use crate::domain::types::CachedSession;
use crate::domain::types::Timestamp;
use crate::domain::{Credentials, Profile};
use rstest::rstest;

fn input(mfa: bool, cache: bool) -> AssumeRoleInput {
    let mut profile = Profile::new("test")
        .with_role_arn_raw("arn:aws:iam::123456789012:role/TestRole")
        .with_duration_seconds(7200);
    if mfa {
        profile = profile.with_mfa_serial_raw("arn:aws:iam::123456789012:mfa/user");
    }
    AssumeRoleInput {
        profile,
        mfa_token: None,
        readonly: true,
        session_name_config: SessionNameConfig::new().with_template("custom-{profile}"),
        session_cache: SessionCacheSettings {
            enabled: cache,
            duration_seconds: 129600,
        },
    }
}

/// The first code of the run, or the one after a rejection.
const FIRST: SentCode = SentCode {
    source: MfaCodeSource::Provider,
    rejected_before: 0,
};
const SECOND: SentCode = SentCode {
    source: MfaCodeSource::Provider,
    rejected_before: 1,
};
/// The first code a person typed, and the last one they may.
const TYPED: SentCode = SentCode {
    source: MfaCodeSource::Person,
    rejected_before: 0,
};
const LAST_TYPED: SentCode = SentCode {
    source: MfaCodeSource::Person,
    rejected_before: 2,
};

fn session() -> CachedSession {
    CachedSession {
        access_key_id: "ASIASESSION123".into(),
        secret_access_key: "secret-value".into(),
        session_token: "session-token-value".into(),
        expiration: Timestamp::from_timestamp(1800000000, 0).unwrap(),
    }
}

fn request(effects: &[AssumeRoleEffect]) -> &crate::ports::AssumeRoleRequest {
    effects
        .iter()
        .find_map(|e| match e {
            AssumeRoleEffect::AssumeRole { request } => Some(request),
            _ => None,
        })
        .expect("expected AssumeRole effect")
}

fn assert_role_options(effects: &[AssumeRoleEffect]) {
    let req = request(effects);
    assert_eq!(req.duration_seconds, Some(7200));
    assert_eq!(req.session_name, "custom-test");
    assert_eq!(
        req.policy_arns.as_ref().unwrap(),
        &["arn:aws:iam::aws:policy/ReadOnlyAccess"]
    );
}

#[rstest]
#[case(false, false, "Assuming")]
#[case(false, true, "Assuming")]
#[case(true, false, "WaitingForMfa")]
#[case(true, true, "LoadingSession")]
fn start_routes_by_mfa_and_cache(#[case] mfa: bool, #[case] cache: bool, #[case] expected: &str) {
    let (state, effects) = step(
        AssumeRoleState::Initial,
        AssumeRoleEvent::Start {
            input: input(mfa, cache),
        },
    );
    assert!(format!("{state:?}").starts_with(expected));
    if mfa && cache {
        assert!(effects.iter().any(|e| matches!(e, AssumeRoleEffect::LoadSession { mfa_serial, except: None } if mfa_serial.ends_with("mfa/user"))));
        assert!(
            !effects
                .iter()
                .any(|e| matches!(e, AssumeRoleEffect::GetMfaToken { .. }))
        );
    } else if mfa {
        assert!(
            effects
                .iter()
                .any(|e| matches!(e, AssumeRoleEffect::GetMfaToken { .. }))
        );
        assert!(!effects.iter().any(|e| matches!(
            e,
            AssumeRoleEffect::LoadSession { .. } | AssumeRoleEffect::GetSessionToken { .. }
        )));
    } else {
        assert_role_options(&effects);
    }
}

#[test]
fn cache_hit_assumes_with_redacted_session_and_no_totp() {
    let (state, effects) = step(
        AssumeRoleState::LoadingSession {
            input: input(true, true),
            cache: CacheAnswer::Empty,
            otherwise: WithoutSession::AskForCode { rejected: 0 },
        },
        AssumeRoleEvent::SessionLoaded {
            session: Some(session()),
        },
    );
    assert!(matches!(
        state,
        AssumeRoleState::Assuming {
            source: CredentialSource::Session { fresh: false, .. },
            ..
        }
    ));
    let req = request(&effects);
    assert!(req.mfa_serial.is_none() && req.mfa_token.is_none());
    assert_eq!(
        req.source_credentials.as_ref().unwrap().access_key_id,
        "ASIASESSION123"
    );
    assert_role_options(&effects);
    let debug = format!("{state:?} {effects:?}");
    assert!(!debug.contains("secret-value") && !debug.contains("session-token-value"));
}

#[test]
fn cache_miss_requests_mfa() {
    let (state, effects) = step(
        AssumeRoleState::LoadingSession {
            input: input(true, true),
            cache: CacheAnswer::Empty,
            otherwise: WithoutSession::AskForCode { rejected: 0 },
        },
        AssumeRoleEvent::SessionLoaded { session: None },
    );
    assert!(matches!(
        state,
        AssumeRoleState::WaitingForMfa { rejected: 0, .. }
    ));
    assert!(matches!(
        effects.as_slice(),
        [AssumeRoleEffect::GetMfaToken { .. }]
    ));
}

#[rstest]
#[case(false)]
#[case(true)]
fn received_mfa_routes_to_sts_operation(#[case] cache: bool) {
    let (state, effects) = step(
        AssumeRoleState::WaitingForMfa {
            input: input(true, cache),
            rejected: 1,
            cache: CacheAnswer::NotAsked,
        },
        AssumeRoleEvent::MfaTokenReceived {
            token: "654321".into(),
            source: MfaCodeSource::Provider,
        },
    );
    if cache {
        assert!(matches!(
            state,
            AssumeRoleState::GettingSessionToken { code: SECOND, .. }
        ));
        assert!(
            matches!(effects.as_slice(), [AssumeRoleEffect::GetSessionToken { token, duration_seconds: 129600, .. }] if token == "654321")
        );
    } else {
        assert!(matches!(
            state,
            AssumeRoleState::Assuming {
                source: CredentialSource::Code(SECOND),
                ..
            }
        ));
        assert_eq!(request(&effects).mfa_token.as_deref(), Some("654321"));
        assert_role_options(&effects);
    }
}

#[rstest]
#[case(false)]
#[case(true)]
fn supplied_mfa_token_is_consumed_without_prompt(#[case] cache: bool) {
    let mut input = input(true, cache);
    input.mfa_token = Some("123456".into());
    let (state, effects) = step(AssumeRoleState::Initial, AssumeRoleEvent::Start { input });
    assert!(!effects.iter().any(|e| matches!(
        e,
        AssumeRoleEffect::GetMfaToken { .. } | AssumeRoleEffect::LoadSession { .. }
    )));
    if cache {
        assert!(matches!(state, AssumeRoleState::GettingSessionToken { .. }));
    } else {
        assert_eq!(request(&effects).mfa_token.as_deref(), Some("123456"));
    }
}

#[test]
fn fresh_session_is_stored_before_assuming() {
    let (state, effects) = step(
        AssumeRoleState::GettingSessionToken {
            input: input(true, true),
            code: SECOND,
            cache: CacheAnswer::Empty,
        },
        AssumeRoleEvent::SessionTokenReceived { session: session() },
    );
    assert!(matches!(
        state,
        AssumeRoleState::Assuming {
            source: CredentialSource::Session { fresh: true, .. },
            ..
        }
    ));
    assert!(
        matches!(effects.first(), Some(AssumeRoleEffect::StoreSession { mfa_serial, .. }) if mfa_serial.ends_with("mfa/user"))
    );
    assert!(request(&effects).mfa_token.is_none());
    assert_role_options(&effects);
}

fn assert_retry(state: AssumeRoleState, effects: &[AssumeRoleEffect]) {
    assert!(matches!(
        state,
        AssumeRoleState::WaitingForMfa { rejected: 1, .. }
    ));
    assert!(matches!(
        effects,
        [
            AssumeRoleEffect::WaitForNextTotpWindow,
            AssumeRoleEffect::GetMfaToken { .. }
        ]
    ));
}

fn assert_asked_again(state: AssumeRoleState, effects: &[AssumeRoleEffect]) {
    assert!(matches!(
        state,
        AssumeRoleState::WaitingForMfa { rejected: 1, .. }
    ));
    assert!(
        matches!(effects, [AssumeRoleEffect::GetMfaToken { .. }]),
        "a person is asked at once, without a wait: {effects:?}"
    );
}

#[rstest]
#[case(FIRST, StsErrorKind::InvalidMfaToken, "retry")]
#[case(SECOND, StsErrorKind::InvalidMfaToken, "fail")]
#[case(TYPED, StsErrorKind::InvalidMfaToken, "ask")]
#[case(LAST_TYPED, StsErrorKind::InvalidMfaToken, "fail")]
#[case(FIRST, StsErrorKind::AccessDenied, "fail")]
#[case(TYPED, StsErrorKind::AccessDenied, "fail")]
#[case(FIRST, StsErrorKind::InvalidCredentials, "fail")]
#[case(FIRST, StsErrorKind::ServiceError, "fail")]
fn session_token_failure_is_bounded(
    #[case] code: SentCode,
    #[case] kind: StsErrorKind,
    #[case] action: &str,
) {
    let (state, effects) = step(
        AssumeRoleState::GettingSessionToken {
            input: input(true, true),
            code,
            cache: CacheAnswer::NotAsked,
        },
        AssumeRoleEvent::SessionTokenFailed {
            error: "STS failure".into(),
            kind: kind.clone(),
        },
    );
    match action {
        "retry" => assert_retry(state, &effects),
        "ask" => assert_asked_again(state, &effects),
        _ => {
            assert!(matches!(
                state,
                AssumeRoleState::Failed { error, kind: FailureKind::Sts(failed) }
                    if error == "STS failure" && failed == kind
            ));
            assert!(matches!(effects.as_slice(), [AssumeRoleEffect::Log { .. }]));
        }
    }
}

/// What another run stored is of use to a run that found nothing.
#[test]
fn a_rejected_code_after_an_empty_cache_looks_there_again() {
    let (state, effects) = step(
        AssumeRoleState::GettingSessionToken {
            input: input(true, true),
            code: FIRST,
            cache: CacheAnswer::Empty,
        },
        AssumeRoleEvent::SessionTokenFailed {
            error: "STS failure".into(),
            kind: StsErrorKind::InvalidMfaToken,
        },
    );
    assert!(matches!(
        effects.as_slice(),
        [
            AssumeRoleEffect::WaitForNextTotpWindow,
            AssumeRoleEffect::LoadSession { .. }
        ]
    ));
    let (state, effects) = step(state, AssumeRoleEvent::SessionLoaded { session: None });
    assert!(matches!(
        state,
        AssumeRoleState::WaitingForMfa { rejected: 1, .. }
    ));
    assert!(matches!(
        effects.as_slice(),
        [AssumeRoleEffect::GetMfaToken { .. }]
    ));
}

/// The last code goes to a run beside this one too, which has a session then.
#[rstest]
#[case(SECOND)]
#[case(LAST_TYPED)]
fn the_last_rejected_code_is_an_error_only_where_no_session_came(#[case] code: SentCode) {
    let (looking, effects) = step(
        AssumeRoleState::GettingSessionToken {
            input: input(true, true),
            code,
            cache: CacheAnswer::Empty,
        },
        AssumeRoleEvent::SessionTokenFailed {
            error: "STS failure".into(),
            kind: StsErrorKind::InvalidMfaToken,
        },
    );
    assert!(matches!(
        effects.as_slice(),
        [
            AssumeRoleEffect::WaitForAnotherRun,
            AssumeRoleEffect::LoadSession { except: None, .. }
        ]
    ));
    let (state, _) = step(
        looking.clone(),
        AssumeRoleEvent::SessionLoaded { session: None },
    );
    assert!(matches!(
        state,
        AssumeRoleState::Failed { error, kind: FailureKind::Sts(StsErrorKind::InvalidMfaToken) }
            if error == "STS failure"
    ));
    let (state, _) = step(
        looking,
        AssumeRoleEvent::SessionLoaded {
            session: Some(session()),
        },
    );
    // A refusal of this one is final: it leads to no other code.
    assert!(matches!(
        state,
        AssumeRoleState::Assuming {
            source: CredentialSource::Session { fresh: true, .. },
            ..
        }
    ));
}

#[test]
fn a_session_aws_refused_is_not_loaded_again() {
    let (_, effects) = step(
        AssumeRoleState::GettingSessionToken {
            input: input(true, true),
            code: FIRST,
            cache: CacheAnswer::Refused {
                access_key_id: "ASIAREFUSED".into(),
                denial: None,
            },
        },
        AssumeRoleEvent::SessionTokenFailed {
            error: "STS failure".into(),
            kind: StsErrorKind::InvalidMfaToken,
        },
    );
    assert!(matches!(
        effects.as_slice(),
        [AssumeRoleEffect::WaitForNextTotpWindow, AssumeRoleEffect::LoadSession { except: Some(key), .. }]
            if key == "ASIAREFUSED"
    ));
}

fn session_source(fresh: bool) -> CredentialSource {
    CredentialSource::Session {
        session: session(),
        fresh,
    }
}

#[rstest]
#[case(CredentialSource::Code(FIRST), StsErrorKind::InvalidMfaToken, "retry")]
#[case(CredentialSource::Code(SECOND), StsErrorKind::InvalidMfaToken, "fail")]
#[case(CredentialSource::Code(TYPED), StsErrorKind::InvalidMfaToken, "ask")]
#[case(
    CredentialSource::Code(LAST_TYPED),
    StsErrorKind::InvalidMfaToken,
    "fail"
)]
#[case(CredentialSource::Code(FIRST), StsErrorKind::AccessDenied, "fail")]
#[case(CredentialSource::Default, StsErrorKind::InvalidMfaToken, "fail")]
#[case(session_source(false), StsErrorKind::InvalidCredentials, "refresh")]
#[case(session_source(false), StsErrorKind::AccessDenied, "second look")]
#[case(session_source(false), StsErrorKind::ServiceError, "fail")]
#[case(session_source(false), StsErrorKind::InvalidMfaToken, "fail")]
#[case(session_source(true), StsErrorKind::InvalidCredentials, "fail")]
#[case(session_source(true), StsErrorKind::AccessDenied, "fail")]
#[case(session_source(true), StsErrorKind::InvalidMfaToken, "fail")]
fn assume_failure_is_bounded(
    #[case] source: CredentialSource,
    #[case] kind: StsErrorKind,
    #[case] action: &str,
) {
    let mfa = !matches!(source, CredentialSource::Default);
    let (state, effects) = step(
        AssumeRoleState::Assuming {
            input: input(mfa, true),
            session_name: "custom-test".into(),
            source,
        },
        AssumeRoleEvent::AssumeRoleFailed {
            error: "last STS error".into(),
            kind,
        },
    );
    match action {
        "retry" => assert_retry(state, &effects),
        "ask" => assert_asked_again(state, &effects),
        "second look" => {
            assert!(matches!(
                state,
                AssumeRoleState::WaitingForMfa { rejected: 0, cache: CacheAnswer::Refused { denial: Some(denial), access_key_id }, .. }
                    if denial == "last STS error" && access_key_id == "ASIASESSION123"
            ));
            assert!(matches!(
                effects.as_slice(),
                [
                    AssumeRoleEffect::Log { .. },
                    AssumeRoleEffect::GetMfaToken { .. }
                ]
            ));
        }
        "refresh" => {
            assert!(matches!(
                state,
                AssumeRoleState::WaitingForMfa { rejected: 0, cache: CacheAnswer::Refused { denial: None, access_key_id }, .. }
                    if access_key_id == "ASIASESSION123"
            ));
            assert!(
                matches!(effects.as_slice(), [AssumeRoleEffect::Log { message, .. }, AssumeRoleEffect::InvalidateSession { access_key_id, .. }, AssumeRoleEffect::GetMfaToken { .. }] if message.contains("cached MFA session rejected") && access_key_id == "ASIASESSION123")
            );
        }
        _ => {
            assert!(
                matches!(state, AssumeRoleState::Failed { error, .. } if error == "last STS error")
            )
        }
    }
}

/// The code the home screen's dialog hands in was typed: a rejected one asks
/// again at once, like one typed on the terminal.
#[rstest]
#[case(true)]
#[case(false)]
fn a_supplied_code_counts_as_typed(#[case] cache: bool) {
    let mut input = input(true, cache);
    input.mfa_token = Some("123456".into());
    let (state, _) = step(AssumeRoleState::Initial, AssumeRoleEvent::Start { input });
    assert!(matches!(
        state,
        AssumeRoleState::GettingSessionToken { code: TYPED, .. }
            | AssumeRoleState::Assuming {
                source: CredentialSource::Code(TYPED),
                ..
            }
    ));
}

#[test]
fn mfa_provider_failure_is_terminal() {
    let (state, effects) = step(
        AssumeRoleState::WaitingForMfa {
            input: input(true, true),
            rejected: 0,
            cache: CacheAnswer::NotAsked,
        },
        AssumeRoleEvent::MfaTokenFailed {
            error: "provider unavailable".into(),
        },
    );
    assert!(
        matches!(state, AssumeRoleState::Failed { error, .. } if error.contains("provider unavailable"))
    );
    assert!(matches!(effects.as_slice(), [AssumeRoleEffect::Log { .. }]));
}

#[test]
fn successful_assumption_returns_output() {
    let (state, _) = step(
        AssumeRoleState::Assuming {
            input: input(false, false),
            session_name: "custom-test".into(),
            source: CredentialSource::Default,
        },
        AssumeRoleEvent::AssumeRoleSucceeded {
            credentials: Credentials::new(
                "role-key".into(),
                "secret".into(),
                Some("token".into()),
                None,
            ),
        },
    );
    let AssumeRoleState::Completed { output } = state else {
        panic!("not completed")
    };
    assert_eq!(output.profile_name, "test");
    assert_eq!(output.session_name.as_deref(), Some("custom-test"));
    assert_eq!(output.credentials.access_key_id(), "role-key");
}

/// A profile without `role_arn`: an IAM user whose own keys are the credentials.
fn iam_user(mfa: bool, cache: bool) -> AssumeRoleInput {
    let mut profile = Profile::new("uploader");
    if mfa {
        profile = profile.with_mfa_serial_raw("arn:aws:iam::123456789012:mfa/user");
    }
    AssumeRoleInput {
        profile,
        readonly: false,
        ..input(false, cache)
    }
}

fn completed(state: &AssumeRoleState) -> &AssumeRoleOutput {
    match state {
        AssumeRoleState::Completed { output } => output,
        other => panic!("expected Completed, got {other:?}"),
    }
}

#[test]
fn an_iam_user_without_mfa_reads_its_keys_and_calls_no_sts() {
    let (state, effects) = step(
        AssumeRoleState::Initial,
        AssumeRoleEvent::Start {
            input: iam_user(false, true),
        },
    );
    assert!(matches!(state, AssumeRoleState::ReadingKeys { .. }));
    assert!(matches!(effects[..], [AssumeRoleEffect::ReadProfileKeys]));

    let keys = Credentials::new("AKIAUSER".into(), "user-secret".into(), None, None);
    let (state, effects) = step(
        state,
        AssumeRoleEvent::ProfileKeysRead {
            credentials: keys.clone(),
        },
    );
    let output = completed(&state);
    assert_eq!(output.credentials.access_key_id(), "AKIAUSER");
    assert_eq!(output.credentials.session_token(), None);
    assert_eq!(output.profile_name, "uploader");
    assert!(output.session_name.is_none());
    assert!(
        !effects
            .iter()
            .any(|e| matches!(e, AssumeRoleEffect::AssumeRole { .. }))
    );
}

/// The AWS SDK assumes the role of a profile with its own source: kurama takes
/// what it gets, asks for no MFA code and attaches no policy.
#[test]
fn a_role_with_its_own_source_is_not_assumed_again() {
    let mut role = input(true, true);
    role.profile
        .set_auth(crate::domain::types::ProfileAuth::SdkRole("r".into()));
    let (state, effects) = step(
        AssumeRoleState::Initial,
        AssumeRoleEvent::Start {
            input: role.clone(),
        },
    );
    let AssumeRoleState::Failed { error, kind } = state else {
        panic!("{state:?} {effects:?}");
    };
    assert_eq!(kind, FailureKind::InvalidProfile);
    assert!(error.contains("names its own source"), "{error}");

    role.readonly = false;
    let (state, effects) = step(
        AssumeRoleState::Initial,
        AssumeRoleEvent::Start { input: role },
    );
    assert!(matches!(state, AssumeRoleState::ReadingKeys { .. }));
    assert!(matches!(effects[..], [AssumeRoleEffect::ReadProfileKeys]));
}

#[test]
fn an_iam_user_whose_keys_cannot_be_read_fails_with_the_sts_kind() {
    let (state, _) = step(
        AssumeRoleState::ReadingKeys {
            input: iam_user(false, true),
        },
        AssumeRoleEvent::ProfileKeysFailed {
            error: "no keys".into(),
            kind: StsErrorKind::ServiceError,
        },
    );
    assert!(matches!(
        state,
        AssumeRoleState::Failed {
            kind: FailureKind::Sts(StsErrorKind::ServiceError),
            ..
        }
    ));
}

#[test]
fn an_iam_user_with_a_cached_session_uses_it_without_any_call() {
    let (state, effects) = step(
        AssumeRoleState::LoadingSession {
            input: iam_user(true, true),
            cache: CacheAnswer::Empty,
            otherwise: WithoutSession::AskForCode { rejected: 0 },
        },
        AssumeRoleEvent::SessionLoaded {
            session: Some(session()),
        },
    );
    let output = completed(&state);
    assert_eq!(output.credentials.access_key_id(), "ASIASESSION123");
    assert_eq!(
        output.credentials.session_token(),
        Some("session-token-value")
    );
    assert!(
        effects
            .iter()
            .all(|e| matches!(e, AssumeRoleEffect::Log { .. }))
    );
}

#[rstest]
#[case(true)]
#[case(false)]
fn an_iam_user_with_mfa_gets_a_session_token_and_stores_it_only_with_the_cache(
    #[case] cache: bool,
) {
    let (state, effects) = step(
        AssumeRoleState::WaitingForMfa {
            input: iam_user(true, cache),
            rejected: 0,
            cache: CacheAnswer::NotAsked,
        },
        AssumeRoleEvent::MfaTokenReceived {
            token: "123456".into(),
            source: MfaCodeSource::Provider,
        },
    );
    assert!(matches!(state, AssumeRoleState::GettingSessionToken { .. }));
    assert!(matches!(
        effects[..],
        [AssumeRoleEffect::GetSessionToken {
            duration_seconds: 129600,
            ..
        }]
    ));

    let (state, effects) = step(
        state,
        AssumeRoleEvent::SessionTokenReceived { session: session() },
    );
    assert_eq!(
        completed(&state).credentials.access_key_id(),
        "ASIASESSION123"
    );
    assert_eq!(
        effects
            .iter()
            .any(|e| matches!(e, AssumeRoleEffect::StoreSession { .. })),
        cache
    );
    assert!(
        !effects
            .iter()
            .any(|e| matches!(e, AssumeRoleEffect::AssumeRole { .. }))
    );
}

#[test]
fn an_iam_user_cannot_take_the_readonly_policy() {
    let (state, effects) = step(
        AssumeRoleState::Initial,
        AssumeRoleEvent::Start {
            input: AssumeRoleInput {
                readonly: true,
                ..iam_user(true, true)
            },
        },
    );
    let AssumeRoleState::Failed { error, kind } = state else {
        panic!("expected Failed");
    };
    assert_eq!(kind, FailureKind::InvalidProfile);
    assert!(error.contains("no role_arn"), "{error}");
    assert!(
        effects
            .iter()
            .all(|e| matches!(e, AssumeRoleEffect::Log { .. }))
    );
}

#[test]
fn unrelated_event_leaves_state_unchanged() {
    let (state, effects) = step(
        AssumeRoleState::Initial,
        AssumeRoleEvent::SessionLoaded { session: None },
    );
    assert!(matches!(state, AssumeRoleState::Initial));
    assert!(effects.is_empty());
}
