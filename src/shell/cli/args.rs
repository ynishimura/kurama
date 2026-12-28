//! Command-line definition (clap builder).
//!
//! Every command names the credential source (an AWS profile or an
//! `[auth.*]` source) or the API as a positional argument. Without a
//! command, kurama opens the TUI.

use crate::domain::types::check_env_var;
use crate::shell::cli::client::json_args;
use clap::{Arg, ArgAction, Command};
use clap_complete::engine::ArgValueCandidates;

use crate::domain::functions::completion_candidates::ProfileScope;

use super::completion;

const AFTER_HELP: &str = "\
Without a command, kurama opens the TUI; it needs a terminal.

PROFILE is an AWS profile in ~/.aws or an [auth.*] source in
~/.config/kurama/config.toml; API is an [api.*] profile there.";

const AGENTS_HELP: &str = "\
Agents and scripts: `kurama agent` prints a first page with an example of each
task and `kurama agent <TOPIC>` a chapter; `kurama agent --json` is the catalog
of every subcommand.";

/// The text after the options: the exit codes come from `ErrorCode::EXITS`,
/// so `--help` and the catalog cannot describe them differently.
fn after_help() -> String {
    let exits: String = super::error_code::ErrorCode::EXITS
        .iter()
        .map(|(exit, meaning)| format!("\n  {exit}  {meaning}"))
        .collect();
    format!("{AFTER_HELP}\n\nExit codes:{exits}\n\n{AGENTS_HELP}")
}

pub fn build_command() -> Command {
    Command::new("kurama")
        .version(env!("CARGO_PKG_VERSION"))
        .about(
            "Switch AWS roles, call APIs, and query databases and files, for you and your coding agent",
        )
        .after_help(after_help())
        .subcommand(build_env_command())
        .subcommand(build_exec_command())
        .subcommand(build_console_command())
        .subcommand(build_login_command())
        .subcommand(build_logout_command())
        .subcommand(build_token_command())
        .subcommand(super::commands::api_command::command())
        .subcommand(super::commands::data_command::command().hide(!cfg!(feature = "analytics")))
        .subcommand(super::commands::db_command::command())
        .subcommand(build_status_command())
        .subcommand(
            Command::new("unset")
                .about("Print unset lines for every variable `kurama env` exports"),
        )
        .subcommand(build_agent_command())
        .subcommand(build_init_command())
        .subcommand(build_inventory_command())
        .subcommand(super::commands::config::command())
        .subcommand(super::commands::preset::command())
        .subcommand(super::commands::s3_command::command())
        .subcommand(super::commands::audit::command())
        .subcommand(super::commands::mcp::command())
        .subcommand(super::commands::obsidian::command())
        .subcommand(super::commands::diagnose::command())
}

const SOURCE_HELP: &str = "AWS profile in ~/.aws, or an [auth.*] source in config.toml";

fn profile_arg(help: &'static str, scope: ProfileScope) -> Arg {
    Arg::new("profile")
        .value_name("PROFILE")
        .help(help)
        .add(ArgValueCandidates::new(move || completion::profiles(scope)))
        .required(true)
}

fn readonly_arg() -> Arg {
    Arg::new("readonly")
        .long("readonly")
        .short('r')
        .help("Attach the ReadOnlyAccess policy to the role session")
        .action(ArgAction::SetTrue)
}

/// `-v` on the commands that read a credential: one `< secret read:` line
/// per store read, as `api -v` prints them.
fn verbose_arg() -> Arg {
    Arg::new("verbose")
        .short('v')
        .long("verbose")
        .help("Print each secret store read on stderr (never the value)")
        .action(ArgAction::SetTrue)
}

fn build_env_command() -> Command {
    Command::new("env")
        .about("Export the source's credentials into the current shell")
        .long_about(
            "Export the source's credentials into the current shell.\n\n\
             An AWS profile is assumed and its role credentials exported as AWS_*; an [auth.*]\n\
             source's token goes into its env_var (default KURAMA_TOKEN). The shell function\n\
             from `kurama init zsh` sources the export script. Without it, the script goes to\n\
             stdout: eval \"$(command kurama env <PROFILE>)\".",
        )
        .arg(profile_arg(SOURCE_HELP, ProfileScope::All))
        .arg(readonly_arg())
        .arg(full_access_arg())
        .arg(verbose_arg())
        .args(json_args(
            "Print JSON on stdout instead of the export script (credential_process for AWS)",
        ))
}

fn full_access_arg() -> Arg {
    Arg::new("full-access")
        .long("full-access")
        .help("In an agent's run, ask the person at this Mac for all permissions of the role, instead of the ReadOnlyAccess [agent] exec_readonly attaches")
        .conflicts_with("readonly")
        .action(ArgAction::SetTrue)
}

fn build_exec_command() -> Command {
    Command::new("exec")
        .about("Run a command with the source's credentials in its environment")
        .long_about(
            "Run a command with the source's credentials in its environment.\n\n\
             kurama replaces itself with the command, so its exit code and signals are the\n\
             command's own. The current shell is not changed.",
        )
        .arg(profile_arg(SOURCE_HELP, ProfileScope::All))
        .arg(
            Arg::new("env-var")
                .long("env-var")
                .value_name("NAME")
                .value_hint(clap::ValueHint::Other)
                .value_parser(|name: &str| check_env_var(name).map(|()| name.to_owned()))
                .help("The variable the command reads the token from, instead of the source's env_var"),
        )
        .arg(readonly_arg())
        .arg(full_access_arg())
        .arg(verbose_arg())
        .arg(
            Arg::new("command")
                .value_name("COMMAND")
                .help("Command and arguments, after --")
                .required(true)
                .num_args(1..)
                .value_hint(clap::ValueHint::AnyPath)
                .last(true),
        )
}

fn build_login_command() -> Command {
    Command::new("login")
        .about("Log in: cache an MFA session (AWS) or store an OAuth token ([auth.*])")
        .long_about(
            "Log in: cache an MFA session (AWS) or store an OAuth token ([auth.*]).\n\n\
             Nothing is requested while a cached session or stored token is still valid. Every\n\
             AWS profile that uses the same MFA device shares the session. An [auth.*] source\n\
             runs its grant: authorization_code opens the browser, device_code shows a code,\n\
             client_credentials needs nobody. An SSO profile, and a role whose keys come from\n\
             one, signs in to IAM Identity Center in the browser: the AWS CLI and the AWS SDKs\n\
             use that login too.\n\n\
             A token or client_secret that config.toml names as keychain://<source> is asked\n\
             for first, without being shown, and kept in the login keychain. The one that is\n\
             there is kept.",
        )
        .arg(profile_arg(SOURCE_HELP, ProfileScope::All))
        .arg(
            Arg::new("force")
                .long("force")
                .help("Get a new session or token even if the stored one is still valid, and ask for a new key in place of a pasted one")
                .action(ArgAction::SetTrue),
        )
        .arg(
            Arg::new("no-browser")
                .long("no-browser")
                .help("Open no browser: print the page of the login ([auth.*], SSO). Enter the code it asks for on any machine; without one, the login waits in this terminal for the callback")
                .action(ArgAction::SetTrue),
        )
        .arg(verbose_arg())
}

fn build_token_command() -> Command {
    Command::new("token")
        .about("Print the access token of an [auth.*] source on stdout")
        .long_about(
            "Print the access token of an [auth.*] source on stdout.\n\n\
             The stored token is refreshed or replaced when needed. Without a terminal, a\n\
             grant that needs a person stops with exit code 3 and a hint to run `kurama login`.",
        )
        .arg(profile_arg(
            "[auth.*] source in config.toml",
            ProfileScope::Auth,
        ))
        .args(json_args("Print {access_token, token_type, expires_at, scope} instead of the bare token"))
        .arg(
            Arg::new("fingerprint")
                .long("fingerprint")
                .help("Print sha256:<hex> of the credential instead of the credential, to tell whether two sources hold one value; with --json, {fingerprint}")
                .action(ArgAction::SetTrue),
        )
        .arg(verbose_arg())
}

fn build_console_command() -> Command {
    Command::new("console")
        .about("Assume the profile's role and open the AWS console in the browser")
        .long_about(
            "Assume the profile's role and open the AWS console in the browser.\n\n\
             The sign-in URL goes to the browser only: for 15 minutes, whoever opens\n\
             it is signed in with the role, so stderr never repeats it. For a browser\n\
             on another machine, --no-browser prints the URL on stdout instead of\n\
             opening it; an agent's run is refused that. Without --readonly, its run\n\
             asks the person at this Mac first.",
        )
        .arg(profile_arg(
            "AWS profile in ~/.aws",
            ProfileScope::Aws,
        ))
        .arg(readonly_arg())
        .arg(
            Arg::new("no-browser")
                .long("no-browser")
                .help("Print the sign-in URL on stdout instead of opening the browser; the URL is a credential")
                .action(ArgAction::SetTrue),
        )
}

fn build_status_command() -> Command {
    Command::new("status")
        .arg(
            Arg::new("kind")
                .long("kind")
                .value_parser(super::client::ClientKind::values())
                .help("List what one JSON client has configured: data workspaces, databases or S3 connections"),
        )
        .arg(
            Arg::new("only")
                .long("only")
                .value_name("KIND")
                .value_parser(super::commands::status::StatusRowKind::selectable_values())
                // --kind is a different command, and silently dropping this
                // flag there would be worse than refusing the pair.
                .conflicts_with("kind")
                .help("Only rows of this kind (databases: --kind db)"),
        )
        .about(
            "List AWS profiles, [auth.*] sources and [api.*] profiles with their state; no network",
        )
        .arg(
            Arg::new("profile")
                .value_name("PROFILE")
                .help("Only this profile, source or API")
                .add(ArgValueCandidates::new(|| {
                    completion::profiles(ProfileScope::All)
                })),
        )
        .arg(
            Arg::new("ready")
                .long("ready")
                .action(ArgAction::SetTrue)
                .conflicts_with_all(["kind", "only", "profile"])
                .help("Say whether each source can be used right now (ready, will_prompt, needs_human, misconfigured) and what a person runs when not"),
        )
        .args(json_args("Print one JSON array (with --ready, one JSON document)"))
}

fn build_logout_command() -> Command {
    Command::new("logout")
        .about("Remove the cached MFA session (AWS), or the stored token and pasted key ([auth.*])")
        .arg(
            Arg::new("profile")
                .value_name("PROFILE")
                .help("AWS profile in ~/.aws, or an [auth.*] source in config.toml")
                .add(ArgValueCandidates::new(|| {
                    completion::profiles(ProfileScope::All)
                }))
                .required_unless_present("all")
                .conflicts_with("all"),
        )
        .arg(
            Arg::new("all")
                .long("all")
                .help("Remove the MFA session of every profile and the token of every source; pasted keys stay and are named")
                .action(ArgAction::SetTrue),
        )
}

/// Shell name positional argument (zsh or Bash)
fn build_shell_arg() -> Arg {
    Arg::new("shell")
        .help("Shell type")
        .value_name("SHELL")
        .value_parser(["zsh", "bash"])
        .required(true)
}

fn build_init_command() -> Command {
    Command::new("init")
        .about("Print Bash or zsh integration (e.g. eval \"$(kurama init zsh)\")")
        .arg(build_shell_arg())
        .arg(
            Arg::new("completion-only")
                .long("completion-only")
                .action(ArgAction::SetTrue)
                .help("Print only the completion function, for a completer kept in fpath"),
        )
}

fn build_agent_command() -> Command {
    Command::new("agent")
        .arg(
            Arg::new("topic")
                .value_name("TOPIC")
                .value_parser(super::commands::agent::AgentPage::parser())
                .conflicts_with("skill")
                .help("One chapter; the name of a command finds the one about it"),
        )
        .args(json_args("Print the catalog of every subcommand as JSON; with data, db or s3, the operations and the request of that command"))
        .about("Print the guide for agents and scripts: a first page with an example of each task, or one chapter")
        .long_about(
            "Print the guide for agents and scripts: a first page with the rules, an example of\n\
             each task and the list of the chapters; with a TOPIC, that chapter. It is\n\
             docs/agents/kurama/, embedded, so it describes this binary. Reads no\n\
             configuration.\n\n\
             --skill prints an Agent Skill (SKILL.md) that tells an agent to read the guide\n\
             first. `kurama agent install` writes it, and one Skill per [api.*] with a\n\
             description, under ~/.claude/skills.",
        )
        .arg(
            Arg::new("skill")
                .long("skill")
                .conflicts_with_all(["json", "jq"])
                .help("Print the Agent Skill (SKILL.md) that points at the guide instead")
                .action(ArgAction::SetTrue),
        )
        .args_conflicts_with_subcommands(true)
        .subcommand(
            Command::new("install")
                .about("Write kurama's Agent Skill and one per [api.*] with a description under ~/.claude/skills")
                .long_about(
                    "Write kurama's Agent Skill (what `agent --skill` prints) as kurama/SKILL.md and,\n\
                     for each [api.*] with openapi, discovery or graphql, what `api <name> --skill`\n\
                     prints as kurama-api-<name>/SKILL.md, under ~/.claude/skills or --dir. A file\n\
                     that already holds the same bytes is not touched, one that differs is replaced,\n\
                     and nothing else is written or removed. An API without a description, or whose\n\
                     description cannot be loaded, is skipped with the reason. Descriptions load as\n\
                     `api --skill` loads them: the cached copy, fetched when missing or due. Prints\n\
                     one row per Skill: written, unchanged or skipped.",
                )
                .arg(
                    Arg::new("dir")
                        .long("dir")
                        .value_name("DIR")
                        .value_hint(clap::ValueHint::DirPath)
                        .value_parser(clap::value_parser!(std::path::PathBuf))
                        .help("Where the Skill directories go (default ~/.claude/skills)"),
                )
                .arg(
                    Arg::new("offline")
                        .long("offline")
                        .action(ArgAction::SetTrue)
                        .help("Read descriptions from the cache only; fetch nothing"),
                )
                .arg(
                    Arg::new("dry-run")
                        .long("dry-run")
                        .action(ArgAction::SetTrue)
                        .help("Report what would be written and write nothing; descriptions are read from the cache only, as with --offline"),
                )
                .args(json_args("Print one JSON document")),
        )
}

/// Hidden: the architecture tests (ARCH-047) and `.github/changelog-check.sh`
/// read it; a person or an agent has `--help` and `kurama agent`.
fn build_inventory_command() -> Command {
    Command::new("inventory")
        .hide(true)
        .about("Print the commands, options, config keys and enum values this binary has, as JSON")
        .long_about(
            "Print what this binary has, as one JSON document: every command and option\n\
             (from the clap definition), every config.toml key with its kind and the values\n\
             an enum key accepts (from the config types), the secret reference schemes and\n\
             the JSON client kinds. Reads no configuration and no AWS environment. It is what\n\
             the verification cases and the changelog check are held to.",
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_visibility_tracks_analytics_and_db_is_independent() {
        let command = build_command();
        assert_eq!(
            command.find_subcommand("data").unwrap().is_hide_set(),
            !cfg!(feature = "analytics")
        );
        assert!(!command.find_subcommand("db").unwrap().is_hide_set());
    }

    /// SQL starts with a comment, a number is negative, a log line has dashes.
    #[test]
    fn a_free_text_that_starts_with_a_hyphen_is_a_value() {
        for (command, option) in [
            ("db", "query"),
            ("db", "execute"),
            ("db", "param"),
            ("data", "query"),
            ("s3", "search"),
            ("s3", "search-content"),
        ] {
            let args = ["kurama", command, "name", &format!("--{option}"), "-- x"];
            let parsed = build_command().try_get_matches_from(args);
            let parsed = parsed.unwrap_or_else(|error| panic!("{command} --{option}: {error}"));
            let (_, given) = parsed.subcommand().unwrap();
            assert_eq!(given.get_one::<String>(option).unwrap(), "-- x");
        }
    }

    #[test]
    fn inventory_is_hidden_and_takes_nothing() {
        let command = build_command();
        let inventory = command.find_subcommand("inventory").unwrap();
        assert!(inventory.is_hide_set());
        assert_eq!(inventory.get_arguments().count(), 0);
    }

    #[test]
    fn exec_command_keeps_path_completion_after_the_double_dash() {
        let command = build_command();
        let exec = command.find_subcommand("exec").unwrap();
        let command = exec
            .get_arguments()
            .find(|argument| argument.get_id().as_str() == "command")
            .unwrap();
        assert_eq!(command.get_value_hint(), clap::ValueHint::AnyPath);
    }
}
