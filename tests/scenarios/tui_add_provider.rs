//! Runtime verification scenarios of the dialog that adds a provider on the
//! home screen: what `kurama preset setup` writes, without its options.
//! `tests/scenarios/main.rs` holds the naming rule and what each scenario
//! writes.

use std::os::unix::fs::PermissionsExt;

use crate::support::tui::{self, Key};
use crate::support::{OnePassword, Scenario};

/// What the first run of a person has: a comment of their own, no section.
/// The scenarios' `PATH` has no `op`.
const NOTHING_CONFIGURED: &str = "# my own note\n[onepassword]\nenabled = false\n";

const GITHUB_REFERENCE: &str = "aws-secrets://dev/kurama-github/credential";

/// An API of the person's own under the name the preset would take.
const TAKEN_CONFIG: &str = "\
[onepassword]
enabled = false

[api.github]
base_url = \"{server}/api\"
";

#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn tui_adds_a_provider_from_a_preset() {
    // Nothing leaves the machine: the description of the new API is asked of
    // a proxy that is not there, which says that Enter opened its explorer.
    let mut t = tui::launch(
        Scenario::tui("tui_adds_a_provider_from_a_preset")
            .without_aws_files()
            .with_config(NOTHING_CONFIGURED)
            .with_token_store()
            .with_env("HTTPS_PROXY", "http://127.0.0.1:1"),
        tui::SMALL,
    );
    t.wait_for("No AWS profiles yet.")
        .expect_text("Auth and API list the")
        .key(Key::Char('2'))
        .wait_for("Providers you can connect")
        .expect_row_with(&["▸", "auth", "github", "GitHub REST API"])
        .expect_footer_contains("Enter set up")
        .key(Key::Char('3'))
        .wait_for("Providers you can connect")
        .expect_row_with(&["▸", "api", "github"])
        .snapshot("offers")
        .key(Key::Enter)
        .wait_for("Add github")
        .expect_text("https://github.com/settings/personal-access-tokens/new")
        // Neither store is there to give an example of.
        .expect_text("needs the 1Password CLI (op)")
        .expect_no_text("op item create")
        .expect_footer_contains("Enter continue  Esc back")
        .snapshot("question")
        .type_text(GITHUB_REFERENCE)
        .expect_text(GITHUB_REFERENCE)
        .key(Key::Enter)
        .wait_for("Enter adds this to")
        .expect_text("[auth.github]")
        .expect_text(&format!("token = \"{GITHUB_REFERENCE}\""))
        .expect_footer_contains("Enter write it  Esc back")
        .snapshot("preview");
    let before = t.config_file();
    t.check(
        "the preview wrote nothing",
        before == NOTHING_CONFIGURED,
        "",
    )
    .key(Key::Enter)
    .wait_for("Added. Enter opens the explorer")
    .wait_for("APIs (1)")
    .expect_row_with(&["▸", "api", "github", "not_checked"])
    .snapshot("added");
    let after = t.config_file();
    t.check(
        "the sections follow what the file had",
        after.starts_with(NOTHING_CONFIGURED)
            && after.contains(&format!(
                "[auth.github]\nkind = \"token\"\ntoken = \"{GITHUB_REFERENCE}\"\n"
            ))
            && after.contains("\n[api.github]\n"),
        after.clone(),
    )
    .key(Key::Enter)
    .wait_for("raw.githubusercontent.com")
    .snapshot("enter")
    .key(Key::Esc)
    .key(Key::Char('q'))
    .wait_for("APIs (1)");
    let mut v = t.quit();
    v.expect_exit_code(0)
        .expect_sts_actions(&[])
        .expect_op_calls(0)
        .expect_token_grants(&[])
        .expect_files_written(&["kurama-config.toml"]);
    v.finish();
}

#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn tui_adding_an_oauth_provider_ends_on_its_login() {
    // With a source configured the providers are behind `a`; 1Password is
    // there, and is named without being asked.
    let mut t = tui::launch(
        Scenario::tui("tui_adding_an_oauth_provider_ends_on_its_login")
            .onepassword(OnePassword::Enabled)
            .with_token_store()
            .with_extra_config("[api.own]\nbase_url = \"{server}/api\"\n"),
        tui::SMALL,
    );
    t.wait_for("Profiles (3)")
        .key(Key::Char('3'))
        .wait_for("APIs (1)")
        .expect_footer_contains("a add provider")
        .key(Key::Char('a'))
        .wait_for("Add a provider")
        .type_text("sheets")
        .wait_for("add google-sheets")
        .snapshot("choose")
        .key(Key::Enter)
        .wait_for("client_id: the OAuth client ID")
        .expect_text("console.cloud.google.com/apis/credentials")
        .expect_text("apis/library/sheets.googleapis.com")
        .expect_text("Desktop app")
        .snapshot("client_id")
        // Typed like any other character, not a command of the screen.
        .type_text("q:id")
        .key(Key::Enter)
        .wait_for("client_secret: where it is kept")
        .expect_text("op item create")
        .expect_text("op://<vault>/kurama-google/client_secret")
        .expect_text("aws-ssm://default/kurama-google/client_secret")
        .snapshot("client_secret")
        .type_text("op://Agent/kurama-google/client_secret")
        .key(Key::Enter)
        .wait_for("Enter adds this to")
        .expect_text("client_id = \"q:id\"")
        .snapshot("preview")
        .key(Key::Enter)
        .wait_for("Added. Enter runs kurama login google")
        .expect_row_with(&["▸", "auth", "google", "none"])
        .snapshot("added")
        .key(Key::Char('3'))
        .expect_row_with(&["▸", "api", "google-sheets"]);
    let mut v = t.quit();
    v.expect_exit_code(0)
        .expect_sts_actions(&[])
        .expect_op_calls(0)
        .expect_token_grants(&[])
        .expect_files_written(&["kurama-config.toml"]);
    v.finish();
}

#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn tui_a_cancelled_provider_setup_writes_nothing() {
    // One step back at a time, each with what was typed there.
    let mut t = tui::launch(
        Scenario::tui("tui_a_cancelled_provider_setup_writes_nothing")
            .with_extra_config("[api.own]\nbase_url = \"{server}/api\"\n"),
        tui::STANDARD,
    );
    t.wait_for("Profiles (3)")
        .key(Key::Ctrl('k'))
        .wait_for("Go to or run")
        .type_text("add jira")
        .wait_for("▸ kurama   add jira")
        .key(Key::Enter)
        .wait_for("secret: where it is kept")
        .type_text("aws-ssm://dev/jira")
        .key(Key::Enter)
        .wait_for("site: ")
        .type_text("acme")
        .key(Key::Enter)
        .wait_for("email: ")
        .type_text("me@example.com")
        .key(Key::Enter)
        .wait_for("Enter adds this to")
        .expect_text("https://acme.atlassian.net")
        .key(Key::Esc)
        .wait_for("email: ")
        .expect_text("> me@example.com")
        .key(Key::Esc)
        .wait_for("site: ")
        .expect_text("> acme")
        .key(Key::Esc)
        .wait_for("secret: where it is kept")
        .expect_text("> aws-ssm://dev/jira")
        .key(Key::Esc)
        .wait_for("Go to or run")
        .expect_text("> add jira")
        .key(Key::Esc)
        .wait_for("Profiles (3)")
        .expect_no_text("Go to or run");
    let mut v = t.quit();
    v.expect_exit_code(0)
        .expect_sts_actions(&[])
        .expect_op_calls(0)
        .expect_token_grants(&[])
        .expect_no_files_written();
    v.finish();
}

#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn tui_adding_a_provider_refuses_a_literal_secret() {
    const LITERAL: &str = "ghp_typed_by_mistake";
    let mut t = tui::launch(
        Scenario::tui("tui_adding_a_provider_refuses_a_literal_secret")
            .without_aws_files()
            .with_config(NOTHING_CONFIGURED)
            .with_env("RUST_LOG", "trace"),
        tui::SMALL,
    );
    t.wait_for("No AWS profiles yet.")
        .key(Key::Char('2'))
        .wait_for("Providers you can connect")
        .key(Key::Enter)
        .wait_for("secret: where it is kept")
        .type_text(LITERAL)
        .key(Key::Enter)
        .wait_for("must be a secret reference, not the value itself")
        .expect_no_text(LITERAL)
        .snapshot("refused")
        .key(Key::Esc)
        .wait_for("Providers you can connect")
        .key(Key::Enter)
        .wait_for("secret: where it is kept")
        .expect_no_text(LITERAL)
        .expect_no_text("must be a secret reference");
    t.key(Key::Esc);
    let mut v = t.quit();
    // The logs the screen held back come out here.
    v.expect_stdout_contains("DEBUG")
        .expect_stdout_excludes(LITERAL)
        .expect_exit_code(0)
        .expect_op_calls(0)
        .expect_no_files_written();
    v.finish();
}

#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn tui_adding_a_provider_asks_for_another_name_for_a_taken_one() {
    let mut t = tui::launch(
        Scenario::tui("tui_adding_a_provider_asks_for_another_name_for_a_taken_one")
            .with_config(TAKEN_CONFIG)
            .with_token_store(),
        tui::SMALL,
    );
    t.wait_for("Profiles (3)")
        .key(Key::Ctrl('k'))
        .wait_for("Go to or run")
        .type_text("add github")
        .wait_for("▸ kurama   add github ")
        .key(Key::Enter)
        .wait_for("[api.github] is already in")
        .expect_text("> github")
        .snapshot("taken")
        .type_text(" 2")
        .key(Key::Enter)
        .wait_for("a name is letters, digits, - and _")
        .key(Key::Backspace)
        .key(Key::Backspace)
        .type_text("-work")
        .key(Key::Enter)
        .wait_for("secret: where it is kept")
        .type_text("op://Agent/kurama-github/credential")
        .key(Key::Enter)
        .wait_for("Enter adds this to")
        .key(Key::Enter)
        .wait_for("Added. ")
        .expect_row_with(&["api", "github-work"]);
    let config = t.config_file();
    t.check(
        "the section that was there stays and the new one has the other name",
        config.matches("[api.github]\n").count() == 1
            && config.contains("[api.github-work]\n")
            && config.contains("[auth.github]\n"),
        config.clone(),
    );
    let mut v = t.quit();
    v.expect_exit_code(0)
        .expect_op_calls(0)
        .expect_files_written(&["kurama-config.toml"]);
    v.finish();
}

#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn tui_adding_a_provider_survives_an_unwritable_configuration() {
    let mut t = tui::launch(
        Scenario::tui("tui_adding_a_provider_survives_an_unwritable_configuration")
            .without_aws_files()
            .with_config(NOTHING_CONFIGURED)
            .with_token_store(),
        tui::SMALL,
    );
    t.wait_for("No AWS profiles yet.")
        .key(Key::Char('2'))
        .wait_for("Providers you can connect")
        .key(Key::Enter)
        .wait_for("secret: where it is kept")
        .type_text(GITHUB_REFERENCE)
        .key(Key::Enter)
        .wait_for("Enter adds this to");
    let directory = t.config_path().parent().unwrap().to_path_buf();
    let set_mode =
        |mode| std::fs::set_permissions(&directory, std::fs::Permissions::from_mode(mode)).unwrap();
    set_mode(0o500);
    t.key(Key::Enter)
        .wait_for("CONFIG_WRITE_FAILED")
        .expect_text("Permission denied")
        .expect_footer_contains("Enter try again  Esc back")
        .snapshot("failed");
    set_mode(0o700);
    let unchanged = t.config_file() == NOTHING_CONFIGURED;
    t.check("the failed save changed nothing", unchanged, "")
        .key(Key::Enter)
        .wait_for("Enter adds this to")
        .key(Key::Enter)
        .wait_for("Added. Enter opens the explorer");
    let mut v = t.quit();
    v.expect_exit_code(0)
        .expect_op_calls(0)
        .expect_files_written(&["kurama-config.toml"]);
    v.finish();
}
