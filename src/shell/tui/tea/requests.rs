//! What the home screen asks AWS for and what each answer does: a role for
//! the shell, which the screen waits for, or a console, which opens beside
//! the list. One request runs at a time, and `Esc` stops it. Pure.

use super::effects::{
    AssumeRoleEffect, ConsoleUrlEffect, CredentialsForConsole, CredentialsToWrite,
    NotificationEffect, TuiEffect, WriteCredentialsEffect,
};
use super::messages::{
    AssumeRoleError, AssumeRoleResult, BrowserOpenResult, ConsoleUrlResult, CredentialsInfo,
};
use super::palette_items::{PaletteTarget, Place};
use super::update::{
    ConsoleFallback, ErrorModel, Handoff, MfaInputModel, Screen, SuccessModel, TuiModel,
    UpdateResult,
};
use crate::domain::types::{ProfileAuth, Timestamp};
use crossterm::event::KeyCode;

/// Enter: the credentials are for the shell, and nothing else can be asked
/// for until they are there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Assuming {
    pub profile: String,
    pub started: Timestamp,
    /// As it was asked for: the palette asks for it without the mode.
    pub readonly: bool,
    /// The role is assumed and its console is being opened (auto-open). The
    /// shell gets these once that ends, so that `Esc` still means none.
    pub granted: Option<WriteCredentialsEffect>,
}

/// `o`: the credentials are for the browser alone. The list stays usable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Opening {
    pub profile: String,
    pub started: Timestamp,
    /// As it was asked for: the mode can be toggled meanwhile.
    pub readonly: bool,
}

/// What Enter or `o` asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoleRequest {
    pub profile: String,
    pub console_only: bool,
    pub readonly: bool,
}

/// Enter or `o` on the selected profile.
pub fn start_profile_action(mut model: TuiModel, console_only: bool) -> UpdateResult {
    if let Some(notice) = refuse_while_opening(&model) {
        model.notice = Some(notice);
        return UpdateResult::no_effect(model);
    }
    if console_only
        && model
            .selected_row()
            .is_some_and(|row| row.auth == ProfileAuth::IamUser)
    {
        model.notice = Some("Choose a profile with a role_arn".into());
        return UpdateResult::no_effect(model);
    }
    let readonly = model.mode.readonly;
    let Some(profile) = model.selected_profile().map(str::to_owned) else {
        return UpdateResult::no_effect(model);
    };
    let at = Place::Profile(profile.clone());
    model.remember(match (console_only, readonly) {
        (true, _) => PaletteTarget::press(at, KeyCode::Char('o')),
        (false, true) => PaletteTarget::assume_readonly(&profile),
        (false, false) => PaletteTarget::press(at, KeyCode::Enter),
    });
    request_role(model, profile, None, console_only, readonly)
}

/// `s`: the S3 explorer with the selected profile's role.
pub fn browse_s3(model: TuiModel) -> UpdateResult {
    let Some(profile) = model.selected_profile().map(str::to_owned) else {
        return UpdateResult::no_effect(model);
    };
    let s3 = PaletteTarget::press(Place::Profile(profile.clone()), KeyCode::Char('s'));
    let args = vec!["s3".into(), "--aws-profile".into(), profile];
    leave_to(model, s3, Handoff::Run(args))
}

/// Leave the screen for the command `action` runs; the home screen opens
/// again after.
pub fn leave_to(mut model: TuiModel, action: PaletteTarget, command: Handoff) -> UpdateResult {
    if let Some(notice) = refuse_while_opening(&model) {
        model.notice = Some(notice);
        return UpdateResult::no_effect(model);
    }
    model.remember(action);
    leave(model, command)
}

fn leave(mut model: TuiModel, command: Handoff) -> UpdateResult {
    model.handoff = Some(command);
    model.should_exit = true;
    UpdateResult::with_effect(model, TuiEffect::Exit)
}

/// Why nothing else starts while a console opens, or before what it ended in
/// was shown: another command would leave either without a screen.
pub fn refuse_while_opening(model: &TuiModel) -> Option<String> {
    if model.next_screen.is_some() {
        return Some("First what the console asks for or says".into());
    }
    let opening = model.opening.as_ref()?;
    Some(format!(
        "Esc first: the console for {} is opening",
        opening.profile
    ))
}

/// Ask for the role of `profile`, for the browser alone or for the shell.
pub fn request_role(
    mut model: TuiModel,
    profile: String,
    mfa_token: Option<String>,
    console_only: bool,
    readonly: bool,
) -> UpdateResult {
    let started = model.now;
    if console_only {
        model.screen = Screen::ProfileList;
        model.opening = Some(Opening {
            profile: profile.clone(),
            started,
            readonly,
        });
    } else {
        model.screen = Screen::Assuming(Assuming {
            profile: profile.clone(),
            started,
            readonly,
            granted: None,
        });
    }
    let effect = TuiEffect::AssumeRole(AssumeRoleEffect {
        profile_name: profile,
        mfa_token,
        readonly,
    });
    UpdateResult::with_effect(model, effect)
}

/// `Esc` on a running request: back on the list, with nothing of it left.
pub fn stop_request(mut model: TuiModel) -> UpdateResult {
    let stopped = match (&model.screen, model.opening.take()) {
        (Screen::Assuming(assuming), _) => {
            let notice = format!("Stopped: {} was not assumed", assuming.profile);
            model.screen = Screen::ProfileList;
            notice
        }
        (_, Some(opening)) => format!("Stopped opening the console for {}", opening.profile),
        (_, None) => return UpdateResult::no_effect(model),
    };
    model.notice = Some(stopped);
    UpdateResult::with_effect(model, TuiEffect::StopRequest)
}

fn asked_readonly(model: &TuiModel) -> bool {
    match (&model.opening, &model.screen) {
        (Some(opening), _) => opening.readonly,
        (None, Screen::Assuming(assuming)) => assuming.readonly,
        (None, _) => model.mode.readonly,
    }
}

/// STS answered.
pub fn update_assume_role_completed(mut model: TuiModel, result: AssumeRoleResult) -> UpdateResult {
    let console_only = model.opening.is_some();
    let readonly = asked_readonly(&model);
    match result.result {
        Ok(granted) if console_only => {
            // The list is on screen: read the rows again for the MFA session
            // this assume may have cached.
            let effects = vec![generate_console_url(&granted), TuiEffect::LoadProfiles];
            UpdateResult::with_effects(model, effects)
        }
        Ok(granted) => {
            let write = write_credentials(&granted, result.profile_name, readonly);
            match &mut model.screen {
                Screen::Assuming(assuming) if model.mode.console_launch => {
                    assuming.granted = Some(write);
                    UpdateResult::with_effect(model, generate_console_url(&granted))
                }
                _ => succeed(model, write),
            }
        }
        Err(AssumeRoleError::MfaRequired { serial, why }) => {
            model.opening = None;
            model.mfa_input = MfaInputModel {
                console_only,
                readonly,
                why,
                serial,
                profile: result.profile_name,
                value: String::new(),
            };
            model.next_screen = Some(Screen::MfaInput);
            UpdateResult::no_effect(model)
        }
        Err(AssumeRoleError::SignInNeeded { login }) => {
            model.opening = None;
            model.screen = Screen::ProfileList;
            let then = RoleRequest {
                profile: result.profile_name,
                console_only,
                readonly,
            };
            leave(model, Handoff::SignIn { login, then })
        }
        Err(AssumeRoleError::Failed { message }) => fail(model, message, None),
    }
}

/// The federation endpoint answered.
pub fn update_console_url_generated(model: TuiModel, result: ConsoleUrlResult) -> UpdateResult {
    match result.result {
        Ok(url) => UpdateResult::with_effect(model, TuiEffect::OpenBrowser { url }),
        Err(message) => fail(model, message, None),
    }
}

/// A browser that did not open leaves the person a command to run for the
/// URL.
pub fn update_browser_opened(mut model: TuiModel, result: BrowserOpenResult) -> UpdateResult {
    if let Err(error) = result.result {
        let fallback = ConsoleFallback {
            readonly: asked_readonly(&model),
            exported: model.opening.is_none(),
        };
        return fail(
            model,
            format!("Failed to open the browser: {error}"),
            Some(fallback),
        );
    }
    if let Some(opening) = model.opening.take() {
        model.notice = Some(format!("Opened console for {}", opening.profile));
        return UpdateResult::no_effect(model);
    }
    match granted(&mut model.screen) {
        Some(write) => succeed(model, write),
        None => UpdateResult::no_effect(model),
    }
}

fn succeed(mut model: TuiModel, write: WriteCredentialsEffect) -> UpdateResult {
    model.screen = Screen::Success(SuccessModel {
        profile: write.profile_name.clone(),
        access_key_id: write.credentials.access_key_id.clone(),
    });
    UpdateResult::with_effects(
        model,
        vec![
            TuiEffect::WriteCredentials(write),
            TuiEffect::ShowNotification(NotificationEffect {
                message: "Role assumed successfully".to_string(),
            }),
        ],
    )
}

/// A console that failed leaves the shell the role that was assumed for it.
fn fail(
    mut model: TuiModel,
    message: String,
    console_fallback: Option<ConsoleFallback>,
) -> UpdateResult {
    model.opening = None;
    let effects = granted(&mut model.screen)
        .map(TuiEffect::WriteCredentials)
        .into_iter()
        .collect();
    model.next_screen = Some(Screen::Error(ErrorModel {
        message,
        console_fallback,
    }));
    UpdateResult::with_effects(model, effects)
}

fn granted(screen: &mut Screen) -> Option<WriteCredentialsEffect> {
    match screen {
        Screen::Assuming(assuming) => assuming.granted.take(),
        _ => None,
    }
}

fn write_credentials(
    granted: &CredentialsInfo,
    profile_name: String,
    readonly: bool,
) -> WriteCredentialsEffect {
    let credentials = &granted.credentials;
    WriteCredentialsEffect {
        profile_name,
        credentials: CredentialsToWrite {
            access_key_id: credentials.access_key_id().to_string(),
            secret_access_key: credentials.secret_access_key().to_string(),
            session_token: credentials.session_token().map(str::to_string),
            region: granted.region.clone(),
            expiration: credentials.expiration(),
        },
        readonly,
    }
}

fn generate_console_url(granted: &CredentialsInfo) -> TuiEffect {
    let credentials = &granted.credentials;
    TuiEffect::GenerateConsoleUrl(ConsoleUrlEffect {
        credentials: CredentialsForConsole {
            access_key_id: credentials.access_key_id().to_string(),
            secret_access_key: credentials.secret_access_key().to_string(),
            session_token: credentials.session_token().map(str::to_string),
        },
    })
}

#[cfg(test)]
#[path = "requests_tests.rs"]
mod tests;
