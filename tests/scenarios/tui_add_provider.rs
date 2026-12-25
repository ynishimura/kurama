//! Runtime verification scenarios of the dialog that connects a provider on the
//! home screen: what `kurama preset setup` writes, without its options.
//! `tests/scenarios/main.rs` holds the naming rule and what each scenario
//! writes.

use std::os::unix::fs::PermissionsExt;

use crate::support::tui::{self, Key};
use crate::support::{LIMITED_KEY, OnePassword, PASTED_KEY, REFUSED_KEY, Scenario, THROTTLED_KEY};

/// What the first run of a person has: a comment of their own, no section,
/// and line endings only a file that is not written anew keeps.
/// The scenarios' `PATH` has no `op`.
const NOTHING_CONFIGURED: &str = "# my own note\r\n[onepassword]\r\nenabled = false\r\n";

const GITHUB_REFERENCE: &str = "aws-secrets://dev/kurama-github/credential";

/// GitHub with the account of the person's own.
const TAKEN_CONFIG: &str = "\
[onepassword]
enabled = false

[auth.github]
kind = \"token\"
token = \"op://Agent/kurama-github/credential\"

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
    t.wait_for("Nothing is connected yet.")
        .expect_row_with(&["▸", "+", "aws"])
        .key(Key::Down)
        .expect_row_with(&["▸", "+", "api", "github", "GitHub REST API"])
        .expect_footer_contains("Enter connect")
        .snapshot("offers")
        .key(Key::Enter)
        .wait_for("Connect github")
        .expect_text("https://github.com/settings/personal-access-tokens/new")
        // Neither 1Password nor AWS is there to give an example of.
        .expect_text("Paste the token.")
        .expect_no_text("1Password")
        .expect_no_text("op://")
        .expect_footer_contains("Enter continue  Esc back")
        .snapshot("question")
        .type_text(GITHUB_REFERENCE)
        .wait_for(GITHUB_REFERENCE)
        .key(Key::Enter)
        .wait_for("Ctrl-S writes this to")
        .expect_text("[auth.github]")
        .expect_text(&format!("token = \"{GITHUB_REFERENCE}\""))
        .expect_footer_contains("^S write it  Esc back")
        .snapshot("preview");
    let before = t.config_file();
    t.check(
        "the preview wrote nothing",
        before == NOTHING_CONFIGURED,
        "",
    )
    .key(Key::Ctrl('s'))
    .wait_for("Saved. Enter opens the explorer")
    .wait_for("What you can use (1)")
    .expect_row_with(&["▸", "api", "github"])
    .expect_no_text("not_checked")
    .expect_no_text("GitHub REST API")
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
    .wait_for("What you can use (1)")
    .expect_row_with(&["▸", "api", "github"]);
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
fn tui_a_pasted_key_connects_a_provider() {
    let mut t = tui::launch(
        Scenario::pasting_a_key("tui_a_pasted_key_connects_a_provider")
            .with_config(NOTHING_CONFIGURED),
        tui::SMALL,
    );
    t.wait_for("Nothing is connected yet.")
        .key(Key::Down)
        .expect_row_with(&["▸", "+", "api", "github"])
        .key(Key::Enter)
        .wait_for("Paste the token")
        .expect_text("https://github.com/settings/personal-access-tokens/new")
        .expect_text("login keychain")
        .snapshot("question")
        .type_text(PASTED_KEY)
        .wait_for(&"•".repeat(PASTED_KEY.len()))
        .snapshot("dots")
        .key(Key::Enter)
        .wait_for("Ctrl-S")
        .expect_text("api.github.com")
        .expect_text("token = \"keychain://github\"")
        .snapshot("preview");
    let before = t.config_file();
    t.check(
        "the preview wrote nothing",
        before == NOTHING_CONFIGURED,
        "",
    )
    .key(Key::Ctrl('s'))
    .wait_for("Connected. Enter opens the explorer")
    .wait_for("What you can use (1)")
    .expect_row_with(&["▸", "api", "github", "ready"])
    .snapshot("connected");
    let after = t.config_file();
    t.check(
        "config.toml holds the reference",
        after.contains("[auth.github]\nkind = \"token\"\ntoken = \"keychain://github\"\n"),
        after,
    )
    .key(Key::Char('q'));
    let mut v = t.exit_then_run(&[&["api", "github", "/user"]]);
    let bearer = format!("Bearer {PASTED_KEY}");
    for run in [0, 1] {
        v.keyed_run(run, "a read with the key", |v| {
            v.expect_exit_code(0).expect_api_calls(1, Some(&bearer))
        });
    }
    let path = v.observed.runs[0].api_calls[0].path.clone();
    v.check(
        "the key is proved at the provider's host",
        path == "/api/api.github.com/user",
        path,
    )
    .expect_pasted_keys(&["github"])
    .expect_op_calls(0)
    .expect_files_written(&["kurama-config.toml", "pasted-keys.json"]);
    v.finish();
}

#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn tui_a_refused_key_is_asked_for_again() {
    let mut t = tui::launch(
        Scenario::pasting_a_key("tui_a_refused_key_is_asked_for_again")
            .with_config(NOTHING_CONFIGURED),
        tui::SMALL,
    );
    t.wait_for("Nothing is connected yet.")
        .key(Key::Ctrl('k'))
        .wait_for("Go to or run")
        .type_text("connect jira")
        .wait_for("▸ kurama   connect jira")
        .key(Key::Enter)
        .wait_for("Paste the token")
        // The Enter of the paste answers the question.
        .type_text(&format!(" {REFUSED_KEY}\r"))
        .wait_for("site: ")
        .type_text("acme")
        .key(Key::Enter)
        .wait_for("email: ")
        .type_text("me@example.com")
        .key(Key::Enter)
        .wait_for("Ctrl-S")
        .key(Key::Ctrl('s'))
        .wait_for("acme.atlassian.net refused that token (HTTP 401)")
        .expect_text("--offline")
        .expect_no_text("•")
        .snapshot("refused")
        // The other answers are still there.
        .type_text(PASTED_KEY)
        .key(Key::Enter)
        .wait_for("site: ")
        .expect_text("> acme")
        .key(Key::Esc)
        .wait_for("Paste the token")
        .key(Key::Esc)
        .wait_for("Go to or run")
        .key(Key::Esc);
    let mut v = t.quit();
    v.expect_exit_code(0)
        .expect_pasted_keys(&[])
        .expect_no_files_written();
    v.finish();
}

/// What a trial says besides yes and no: nothing of the key, which is not kept
/// then, and that the key is known and may not do this read, which is no
/// reason to refuse it.
#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn tui_a_key_is_kept_when_the_provider_knows_it() {
    let mut t = tui::launch(
        Scenario::pasting_a_key("tui_a_key_is_kept_when_the_provider_knows_it")
            .with_config(NOTHING_CONFIGURED)
            .with_pasted_key("github"),
        tui::SMALL,
    );
    t.wait_for("Nothing is connected yet.")
        .key(Key::Down)
        .key(Key::Enter)
        .wait_for("Paste the token")
        .paste_text(THROTTLED_KEY)
        .key(Key::Enter)
        .wait_for("A token is kept for 'github' already; the one you paste takes its")
        .expect_footer_contains("try the key, then write")
        .key(Key::Ctrl('s'))
        .wait_for("HTTP 429")
        .expect_text("nothing was kept")
        .expect_text("kurama preset setup github --offline")
        .snapshot("not tried")
        .expect_pasted_key_is("github", PASTED_KEY)
        .key(Key::Esc)
        .wait_for("Paste the token")
        .key(Key::Ctrl('u'))
        .paste_text(LIMITED_KEY)
        .key(Key::Enter)
        .wait_for("Ctrl-S")
        .key(Key::Ctrl('s'))
        .wait_for("Saved. api.github.com knows the token")
        .expect_text("(HTTP 403)")
        .snapshot("limited")
        .expect_pasted_key_is("github", LIMITED_KEY)
        .key(Key::Esc)
        .wait_for("What you can use (1)");
    let mut v = t.quit();
    v.expect_exit_code(0)
        .expect_pasted_keys(&["github"])
        .expect_files_written(&["kurama-config.toml", "pasted-keys.json"]);
    v.finish();
}

/// Copied with a line below it, or with the character of an arrow key.
#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn tui_a_line_end_in_a_paste_is_no_answer() {
    let mut t = tui::launch(
        Scenario::pasting_a_key("tui_a_line_end_in_a_paste_is_no_answer")
            .with_config(NOTHING_CONFIGURED),
        tui::SMALL,
    );
    t.wait_for("Nothing is connected yet.")
        // On the list by mistake: its characters are no keys.
        .paste_text("q3?\n")
        .key(Key::Ctrl('k'))
        .wait_for("Go to or run")
        // The line end of what was copied opens nothing.
        .paste_text("connect jira\n")
        .wait_for("▸ kurama   connect jira")
        .expect_text("Go to or run")
        .key(Key::Enter)
        .wait_for("Paste the token")
        .paste_text(&format!("{PASTED_KEY}\nacme\n"))
        .wait_for(&"•".repeat(PASTED_KEY.len() + 5))
        .expect_no_text("site: ")
        .key(Key::Enter)
        .wait_for("it is more than one line: copy the key alone")
        .expect_no_text("•")
        .paste_text(&format!("{PASTED_KEY}\x1bOA"))
        .key(Key::Enter)
        .wait_for("it holds U+001B")
        .paste_text(&format!("  {PASTED_KEY}\n"))
        .key(Key::Enter)
        .wait_for("site: ")
        .key(Key::Esc)
        .key(Key::Esc)
        .key(Key::Esc);
    let mut v = t.quit();
    v.expect_exit_code(0)
        .expect_pasted_keys(&[])
        .expect_no_files_written();
    v.finish();
}

#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn tui_adding_an_oauth_provider_ends_on_its_login() {
    // `a` lists the providers from any row and tab; 1Password is
    // there, and is named without being asked.
    let mut t = tui::launch(
        Scenario::tui("tui_adding_an_oauth_provider_ends_on_its_login")
            .onepassword(OnePassword::Enabled)
            .with_token_store()
            .with_extra_config("[api.own]\nbase_url = \"{server}/api\"\n"),
        tui::SMALL,
    );
    t.wait_for("What you can use (4)")
        .key(Key::Char('3'))
        .wait_for("APIs (1)")
        .key(Key::Down)
        .expect_row_with(&["▸", "+", "api", "github"])
        .expect_footer_contains("a connect more")
        .key(Key::Char('a'))
        .wait_for("Go to or run")
        .expect_text("> connect ")
        .type_text("sheets")
        .wait_for("connect google-sheets")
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
        .wait_for("Paste the client secret.")
        .expect_text("op://<vault>/kurama-google/client_secret")
        .expect_text("aws-ssm://default/kurama-google/client_secret")
        .snapshot("client_secret")
        .type_text("op://Agent/kurama-google/client_secret")
        .key(Key::Enter)
        .wait_for("Ctrl-S writes this to")
        .expect_text("client_id = \"q:id\"")
        .snapshot("preview")
        .key(Key::Ctrl('s'))
        .wait_for("Saved. Enter logs in, then explores it")
        .wait_for("APIs (2)")
        .expect_row_with(&["▸", "api", "google-sheets", "needs login"])
        .snapshot("added")
        .key(Key::Char('2'))
        .wait_for("Auth sources (1)")
        .expect_row_with(&["▸", "auth", "google", "needs login"]);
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
    t.wait_for("What you can use (4)")
        .key(Key::Ctrl('k'))
        .wait_for("Go to or run")
        .type_text("connect jira")
        .wait_for("▸ kurama   connect jira")
        .key(Key::Enter)
        .wait_for("Paste the token.")
        .type_text("aws-ssm://dev/jira")
        .key(Key::Enter)
        .wait_for("site: ")
        .type_text("https://acme.atlassian.net/")
        .key(Key::Enter)
        .wait_for("site takes letters, digits and - only")
        .expect_text("the site name, such as acme")
        .key(Key::Ctrl('u'))
        .type_text("acme")
        .key(Key::Enter)
        .wait_for("email: ")
        .type_text("me@example.com")
        .key(Key::Enter)
        .wait_for("Ctrl-S writes this to")
        .expect_text("https://acme.atlassian.net")
        .key(Key::Esc)
        .wait_for("email: ")
        .expect_text("> me@example.com")
        .key(Key::Esc)
        .wait_for("site: ")
        .expect_text("> acme")
        .key(Key::Esc)
        .wait_for("Paste the token.")
        .expect_text("> aws-ssm://dev/jira")
        // Forward again, with the answers given before.
        .key(Key::Enter)
        .wait_for("site: ")
        .expect_text("> acme")
        .key(Key::Enter)
        .wait_for("email: ")
        .expect_text("> me@example.com")
        .key(Key::Esc)
        .wait_for("site: ")
        .key(Key::Esc)
        .wait_for("Paste the token.")
        .key(Key::Esc)
        .wait_for("Go to or run")
        .expect_text("> connect jira")
        .key(Key::Esc)
        .wait_for("What you can use (4)")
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
            // Where nothing would keep it.
            .with_env("KURAMA_TEST_LINUX_STORE", "missing")
            .with_env("RUST_LOG", "trace"),
        tui::SMALL,
    );
    t.wait_for("Nothing is connected yet.")
        .key(Key::Down)
        .expect_row_with(&["▸", "+", "api", "github"])
        .key(Key::Enter)
        .wait_for("Where is the token kept?")
        .expect_text("This machine has no store to keep the token in")
        .expect_text("Install the 1Password CLI")
        .expect_text("save now and install it later")
        .type_text(LITERAL)
        .wait_for(&"•".repeat(LITERAL.len()))
        .expect_no_text(LITERAL)
        .key(Key::Enter)
        .wait_for("This is not a reference, so it was discarded")
        .expect_no_text(LITERAL)
        .snapshot("refused")
        .key(Key::Esc)
        .wait_for("Nothing is connected yet.")
        .expect_row_with(&["▸", "+", "api", "github"])
        .key(Key::Enter)
        .wait_for("Where is the token kept?")
        .expect_no_text(LITERAL)
        .expect_no_text("This is not a reference")
        // A scheme kurama does not know is named: it is no secret.
        .type_text("aws-secret://dev/github")
        .key(Key::Enter)
        .wait_for("unknown secret reference scheme \"aws-secret://\"");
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
    t.wait_for("What you can use (4)")
        .key(Key::Ctrl('k'))
        .wait_for("Go to or run")
        .type_text("connect github")
        .wait_for("▸ kurama   connect github ")
        .key(Key::Enter)
        .wait_for("[api.github] is already in")
        .expect_text("Pick another name for this credential, such as github-work")
        .expect_text("> github")
        .snapshot("taken")
        .type_text(" 2")
        .key(Key::Enter)
        .wait_for("a name is letters, digits, - and _")
        .key(Key::Backspace)
        .key(Key::Backspace)
        .type_text("-work")
        .key(Key::Enter)
        .wait_for("Paste the token.")
        .expect_text("Or type the reference of one that is kept already")
        // Not the place of the account that was there.
        .expect_text("aws-secrets://default/kurama-github-work/credential")
        .type_text("op://Agent/kurama-github-work/credential")
        .key(Key::Enter)
        .wait_for("Ctrl-S writes this to")
        .key(Key::Ctrl('s'))
        // `op` reads that reference, and is not on this machine.
        .wait_for("Saved. First install the 1Password CLI")
        .expect_text("Then Enter opens the explorer")
        .snapshot("added")
        .key(Key::Esc)
        .expect_row_with(&["api", "github-work"]);
    let config = t.config_file();
    t.check(
        "the new API has a credential of its own, not the one of the account that was there",
        config.matches("[api.github]\n").count() == 1
            && config.contains(
                "[auth.github-work]\nkind = \"token\"\n\
                 token = \"op://Agent/kurama-github-work/credential\"\n",
            )
            && config.contains("[api.github-work]\n")
            && config.contains("auth = \"github-work\"\n"),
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
    t.wait_for("Nothing is connected yet.")
        .key(Key::Down)
        .expect_row_with(&["▸", "+", "api", "github"])
        .key(Key::Enter)
        .wait_for("Paste the token.")
        .type_text(GITHUB_REFERENCE)
        .key(Key::Enter)
        .wait_for("Ctrl-S writes this to");
    let directory = t.config_path().parent().unwrap().to_path_buf();
    let set_mode =
        |mode| std::fs::set_permissions(&directory, std::fs::Permissions::from_mode(mode)).unwrap();
    set_mode(0o500);
    t.key(Key::Ctrl('s'))
        .wait_for("CONFIG_WRITE_FAILED")
        .expect_text("Permission denied")
        .expect_footer_contains("Enter try again  Esc back")
        .snapshot("failed");
    set_mode(0o700);
    let unchanged = t.config_file() == NOTHING_CONFIGURED;
    t.check("the failed save changed nothing", unchanged, "")
        .key(Key::Enter)
        .wait_for("Ctrl-S writes this to")
        .key(Key::Ctrl('s'))
        .wait_for("Saved. Enter opens the explorer");
    let mut v = t.quit();
    v.expect_exit_code(0)
        .expect_op_calls(0)
        .expect_files_written(&["kurama-config.toml"]);
    v.finish();
}

/// Enter pressed twice, held, or in a paste gets no further than the preview.
#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn tui_only_ctrl_s_writes_what_the_preview_shows() {
    let mut t = tui::launch(
        Scenario::tui("tui_only_ctrl_s_writes_what_the_preview_shows")
            .without_aws_files()
            .with_config(NOTHING_CONFIGURED),
        tui::SMALL,
    );
    t.wait_for("Nothing is connected yet.")
        .key(Key::Down)
        .expect_row_with(&["▸", "+", "api", "github"])
        .key(Key::Enter)
        .wait_for("Paste the token.")
        .type_text("op://Private/kurama-github")
        .key(Key::Enter)
        .wait_for("names a vault, an item and a field")
        // Pasted with a line break in it: the second half could be a key, and
        // gets as far as the preview.
        .type_text("op://Private/kurama-")
        .key(Key::Enter)
        .type_text("github/credential")
        .key(Key::Enter)
        .wait_for("Ctrl-S tries the token at api.github.com")
        .key(Key::Esc)
        .wait_for("Paste the token.")
        .key(Key::Ctrl('u'))
        .expect_footer_contains("Enter continue")
        // Nothing on screen would show what is written after the reference.
        .type_text("op://Private/kurama-github/credential\u{202e}")
        .key(Key::Enter)
        .wait_for("U+202E")
        .type_text(GITHUB_REFERENCE)
        .key(Key::Enter)
        .key(Key::Enter)
        .wait_for("Ctrl-S writes this to")
        // The reference names an AWS profile, and there is no file to find it in.
        .expect_text("the AWS profiles that")
        .key(Key::Enter)
        // Drawn after the last Enter was read.
        .key(Key::Down)
        .wait_until("the preview scrolled", |screen| {
            !screen.contains("the AWS profiles that")
        })
        .expect_text("[auth.github]");
    let unchanged = t.config_file() == NOTHING_CONFIGURED;
    t.check("nothing was written", unchanged, "")
        .key(Key::Esc)
        .key(Key::Esc);
    let mut v = t.quit();
    v.expect_exit_code(0)
        .expect_op_calls(0)
        .expect_no_files_written();
    v.finish();
}

/// The second API of a provider signs in with the credential of the first,
/// which gets the scope it lacks in the same save; the grant stored for the
/// old scopes is not enough, so the login comes next.
#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn tui_a_second_google_api_adds_its_scope_and_ends_on_the_login() {
    const SHEETS: &str = "https://www.googleapis.com/auth/spreadsheets.readonly";
    const DOCS: &str = "https://www.googleapis.com/auth/documents.readonly";
    let config = format!(
        "[onepassword]\nenabled = false\n\n\
         [auth.google]\nkind = \"oauth\"\ngrant_type = \"authorization_code\"\n\
         issuer = \"https://accounts.google.com\"\nclient_id = \"id-1\"\n\
         client_secret = \"op://Agent/kurama-google/client_secret\"\n\
         scopes = [\"{SHEETS}\"] # mine\nredirect_port = 8080\n\n\
         [api.google-sheets]\nbase_url = \"https://sheets.googleapis.com\"\nauth = \"google\"\n"
    );
    let mut t = tui::launch(
        Scenario::tui("tui_a_second_google_api_adds_its_scope_and_ends_on_the_login")
            .with_config(&config)
            .with_token_store()
            .with_stored_token(
                "google",
                r#"{"access_token":"ya29.old","token_type":"Bearer","refresh_token":null,"expires_at":"2099-01-01T00:00:00Z","scope":null}"#,
            ),
        tui::SMALL,
    );
    t.wait_for("What you can use (4)")
        .key(Key::Char('2'))
        .wait_for("Auth sources (1)")
        .expect_row_with(&["auth", "google", "ready"])
        .key(Key::Char('a'))
        .wait_for("Go to or run")
        .type_text("google-docs")
        .wait_for("▸ kurama   connect google-docs");
    // Held.
    for _ in 0..5 {
        t.key(Key::Enter);
    }
    t.wait_for("Ctrl-S writes this to")
        .expect_text("It signs in with the [auth.google] this file already has.")
        .expect_text("What uses [auth.google] needs `kurama login google` again.")
        .expect_text(&format!("-scopes = [\"{SHEETS}\"]"))
        .expect_text(&format!("+scopes = [\"{SHEETS}\","))
        .snapshot("preview");
    for _ in 0..8 {
        t.key(Key::Down);
    }
    t.wait_for("[api.google-docs]");
    let unchanged = t.config_file() == config;
    t.check("a held Enter wrote nothing", unchanged, "")
        .key(Key::Home)
        .wait_for("Ctrl-S writes this to")
        .key(Key::Ctrl('s'))
        .wait_for("Saved. Enter logs in, then explores it")
        .wait_for("What you can use (5)")
        .expect_row_with(&["▸", "api", "google-docs", "needs login"])
        .snapshot("added");
    let written = t.config_file();
    t.check(
        "the scope is added in place and the rest of the section stays",
        written.starts_with(&config.replace(
            &format!("scopes = [\"{SHEETS}\"] # mine"),
            &format!("scopes = [\"{SHEETS}\", \"{DOCS}\"] # mine"),
        )) && written.contains("\n[api.google-docs]\n"),
        written.clone(),
    );
    let mut v = t.quit();
    v.expect_exit_code(0)
        .expect_op_calls(0)
        .expect_token_grants(&[])
        .expect_files_written(&["kurama-config.toml"]);
    v.finish();
}

/// An API without a description has nothing for Enter to open: how to call
/// it is on screen whole until the person closes it, and can be asked again.
#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn tui_an_api_without_a_description_says_how_to_call_it() {
    let mut t = tui::launch(
        Scenario::tui("tui_an_api_without_a_description_says_how_to_call_it")
            .with_config(NOTHING_CONFIGURED),
        tui::SMALL,
    );
    t.wait_for("What you can use (3)")
        .key(Key::Char('3'))
        .wait_for("APIs (0)")
        .key(Key::Char('a'))
        .type_text("backlog")
        .wait_for("▸ kurama   connect backlog")
        .key(Key::Enter)
        .wait_for("Paste the token.")
        // As it is copied from a file, in quotation marks.
        .type_text("\"op://Agent/kurama-backlog/credential\"")
        .key(Key::Enter)
        .wait_for("host: ")
        .type_text("acme.backlog.com")
        .key(Key::Enter)
        .wait_for("Ctrl-S writes this to")
        .expect_text("token = \"op://Agent/kurama-backlog/credential\"")
        .key(Key::Ctrl('s'))
        .wait_for("kurama api backlog /users/myself")
        // There is no `op` on this machine, and the call would need it.
        .expect_text("First install the 1Password CLI")
        .expect_footer_contains("Esc close")
        .snapshot("added")
        // Any other key leaves it there.
        .key(Key::Down)
        .key(Key::Char('3'))
        .expect_text("kurama api backlog /users/myself")
        .key(Key::Enter)
        .wait_for("APIs (1)")
        .expect_row_with(&["▸", "api", "backlog"])
        .expect_footer_contains("Enter how to call it")
        .key(Key::Enter)
        .wait_for("kurama api backlog /<path>")
        // It closes what is open; the screen under it stays.
        .key(Key::Char('q'))
        .wait_for("APIs (1)")
        .expect_no_text("kurama api backlog /<path>");
    let mut v = t.quit();
    v.expect_exit_code(0)
        .expect_op_calls(0)
        .expect_files_written(&["kurama-config.toml"]);
    v.finish();
}

/// Each frame of a screen takes milliseconds, so one for every character of a
/// long paste would hold the screen for many seconds.
#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn tui_a_long_paste_is_shown_at_once() {
    const FRAME: &[u8] = b"\x1b[?2026h";
    let mut t = tui::launch(
        Scenario::pasting_a_key("tui_a_long_paste_is_shown_at_once")
            .with_config("[onepassword]\nenabled = false\n"),
        tui::STANDARD,
    );
    t.wait_for("Nothing is connected yet")
        .key(Key::Ctrl('k'))
        .paste_text("connect github")
        .wait_for("▸ kurama   connect github")
        .key(Key::Enter)
        .wait_for("Paste the token");
    let before = t.raw_output().len();
    t.paste_text(&"k".repeat(4000)).wait_for("•••");
    let output = t.raw_output();
    let frames = output[before..]
        .windows(FRAME.len())
        .filter(|bytes| *bytes == FRAME)
        .count();
    // A slow machine hands the paste over in pieces, and each may be one.
    t.check(
        "4000 characters are far fewer frames",
        (1..=100).contains(&frames),
        format!("{frames} frames"),
    )
    .key(Key::Enter)
    .wait_for("Ctrl-S tries the token")
    .key(Key::Esc)
    .key(Key::Esc)
    .key(Key::Esc);
    let mut v = t.quit();
    v.expect_exit_code(0).expect_pasted_keys(&[]);
    v.finish();
}
