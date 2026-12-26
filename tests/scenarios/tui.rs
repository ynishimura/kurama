//! Runtime verification scenarios of the `tui` feature.
//! `tests/scenarios/main.rs` holds the naming rule and what each
//! scenario writes.

use crate::support::tui::{self, Key};
use crate::support::{
    OnePassword, RESULT_ACCESS_KEY, SIGNIN_TOKEN, SOURCE_ACCESS_KEY, STORED_ACCESS_TOKEN, Scenario,
    StsCallExpect, StsFake, stored_token_json,
};

/// Full-width names and a name wider than the table, for width handling.
const UNICODE_AWS_CONFIG: &str = "\
[default]
region = us-east-1

[profile 本番環境-管理者]
role_arn = arn:aws:iam::123456789012:role/Admin
source_profile = default
mfa_serial = arn:aws:iam::123456789012:mfa/agent

[profile 開発環境]
role_arn = arn:aws:iam::123456789012:role/Dev
source_profile = default

[profile platform-engineering-production-administrator-eu-central-1-very-long-profile-name]
role_arn = arn:aws:iam::123456789012:role/organization-wide-platform-engineering-administrator
source_profile = default
region = eu-central-1
";
#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn tui_home_lists_profiles_with_session_state_and_quits() {
    let id = "tui_home_lists_profiles_with_session_state_and_quits";
    // `login` caches an MFA session first, so its row has a state,
    // and KURAMA_AWS marks `dev` as the profile this shell holds.
    let mut t = tui::launch(
        Scenario::tui(id)
            .onepassword(OnePassword::Enabled)
            .with_session_cache()
            .with_env("KURAMA_AWS", "dev")
            .then_run(&["login", "ops-mfa"]),
        tui::STANDARD,
    );
    t.wait_for("What you can use (3)  + 15 to connect")
        .snapshot("home")
        .expect_row_with(&["KIND", "NAME", "STATE"])
        .expect_row_with(&["▸", "aws", "default"])
        .expect_row_with(&["*", "aws", "dev"])
        .expect_row_with(&["ops-mfa", "ready ("])
        .expect_row_with(&["aws", "dev", "ready"])
        .expect_text("┏ Details ")
        .expect_text("Shell       not active")
        .expect_footer_contains("↑↓ move")
        .expect_footer_contains("q quit");
    let mut v = t.quit();
    v.expect_exit_code(0)
        .expect_run_sts_actions(0, &["GetSessionToken"])
        .expect_run_sts_actions(1, &[])
        .expect_op_calls(0);
    let dir = tui::artifact_dir(id).join("home");
    let text = tui::read_screen(&dir);
    let ansi = std::fs::read(dir.join("screen.ansi")).unwrap_or_default();
    let png = std::fs::read(dir.join("screen.png")).unwrap_or_default();
    v.check(
        "screen.txt, screen.ansi and screen.png were written for the home step",
        text.lines().count() == 40
            && ansi.windows(2).any(|w| w == b"\x1b[")
            && png.starts_with(b"\x89PNG"),
        format!(
            "txt lines {}, ansi bytes {}, png bytes {}",
            text.lines().count(),
            ansi.len(),
            png.len()
        ),
    );
    v.finish();
}
#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn tui_header_shows_the_session_time_left() {
    // `login` caches an MFA session for ops-mfa: selecting it puts the
    // session's time left in the header; a profile without an MFA device
    // shows none. Reading the cache is all it does: no STS call.
    let mut t = tui::launch(
        Scenario::tui("tui_header_shows_the_session_time_left")
            .onepassword(OnePassword::Enabled)
            .with_session_cache()
            .then_run(&["login", "ops-mfa"]),
        tui::STANDARD,
    );
    t.wait_for("What you can use (3)");
    let header = |screen: &str| screen.lines().next().unwrap_or_default().to_string();
    let first = header(&t.screen_text());
    t.check(
        "no time in the header for default",
        !first.contains("MFA"),
        first,
    )
    .key(Key::Char('1'))
    .key(Key::End)
    .expect_row_with(&["▸", "aws", "ops-mfa"])
    .wait_until("the header shows the MFA session's time left", |screen| {
        let line = screen.lines().next().unwrap_or_default();
        line.split_once("MFA ").is_some_and(|(_, left)| {
            left.starts_with(|c: char| c.is_ascii_digit()) && left.contains("m   readonly")
        })
    })
    .snapshot("ops-mfa");
    let mut v = t.quit();
    v.expect_exit_code(0)
        .expect_run_sts_actions(0, &["GetSessionToken"])
        .expect_run_sts_actions(1, &[])
        .expect_op_calls(0);
    v.finish();
}
/// One source of every tab: an OAuth source with its API, the SQLite
/// fixture and a local data workspace.
const SOURCE_TABS_CONFIG: &str = concat!(
    "[auth.github]\nkind = \"oauth\"\ngrant_type = \"authorization_code\"\n",
    "auth_url = \"{server}/oauth/authorize\"\ntoken_url = \"{server}/oauth/token\"\n",
    "client_id = \"gh-client\"\n\n",
    "[api.github]\nbase_url = \"{server}/api\"\nauth = \"github\"\n",
    "openapi = \"{fixtures}/petstore.json\"\n\n",
    "[db.app]\nengine = \"sqlite\"\npath = \"",
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/db/app.sqlite3\"\n\n",
    "[data.events]\nroot_dir = \"",
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/data\"\n[[data.events.sources]]\nname = \"events\"\npath = \"events.jsonl\"\n",
);
#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn tui_home_switches_between_the_source_tabs() {
    // Every tab shows its rows with the facts `kurama status` reports, and
    // switching between them calls nothing: no STS, no 1Password, no token
    // endpoint, no API.
    let mut t = tui::launch(
        Scenario::tui("tui_home_switches_between_the_source_tabs")
            .with_extra_config(SOURCE_TABS_CONFIG)
            .with_stored_token(
                "github",
                &stored_token_json(STORED_ACCESS_TOKEN, 3600, false),
            ),
        tui::SMALL,
    );
    t.wait_for("What you can use (6)")
        .expect_text("0 All   1 AWS   2 Auth   3 API   4 DB   5 Data   6 S3")
        .key(Key::Char('2'))
        .wait_for("Auth sources (1)")
        .expect_row_with(&["▸", "auth", "github", "ready ("])
        .expect_footer_contains("Enter login")
        .snapshot("auth")
        .key(Key::Char('3'))
        .wait_for("APIs (1)")
        .expect_row_with(&["▸", "api", "github", "ready ("])
        .expect_footer_contains("Enter explore")
        .snapshot("api")
        .key(Key::Char('\t'))
        .wait_for("Databases (1)")
        .expect_row_with(&["▸", "db", "app"])
        .expect_no_text("unknown")
        .snapshot("db")
        .key(Key::Char('5'))
        .wait_for("Data (1)")
        .expect_row_with(&["▸", "data", "events"])
        .expect_no_text("not_checked")
        .expect_footer_contains("Enter open")
        .snapshot("data")
        .resize(tui::STANDARD)
        .wait_for("┏ Details ")
        .expect_text("Next        Enter opens the data explorer")
        .snapshot("data-detail")
        .key(Key::Char('\t'))
        .wait_for("S3 connections (0)")
        .expect_text("No S3 connections yet.")
        .key(Key::Char('\t'))
        .wait_for("What you can use (6)")
        .key(Key::Char('\t'))
        .wait_for("AWS profiles (3)")
        .expect_row_with(&["▸", "aws", "default"]);
    let mut v = t.quit();
    v.expect_exit_code(0)
        .expect_sts_actions(&[])
        .expect_op_calls(0)
        .expect_token_grants(&[]);
    let calls = v.observed.last().api_calls.len();
    v.check("no API call", calls == 0, format!("{calls} calls"));
    v.finish();
}
#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn tui_home_api_tab_opens_the_explorer() {
    // Enter on an API leaves the home screen for its explorer, as
    // `kurama api github` would open it; quitting the explorer comes back
    // to the home screen on the API tab.
    let mut t = tui::launch(
        Scenario::tui("tui_home_api_tab_opens_the_explorer")
            .with_extra_config(SOURCE_TABS_CONFIG)
            .with_stored_token(
                "github",
                &stored_token_json(STORED_ACCESS_TOKEN, 3600, false),
            ),
        tui::STANDARD,
    );
    t.wait_for("What you can use (6)")
        .key(Key::Char('3'))
        .wait_for("APIs (1)")
        .expect_text("Next        Enter opens the explorer")
        .key(Key::Enter)
        .wait_for("Operations (5)")
        .expect_text("kurama api")
        .snapshot("explorer")
        .key(Key::Char('q'))
        .wait_for("APIs (1)")
        .expect_row_with(&["▸", "api", "github"])
        .snapshot("back-home");
    let mut v = t.quit();
    v.expect_exit_code(0)
        .expect_sts_actions(&[])
        .expect_op_calls(0)
        .expect_token_grants(&[]);
    let calls = v.observed.last().api_calls.len();
    v.check("no API call", calls == 0, format!("{calls} calls"));
    v.finish();
}
#[test]
fn tui_no_color_preserves_selection_and_badge_emphasis() {
    let mut t = tui::launch(
        Scenario::tui("tui_no_color_preserves_selection_and_badge_emphasis")
            .with_env("NO_COLOR", "1"),
        tui::STANDARD,
    );
    t.wait_for("What you can use (3)")
        .expect_default_colors()
        .expect_bold_text("kurama")
        .expect_bold_text("▸")
        .key(Key::Char('r'))
        .expect_default_colors()
        .expect_bold_text("readonly")
        .snapshot("normal")
        .resize(tui::SMALL)
        .expect_default_colors()
        .expect_bold_text("▸")
        .expect_footer_contains("q quit")
        .snapshot("small")
        .resize(tui::WIDE)
        .expect_default_colors()
        .expect_bold_text("▸")
        .snapshot("wide");
    let output = t.raw_output();
    t.check(
        "a terminal whose colors are off is not asked for one",
        !output.windows(5).any(|bytes| bytes == b"\x1b]11;"),
        "",
    );
    let mut v = t.quit();
    v.expect_exit_code(0)
        .expect_sts_actions(&[])
        .expect_op_calls(0)
        .expect_no_files_written();
    v.finish();
}
#[test]
fn tui_empty_no_color_keeps_the_palette() {
    let mut t = tui::launch(
        Scenario::tui("tui_empty_no_color_keeps_the_palette").with_env("NO_COLOR", ""),
        tui::SMALL,
    );
    t.wait_for("What you can use (3)")
        .expect_colors()
        .expect_bold_text("▸")
        .snapshot("home");
    let mut v = t.quit();
    v.expect_exit_code(0)
        .expect_sts_actions(&[])
        .expect_op_calls(0)
        .expect_no_files_written();
    v.finish();
}
#[test]
fn tui_dumb_terminal_exits_2_without_control_sequences() {
    let mut t = tui::launch(
        Scenario::tui("tui_dumb_terminal_exits_2_without_control_sequences")
            .with_env("TERM", "dumb")
            .with_env("RUST_LOG", "kurama=debug"),
        tui::WIDE,
    );
    t.wait_for("error[TERMINAL_REQUIRED]")
        .expect_text("DEBUG Starting kurama")
        .expect_text("hint: run `kurama status`")
        .expect_plain_output()
        .snapshot("unsupported");
    let mut v = t.exit();
    v.expect_error("TERMINAL_REQUIRED", 2)
        .expect_sts_actions(&[])
        .expect_op_calls(0)
        .expect_no_files_written();
    v.finish();
}
/// A failure after raw mode and the alternate screen were entered, before
/// the screen exists, still gives the shell its terminal back.
#[test]
fn tui_terminal_initialization_failure_restores_terminal() {
    let mut t = tui::launch(
        Scenario::tui("tui_terminal_initialization_failure_restores_terminal")
            .with_env("KURAMA_TEST_TERMINAL_FAILS_AT", "terminal"),
        tui::SMALL,
    );
    t.wait_for("error[")
        .expect_text("injected failure at terminal")
        .expect_restored_terminal()
        .snapshot("failed");
    let mut v = t.exit();
    v.expect_exit_code(1)
        .expect_sts_actions(&[])
        .expect_op_calls(0)
        .expect_no_files_written();
    v.finish();
}
#[test]
fn tui_navigation_updates_the_detail_pane() {
    let mut t = tui::launch(
        Scenario::tui("tui_navigation_updates_the_detail_pane"),
        tui::STANDARD,
    );
    t.wait_for("What you can use (3)")
        .key(Key::Down)
        .expect_row_with(&["▸", "aws", "dev"])
        .expect_text("Role        arn:aws:iam::123456789012:role/Dev")
        .expect_text("Region      ap-northeast-1")
        .snapshot("dev-selected")
        .key(Key::Char('1'))
        .key(Key::End)
        .expect_row_with(&["▸", "aws", "ops-mfa"])
        .expect_text("MFA         arn:aws:iam::123456789012:mfa/agent")
        .expect_text("Next        Enter asks for the MFA code")
        .snapshot("ops-mfa-selected")
        .key(Key::Home)
        .expect_row_with(&["▸", "aws", "default"])
        .key(Key::Char('j'))
        .expect_row_with(&["▸", "aws", "dev"])
        .key(Key::Up)
        .expect_row_with(&["▸", "aws", "default"])
        .key(Key::PageDown)
        .expect_row_with(&["▸", "aws", "ops-mfa"])
        .key(Key::PageUp)
        .expect_row_with(&["▸", "aws", "default"]);
    let mut v = t.quit();
    v.expect_exit_code(0).expect_sts_actions(&[]);
    v.finish();
}
#[test]
fn tui_resize_keeps_the_selection_and_switches_panes() {
    let mut t = tui::launch(
        Scenario::tui("tui_resize_keeps_the_selection_and_switches_panes"),
        tui::STANDARD,
    );
    t.wait_for("What you can use (3)")
        .key(Key::Down)
        .expect_row_with(&["▸", "aws", "dev"])
        .expect_text("┏ Details ")
        .snapshot("120x40")
        .resize(tui::SMALL)
        .wait_until("the detail pane disappears", |screen| {
            !screen.contains("┏ Details ")
        })
        .expect_row_with(&["▸", "aws", "dev"])
        .expect_footer_contains("q quit")
        .snapshot("80x24")
        // A squeezed tmux pane.
        .resize(tui::Size { cols: 80, rows: 1 })
        .wait_until("only the header is left", |screen| screen.contains("鞍馬"))
        .resize(tui::WIDE)
        .wait_for("┏ Details ")
        .expect_row_with(&["▸", "aws", "dev"])
        .expect_text("Role        arn:aws:iam::123456789012:role/Dev")
        .expect_footer_contains("? help")
        .snapshot("160x50");
    let mut v = t.quit();
    v.expect_exit_code(0).expect_sts_actions(&[]);
    for step in ["120x40", "80x24", "160x50"] {
        let text = tui::read_screen(
            &tui::artifact_dir("tui_resize_keeps_the_selection_and_switches_panes").join(step),
        );
        let rows = step.split('x').nth(1).unwrap().parse::<usize>().unwrap();
        v.check(
            &format!("{step}: screen.txt has {rows} rows and every row fits the width"),
            text.lines().count() == rows
                && text.lines().all(|line| {
                    unicode_width::UnicodeWidthStr::width(line)
                        <= step.split('x').next().unwrap().parse().unwrap()
                }),
            format!("rows {}", text.lines().count()),
        );
    }
    v.finish();
}
#[test]
fn tui_search_filters_profiles_and_esc_clears() {
    let mut t = tui::launch(
        Scenario::tui("tui_search_filters_profiles_and_esc_clears"),
        tui::STANDARD,
    );
    t.wait_for("What you can use (3)")
        .key(Key::Char('/'))
        .expect_footer_contains("Esc clear")
        .type_text("ops")
        .wait_for("Found 1 of 18  /ops_")
        .expect_row_with(&["▸", "aws", "ops-mfa"])
        .expect_no_text("aws  dev")
        .snapshot("filtered")
        .type_text("zzz")
        .wait_for("Nothing here matches \"opszzz\"")
        .snapshot("empty")
        .key(Key::Backspace)
        .key(Key::Backspace)
        .key(Key::Backspace)
        .wait_for("Found 1 of 18  /ops_")
        .expect_row_with(&["▸", "aws", "ops-mfa"])
        .key(Key::Esc)
        .wait_for("What you can use (3)")
        .expect_row_with(&["▸", "aws", "default"])
        .expect_row_with(&["aws", "dev"])
        // Enter keeps the filter; `/` edits it again and Esc clears it.
        .key(Key::Char('/'))
        .type_text("ops")
        .key(Key::Enter)
        .wait_for("Found 1 of 18  /ops ")
        .expect_footer_contains("Esc clear")
        .expect_footer_contains("/ edit")
        .key(Key::Char('/'))
        .wait_for("Found 1 of 18  /ops_")
        .key(Key::Enter)
        .wait_for("Found 1 of 18  /ops ")
        .key(Key::Esc)
        .wait_for("What you can use (3)")
        // What it found stays selected, as Enter chose it.
        .expect_row_with(&["▸", "aws", "ops-mfa"])
        .expect_row_with(&["aws", "dev"])
        // A kept filter that matches nothing clears the same way, and a
        // compact terminal still shows how.
        .resize(tui::SMALL)
        .key(Key::Char('/'))
        .type_text("zzz")
        .key(Key::Enter)
        .wait_for("Found 0 of 18  /zzz ")
        .expect_text("Nothing here matches \"zzz\". Esc clears the search.")
        .expect_footer_contains("Esc clear")
        .expect_footer_contains("/ edit")
        .snapshot("kept_empty")
        .key(Key::Esc)
        .wait_for("What you can use (3)")
        .expect_row_with(&["▸", "aws", "ops-mfa"])
        .expect_row_with(&["aws", "dev"]);
    let mut v = t.quit();
    v.expect_exit_code(0).expect_sts_actions(&[]);
    v.finish();
}
#[test]
fn tui_enter_assumes_the_role_and_hands_credentials_to_the_wrapper() {
    let mut t = tui::launch(
        Scenario::tui("tui_enter_assumes_the_role_and_hands_credentials_to_the_wrapper")
            .with_env_script(),
        tui::STANDARD,
    );
    // `r` first: the readonly toggle must reach the AssumeRole call and the
    // export script, like `kurama env --readonly` does.
    t.wait_for("What you can use (3)")
        .key(Key::Down)
        .expect_row_with(&["▸", "aws", "dev"])
        .key(Key::Char('r'))
        .key(Key::Enter)
        .wait_for("┏ Success ")
        .expect_text("Profile     dev")
        .expect_text(&format!("Access key  {RESULT_ACCESS_KEY}"))
        .expect_footer_contains("Enter exit")
        .snapshot("success")
        .key(Key::Enter);
    let mut v = t.exit();
    v.expect_exit_code(0)
        .expect_sts_actions(&["AssumeRole"])
        .expect_env_script_exports(&[
            "AWS_ACCESS_KEY_ID",
            "AWS_SECRET_ACCESS_KEY",
            "AWS_SESSION_TOKEN",
            "AWS_READONLY_SESSION",
            "KURAMA_AWS",
        ]);
    let call = v.observed.last().sts_calls[0].clone();
    v.check(
        "AssumeRole targets the selected profile's role with the source key and the ReadOnlyAccess policy",
        call.role_arn.as_deref() == Some("arn:aws:iam::123456789012:role/Dev")
            && call.signing_access_key.as_deref() == Some(SOURCE_ACCESS_KEY)
            && call.policy_arns == ["arn:aws:iam::aws:policy/ReadOnlyAccess"],
        format!("{call:?}"),
    );
    v.finish();
}
#[test]
// The federation endpoint is the fake only in a `test-fakes` build.
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn tui_opens_two_consoles_without_exporting_shell_credentials() {
    let mut t = tui::launch(
        Scenario::tui("tui_opens_two_consoles_without_exporting_shell_credentials")
            .with_env_script()
            .with_fake_browser(),
        tui::SMALL,
    );
    t.wait_for("What you can use (3)")
        // No console opens without a role: `o` says so and the footer does
        // not offer it.
        .expect_footer_contains("Enter use its keys  s S3")
        .key(Key::Char('o'))
        .wait_for("role_arn")
        .expect_row_with(&["▸", "aws", "default"])
        .key(Key::Down)
        .expect_footer_contains("Enter assume  o console")
        .key(Key::Char('r'))
        .key(Key::Char('o'))
        .wait_for("Opened console for dev")
        .expect_row_with(&["▸", "aws", "dev"])
        .snapshot("dev_console")
        .key(Key::Down)
        .key(Key::Char('o'))
        .wait_for("┏ MFA code ")
        .type_text("123456")
        .key(Key::Enter)
        .wait_for("Opened console for ops-mfa")
        .expect_row_with(&["▸", "aws", "ops-mfa"])
        .snapshot("ops_console");

    let mut v = t.quit();
    let assume_dev = StsCallExpect {
        action: Some("AssumeRole".into()),
        role_arn: Some("arn:aws:iam::123456789012:role/Dev".into()),
        policy_arns: Some(vec!["arn:aws:iam::aws:policy/ReadOnlyAccess".into()]),
        ..Default::default()
    };
    let assume_ops = StsCallExpect {
        role_arn: Some("arn:aws:iam::123456789012:role/Ops".into()),
        serial_number: Some("arn:aws:iam::123456789012:mfa/agent".into()),
        token_code: Some("123456".into()),
        ..assume_dev.clone()
    };
    let signin_token = format!("SigninToken={SIGNIN_TOKEN}");
    let region = "Destination=https%3A%2F%2Fap-northeast-1.console.aws.amazon.com%2Fconsole%2Fhome%3Fregion%3Dap-northeast-1&";
    let login_url = ["Action=login", region, signin_token.as_str()];
    v.expect_exit_code(0)
        .expect_sts_calls(&[assume_dev, assume_ops])
        .expect_federation_calls(&[("getSigninToken", RESULT_ACCESS_KEY); 2])
        .expect_open_calls_containing(&[&login_url, &login_url]);
    v.check(
        "opening consoles leaves the wrapper export file unwritten",
        v.observed.env_script.is_none(),
        format!("export file exists: {}", v.observed.env_script.is_some()),
    );
    v.finish();
}
#[test]
// The federation endpoint is the fake only in a `test-fakes` build.
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn tui_opening_a_console_shows_the_mfa_session_it_cached() {
    // The MFA code entered for `o` caches a session. The list reads its
    // rows again and keeps the search, so the row shows the session
    // without a restart.
    let mut t = tui::launch(
        Scenario::tui("tui_opening_a_console_shows_the_mfa_session_it_cached")
            .with_session_cache()
            .with_fake_browser(),
        tui::SMALL,
    );
    t.wait_for("What you can use (3)")
        .expect_row_with(&["ops-mfa", "needs an MFA code"])
        .key(Key::Char('/'))
        .type_text("ops")
        .key(Key::Enter)
        .key(Key::Char('o'))
        .wait_for("┏ MFA code ")
        .type_text("123456")
        .key(Key::Enter)
        .wait_for("Opened console for ops-mfa")
        .wait_for("ready (")
        .expect_row_with(&["▸", "aws", "ops-mfa", "ready ("])
        .expect_text("Found 1 of 18  /ops ")
        .snapshot("cached");

    let mut v = t.quit();
    v.expect_exit_code(0)
        .expect_sts_actions(&["GetSessionToken", "AssumeRole"])
        .expect_open_calls_containing(&[&["Action=login"]]);
    v.finish();
}
#[test]
fn tui_returning_from_success_shows_the_mfa_session_it_cached() {
    // Enter with an MFA code caches a session; Esc on the success screen
    // goes back to the list, which reads its rows again to show it.
    let mut t = tui::launch(
        Scenario::tui("tui_returning_from_success_shows_the_mfa_session_it_cached")
            .with_session_cache()
            .with_env_script(),
        tui::SMALL,
    );
    t.wait_for("What you can use (3)")
        .expect_row_with(&["ops-mfa", "needs an MFA code"])
        .key(Key::Char('1'))
        .key(Key::End)
        .key(Key::Enter)
        .wait_for("┏ MFA code ")
        .type_text("123456")
        .key(Key::Enter)
        .wait_for("┏ Success ")
        .key(Key::Esc)
        .wait_for("ready (")
        .expect_row_with(&["▸", "aws", "ops-mfa", "ready ("])
        .snapshot("back_on_the_list");

    let mut v = t.quit();
    v.expect_exit_code(0)
        .expect_sts_actions(&["GetSessionToken", "AssumeRole"]);
    v.finish();
}
#[test]
// The federation endpoint is the fake only in a `test-fakes` build.
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn tui_console_toggle_generates_and_opens_federated_session() {
    let mut t = tui::launch(
        Scenario::tui("tui_console_toggle_generates_and_opens_federated_session")
            .with_env_script()
            .with_fake_browser(),
        tui::STANDARD,
    );
    // `c` turns console launch on: the assumed role's credentials go to the
    // federation endpoint once and the browser opens the login URL once,
    // like `kurama console`, and the shell still receives the credentials.
    t.wait_for("What you can use (3)")
        .key(Key::Down)
        .expect_row_with(&["▸", "aws", "dev"])
        .key(Key::Char('c'))
        .key(Key::Enter)
        .wait_for("┏ Success ")
        .expect_text("Profile     dev")
        .snapshot("success")
        .key(Key::Enter);
    let mut v = t.exit();
    v.expect_exit_code(0)
        .expect_sts_actions(&["AssumeRole"])
        .expect_federation_calls(&[("getSigninToken", RESULT_ACCESS_KEY)])
        .expect_open_calls_containing(&[&["Action=login", &format!("SigninToken={SIGNIN_TOKEN}")]])
        .expect_env_script_exports(&["AWS_ACCESS_KEY_ID", "KURAMA_AWS"]);
    let after = v.observed.last().stdout.replace(['\r', '\n'], "");
    v.check(
        "the terminal of a console the browser opened never showed its URL or token",
        !after.contains("signin.aws.amazon.com") && !after.contains(SIGNIN_TOKEN),
        after,
    );
    v.finish();
}
#[test]
// The federation endpoint is the fake only in a `test-fakes` build.
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn tui_console_browser_failure_shows_an_error_and_keeps_the_credentials() {
    let mut t = tui::launch(
        Scenario::tui("tui_console_browser_failure_shows_an_error_and_keeps_the_credentials")
            .with_env_script()
            .with_fake_browser()
            .with_env("KURAMA_FAKE_OPEN_EXIT", "1"),
        tui::STANDARD,
    );
    // The URL opener exits 1 after the role was assumed: the TUI stays up,
    // says what failed and which command prints the URL, and quitting hands
    // the credentials to the shell. The URL signs its holder in, so the
    // terminal the TUI leaves behind does not hold it.
    t.wait_for("What you can use (3)")
        .key(Key::Down)
        .key(Key::Char('c'))
        .key(Key::Enter)
        .wait_for("┏ Error ")
        .expect_text("Failed to open the browser:")
        .expect_text("kurama console <PROFILE> --no-browser")
        .expect_text("Credentials are ready for the shell.")
        .snapshot("browser_failed")
        .key(Key::Enter)
        .wait_for("What you can use (3)")
        .expect_no_text("┏ Error ");
    let mut v = t.quit();
    v.expect_exit_code(0)
        .expect_sts_actions(&["AssumeRole"])
        .expect_federation_calls(&[("getSigninToken", RESULT_ACCESS_KEY)])
        .expect_open_calls_containing(&[&["Action=login", &format!("SigninToken={SIGNIN_TOKEN}")]])
        .expect_env_script_exports(&["AWS_ACCESS_KEY_ID", "KURAMA_AWS"]);
    let after = v.observed.last().stdout.replace(['\r', '\n'], "");
    v.check(
        "the terminal after the TUI holds neither the console URL nor its token",
        !after.contains("signin.aws.amazon.com") && !after.contains(SIGNIN_TOKEN),
        after.clone(),
    );
    v.finish();
}
#[test]
fn tui_mfa_prompt_accepts_a_code_and_assumes_the_role() {
    let mut t = tui::launch(
        Scenario::tui("tui_mfa_prompt_accepts_a_code_and_assumes_the_role").with_env_script(),
        tui::STANDARD,
    );
    t.wait_for("What you can use (3)")
        .key(Key::Char('1'))
        .key(Key::End)
        .expect_row_with(&["▸", "aws", "ops-mfa"])
        .key(Key::Enter)
        .wait_for("┏ MFA code ")
        .expect_text("Profile     ops-mfa")
        .expect_text("Device      arn:aws:iam::123456789012:mfa/agent")
        .expect_text("Code        ______")
        .expect_footer_contains("Enter submit")
        .snapshot("prompt")
        .type_text("123456")
        .expect_text("Code        ******")
        .snapshot("typed")
        .key(Key::Enter)
        .wait_for("┏ Success ")
        .expect_text("Profile     ops-mfa")
        .snapshot("success")
        .key(Key::Enter);
    let mut v = t.exit();
    v.expect_exit_code(0)
        .expect_sts_actions(&["AssumeRole"])
        .expect_op_calls(0)
        .expect_env_script_exports(&["AWS_ACCESS_KEY_ID", "KURAMA_AWS"]);
    let call = v.observed.last().sts_calls[0].clone();
    v.check(
        "AssumeRole carries the typed code and the profile's MFA device",
        call.token_code.as_deref() == Some("123456")
            && call.serial_number.as_deref() == Some("arn:aws:iam::123456789012:mfa/agent"),
        format!("{call:?}"),
    );
    v.finish();
}
#[test]
fn tui_incomplete_mfa_code_does_not_submit() {
    let mut t = tui::launch(
        Scenario::tui("tui_incomplete_mfa_code_does_not_submit").with_env_script(),
        tui::STANDARD,
    );
    // Enter on five digits keeps the prompt and calls nothing; the sixth
    // digit makes the next Enter send the code, once.
    t.wait_for("What you can use (3)")
        .key(Key::Char('1'))
        .key(Key::End)
        .expect_row_with(&["▸", "aws", "ops-mfa"])
        .key(Key::Enter)
        .wait_for("┏ MFA code ")
        .type_text("12345")
        .expect_text("Code        *****_")
        .key(Key::Enter)
        .expect_text("┏ MFA code ")
        .expect_text("Code        *****_")
        .expect_footer_contains("Enter submit")
        .expect_no_text("┏ Success ")
        .snapshot("five-digits-after-enter")
        .type_text("6")
        .expect_text("Code        ******")
        .key(Key::Enter)
        .wait_for("┏ Success ")
        .expect_text("Profile     ops-mfa")
        .key(Key::Enter);
    let mut v = t.exit();
    v.expect_exit_code(0)
        .expect_sts_actions(&["AssumeRole"])
        .expect_op_calls(0)
        .expect_env_script_exports(&["AWS_ACCESS_KEY_ID", "KURAMA_AWS"]);
    let calls = v.observed.last().sts_calls.clone();
    v.check(
        "the one AssumeRole carries the six typed digits",
        calls.len() == 1 && calls[0].token_code.as_deref() == Some("123456"),
        format!("{calls:?}"),
    );
    v.finish();
}
#[test]
fn tui_error_modal_returns_to_the_list() {
    let mut t = tui::launch(
        Scenario::tui("tui_error_modal_returns_to_the_list").sts(StsFake::Error {
            code: "AccessDenied",
            message: "User is not authorized to perform: sts:AssumeRole",
        }),
        tui::STANDARD,
    );
    t.wait_for("What you can use (3)")
        .key(Key::Down)
        .key(Key::Enter)
        .wait_for("┏ Error ")
        .expect_text("not authorized to perform: sts:AssumeRole")
        .expect_no_text("WARN")
        .expect_footer_contains("Enter back")
        .snapshot("error")
        .key(Key::Enter)
        .wait_until("the error modal closes", |screen| {
            !screen.contains("┏ Error ")
        })
        .expect_no_text("WARN")
        .expect_row_with(&["▸", "aws", "dev"])
        .expect_footer_contains("q quit")
        .snapshot("back")
        .key(Key::Ctrl('c'));
    let mut v = t.exit();
    v.expect_exit_code(0).expect_sts_actions(&["AssumeRole"]);
    v.finish();
}
#[test]
fn tui_help_modal_and_unicode_names_on_a_small_terminal() {
    let mut t = tui::launch(
        Scenario::tui("tui_help_modal_and_unicode_names_on_a_small_terminal")
            .with_aws_config(UNICODE_AWS_CONFIG),
        tui::SMALL,
    );
    t.wait_for("What you can use (4)")
        .expect_row_with(&["aws", "本番環境-管理者", "needs an MFA code"])
        .expect_row_with(&["aws", "開発環境", "ready"])
        .expect_row_with(&["aws", "platform-engineering-production", "…", "ready"])
        .expect_footer_contains("q quit")
        .snapshot("unicode-80x24")
        .key(Key::F1)
        .wait_for("┏ Help ")
        .expect_text("q or Ctrl-C  quit; q closes a box")
        .expect_footer_contains("Esc close")
        .snapshot("help")
        .key(Key::Esc)
        .wait_until("the help modal closes", |screen| {
            !screen.contains("┏ Help ")
        })
        .expect_footer_contains("q quit");
    let mut v = t.quit();
    v.expect_exit_code(0).expect_sts_actions(&[]);
    v.finish();
}
#[test]
fn tui_inherited_aws_env_never_paints_the_screen() {
    // A shell that already exports AWS_* (after `eval "$(kurama env ...)"`)
    // is the normal place to open the TUI. kurama clears the variables at the
    // SDK boundary and reports it; the report must wait until the terminal is
    // restored instead of being painted over the alternate screen.
    let mut t = tui::launch(
        Scenario::tui("tui_inherited_aws_env_never_paints_the_screen")
            .with_env_script()
            .with_env("AWS_ACCESS_KEY_ID", "ASIASTALE")
            .with_env("AWS_SECRET_ACCESS_KEY", "stale-secret")
            .with_env("AWS_SESSION_TOKEN", "stale-token"),
        tui::STANDARD,
    );
    t.wait_for("What you can use (3)")
        .key(Key::Down)
        .key(Key::Enter)
        .wait_for("┏ Success ")
        .expect_no_text("# Cleared")
        .snapshot("success")
        .key(Key::Enter);
    let mut v = t.exit();
    v.expect_exit_code(0)
        .expect_sts_actions(&["AssumeRole"])
        .expect_stdout_contains("# Cleared 3 AWS environment variable(s)")
        .expect_env_script_exports(&["AWS_ACCESS_KEY_ID"]);
    let call = v.observed.last().sts_calls[0].clone();
    v.check(
        "AssumeRole is signed with the source profile key, not the inherited one",
        call.signing_access_key.as_deref() == Some(SOURCE_ACCESS_KEY),
        format!("signed with {:?}", call.signing_access_key),
    );
    v.finish();
}

/// An action typed in the palette, its words in any order, does what its key
/// does: from another tab, `dev console` is `o` on the dev row, and readonly
/// credentials need no mode.
#[test]
// The federation endpoint is the fake only in a `test-fakes` build.
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn tui_palette_runs_an_action_on_a_profile() {
    let mut t = tui::launch(
        Scenario::tui("tui_palette_runs_an_action_on_a_profile")
            .with_env_script()
            .with_fake_browser(),
        tui::SMALL,
    );
    t.wait_for("What you can use (3)")
        .key(Key::Char('3'))
        .wait_for("APIs (0)")
        .key(Key::Ctrl('k'))
        .wait_for("┏ Go to or run ")
        .type_text("dev console")
        .expect_row_with(&["▸ aws", "console dev", " o  ┃"])
        .snapshot("console")
        .key(Key::Enter)
        .wait_for("Opened console for dev")
        .wait_for("What you can use (3)")
        .expect_row_with(&["▸", "aws", "dev"])
        .key(Key::Ctrl('k'))
        .wait_for("┏ Go to or run ")
        .type_text("readonly dev")
        .expect_row_with(&["▸ aws", "readonly dev", "r Enter  ┃"])
        .key(Key::Enter)
        .wait_for("┏ Success ")
        .key(Key::Enter);
    let mut v = t.exit();
    let assume = StsCallExpect {
        action: Some("AssumeRole".into()),
        role_arn: Some("arn:aws:iam::123456789012:role/Dev".into()),
        policy_arns: Some(Vec::new()),
        ..Default::default()
    };
    let assume_readonly = StsCallExpect {
        policy_arns: Some(vec!["arn:aws:iam::aws:policy/ReadOnlyAccess".into()]),
        ..assume.clone()
    };
    v.expect_exit_code(0)
        .expect_sts_calls(&[assume, assume_readonly])
        .expect_federation_calls(&[("getSigninToken", RESULT_ACCESS_KEY)]);
    v.finish();
}

/// Without a query the palette starts with what was used last: here the
/// explorer that was just open, then what the audit log says a person ran
/// before. The files it reads are the ones kurama keeps anyway.
#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn tui_palette_lists_recent_items_first() {
    let mut t = tui::launch(
        Scenario::tui("tui_palette_lists_recent_items_first")
            .with_extra_config(
                "[audit]\nenabled = true\n\n\
                 [api.pets]\nbase_url = \"{server}/api\"\nopenapi = \"{fixtures}/petstore.json\"\n",
            )
            .with_fake_tools()
            .then_run(&["exec", "dev", "--", "aws", "s3", "ls"]),
        tui::STANDARD,
    );
    t.wait_for("What you can use (4)")
        .expect_row_with(&["▸", "aws", "default"])
        .key(Key::Ctrl('k'))
        .wait_for("the last used first")
        .expect_row_with(&["▸ aws", "dev", "role/Dev"])
        .key(Key::Enter)
        .expect_row_with(&["▸", "aws", "dev"])
        .key(Key::Char('3'))
        .wait_for("APIs (1)")
        .key(Key::Enter)
        .wait_for("鞍馬 kurama api")
        .key(Key::Char('q'))
        .wait_for("APIs (1)")
        .key(Key::Ctrl('k'))
        .wait_for("the last used first")
        .expect_row_with(&["▸ api", "explore pets", "Enter  ┃"])
        .key(Key::Down)
        .expect_row_with(&["▸ aws", "dev", "role/Dev"])
        .snapshot("recent")
        .key(Key::Esc);
    let mut v = t.quit();
    v.expect_exit_code(0).expect_op_calls(0);
    v.finish();
}

/// `Ctrl-K` finds an operation of a description on disk by part of its
/// name and opens its form in the explorer; a URL description that is not
/// cached lists nothing and is not fetched. Leaving the explorer comes back
/// to the home screen.
#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn tui_palette_finds_an_operation_and_opens_its_form() {
    let mut t = tui::launch(
        Scenario::tui("tui_palette_finds_an_operation_and_opens_its_form").with_extra_config(
            "[api.pets]\nbase_url = \"{server}/api\"\nopenapi = \"{fixtures}/petstore.json\"\n\n\
             [api.remote]\nbase_url = \"{server}/api\"\nopenapi = \"{server}/spec/petstore.json\"\n",
        ),
        tui::SMALL,
    );
    t.wait_for("What you can use (5)")
        .expect_footer_contains("^K go to")
        .key(Key::Ctrl('k'))
        .wait_for("┏ Go to or run ")
        .type_text("petget")
        .wait_for("op       pets/get")
        .expect_row_with(&["▸ op", "pets/get", "pets  GET /pets/{petId}"])
        .expect_no_text("remote  GET")
        .snapshot("palette")
        .key(Key::Enter)
        .wait_for("┏ pets/get  GET /pets/{petId} ")
        .expect_row_with(&["▸", "petId*"])
        .snapshot("form")
        .type_text("p1")
        .key(Key::Enter)
        .wait_for("HTTP 200 OK")
        .expect_text("\"path\": \"/api/pets/p1\"")
        .key(Key::Char('q'))
        .wait_for("What you can use (5)")
        .expect_row_with(&["▸", "api", "pets"])
        .snapshot("back-home")
        // The request that was just sent is one to go back to.
        .key(Key::Ctrl('k'))
        .wait_for("the last used first")
        .expect_row_with(&["history", "pets/get", "petId=p1"])
        .type_text("petId=p1")
        .wait_for("history  pets/get")
        .key(Key::Esc);
    let mut v = t.quit();
    v.expect_exit_code(0)
        .expect_sts_actions(&[])
        .expect_op_calls(0)
        .expect_token_grants(&[]);
    let run = v.observed.last().clone();
    v.check(
        "one API call, the form's, and no description fetched",
        run.api_calls.len() == 1
            && run.api_calls[0].path == "/api/pets/p1"
            && run.spec_calls.is_empty(),
        format!("api {:?} spec {:?}", run.api_calls, run.spec_calls),
    );
    v.finish();
}

#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn tui_activity_shows_audit_entries_as_they_are_appended() {
    // `kurama audit --watch` shows what the audit log holds, then each call
    // an agent makes while it is open, within a second of the call's end: a
    // write the [agent] policy refused reads `refused`. Neither the query
    // string, concrete path nor a header reaches the screen. An unnamed
    // route cannot be copied, `/` narrows the calls, and
    // the monitor never writes the log it reads. The monitor is the
    // person's: KURAMA_AGENT marks only the calls, since an agent's run
    // opens no screen.
    let mut t = tui::launch_command_for_a_person(
        Scenario::tui("tui_activity_shows_audit_entries_as_they_are_appended")
            .with_extra_config("[api.public]\nbase_url = \"{server}/api\"\n")
            .with_env("KURAMA_AGENT", "1")
            .with_fake_tools()
            .then_run(&["api", "public", "/user?token=query-secret"]),
        tui::STANDARD,
        &["audit", "--watch"],
    );
    t.wait_for("Calls (1)")
        .expect_row_with(&["api", "public", "GET", "200"])
        .run_beside(&[
            "api",
            "public",
            "/items",
            "-d",
            "{\"name\":\"x\"}",
            "-H",
            "X-Trace: header-secret",
        ]);
    let appended = std::time::Instant::now();
    t.wait_for("Calls (2)");
    let shown_after = appended.elapsed();
    t.check(
        "an appended call is on screen within a second",
        shown_after < std::time::Duration::from_secs(1),
        format!("shown after {shown_after:?}"),
    )
    .expect_row_with(&["▸", "api", "public", "POST", "refused"])
    .expect_text("AGENT_POLICY_DENIED")
    .expect_no_text("query-secret")
    .expect_no_text("header-secret")
    .expect_no_text("X-Trace")
    .snapshot("appended");
    let log = t.home_file(".local/state/kurama/audit.jsonl");
    t.key(Key::Char('y'))
        .wait_for("This entry does not name a call to make again")
        .expect_no_text("/api/items")
        .snapshot("private");
    // A search keeps the calls that have each word; q is typed into it.
    t.key(Key::Char('/'))
        .type_text("agent q")
        .wait_for("Calls 0/2  /agent q_")
        .expect_text("No recorded call has")
        .key(Key::Backspace)
        .type_text("get")
        .wait_for("Calls 1/2  /agent get_")
        .expect_row_with(&["▸", "api", "public", "GET", "200"])
        .expect_no_text("POST")
        .key(Key::Enter)
        .wait_for("Esc clear search")
        .snapshot("search")
        .key(Key::Esc)
        .wait_for("Calls (2) since ")
        .expect_row_with(&["▸", "api", "public", "GET", "200"])
        .expect_row_with(&["api", "public", "POST", "refused"]);
    let after = t.home_file(".local/state/kurama/audit.jsonl");
    t.check(
        "the monitor never writes the audit log it reads",
        after == log && log.lines().count() == 2,
        format!("before: {log:?}\nafter: {after:?}"),
    );
    let mut v = t.quit();
    v.expect_exit_code(0);
    let copied = v.observed.last().clipboard_calls.clone();
    v.check(
        "a concrete request is never copied from the log",
        copied.is_empty(),
        format!("{copied:?}"),
    );
    v.finish();
}

#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn tui_without_configuration_lists_the_files_found_here() {
    // No AWS profile and no section: the files come before what can be
    // connected, and finding them reads names only -- no STS, 1Password,
    // token endpoint or API call, and nothing written.
    let mut t = tui::launch(
        Scenario::tui("tui_without_configuration_lists_the_files_found_here")
            .with_files_here()
            .without_aws_files()
            .with_config("[onepassword]\nenabled = false\n"),
        tui::SMALL,
    );
    t.wait_for("What you can use (3)  + 16 to connect")
        .expect_row_with(&["▸", "db", "app.sqlite3", "found here"])
        .expect_row_with(&["+", "aws", "AWS roles"])
        .key(Key::Char('4'))
        .wait_for("Databases (1)")
        .expect_row_with(&["▸", "db", "app.sqlite3", "found here"])
        .expect_footer_contains("Enter open")
        .snapshot("db")
        .key(Key::Char('5'))
        .wait_for("Data (2)")
        .expect_row_with(&["▸", "data", "orders.csv", "found here"])
        .expect_row_with(&["data", "q4 events.jsonl", "found here"])
        .snapshot("data")
        .resize(tui::STANDARD)
        .wait_for("Next        Enter opens the data explorer")
        .key(Key::Down)
        .expect_row_with(&["▸", "data", "q4 events.jsonl"])
        .snapshot("data-detail");
    let screen = t.screen_text();
    t.check(
        "no other file and no file of a subdirectory is listed",
        !screen.contains("notes.txt") && !screen.contains("deep.csv"),
        screen,
    );
    let mut v = t.quit();
    v.expect_exit_code(0)
        .expect_sts_actions(&[])
        .expect_op_calls(0)
        .expect_token_grants(&[]);
    let calls = v.observed.last().api_calls.len();
    v.check("no API call", calls == 0, format!("{calls} calls"));
    v.finish();
}

#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn tui_opens_a_found_sqlite_file_in_the_explorer() {
    let mut t = tui::launch(
        Scenario::tui("tui_opens_a_found_sqlite_file_in_the_explorer")
            .with_files_here()
            .without_aws_files()
            .with_config("[onepassword]\nenabled = false\n"),
        tui::STANDARD,
    );
    // One Enter: the file is the first row.
    t.wait_for("What you can use (3)")
        .key(Key::Enter)
        .wait_for("kurama db")
        .wait_for("Tables")
        .expect_text("app.sqlite3")
        .snapshot("explorer")
        .key(Key::Char('q'))
        .wait_for("What you can use (3)")
        .expect_row_with(&["▸", "db", "app.sqlite3", "found here"]);
    let mut v = t.quit();
    v.expect_exit_code(0)
        .expect_sts_actions(&[])
        .expect_op_calls(0);
    v.finish();
}

#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn tui_without_profiles_offers_no_default_row() {
    // `kurama env default` works on a machine whose keys come from elsewhere,
    // but a row nothing backs is a dead end: Enter had nothing to assume.
    let mut t = tui::launch(
        Scenario::tui("tui_without_profiles_offers_no_default_row")
            .without_aws_files()
            .with_config("[onepassword]\nenabled = false\n"),
        tui::SMALL,
    );
    t.wait_for("Nothing is connected yet.")
        .expect_no_text("default")
        .key(Key::Char('1'))
        .wait_for("AWS profiles (0)  + 1 to connect")
        .expect_row_with(&["▸", "+", "aws", "AWS roles"])
        .snapshot("aws")
        .key(Key::Enter)
        .wait_for("Connect AWS")
        .expect_text("aws configure")
        .key(Key::Esc)
        .key(Key::Char('4'))
        .wait_for("Databases (0)")
        .expect_text("kurama db ./app.sqlite")
        .expect_footer_contains("Tab next tab")
        .snapshot("db")
        .key(Key::Char('2'))
        .wait_for("Auth sources (0)")
        .expect_text("No sources yet.")
        .expect_footer_contains("a connect more")
        .snapshot("auth");
    let mut v = t.quit();
    v.expect_exit_code(0)
        .expect_sts_actions(&[])
        .expect_op_calls(0);
    v.finish();
}

#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn tui_keeps_the_default_row_a_credentials_file_backs() {
    // `[default]` in ~/.aws/credentials and `dev` alone in ~/.aws/config:
    // both have a row, and the screen opens on them although a data file is
    // here too.
    let mut t = tui::launch(
        Scenario::tui("tui_keeps_the_default_row_a_credentials_file_backs")
            .with_files_here()
            .with_aws_config("[profile dev]\nregion = ap-northeast-1\n")
            .with_config("[onepassword]\nenabled = false\n"),
        tui::SMALL,
    );
    t.wait_for("What you can use (5)")
        .expect_row_with(&["▸", "aws", "default"])
        .key(Key::Char('1'))
        .wait_for("AWS profiles (2)")
        .expect_row_with(&["▸", "aws", "default"])
        .expect_row_with(&["aws", "dev"]);
    let mut v = t.quit();
    v.expect_exit_code(0).expect_sts_actions(&[]);
    v.finish();
}

#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn tui_missing_credentials_show_a_cause_and_a_next_step() {
    // `dev` assumes a role with the keys of `default`, and the machine has
    // none. The SDK's own text for that fills the screen with a Debug tree.
    let mut t = tui::launch(
        Scenario::tui("tui_missing_credentials_show_a_cause_and_a_next_step")
            .with_env("AWS_SHARED_CREDENTIALS_FILE", "/nonexistent/credentials"),
        tui::SMALL,
    );
    t.wait_for("What you can use (3)")
        .key(Key::Down)
        .expect_row_with(&["▸", "aws", "dev"])
        .key(Key::Enter)
        .wait_for("AWS_CREDENTIALS_MISSING")
        .expect_text("no AWS credentials were found")
        .expect_text("source_profile")
        .expect_no_text("CredentialsNotLoaded")
        .expect_no_text("Network error")
        .expect_footer_contains("Enter back")
        .snapshot("error")
        .key(Key::Esc)
        .wait_for("What you can use (3)");
    let mut v = t.quit();
    v.expect_exit_code(0)
        .expect_sts_actions(&[])
        .expect_no_files_written();
    v.finish();
}

#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn tui_enter_signs_in_to_an_sso_profile() {
    // Enter leaves the screen for the sign-in and goes on with the role. A
    // browser that does not open is an error on the screen, with the list
    // behind it, and Ctrl-C gives up a sign-in that nobody approves.
    let scenario = || {
        Scenario::tui("tui_enter_signs_in_to_an_sso_profile")
            .with_fake_browser()
            .with_env_script()
            .with_aws_config(
                "[profile corp]\nsso_session = corp\nsso_account_id = 111122223333\n\
                 sso_role_name = Reader\nregion = eu-west-1\n\n\
                 [sso-session corp]\nsso_start_url = https://corp.awsapps.com/start\n\
                 sso_region = eu-west-1\n",
            )
    };
    let mut t = tui::launch(
        scenario().with_env("KURAMA_FAKE_OPEN_EXIT", "1"),
        tui::STANDARD,
    );
    t.wait_for("What you can use (2)")
        .expect_row_with(&["aws", "corp", "needs login"])
        .expect_text("Enter logs in, then assumes the role")
        .key(Key::Enter)
        .wait_for("the browser did not open")
        .expect_text("kurama login corp --no-browser")
        .key(Key::Esc)
        .wait_for("What you can use (2)");
    let mut v = t.quit();
    v.expect_exit_code(0)
        .expect_oauth_paths(&["/client/register"]);
    v.finish();

    let mut t = tui::launch(scenario(), tui::STANDARD);
    t.wait_for("What you can use (2)")
        .key(Key::Enter)
        .wait_for("┏ Success ")
        .expect_text("corp")
        .key(Key::Enter);
    let mut v = t.exit();
    v.expect_exit_code(0)
        .expect_oauth_paths(&["/client/register", "/token"])
        .expect_open_calls_containing(&[&["https://oidc.eu-west-1.amazonaws.com/authorize?"]])
        .expect_env_script_exports(&["AWS_ACCESS_KEY_ID", "KURAMA_AWS"]);
    v.finish();

    let nobody_approves = scenario().with_aws_config(
        "[profile corp]\nsso_start_url = https://waiting.awsapps.com/start\n\
         sso_region = eu-west-1\nsso_account_id = 111122223333\nsso_role_name = Reader\n",
    );
    let mut t = tui::launch(nobody_approves, tui::STANDARD);
    t.wait_for("What you can use (2)")
        .key(Key::Enter)
        .wait_for("Ctrl-C to give up")
        .key(Key::Ctrl('c'))
        .wait_for("Stopped with Ctrl-C")
        .expect_row_with(&["▸", "aws", "corp", "needs login"]);
    let mut v = t.quit();
    v.expect_exit_code(0).expect_sts_actions(&[]);
    v.finish();
}

#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn tui_a_failed_handoff_returns_to_its_tab() {
    // Two commands the home screen runs for a row fail: a login whose secret
    // is in a locked 1Password (a person has to act) and an explorer on a
    // file that is not a database. Both used to end kurama. The tab, the
    // search and the row are as they were after.
    let mut t = tui::launch(
        Scenario::tui("tui_a_failed_handoff_returns_to_its_tab")
            .with_home_file("broken.sqlite3", "not a database, only its name")
            .onepassword(OnePassword::NotSignedIn)
            .with_token_store()
            .with_extra_config(
                r#"
[auth.svc]
kind = "oauth"
grant_type = "client_credentials"
token_url = "{server}/oauth/token"
client_id = "svc-client"
client_secret = "op://Agent/Service/client_secret"
"#,
            ),
        tui::STANDARD,
    );
    t.wait_for("What you can use (5)")
        .key(Key::Char('2'))
        .wait_for("Auth sources (1)")
        .key(Key::Char('/'))
        .type_text("sv")
        .key(Key::Enter)
        .wait_for("Found 1 of 1  /sv ")
        .key(Key::Enter)
        .wait_for("SECRET_UNAVAILABLE")
        .expect_text("Found 1 of 1  /sv ")
        .expect_text("run `op signin`")
        .snapshot("login")
        .key(Key::Esc)
        .expect_row_with(&["▸", "auth", "svc"])
        .expect_footer_contains("Enter login")
        .key(Key::Esc)
        .wait_for("Auth sources (1)")
        .key(Key::Char('4'))
        .wait_for("Databases (1)")
        .key(Key::Enter)
        .wait_for("DB_")
        .expect_text("Databases (1)")
        .snapshot("explorer")
        .key(Key::Esc)
        .expect_row_with(&["▸", "db", "broken.sqlite3"])
        .key(Key::Char('0'))
        .wait_for("What you can use (5)")
        .expect_row_with(&["▸", "db", "broken.sqlite3"]);
    let mut v = t.quit();
    v.expect_exit_code(0)
        .expect_sts_actions(&[])
        .expect_token_grants(&[]);
    v.finish();
}

#[test]
fn tui_esc_stops_a_running_assume_role() {
    // The screen stays live while STS is slow, and `Esc` is final: the answer
    // that arrives later opens nothing and exports nothing.
    let mut t = tui::launch(
        Scenario::tui("tui_esc_stops_a_running_assume_role")
            .sts(StsFake::Slow(3))
            .with_env_script(),
        tui::STANDARD,
    );
    t.wait_for("What you can use (3)")
        .key(Key::Down)
        .expect_row_with(&["▸", "aws", "dev"])
        .key(Key::Enter)
        .wait_for("Assuming the role of dev")
        .expect_footer_contains("Esc stop")
        .wait_for("1 s")
        .resize(tui::SMALL)
        .wait_for("Assuming the role of dev")
        .snapshot("running")
        .key(Key::Esc)
        .wait_until("the list is back", |screen| !screen.contains("Assuming"))
        .key(Key::Down)
        .expect_row_with(&["▸", "aws", "ops-mfa"]);
    std::thread::sleep(std::time::Duration::from_secs(3));
    t.expect_no_text("Success").expect_no_text("Error");
    let mut v = t.quit();
    v.expect_exit_code(0).expect_sts_actions(&["AssumeRole"]);
    v.check(
        "the stopped request exports nothing",
        v.observed.env_script.is_none(),
        format!("{:?}", v.observed.env_script.is_some()),
    );
    v.finish();
}

#[test]
// The federation endpoint is the fake only in a `test-fakes` build.
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn tui_browsing_continues_while_a_console_opens() {
    let mut t = tui::launch(
        Scenario::tui("tui_browsing_continues_while_a_console_opens")
            .sts(StsFake::Slow(4))
            .with_fake_browser(),
        tui::STANDARD,
    );
    t.wait_for("What you can use (3)")
        .key(Key::Down)
        .key(Key::Char('o'))
        .wait_for("Opening console…")
        .expect_footer_contains("Esc stop")
        .key(Key::Down)
        .expect_row_with(&["▸", "aws", "ops-mfa"])
        .snapshot("browsing")
        .key(Key::Char('2'))
        .wait_for("Auth sources (0)")
        .expect_text("Opening console…")
        .key(Key::Char('1'))
        // One request at a time: this one waits for a person's decision.
        .key(Key::Enter)
        .wait_for("Esc first: the console for dev is opening")
        .wait_for("Opened console for dev")
        .expect_row_with(&["▸", "aws", "ops-mfa"]);
    let mut v = t.quit();
    v.expect_exit_code(0)
        .expect_sts_actions(&["AssumeRole"])
        .expect_federation_calls(&[("getSigninToken", RESULT_ACCESS_KEY)])
        .expect_open_calls_containing(&[&["Action=login"]]);
    v.finish();
}

#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn tui_keeps_the_default_row_1password_has_keys_for() {
    // No AWS file at all: the row stays because the settings name an item,
    // and 1Password itself is not asked before Enter.
    let mut t = tui::launch(
        Scenario::tui("tui_keeps_the_default_row_1password_has_keys_for")
            .with_files_here()
            .without_aws_files()
            .onepassword(OnePassword::Enabled),
        tui::SMALL,
    );
    t.wait_for("What you can use (4)")
        .expect_row_with(&["▸", "aws", "default"]);
    let mut v = t.quit();
    v.expect_exit_code(0)
        .expect_sts_actions(&[])
        .expect_op_calls(0);
    v.finish();
}

#[test]
// The federation endpoint is the fake only in a `test-fakes` build.
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn tui_esc_while_the_browser_starts_exports_nothing() {
    // The role is there and the browser takes its time: `Esc` still means
    // that the shell gets nothing.
    let mut t = tui::launch(
        Scenario::tui("tui_esc_while_the_browser_starts_exports_nothing")
            .with_env_script()
            .with_fake_browser()
            .with_env("KURAMA_FAKE_OPEN_DELAY", "3"),
        tui::STANDARD,
    );
    t.wait_for("What you can use (3)")
        .key(Key::Down)
        .key(Key::Char('c'))
        .key(Key::Enter)
        .wait_for("Opening the console for dev")
        .wait_for("2 s")
        .key(Key::Esc)
        .wait_for("Stopped: dev was not assumed")
        .snapshot("stopped");
    let mut v = t.quit();
    v.expect_exit_code(0).expect_sts_actions(&["AssumeRole"]);
    v.check(
        "the role that was there is not exported",
        v.observed.env_script.is_none(),
        format!("{:?}", v.observed.env_script.is_some()),
    );
    v.finish();
}

#[test]
fn tui_esc_ends_the_wait_for_1password_at_once() {
    // Nobody answers the prompt. After `Esc` no second read follows it, and
    // the next request asks at once instead of waiting for the first. `q`
    // takes the prompt with it as well.
    let mut t = tui::launch(
        Scenario::tui("tui_esc_ends_the_wait_for_1password_at_once")
            .with_aws_config(
                "[profile src]\nregion = ap-northeast-1\n\n\
                 [profile ops]\nrole_arn = arn:aws:iam::123456789012:role/Ops\n\
                 source_profile = src\nmfa_serial = arn:aws:iam::123456789012:mfa/agent\n",
            )
            .with_home_file(".aws/credentials", "[src]\n")
            .onepassword(OnePassword::Hangs)
            .with_env_script(),
        tui::STANDARD,
    );
    t.wait_for("What you can use (2)")
        .expect_row_with(&["▸", "aws", "ops"]);
    for asked in 1..=2 {
        t.key(Key::Enter)
            .wait_for("Assuming the role of ops")
            .wait_for_op_calls("--otp", asked)
            .key(Key::Esc)
            .wait_for("Stopped: ops was not assumed");
    }
    std::thread::sleep(std::time::Duration::from_secs(1));
    t.key(Key::Enter).wait_for_op_calls("--otp", 3);
    let mut v = t.quit();
    v.expect_exit_code(0)
        .expect_sts_actions(&[])
        .expect_op_calls_containing("--otp", 3)
        .expect_op_calls_containing("--format json", 0);
    v.finish();
}

#[test]
fn tui_the_first_key_after_an_explorer_reaches_the_home_screen() {
    // The explorer's keyboard thread must be gone before the home screen is
    // back, or it takes the next key. Several rounds: it was a race.
    let mut t = tui::launch(
        Scenario::tui("tui_the_first_key_after_an_explorer_reaches_the_home_screen")
            .with_files_here(),
        tui::SMALL,
    );
    t.wait_for("What you can use (6)").key(Key::Char('4'));
    for _ in 0..8 {
        t.wait_for("Databases (1)")
            .key(Key::Enter)
            .wait_for("Tables (")
            .key(Key::Char('q'))
            .wait_for("Databases (1)")
            .key(Key::Char('5'))
            .wait_for("Data (2)")
            .key(Key::Char('4'));
    }
    let mut v = t.quit();
    v.expect_exit_code(0).expect_sts_actions(&[]);
    v.finish();
}
