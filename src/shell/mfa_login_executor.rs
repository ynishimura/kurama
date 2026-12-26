//! Interpreter of the MFA login workflow (`kurama login`).
//!
//! It shares GetSessionToken and the TOTP-window wait with the AssumeRole
//! interpreter in `super::executor`. Unlike AssumeRole, a failed cache write
//! fails the login: storing the session is the whole point. Where nothing is
//! kept and nobody asked for it, the login still proves that it works.

use anyhow::Result;

use super::executor::{
    ExecutorError, emit_log, get_mfa_code, load_usable_session, request_session_token,
    wait_for_another_run, wait_for_next_totp_window,
};
use super::runtime::Runtime;
use crate::ports::mfa::MfaError;
use crate::ports::{SessionCacheError, StoreError};
use crate::workflows::mfa_login::{
    LoginEffect, LoginEvent, LoginInput, LoginOutput, LoginState, step,
};

/// Run the MFA login workflow to completion.
///
/// Errors keep their type in the chain: `ExecutorError` for MFA and STS
/// failures, `SessionCacheError` when the session cannot be stored.
pub async fn execute_mfa_login(runtime: &Runtime, input: LoginInput) -> Result<LoginOutput> {
    runtime.get_keys().await.map_err(ExecutorError::from)?;
    let mut state = LoginState::Initial;
    let profile = input.profile.clone();
    let mut event = LoginEvent::Start { input };

    loop {
        let (next_state, effects) = step(state, event);

        let mut effect_event = None;
        for effect in effects {
            match effect {
                LoginEffect::Log { level, message } => emit_log(level, &message),
                LoginEffect::LoadSession { mfa_serial } => {
                    let session =
                        load_usable_session(runtime, &mfa_serial, crate::adapters::clock::now())
                            .await;
                    effect_event = Some(LoginEvent::SessionLoaded { session });
                }
                LoginEffect::GetMfaToken {
                    mfa_serial,
                    rejected,
                } => {
                    effect_event = Some(match get_mfa_code(runtime, &mfa_serial, rejected).await {
                        Ok(Some((source, token))) => LoginEvent::MfaTokenReceived { token, source },
                        Ok(None) => {
                            return Err(ExecutorError::MfaRequired {
                                serial: mfa_serial,
                                profile,
                            }
                            .into());
                        }
                        Err(MfaError::SigningKeys(error)) => {
                            return Err(ExecutorError::from(error).into());
                        }
                        Err(error) => LoginEvent::MfaTokenFailed {
                            error: error.to_string(),
                        },
                    });
                }
                LoginEffect::GetSessionToken {
                    mfa_serial,
                    token,
                    duration_seconds,
                } => {
                    effect_event = Some(
                        match request_session_token(runtime, mfa_serial, token, duration_seconds)
                            .await
                        {
                            Ok(session) => LoginEvent::SessionTokenReceived { session },
                            Err((kind, error)) => LoginEvent::SessionTokenFailed { error, kind },
                        },
                    );
                }
                LoginEffect::StoreSession {
                    mfa_serial,
                    session,
                } => match runtime.session_cache.store(&mfa_serial, &session).await {
                    Err(SessionCacheError(StoreError::NotKept(reason))) if !reason.is_failure() => {
                    }
                    stored => stored?,
                },
                LoginEffect::WaitForNextTotpWindow => wait_for_next_totp_window().await,
                LoginEffect::WaitForAnotherRun => wait_for_another_run().await,
            }
        }

        state = next_state;
        event = match &state {
            LoginState::Completed { output } => return Ok(output.clone()),
            LoginState::Failed { error, kind } => {
                return Err(ExecutorError::from_failure(kind, error).into());
            }
            _ => effect_event.ok_or_else(|| {
                ExecutorError::UnexpectedState(format!("Unexpected state: {state:?}"))
            })?,
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::functions::error_mapping::StsErrorKind;
    use crate::domain::types::CachedSession;
    use crate::domain::types::NotKept;
    use crate::ports::{
        mfa::MockMfaProvider,
        session_cache::MockSessionCache,
        sts::{MockStsOperations, StsCredentials, StsError},
    };
    use crate::workflows::common::MfaCodeSource;
    use std::sync::Arc;

    const SERIAL: &str = "arn:aws:iam::123456789012:mfa/user";

    fn input(force: bool) -> LoginInput {
        LoginInput {
            profile: "ops".into(),
            mfa_serial: SERIAL.into(),
            duration_seconds: 43200,
            force,
        }
    }

    fn session_credentials() -> StsCredentials {
        StsCredentials {
            access_key_id: "ASIASESSION".into(),
            secret_access_key: "secret".into(),
            session_token: "token".into(),
            expiration: Some(
                crate::adapters::clock::now() + crate::domain::types::TimeDelta::hours(12),
            ),
        }
    }

    fn runtime(sts: MockStsOperations, mfa: MockMfaProvider, cache: MockSessionCache) -> Runtime {
        let mut runtime = Runtime::test(sts, mfa);
        runtime.session_cache = Arc::new(cache);
        runtime
    }

    #[tokio::test]
    async fn valid_cached_session_is_kept_without_mfa_or_sts() {
        let mut cache = MockSessionCache::new();
        cache.expect_load().times(1).returning(|_| {
            Ok(Some(CachedSession {
                access_key_id: "ASIASESSION".into(),
                secret_access_key: "secret".into(),
                session_token: "token".into(),
                expiration: crate::adapters::clock::now()
                    + crate::domain::types::TimeDelta::hours(3),
            }))
        });
        let output = execute_mfa_login(
            &runtime(MockStsOperations::new(), MockMfaProvider::new(), cache),
            input(false),
        )
        .await
        .unwrap();
        assert!(output.reused);
    }

    #[tokio::test]
    async fn new_session_is_requested_with_the_code_and_stored() {
        let mut cache = MockSessionCache::new();
        cache
            .expect_store()
            .times(1)
            .withf(|key, session| key == SERIAL && session.access_key_id == "ASIASESSION")
            .returning(|_, _| Ok(()));
        let mut mfa = MockMfaProvider::new();
        mfa.expect_get_token()
            .times(1)
            .returning(|_, _| Ok(Some("123456".into())));
        let mut sts = MockStsOperations::new();
        sts.expect_get_session_token()
            .times(1)
            .withf(|r| r.mfa_token == "123456" && r.duration_seconds == 43200)
            .returning(|_| Ok(session_credentials()));

        let output = execute_mfa_login(&runtime(sts, mfa, cache), input(true))
            .await
            .unwrap();
        assert!(!output.reused);
    }

    #[tokio::test(start_paused = true)]
    async fn login_retries_invalid_totp_once_and_caches_session() {
        let start = tokio::time::Instant::now();
        let mut sequence = mockall::Sequence::new();
        let mut mfa = MockMfaProvider::new();
        let mut sts = MockStsOperations::new();
        let mut cache = MockSessionCache::new();
        mfa.expect_get_token()
            .times(1)
            .in_sequence(&mut sequence)
            .returning(|_, _| Ok(Some("111111".into())));
        sts.expect_get_session_token()
            .times(1)
            .in_sequence(&mut sequence)
            .withf(|r| r.mfa_token == "111111")
            .returning(|_| Err(StsError::InvalidMfaToken));
        mfa.expect_get_token()
            .times(1)
            .in_sequence(&mut sequence)
            .returning(move |_, _| {
                let elapsed = start.elapsed().as_secs();
                assert!(
                    (2..=31).contains(&elapsed),
                    "the second code is read after the next TOTP window: {elapsed}s"
                );
                Ok(Some("222222".into()))
            });
        sts.expect_get_session_token()
            .times(1)
            .in_sequence(&mut sequence)
            .withf(|r| r.mfa_token == "222222" && r.duration_seconds == 43200)
            .returning(|_| Ok(session_credentials()));
        cache
            .expect_store()
            .times(1)
            .in_sequence(&mut sequence)
            .withf(|key, session| key == SERIAL && session.access_key_id == "ASIASESSION")
            .returning(|_, _| Ok(()));

        let output = execute_mfa_login(&runtime(sts, mfa, cache), input(true))
            .await
            .unwrap();
        assert!(!output.reused);
    }

    #[tokio::test(start_paused = true)]
    async fn a_rejected_code_ends_the_login_with_the_session_another_run_stored() {
        let mut cache = MockSessionCache::new();
        let mut loads = 0;
        cache.expect_load().times(2).returning(move |_| {
            loads += 1;
            Ok((loads == 2).then(|| CachedSession {
                access_key_id: "ASIASESSION".into(),
                secret_access_key: "secret".into(),
                session_token: "token".into(),
                expiration: crate::adapters::clock::now()
                    + crate::domain::types::TimeDelta::hours(12),
            }))
        });
        let mut mfa = MockMfaProvider::new();
        mfa.expect_get_token()
            .times(1)
            .returning(|_, _| Ok(Some("111111".into())));
        let mut sts = MockStsOperations::new();
        sts.expect_get_session_token()
            .times(1)
            .returning(|_| Err(StsError::InvalidMfaToken));
        let output = execute_mfa_login(&runtime(sts, mfa, cache), input(false))
            .await
            .unwrap();
        assert!(output.reused);
    }

    #[tokio::test(start_paused = true)]
    async fn login_asks_again_for_a_typed_code_without_a_wait() {
        let start = tokio::time::Instant::now();
        let mut typed = MockMfaProvider::new();
        let mut asked = 0;
        typed
            .expect_get_token()
            .times(2)
            .returning(move |_, rejected| {
                assert_eq!(rejected, asked == 1, "only the second question says why");
                asked += 1;
                Ok(Some(format!("{asked}{asked}{asked}{asked}{asked}{asked}")))
            });
        let mut sts = MockStsOperations::new();
        sts.expect_get_session_token().times(2).returning(|r| {
            if r.mfa_token == "222222" {
                Ok(session_credentials())
            } else {
                Err(StsError::InvalidMfaToken)
            }
        });
        let mut cache = MockSessionCache::new();
        cache.expect_store().times(1).returning(|_, _| Ok(()));
        let mut runtime = runtime(sts, MockMfaProvider::new(), cache);
        runtime.mfa_sources = vec![(MfaCodeSource::Person, Arc::new(typed))];

        execute_mfa_login(&runtime, input(true)).await.unwrap();
        assert_eq!(start.elapsed().as_secs(), 0);
    }

    #[tokio::test]
    async fn failed_store_fails_the_login_with_the_cache_error() {
        let mut cache = MockSessionCache::new();
        cache
            .expect_store()
            .returning(|_, _| Err(SessionCacheError(StoreError::Backend("locked".into()))));
        let mut mfa = MockMfaProvider::new();
        mfa.expect_get_token()
            .returning(|_, _| Ok(Some("123456".into())));
        let mut sts = MockStsOperations::new();
        sts.expect_get_session_token()
            .returning(|_| Ok(session_credentials()));

        let error = execute_mfa_login(&runtime(sts, mfa, cache), input(true))
            .await
            .unwrap_err();
        assert!(
            error.downcast_ref::<SessionCacheError>().is_some(),
            "{error:#}"
        );
    }

    /// The session came from STS, so the login works; a store the person
    /// asked for and did not get is the one that stops `login x && batch`.
    #[tokio::test]
    async fn only_a_store_that_was_asked_for_fails_the_login() {
        for (reason, works) in [
            (NotKept::NotOptedIn, true),
            (NotKept::NoUnlockedKeyring, false),
        ] {
            let mut cache = MockSessionCache::new();
            cache
                .expect_store()
                .times(1)
                .returning(move |_, _| Err(SessionCacheError(reason.into())));
            let mut mfa = MockMfaProvider::new();
            mfa.expect_get_token()
                .returning(|_, _| Ok(Some("123456".into())));
            let mut sts = MockStsOperations::new();
            sts.expect_get_session_token()
                .times(1)
                .returning(|_| Ok(session_credentials()));
            let login = execute_mfa_login(&runtime(sts, mfa, cache), input(true)).await;
            assert_eq!(login.is_ok(), works, "{login:?}");
        }
    }

    #[tokio::test]
    async fn missing_mfa_provider_is_mfa_required() {
        let mut mfa = MockMfaProvider::new();
        mfa.expect_get_token().returning(|_, _| Ok(None));

        let error = execute_mfa_login(
            &runtime(MockStsOperations::new(), mfa, MockSessionCache::new()),
            input(true),
        )
        .await
        .unwrap_err();
        assert!(matches!(
            error.downcast_ref::<ExecutorError>(),
            Some(ExecutorError::MfaRequired { serial, profile }) if serial == SERIAL && profile == "ops"
        ));
    }

    #[tokio::test]
    async fn rejected_session_request_is_an_sts_failure() {
        let mut mfa = MockMfaProvider::new();
        mfa.expect_get_token()
            .returning(|_, _| Ok(Some("123456".into())));
        let mut sts = MockStsOperations::new();
        sts.expect_get_session_token()
            .returning(|_| Err(StsError::AccessDenied("denied".into())));

        let error = execute_mfa_login(&runtime(sts, mfa, MockSessionCache::new()), input(true))
            .await
            .unwrap_err();
        assert!(matches!(
            error.downcast_ref::<ExecutorError>(),
            Some(ExecutorError::StsFailed {
                kind: StsErrorKind::AccessDenied,
                ..
            })
        ));
    }
}
