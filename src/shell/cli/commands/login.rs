//! `kurama login <PROFILE> [--force] [--no-browser]`: make the credential
//! source ready for unattended use.
//!
//! An AWS profile gets an MFA session for its MFA device, stored in the
//! session cache; a profile without `mfa_serial` has nothing to log in to
//! and succeeds. An SSO profile, or a role whose keys come from one, gets a
//! login of IAM Identity Center. Settings that give no keys fail as they do
//! in every run. Without the session cache the MFA session would be thrown
//! away, so that configuration is an error instead of a silent no-op.
//!
//! A Linux run that keeps nothing, and was not asked to, still logs in, which
//! proves that the login works, and succeeds; it says that what it got ends
//! with the command, why, and what to do about it.
//!
//! An `[auth.*]` source of kind `oauth` runs its grant and stores the
//! token; a usable stored token makes it a no-op. A token that cannot be
//! stored is a failure here even though it is usable, because the next
//! unattended run would find nothing and ask for a person again.
//!
//! A source with a `keychain://` reference first gets the key a person pastes
//! for it: one that is there is kept, `--force` asks for a new one, and one
//! that cannot be read is an error. For an `oauth` source it is the client
//! secret, and the grant comes after it.
//!
//! Any other source of kind `token` or `secrets` has nothing to authorize and
//! nothing to store: its values are read from secret stores on every use,
//! so `login` succeeds and says so, the way a profile without `mfa_serial`
//! does.

use anyhow::{Context, Result};

use super::source::{CredentialSource, ensure_source_token, resolve_source};
use crate::adapters::aws::sdk_files::read_signing_keys;
use crate::adapters::config::Config;
use crate::adapters::credential_store::choose_store;
use crate::adapters::error::CoreError;
use crate::adapters::pasted_keys;
use crate::console::{ask, progress};
use crate::domain::Profile;
use crate::domain::functions::operation_command::shell_quote;
use crate::domain::functions::pasted_key::Pasted;
use crate::domain::functions::profile_status::describe_remaining;
use crate::domain::types::{AuthSource, EndpointSource, OAuthClientConfig, SigningKeys};
use crate::ports::sts::StsError;
use crate::ports::{PastedKeyError, StoreError, TokenStoreError};
use crate::shell::api_runtime::ApiRuntimeOptions;
use crate::shell::executor::ExecutorError;
use crate::shell::key_prompt::KeyQuestion;
use crate::shell::mfa_login_executor::execute_mfa_login;
use crate::shell::not_kept::{leave_a_failure_to_the_error, report_not_kept};
use crate::shell::runtime::Runtime;
use crate::shell::sso_login::{LoginOptions, ensure_sso_login};
use crate::shell::tui::terminal::can_ask_a_person;
use crate::workflows::mfa_login::LoginInput;
use crate::workflows::oauth_token::TokenMode;

pub async fn handle_login_command(
    profile_name: &str,
    force: bool,
    no_browser: bool,
    verbose: bool,
    config: Config,
) -> Result<()> {
    match resolve_source(&config, profile_name).await? {
        CredentialSource::Aws(profile) => {
            login_aws(&profile, LoginOptions { force, no_browser }, config).await
        }
        CredentialSource::Auth(source) => {
            let pasted = source.pasted_noun();
            if let Some(noun) = pasted {
                ensure_pasted_key(&source, noun, force, &config).await?;
            }
            match source {
                AuthSource::OAuth(client) => {
                    login_oauth(&client, force, no_browser, verbose, config).await
                }
                AuthSource::Token(_) if pasted.is_some() => Ok(()),
                AuthSource::Token(source) => {
                    login_read_each_time(&source.name, "a credential issued elsewhere");
                    Ok(())
                }
                AuthSource::Secrets(source) => {
                    login_read_each_time(&source.name, "secrets read on each use");
                    Ok(())
                }
            }
        }
    }
}

/// Keep the key a person pastes for `source`, unless one is there and no new one
/// is asked for.
async fn ensure_pasted_key(
    source: &AuthSource,
    noun: &str,
    force: bool,
    config: &Config,
) -> Result<(), PastedKeyError> {
    let name = source.name();
    let store = pasted_keys::find_store(name)?;
    let mut command = format!("kurama login {}", shell_quote(name));
    if force {
        command.push_str(" --force");
    } else {
        match pasted_keys::load(name) {
            Ok(_) => {
                progress!(
                    "# The {noun} of '{name}' is in the {store}; `{command} --force` replaces it"
                );
                return Ok(());
            }
            // An agent is told what is missing, and a person is asked for it.
            Err(PastedKeyError::Missing { .. }) if can_ask_a_person() => {}
            Err(error) => return Err(error),
        }
    }
    let question = KeyQuestion {
        noun,
        name,
        command: &command,
    };
    let hidden = question.hide_input()?;
    ask(&format!("{}\n", name_recipients(source, config)));
    loop {
        match question.ask(&hidden).await? {
            Pasted::Key(key) => {
                pasted_keys::store(name, &key)?;
                progress!(
                    "# The {noun} of '{name}' is in the {store} now; nothing has tried it yet"
                );
                return Ok(());
            }
            Pasted::Reference(_) => ask(&format!(
                "That names where the {noun} is, which config.toml says: end this with Enter and run `kurama config set {} '\"<reference>\"'`.\n",
                shell_quote(&format!("auth.{name}.{}", noun.replace(' ', "_")))
            )),
        }
    }
}

/// Who gets the key of `source`: config.toml decides it, and the person may not
/// have written it.
fn name_recipients(source: &AuthSource, config: &Config) -> String {
    let host = |url: &str| {
        let url = url::Url::parse(url).ok();
        url.and_then(|url| url.host_str().map(str::to_owned))
            .unwrap_or_default()
    };
    let recipients: Vec<String> = match source {
        AuthSource::OAuth(client) => vec![match &client.endpoints {
            EndpointSource::Issuer(issuer) => host(issuer),
            EndpointSource::Explicit(endpoints) => host(&endpoints.token_url),
        }],
        AuthSource::Token(_) | AuthSource::Secrets(_) => config
            .api_profiles()
            .iter()
            .filter(|api| api.auth.as_deref() == Some(source.name()))
            .map(|api| format!("{} ([api.{}])", host(&api.base_url.to_string()), api.name))
            .collect(),
    };
    match recipients.is_empty() {
        true => "No [api.*] of config.toml sends it anywhere yet.".to_owned(),
        false => format!("config.toml sends it to {}.", recipients.join(" and ")),
    }
}

/// Nothing is authorized and nothing is cached: saying so is the whole of
/// `login` here, and it keeps `kurama login <source>` from being an error a
/// person has to learn does not apply.
fn login_read_each_time(name: &str, what: &str) {
    progress!("# Source '{name}' uses {what}; there is nothing to log in to");
}

async fn login_aws(profile: &Profile, options: LoginOptions, config: Config) -> Result<()> {
    let profile_name = profile.name();
    let Some(mfa_serial) = profile.mfa_serial_raw().map(str::to_string) else {
        let keys = read_signing_keys(&config.onepassword).await(profile);
        return login_without_mfa(profile, &keys, options).await;
    };
    if !config.aws.session_cache.enabled {
        return Err(CoreError::config(
            "`kurama login` stores the MFA session in the session cache, but [aws.session_cache] enabled = false",
        )
        .into());
    }

    let duration_seconds = config.aws.session_cache.duration;
    let runtime = Runtime::from_config(config, profile).await;
    let output = execute_mfa_login(
        &runtime,
        LoginInput {
            mfa_serial: mfa_serial.clone(),
            duration_seconds,
            force: options.force,
        },
    )
    .await
    .context("MFA login failed")?;

    if report_unkept_login(&format!("MFA session for {mfa_serial}"), profile_name) {
        progress!(
            "# Or `kurama env {}`, which asks once: other programs in this shell then have the credentials until they expire",
            shell_quote(profile_name)
        );
        return Ok(());
    }
    let remaining = describe_remaining(output.expiration, crate::adapters::clock::now());
    if output.reused {
        progress!(
            "# MFA session for {mfa_serial} is still valid ({remaining} left); use --force for a new one"
        );
    } else {
        progress!("# Logged in: MFA session for {mfa_serial} is valid for {remaining}");
    }
    Ok(())
}

/// What stops every run stops this too.
async fn login_without_mfa(
    profile: &Profile,
    keys: &SigningKeys,
    options: LoginOptions,
) -> Result<()> {
    if let SigningKeys::Sso {
        profile, portal, ..
    } = keys
    {
        let expires_at = ensure_sso_login(profile, portal, options)
            .await
            .map_err(ExecutorError::from)?;
        progress!(
            "# Logged in: the IAM Identity Center login of profile '{profile}' is valid until {} ({} left)",
            expires_at.utc_seconds(),
            describe_remaining(expires_at, crate::adapters::clock::now())
        );
        return Ok(());
    }
    if let Some(lack) = keys.lack_for(profile) {
        return Err(ExecutorError::from(StsError::KeysLacking(lack)).into());
    }
    progress!(
        "# Profile '{}' has no mfa_serial; nothing to log in to",
        profile.name()
    );
    Ok(())
}

/// Say that `credential` ends with this command, when no store was there to
/// take it. One that failed to has failed the login by now.
fn report_unkept_login(credential: &str, name: &str) -> bool {
    let Err(reason) = choose_store() else {
        return false;
    };
    report_not_kept(
        &format!("Login works, but the {credential} is not kept: it lasts for this command only"),
        reason,
        &shell_quote(name),
    );
    true
}

async fn login_oauth(
    client: &OAuthClientConfig,
    force: bool,
    no_browser: bool,
    verbose: bool,
    config: Config,
) -> Result<()> {
    let mode = if force {
        TokenMode::ForceGrant
    } else {
        TokenMode::Reuse
    };
    let options = ApiRuntimeOptions {
        open_browser: !no_browser,
        report_secret_reads: verbose,
        ..ApiRuntimeOptions::default()
    };
    leave_a_failure_to_the_error();
    let output = ensure_source_token(config, client, mode, options).await?;
    let name = &client.name;
    if let Some(error) = output.cache_error {
        // `login` exists to make the source ready for an unattended run. A
        // token it could not store has not done that, so saying "logged in"
        // would send the caller into a loop through the same exit code 3.
        let what = format!("the token for '{name}' was issued but could not be stored");
        return Err(match error {
            // Kept as they are, for their hints.
            TokenStoreError(StoreError::NotKept(_) | StoreError::TooLong(_)) => {
                anyhow::Error::new(error).context(what)
            }
            _ => TokenStoreError(StoreError::Backend(format!("{what}: {error}"))).into(),
        });
    }
    if report_unkept_login(&format!("token for '{name}'"), name) {
        return Ok(());
    }
    let validity = match output.token.expires_at {
        Some(expires_at) => format!(
            "valid for {}",
            describe_remaining(expires_at, crate::adapters::clock::now())
        ),
        None => "valid until the API rejects it".to_string(),
    };
    if output.reused {
        progress!("# Token for '{name}' is still {validity}; use --force for a new one");
    } else {
        progress!("# Logged in: token for '{name}' is {validity}");
    }
    Ok(())
}
