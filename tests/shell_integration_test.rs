//! `eval "$(kurama init zsh)"` runs at every shell startup, so the command
//! must succeed without valid configuration and must keep stderr silent.

use std::process::Command;

fn init_zsh() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_kurama"));
    command.args(["init", "zsh"]);
    command
}

#[test]
fn init_zsh_ignores_broken_config_and_aws_environment() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("config.toml");
    std::fs::write(&config, "[aws.session_cache]\nduration = 1\n").unwrap();

    let output = init_zsh()
        .env("KURAMA_CONFIG_PATH", &config)
        .env("AWS_ACCESS_KEY_ID", "AKIATEST")
        .output()
        .unwrap();

    assert!(output.status.success());
    assert!(
        output.stderr.is_empty(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("kurama() {"));
    // The wrapper calls the binary that printed it, so a development build
    // can be tried with `eval "$(target/debug/kurama init zsh)"`.
    assert!(stdout.contains(env!("CARGO_BIN_EXE_kurama")));
}

#[cfg(target_os = "macos")]
#[test]
fn init_zsh_defines_function_and_completion_when_evaluated() {
    let script = String::from_utf8(init_zsh().output().unwrap().stdout).unwrap();

    let output = Command::new("zsh")
        .args([
            "-fc",
            // Some options of the person change how the script is parsed.
            "autoload -Uz compinit; compinit -D; setopt sh_glob; eval \"$KURAMA_INIT\"; \
             whence -w kurama _kurama; print -r -- \"completer=${_comps[kurama]}\"",
        ])
        .env("KURAMA_INIT", script)
        .output()
        .unwrap();

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("kurama: function"), "{stdout}");
    assert!(stdout.contains("_kurama: function"), "{stdout}");
    assert!(stdout.contains("completer=_kurama"), "{stdout}");
}

#[test]
fn init_bash_completes_and_sources_exports_without_leaving_a_script() {
    let dir = tempfile::tempdir().unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_kurama"))
        .args(["init", "bash"])
        .output()
        .unwrap();
    assert!(output.status.success() && output.stderr.is_empty());
    let result = Command::new("bash")
        .env_clear()
        .env("HOME", dir.path())
        .env("TMPDIR", dir.path())
        .env("PATH", "/usr/bin:/bin")
        .env("KURAMA_INIT", String::from_utf8(output.stdout).unwrap())
        .args([
            "--noprofile",
            "--norc",
            "-c",
            r#"
            set -eu
            eval "$KURAMA_INIT"
            # `set -e` of Bash 3.2 does not see a `[[ ]]` that fails.
            complete -p kurama
            COMP_WORDS=(kurama sta)
            COMP_CWORD=1
            _kurama
            [[ ${COMPREPLY[0]} == status ]] || exit 1
            compopt() { asked="$*"; }
            COMP_WORDS=(kurama api "")
            COMP_CWORD=2
            _kurama
            [[ $asked == "-o default" && ${#COMPREPLY[@]} == 0 ]] || exit 1
            COMP_WORDS=(kurama agent install --dir = x)
            COMP_CWORD=5
            _kurama
            [[ $asked == "-o dirnames" && ${#COMPREPLY[@]} == 0 ]] || exit 1
            unset -f compopt
            _kurama
            COMP_CWORD=2
            COMP_WORDS=(kurama data --que)
            _kurama
            [[ ${COMPREPLY[*]} == --query ]] || exit 1
            export AWS_ACCESS_KEY_ID=test
            kurama unset
            [[ -z ${AWS_ACCESS_KEY_ID+x} ]] || exit 1
            rc=0
            kurama --unknown-option 2>/dev/null || rc=$?
            [[ $rc == 2 ]] || exit 1
            ! compgen -G "$TMPDIR/kurama_env.*"
        "#,
        ])
        .output()
        .unwrap();
    assert!(result.status.success(), "{result:?}");
}

/// A shell that was open before an update still has the script of the older
/// kurama, which would insert the word `directories`.
#[test]
fn a_script_that_knows_no_path_marker_gets_none() {
    let home = tempfile::tempdir().unwrap();
    std::fs::create_dir(home.path().join("docs")).unwrap();
    let complete = |knows_paths: bool| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_kurama"));
        command
            .env_clear()
            .env("HOME", home.path())
            .current_dir(home.path())
            .env("COMPLETE", "zsh")
            .env("_CLAP_COMPLETE_INDEX", "4")
            .args(["--", "kurama", "agent", "install", "--dir", ""]);
        if knows_paths {
            command.env("KURAMA_COMPLETION_PATHS", "shell");
        }
        String::from_utf8(command.output().unwrap().stdout).unwrap()
    };
    assert_eq!(complete(true), "\tdirectories");
    assert_eq!(complete(false), ".\ndocs/");
}
