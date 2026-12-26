//! `kurama env`, `kurama exec` and `kurama console`: turn a credential
//! source into credentials, then export them, run a command with them, or
//! open the console.
//!
//! ## AWS profiles (Effects as Data)
//!
//! ```text
//! plan_profile_command(config) -> Vec<ProfileEffect>          (pure)
//!   [LoadProfiles, SelectProfile, AssumeRole,
//!    OutputCredentials + PrintSuccess | ExecCommand | OpenAwsConsole]
//! execute_profile_effects(effects, runtime)                   (I/O)
//! ```
//!
//! ## `[auth.*]` sources
//!
//! `env` exports the credential into the source's `env_var` -- or, for a
//! `kind = "secrets"` source, each secret into its own variable -- with the
//! source name in `KURAMA_AUTH` and the variable names in `KURAMA_AUTH_VAR`;
//! `exec` puts them in the command's environment, after every value was
//! read. `console`, `--readonly`, `--full-access` and `--json` do not apply to
//! any kind: `token --json` is the one way a source's credential reaches stdout
//! as a document, and a `secrets` source's values are for `exec`.

use super::source::{ensure_source_credential, resolve_source_secrets};
use super::unset::exported_token_vars;
use crate::adapters::config::Config;
use crate::adapters::env_script::output_shell_script;
use crate::adapters::program_path::find_program;
use crate::console::progress;
use crate::domain::OutputFormat;
use crate::domain::Profile;
use crate::domain::functions::approval_question::{ProfileUse, ask_for_profile};
use crate::domain::functions::export::{
    auth_env_vars, generate_auth_export_script, inherit_token_vars, token_env_vars,
    token_managed_vars,
};
use crate::domain::types::ProfileAuth;
use crate::domain::types::{AuthKind, AuthSource};
use crate::shell::agent_policy::{
    AgentPolicyDenied, AskPerson, ConsoleUrlDenied, check_printing, is_agent_run,
};
use crate::shell::api_runtime::ApiRuntimeOptions;
use crate::shell::cli::effects::{ConsoleHandoff, ProfileEffect};
use crate::shell::cli::executor::{CliExecutorError, exec_command, execute_profile_effects};
use crate::shell::runtime::Runtime;
use anyhow::Result;

/// What to do with the credentials.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProfileAction {
    /// `env`: the export script or JSON
    Export(OutputFormat),
    /// `exec`: replace kurama with the command, credentials in its environment
    Exec {
        command: Vec<String>,
        /// `--env-var`: the variable that holds a source's one credential,
        /// instead of its `env_var`.
        env_var: Option<String>,
    },
    /// `console`: sign in to the AWS console, the URL to the browser or stdout
    OpenConsole(ConsoleHandoff),
}

impl ProfileAction {
    /// The subcommand name, for the log: an `exec` command line can carry a
    /// secret, so the log names the action and never its arguments.
    fn name(&self) -> &'static str {
        match self {
            Self::Export(_) => "env",
            Self::Exec { .. } => "exec",
            Self::OpenConsole(_) => "console",
        }
    }

    /// `--env-var`, of `exec` alone.
    fn env_var(&self) -> Option<&str> {
        match self {
            Self::Exec { env_var, .. } => env_var.as_deref(),
            Self::Export(_) | Self::OpenConsole(_) => None,
        }
    }
}

/// Which permissions of a role the credentials carry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    /// All of them, or in an agent's run what `[agent] exec_readonly` leaves.
    Configured,
    /// `--readonly`: ReadOnlyAccess is attached (AWS only).
    ReadOnly,
    /// `--full-access` of `exec` and `env`: all of them, in an agent's run once
    /// the person at this Mac agreed (AWS only).
    Full,
}

/// Inputs of `env`, `exec` and `console`.
#[derive(Debug, Clone)]
pub struct ProfileCommandConfig {
    /// Name of the credential source
    pub profile_name: String,
    pub access: Access,
    /// Say each secret store read on stderr (`[auth.*]` only)
    pub verbose: bool,
    pub action: ProfileAction,
}

impl ProfileCommandConfig {
    /// What only an AWS profile answers: an `[auth.*]` source refuses it.
    pub fn is_for_aws_alone(&self) -> bool {
        let action = match self.action {
            ProfileAction::OpenConsole(_) | ProfileAction::Export(OutputFormat::Json) => true,
            ProfileAction::Export(OutputFormat::Shell) | ProfileAction::Exec { .. } => false,
        };
        self.access != Access::Configured || action
    }
}

/// Plan the effects of `env` / `exec` / `console` on an AWS profile (pure function).
pub fn plan_profile_command(config: &ProfileCommandConfig) -> Vec<ProfileEffect> {
    let readonly = config.access == Access::ReadOnly;
    let mut effects = vec![
        ProfileEffect::info(format!(
            "Starting profile command: profile={}, readonly={}, action={}",
            config.profile_name,
            readonly,
            config.action.name()
        )),
        ProfileEffect::print_stderr(format!("# Loading profile: {}", config.profile_name)),
    ];

    if readonly {
        effects.push(ProfileEffect::print_stderr("# Running in readonly mode"));
    }

    effects.extend([
        ProfileEffect::LoadProfiles,
        ProfileEffect::SelectProfile {
            profile_name: config.profile_name.clone(),
        },
        ProfileEffect::AssumeRole { readonly },
    ]);

    match &config.action {
        ProfileAction::Export(output_format) => effects.extend([
            ProfileEffect::OutputCredentials {
                output_format: *output_format,
            },
            ProfileEffect::PrintSuccess {
                profile_name: config.profile_name.clone(),
            },
        ]),
        ProfileAction::Exec { command, .. } => effects.push(ProfileEffect::ExecCommand {
            command: command.clone(),
        }),
        ProfileAction::OpenConsole(handoff) => {
            effects.push(ProfileEffect::OpenAwsConsole(*handoff));
        }
    }

    effects
}

/// `exec` and `env` of an agent's run attach ReadOnlyAccess unless `[agent]
/// exec_readonly = false`. For all permissions of the role, `--full-access`, the
/// person at this Mac is asked, and for every profile kurama assumes no role
/// for: there is nothing to attach it to. So they are about `console`, whose
/// browser an agent can reach. `--readonly` hands out no more than that, so it
/// asks nobody.
/// `console --no-browser` prints a URL that signs its holder in to the
/// console with the role: that is a person's to open, and an agent's run is
/// refused it before any credential is read.
pub fn apply_agent_policy(
    mut config: ProfileCommandConfig,
    app_config: &Config,
    agent_run: bool,
    profile: &Profile,
    ask: AskPerson,
) -> Result<ProfileCommandConfig> {
    if agent_run && config.action == ProfileAction::OpenConsole(ConsoleHandoff::Stdout) {
        return Err(ConsoleUrlDenied(profile.name().to_string()).into());
    }
    if !agent_run || !app_config.agent.exec_readonly || config.access == Access::ReadOnly {
        return Ok(config);
    }
    let is_console = matches!(config.action, ProfileAction::OpenConsole(_));
    if profile.can_assume_role() && config.access == Access::Configured && !is_console {
        progress!(
            "# An agent runs this: the role gets ReadOnlyAccess. --full-access asks the person at \
             this Mac for all its permissions"
        );
        config.access = Access::ReadOnly;
        return Ok(config);
    }
    let why = match profile.can_assume_role() {
        true if is_console => "it signs a browser in with all permissions of the role".to_owned(),
        true => "--full-access gives an agent all permissions of the role".to_owned(),
        false => format!(
            "the profile {}, so ReadOnlyAccess cannot narrow its permissions",
            profile.why_not_read_only()
        ),
    };
    let what = format!("{} on '{}'", config.action.name(), profile.name());
    let wanted = match &mut config.action {
        ProfileAction::Exec { command, .. } => {
            // An agent's `PATH` decides what a name is: the file is shown, and runs.
            let program =
                find_program(&command[0]).ok_or_else(|| CliExecutorError::ExecFailed {
                    program: command[0].clone(),
                    source: std::io::ErrorKind::NotFound.into(),
                })?;
            command[0] = program.display().to_string();
            ProfileUse::Command(command)
        }
        ProfileAction::Export(_) => ProfileUse::Credentials,
        ProfileAction::OpenConsole(_) => ProfileUse::Console,
    };
    AgentPolicyDenied::new(what, why)
        .allowed_by("set exec_readonly = false in [agent] of config.toml")
        .unless_approved(ask, &ask_for_profile(profile, &wanted))?;
    Ok(config)
}

/// What an AWS profile cannot do, refused before any credential is read. Its
/// variables have the names every AWS tool reads, and the console sign-in
/// takes a role session, which an IAM user's keys and MFA session (a profile
/// with no `role_arn`) are not.
pub fn check_aws_profile(
    config: &ProfileCommandConfig,
    profile: &Profile,
) -> Result<(), CliExecutorError> {
    if config.action.env_var().is_some() {
        return Err(CliExecutorError::KindUnsupported {
            name: profile.name().to_string(),
            kind: "aws",
            verb: "--env-var",
        });
    }
    if *profile.auth() == ProfileAuth::IamUser
        && matches!(config.action, ProfileAction::OpenConsole(_))
    {
        return Err(CliExecutorError::KindUnsupported {
            name: profile.name().to_string(),
            kind: ProfileAuth::IamUser.as_str(),
            verb: "console",
        });
    }
    Ok(())
}

/// Plan and execute `env` / `exec` / `console` on an AWS profile.
pub async fn handle_aws_profile_command(
    config: ProfileCommandConfig,
    runtime: &Runtime,
) -> Result<()> {
    let effects = plan_profile_command(&config);
    execute_profile_effects(effects, runtime).await?;
    Ok(())
}

/// `env` / `exec` on an `[auth.*]` source: get its credential, then export
/// it or run the command with it.
pub async fn handle_auth_profile_command(
    config: ProfileCommandConfig,
    source: AuthSource,
    app_config: Config,
) -> Result<()> {
    let unsupported = |verb: &'static str| CliExecutorError::KindUnsupported {
        name: config.profile_name.clone(),
        kind: source.kind().as_str(),
        verb,
    };
    match config.access {
        Access::Configured => {}
        Access::ReadOnly => return Err(unsupported("--readonly").into()),
        Access::Full => return Err(unsupported("--full-access").into()),
    }
    match config.action {
        ProfileAction::OpenConsole(_) => return Err(unsupported("console").into()),
        ProfileAction::Export(OutputFormat::Json) => return Err(unsupported("env --json").into()),
        ProfileAction::Export(OutputFormat::Shell) => {
            check_printing(&source, "env", is_agent_run())?;
        }
        ProfileAction::Exec { .. } => {}
    }
    if config.action.env_var().is_some() && source.kind() == AuthKind::Secrets {
        return Err(unsupported("--env-var").into());
    }
    let inherited = exported_token_vars();
    let options = ApiRuntimeOptions {
        report_secret_reads: config.verbose,
        ..ApiRuntimeOptions::default()
    };
    // What was exported, for the progress line, and the variables.
    let (what, vars) = match source.request_auth() {
        Ok(source) => {
            let credential = ensure_source_credential(app_config, &source, options).await?;
            let env_var = config.action.env_var().unwrap_or(source.env_var());
            (
                "Token for",
                token_env_vars(&credential, source.name(), env_var),
            )
        }
        Err(secrets) => {
            let values = resolve_source_secrets(app_config, &secrets, options)
                .await?
                .into_iter()
                // Exposed here: these are the variables the export script
                // and the command's environment carry.
                .map(|(var, value)| (var, value.expose().to_owned()))
                .collect();
            ("Secrets of", auth_env_vars(&secrets.name, values))
        }
    };

    match config.action {
        ProfileAction::Export(OutputFormat::Shell) => {
            let exported = vars.last().map(|(_, names)| names.clone());
            let cleared = token_managed_vars(inherited.as_deref());
            output_shell_script(&generate_auth_export_script(vars, &cleared))?;
            progress!(
                "# {what} '{}' exported into {}",
                config.profile_name,
                exported.unwrap_or_default()
            );
        }
        ProfileAction::Exec { command, .. } => {
            let vars = inherit_token_vars(vars, inherited.as_deref());
            return Err(exec_command(&command, vars));
        }
        ProfileAction::Export(OutputFormat::Json) | ProfileAction::OpenConsole(_) => {
            unreachable!("rejected above")
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::types::approval::Answer;

    fn exec(command: &[&str]) -> ProfileAction {
        ProfileAction::Exec {
            command: command.iter().map(|part| part.to_string()).collect(),
            env_var: None,
        }
    }

    fn config(action: ProfileAction, access: Access) -> ProfileCommandConfig {
        ProfileCommandConfig {
            profile_name: "dev".to_string(),
            access,
            verbose: false,
            action,
        }
    }

    fn role() -> Profile {
        Profile::new("dev").with_role_arn_raw("arn:aws:iam::123456789012:role/Dev")
    }

    /// Nobody is asked in the runs that must not.
    fn nobody(question: &str) -> Answer {
        panic!("asked: {question}")
    }

    /// What an agent's run hands out of a role is read-only unless the person
    /// agrees or the configuration says otherwise; a person's run is untouched.
    #[rstest::rstest]
    #[case(exec(&["true"]))]
    #[case(ProfileAction::Export(OutputFormat::Shell))]
    #[case(ProfileAction::Export(OutputFormat::Json))]
    fn an_agent_gets_read_only_access_unless_a_person_agrees(#[case] action: ProfileAction) {
        use Access::{Configured, Full, ReadOnly};
        let defaults = Config::default();
        let off = Config::parse("[agent]\nexec_readonly = false\n").unwrap();
        let yes: AskPerson = |question| {
            assert!(question.contains("all"), "{question}");
            Answer::Yes
        };
        for (access, app, agent, ask, expected) in [
            (Configured, &defaults, true, nobody as AskPerson, ReadOnly),
            (ReadOnly, &defaults, true, nobody, ReadOnly),
            (Full, &defaults, true, yes, Full),
            (Configured, &off, true, nobody, Configured),
            (Full, &off, true, nobody, Full),
            (Configured, &defaults, false, nobody, Configured),
            (Full, &defaults, false, nobody, Full),
        ] {
            let config = config(action.clone(), access);
            let applied = apply_agent_policy(config, app, agent, &role(), ask).unwrap();
            assert_eq!(applied.access, expected, "{access:?} agent={agent}");
        }
        let full = config(action, Full);
        let error = apply_agent_policy(full, &defaults, true, &role(), |_| Answer::No).unwrap_err();
        assert!(error.to_string().ends_with("did not agree"), "{error}");
    }

    /// The sign-in URL is a console session for whoever holds it: an agent's
    /// run does not get it on stdout, and the browser opens once the person at
    /// the machine agrees, or read-only.
    #[test]
    fn an_agents_console_no_browser_is_refused_and_a_persons_is_not() {
        let defaults = Config::parse("").unwrap();
        let apply_with = |handoff, access, agent, ask| {
            let config = config(ProfileAction::OpenConsole(handoff), access);
            apply_agent_policy(config, &defaults, agent, &role(), ask)
        };
        let apply = |handoff, agent| apply_with(handoff, Access::Configured, agent, nobody);
        let error = apply(ConsoleHandoff::Stdout, true).unwrap_err();
        assert!(
            error.to_string().contains("console --no-browser on 'dev'"),
            "{error}"
        );
        assert!(apply(ConsoleHandoff::Stdout, false).is_ok());
        assert!(apply(ConsoleHandoff::Browser, false).is_ok());
        let browser = |access, ask| apply_with(ConsoleHandoff::Browser, access, true, ask);
        assert!(browser(Access::Configured, |_| Answer::No).is_err());
        let opened = browser(Access::Configured, |_| Answer::Yes).unwrap();
        assert_eq!(opened.access, Access::Configured);
        assert!(browser(Access::ReadOnly, nobody).is_ok());
    }

    /// The keys of an IAM user cannot be narrowed, so the person is asked, also
    /// without `--full-access`.
    #[rstest::rstest]
    #[case(exec(&["true"]), "exec on 'uploader'")]
    #[case(ProfileAction::Export(OutputFormat::Json), "env on 'uploader'")]
    fn an_iam_user_profile_is_the_persons_to_hand_out(
        #[case] action: ProfileAction,
        #[case] refused: &str,
    ) {
        let user = Profile::new("uploader");
        let defaults = Config::default();
        let apply = |access, agent, ask| {
            apply_agent_policy(config(action.clone(), access), &defaults, agent, &user, ask)
        };
        for access in [Access::Configured, Access::Full] {
            let error = apply(access, true, |_| Answer::Timeout).unwrap_err();
            assert!(error.to_string().contains(refused), "{error}");
            assert!(error.to_string().contains("no role_arn"), "{error}");
            let passed = apply(access, true, |_| Answer::Yes).unwrap();
            assert_eq!(passed.access, access);
        }
        assert!(apply(Access::Configured, false, nobody).is_ok());
        assert!(apply(Access::ReadOnly, true, nobody).is_ok());
    }

    #[test]
    fn the_console_needs_a_role() {
        let console = config(
            ProfileAction::OpenConsole(ConsoleHandoff::Browser),
            Access::Configured,
        );
        assert!(matches!(
            check_aws_profile(&console, &Profile::new("uploader")),
            Err(CliExecutorError::KindUnsupported {
                kind: "iam_user",
                verb: "console",
                ..
            })
        ));
        assert!(check_aws_profile(&console, &role()).is_ok());
        let run = config(exec(&["true"]), Access::Configured);
        assert!(check_aws_profile(&run, &Profile::new("uploader")).is_ok());
    }

    fn position(effects: &[ProfileEffect], wanted: fn(&ProfileEffect) -> bool) -> usize {
        effects.iter().position(wanted).expect("effect is planned")
    }

    #[test]
    fn the_log_names_the_action_and_not_the_exec_arguments() {
        let effects = plan_profile_command(&config(
            exec(&["curl", "--token=secret"]),
            Access::Configured,
        ));

        let ProfileEffect::Log { message } = &effects[0] else {
            panic!("the first effect is the log line");
        };
        assert_eq!(
            message,
            "Starting profile command: profile=dev, readonly=false, action=exec"
        );
    }

    #[test]
    fn env_assumes_the_role_then_outputs_credentials() {
        let effects = plan_profile_command(&config(
            ProfileAction::Export(OutputFormat::Json),
            Access::Configured,
        ));

        let load = position(&effects, |e| matches!(e, ProfileEffect::LoadProfiles));
        let select = position(
            &effects,
            |e| matches!(e, ProfileEffect::SelectProfile { profile_name } if profile_name == "dev"),
        );
        let assume = position(&effects, |e| {
            matches!(e, ProfileEffect::AssumeRole { readonly: false })
        });
        let output = position(&effects, |e| {
            matches!(
                e,
                ProfileEffect::OutputCredentials {
                    output_format: OutputFormat::Json
                }
            )
        });
        let success = position(&effects, |e| {
            matches!(e, ProfileEffect::PrintSuccess { .. })
        });
        assert!(load < select && select < assume && assume < output);
        assert!(output < success);
        assert!(
            !effects
                .iter()
                .any(|e| matches!(e, ProfileEffect::OpenAwsConsole(_)))
        );
    }

    #[test]
    fn console_hands_the_url_to_the_receiver_asked_for_without_exporting() {
        for handoff in [ConsoleHandoff::Browser, ConsoleHandoff::Stdout] {
            let effects = plan_profile_command(&config(
                ProfileAction::OpenConsole(handoff),
                Access::Configured,
            ));

            let assume = position(&effects, |e| matches!(e, ProfileEffect::AssumeRole { .. }));
            let console = effects
                .iter()
                .position(
                    |e| matches!(e, ProfileEffect::OpenAwsConsole(planned) if *planned == handoff),
                )
                .unwrap();
            assert!(assume < console);
            assert!(!effects.iter().any(|e| matches!(
                e,
                ProfileEffect::OutputCredentials { .. } | ProfileEffect::PrintSuccess { .. }
            )));
        }
    }

    #[test]
    fn exec_runs_the_command_last() {
        let command = vec!["aws".to_string(), "s3".to_string(), "ls".to_string()];
        let effects = plan_profile_command(&config(
            ProfileAction::Exec {
                command: command.clone(),
                env_var: None,
            },
            Access::Configured,
        ));

        let assume = position(&effects, |e| matches!(e, ProfileEffect::AssumeRole { .. }));
        assert!(assume < effects.len() - 1);
        assert!(matches!(
            effects.last(),
            Some(ProfileEffect::ExecCommand { command: planned }) if *planned == command
        ));
        assert!(!effects.iter().any(|e| matches!(
            e,
            ProfileEffect::OutputCredentials { .. } | ProfileEffect::PrintSuccess { .. }
        )));
    }

    #[test]
    fn readonly_is_announced_and_passed_to_assume_role() {
        let effects = plan_profile_command(&config(
            ProfileAction::OpenConsole(ConsoleHandoff::Browser),
            Access::ReadOnly,
        ));

        assert!(
            effects
                .iter()
                .any(|e| matches!(e, ProfileEffect::AssumeRole { readonly: true }))
        );
        assert!(effects.iter().any(|e| {
            matches!(e, ProfileEffect::PrintMessage { message } if message.contains("readonly"))
        }));
    }

    #[tokio::test]
    async fn auth_sources_reject_console_and_readonly_before_any_token_work() {
        use crate::adapters::config::AuthToml;
        let client = toml::from_str::<AuthToml>(
            "kind = \"oauth\"\ngrant_type = \"client_credentials\"\ntoken_url = \"https://as/token\"\nclient_id = \"id\"\n",
        )
        .unwrap()
        .typed("svc")
        .unwrap();
        for (action, access, verb) in [
            (
                ProfileAction::OpenConsole(ConsoleHandoff::Browser),
                Access::Configured,
                "console",
            ),
            (
                ProfileAction::Export(OutputFormat::Json),
                Access::Configured,
                "env --json",
            ),
            (
                ProfileAction::Export(OutputFormat::Shell),
                Access::ReadOnly,
                "--readonly",
            ),
            (
                ProfileAction::Export(OutputFormat::Shell),
                Access::Full,
                "--full-access",
            ),
        ] {
            let error = handle_auth_profile_command(
                ProfileCommandConfig {
                    profile_name: "svc".into(),
                    access,
                    verbose: false,
                    action,
                },
                client.clone(),
                Config::default(),
            )
            .await
            .unwrap_err();
            assert!(matches!(
                error.downcast_ref::<CliExecutorError>(),
                Some(CliExecutorError::KindUnsupported { verb: v, kind: "oauth", .. }) if *v == verb
            ));
        }
    }
}
