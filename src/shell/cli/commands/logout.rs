//! `kurama logout <PROFILE> | --all`: remove cached MFA sessions and stored
//! OAuth tokens, and end a login of IAM Identity Center.
//!
//! AWS sessions are keyed by MFA device, so logging out one profile also
//! logs out every other profile that uses the same device. An `[auth.*]`
//! source of kind `oauth` drops its token from the token store. A source of
//! kind `token` stores nothing, and `--all` does not name it.
//!
//! The login of IAM Identity Center is the AWS CLI's too: `logout <PROFILE>`
//! ends it for all its profiles, and `--all` leaves it and says so.
//!
//! `logout <NAME>` looks in the stores for the name, whatever config.toml says
//! of it by now: with the section gone nothing else would reach what was kept.
//!
//! The key a person pasted for a source goes with `logout <NAME>` alone. An
//! agent's run removes none. `--all` repairs a broken cache, and a pasted key
//! is none: it leaves them and says so.
//!
//! A run that keeps nothing has nothing to remove, and says so. A store the
//! person asked for and that failed is an error.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use anyhow::Result;

use super::source::check_name_collisions;
use crate::adapters::aws::sdk_files::read_signing_keys;
use crate::adapters::config::Config;
use crate::adapters::credential_store::choose_store;
use crate::adapters::keychain::Dialogs;
use crate::adapters::pasted_keys;
use crate::adapters::profile::{find_profile, list_profiles};
use crate::adapters::session_cache::create_session_cache;
use crate::adapters::token_store::create_token_store;
use crate::adapters::utils::path::get_locks_dir;
use crate::console::progress;
use crate::domain::Profile;
use crate::domain::functions::operation_command::shell_quote;
use crate::domain::types::{AuthSource, NotKept, ProfileAuth, SigningKeys, SsoLogin};
use crate::ports::{
    PastedKeyError, SessionCache, SessionCacheError, StoreError, TokenStore, TokenStoreError,
};
use crate::shell::agent_policy::{PastedKeyDenied, is_agent_run};
use crate::shell::api_runtime::lock_or_open_login;
use crate::shell::cli::executor::CliExecutorError;
use crate::shell::executor::ExecutorError;
use crate::shell::sso_login::end_sso_login;

/// Which credentials to remove.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LogoutTarget {
    /// The session of this AWS profile's MFA device and its login of IAM
    /// Identity Center, or this source's token and pasted key
    Profile(String),
    /// Every MFA device of the AWS profiles and every `[auth.*]` token
    All,
}

pub async fn handle_logout_command(target: &LogoutTarget, config: &Config) -> Result<()> {
    let profiles = list_profiles(config)?;
    check_name_collisions(&profiles, config)?;
    let (aws_profiles, auth_names): (Vec<Profile>, Vec<String>) = match target {
        LogoutTarget::All => (profiles, stored_token_sources(config)),
        LogoutTarget::Profile(name) => {
            let removed = remove_pasted_key(name)?;
            let profile = find_profile(&profiles, name);
            let token = if stored_token_sources(config).contains(name) {
                Ok(true)
            } else {
                find_token(name, create_token_store(Dialogs::Off).as_ref()).await
            };
            let has_token = token == Ok(true);
            if profile.is_none() && !has_token {
                if removed {
                    return Ok(());
                }
                if config.auth.contains_key(name) {
                    progress!("{}", say_nothing_kept(name, config));
                    return Ok(());
                }
                let kept = match token {
                    Ok(_) => format!("nothing was kept for '{name}'"),
                    Err(why) => {
                        format!("no store can be asked what was kept for '{name}' ({why})")
                    }
                };
                let error = CliExecutorError::ProfileNotFound(name.clone());
                return Err(anyhow::Error::from(error).context(kept));
            }
            let token = has_token.then(|| name.clone());
            (profile.into_iter().collect(), token.into_iter().collect())
        }
    };
    let find_keys = read_signing_keys(&config.onepassword).await;
    let is_all = *target == LogoutTarget::All;
    let has_told_sso = match aws_profiles.first() {
        _ if is_all => name_sso_logins(&aws_profiles, find_keys),
        Some(profile) => end_login_of(profile, find_keys(profile)).await?,
        None => false,
    };
    if let Err(reason) = choose_store()
        && !reason.is_failure()
    {
        if is_all || !has_told_sso {
            progress!(
                "# Nothing was cleared: this run keeps no login ({reason}); what another run kept in a Linux keyring (KURAMA_SESSION_STORE) is still there"
            );
        }
        return Ok(());
    }
    // Removing must work even when caching is disabled in configuration.
    let cache = create_session_cache(true, Dialogs::Allowed);
    let mut removed = clear_sessions(&aws_profiles, cache.as_ref()).await?;
    if !auth_names.is_empty() {
        let store = create_token_store(Dialogs::Allowed);
        removed.extend(clear_tokens(&auth_names, store.as_ref(), &get_locks_dir()?).await?);
    }
    let left = match target {
        LogoutTarget::All => name_removals(config),
        LogoutTarget::Profile(_) => vec![],
    };
    if !left.is_empty() {
        progress!(
            "# Left the keys a person pasted, which kurama cannot fetch again; to remove one: {}",
            left.join(", ")
        );
    } else if removed.is_empty() && !has_told_sso {
        progress!("# No MFA device or token configured; nothing to log out");
    }
    Ok(())
}

/// End the login of IAM Identity Center that gives `profile` its `keys`.
/// `false` where they do not come from one, and nothing was said.
async fn end_login_of(profile: &Profile, keys: SigningKeys) -> Result<bool> {
    let SigningKeys::Sso {
        profile, portal, ..
    } = keys
    else {
        return Ok(warn_of_refused_settings(profile, &keys));
    };
    let name = portal.login_name();
    let ended = end_sso_login(&profile, &portal)
        .await
        .map_err(ExecutorError::from)?;
    let Some(ended) = ended else {
        progress!("# No login of IAM Identity Center is kept for '{name}'; nothing to log out");
        return Ok(true);
    };
    progress!(
        "# Logged out: the IAM Identity Center login '{name}' is gone, for every profile that uses it and for the AWS CLI"
    );
    if let Some(error) = ended.untold {
        progress!("# warning: the session behind it may go on: {error}");
    }
    progress!("# Role credentials that a program got before stay valid until they expire");
    Ok(true)
}

/// The AWS CLI takes some settings that the SDK refuses, and can have a login.
fn warn_of_refused_settings(profile: &Profile, keys: &SigningKeys) -> bool {
    let (ProfileAuth::Sso(_), SigningKeys::Unusable(why)) = (profile.auth(), keys) else {
        return false;
    };
    progress!(
        "# warning: a login of IAM Identity Center was not looked for, as the settings of profile '{}' cannot be used: {why}",
        profile.name()
    );
    true
}

/// Name what ends each login of IAM Identity Center that is there, by the first
/// of its profiles; `false` where nothing was said.
fn name_sso_logins(profiles: &[Profile], find_keys: impl Fn(&Profile) -> SigningKeys) -> bool {
    let mut profiles: Vec<_> = profiles.iter().collect();
    profiles.sort_by_key(|profile| profile.name());
    let mut has_warned = false;
    let mut commands = BTreeMap::new();
    for profile in profiles {
        match find_keys(profile) {
            SigningKeys::Sso {
                profile,
                portal,
                login: SsoLogin::Valid { .. } | SsoLogin::Expired { .. },
                ..
            } => {
                let command = format!("`kurama logout {}`", shell_quote(&profile));
                let login = portal.login_name().to_owned();
                commands.entry(login).or_insert(command);
            }
            keys => has_warned |= warn_of_refused_settings(profile, &keys),
        }
    }
    if commands.is_empty() {
        return has_warned;
    }
    let commands: Vec<_> = commands.into_values().collect();
    progress!(
        "# Left the logins of IAM Identity Center, which the AWS CLI uses too; to end one: {}",
        commands.join(", ")
    );
    true
}

/// Whether there was one.
fn remove_pasted_key(name: &str) -> Result<bool> {
    if !pasted_keys::is_kept(name) {
        return Ok(false);
    }
    if is_agent_run() {
        return Err(PastedKeyDenied::Remove(name.to_owned()).into());
    }
    pasted_keys::remove(name)?;
    progress!("# Removed the pasted key of '{name}'");
    Ok(true)
}

/// Whether there is a token for `name`, one that cannot be read included, or
/// why this run has no store to look in.
async fn find_token(name: &str, store: &dyn TokenStore) -> Result<bool, NotKept> {
    match store.load(name).await {
        Ok(token) => Ok(token.is_some()),
        Err(TokenStoreError(StoreError::NotKept(why))) => Err(why),
        Err(_) => Ok(true),
    }
}

fn say_nothing_kept(name: &str, config: &Config) -> String {
    if !pasted_key_sources(config)
        .iter()
        .any(|source| source == name)
    {
        return format!(
            "# Source '{name}' uses a credential issued elsewhere; there is nothing to remove"
        );
    }
    match pasted_keys::find_store(name) {
        Err(PastedKeyError::NoStore { why, .. }) => {
            format!("# Nothing was removed for '{name}': {why}")
        }
        _ => format!("# Nothing was kept for '{name}'"),
    }
}

/// What removes each pasted key that is there, one that cannot be read included.
fn name_removals(config: &Config) -> Vec<String> {
    let mut names = pasted_key_sources(config);
    names.retain(|name| pasted_keys::is_kept(name));
    let command = |name: &String| format!("`kurama logout {}`", shell_quote(name));
    names.iter().map(command).collect()
}

/// The sources whose key a person pastes, by name.
pub fn pasted_key_sources(config: &Config) -> Vec<String> {
    let mut sources = config.auth_sources();
    sources.retain(|source| source.pasted_noun().is_some());
    sources
        .iter()
        .map(|source| source.name().to_owned())
        .collect()
}

/// The sources that can have a token in the store: only a grant writes one,
/// so a `kind = "token"` source is not among them.
pub fn stored_token_sources(config: &Config) -> Vec<String> {
    config
        .auth_sources()
        .into_iter()
        .filter(|source| matches!(source, AuthSource::OAuth(_)))
        .map(|source| source.name().to_string())
        .collect()
}

/// Remove the session of each distinct MFA device; returns the removed keys.
pub async fn clear_sessions(
    profiles: &[Profile],
    cache: &dyn SessionCache,
) -> Result<Vec<String>, SessionCacheError> {
    let keys: BTreeSet<&str> = profiles
        .iter()
        .filter_map(Profile::mfa_serial_raw)
        .collect();
    let mut removed = Vec::new();
    for key in keys {
        cache.remove(key).await?;
        progress!("# Cleared MFA session: {key}");
        removed.push(key.to_string());
    }
    Ok(removed)
}

/// Remove the token of each `[auth.*]` source; returns the removed names. A
/// run that is renewing one stores it before the removal, not after. A login
/// that waits for a person is not waited for: the stored token goes at once,
/// and what the person logs in to after that is a new one.
pub async fn clear_tokens(
    names: &[String],
    store: &dyn TokenStore,
    locks_dir: &Path,
) -> Result<Vec<String>, TokenStoreError> {
    let mut removed = Vec::new();
    for name in names {
        // Where none can be made, no run can be getting a token.
        let _lock = lock_or_open_login(locks_dir, name).await.ok().flatten();
        store.remove(name).await?;
        progress!("# Cleared token: {name}");
        removed.push(name.clone());
    }
    Ok(removed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::profile_lock::ProfileLock;
    use crate::ports::session_cache::MockSessionCache;
    use crate::ports::token_store::MockTokenStore;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    fn profiles() -> Vec<Profile> {
        vec![
            Profile::new("one").with_mfa_serial_raw("arn:aws:iam::111111111111:mfa/user"),
            Profile::new("two").with_mfa_serial_raw("arn:aws:iam::111111111111:mfa/user"),
            Profile::new("three").with_mfa_serial_raw("arn:aws:iam::222222222222:mfa/user"),
            Profile::new("no-mfa"),
        ]
    }

    #[tokio::test]
    async fn clears_each_mfa_serial_once() {
        let mut cache = MockSessionCache::new();
        for account in ["111111111111", "222222222222"] {
            cache
                .expect_remove()
                .times(1)
                .withf(move |k| k.contains(account))
                .returning(|_| Ok(()));
        }
        let keys = clear_sessions(&profiles(), &cache).await.unwrap();
        assert_eq!(keys.len(), 2);
        assert!(keys[0].contains("111111111111") && keys[1].contains("222222222222"));
    }

    #[tokio::test]
    async fn failed_removal_is_reported() {
        let mut cache = MockSessionCache::new();
        cache
            .expect_remove()
            .returning(|_| Err(SessionCacheError(StoreError::Backend("locked".into()))));
        assert!(clear_sessions(&profiles()[..1], &cache).await.is_err());
    }

    #[tokio::test]
    async fn no_mfa_profiles_needs_no_keychain() {
        assert!(
            clear_sessions(&[Profile::new("no-mfa")], &MockSessionCache::new())
                .await
                .unwrap()
                .is_empty()
        );
    }

    /// `logout --all` must not name a `kind = "token"` source: nothing ever
    /// wrote a token store entry for it, so removing one would be a keychain
    /// call and a "Cleared token" line about a credential that is still
    /// exactly where it was.
    #[test]
    fn only_oauth_sources_have_a_token_to_remove() {
        let config = Config::parse(
            "[auth.github]\nkind = \"oauth\"\ngrant_type = \"client_credentials\"\n\
             token_url = \"https://as/token\"\nclient_id = \"id\"\n\
             [auth.example]\nkind = \"token\"\ntoken = \"op://Agent/Example/credential\"\n",
        )
        .unwrap();
        assert_eq!(stored_token_sources(&config), ["github"]);
    }

    #[tokio::test]
    async fn a_token_that_cannot_be_read_is_there_and_a_run_without_a_store_cannot_say() {
        let no_store = NotKept::NoUnlockedKeyring;
        for (error, found) in [
            (StoreError::Backend("locked".into()), Ok(true)),
            (StoreError::NotKept(no_store), Err(no_store)),
        ] {
            let mut store = MockTokenStore::new();
            store
                .expect_load()
                .return_once(move |_| Err(TokenStoreError(error)));
            assert_eq!(find_token("gone", &store).await, found);
        }
    }

    /// The refresh would store its new token after the removal.
    #[tokio::test]
    async fn a_token_goes_once_the_run_that_gets_one_has_ended() {
        let locks = tempfile::tempdir().unwrap();
        let refresh = ProfileLock::acquire(locks.path(), "github", || {}).unwrap();
        let removed = Arc::new(AtomicBool::new(false));
        let mut store = MockTokenStore::new();
        let flag = Arc::clone(&removed);
        store.expect_remove().times(1).returning(move |_| {
            flag.store(true, Ordering::SeqCst);
            Ok(())
        });
        let names = ["github".to_string()];
        let (cleared, ()) = tokio::join!(clear_tokens(&names, &store, locks.path()), async {
            assert!(!removed.load(Ordering::SeqCst), "beside the refresh");
            drop(refresh);
        });
        assert_eq!(cleared.unwrap(), ["github"]);
        assert!(removed.load(Ordering::SeqCst));
    }

    /// A person may take minutes for a login, and the token is of use until it
    /// is removed. The login can open while the removal waits for a refresh.
    #[tokio::test]
    async fn a_token_goes_at_once_beside_an_open_login() {
        let locks = tempfile::tempdir().unwrap();
        let acquire = |name| ProfileLock::acquire(locks.path(), name, || {}).unwrap();
        let _runs = [acquire("github"), acquire("slack")];
        let _login = ProfileLock::mark_login(locks.path(), "github").unwrap();
        let removed = Arc::new(Mutex::new(Vec::new()));
        let mut store = MockTokenStore::new();
        let names = Arc::clone(&removed);
        store.expect_remove().times(2).returning(move |name| {
            names.lock().unwrap().push(name.to_string());
            Ok(())
        });
        let names = ["github".to_string(), "slack".to_string()];
        let both = async {
            tokio::join!(clear_tokens(&names, &store, locks.path()), async {
                assert_eq!(*removed.lock().unwrap(), ["github"]);
                ProfileLock::mark_login(locks.path(), "slack").unwrap()
            })
        };
        let (cleared, _login) = tokio::time::timeout(Duration::from_secs(5), both)
            .await
            .expect("waits for the login");
        assert_eq!(cleared.unwrap(), names);
    }

    #[tokio::test]
    async fn tokens_are_removed_by_source_name() {
        let locks = tempfile::tempdir().unwrap();
        let mut store = MockTokenStore::new();
        store
            .expect_remove()
            .times(1)
            .withf(|name| name == "github")
            .returning(|_| Ok(()));
        let names = ["github".to_string()];
        let removed = clear_tokens(&names, &store, locks.path()).await.unwrap();
        assert_eq!(removed, ["github"]);
        let mut failing = MockTokenStore::new();
        failing
            .expect_remove()
            .returning(|_| Err(TokenStoreError(StoreError::Backend("locked".into()))));
        assert!(clear_tokens(&names, &failing, locks.path()).await.is_err());
    }
}
