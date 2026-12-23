//! Tests of what the dialog asks of config.toml, on a file of their own.

use std::path::PathBuf;

use super::*;
use crate::adapters::utils::test_env;
use crate::domain::types::preset::{PRESETS, find_preset};
use crate::shell::tui::components::Modal;
use crate::shell::tui::layout::dialog_rows;
use crate::shell::tui::tea::add_provider::{Question, Step};
use crate::shell::tui::tea::add_provider_view::body;
use crate::shell::tui::tea::messages::TuiMessage;
use crate::shell::tui::tea::update::{Screen, TuiModel, tea_update};
use crossterm::event::{KeyCode, KeyEvent};
use ratatui::layout::Rect;

/// A config.toml and an AWS config that kurama reads until it drops.
struct Machine {
    directory: tempfile::TempDir,
    before: Vec<(&'static str, Option<std::ffi::OsString>)>,
}

impl Machine {
    fn new(config: &str, aws_config: &str) -> Self {
        let directory = tempfile::tempdir().unwrap();
        let before = ["KURAMA_CONFIG_PATH", "AWS_CONFIG_FILE"]
            .map(|name| (name, std::env::var_os(name)))
            .into();
        let machine = Self { directory, before };
        for (name, file, text) in [
            ("KURAMA_CONFIG_PATH", "config.toml", config),
            ("AWS_CONFIG_FILE", "aws-config", aws_config),
        ] {
            std::fs::write(machine.file(file), text).unwrap();
            test_env::set(name, machine.file(file));
        }
        machine
    }

    fn file(&self, name: &str) -> PathBuf {
        self.directory.path().join(name)
    }

    fn config(&self) -> String {
        std::fs::read_to_string(self.file("config.toml")).unwrap()
    }
}

impl Drop for Machine {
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

async fn planned(id: &str, request: &PresetRequest) -> PlannedProvider {
    let preset = find_preset(id).unwrap();
    plan_provider(preset, request, &with_op(), None).await.0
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
    let _machine = Machine::new("", "");
    let config = with_op();
    let small = Rect::new(0, 0, 80, 24);
    let width = Modal::content_width_within(small, 100);
    let enter = || TuiMessage::Key(KeyEvent::from(KeyCode::Enter));
    for preset in PRESETS {
        let mut result =
            super::super::add_provider::start_adding(TuiModel::new(false, false), preset);
        for _ in 0..=preset.inputs.len() {
            let Screen::AddProvider(dialog) = &result.model.screen else {
                panic!("{}: the dialog closed", preset.id);
            };
            let request = dialog.request();
            let (planned, _) = plan_provider(preset, &request, &config, Some("dev")).await;
            result = tea_update(result.model, TuiMessage::ProviderPlanned(planned));
            let Screen::AddProvider(dialog) = &result.model.screen else {
                panic!("{}: the dialog closed", preset.id);
            };
            let Step::Ask(question) = &dialog.step else {
                break;
            };
            // As it is after an answer was refused.
            let mut refused = dialog.clone();
            refused.step = Step::Ask(Question {
                refusal: Some(format!("{} {LITERAL_SECRET}", preset.inputs[0].key)),
                ..question.clone()
            });
            let lines = body(&refused, width, dialog_rows(24)).0.len();
            assert!(lines <= dialog_rows(24), "{}: {lines} lines", preset.id);
            let answer = match question.asked {
                asked if asked.is_secret() => "op://V/i/f",
                _ => "example.com",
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
    let _machine = Machine::new("", "");
    let first = help(planned("google-sheets", &request(&[])).await);
    assert!(first.contains("https://console.cloud.google.com/apis/credentials"));
    assert!(first.contains("Enable the Google Sheets API"), "{first}");
    assert!(!first.contains("op item create"), "{first}");
    let second = help(planned("google-sheets", &request(&[("client_id", "x")])).await);
    assert!(!second.contains("https://"), "{second}");
    assert!(second.contains("op item create"), "{second}");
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
    let _machine = Machine::new("", "");
    let github = find_preset("github").unwrap();
    let shown = async |config: &Config, aws_profile| {
        help(
            plan_provider(github, &request(&[]), config, aws_profile)
                .await
                .0,
        )
    };
    let aws = shown(&without_op(), Some("dev")).await;
    assert!(
        aws.contains("\n  aws-secrets://dev/kurama-github/credential\n"),
        "{aws}"
    );
    assert!(
        !aws.contains("op://") && !aws.contains("op item create"),
        "{aws}"
    );
    let none = shown(&without_op(), None).await;
    assert!(none.contains("needs the 1Password CLI (op)"), "{none}");
    assert!(none.contains("an AWS profile"), "{none}");
    assert!(!none.contains("\n  "), "{none}");
}

#[tokio::test]
#[serial_test::serial]
async fn a_refusal_names_the_answer_it_is_about() {
    let taken = "[auth.linear]\nkind = \"token\"\ntoken = \"op://a/b/c\"\n\
         [api.github]\nbase_url = \"https://own.example\"\n";
    let machine = Machine::new(taken, "[profile jira]\nregion = us-east-1\n");
    let input = |id: &str, key| Asked::Input(find_preset(id).unwrap().input(key).unwrap());

    let literal = request(&[("secret", "ghp_literal")]);
    let (asked, why) = refusal(planned("openai", &literal).await);
    assert_eq!(asked, input("openai", "secret"));
    assert_eq!(why, format!("secret {LITERAL_SECRET}"));

    let (asked, why) = refusal(planned("github", &request(&[])).await);
    assert_eq!(asked, Asked::ApiName);
    assert!(why.starts_with("[api.github] is already in "), "{why}");

    let (asked, why) = refusal(planned("linear-oauth", &request(&[])).await);
    assert_eq!(asked, Asked::AuthName);
    assert!(why.contains("cannot be reused"), "{why}");

    // Named like an AWS profile, which the whole file is checked for.
    let mut jira = request(&[
        ("secret", "op://a/b/c"),
        ("site", "acme"),
        ("email", "me@example.com"),
    ]);
    let (asked, why) = refusal(planned("jira", &jira).await);
    assert_eq!(asked, Asked::AuthName);
    assert!(why.contains("the AWS profile 'jira'"), "{why}");
    jira.auth_name = Some("jira-token".into());
    jira.inputs.insert("site".into(), "my site".into());
    let (asked, why) = refusal(planned("jira", &jira).await);
    assert_eq!(asked, input("jira", "site"));
    assert!(why.contains("base_url is not a URL"), "{why}");
    assert_eq!(machine.config(), taken);
}

#[tokio::test]
#[serial_test::serial]
async fn the_sections_shown_are_the_ones_written_and_only_to_the_file_they_were_shown_for() {
    let machine = Machine::new("# mine", "");
    let github = find_preset("github").unwrap();
    let answered = request(&[("secret", "op://Agent/kurama-github/credential")]);
    let plan = async || plan_provider(github, &answered, &with_op(), None).await;

    let (PlannedProvider::Previews(shown), Some(sections)) = plan().await else {
        panic!("no preview");
    };
    assert_eq!(machine.config(), "# mine");
    std::fs::write(machine.file("config.toml"), "# mine, edited meanwhile\n").unwrap();
    let error = sections.save().await.unwrap_err();
    assert!(
        error.to_string().contains("changed after kurama read it"),
        "{error}"
    );
    assert_eq!(machine.config(), "# mine, edited meanwhile\n");

    let config = plan().await.1.unwrap().save().await.unwrap();
    assert!(config.api.contains_key("github"));
    let written = machine.config();
    let added = written
        .strip_prefix("# mine, edited meanwhile\n\n")
        .unwrap();
    let toml = shown
        .iter()
        .position(|line| line.starts_with("# kurama preset:"));
    assert_eq!(added.trim_end(), shown[toml.unwrap()..].join("\n"));
}

/// A second provider of one auth asks nothing and warns of what it lacks.
#[tokio::test]
#[serial_test::serial]
async fn a_reused_auth_goes_straight_to_a_preview_with_its_warning() {
    let _machine = Machine::new(
        "[auth.google]\nkind = \"oauth\"\ngrant_type = \"authorization_code\"\n\
         issuer = \"https://accounts.google.com\"\nclient_id = \"x\"\n\
         client_secret = \"op://a/b/c\"\nscopes = [\"openid\"]\nredirect_port = 8080\n",
        "",
    );
    let PlannedProvider::Previews(lines) = planned("google-docs", &request(&[])).await else {
        panic!("it asks for something");
    };
    let text = lines.join("\n");
    assert!(text.contains("Enable the Google Docs API"), "{text}");
    assert!(text.contains("lacks the scope"), "{text}");
    assert!(
        text.contains("[api.google-docs]") && !text.contains("[auth.google]\nkind"),
        "{text}"
    );
}

/// A file that does not load is no answer's fault.
#[tokio::test]
#[serial_test::serial]
async fn a_configuration_that_does_not_load_is_a_failure() {
    let _machine = Machine::new("[auth", "");
    match planned("github", &request(&[])).await {
        PlannedProvider::Failed(why) => assert!(why.starts_with("CONFIG_INVALID: "), "{why}"),
        other => panic!("{other:?}"),
    }
}
