//! Pure state transitions; clocks and I/O belong to the shell.
use super::types::*;
use crate::domain::functions::{
    AssumeRoleInput as DomainInput, build_assume_role_params, error_mapping::StsErrorKind,
};
use crate::ports::sts::SourceCredentials;
use crate::workflows::common::{FailureKind, LogLevel, MfaCodeSource, NextCode, SentCode};

pub fn step(
    state: AssumeRoleState,
    event: AssumeRoleEvent,
) -> (AssumeRoleState, Vec<AssumeRoleEffect>) {
    use AssumeRoleEvent as Event;
    use AssumeRoleState as State;
    match (state, event) {
        (State::Initial, Event::Start { input })
            if !input.profile.can_assume_role() && input.readonly =>
        {
            failed(
                format!(
                    "profile '{}' {}: --readonly cannot attach ReadOnlyAccess",
                    input.profile.name(),
                    input.profile.why_not_read_only()
                ),
                FailureKind::InvalidProfile,
            )
        }
        (State::Initial, Event::Start { input })
            if !input.profile.can_assume_role() && !input.profile.requires_mfa() =>
        {
            (
                State::ReadingKeys { input },
                vec![AssumeRoleEffect::ReadProfileKeys],
            )
        }
        (State::ReadingKeys { input }, Event::ProfileKeysRead { credentials }) => {
            complete_without_assuming(&input, credentials)
        }
        (State::ReadingKeys { .. }, Event::ProfileKeysFailed { error, kind }) => {
            failed(error, FailureKind::Sts(kind))
        }
        (State::Initial, Event::Start { mut input }) => {
            let token = input.mfa_token.take();
            let (state, effects) = if input.profile.requires_mfa() {
                if let Some(token) = token {
                    let typed = SentCode {
                        source: MfaCodeSource::Person,
                        rejected_before: 0,
                    };
                    mfa_received(input, token, typed, CacheAnswer::Unusable)
                } else if input.session_cache.enabled {
                    load_session(input, 0)
                } else {
                    wait_for_mfa(input, 0, CacheAnswer::Unusable)
                }
            } else {
                assume(input, token, CredentialSource::Default)
            };
            (state, effects)
        }
        (State::LoadingSession { input, rejected }, Event::SessionLoaded { session }) => {
            match session {
                Some(session) if !input.profile.can_assume_role() => {
                    complete_without_assuming(&input, session_credentials(&session))
                }
                Some(session) => assume(
                    input,
                    None,
                    CredentialSource::Session {
                        session,
                        fresh: false,
                    },
                ),
                None => wait_for_mfa(input, rejected, CacheAnswer::Empty),
            }
        }
        (
            State::WaitingForMfa {
                input,
                rejected,
                cache,
            },
            Event::MfaTokenReceived { token, source },
        ) => {
            let code = SentCode {
                source,
                rejected_before: rejected,
            };
            mfa_received(input, token, code, cache)
        }
        (State::WaitingForMfa { .. }, Event::MfaTokenFailed { error }) => failed(
            format!("Failed to get MFA token: {error}"),
            FailureKind::Mfa,
        ),
        (State::GettingSessionToken { input, .. }, Event::SessionTokenReceived { session }) => {
            let store = input
                .session_cache
                .enabled
                .then(|| AssumeRoleEffect::StoreSession {
                    mfa_serial: serial(&input),
                    session: session.clone(),
                });
            let (state, mut effects) = if input.profile.can_assume_role() {
                assume(
                    input,
                    None,
                    CredentialSource::Session {
                        session,
                        fresh: true,
                    },
                )
            } else {
                complete_without_assuming(&input, session_credentials(&session))
            };
            effects.splice(0..0, store);
            (state, effects)
        }
        (
            State::GettingSessionToken { input, code, cache },
            Event::SessionTokenFailed {
                kind: StsErrorKind::InvalidMfaToken,
                error,
            },
        ) => mfa_rejected(input, code, cache, error),
        (State::GettingSessionToken { .. }, Event::SessionTokenFailed { error, kind }) => {
            failed(error, FailureKind::Sts(kind))
        }
        (
            State::Assuming {
                input,
                session_name,
                ..
            },
            Event::AssumeRoleSucceeded { credentials },
        ) => (
            State::Completed {
                output: AssumeRoleOutput {
                    credentials,
                    profile_name: input.profile.name().to_string(),
                    session_name: Some(session_name),
                },
            },
            vec![AssumeRoleEffect::Log {
                level: LogLevel::Info,
                message: format!(
                    "Successfully assumed role for profile '{}'",
                    input.profile.name()
                ),
            }],
        ),
        (
            State::Assuming {
                input,
                source: CredentialSource::Code(code),
                ..
            },
            Event::AssumeRoleFailed {
                kind: StsErrorKind::InvalidMfaToken,
                error,
            },
        ) => mfa_rejected(input, code, CacheAnswer::Unusable, error),
        (
            State::Assuming {
                input,
                source: CredentialSource::Session { fresh: false, .. },
                ..
            },
            Event::AssumeRoleFailed {
                kind: StsErrorKind::InvalidCredentials,
                ..
            },
        ) => {
            let invalidate = AssumeRoleEffect::InvalidateSession {
                mfa_serial: serial(&input),
            };
            let (state, mut effects) = wait_for_mfa(input, 0, CacheAnswer::Unusable);
            effects.insert(0, invalidate);
            effects.insert(
                0,
                AssumeRoleEffect::Log {
                    level: LogLevel::Warn,
                    message: "# cached MFA session rejected, refreshing".into(),
                },
            );
            (state, effects)
        }
        // The role may ask for a newer session than this one, which stays for
        // the roles it opens; a fresh one replaces it.
        (
            State::Assuming {
                input,
                source: CredentialSource::Session { fresh: false, .. },
                ..
            },
            Event::AssumeRoleFailed {
                kind: StsErrorKind::AccessDenied,
                error,
            },
        ) => {
            let (state, mut effects) = wait_for_mfa(input, 0, CacheAnswer::Denied(error));
            effects.insert(
                0,
                AssumeRoleEffect::Log {
                    level: LogLevel::Warn,
                    message: "# AWS denied the role to the cached MFA session, trying a new one"
                        .into(),
                },
            );
            (state, effects)
        }
        (State::Assuming { .. }, Event::AssumeRoleFailed { error, kind }) => {
            failed(error, FailureKind::Sts(kind))
        }
        (state, _) => (state, vec![]),
    }
}

fn serial(input: &AssumeRoleInput) -> String {
    // These states are only entered after requires_mfa() succeeds.
    input
        .profile
        .mfa_serial_raw()
        .expect("MFA workflow requires a serial")
        .to_string()
}

fn load_session(input: AssumeRoleInput, rejected: u8) -> (AssumeRoleState, Vec<AssumeRoleEffect>) {
    let mfa_serial = serial(&input);
    (
        AssumeRoleState::LoadingSession { input, rejected },
        vec![AssumeRoleEffect::LoadSession { mfa_serial }],
    )
}

fn wait_for_mfa(
    input: AssumeRoleInput,
    rejected: u8,
    cache: CacheAnswer,
) -> (AssumeRoleState, Vec<AssumeRoleEffect>) {
    let mfa_serial = serial(&input);
    (
        AssumeRoleState::WaitingForMfa {
            input,
            rejected,
            cache,
        },
        vec![AssumeRoleEffect::GetMfaToken { mfa_serial }],
    )
}

/// AWS rejected `code`: get another one, or fail with what AWS said.
fn mfa_rejected(
    input: AssumeRoleInput,
    code: SentCode,
    cache: CacheAnswer,
    error: String,
) -> (AssumeRoleState, Vec<AssumeRoleEffect>) {
    let rejected = code.rejected_before + 1;
    match code.after_rejection() {
        None => failed(error, FailureKind::Sts(StsErrorKind::InvalidMfaToken)),
        Some(NextCode::AskedAgain) => wait_for_mfa(input, rejected, cache),
        Some(NextCode::InTheNextWindow) => {
            let (state, mut effects) = match cache {
                // A run beside this one that sent the same code has stored a
                // session by then.
                CacheAnswer::Empty => load_session(input, rejected),
                // To load the session AWS did not accept once more would lead
                // back here, without an end.
                CacheAnswer::Unusable | CacheAnswer::Denied(_) => {
                    wait_for_mfa(input, rejected, cache)
                }
            };
            effects.insert(0, AssumeRoleEffect::WaitForNextTotpWindow);
            (state, effects)
        }
    }
}

fn mfa_received(
    input: AssumeRoleInput,
    token: String,
    code: SentCode,
    cache: CacheAnswer,
) -> (AssumeRoleState, Vec<AssumeRoleEffect>) {
    // An IAM user profile has no AssumeRole to hand the code to: its MFA
    // session is the credential, cached or not.
    if input.session_cache.enabled || !input.profile.can_assume_role() {
        let effect = AssumeRoleEffect::GetSessionToken {
            mfa_serial: serial(&input),
            token,
            duration_seconds: input.session_cache.duration_seconds,
        };
        (
            AssumeRoleState::GettingSessionToken { input, code, cache },
            vec![effect],
        )
    } else {
        assume(input, Some(token), CredentialSource::Code(code))
    }
}

fn assume(
    input: AssumeRoleInput,
    token: Option<String>,
    source: CredentialSource,
) -> (AssumeRoleState, Vec<AssumeRoleEffect>) {
    let params = build_assume_role_params(&DomainInput {
        profile: &input.profile,
        mfa_token: token,
        readonly: input.readonly,
        session_name_config: input.session_name_config.clone(),
    });
    match params {
        Ok(params) => {
            let mut request = params.to_request();
            if let CredentialSource::Session { session, .. } = &source {
                request.source_credentials = Some(SourceCredentials {
                    access_key_id: session.access_key_id.clone(),
                    secret_access_key: session.secret_access_key.clone(),
                    session_token: session.session_token.clone(),
                });
            }
            (
                AssumeRoleState::Assuming {
                    input,
                    session_name: params.session_name,
                    source,
                },
                vec![AssumeRoleEffect::AssumeRole { request }],
            )
        }
        Err(error) => failed(error, FailureKind::InvalidProfile),
    }
}

/// The credentials of an MFA session, as the workflow hands them out.
fn session_credentials(
    session: &crate::domain::types::CachedSession,
) -> crate::domain::Credentials {
    crate::domain::Credentials::new(
        session.access_key_id.clone(),
        session.secret_access_key.clone(),
        Some(session.session_token.clone()),
        Some(session.expiration),
    )
}

/// A profile kurama assumes no role for ends with its own credentials: an IAM
/// user's long-term keys, the MFA session they got, or what the AWS SDK got
/// from the source the profile names.
fn complete_without_assuming(
    input: &AssumeRoleInput,
    credentials: crate::domain::Credentials,
) -> (AssumeRoleState, Vec<AssumeRoleEffect>) {
    let profile_name = input.profile.name().to_string();
    let message = format!("Using the credentials of profile '{profile_name}' as they are");
    (
        AssumeRoleState::Completed {
            output: AssumeRoleOutput {
                credentials,
                profile_name,
                session_name: None,
            },
        },
        vec![AssumeRoleEffect::Log {
            level: LogLevel::Info,
            message,
        }],
    )
}

fn failed(error: String, kind: FailureKind) -> (AssumeRoleState, Vec<AssumeRoleEffect>) {
    (
        AssumeRoleState::Failed {
            error: error.clone(),
            kind,
        },
        vec![AssumeRoleEffect::Log {
            level: LogLevel::Warn,
            message: error,
        }],
    )
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
