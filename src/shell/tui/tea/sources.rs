//! The home screen's tabs other than AWS: the `[auth.*]`, `[api.*]`,
//! `[db.*]`, `[data.*]` and `[s3.*]` rows, built from the facts `kurama status`
//! reports, and what their keys do. Pure: the runtime gathers the facts.

use strum::VariantArray;

use crate::domain::functions::operation_command::shell_quote;
use crate::domain::types::Timestamp;
use crossterm::event::{KeyCode, KeyEvent};

use super::add_provider::start_adding;
use super::palette_items::{PaletteTarget, Place};
use super::requests::leave_to;
use super::update::{Handoff, Screen, TuiModel, UpdateResult, open_palette};
use crate::adapters::config::{ApiProfile, SpecSource};
use crate::adapters::working_directory::FoundFile;
use crate::domain::functions::auth_status::{
    AuthDetail, AuthStatus, PastedKey, TokenState, describe_token,
};
use crate::domain::functions::found_file::FoundKind;
use crate::domain::types::dataset::DataFormat;
use crate::domain::types::preset::Preset;
use crate::shell::cli::commands::data_contract::DataStatusRow;
use crate::shell::cli::commands::db_contract::DbStatusRow;
use crate::shell::cli::commands::s3_status::S3StatusRow;
use crate::shell::tui::components::list_navigation::moved_selection;
use crate::shell::tui::components::opens_help;

/// One tab of the home screen, in the order the digit keys select them
/// (`Tab::VARIANTS`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, strum::VariantArray)]
pub enum Tab {
    #[default]
    Aws,
    Auth,
    Api,
    Db,
    Data,
    S3,
}

impl Tab {
    pub fn label(self) -> &'static str {
        match self {
            Tab::Aws => "AWS",
            Tab::Auth => "Auth",
            Tab::Api => "API",
            Tab::Db => "DB",
            Tab::Data => "Data",
            Tab::S3 => "S3",
        }
    }

    /// What Enter does to a row, in one word.
    pub const fn enter_verb(self) -> &'static str {
        match self {
            Tab::Aws => "assume",
            Tab::Auth => "login",
            Tab::Api => "explore",
            Tab::Db | Tab::Data | Tab::S3 => "open",
        }
    }

    /// The tab a key selects: `1` for the first through the digit of the
    /// last, `Tab` for the next, `Shift-Tab` for the previous.
    pub fn for_key(self, key: KeyCode) -> Option<Tab> {
        let index = Tab::VARIANTS.iter().position(|tab| *tab == self)?;
        let count = Tab::VARIANTS.len();
        match key {
            KeyCode::Char(digit) => {
                let number = digit.to_digit(10)? as usize;
                Tab::VARIANTS.get(number.checked_sub(1)?).copied()
            }
            KeyCode::Tab => Some(Tab::VARIANTS[(index + 1) % count]),
            KeyCode::BackTab => Some(Tab::VARIANTS[(index + count - 1) % count]),
            _ => None,
        }
    }
}

/// What Enter does on a row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Enter {
    /// Leave the screen and run the `kurama` arguments, then come back.
    Run(Vec<String>),
    /// Nothing to do; `Screen::Explanation` says why.
    Explain(String),
    /// Set the provider up: the row is an offer, see `provider_offers`.
    Add(&'static Preset),
}

/// One row of a source tab.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceRow {
    pub name: String,
    /// The KIND column: `auth`, `api`, `db`, `data`, `s3`.
    pub kind: &'static str,
    /// The STATE column, as `kurama status` prints it.
    pub state: String,
    /// The shell holds this source's credential.
    pub active: bool,
    /// Label and value rows of the detail pane.
    pub details: Vec<(&'static str, String)>,
    /// What Enter does, in words, for the detail pane.
    pub next: String,
    pub enter: Enter,
}

/// The rows of one source tab and the selected one.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SourceList {
    pub rows: Vec<SourceRow>,
    pub selected: usize,
    /// See `layout::first_shown`.
    pub first: usize,
    /// The current directory has more files than the ones listed.
    pub more: bool,
}

/// Every source tab's rows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Sources {
    pub auth: SourceList,
    pub api: SourceList,
    pub db: SourceList,
    pub data: SourceList,
    pub s3: SourceList,
}

impl Sources {
    pub fn list(&self, tab: Tab) -> Option<&SourceList> {
        match tab {
            Tab::Aws => None,
            Tab::Auth => Some(&self.auth),
            Tab::Api => Some(&self.api),
            Tab::Db => Some(&self.db),
            Tab::Data => Some(&self.data),
            Tab::S3 => Some(&self.s3),
        }
    }

    pub(super) fn list_mut(&mut self, tab: Tab) -> Option<&mut SourceList> {
        match tab {
            Tab::Aws => None,
            Tab::Auth => Some(&mut self.auth),
            Tab::Api => Some(&mut self.api),
            Tab::Db => Some(&mut self.db),
            Tab::Data => Some(&mut self.data),
            Tab::S3 => Some(&mut self.s3),
        }
    }

    /// The first tab with a row, for a screen that has no AWS profile to
    /// open on. What could be connected is not a row yet.
    pub(super) fn first_with_rows(&self) -> Option<Tab> {
        Tab::VARIANTS.iter().copied().find(|tab| {
            self.list(*tab)
                .is_some_and(|list| !list.rows.is_empty() && !list.offers_providers())
        })
    }

    /// A reload builds every list with its first row selected: select again
    /// the row each tab had selected before, while it is still there.
    pub(super) fn keep_selection_from(&mut self, before: &Sources) {
        for &tab in Tab::VARIANTS {
            let (Some(before), Some(list)) = (before.list(tab), self.list_mut(tab)) else {
                continue;
            };
            let name = before.rows.get(before.selected).map(|row| &row.name);
            if let Some(index) = list.rows.iter().position(|row| Some(&row.name) == name) {
                (list.selected, list.first) = (index, before.first);
            }
        }
    }
}

fn or_none(value: Option<&str>) -> String {
    value.unwrap_or("-").to_string()
}

fn describe_expiry(token: &TokenState) -> String {
    match token {
        TokenState::Valid {
            expires_at: Some(at),
        } => at.utc_seconds(),
        _ => "-".to_string(),
    }
}

/// The details that tell a row from others of its kind.
const TELLING: [&str; 11] = [
    "Kind",
    "Base URL",
    "About",
    "Token",
    "Engine",
    "Host",
    "Format",
    "Size",
    "Start",
    "AWS profile",
    "Session",
];

impl SourceRow {
    /// One line for the palette, which finds the row by it too: why it cannot
    /// be opened, or what it is.
    pub fn summary(&self) -> String {
        if let Enter::Explain(why) = &self.enter {
            return why.clone();
        }
        let telling = self
            .details
            .iter()
            .filter(|(label, value)| TELLING.contains(label) && value != "-");
        let values: Vec<&str> = telling.map(|(_, value)| value.as_str()).collect();
        values.join("  ")
    }

    pub fn from_auth(status: &AuthStatus, now: Timestamp) -> Self {
        let read_each_time =
            |what: &str| format!("{} uses {what}; there is nothing to log in to", status.name);
        let (grant_or_header, enter, next) = match &status.detail {
            AuthDetail::OAuth { grant_type } => {
                let (enter, next) = match status.token {
                    // No run after the login would find what it got.
                    TokenState::NotKept(reason) => {
                        let next = reason.next_step(&shell_quote(&status.name));
                        let why = format!("No token is kept ({reason}); {next}");
                        (Enter::Explain(why.clone()), why)
                    }
                    _ => (
                        Enter::Run(vec!["login".into(), status.name.clone()]),
                        format!("Enter runs kurama login {}", status.name),
                    ),
                };
                (("Grant", grant_type.as_str().to_string()), enter, next)
            }
            AuthDetail::Token { header } => {
                let explain = |why: String| (Enter::Explain(why.clone()), why);
                let (enter, next) = match &status.pasted {
                    None => explain(read_each_time("a credential issued elsewhere")),
                    Some(PastedKey::Kept) => explain(format!(
                        "{} uses the key you pasted; kurama login {} --force replaces it",
                        status.name,
                        shell_quote(&status.name)
                    )),
                    Some(PastedKey::NoStore(why)) => explain(why.clone()),
                    Some(PastedKey::Missing | PastedKey::Unreadable(_)) => (
                        Enter::Run(vec!["login".into(), status.name.clone()]),
                        "Enter asks for the key and keeps it".to_owned(),
                    ),
                };
                (("Header", or_none(header.as_deref())), enter, next)
            }
            AuthDetail::Secrets => {
                let why = read_each_time("secrets read on each use");
                (
                    ("Secrets", status.env_vars.len().to_string()),
                    Enter::Explain(why.clone()),
                    why,
                )
            }
        };
        let state = describe_token(&status.token, now);
        Self {
            name: status.name.clone(),
            kind: "auth",
            state: state.clone(),
            active: status.active,
            details: vec![
                ("Source", status.name.clone()),
                ("Kind", status.detail.kind().as_str().to_string()),
                grant_or_header,
                ("Env var", status.env_vars.join(" ")),
                ("Token", state),
                ("Expires", describe_expiry(&status.token)),
                (
                    "Shell",
                    if status.active {
                        "holds its token"
                    } else {
                        "not active"
                    }
                    .into(),
                ),
            ],
            next,
            enter,
        }
    }

    pub fn from_api(profile: &ApiProfile, auth: Option<&AuthStatus>, now: Timestamp) -> Self {
        let openapi = match profile.spec.as_ref().map(|spec| &spec.source) {
            Some(SpecSource::Url(url)) => Some(url.clone()),
            Some(SpecSource::File(path)) => Some(path.clone()),
            None => None,
        };
        let (enter, next) = if openapi.is_some() {
            (
                Enter::Run(vec!["api".into(), profile.name.clone()]),
                "Enter opens the explorer".to_string(),
            )
        } else {
            let why = format!(
                "Call it: kurama api {} /<path> (it has no description to explore)",
                shell_quote(&profile.name)
            );
            (Enter::Explain(why.clone()), why)
        };
        let state = auth.map_or_else(|| "-".to_string(), |auth| describe_token(&auth.token, now));
        Self {
            name: profile.name.clone(),
            kind: "api",
            state: state.clone(),
            active: false,
            details: vec![
                ("API", profile.name.clone()),
                ("Base URL", profile.base_url.to_string()),
                ("About", or_none(profile.description.as_deref())),
                ("Auth", or_none(profile.auth.as_deref())),
                ("Token", state),
                ("AWS profile", or_none(profile.aws_profile.as_deref())),
                ("OpenAPI", or_none(openapi.as_deref())),
            ],
            next,
            enter,
        }
    }

    pub fn from_db(status: &DbStatusRow) -> Self {
        Self {
            name: status.name.clone(),
            kind: "db",
            state: "unknown".into(),
            active: false,
            details: vec![
                ("Database", status.name.clone()),
                ("Engine", status.engine.as_str().to_string()),
                ("Name", status.database.clone()),
                ("Host", or_none(status.host.as_deref())),
                ("Allow write", status.allow_write.to_string()),
            ],
            next: "Enter opens the database explorer".into(),
            enter: Enter::Run(vec!["db".into(), status.name.clone()]),
        }
    }

    pub fn from_data(status: &DataStatusRow) -> Self {
        Self {
            name: status.name.clone(),
            kind: "data",
            state: "not_checked".into(),
            active: false,
            details: vec![
                ("Workspace", status.name.clone()),
                ("Engine", "duckdb".into()),
                ("Sources", status.sources.len().to_string()),
                ("AWS profile", or_none(status.aws_profile.as_deref())),
                ("Region", or_none(status.region.as_deref())),
            ],
            next: "Enter opens the data explorer".into(),
            enter: Enter::Run(vec!["data".into(), status.name.clone()]),
        }
    }

    /// A file of the current directory that no section names, opened by its
    /// path.
    pub fn from_found(file: &FoundFile) -> Self {
        const READ_ONLY: &str = "read only, no section needed";
        // `./` keeps a name that starts with `-` from reading as an option.
        let path = format!("./{}", file.name);
        let (kind, format, access, next, enter) = match file.kind {
            FoundKind::Description => (
                "api",
                if file.name.to_ascii_lowercase().ends_with(".json") {
                    "json"
                } else {
                    "yaml"
                },
                "no configured credential is sent, no section needed",
                "Enter opens the explorer".to_string(),
                Enter::Run(vec!["api".into(), path.clone()]),
            ),
            FoundKind::Sqlite => (
                "db",
                "sqlite",
                READ_ONLY,
                "Enter opens the database explorer".to_string(),
                Enter::Run(vec!["db".into(), path.clone()]),
            ),
            FoundKind::Data(format) => (
                "data",
                match format {
                    DataFormat::Csv => "csv",
                    DataFormat::Jsonl => "jsonl",
                    DataFormat::Parquet => "parquet",
                },
                READ_ONLY,
                "Enter opens the data explorer".to_string(),
                Enter::Run(vec!["data".into(), path.clone(), "--explore".into()]),
            ),
        };
        Self {
            // Told from a section, which can have the file's name.
            name: path.clone(),
            kind,
            state: "found here".into(),
            active: false,
            details: vec![
                ("File", file.path.display().to_string()),
                ("Format", format.into()),
                ("Size", format!("{} bytes", file.size)),
                ("Access", access.into()),
            ],
            next,
            enter,
        }
    }

    /// `session` is the SESSION the AWS tab shows for the connection's
    /// `aws_profile`, or `None` when no AWS file has such a profile.
    pub fn from_s3(status: &S3StatusRow, session: Option<&str>) -> Self {
        let state = session.unwrap_or("unknown profile").to_string();
        Self {
            name: status.name.clone(),
            kind: "s3",
            state: state.clone(),
            active: false,
            details: vec![
                ("Connection", status.name.clone()),
                ("AWS profile", status.aws_profile.clone()),
                ("Session", state),
                ("Region", or_none(status.region.as_deref())),
                (
                    "Start",
                    status
                        .start()
                        .unwrap_or_else(|| "the bucket list".to_string()),
                ),
            ],
            next: "Enter opens the S3 explorer".into(),
            enter: Enter::Run(vec!["s3".into(), status.name.clone()]),
        }
    }
}

/// Keys on a source tab: move, Enter, `a` where a provider can be added,
/// help. Everything else does nothing.
pub fn update_source_key(mut model: TuiModel, key: KeyEvent) -> UpdateResult {
    let tab = model.tab;
    let Some(list) = model.sources.list_mut(tab) else {
        return UpdateResult::no_effect(model);
    };
    if let Some(index) = moved_selection(key.code, list.selected, list.rows.len()) {
        list.selected = index;
        return UpdateResult::no_effect(model);
    }
    match key.code {
        KeyCode::Enter => {
            let Some(row) = list.rows.get(list.selected) else {
                return UpdateResult::no_effect(model);
            };
            match row.enter.clone() {
                Enter::Run(args) => {
                    let name = row.name.clone();
                    let open = PaletteTarget::press(Place::Row { tab, name }, KeyCode::Enter);
                    leave_to(model, open, Handoff::Run(args))
                }
                Enter::Explain(why) => {
                    model.screen = Screen::Explanation(why);
                    UpdateResult::no_effect(model)
                }
                Enter::Add(preset) => start_adding(model, preset),
            }
        }
        KeyCode::Char('a') if matches!(tab, Tab::Auth | Tab::Api) => open_palette(model, "add "),
        code if opens_help(code) => {
            model.screen = Screen::Help;
            UpdateResult::no_effect(model)
        }
        _ => UpdateResult::no_effect(model),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::config::DbEngine;

    fn api(openapi: Option<SpecSource>) -> ApiProfile {
        ApiProfile {
            name: "pets".into(),
            description: None,
            base_url: crate::domain::types::base_url::BaseUrl::Configured(
                "https://pets.example".into(),
            ),
            auth: None,
            aws_profile: None,
            signing: Default::default(),
            spec: openapi.map(|source| crate::adapters::config::ApiDescription {
                format: crate::domain::types::api_spec::SpecFormat::OpenApi,
                source,
                account: None,
            }),
            headers: Default::default(),
            max_response_bytes: None,
        }
    }

    /// A login is offered where a run after it finds the token; elsewhere the
    /// row says why there is none and what works instead.
    #[test]
    fn a_source_whose_token_is_not_kept_offers_no_login() {
        use crate::domain::types::{GrantType, NotKept};
        let row = |token| {
            let status = AuthStatus {
                name: "github".into(),
                detail: AuthDetail::OAuth {
                    grant_type: GrantType::AuthorizationCode,
                },
                env_vars: vec![],
                active: false,
                token,
                pasted: None,
                needs_human: true,
            };
            SourceRow::from_auth(
                &status,
                Timestamp::from_timestamp(1_800_000_000, 0).unwrap(),
            )
        };
        let login = Enter::Run(vec!["login".into(), "github".into()]);
        assert_eq!(row(TokenState::Missing).enter, login);
        let reason = NotKept::OutOfReach("SSH_CONNECTION is set");
        let unkept = row(TokenState::NotKept(reason));
        let Enter::Explain(why) = &unkept.enter else {
            panic!("{:?}", unkept.enter);
        };
        assert_eq!(&unkept.next, why);
        assert!(why.contains("SSH_CONNECTION is set"), "{why}");
        assert!(why.ends_with(&reason.next_step("github")), "{why}");
    }

    /// Enter asks for a key that is not at hand, and never for one that is
    /// there or that nothing would keep.
    #[test]
    fn a_source_without_its_pasted_key_offers_to_ask_for_it() {
        let row = |pasted| {
            let status = AuthStatus {
                name: "github".into(),
                detail: AuthDetail::Token { header: None },
                env_vars: vec![],
                active: false,
                token: TokenState::Missing,
                pasted: Some(pasted),
                needs_human: true,
            };
            SourceRow::from_auth(
                &status,
                Timestamp::from_timestamp(1_800_000_000, 0).unwrap(),
            )
        };
        let login = Enter::Run(vec!["login".into(), "github".into()]);
        assert_eq!(row(PastedKey::Missing).enter, login);
        assert_eq!(row(PastedKey::Unreadable("w".into())).enter, login);
        assert_eq!(
            row(PastedKey::NoStore("nothing keeps it".into())).enter,
            Enter::Explain("nothing keeps it".into())
        );
        let Enter::Explain(kept) = row(PastedKey::Kept).enter else {
            panic!("a key that is there is not asked for");
        };
        assert!(kept.contains("kurama login github --force"), "{kept}");
    }

    #[test]
    fn enter_follows_what_each_source_can_do() {
        let now = Timestamp::from_timestamp(1_800_000_000, 0).unwrap();
        let described =
            SourceRow::from_api(&api(Some(SpecSource::File("/a.json".into()))), None, now);
        assert_eq!(
            described.enter,
            Enter::Run(vec!["api".into(), "pets".into()])
        );
        assert_eq!(described.state, "-");
        let bare = SourceRow::from_api(&api(None), None, now);
        // What to do comes before why: a narrow header cuts the end.
        let Enter::Explain(call) = &bare.enter else {
            panic!("{:?}", bare.enter);
        };
        assert!(
            call.starts_with("Call it: kurama api pets /<path>"),
            "{call}"
        );

        let db = SourceRow::from_db(&DbStatusRow {
            name: "app".into(),
            engine: DbEngine::Sqlite,
            database: "/tmp/app.db".into(),
            host: None,
            allow_write: false,
        });
        assert_eq!(db.enter, Enter::Run(vec!["db".into(), "app".into()]));
        assert_eq!(db.state, "unknown");

        let data = SourceRow::from_data(&DataStatusRow {
            name: "logs".into(),
            sources: Vec::new(),
            aws_profile: None,
            region: None,
        });
        assert_eq!(data.enter, Enter::Run(vec!["data".into(), "logs".into()]));
        assert_eq!(data.state, "not_checked");

        let connection = S3StatusRow {
            name: "assets".into(),
            aws_profile: "dev".into(),
            region: None,
            bucket: None,
            prefix: None,
        };
        let s3 = SourceRow::from_s3(&connection, Some("valid (11h 59m)"));
        assert_eq!(s3.enter, Enter::Run(vec!["s3".into(), "assets".into()]));
        // The session of its AWS profile, as the AWS tab prints it.
        assert_eq!((s3.kind, s3.state.as_str()), ("s3", "valid (11h 59m)"));
        assert!(s3.details.contains(&("Session", "valid (11h 59m)".into())));
        let unknown = SourceRow::from_s3(&connection, None);
        assert_eq!(unknown.state, "unknown profile");
    }
}
