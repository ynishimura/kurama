//! What the home screen can connect: AWS while there is no profile, and the
//! providers of the `kurama preset` catalog. They are rows after the ones in
//! use, each provider until it has an API, and `connect <PRESET>` in the
//! palette, where one that is connected gets a second account. Pure.

use super::palette::PaletteItem;
use super::palette_items::{PaletteTarget, connect_item};
use super::rows::{Enter, HomeRow, Kind};
use crate::domain::functions::preset_render::input_keys;
use crate::domain::types::preset::{PRESETS, Preset};

/// What Enter on the AWS row says.
pub const HOW_TO_CONNECT_AWS: &str = "\
To connect AWS, run this in another terminal:

  aws configure

and name the role to assume in ~/.aws/config:

  [profile dev]
  role_arn = arn:aws:iam::<account>:role/<role>
  source_profile = default

Then close this: the list is read again.";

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

fn connect_aws() -> HomeRow {
    HomeRow {
        details: vec![
            (
                "Reads",
                "the profiles of ~/.aws/config and ~/.aws/credentials".to_owned(),
            ),
            (
                "Gives",
                "credentials of a role, for this shell or the console".to_owned(),
            ),
        ],
        verb: "connect",
        ..HomeRow::new(
            Kind::Aws,
            "aws",
            "AWS roles and credentials from ~/.aws",
            Enter::ConnectAws,
            "Enter says how to connect it",
        )
    }
}

fn connect_provider(preset: &'static Preset) -> HomeRow {
    HomeRow {
        details: vec![
            ("Provider", preset.title.to_owned()),
            ("Signs in", preset.auth.kind.sign_in().to_owned()),
            ("Base URL", preset.api.base_url.to_owned()),
            ("Asks for", input_keys(preset).join(", ")),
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
