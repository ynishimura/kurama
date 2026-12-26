//! `ArgMatches` -> `CliCommand`.

use clap::ArgMatches;

use crate::domain::OutputFormat;

use super::client::ClientKind;
use super::command::{CliCommand, Shell};
use super::commands::agent::AgentPage;
use super::commands::api_command::ApiCommand;
use super::commands::logout::LogoutTarget;
use super::commands::profile::{Access, ProfileAction, ProfileCommandConfig};
use super::commands::status::StatusRowKind;
use super::effects::ConsoleHandoff;

/// Map the matches of `args::build_command` to a command.
pub fn parse_cli_command(matches: &ArgMatches) -> CliCommand {
    match matches.subcommand() {
        Some(("init", init)) => CliCommand::Init {
            shell: match init.get_one::<String>("shell").map(String::as_str) {
                Some("bash") => Shell::Bash,
                Some("zsh") => Shell::Zsh,
                _ => unreachable!("clap validates the required shell"),
            },
            completion_only: init.get_flag("completion-only"),
        },
        Some(("inventory", _)) => CliCommand::Inventory,
        Some(("config", config)) => {
            CliCommand::Config(super::commands::config::ConfigCommand::parse(config))
        }
        Some(("agent", agent)) => {
            if let Some(("install", install)) = agent.subcommand() {
                CliCommand::AgentInstall(super::commands::agent_install::AgentInstall {
                    dir: install.get_one::<std::path::PathBuf>("dir").cloned(),
                    offline: install.get_flag("offline"),
                    dry_run: install.get_flag("dry-run"),
                    json: install.get_flag("json"),
                })
            } else if agent.get_flag("skill") {
                CliCommand::AgentSkill
            } else {
                CliCommand::AgentGuide {
                    page: agent
                        .get_one::<AgentPage>("topic")
                        .copied()
                        .unwrap_or(AgentPage::Start),
                    json: agent.get_flag("json"),
                }
            }
        }
        Some(("env", env)) => {
            let format = if env.get_flag("json") {
                OutputFormat::Json
            } else {
                OutputFormat::Shell
            };
            CliCommand::Profile(profile_command(
                env,
                ProfileAction::Export(format),
                env.get_flag("verbose"),
            ))
        }
        Some(("exec", exec)) => {
            let command = exec
                .get_many::<String>("command")
                .expect("clap requires COMMAND")
                .cloned()
                .collect();
            CliCommand::Profile(profile_command(
                exec,
                ProfileAction::Exec {
                    command,
                    env_var: exec.get_one::<String>("env-var").cloned(),
                },
                exec.get_flag("verbose"),
            ))
        }
        Some(("console", console)) => {
            let handoff = if console.get_flag("no-browser") {
                ConsoleHandoff::Stdout
            } else {
                ConsoleHandoff::Browser
            };
            CliCommand::Profile(profile_command(
                console,
                ProfileAction::OpenConsole(handoff),
                false,
            ))
        }
        Some(("login", login)) => CliCommand::Login {
            profile: login
                .get_one::<String>("profile")
                .expect("clap requires PROFILE")
                .clone(),
            force: login.get_flag("force"),
            no_browser: login.get_flag("no-browser"),
            verbose: login.get_flag("verbose"),
        },
        Some(("token", token)) => CliCommand::Token {
            profile: token
                .get_one::<String>("profile")
                .expect("clap requires PROFILE")
                .clone(),
            json: token.get_flag("json"),
            fingerprint: token.get_flag("fingerprint"),
            verbose: token.get_flag("verbose"),
        },
        Some(("api", api)) => CliCommand::Api(Box::new(ApiCommand::parse(api))),
        Some(("data", data)) => CliCommand::Data(Box::new(
            super::commands::data_command::DataCommand::parse(data),
        )),
        Some(("db", db)) => {
            CliCommand::Db(Box::new(super::commands::db_command::DbCommand::parse(db)))
        }
        Some(("status", status)) if status.get_flag("ready") => CliCommand::StatusReady {
            json: status.get_flag("json"),
        },
        Some(("status", status)) if client_kind(status).is_some() => CliCommand::ClientStatus {
            kind: client_kind(status).expect("the guard matched a kind"),
            profile: status.get_one::<String>("profile").cloned(),
            json: status.get_flag("json"),
        },
        Some(("status", status)) => CliCommand::Status {
            profile: status.get_one::<String>("profile").cloned(),
            only: status
                .get_one::<String>("only")
                .map(|value| StatusRowKind::parse(value).expect("clap checked the value")),
            json: status.get_flag("json"),
        },
        Some(("logout", logout)) => CliCommand::Logout(match logout.get_one::<String>("profile") {
            Some(name) => LogoutTarget::Profile(name.clone()),
            None => LogoutTarget::All,
        }),
        Some(("unset", _)) => CliCommand::Unset,
        Some(("preset", preset)) => {
            CliCommand::Preset(super::commands::preset::PresetCommand::parse(preset))
        }
        Some(("s3", s3)) => {
            CliCommand::S3(Box::new(super::commands::s3_command::S3Command::parse(s3)))
        }
        Some(("audit", audit)) => CliCommand::Audit {
            since: audit
                .get_one::<crate::domain::types::TimeDelta>("since")
                .copied(),
            json: audit.get_flag("json"),
            watch: audit.get_flag("watch"),
        },
        Some(("mcp", mcp)) => CliCommand::Mcp {
            listen: mcp.get_flag("listen"),
        },
        Some(("diagnose", args)) if args.get_flag("sample") => CliCommand::DiagnoseSample,
        Some(("diagnose", args)) => CliCommand::Diagnose(
            args.get_one::<String>("execution")
                .expect("required ARN")
                .as_str()
                .into(),
        ),
        Some(("obsidian", obsidian)) => {
            CliCommand::Obsidian(super::commands::obsidian::ObsidianCommand::parse(obsidian))
        }
        _ => CliCommand::Tui,
    }
}

/// The `--kind` of a command that addresses one JSON client. clap already
/// restricted the value to the kinds that exist.
fn client_kind(matches: &ArgMatches) -> Option<ClientKind> {
    matches
        .get_one::<String>("kind")
        .and_then(|kind| ClientKind::parse(kind))
}

fn profile_command(
    matches: &ArgMatches,
    action: ProfileAction,
    verbose: bool,
) -> ProfileCommandConfig {
    let is_console = matches!(action, ProfileAction::OpenConsole(_));
    let access = if matches.get_flag("readonly") {
        Access::ReadOnly
    } else if !is_console && matches.get_flag("full-access") {
        Access::Full
    } else {
        Access::Configured
    };
    ProfileCommandConfig {
        profile_name: matches
            .get_one::<String>("profile")
            .expect("clap requires PROFILE")
            .clone(),
        access,
        verbose,
        action,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::cli::args::build_command;
    use crate::shell::cli::commands::api_command::SpecReading;

    fn parse(args: &[&str]) -> Result<CliCommand, clap::Error> {
        build_command()
            .try_get_matches_from(std::iter::once("kurama").chain(args.iter().copied()))
            .map(|matches| parse_cli_command(&matches))
    }

    fn profile_command_of(args: &[&str]) -> ProfileCommandConfig {
        match parse(args).unwrap() {
            CliCommand::Profile(config) => config,
            other => panic!("expected a profile command, got {other:?}"),
        }
    }

    #[test]
    fn env_exports_shell_script_by_default() {
        let config = profile_command_of(&["env", "dev"]);
        assert_eq!(config.profile_name, "dev");
        assert_eq!(config.access, Access::Configured);
        assert_eq!(config.action, ProfileAction::Export(OutputFormat::Shell));
    }

    #[test]
    fn env_json_and_readonly() {
        let config = profile_command_of(&["env", "dev", "--json", "-r"]);
        assert_eq!(config.access, Access::ReadOnly);
        assert_eq!(config.action, ProfileAction::Export(OutputFormat::Json));
    }

    #[test]
    fn full_access_and_readonly_exclude_each_other() {
        for args in [&["env", "dev"][..], &["exec", "dev", "--", "true"]] {
            let with = |option| [&args[..2], &[option], &args[2..]].concat();
            let config = profile_command_of(&with("--full-access"));
            assert_eq!(config.access, Access::Full);
            let mut both = with("--full-access");
            both.insert(2, "-r");
            assert!(parse(&both).is_err());
        }
        assert!(parse(&["console", "dev", "--full-access"]).is_err());
    }

    #[test]
    fn console_opens_the_console_only() {
        let config = profile_command_of(&["console", "prod", "--readonly"]);
        assert_eq!(config.profile_name, "prod");
        assert_eq!(config.access, Access::ReadOnly);
        assert_eq!(
            config.action,
            ProfileAction::OpenConsole(ConsoleHandoff::Browser)
        );
        let printed = profile_command_of(&["console", "prod", "--no-browser"]);
        assert_eq!(
            printed.action,
            ProfileAction::OpenConsole(ConsoleHandoff::Stdout)
        );
    }

    #[test]
    fn exec_takes_the_command_after_double_dash() {
        let config =
            profile_command_of(&["exec", "dev", "-r", "--", "aws", "s3", "ls", "--recursive"]);
        assert_eq!(config.access, Access::ReadOnly);
        assert_eq!(
            config.action,
            ProfileAction::Exec {
                command: vec!["aws".into(), "s3".into(), "ls".into(), "--recursive".into()],
                env_var: None,
            }
        );
        assert!(parse(&["exec", "dev"]).is_err());
        assert!(parse(&["exec", "dev", "aws"]).is_err());
    }

    #[test]
    fn login_with_and_without_force() {
        assert!(matches!(
            parse(&["login", "ops"]).unwrap(),
            CliCommand::Login { profile, force: false, no_browser: false, verbose: false } if profile == "ops"
        ));
        assert!(matches!(
            parse(&["login", "ops", "--force", "--no-browser", "-v"]).unwrap(),
            CliCommand::Login {
                force: true,
                no_browser: true,
                verbose: true,
                ..
            }
        ));
        assert!(parse(&["login"]).is_err());
    }

    #[test]
    fn diagnosis_sample_is_offline_and_cannot_take_an_execution() {
        let sample = parse(&["diagnose", "--sample"]).unwrap();
        assert!(!sample.needs_bootstrap());
        assert!(sample.contract().audited.is_none());
        assert!(sample.answers_with_json());
        assert!(parse(&["diagnose"]).is_err());
        assert!(parse(&["diagnose", "--sample", "arn"]).is_err());
        let live = parse(&["diagnose", "--json", "--", "--sample"]).unwrap();
        assert!(live.needs_bootstrap());
        assert!(live.contract().audited.is_some());
    }

    #[test]
    fn inventory_is_its_own_command() {
        assert!(matches!(
            parse(&["inventory"]).unwrap(),
            CliCommand::Inventory
        ));
    }

    #[test]
    fn agent_prints_the_guide_or_the_skill() {
        let page = |args: &[&str]| match parse(args).unwrap() {
            CliCommand::AgentGuide { page, json } => (page.text(), json),
            other => panic!("{other:?}"),
        };
        assert!(page(&["agent"]).0.starts_with("# kurama for agents"));
        assert!(page(&["agent", "db"]).0.starts_with("## `kurama db`"));
        assert!(page(&["agent", "config"]).0.starts_with("## Setup"));
        assert!(page(&["agent", "--json"]).1);
        assert!(page(&["agent", "db", "--jq", ".kind"]).1);
        assert!(matches!(
            parse(&["agent", "--skill"]).unwrap(),
            CliCommand::AgentSkill
        ));
        for args in [
            &["agent", "--json", "--skill"][..],
            &["agent", "--jq", ".commands", "--skill"],
            &["agent", "db", "--skill"],
            &["agent", "nothing"],
        ] {
            assert!(parse(args).is_err(), "{args:?}");
        }
    }

    #[test]
    fn a_kind_addresses_one_json_client_in_status() {
        assert!(matches!(
            parse(&["status", "--kind", "data", "--json"]).unwrap(),
            CliCommand::ClientStatus {
                kind: ClientKind::Data,
                profile: None,
                json: true
            }
        ));
        assert!(matches!(
            parse(&["status", "lake", "--kind", "data"]).unwrap(),
            CliCommand::ClientStatus { kind: ClientKind::Data, profile: Some(name), json: false } if name == "lake"
        ));
        assert!(matches!(
            parse(&["status", "--kind", "db"]).unwrap(),
            CliCommand::ClientStatus {
                kind: ClientKind::Db,
                ..
            }
        ));
        assert!(matches!(
            parse(&["status", "--kind", "s3", "--json"]).unwrap(),
            CliCommand::ClientStatus {
                kind: ClientKind::S3,
                json: true,
                ..
            }
        ));
        // A kind the binary does not have never reaches the parser.
        assert!(parse(&["status", "--kind", "aws"]).is_err());
    }

    #[test]
    fn token_takes_a_profile_and_json() {
        assert!(matches!(
            parse(&["token", "github"]).unwrap(),
            CliCommand::Token { profile, json: false, fingerprint: false, verbose: false } if profile == "github"
        ));
        assert!(matches!(
            parse(&["token", "github", "--verbose"]).unwrap(),
            CliCommand::Token { verbose: true, .. }
        ));
        assert!(matches!(
            parse(&["token", "github", "--fingerprint", "--json"]).unwrap(),
            CliCommand::Token {
                json: true,
                fingerprint: true,
                ..
            }
        ));
        assert!(matches!(
            parse(&["token", "github", "--json"]).unwrap(),
            CliCommand::Token { json: true, .. }
        ));
        assert!(parse(&["token"]).is_err());
    }

    #[test]
    fn api_defaults_and_every_option() {
        let CliCommand::Api(command) = parse(&["api", "github"]).unwrap() else {
            panic!("expected api");
        };
        assert_eq!(command.api, "github");
        assert_eq!(command.target, None);
        assert_eq!(command.connection.timeout_secs, 60);
        assert!(command.request.headers.is_empty());
        assert!(!command.output.json);
        assert!(!command.output.dry_run);
        assert!(!command.output.verbose);
        assert!(!command.connection.insecure);
        assert_eq!(
            (command.signing.service, command.signing.region),
            (None, None)
        );
        assert!(command.request.params.is_empty());
        assert_eq!((command.spec.reading, command.spec.refresh), (None, false));

        let CliCommand::Api(command) = parse(&[
            "api",
            "github",
            "/repos/o/r/issues",
            "-X",
            "POST",
            "-H",
            "Accept: application/vnd.github+json",
            "-H",
            "X-Trace: 1",
            "-d",
            "{\"title\":\"x\"}",
            "--jq",
            ".number",
            "--json",
            "--dry-run",
            "-v",
            "-k",
            "--timeout",
            "5",
            "--service",
            "execute-api",
            "--region",
            "ap-northeast-1",
            "-P",
            "owner=o",
            "--param",
            "repo=r",
            "--refresh-spec",
        ])
        .unwrap() else {
            panic!("expected api");
        };
        assert_eq!(command.request.params, ["owner=o", "repo=r"]);
        assert!(command.spec.refresh);
        assert_eq!(command.signing.service.as_deref(), Some("execute-api"));
        assert_eq!(command.signing.region.as_deref(), Some("ap-northeast-1"));
        assert_eq!(command.target.as_deref(), Some("/repos/o/r/issues"));
        assert_eq!(command.request.method.as_deref(), Some("POST"));
        assert_eq!(
            command.request.headers,
            ["Accept: application/vnd.github+json", "X-Trace: 1"]
        );
        assert_eq!(command.request.data.as_deref(), Some("{\"title\":\"x\"}"));
        assert_eq!(command.output.jq.as_deref(), Some(".number"));
        assert!(command.output.json);
        assert!(command.output.dry_run);
        assert!(command.output.verbose);
        assert!(command.connection.insecure);
        assert_eq!(command.connection.timeout_secs, 5);
        assert!(parse(&["api"]).is_err());
        assert!(parse(&["api", "github", "--timeout", "0"]).is_err());
    }

    #[test]
    fn api_ops_takes_no_target_and_describe_is_about_one() {
        let CliCommand::Api(command) = parse(&["api", "github", "--ops"]).unwrap() else {
            panic!("expected api");
        };
        assert_eq!(
            command.spec.reading,
            Some(SpecReading::Operations(String::new()))
        );
        let CliCommand::Api(command) =
            parse(&["api", "github", "--ops", "issues", "--json"]).unwrap()
        else {
            panic!("expected api");
        };
        assert_eq!(
            command.spec.reading,
            Some(SpecReading::Operations("issues".into()))
        );
        assert!(command.output.json);
        let CliCommand::Api(command) =
            parse(&["api", "github", "issues/create", "--describe"]).unwrap()
        else {
            panic!("expected api");
        };
        assert_eq!(command.target.as_deref(), Some("issues/create"));
        assert_eq!(command.spec.reading, Some(SpecReading::Description));
        assert!(parse(&["api", "github", "/user", "--ops"]).is_err());
        assert!(parse(&["api", "github", "--ops", "x", "--describe"]).is_err());
        let CliCommand::Api(command) = parse(&[
            "api",
            "github",
            "issues/create",
            "-P",
            "owner=o",
            "--refresh-spec",
        ])
        .unwrap() else {
            panic!("expected api");
        };
        assert_eq!(command.target.as_deref(), Some("issues/create"));
        assert!(command.spec.refresh);
    }

    #[test]
    fn status_with_and_without_profile() {
        assert!(matches!(
            parse(&["status"]).unwrap(),
            CliCommand::Status {
                profile: None,
                only: None,
                json: false
            }
        ));
        assert!(matches!(
            parse(&["status", "dev", "--json"]).unwrap(),
            CliCommand::Status { profile: Some(name), only: None, json: true } if name == "dev"
        ));
    }

    /// `--only` narrows the rows of `status`; `--kind` is a different command,
    /// so the two cannot be given together and an unknown kind is a usage
    /// failure rather than an empty table.
    #[test]
    fn status_only_selects_one_kind_of_row() {
        assert!(matches!(
            parse(&["status", "--only", "api"]).unwrap(),
            CliCommand::Status {
                only: Some(StatusRowKind::Api),
                ..
            }
        ));
        assert!(matches!(
            parse(&["status", "--only", "auth", "--json"]).unwrap(),
            CliCommand::Status {
                only: Some(StatusRowKind::Auth),
                json: true,
                ..
            }
        ));
        assert!(parse(&["status", "--only", "db"]).is_err());
        assert!(parse(&["status", "--only", "nothing"]).is_err());
        assert!(parse(&["status", "--only", "api", "--kind", "data"]).is_err());
        assert!(matches!(
            parse(&["status", "--ready", "--json"]).unwrap(),
            CliCommand::StatusReady { json: true }
        ));
        for refused in [
            &["status", "--ready", "dev"][..],
            &["status", "--ready", "--only", "api"],
            &["status", "--ready", "--kind", "db"],
            &["agent", "ready"],
        ] {
            assert!(parse(refused).is_err(), "{refused:?}");
        }
    }

    #[test]
    fn logout_takes_a_profile_or_all() {
        assert!(matches!(
            parse(&["logout", "ops"]).unwrap(),
            CliCommand::Logout(LogoutTarget::Profile(name)) if name == "ops"
        ));
        assert!(matches!(
            parse(&["logout", "--all"]).unwrap(),
            CliCommand::Logout(LogoutTarget::All)
        ));
        assert!(parse(&["logout"]).is_err());
        assert!(parse(&["logout", "ops", "--all"]).is_err());
    }

    #[test]
    fn no_command_opens_the_tui() {
        assert!(matches!(parse(&[]).unwrap(), CliCommand::Tui));
    }

    #[test]
    fn profile_commands_require_a_profile() {
        assert!(parse(&["env"]).is_err());
        assert!(parse(&["exec", "--", "true"]).is_err());
        assert!(parse(&["console"]).is_err());
    }

    #[test]
    fn removed_flags_and_commands_are_rejected() {
        for args in [
            &["-p", "dev"][..],
            &["--list-profiles"],
            &["-r"],
            &["session", "clear"],
            &["show"],
            &["unset", "--quiet"],
        ] {
            assert!(parse(args).is_err(), "{args:?} was accepted");
        }
    }

    #[test]
    fn parses_init_for_supported_shells() {
        assert!(matches!(
            parse(&["init", "zsh"]).unwrap(),
            CliCommand::Init {
                shell: Shell::Zsh,
                completion_only: false
            }
        ));
        assert!(matches!(
            parse(&["init", "zsh", "--completion-only"]).unwrap(),
            CliCommand::Init {
                shell: Shell::Zsh,
                completion_only: true
            }
        ));
        assert!(matches!(
            parse(&["init", "bash"]).unwrap(),
            CliCommand::Init {
                shell: Shell::Bash,
                completion_only: false
            }
        ));
        assert!(parse(&["init", "fish"]).is_err());
        assert!(parse(&["init"]).is_err());
        assert!(parse(&["completions", "zsh"]).is_err());
    }
}
