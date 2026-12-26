//! What the home screen can connect: AWS, the providers of the `kurama preset`
//! catalog, and Claude Code to what is connected already. They are rows after
//! the ones in use, AWS until there is a profile and each provider until it has
//! an API, and `connect <NAME>` in the palette, where one that is connected gets
//! more roles or a second account. Pure.

use crossterm::event::KeyCode;

use super::palette::PaletteItem;
use super::palette_items::{PaletteTarget, connect_item};
use super::rows::{Enter, HomeRow, Kind};
use crate::domain::types::preset::{PRESETS, Preset};

/// `kurama agent install` without what a fetch would need.
pub const ADD_SKILL: [&str; 3] = ["agent", "install", "--offline"];

pub const SKILL_ADDED: &str = "Claude Code knows kurama from its next session on. Ask it in \
    plain words, for example:\n\n  which of my AWS profiles and APIs can you use?\n\n\
    It reads: kurama api sends GET and HEAD for it, and AWS roles are read-only. For more, \
    macOS asks you with Touch ID or your password, unless [agent] in config.toml allows it.";

const CLAUDE_CODE: &str = "claude-code";
const CLAUDE_CODE_TITLE: &str = "let it read with kurama";
const AWS: &str = "aws";
const AWS_TITLE: &str = "AWS roles for the shell and console";

/// The rows of what is not connected yet. `apis`: the name and the base URL of
/// each one there is.
pub fn connect_rows(has_aws_profile: bool, apis: &[(&str, String)]) -> Vec<HomeRow> {
    let aws = (!has_aws_profile).then(connect_aws);
    let providers = PRESETS.iter().filter(|preset| !is_connected(preset, apis));
    aws.into_iter()
        .chain(providers.map(connect_provider))
        .collect()
}

/// An API has its name, or its URL under another one. The two ways to sign in
/// to a provider share both.
fn is_connected(preset: &Preset, apis: &[(&str, String)]) -> bool {
    apis.iter().any(|(name, base_url)| {
        [preset.api.name, preset.id].contains(name)
            || base_url.trim_end_matches('/') == preset.api.base_url
    })
}

/// What an agent's run may do is the `[agent]` policy; this says its defaults.
pub fn claude_code_row() -> HomeRow {
    HomeRow {
        details: vec![
            (
                "Adds",
                "kurama's Skill: ~/.claude/skills/kurama/SKILL.md, and one for each API whose \
                 description kurama has"
                    .to_owned(),
            ),
            (
                "Allows",
                "reads with what is listed here, as before: kurama api sends GET and HEAD, and AWS \
                 roles are read-only. For more, macOS asks you with Touch ID or your password, \
                 unless [agent] in config.toml allows it"
                    .to_owned(),
            ),
        ],
        ..HomeRow::new(
            Kind::App,
            CLAUDE_CODE,
            CLAUDE_CODE_TITLE,
            Enter::AddSkill,
            "Enter adds the Skill",
        )
    }
}

pub fn claude_code_item(row: &HomeRow) -> PaletteItem {
    let press = PaletteTarget::press(row.id.clone(), KeyCode::Enter);
    connect_item(CLAUDE_CODE, CLAUDE_CODE_TITLE, press)
}

fn connect_aws() -> HomeRow {
    HomeRow {
        details: vec![
            (
                "Asks for",
                "the start URL of your company's IAM Identity Center; or says how to use \
                 access keys"
                    .to_owned(),
            ),
            (
                "Gives",
                "credentials of a role, for this shell or the console".to_owned(),
            ),
        ],
        verb: "connect",
        ..HomeRow::new(
            Kind::Aws,
            AWS,
            AWS_TITLE,
            Enter::ConnectAws,
            "Enter connects it",
        )
    }
}

fn connect_provider(preset: &'static Preset) -> HomeRow {
    HomeRow {
        details: vec![
            ("Provider", preset.title.to_owned()),
            ("Signs in", preset.auth.kind.sign_in().to_owned()),
            ("Base URL", preset.api.base_url.to_owned()),
            ("Asks for", asked_for(preset)),
            ("Page", preset.docs_url.to_owned()),
        ],
        verb: "connect",
        ..HomeRow::new(
            Kind::Api,
            preset.id,
            preset.title,
            Enter::Connect(preset),
            "Enter connects it",
        )
    }
}

/// What a person has to have at hand, in the order of the preset.
fn asked_for(preset: &Preset) -> String {
    let asked: Vec<_> = preset
        .inputs
        .iter()
        .map(|input| match &input.secret {
            Some(secret) => format!("a {}", secret.noun),
            None => input.help.to_owned(),
        })
        .collect();
    asked.join("; ")
}

/// `connect aws`: for the first roles or for more.
pub fn aws_item() -> PaletteItem {
    connect_item(AWS, AWS_TITLE, PaletteTarget::ConnectAws)
}

/// `connect <PRESET>` for each provider.
pub fn provider_items(selected: Option<&HomeRow>) -> impl Iterator<Item = PaletteItem> {
    PRESETS.iter().map(move |preset| {
        let mut item = connect_item(preset.id, preset.title, PaletteTarget::Connect(preset));
        let enter = Enter::Connect(preset);
        item.of_selected_row = selected.is_some_and(|row| row.enter == enter);
        item
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn offered(has_aws_profile: bool, api: Option<(&str, &str)>) -> Vec<String> {
        let apis: Vec<_> = api
            .iter()
            .map(|(name, url)| (*name, url.to_string()))
            .collect();
        let rows = connect_rows(has_aws_profile, &apis);
        rows.into_iter().map(|row| row.id.name).collect()
    }

    /// A person reads it, so it never names the key of a `--set`.
    #[test]
    fn a_provider_says_what_it_asks_for_in_words() {
        let asks_for = |id: &str| {
            let rows = connect_rows(true, &[]);
            let row = rows.into_iter().find(|row| row.id.name == id).unwrap();
            let asked = row
                .details
                .into_iter()
                .find(|(label, _)| *label == "Asks for");
            asked.unwrap().1
        };
        assert_eq!(asks_for("github"), "a token");
        assert_eq!(
            asks_for("zendesk"),
            "the OAuth client ID; a client secret; \
             the account's subdomain, such as acme for https://acme.zendesk.com"
        );
    }

    #[test]
    fn what_is_connected_is_offered_no_more() {
        let everything = offered(false, None);
        assert_eq!(everything.len(), PRESETS.len() + 1);
        assert_eq!(everything[0], "aws");
        assert_eq!(offered(true, None)[..], everything[1..]);

        let without = |gone: &[&str]| {
            let left = everything.iter().filter(|id| !gone.contains(&id.as_str()));
            left.cloned().collect::<Vec<_>>()
        };
        // The provider's name, and its URL under another name.
        let own = |name, url| offered(false, Some((name, url)));
        assert_eq!(
            own("github", "https://github.example"),
            without(&["github", "github-oauth"])
        );
        // No two rows of a kind have one name.
        assert_eq!(
            own("github-oauth", "https://github.example"),
            without(&["github-oauth"])
        );
        assert_eq!(
            own("tasks", "https://api.linear.app/"),
            without(&["linear", "linear-oauth"])
        );
        // The other APIs of a provider are not connected with one of them.
        assert_eq!(
            own("google-docs", "https://docs.googleapis.com"),
            without(&["google-docs"])
        );
    }
}
