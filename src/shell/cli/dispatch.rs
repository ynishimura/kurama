//! Command dispatch: one `CliCommand` in, one handler out.
//!
//! ```text
//! ArgMatches -> parser::parse_cli_command -> CliCommand -> execute_command
//! ```

use anyhow::Result;
use tracing::debug;

use super::client::ClientKind;
use super::command::{CliCommand, Shell};
use super::commands::agent::{AGENT_GUIDE, AGENT_SKILL};
use super::commands::api::handle_api_command;
use super::commands::login::handle_login_command;
use super::commands::logout::handle_logout_command;
use super::commands::profile::{
    ProfileAction, apply_agent_policy, check_iam_user_profile, handle_auth_profile_command,
    handle_aws_profile_command,
};
use super::commands::source::{CredentialSource, resolve_or_connect, resolve_source};
use super::commands::status::handle_status_command;
use super::commands::token::handle_token_command;
use super::commands::{bash_init_script, handle_unset_command, zsh_completions, zsh_init_script};
use super::executor::CliExecutorError;
use crate::adapters::config::Config;
use crate::shell::agent_policy::is_agent_run;
use crate::shell::cli::effects::ConsoleHandoff;
use crate::shell::runtime::Runtime;
use crate::shell::tui::handle_tui_command;

pub async fn execute_command(command: CliCommand, config: Config) -> Result<()> {
    match command {
        CliCommand::AgentContract(kind) => {
            println!(
                "{}",
                match kind {
                    ClientKind::Data => super::commands::data_contract::capabilities(),
                    ClientKind::Db => super::commands::db_contract::capabilities(),
                    ClientKind::S3 => super::commands::s3_contract::capabilities(),
                }
            );
            Ok(())
        }
        CliCommand::AgentCatalog => {
            println!("{}", super::commands::agent_catalog::catalog());
            Ok(())
        }
        #[cfg(not(feature = "analytics"))]
        CliCommand::Data(_) => {
            use crate::domain::types::dataset::{DataError, InvalidInput};
            Err(DataError::Invalid(InvalidInput::AnalyticsDisabled).into())
        }
        #[cfg(feature = "analytics")]
        CliCommand::Data(command) => super::commands::data::run(*command, config).await,
        CliCommand::Db(command) => super::commands::db::run(*command, config).await,
        CliCommand::ClientStatus {
            kind,
            profile,
            json,
        } => match kind {
            ClientKind::Data => {
                super::commands::data_contract::print_status(&config, profile.as_deref(), json)
            }
            ClientKind::Db => {
                super::commands::db_contract::print_status(&config, profile.as_deref(), json)
            }
            ClientKind::S3 => {
                super::commands::s3_contract::print_status(&config, profile.as_deref(), json)
            }
        },
        CliCommand::Init {
            shell,
            completion_only,
        } => {
            let binary = std::env::current_exe()?;
            let script = match shell {
                Shell::Bash => bash_init_script(&binary, completion_only),
                Shell::Zsh if completion_only => zsh_completions(&binary),
                Shell::Zsh => zsh_init_script(&binary),
            };
            print!("{script}");
            Ok(())
        }
        CliCommand::AgentGuide => {
            print!("{AGENT_GUIDE}");
            Ok(())
        }
        CliCommand::AgentSkill => {
            print!("{AGENT_SKILL}");
            Ok(())
        }
        CliCommand::Inventory => {
            println!("{}", super::commands::inventory::document());
            Ok(())
        }
        CliCommand::Profile(profile) => {
            debug!(?profile, "Executing profile command");
            let name = &profile.profile_name;
            let (source, config) = match profile.is_for_aws_alone() {
                true => (resolve_source(&config, name).await?, config),
                false => resolve_or_connect(config, name, true).await?,
            };
            match source {
                CredentialSource::Aws(aws_profile) => {
                    let profile =
                        apply_agent_policy(profile, &config, is_agent_run(), &aws_profile)?;
                    check_iam_user_profile(&profile, &aws_profile)?;
                    let mut runtime = Runtime::from_config(config, &aws_profile).await;
                    runtime.no_browser =
                        profile.action == ProfileAction::OpenConsole(ConsoleHandoff::Stdout);
                    handle_aws_profile_command(profile, &runtime).await
                }
                CredentialSource::Auth(source) => {
                    handle_auth_profile_command(profile, source, config).await
                }
            }
        }
        CliCommand::Login {
            profile,
            force,
            no_browser,
            verbose,
        } => handle_login_command(&profile, force, no_browser, verbose, config).await,
        CliCommand::Token {
            profile,
            json,
            fingerprint,
            verbose,
        } => handle_token_command(&profile, json, fingerprint, verbose, config).await,
        CliCommand::Api(command) => handle_api_command(*command, config).await,
        CliCommand::Status {
            profile,
            only,
            json,
        } => handle_status_command(profile.as_deref(), only, json, &config).await,
        CliCommand::Logout(target) => handle_logout_command(&target, &config).await,
        CliCommand::Unset => handle_unset_command(&config),
        CliCommand::Config(command) => command.run().await,
        CliCommand::Preset(command) => command.run().await,
        CliCommand::Tui => {
            // An agent or a pipe must get an answer instead of a blank TUI.
            if !crate::shell::tui::terminal::supports_tui() {
                return Err(CliExecutorError::TerminalRequired.into());
            }
            handle_tui_command(config).await
        }
        CliCommand::S3(command) => super::commands::s3::run(*command, config).await,
        CliCommand::StatusReady { json } => super::commands::status_ready::run(json, &config).await,
        CliCommand::Audit { watch: true, .. } => {
            crate::shell::tui::activity::watch_audit_log(&config.tui).await
        }
        CliCommand::Audit { since, json, .. } => super::commands::audit::run(since, json),
        CliCommand::Mcp { listen } => super::commands::mcp::run(listen, &config).await,
        CliCommand::AgentInstall(install) => {
            super::commands::agent_install::run(&install, config).await
        }
        CliCommand::DiagnoseSample => super::commands::diagnose::print_sample(),
        CliCommand::Diagnose(arn) => super::commands::diagnose::run(arn, config).await,
        CliCommand::Obsidian(command) => super::commands::obsidian::run(command, &config).await,
    }
}
