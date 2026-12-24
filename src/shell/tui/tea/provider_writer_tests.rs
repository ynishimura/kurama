//! Tests of what the dialog asks of config.toml, on a file of their own.

use std::path::PathBuf;

use super::*;
use crate::adapters::utils::test_env;
use crate::domain::types::preset::{Input, PRESETS, find_preset};
use crate::ports::StoreError;
use crate::shell::tui::components::Modal;
use crate::shell::tui::layout::dialog_rows;
use crate::shell::tui::tea::add_provider::{NOT_KEPT, Question, Step};
use crate::shell::tui::tea::add_provider_view::body;
use crate::shell::tui::tea::messages::TuiMessage;
use crate::shell::tui::tea::update::{Screen, TuiModel, tea_update};
use crossterm::event::{KeyCode, KeyEvent};
use ratatui::layout::Rect;

/// A config.toml and an AWS config that kurama reads until it drops.
struct Files {
    directory: tempfile::TempDir,
    before: Vec<(&'static str, Option<std::ffi::OsString>)>,
}

impl Files {
    fn new(config: &str, aws_config: &str) -> Self {
        let directory = tempfile::tempdir().unwrap();
        let before = ["KURAMA_CONFIG_PATH", "AWS_CONFIG_FILE"]
            .map(|name| (name, std::env::var_os(name)))
            .into();
        let files = Self { directory, before };
        for (name, file, text) in [
            ("KURAMA_CONFIG_PATH", "config.toml", config),
            ("AWS_CONFIG_FILE", "aws-config", aws_config),
        ] {
            std::fs::write(files.file(file), text).unwrap();
            test_env::set(name, files.file(file));
        }
        files
    }

    fn file(&self, name: &str) -> PathBuf {
        self.directory.path().join(name)
    }

    fn config(&self) -> String {
        std::fs::read_to_string(self.file("config.toml")).unwrap()
    }
}

impl Drop for Files {
    fn drop(&mut self) {
        for (name, value) in &self.before {
            test_env::set_or_remove(name, value.as_ref());
        }
    }
}

/// `op` where a file is that can be run.
fn with_op() -> Config {
    Config::parse("[onepassword]\ncli_path = \"/bin/sh\"\nvault = \"Agent\"\n").unwrap()
}

fn without_op() -> Config {
    Config::parse("[onepassword]\ncli_path = \"/nonexistent/op\"\n").unwrap()
}

fn request(inputs: &[(&str, &str)]) -> PresetRequest {
    PresetRequest {
        inputs: inputs
            .iter()
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect(),
        ..PresetRequest::default()
    }
}

/// Where nothing can keep a pasted key.
fn machine<'a>(config: &'a Config, aws_profile: Option<&'a str>) -> Machine<'a> {
    Machine {
        config,
        aws_profile,
        keeps_keys_in: None,
        has_key: |_| Ok(false),
    }
}

async fn planned(id: &str, request: &PresetRequest) -> PlannedProvider {
    let preset = find_preset(id).unwrap();
    let config = with_op();
    plan_provider(preset, request, &machine(&config, None))
        .await
        .0
}

fn refusal(planned: PlannedProvider) -> (Asked, String) {
    match planned {
        PlannedProvider::Refuses { asked, why } => (asked, why),
        other => panic!("{other:?}"),
    }
}

fn help(planned: PlannedProvider) -> String {
    match planned {
        PlannedProvider::Asks { help, .. } => help.join("\n"),
        other => panic!("{other:?}"),
    }
}

/// Every preset of the catalog, answered question by question on a machine
/// that offers all there is to say: nothing of a question is cut on the
/// smallest terminal the screens are made for, and the last answer leads to
/// the sections.
#[tokio::test]
#[serial_test::serial]
async fn every_preset_can_be_answered_on_a_small_terminal() {
    let _files = Files::new("", "");
    let config = with_op();
    let small = Rect::new(0, 0, 80, 24);
    let width = Modal::content_width_within(small, 100);
    let enter = || TuiMessage::Key(KeyEvent::from(KeyCode::Enter));
    let stores = [None, Some("Linux desktop keyring (Secret Service)")];
    for (preset, keeps_keys_in) in PRESETS
        .iter()
        .flat_map(|preset| stores.map(|store| (preset, store)))
    {
        let mut result =
            super::super::add_provider::start_adding(TuiModel::new(false, false), preset);
        for _ in 0..=preset.inputs.len() {
            let Screen::AddProvider(dialog) = &result.model.screen else {
                panic!("{}: the dialog closed", preset.id);
            };
            let request = dialog.request();
            let machine = Machine {
                keeps_keys_in,
                ..machine(&config, Some("dev"))
            };
            let (planned, _) = plan_provider(preset, &request, &machine).await;
            result = tea_update(result.model, TuiMessage::ProviderPlanned(planned));
            let Screen::AddProvider(dialog) = &result.model.screen else {
                panic!("{}: the dialog closed", preset.id);
            };
            let Step::Ask(question) = &dialog.step else {
                break;
            };
            // As it is asked, and after an answer was refused.
            let mut refused = dialog.clone();
            refused.step = Step::Ask(Question {
                refusal: Some(NOT_KEPT.into()),
                ..question.clone()
            });
            for dialog in [dialog, &refused] {
                let body = body(dialog, width);
                let lines = body.head.len() + body.text.len();
                assert!(lines <= dialog_rows(24), "{}: {lines} lines", preset.id);
            }
            let answer = match question.asked {
                Asked::Input(Input {
                    secret: Some(_), ..
                }) => "op://V/i/f",
                Asked::Input(input) if input.key == "host" => "acme.example.com",
                _ => "acme",
            };
            for c in answer.chars() {
                let key = TuiMessage::Key(KeyEvent::from(KeyCode::Char(c)));
                result = tea_update(result.model, key);
            }
            result = tea_update(result.model, enter());
        }
        let Screen::AddProvider(dialog) = &result.model.screen else {
            panic!("{}: the dialog closed", preset.id);
        };
        let Step::Preview { lines, .. } = &dialog.step else {
            panic!("{}: {:?}", preset.id, dialog.step);
        };
        let section = format!("[api.{}]", preset.api.name);
        assert!(lines.contains(&section), "{lines:#?}");
    }
}

/// The page to open comes with the first question, how to keep the secret
/// with the one that asks where it is.
#[tokio::test]
#[serial_test::serial]
async fn each_step_by_hand_is_said_where_it_is_needed() {
    let _files = Files::new("", "");
    let first = help(planned("google-sheets", &request(&[])).await);
    assert!(first.contains("https://console.cloud.google.com/apis/credentials"));
    assert!(first.contains("Enable the Google Sheets API"), "{first}");
    assert!(!first.contains("In 1Password"), "{first}");
    let second = help(planned("google-sheets", &request(&[("client_id", "x")])).await);
    assert!(!second.contains("https://"), "{second}");
    assert!(second.contains("In 1Password, add"), "{second}");
    assert!(
        second.contains("\n  op://Agent/kurama-google/client_secret"),
        "{second}"
    );
    assert!(!second.contains("aws-"), "{second}");
}

/// Only what works on this machine is suggested.
#[tokio::test]
#[serial_test::serial]
async fn the_references_shown_are_the_ones_this_machine_can_read() {
    let _files = Files::new("", "");
    let github = find_preset("github").unwrap();
    let shown = async |config: &Config, aws_profile| {
        help(
            plan_provider(github, &request(&[]), &machine(config, aws_profile))
                .await
                .0,
        )
    };
    let aws = shown(&without_op(), Some("dev")).await;
    assert!(
        aws.contains("\n  aws-secrets://dev/kurama-github/credential\n"),
        "{aws}"
    );
    assert!(aws.contains("First create a secret in Secrets Manager"));
    assert!(
        !aws.contains("op://") && !aws.contains("1Password"),
        "{aws}"
    );
    let none = shown(&without_op(), None).await;
    assert!(none.contains("no store to keep the token in"), "{none}");
    assert!(none.contains("https://developer.1password.com/docs/cli"));
    assert!(none.contains("op://<vault>/kurama-github/credential"));
}

#[tokio::test]
#[serial_test::serial]
async fn a_refusal_names_the_answer_it_is_about() {
    let taken = "[auth.linear]\nkind = \"token\"\ntoken = \"op://a/b/c\"\n\
         [api.github]\nbase_url = \"https://own.example\"\n";
    let files = Files::new(taken, "[profile jira]\nregion = us-east-1\n");
    let input = |id: &str, key| Asked::Input(find_preset(id).unwrap().input(key).unwrap());

    let incomplete = request(&[("secret", "op://Private/kurama-openai")]);
    let (asked, why) = refusal(planned("openai", &incomplete).await);
    assert_eq!(asked, input("openai", "secret"));
    assert!(why.starts_with("an op:// reference names a vault"), "{why}");

    let (asked, why) = refusal(planned("github", &request(&[])).await);
    assert_eq!(asked, Asked::ApiName);
    assert!(why.starts_with("[api.github] is already in "), "{why}");

    let (asked, why) = refusal(planned("linear-oauth", &request(&[])).await);
    assert_eq!(asked, Asked::AuthName);
    assert!(
        why.ends_with("it holds a token, and this provider signs in through the browser"),
        "{why}"
    );

    // Named like an AWS profile, which the whole file is checked for.
    let jira = request(&[
        ("secret", "op://a/b/c"),
        ("site", "acme"),
        ("email", "me@example.com"),
    ]);
    let (asked, why) = refusal(planned("jira", &jira).await);
    assert_eq!(asked, Asked::AuthName);
    assert!(why.contains("the AWS profile 'jira'"), "{why}");
    let site = request(&[("site", "https://acme.atlassian.net/")]);
    let (asked, why) = refusal(planned("jira", &site).await);
    assert_eq!(asked, input("jira", "site"));
    assert!(why.contains("such as acme for"), "{why}");
    assert_eq!(files.config(), taken);
}

#[tokio::test]
#[serial_test::serial]
async fn the_sections_shown_are_the_ones_written_and_only_to_the_file_they_were_shown_for() {
    let files = Files::new("# mine", "");
    let github = find_preset("github").unwrap();
    let answered = request(&[("secret", "op://Agent/kurama-github/credential")]);
    let config = with_op();
    let on = machine(&config, None);
    let plan = async || plan_provider(github, &answered, &on).await;

    let (PlannedProvider::Previews { lines: shown, .. }, Some(sections)) = plan().await else {
        panic!("no preview");
    };
    assert_eq!(files.config(), "# mine");
    std::fs::write(files.file("config.toml"), "# mine, edited meanwhile\n").unwrap();
    let error = sections.save(None).await.unwrap_err();
    assert!(
        error.to_string().contains("changed after kurama read it"),
        "{error}"
    );
    assert_eq!(files.config(), "# mine, edited meanwhile\n");

    let config = plan().await.1.unwrap().save(None).await.unwrap();
    assert!(config.api.contains_key("github"));
    let written = files.config();
    let added = written
        .strip_prefix("# mine, edited meanwhile\n\n")
        .unwrap();
    let toml = shown
        .iter()
        .position(|line| line.starts_with("# kurama preset:"));
    assert_eq!(added.trim_end(), shown[toml.unwrap()..].join("\n"));
}

/// Where a pasted key can be kept, that is asked for first, and the preview
/// says who gets the key and where it stays.
#[tokio::test]
#[serial_test::serial]
async fn a_key_can_be_pasted_where_it_can_be_kept() {
    let _files = Files::new("", "");
    let (config, no_op) = (with_op(), without_op());
    let ask = async |config, id: &str, inputs: &[(&str, &str)]| {
        let machine = Machine {
            keeps_keys_in: Some("login keychain"),
            ..machine(config, None)
        };
        let preset = find_preset(id).unwrap();
        plan_provider(preset, &request(inputs), &machine).await.0
    };
    for (config, names_a_reference) in [(&config, true), (&no_op, false)] {
        let asks = ask(config, "github", &[]).await;
        let PlannedProvider::Asks { kept_in, .. } = asks else {
            panic!("{asks:?}");
        };
        assert_eq!(kept_in, Some("login keychain"));
        let help = help(asks);
        assert!(help.contains("https://github.com/settings/"), "{help}");
        assert_eq!(
            help.contains("op://Agent/kurama-github"),
            names_a_reference,
            "{help}"
        );
        assert!(!help.contains("1Password"), "{help}");
    }
    let client = [("client_id", "x"), ("client_secret", "keychain://linear")];
    let named = [("secret", "op://a/b/c")];
    for (id, inputs, tried, says) in [
        (
            "github",
            [("secret", "keychain://github")].as_slice(),
            Some("api.github.com"),
            "Ctrl-S tries the token at api.github.com, keeps it in the login keychain and writes",
        ),
        (
            "linear-oauth",
            client.as_slice(),
            None,
            "Ctrl-S keeps the client secret in the login keychain and writes",
        ),
        ("github", named.as_slice(), None, "Ctrl-S writes"),
    ] {
        let PlannedProvider::Previews { lines, tries_at } = ask(&config, id, inputs).await else {
            panic!("{id}: no preview");
        };
        assert_eq!(tries_at.as_deref(), tried, "{id}");
        assert!(lines.iter().any(|line| line.starts_with(says)), "{lines:?}");
    }
}

/// A second provider of one auth asks nothing, and says first whose
/// credential it uses and what changes in it.
#[tokio::test]
#[serial_test::serial]
async fn a_reused_auth_goes_straight_to_a_preview_that_says_so() {
    let _files = Files::new(
        "[auth.google]\nkind = \"oauth\"\ngrant_type = \"authorization_code\"\n\
         issuer = \"https://accounts.google.com\"\nclient_id = \"x\"\n\
         client_secret = \"op://a/b/c\"\nscopes = [\"openid\"]\nredirect_port = 8080\n",
        "",
    );
    let PlannedProvider::Previews { lines, .. } = planned("google-docs", &request(&[])).await
    else {
        panic!("it asks for something");
    };
    assert_eq!(
        lines[0],
        "It signs in with the [auth.google] this file already has."
    );
    let text = lines.join("\n");
    assert!(text.contains("Enable the Google Docs API"), "{text}");
    assert!(
        text.contains(
            "[auth.google]\n-scopes = [\"openid\"]\n+scopes = [\"openid\", \
             \"https://www.googleapis.com/auth/documents.readonly\"]\n"
        ),
        "{text}"
    );
    assert!(
        text.contains("[api.google-docs]") && !text.contains("[auth.google]\nkind"),
        "{text}"
    );
}

/// A file that does not load is no answer's fault.
#[tokio::test]
#[serial_test::serial]
async fn a_configuration_that_does_not_load_is_a_failure() {
    let _files = Files::new("[auth", "");
    match planned("github", &request(&[])).await {
        PlannedProvider::Failed(why) => assert!(why.starts_with("CONFIG_INVALID: "), "{why}"),
        other => panic!("{other:?}"),
    }
}

/// Pasting one would replace it, and macOS may only need a click for it: said
/// before the question.
#[tokio::test]
#[serial_test::serial]
async fn a_key_that_cannot_be_read_is_an_error_before_one_is_asked_for() {
    let _files = Files::new("", "");
    let config = with_op();
    let machine = Machine {
        keeps_keys_in: Some("login keychain"),
        has_key: |name| {
            Err(PastedKeyError::Unreadable {
                name: name.to_owned(),
                store: "login keychain",
                why: StoreError::InvalidData,
            })
        },
        ..machine(&config, None)
    };
    let github = find_preset("github").unwrap();
    match plan_provider(github, &request(&[]), &machine).await.0 {
        PlannedProvider::Failed(why) => {
            assert!(why.contains("cannot be read"), "{why}");
            assert!(why.contains("hint: "), "{why}");
        }
        other => panic!("{other:?}"),
    }
}
