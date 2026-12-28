//! A login of IAM Identity Center that a run can use: the valid one that is there, that one renewed, or a new one, for which a person signs in. `kurama login` and every run that needs the keys of an SSO profile come here, and `kurama logout` to end one.

use std::time::Duration;

use crate::adapters::aws::sso_accounts::SsoAccounts;
use crate::adapters::aws::sso_cache::{
    LoginFile, portal_of, read_login_file, read_sso_login, remove_login_file, write_login_file,
};
use crate::adapters::aws::sso_oidc::{DevicePoll, REDIRECT_PATH, SsoOidc};
use crate::adapters::browser::open_url;
use crate::adapters::clock;
use crate::adapters::config::constants::oauth::AUTHORIZATION_TIMEOUT_SECS;
use crate::adapters::oauth::CallbackListener;
use crate::adapters::profile_lock::ProfileLock;
use crate::adapters::utils::path::get_locks_dir;
use crate::console::progress;
use crate::domain::functions::oauth::parse_callback_query;
use crate::domain::types::{KeysLack, SsoLogin, SsoPortal, Timestamp};
use crate::ports::StsError;
use crate::shell::api_runtime::random_value;
use crate::shell::tui::terminal::can_ask_a_person;

/// What `kurama login` was asked for. A run asks for neither.
#[derive(Clone, Copy, Default)]
pub struct LoginOptions {
    /// A new login, even where the one that is there is valid.
    pub force: bool,
    /// Show a page and a code for another machine, and open nothing here.
    pub no_browser: bool,
}

impl LoginOptions {
    fn keeps(self, login: SsoLogin) -> Option<Timestamp> {
        match login {
            SsoLogin::Valid { expires_at } if !self.force => Some(expires_at),
            _ => None,
        }
    }
}

/// Until when the login of `portal` is valid, which gives the SSO profile
/// `profile` its keys, or the ones of a person who has none yet.
pub async fn ensure_sso_login(
    profile: Option<&str>,
    portal: &SsoPortal,
    options: LoginOptions,
) -> Result<Timestamp, StsError> {
    let read = || read_sso_login(portal, clock::now());
    let login = read();
    if let Some(until) = options.keeps(login) {
        return Ok(until);
    }
    let oidc = SsoOidc::new(profile, portal).await;
    if !options.force && login == (SsoLogin::Expired { renewable: true }) {
        // Runs that start together renew once.
        let _lock = lock_login(portal, "", || {}).await;
        if let Some(until) = options.keeps(read()) {
            return Ok(until);
        }
        if let Some(ended) = read_login_file(portal)
            && let Some(renewed) = oidc.renew(ended).await?
        {
            return keep(portal, renewed);
        }
        // The AWS CLI does not take the lock: what it renewed meanwhile is why
        // this renewal was refused.
        if let Some(until) = options.keeps(read()) {
            return Ok(until);
        }
    }
    if !can_ask_a_person() {
        let by = whom(" for profile ", profile);
        return Err(match profile {
            Some(profile) if !options.force => {
                StsError::KeysLacking(KeysLack::of_unusable_login(profile, login))
            }
            _ => {
                let reason = format!("a new login{by} takes a person at a terminal");
                lacking(profile, Some("--force"), reason)
            }
        });
    }
    // They open one page too. This lock is one of its own, as a person can take
    // minutes: a run that has nobody to ask never waits for it.
    let waiting = format!(
        "# Waiting for the run of kurama that is signing in{}",
        whom(" profile ", profile)
    );
    let _lock = lock_login(portal, " sign-in", move || progress!("{waiting}")).await;
    if let Some(until) = options.keeps(read()) {
        return Ok(until);
    }
    let file = if portal.session.is_some() && !options.no_browser {
        approve_in_the_browser(&oidc, profile).await?
    } else {
        approve_with_a_code(&oidc, profile, options).await?
    };
    keep(portal, file)
}

/// ` for profile dev`, or nothing.
fn whom(lead: &str, profile: Option<&str>) -> String {
    profile
        .map(|profile| format!("{lead}{profile}"))
        .unwrap_or_default()
}

/// Why there is no login; the command that gives one takes a profile.
fn lacking(profile: Option<&str>, option: Option<&'static str>, reason: String) -> StsError {
    StsError::KeysLacking(match profile {
        Some(profile) => KeysLack::of_login(profile, option, reason),
        None => KeysLack {
            reason,
            remedy: None,
        },
    })
}

fn keep(portal: &SsoPortal, file: LoginFile) -> Result<Timestamp, StsError> {
    write_login_file(portal, &file).map_err(|error| StsError::LoginNotKept(error.into()))?;
    match read_sso_login(portal, clock::now()) {
        SsoLogin::Valid { expires_at } => Ok(expires_at),
        _ => Err(StsError::SignInFailed(
            "IAM Identity Center gave a login that has ended already".into(),
        )),
    }
}

/// A login that is gone from this machine.
pub struct EndedLogin {
    /// Why the session behind it may go on.
    pub untold: Option<StsError>,
}

/// End the login of `portal`, which gives the SSO profile `profile` its keys;
/// `None` where there was none. The file goes whatever IAM Identity Center says.
pub async fn end_sso_login(
    profile: &str,
    portal: &SsoPortal,
) -> Result<Option<EndedLogin>, StsError> {
    // A run that is renewing the login writes it before the removal, not after.
    let _lock = lock_login(portal, "", || {}).await;
    let ended = match read_login_file(portal) {
        Some(login) => end_session(profile, portal, login).await,
        None => Err(StsError::SignInFailed("the login cannot be read".into())),
    };
    let was_there =
        remove_login_file(portal).map_err(|error| StsError::LoginNotRemoved(error.into()))?;
    Ok(was_there.then(|| EndedLogin {
        untold: ended.err(),
    }))
}

/// A token that has ended says nothing about the session behind it, which gives
/// the AWS tools new ones: it takes such a token to end it.
async fn end_session(
    profile: &str,
    portal: &SsoPortal,
    mut login: LoginFile,
) -> Result<(), StsError> {
    let is_renewable =
        read_sso_login(portal, clock::now()) == (SsoLogin::Expired { renewable: true });
    let portal = portal_of(&login, portal);
    if is_renewable {
        let oidc = SsoOidc::new(Some(profile), &portal).await;
        match oidc.renew(login).await? {
            Some(renewed) => login = renewed,
            None => return Ok(()),
        }
    }
    let session = SsoAccounts::with_token(Some(profile), &portal, login.access_token).await;
    session.log_out().await
}

/// `None` where no lock can be made: it only saves work, so the run goes on.
async fn lock_login(
    portal: &SsoPortal,
    step: &str,
    on_wait: impl FnOnce() + Send + 'static,
) -> Option<ProfileLock> {
    let directory = get_locks_dir().ok()?;
    let name = format!("sso {}{step}", portal.login_name());
    let locked = move || ProfileLock::acquire(&directory, &name, on_wait);
    tokio::task::spawn_blocking(locked).await.ok()?.ok()
}

/// A person can take minutes, or have thought better of it.
const WAITING: &str = "# Waiting for the approval; Ctrl-C to give up";

/// The page leads back to this machine with a code.
async fn approve_in_the_browser(
    oidc: &SsoOidc,
    profile: Option<&str>,
) -> Result<LoginFile, StsError> {
    let stopped = |option, reason| lacking(profile, option, reason);
    let elsewhere = Some("--no-browser");
    let listener = CallbackListener::bind(None, REDIRECT_PATH)
        .await
        .map_err(|error| {
            let reason = format!("no redirect can reach this machine: {error}");
            stopped(elsewhere, reason)
        })?;
    let redirect_uri = listener.redirect_uri();
    let registration = oidc.register_for_redirect().await?;
    let (state, verifier) = (random_value(), random_value());
    let url = oidc
        .authorization_url(&registration, &redirect_uri, &state, &verifier)
        .await?;
    announce_page(profile, "", &url);
    match open_page(profile, &url) {
        // Nobody can run `kurama login <PROFILE> --no-browser` yet.
        Err(_) if profile.is_none() => {
            progress!("# The browser did not open; another device can sign in:");
            let options = LoginOptions {
                no_browser: true,
                ..LoginOptions::default()
            };
            return approve_with_a_code(oidc, profile, options).await;
        }
        opened => opened?,
    }
    progress!("{WAITING}");
    let query = listener
        .wait(Duration::from_secs(AUTHORIZATION_TIMEOUT_SECS))
        .await
        .map_err(|error| stopped(None, error))?;
    let code = parse_callback_query(&query, &state).map_err(|error| {
        let reason = format!("the browser did not sign in to IAM Identity Center: {error}");
        stopped(None, reason)
    })?;
    oidc.redeem(&registration, &code, &redirect_uri, &verifier)
        .await
}

/// The page takes a code, on this machine or another. IAM Identity Center says
/// when the code has ended.
async fn approve_with_a_code(
    oidc: &SsoOidc,
    profile: Option<&str>,
    options: LoginOptions,
) -> Result<LoginFile, StsError> {
    let elsewhere = options.no_browser.then_some("--no-browser");
    let registration = oidc.register_for_device().await?;
    let device = oidc.start_device(&registration).await?;
    let code = &device.user_code;
    if options.no_browser {
        progress!("# Open {} and enter the code {code}", device.page);
    } else {
        let shown = format!(", and check that it shows the code {code}");
        announce_page(profile, &shown, &device.filled_page);
        open_page(profile, &device.filled_page)?;
    }
    progress!("{WAITING}");
    let mut interval = Duration::from_secs(device.interval);
    loop {
        tokio::time::sleep(interval).await;
        match oidc.poll_device(&registration, &device).await? {
            DevicePoll::Approved(file) => return Ok(file),
            DevicePoll::Pending => {}
            DevicePoll::SlowDown => interval += Duration::from_secs(5),
            DevicePoll::Ended(reason) => {
                let reason = format!("the sign-in to IAM Identity Center {reason}");
                return Err(lacking(profile, elsewhere, reason));
            }
        }
    }
}

fn announce_page(profile: Option<&str>, instruction: &str, url: &str) {
    let by = whom(" for profile ", profile);
    progress!(
        "# Opening the browser to sign in to IAM Identity Center{by}{instruction}; if nothing opens, visit:"
    );
    progress!("# {url}");
}

fn open_page(profile: Option<&str>, url: &str) -> Result<(), StsError> {
    open_url(url).map_err(|error| {
        let reason = format!("the browser did not open: {error}");
        lacking(profile, Some("--no-browser"), reason)
    })
}
