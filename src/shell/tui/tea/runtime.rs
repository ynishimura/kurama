//! TEA Runtime - Effect execution and main loop
//!
//! The runtime is responsible for:
//! - Executing effects returned by the update function
//! - Converting external events (I/O) into messages
//! - Running the main application loop

use super::aws_connector::{AwsConnector, Ran, reason};
use super::connect_aws::{ConnectAwsAnswer, Step};
use super::effects::{
    AssumeRoleEffect, ConsoleUrlEffect, LogEffect, NotificationEffect, TuiEffect,
    WriteCredentialsEffect,
};
use super::messages::{
    AssumeRoleError, AssumeRoleResult, CodeAsked, ConsoleUrlResult, CredentialsInfo, TuiMessage,
};
use super::palette_loader::read_palette_files;
use super::provider_writer::{CheckedSections, Machine, plan_provider};
use super::requests::{RoleRequest, request_role};
use super::row_loader::load_rows;
use super::update::{ErrorModel, Handoff, Screen, TuiModel, tea_update};
use crate::adapters::aws::federation::FederationService;
use crate::adapters::browser::open_url;
use crate::adapters::config::Config;
use crate::adapters::env_script::output_shell_script;
use crate::adapters::error::CoreError;
use crate::adapters::pasted_keys;
use crate::adapters::profile::{find_profile, load_profiles};
use crate::domain::functions::error_mapping::StsErrorKind;
use crate::domain::functions::export::generate_export_script;
use crate::domain::functions::profile_status::ProfileStatus;
use crate::domain::types::{Remedy, Secret};
use crate::domain::{Credentials, Profile};
use crate::ports::{PastedKeyError, StoreError, StsError};
use crate::shell::executor::{ExecutorError, assume_role_for_profile};
use crate::shell::runtime::Runtime;
use crate::shell::tui::event::{Event, EventHandler};
use crate::shell::tui::failure::describe;
use crate::shell::tui::request_thread::RequestThread;
use crate::shell::tui::session::TuiApplication;
use crate::shell::tui::terminal::Terminal;
use std::sync::mpsc;

/// TEA Runtime for executing the TUI application
pub struct TeaRuntime {
    /// Current model state
    model: TuiModel,
    /// Configuration used to create a profile-specific Runtime on demand.
    config: Config,
    /// The profiles as they could last be read.
    profiles: Vec<ProfileStatus>,
    /// The sections the dialog that connects a provider shows, until they are
    /// written or planned again.
    previewed: Option<CheckedSections>,
    aws: AwsConnector,
    /// Credential output is held until the alternate screen is restored.
    pending_output: Option<String>,
    /// The request the model waits for.
    request: Option<RequestThread<TuiMessage>>,
    /// Wakes the event loop when `request` has its answer.
    waker: mpsc::Sender<Event>,
    /// What to ask for once the screen is open again.
    resumed: Option<RoleRequest>,
}

impl TeaRuntime {
    /// Create a TUI runtime that builds the AWS Runtime for each selected
    /// profile. This preserves source-profile-specific credential providers.
    pub fn with_config(config: Config) -> Self {
        Self {
            model: TuiModel::new(false, false),
            config,
            profiles: Vec::new(),
            previewed: None,
            aws: AwsConnector::default(),
            pending_output: None,
            request: None,
            // Replaced by the event loop's own once that runs.
            waker: mpsc::channel().0,
            resumed: None,
        }
    }

    /// The configuration as it is now: with the providers connected here.
    pub fn config(&self) -> &Config {
        &self.config
    }

    /// What to run before the screen opens again; the screen is then the one
    /// that was left: its tab, selected row, search and modes.
    pub fn take_handoff(&mut self) -> Option<Handoff> {
        let handoff = self.model.handoff.take()?;
        self.model.should_exit = false;
        // The command may add what the palette lists: a sent request, or a
        // description it fetched.
        self.model.palette_files = None;
        Some(handoff)
    }

    /// Ask for `request` once the screen is open: a handoff signed in for it.
    pub fn resume(&mut self, request: Option<RoleRequest>) {
        self.resumed = request;
    }

    /// Open the screen on `error`: what a handoff failed with. A dialog that
    /// was left for it asks again.
    pub fn show_failure(&mut self, error: &anyhow::Error) {
        if let Screen::ConnectAws(dialog) = &mut self.model.screen {
            // The person did sign in: another answer would not help.
            if let Some(StsError::LoginNotKept(_)) = error.downcast_ref() {
                dialog.step = Step::Failed(reason(error));
            } else {
                dialog.refuse_sign_in(Some(reason(error)));
            }
            return;
        }
        self.model.screen = Screen::Error(ErrorModel {
            message: describe(error),
            console_fallback: None,
        });
    }

    /// Open the list again after Ctrl-C ended a handoff, whatever was to be
    /// said once it is done.
    pub fn show_stopped(&mut self) {
        if let Screen::ConnectAws(dialog) = &mut self.model.screen {
            return dialog.refuse_sign_in(None);
        }
        self.model.screen = Screen::Home;
        self.model.notice = Some("Stopped with Ctrl-C".into());
    }

    /// Check if the application should exit
    pub fn should_exit(&self) -> bool {
        self.model.should_exit
    }

    /// Start the TEA application by reading its rows.
    pub async fn start(&mut self) -> Result<(), CoreError> {
        self.dispatch(TuiMessage::Tick(crate::adapters::clock::now()))
            .await?;
        self.execute_effect(TuiEffect::LoadRows).await?;
        if let Screen::ConnectAws(dialog) = &self.model.screen
            && dialog.step == Step::SigningIn
        {
            let signed_in = TuiMessage::ConnectAws(ConnectAwsAnswer::SignedIn);
            return self.dispatch(signed_in).await;
        }
        let Some(request) = self.resumed.take() else {
            return Ok(());
        };
        let RoleRequest {
            profile,
            console_only,
            readonly,
        } = request;
        let asked = request_role(self.model.clone(), profile, None, console_only, readonly);
        self.model = asked.model;
        self.execute_effects(asked.effects).await
    }

    /// Write credential output after the terminal has been restored.
    pub fn flush_output(&mut self) -> Result<(), CoreError> {
        let Some(output) = self.pending_output.take() else {
            return Ok(());
        };
        output_shell_script(&output)
            .map_err(|error| CoreError::Other(format!("Failed to output credentials: {error}")))
    }

    /// Dispatch a message and execute resulting effects
    pub async fn dispatch(&mut self, msg: TuiMessage) -> Result<(), CoreError> {
        let effects = self.update(msg);
        self.execute_effects(effects).await
    }

    /// Apply the pure update and return the effects it planned.
    fn update(&mut self, msg: TuiMessage) -> Vec<TuiEffect> {
        let result = tea_update(self.model.clone(), msg);
        self.model = result.model;
        result.effects
    }

    async fn execute_effects(&mut self, effects: Vec<TuiEffect>) -> Result<(), CoreError> {
        for effect in effects {
            self.execute_effect(effect).await?;
        }
        Ok(())
    }

    fn start_request(&mut self, request: impl Future<Output = TuiMessage> + Send + 'static) {
        self.request = Some(RequestThread::start(request, self.waker.clone()));
    }

    /// Apply the answer of the running request. Only the request's own event
    /// leads here: whatever was queued before it, an `Esc` too, comes first.
    async fn apply_answer(&mut self) -> Result<(), CoreError> {
        if let Some(answer) = self.request.as_mut().and_then(RequestThread::answer) {
            self.request = None;
            self.dispatch(answer).await?;
        }
        Ok(())
    }

    /// Execute a single effect
    async fn execute_effect(&mut self, effect: TuiEffect) -> Result<(), CoreError> {
        match effect {
            TuiEffect::LoadRows => {
                let now = crate::adapters::clock::now();
                let loaded = load_rows(&self.config, &mut self.profiles, now).await;
                Box::pin(self.dispatch(TuiMessage::RowsLoaded(loaded))).await
            }

            TuiEffect::AssumeRole(effect) => {
                let config = self.config.clone();
                self.start_request(async move {
                    TuiMessage::AssumeRoleCompleted(AssumeRoleResult {
                        profile_name: effect.profile_name.clone(),
                        result: assume_role(config, effect).await,
                    })
                });
                Ok(())
            }

            TuiEffect::GenerateConsoleUrl(effect) => {
                self.start_request(async move {
                    TuiMessage::ConsoleUrlGenerated(ConsoleUrlResult {
                        result: generate_console_url(effect).await,
                    })
                });
                Ok(())
            }

            TuiEffect::StopRequest => {
                self.request = None;
                Ok(())
            }

            TuiEffect::OpenBrowser { url } => {
                // The URL signs its holder in: it is the browser's, and a
                // browser that did not open leaves a command on the error
                // screen, not the URL in the terminal's scrollback.
                self.start_request(async move {
                    let result = open_url(&url).map_err(|error| error.to_string());
                    if result.is_ok() {
                        tracing::info!("AWS console opened in browser");
                    }
                    TuiMessage::BrowserOpened(super::messages::BrowserOpenResult { result })
                });
                Ok(())
            }

            TuiEffect::ReadPaletteFiles => {
                let files = read_palette_files(&self.config);
                Box::pin(self.dispatch(TuiMessage::PaletteFilesRead(files))).await
            }

            TuiEffect::PlanProvider { preset, request } => {
                let profile = self.model.list.nearest_profile();
                let machine = Machine {
                    config: &self.config,
                    aws_profile: profile.map(|row| row.id.name.as_str()),
                    // Only a person has this screen.
                    keeps_keys_in: pasted_keys::find_store(preset.auth.name).ok(),
                    has_key: |name| match pasted_keys::look_up(name) {
                        // macOS asks when it is replaced.
                        Err(PastedKeyError::Unreadable {
                            why: StoreError::Denied(_),
                            ..
                        }) => Ok(true),
                        found => found,
                    },
                };
                let (planned, previewed) = plan_provider(preset, &request, &machine).await;
                self.previewed = previewed;
                Box::pin(self.dispatch(TuiMessage::ProviderPlanned(planned))).await
            }

            TuiEffect::TryKey => {
                let trial = self
                    .previewed
                    .as_ref()
                    .and_then(|checked| checked.trial.clone());
                if let (Some(trial), Some(key)) = (trial, self.pasted_key()) {
                    self.start_request(async move {
                        let tried = trial.run(key).await;
                        TuiMessage::KeyTried(tried.map_err(|error| describe(&error)))
                    });
                }
                Ok(())
            }

            TuiEffect::SaveProvider => {
                let Some(sections) = self.previewed.take() else {
                    return Ok(());
                };
                let first_step = sections.first_step;
                let saved = match sections.save(self.pasted_key()).await {
                    Ok(config) => {
                        self.config = config;
                        Box::pin(self.execute_effect(TuiEffect::LoadRows)).await?;
                        Ok(first_step)
                    }
                    Err(error) => Err(describe(&error)),
                };
                Box::pin(self.dispatch(TuiMessage::ProviderSaved(saved))).await
            }

            TuiEffect::ConnectAws(effect) => match self.aws.run(effect, &self.config) {
                Ran::Answered(answer) => {
                    if matches!(answer, ConnectAwsAnswer::Saved(Ok(()))) {
                        Box::pin(self.execute_effect(TuiEffect::LoadRows)).await?;
                    }
                    Box::pin(self.dispatch(TuiMessage::ConnectAws(answer))).await
                }
                Ran::Asking(asking) => {
                    self.start_request(async { TuiMessage::ConnectAws(asking.await) });
                    Ok(())
                }
            },

            TuiEffect::WriteCredentials(effect) => {
                self.pending_output = Some(self.credential_output(effect));
                Ok(())
            }

            TuiEffect::ShowNotification(effect) => {
                self.show_notification(effect);
                Ok(())
            }

            TuiEffect::Log(effect) => {
                self.log(effect);
                Ok(())
            }

            TuiEffect::Exit => {
                // Exit is handled by the main loop checking should_exit
                Ok(())
            }
        }
    }

    /// The key in the open dialog.
    fn pasted_key(&self) -> Option<Secret> {
        match &self.model.screen {
            Screen::AddProvider(dialog) => dialog.pasted_key(),
            _ => None,
        }
    }

    fn credential_output(&self, effect: WriteCredentialsEffect) -> String {
        let credentials_to_write = &effect.credentials;
        let credentials = Credentials::new(
            credentials_to_write.access_key_id.clone(),
            credentials_to_write.secret_access_key.clone(),
            credentials_to_write.session_token.clone(),
            credentials_to_write.expiration,
        );
        let profile = match credentials_to_write.region.clone() {
            Some(region) => Profile::new(effect.profile_name.clone()).with_region_raw(region),
            None => Profile::new(effect.profile_name.clone()),
        };

        generate_export_script(&credentials, &profile, effect.readonly)
    }

    /// Show a notification
    fn show_notification(&self, effect: NotificationEffect) {
        tracing::info!("{}", effect.message);
    }

    /// Log a message
    fn log(&self, effect: LogEffect) {
        tracing::debug!("{}", effect.message);
    }
}

#[async_trait::async_trait]
impl TuiApplication for TeaRuntime {
    fn should_exit(&self) -> bool {
        self.should_exit()
    }

    fn types_pastes(&self) -> bool {
        self.model.takes_text()
    }

    fn draw(&self, terminal: &mut Terminal) -> Result<(), CoreError> {
        terminal.draw(|frame| super::view::render(frame, &self.model))
    }

    async fn initialize(
        &mut self,
        _terminal: &mut Terminal,
        events: &mut EventHandler,
    ) -> Result<(), CoreError> {
        self.waker = events.waker();
        self.start().await
    }

    async fn handle_event(
        &mut self,
        event: Event,
        terminal: &mut Terminal,
        _events: &mut EventHandler,
    ) -> Result<(), CoreError> {
        let message = match event {
            Event::Key(key) => TuiMessage::Key(key),
            Event::Mouse(mouse) => match terminal.target_of(mouse) {
                Some(target) => TuiMessage::Clicked(target),
                None => return Ok(()),
            },
            Event::Paste(_) => return Ok(()),
            Event::Resize => TuiMessage::Resize,
            Event::Tick => TuiMessage::Tick(crate::adapters::clock::now()),
            Event::Answered => {
                self.apply_answer().await?;
                return self.draw(terminal);
            }
        };
        let effects = self.update(message);
        // Show the new state before its effects run: reading the rows again
        // takes a moment.
        self.draw(terminal)?;
        self.execute_effects(effects).await?;
        self.draw(terminal)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::tui::testing::fixtures::loaded;
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

    /// The answer and `Esc` arrive together: nothing of it is applied.
    #[tokio::test(flavor = "multi_thread")]
    async fn esc_wins_over_an_answer_that_is_already_here() {
        let mut runtime = TeaRuntime::with_config(Config::default());
        let (waker, woken) = mpsc::channel();
        runtime.waker = waker;
        runtime.model.opening = Some(super::super::requests::Opening {
            profile: "dev".into(),
            started: runtime.model.now,
            readonly: false,
        });
        runtime.start_request(async {
            TuiMessage::BrowserOpened(super::super::messages::BrowserOpenResult {
                result: Err("no browser".into()),
            })
        });
        woken.recv().unwrap();

        // A tick that was queued before the key applies nothing.
        let tick = TuiMessage::Tick(runtime.model.now);
        runtime.dispatch(tick).await.unwrap();
        assert!(runtime.request.is_some() && runtime.model.opening.is_some());
        let esc = KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE);
        let effects = runtime.update(TuiMessage::Key(esc));
        runtime.execute_effects(effects).await.unwrap();
        // The answer's own event is still in the queue.
        runtime.apply_answer().await.unwrap();
        assert_eq!(runtime.model.screen, Screen::Home);
        assert_eq!(
            runtime.model.notice.as_deref(),
            Some("Stopped opening the console for dev")
        );
        assert!(runtime.request.is_none());
    }

    fn write_effect() -> WriteCredentialsEffect {
        WriteCredentialsEffect {
            profile_name: "prod".into(),
            credentials: super::super::effects::CredentialsToWrite {
                access_key_id: "ASIA123".into(),
                secret_access_key: "secret".into(),
                session_token: Some("token".into()),
                region: Some("ap-northeast-1".into()),
                expiration: None,
            },
            readonly: true,
        }
    }

    fn key(code: crossterm::event::KeyCode) -> crossterm::event::KeyEvent {
        use crossterm::event::{KeyEvent, KeyEventKind, KeyEventState, KeyModifiers};
        KeyEvent {
            code,
            modifiers: KeyModifiers::NONE,
            kind: KeyEventKind::Press,
            state: KeyEventState::NONE,
        }
    }

    #[test]
    fn test_runtime_creation() {
        let runtime = TeaRuntime::with_config(Config::default());
        assert!(!runtime.should_exit());
        assert!(!runtime.model.mode.readonly);
    }

    #[tokio::test]
    async fn test_dispatch_quit() {
        let mut runtime = TeaRuntime::with_config(Config::default());
        let quit = key(crossterm::event::KeyCode::Char('q'));
        runtime.dispatch(TuiMessage::Key(quit)).await.unwrap();
        assert!(runtime.should_exit());
    }

    #[tokio::test]
    async fn test_dispatch_key_toggle_readonly() {
        let mut runtime = TeaRuntime::with_config(Config::default());
        runtime.model = loaded();
        assert!(!runtime.model.mode.readonly);

        let toggle = key(crossterm::event::KeyCode::Char('r'));
        runtime.dispatch(TuiMessage::Key(toggle)).await.unwrap();
        assert!(runtime.model.mode.readonly);
    }

    #[test]
    fn credential_output_matches_cli_shell_contract() {
        let runtime = TeaRuntime::with_config(Config::default());
        let output = runtime.credential_output(write_effect());

        assert!(output.contains("export AWS_ACCESS_KEY_ID='ASIA123'"));
        assert!(output.contains("export AWS_SECRET_ACCESS_KEY='secret'"));
        assert!(output.contains("export AWS_REGION='ap-northeast-1'"));
        assert!(output.contains("export AWS_READONLY_SESSION='true'"));
    }

    #[tokio::test]
    async fn a_handoff_keeps_the_modes_and_reads_the_palette_again() {
        let mut runtime = TeaRuntime::with_config(Config::default());
        runtime.model = loaded();
        runtime
            .dispatch(TuiMessage::Key(key(crossterm::event::KeyCode::Char('r'))))
            .await
            .unwrap();
        runtime.model.palette_files = Some(Default::default());
        runtime.model.handoff = Some(Handoff::Run(vec![vec!["login".into()]]));
        runtime.model.should_exit = true;

        assert!(runtime.take_handoff().is_some());
        assert!(!runtime.should_exit());
        assert!(runtime.model.mode.readonly);
        assert!(runtime.model.palette_files.is_none());
    }
}

async fn generate_console_url(effect: ConsoleUrlEffect) -> Result<String, String> {
    let session_token = effect
        .credentials
        .session_token
        .as_deref()
        .ok_or_else(|| "Session token is required for console access".to_string())?;
    FederationService::new()
        .console_url(
            &effect.credentials.access_key_id,
            &effect.credentials.secret_access_key,
            session_token,
            effect.region.as_deref(),
        )
        .await
        .map_err(|error| describe(&error.into()))
}

/// Assume role for a profile
async fn assume_role(
    config: Config,
    effect: AssumeRoleEffect,
) -> Result<CredentialsInfo, AssumeRoleError> {
    tracing::debug!(
        "Assuming role for profile: {}, mfa: {:?}, readonly: {}",
        effect.profile_name,
        effect.mfa_token.is_some(),
        effect.readonly
    );

    // Load profiles before creating a Runtime so the selected profile can
    // provide the correct source credentials to STS.
    let profiles = load_profiles().map_err(|error| AssumeRoleError::Failed {
        message: describe(&error.context("Failed to load profiles")),
    })?;

    let profile =
        find_profile(&profiles, &effect.profile_name).ok_or_else(|| AssumeRoleError::Failed {
            message: format!("Profile '{}' not found", effect.profile_name),
        })?;

    let runtime = Runtime::from_config(config, &profile).await;
    assume_role_with_profile(&runtime, profile, effect).await
}

async fn assume_role_with_profile(
    runtime: &Runtime,
    profile: crate::domain::Profile,
    effect: AssumeRoleEffect,
) -> Result<CredentialsInfo, AssumeRoleError> {
    let region = profile.region_raw().map(str::to_string);

    match assume_role_for_profile(runtime, profile, effect.readonly, effect.mfa_token.clone()).await
    {
        Ok(output) => {
            let credentials = output.credentials;
            tracing::info!(
                "Successfully assumed role for profile: {}",
                effect.profile_name
            );
            Ok(CredentialsInfo {
                credentials,
                region,
            })
        }
        Err(ExecutorError::MfaRequired { serial, .. }) => {
            let why = match effect.mfa_token {
                Some(_) => CodeAsked::CodeRejected,
                None => CodeAsked::NoSession,
            };
            Err(ask_for_code(runtime, serial, why).await)
        }
        Err(ExecutorError::StsFailed {
            kind:
                StsErrorKind::KeysLacking {
                    remedy:
                        Some(Remedy::SignIn {
                            profile: source,
                            option: None,
                        }),
                },
            ..
        }) => Err(AssumeRoleError::SignInNeeded { source }),
        Err(ExecutorError::SessionDenied { serial, .. }) => {
            Err(ask_for_code(runtime, serial, CodeAsked::RoleDenied).await)
        }
        Err(error) => Err(failed(error)),
    }
}

/// The dialog asks for a code only when a request with it can be signed.
async fn ask_for_code(runtime: &Runtime, serial: String, why: CodeAsked) -> AssumeRoleError {
    match runtime.sts.read_signing_keys().await {
        Ok(_) => AssumeRoleError::MfaRequired { serial, why },
        Err(error) => failed(error.into()),
    }
}

fn failed(error: ExecutorError) -> AssumeRoleError {
    tracing::warn!("Failed to assume role: {error}");
    AssumeRoleError::Failed {
        message: describe(&error.into()),
    }
}

#[cfg(test)]
#[path = "runtime_session_tests.rs"]
mod session_tests;
