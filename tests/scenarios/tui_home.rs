//! Runtime verification scenarios of the home screen's one list: what it
//! holds, how it is filtered and searched, and what Enter leads to.
//! `tests/scenarios/main.rs` holds the naming rule and what each scenario
//! writes.

use crate::support::tui::{self, Key};
use crate::support::{STORED_ACCESS_TOKEN, Scenario, stored_token_json};

/// Every provider the catalog can connect.
const PROVIDERS: [&str; 15] = [
    "github",
    "github-oauth",
    "google-sheets",
    "google-docs",
    "google-drive",
    "linear",
    "linear-oauth",
    "elevenlabs",
    "openai",
    "slack",
    "contentful",
    "fireworks",
    "jira",
    "zendesk",
    "backlog",
];

#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn tui_home_with_nothing_configured_lists_what_to_connect() {
    // The first screen of a person who configured nothing: what can be
    // connected, each once and all of it at 80x24, and one Enter starts it.
    let mut t = tui::launch(
        Scenario::tui("tui_home_with_nothing_configured_lists_what_to_connect")
            .without_aws_files()
            .with_config("[onepassword]\nenabled = false\n")
            .with_token_store(),
        tui::SMALL,
    );
    t.wait_for("Nothing is connected yet. Choose one, then Enter")
        .expect_row_with(&["▸", "+", "aws", "~/.aws"])
        .expect_footer_contains("Enter how to connect")
        .snapshot("home");
    let shown = t.home_rows();
    let offered = PROVIDERS.map(|provider| format!("api {provider}"));
    t.check(
        "AWS, then every provider once",
        shown[0] == "aws aws" && shown[1..] == offered,
        format!("{shown:?}"),
    )
    .key(Key::Enter)
    .wait_for("aws configure")
    .expect_text("role_arn = arn:aws:iam::")
    .snapshot("aws")
    .key(Key::Esc)
    .key(Key::Down)
    .expect_row_with(&["▸", "+", "api", "github", "GitHub REST API"])
    .expect_footer_contains("Enter connect")
    .key(Key::Enter)
    .wait_for("Where is the token kept?")
    .expect_text("Add github")
    .snapshot("github")
    .key(Key::Esc)
    .wait_for("Nothing is connected yet")
    .expect_row_with(&["▸", "+", "api", "github"])
    // A kind with nothing in it says what to do as well.
    .key(Key::Char('3'))
    .wait_for("APIs (0)  + 15 to connect")
    .expect_row_with(&["▸", "+", "api", "github"])
    .key(Key::Char('2'))
    .wait_for("Auth sources (0)")
    .expect_text("a lists them")
    .snapshot("auth");
    let mut v = t.quit();
    v.expect_exit_code(0)
        .expect_sts_actions(&[])
        .expect_op_calls(0)
        .expect_token_grants(&[])
        .expect_no_files_written();
    v.finish();
}

/// One of every kind: an API with its login, a source without an API, a
/// database, a data workspace and an S3 connection.
const EVERY_KIND_CONFIG: &str = concat!(
    "[auth.github]\nkind = \"oauth\"\ngrant_type = \"authorization_code\"\n",
    "auth_url = \"{server}/oauth/authorize\"\ntoken_url = \"{server}/oauth/token\"\n",
    "client_id = \"gh-client\"\n\n",
    "[api.github]\nbase_url = \"{server}/api\"\nauth = \"github\"\n",
    "openapi = \"{fixtures}/petstore.json\"\n\n",
    "[auth.deploy]\nkind = \"token\"\ntoken = \"op://Agent/deploy/credential\"\n\n",
    "[db.app]\nengine = \"sqlite\"\npath = \"",
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/db/app.sqlite3\"\n\n",
    "[data.events]\nroot_dir = \"",
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/data\"\n",
    "[[data.events.sources]]\nname = \"events\"\npath = \"events.jsonl\"\n\n",
    "[s3.assets]\naws_profile = \"dev\"\n",
);

#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn tui_home_lists_every_kind_in_one_list() {
    // What there is comes first and what can be connected after it. The
    // source of an API is its login, not a row. A kind and a search narrow
    // the same list, and the way back from an explorer keeps both.
    let mut t = tui::launch(
        Scenario::tui("tui_home_lists_every_kind_in_one_list")
            .with_files_here()
            .with_extra_config(EVERY_KIND_CONFIG)
            .with_stored_token(
                "github",
                &stored_token_json(STORED_ACCESS_TOKEN, 3600, false),
            ),
        tui::STANDARD,
    );
    t.wait_for("What you can use (11)  + 13 to connect")
        .expect_row_with(&["▸", "aws", "default"])
        .expect_row_with(&["api", "github", "valid ("])
        .expect_footer_contains("Enter assume")
        .snapshot("all");
    let shown = t.home_rows();
    let mine = [
        "aws default",
        "aws dev",
        "aws ops-mfa",
        "api github",
        "auth deploy",
        "db app",
        "data events",
        "s3 assets",
        "db ./app.sqlite3",
        "data ./orders.csv",
        "data ./q4",
    ];
    t.check(
        "one list in the order of the kinds, the files found here last",
        shown[..mine.len()] == mine && shown[mine.len()] == "api google-sheets",
        format!("{shown:?}"),
    )
    .key(Key::Char('2'))
    .wait_for("Auth sources (2)")
    .expect_row_with(&["▸", "auth", "deploy", "not_checked"])
    .expect_row_with(&["auth", "github", "valid ("])
    .key(Key::Char('4'))
    .wait_for("Databases (2)")
    .key(Key::Char('/'))
    .type_text("sqlite")
    .wait_for("Databases 1/2  /sqlite_")
    .key(Key::Enter)
    .expect_row_with(&["▸", "db", "./app.sqlite3"])
    .expect_footer_contains("Enter open")
    .key(Key::Enter)
    .wait_for("Tables (")
    .key(Key::Char('q'))
    .wait_for("Databases 1/2  /sqlite ")
    .expect_row_with(&["▸", "db", "./app.sqlite3"])
    // The row stays the selected one when the rest is back.
    .key(Key::Esc)
    .wait_for("Databases (2)")
    .expect_row_with(&["▸", "db", "./app.sqlite3"])
    .key(Key::Char('0'))
    .wait_for("What you can use (11)")
    .expect_row_with(&["▸", "db", "./app.sqlite3"])
    // A provider that is connected can be added for a second account.
    .key(Key::Char('a'))
    .wait_for("Go to or run")
    .type_text("github")
    .wait_for("▸ kurama   add github ")
    .key(Key::Esc);
    let mut v = t.quit();
    v.expect_exit_code(0)
        .expect_sts_actions(&[])
        .expect_op_calls(0)
        .expect_token_grants(&[]);
    let calls = v.observed.last().api_calls.len();
    v.check("no API call", calls == 0, format!("{calls} calls"));
    v.finish();
}

/// Two APIs whose source needs a login in the browser, one without a
/// description, and one whose login cannot work.
const SIGNED_OUT_CONFIG: &str = "\
[auth.github]
kind = \"oauth\"
grant_type = \"authorization_code\"
auth_url = \"{server}/oauth/authorize\"
token_url = \"{server}/oauth/token\"
client_id = \"gh-client\"

[api.github]
base_url = \"{server}/api\"
openapi = \"{fixtures}/petstore.json\"

[auth.notes]
kind = \"oauth\"
grant_type = \"authorization_code\"
auth_url = \"{server}/oauth/authorize\"
token_url = \"{server}/oauth/token\"
client_id = \"notes-client\"

[api.notes]
base_url = \"{server}/api\"

[auth.zeta]
kind = \"oauth\"
grant_type = \"authorization_code\"
auth_url = \"{server}/oauth/authorize\"
token_url = \"{server}/oauth/token\"
client_id = \"zeta-client\"
client_secret = \"aws-ssm://nobody/zeta/client-secret\"

[api.zeta]
base_url = \"{server}/api\"
openapi = \"{fixtures}/petstore.json\"
";

#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn tui_enter_on_an_api_signs_in_first() {
    // Enter on an API nobody signed in to: the login opens the browser, and
    // the explorer opens after it. One without a description says how to
    // call it instead, and a login that fails opens nothing.
    let mut t = tui::launch(
        Scenario::tui("tui_enter_on_an_api_signs_in_first")
            .with_fake_browser()
            .with_token_store()
            .with_extra_config(SIGNED_OUT_CONFIG),
        tui::STANDARD,
    );
    t.wait_for("What you can use (6)")
        .key(Key::Char('3'))
        .wait_for("APIs (3)")
        .expect_row_with(&["▸", "api", "github", "none"])
        .expect_text("Next        Enter logs in, then explores it")
        .expect_footer_contains("Enter log in and explore")
        .snapshot("signed-out")
        .key(Key::Enter)
        .wait_for("鞍馬 kurama api")
        .wait_for("Operations (5)")
        .key(Key::Char('q'))
        .wait_for("APIs (3)")
        .expect_row_with(&["▸", "api", "github", "valid ("])
        .expect_footer_contains("Enter explore")
        .snapshot("signed-in")
        .key(Key::Down)
        .expect_row_with(&["▸", "api", "notes", "none"])
        .key(Key::Enter)
        .wait_for("Call it: kurama api notes /<path>")
        .expect_row_with(&["▸", "api", "notes", "valid ("])
        .snapshot("how-to-call")
        .key(Key::Esc)
        .key(Key::Down)
        .expect_row_with(&["▸", "api", "zeta", "none"])
        .key(Key::Enter)
        .wait_for("SECRET_INVALID")
        .expect_no_text("鞍馬 kurama api")
        .snapshot("failed")
        .key(Key::Esc)
        .expect_row_with(&["▸", "api", "zeta", "none"]);
    let mut v = t.quit();
    v.expect_exit_code(0)
        .expect_sts_actions(&[])
        .expect_token_grants(&["authorization_code", "authorization_code"]);
    let opened = v.observed.last().open_calls.clone();
    v.check(
        "one page in the browser for each login that could start",
        opened.len() == 2
            && opened[0].contains("client_id=gh-client")
            && opened[1].contains("client_id=notes-client"),
        format!("{opened:?}"),
    );
    v.finish();
}
