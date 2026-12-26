use super::*;
use crate::domain::types::TimeDelta;
use crate::domain::{Profile, types::CachedSession};
use crate::ports::{
    StoreError,
    mfa::MockMfaProvider,
    session_cache::{MockSessionCache, SessionCacheError},
    sts::{MockStsOperations, StsCredentials, StsError},
};
use crate::workflows::assume_role::SessionCacheSettings;
use mockall::Sequence;
use std::sync::Arc;

fn input(cache: bool) -> AssumeRoleInput {
    AssumeRoleInput {
        profile: Profile::new("test")
            .with_role_arn_raw("arn:aws:iam::123456789012:role/TestRole")
            .with_mfa_serial_raw("arn:aws:iam::123456789012:mfa/user"),
        mfa_token: None,
        readonly: false,
        session_name_config: Default::default(),
        session_cache: SessionCacheSettings {
            enabled: cache,
            duration_seconds: 43200,
        },
    }
}
fn session(seconds: i64) -> CachedSession {
    CachedSession {
        access_key_id: "session-key".into(),
        secret_access_key: "session-secret".into(),
        session_token: "session-token".into(),
        expiration: crate::adapters::clock::now() + TimeDelta::seconds(seconds),
    }
}
fn sts_credentials(key: &str) -> StsCredentials {
    StsCredentials {
        access_key_id: key.into(),
        secret_access_key: "secret".into(),
        session_token: "token".into(),
        expiration: Some(crate::adapters::clock::now() + TimeDelta::hours(12)),
    }
}
fn runtime(sts: MockStsOperations, mfa: MockMfaProvider, cache: MockSessionCache) -> Runtime {
    let mut rt = Runtime::test(sts, mfa);
    rt.session_cache = Arc::new(cache);
    rt
}
fn role_succeeds(sts: &mut MockStsOperations) {
    sts.expect_assume_role()
        .times(1)
        .withf(|r| {
            r.source_credentials
                .as_ref()
                .is_some_and(|c| c.access_key_id == "session-key")
                && r.mfa_token.is_none()
        })
        .returning(|_| Ok(sts_credentials("role-key")));
}

#[tokio::test]
async fn cache_hit_skips_mfa_provider() {
    let mut cache = MockSessionCache::new();
    cache
        .expect_load()
        .withf(|k| k.ends_with("mfa/user"))
        .times(1)
        .returning(|_| Ok(Some(session(3600))));
    let mut sts = MockStsOperations::new();
    role_succeeds(&mut sts);
    let out = execute_assume_role(&runtime(sts, MockMfaProvider::new(), cache), input(true))
        .await
        .unwrap();
    assert_eq!(out.credentials.access_key_id(), "role-key");
}

#[rstest::rstest]
#[case("missing")]
#[case("expired")]
#[case("margin")]
#[case("backend-error")]
#[tokio::test]
async fn cache_miss_obtains_and_stores_session(#[case] scenario: &'static str) {
    let mut cache = MockSessionCache::new();
    cache
        .expect_load()
        .times(1)
        .returning(move |_| match scenario {
            "expired" => Ok(Some(session(-1))),
            "margin" => Ok(Some(session(30))),
            "backend-error" => Err(SessionCacheError(StoreError::Backend("locked".into()))),
            _ => Ok(None),
        });
    let mut sequence = Sequence::new();
    let mut mfa = MockMfaProvider::new();
    mfa.expect_get_token()
        .times(1)
        .in_sequence(&mut sequence)
        .returning(|_, _| Ok(Some("123456".into())));
    let mut sts = MockStsOperations::new();
    sts.expect_get_session_token()
        .times(1)
        .in_sequence(&mut sequence)
        .withf(|r| {
            r.mfa_token == "123456"
                && r.duration_seconds == 43200
                && r.mfa_serial.ends_with("mfa/user")
        })
        .returning(|_| Ok(sts_credentials("session-key")));
    cache
        .expect_store()
        .times(1)
        .in_sequence(&mut sequence)
        .withf(|k, s| k.ends_with("mfa/user") && s.access_key_id == "session-key")
        .returning(|_, _| Ok(()));
    sts.expect_assume_role()
        .times(1)
        .in_sequence(&mut sequence)
        .withf(|r| r.source_credentials.is_some() && r.mfa_token.is_none())
        .returning(|_| Ok(sts_credentials("role-key")));
    let out = execute_assume_role(&runtime(sts, mfa, cache), input(true))
        .await
        .unwrap();
    assert_eq!(out.credentials.access_key_id(), "role-key");
}

#[tokio::test]
async fn cache_store_error_still_uses_fresh_session() {
    let mut cache = MockSessionCache::new();
    cache.expect_load().returning(|_| Ok(None));
    cache
        .expect_store()
        .times(1)
        .returning(|_, _| Err(SessionCacheError(StoreError::Backend("locked".into()))));
    let mut mfa = MockMfaProvider::new();
    mfa.expect_get_token()
        .returning(|_, _| Ok(Some("123456".into())));
    let mut sts = MockStsOperations::new();
    sts.expect_get_session_token()
        .times(1)
        .returning(|_| Ok(sts_credentials("session-key")));
    role_succeeds(&mut sts);
    assert!(
        execute_assume_role(&runtime(sts, mfa, cache), input(true))
            .await
            .is_ok()
    );
}

#[rstest::rstest]
#[case(true)]
#[case(false)]
#[tokio::test(start_paused = true)]
async fn invalid_totp_waits_before_fetching_one_new_code(#[case] cache_enabled: bool) {
    let start = tokio::time::Instant::now();
    let mut sequence = Sequence::new();
    let mut cache = MockSessionCache::new();
    if cache_enabled {
        cache.expect_load().times(2).returning(|_| Ok(None));
        cache.expect_store().times(1).returning(|_, _| Ok(()));
    }
    let mut mfa = MockMfaProvider::new();
    mfa.expect_get_token()
        .times(1)
        .in_sequence(&mut sequence)
        .returning(|_, _| Ok(Some("111111".into())));
    mfa.expect_get_token()
        .times(1)
        .in_sequence(&mut sequence)
        .returning(move |_, _| {
            let elapsed = start.elapsed().as_secs();
            assert!(
                (2..=31).contains(&elapsed),
                "must wait exactly one TOTP rollover: {elapsed}"
            );
            Ok(Some("222222".into()))
        });
    let mut sts = MockStsOperations::new();
    if cache_enabled {
        sts.expect_get_session_token()
            .withf(|r| r.mfa_token == "111111")
            .times(1)
            .returning(|_| Err(StsError::InvalidMfaToken));
        sts.expect_get_session_token()
            .withf(|r| r.mfa_token == "222222")
            .times(1)
            .returning(|_| Ok(sts_credentials("session-key")));
        role_succeeds(&mut sts);
    } else {
        sts.expect_assume_role()
            .withf(|r| r.mfa_token.as_deref() == Some("111111") && r.source_credentials.is_none())
            .times(1)
            .returning(|_| Err(StsError::InvalidMfaToken));
        sts.expect_assume_role()
            .withf(|r| r.mfa_token.as_deref() == Some("222222"))
            .times(1)
            .returning(|_| Ok(sts_credentials("role-key")));
    }
    assert!(
        execute_assume_role(&runtime(sts, mfa, cache), input(cache_enabled))
            .await
            .is_ok()
    );
}

/// A cache that answers each of `sessions` once, in order.
fn cache_of(sessions: impl IntoIterator<Item = Option<CachedSession>>) -> MockSessionCache {
    let mut cache = MockSessionCache::new();
    let mut sequence = Sequence::new();
    for session in sessions {
        cache
            .expect_load()
            .times(1)
            .in_sequence(&mut sequence)
            .returning(move |_| Ok(session.clone()));
    }
    cache
}

/// Runs that start together read the same code, which AWS takes once: the one
/// it took it from has stored a session by the time the next code comes. That
/// code can be used up as well, the first by another tool.
#[rstest::rstest]
#[case::the_first(&["111111"])]
#[case::the_last(&["111111", "222222"])]
#[tokio::test(start_paused = true)]
async fn a_rejected_code_gives_way_to_the_session_another_run_stored(
    #[case] rejected: &'static [&'static str],
) {
    let empty = rejected.iter().map(|_| None);
    let cache = cache_of(empty.chain([Some(session(3600))]));
    let mut sts = MockStsOperations::new();
    sts.expect_get_session_token()
        .times(rejected.len())
        .returning(|_| Err(StsError::InvalidMfaToken));
    role_succeeds(&mut sts);
    let out = execute_assume_role(&runtime(sts, codes(rejected), cache), input(true))
        .await
        .unwrap();
    assert_eq!(out.credentials.access_key_id(), "role-key");
}

/// The other run stores its session before this one looks into the cache for
/// the `stored`th time. A session AWS calls invalid is looked for once more, to
/// remove it, and the new one is not removed in its place.
#[rstest::rstest]
#[case::denied(StsError::AccessDenied("age condition".into()), 3, 2, 0)]
#[case::invalid(StsError::InvalidCredentials, 4, 2, 1)]
#[case::invalid_and_replaced_at_once(StsError::InvalidCredentials, 2, 1, 0)]
#[tokio::test(start_paused = true)]
async fn a_refused_session_gives_way_to_the_one_another_run_stored(
    #[case] refusal: StsError,
    #[case] stored: usize,
    #[case] rejected_codes: usize,
    #[case] removals: usize,
) {
    let mut refused = session(3600);
    refused.access_key_id = "refused-key".into();
    let looks = stored.max(3);
    let mut cache = cache_of((1..=looks).map(|look| {
        Some(if look < stored {
            refused.clone()
        } else {
            session(3600)
        })
    }));
    cache.expect_remove().times(removals).returning(|_| Ok(()));
    let mut sts = MockStsOperations::new();
    sts.expect_assume_role()
        .times(1)
        .returning(move |_| Err(refusal.clone()));
    sts.expect_get_session_token()
        .times(rejected_codes)
        .returning(|_| Err(StsError::InvalidMfaToken));
    role_succeeds(&mut sts);
    let mfa = codes(&["111111", "222222"][..rejected_codes]);
    let out = execute_assume_role(&runtime(sts, mfa, cache), input(true))
        .await
        .unwrap();
    assert_eq!(out.credentials.access_key_id(), "role-key");
}

/// The session AWS did not accept is still in the cache: to use it again
/// would lead to the same answer and to the next code, without an end.
#[rstest::rstest]
#[case(StsError::AccessDenied("age condition".into()), 3)]
#[case(StsError::InvalidCredentials, 4)]
#[tokio::test(start_paused = true)]
async fn a_cached_session_aws_did_not_accept_is_not_used_again(
    #[case] error: StsError,
    #[case] looks: usize,
) {
    let mut cache = MockSessionCache::new();
    cache
        .expect_load()
        .times(looks)
        .returning(|_| Ok(Some(session(3600))));
    cache
        .expect_remove()
        .returning(|_| Err(SessionCacheError(StoreError::Backend("locked".into()))));
    let mut sts = MockStsOperations::new();
    sts.expect_assume_role()
        .times(1)
        .returning(move |_| Err(error.clone()));
    sts.expect_get_session_token()
        .times(2)
        .returning(|_| Err(StsError::InvalidMfaToken));
    let mfa = codes(&["111111", "222222"]);
    let error = execute_assume_role(&runtime(sts, mfa, cache), input(true))
        .await
        .unwrap_err();
    assert!(error.to_string().contains("Invalid MFA token"), "{error}");
}

/// Answers each of `codes` once, in order.
fn codes(codes: &'static [&'static str]) -> MockMfaProvider {
    let mut mfa = MockMfaProvider::new();
    let mut sequence = Sequence::new();
    for code in codes {
        mfa.expect_get_token()
            .times(1)
            .in_sequence(&mut sequence)
            .returning(|_, _| Ok(Some((*code).into())));
    }
    mfa
}

#[rstest::rstest]
#[case(true)]
#[case(false)]
#[tokio::test(start_paused = true)]
async fn a_typed_code_aws_rejects_is_asked_for_again_without_a_wait(#[case] cache_enabled: bool) {
    let start = tokio::time::Instant::now();
    let mut cache = MockSessionCache::new();
    let mut sts = MockStsOperations::new();
    if cache_enabled {
        cache.expect_load().times(1).returning(|_| Ok(None));
        cache.expect_store().times(1).returning(|_, _| Ok(()));
        sts.expect_get_session_token().times(3).returning(|r| {
            if r.mfa_token == "333333" {
                Ok(sts_credentials("session-key"))
            } else {
                Err(StsError::InvalidMfaToken)
            }
        });
        role_succeeds(&mut sts);
    } else {
        sts.expect_assume_role().times(3).returning(|r| {
            if r.mfa_token.as_deref() == Some("333333") {
                Ok(sts_credentials("role-key"))
            } else {
                Err(StsError::InvalidMfaToken)
            }
        });
    }
    let mut runtime = runtime(sts, MockMfaProvider::new(), cache);
    runtime.mfa_sources = vec![(
        MfaCodeSource::Person,
        Arc::new(codes(&["111111", "222222", "333333"])),
    )];
    let out = execute_assume_role(&runtime, input(cache_enabled))
        .await
        .unwrap();
    assert_eq!(out.credentials.access_key_id(), "role-key");
    assert_eq!(start.elapsed().as_secs(), 0, "nothing waits for a window");
}

#[tokio::test(start_paused = true)]
async fn the_third_typed_code_aws_rejects_ends_the_run() {
    let mut sts = MockStsOperations::new();
    sts.expect_assume_role()
        .times(3)
        .returning(|_| Err(StsError::InvalidMfaToken));
    let mut runtime = runtime(sts, MockMfaProvider::new(), MockSessionCache::new());
    runtime.mfa_sources = vec![(
        MfaCodeSource::Person,
        Arc::new(codes(&["111111", "222222", "333333"])),
    )];
    let result = execute_assume_role(&runtime, input(false)).await;
    assert!(matches!(
        result,
        Err(ExecutorError::StsFailed {
            kind: crate::domain::functions::error_mapping::StsErrorKind::InvalidMfaToken,
            ..
        })
    ));
}

/// The person is asked when 1Password has no code, and not when it failed:
/// that error names what to repair.
#[tokio::test]
async fn a_person_is_asked_only_when_the_provider_has_no_code() {
    let mut runtime = runtime(
        MockStsOperations::new(),
        MockMfaProvider::new(),
        MockSessionCache::new(),
    );
    let mut absent = MockMfaProvider::new();
    absent
        .expect_get_token()
        .times(1)
        .returning(|_, _| Ok(None));
    runtime.mfa_sources = vec![
        (MfaCodeSource::Provider, Arc::new(absent)),
        (MfaCodeSource::Person, Arc::new(codes(&["123456"]))),
    ];
    assert_eq!(
        get_mfa_code(&runtime, "serial", false).await.unwrap(),
        Some((MfaCodeSource::Person, "123456".into()))
    );

    let mut failing = MockMfaProvider::new();
    failing
        .expect_get_token()
        .returning(|_, _| Err(MfaError::ProviderError("not signed in".into())));
    runtime.mfa_sources = vec![
        (MfaCodeSource::Provider, Arc::new(failing)),
        (MfaCodeSource::Person, Arc::new(MockMfaProvider::new())),
    ];
    assert!(get_mfa_code(&runtime, "serial", false).await.is_err());
}

#[tokio::test(start_paused = true)]
async fn second_invalid_totp_is_reported_without_third_attempt() {
    let mut sts = MockStsOperations::new();
    sts.expect_assume_role()
        .times(2)
        .returning(|_| Err(StsError::InvalidMfaToken));
    let mut mfa = MockMfaProvider::new();
    mfa.expect_get_token()
        .times(2)
        .returning(|_, _| Ok(Some("111111".into())));
    let result =
        execute_assume_role(&runtime(sts, mfa, MockSessionCache::new()), input(false)).await;
    assert!(
        result
            .unwrap_err()
            .to_string()
            .contains("Invalid MFA token")
    );
}

#[rstest::rstest]
#[case(StsError::InvalidCredentials, 1)]
#[case(StsError::AccessDenied("age condition".into()), 0)]
#[tokio::test]
async fn a_refused_cached_session_gives_way_to_a_new_one_even_if_removal_fails(
    #[case] error: StsError,
    #[case] removals: usize,
) {
    let mut sequence = Sequence::new();
    let mut cache = MockSessionCache::new();
    cache.expect_load().returning(|_| Ok(Some(session(3600))));
    let mut sts = MockStsOperations::new();
    sts.expect_assume_role()
        .times(1)
        .in_sequence(&mut sequence)
        .returning(move |_| Err(error.clone()));
    cache
        .expect_remove()
        .times(removals)
        .returning(|_| Err(SessionCacheError(StoreError::Backend("locked".into()))));
    let mut mfa = MockMfaProvider::new();
    mfa.expect_get_token()
        .times(1)
        .in_sequence(&mut sequence)
        .returning(|_, _| Ok(Some("123456".into())));
    sts.expect_get_session_token()
        .times(1)
        .in_sequence(&mut sequence)
        .returning(|_| Ok(sts_credentials("session-key")));
    cache
        .expect_store()
        .times(1)
        .in_sequence(&mut sequence)
        .returning(|_, _| Ok(()));
    sts.expect_assume_role()
        .times(1)
        .in_sequence(&mut sequence)
        .returning(|_| Err(StsError::AccessDenied("still denied".into())));
    let result = execute_assume_role(&runtime(sts, mfa, cache), input(true)).await;
    assert!(result.unwrap_err().to_string().contains("still denied"));
}

#[tokio::test]
async fn session_token_without_expiration_is_rejected() {
    let mut cache = MockSessionCache::new();
    cache.expect_load().returning(|_| Ok(None));
    let mut sts = MockStsOperations::new();
    sts.expect_get_session_token().returning(|_| {
        let mut c = sts_credentials("session-key");
        c.expiration = None;
        Ok(c)
    });
    let mut mfa = MockMfaProvider::new();
    mfa.expect_get_token()
        .returning(|_, _| Ok(Some("123456".into())));
    let result = execute_assume_role(&runtime(sts, mfa, cache), input(true)).await;
    assert!(result.unwrap_err().to_string().contains("expiration"));
}

#[tokio::test]
async fn cache_miss_with_no_provider_requests_manual_mfa() {
    let mut cache = MockSessionCache::new();
    cache.expect_load().returning(|_| Ok(None));
    let mut mfa = MockMfaProvider::new();
    mfa.expect_get_token().returning(|_, _| Ok(None));
    let result =
        execute_assume_role(&runtime(MockStsOperations::new(), mfa, cache), input(true)).await;
    assert!(
        matches!(result, Err(ExecutorError::MfaRequired { serial, .. }) if serial.ends_with("mfa/user"))
    );
}

/// The mocks take no call: a session in the cache is not one that the keys of the
/// profile got, and no one is asked for a code that helps nobody.
#[tokio::test]
async fn nobody_is_asked_for_a_profile_whose_keys_get_it_nothing() {
    let mut runtime = runtime(
        MockStsOperations::new(),
        MockMfaProvider::new(),
        MockSessionCache::new(),
    );
    runtime.lack = Some(crate::domain::types::KeysLack {
        reason: "a role signs".into(),
        remedy: None,
    });
    let error = execute_assume_role(&runtime, input(true))
        .await
        .unwrap_err();
    assert!(error.to_string().contains("a role signs"), "{error}");
}
