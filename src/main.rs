//! The binary: parse the command line, run it, and on failure print one `error[CODE]` line and exit with its code.

use std::process::ExitCode;

use kurama::domain::functions::terminal_text::one_line;
use kurama::{
    ClientInvocation, ErrorCode, FILTER_PROCESS, ZshCompletion, add_usage_tip, asks_json,
    build_command, build_completed_command, classify_invocation, explain_inherited_mark,
    forget_libpq_variables, run, run_filter_process, run_to_the_end,
};

fn main() -> ExitCode {
    if std::env::args_os()
        .nth(1)
        .is_some_and(|arg| arg == FILTER_PROCESS)
    {
        run_filter_process();
        return ExitCode::SUCCESS;
    }
    if std::env::var_os("COMPLETE").is_some() {
        let mut completion = clap_complete::CompleteEnv::with_factory(build_completed_command)
            .bin("kurama")
            .shells(clap_complete::env::Shells(&[
                &ZshCompletion,
                &clap_complete::env::Bash,
            ]));
        if let Ok(binary) = std::env::current_exe() {
            completion = completion.completer(binary.to_string_lossy().into_owned());
        }
        completion.complete();
    }
    run_command()
}

fn run_command() -> ExitCode {
    // Parse first so `--help`, argument errors and shell integration output
    // never depend on configuration or the AWS environment.
    let args: Vec<_> = std::env::args_os().collect();
    // A JSON client, and any subcommand with the JSON error contract run with
    // `--json`, answers its own usage failures, with its own code, before clap
    // prints the help text meant for a person.
    let client = classify_invocation(&args);
    let has_json_errors = client.is_some();
    let reports_usage = client.as_ref().is_some_and(|client| client.reports_usage());
    let matches = match build_command().try_get_matches_from(args) {
        Ok(matches) => matches,
        Err(error) if reports_usage && error.use_stderr() => {
            let ClientInvocation { kind, json } = client.expect("a client was classified");
            let code = kind.usage_code();
            let message = ErrorCode::usage_message(&error, kind.as_str());
            if json {
                eprintln!("{}", code.json_error(&message, kind.usage_hint()));
            } else {
                eprintln!("error[{code}]: {message}");
            }
            return ExitCode::from(code.exit_code());
        }
        Err(error) => add_usage_tip(error).exit(),
    };

    let client_json = has_json_errors && asks_json(&matches);

    // The command of `exec` gets the environment as it is.
    if matches.subcommand_name() != Some("exec") {
        forget_libpq_variables();
    }

    run_to_the_end(async {
        match run(&matches).await {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                // One greppable line per failure: `error[CODE]: outer: inner: root`.
                let code = ErrorCode::classify(&error);
                if client_json {
                    eprintln!("{}", code.json_error_with_context(&error));
                    return ExitCode::from(code.exit_code());
                }
                let message = one_line(&format!("{error:#}"));
                eprintln!("error[{code}]: {message}");
                if let Some(hint) = code.hint(&error) {
                    // What the policy refuses, a person agrees to, and no agent
                    // needs to read what would end it.
                    let mark = match code {
                        ErrorCode::AgentPolicyDenied => String::new(),
                        _ => explain_inherited_mark(),
                    };
                    eprintln!("hint: {}{mark}", one_line(&hint));
                }
                ExitCode::from(code.exit_code())
            }
        }
    })
}
