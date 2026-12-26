//! The rows of the home screen, one type for every kind: what a row shows,
//! what Enter does to it and what `Next` says of that. Built from the facts
//! `kurama status` reports and the files found here. Pure.

use super::row_state::{state_of_profile, state_of_source};
use crate::adapters::config::{ApiProfile, SpecSource};
use crate::adapters::working_directory::FoundFile;
use crate::domain::functions::auth_status::{
    AuthDetail, AuthStatus, PastedKey, TokenState, describe_token,
};
use crate::domain::functions::found_file::FoundKind;
use crate::domain::functions::operation_command::shell_quote;
use crate::domain::functions::profile_status::{ProfileStatus, SessionState, describe_session};
use crate::domain::types::dataset::DataFormat;
use crate::domain::types::preset::Preset;
use crate::domain::types::{KeysLack, ProfileAuth, Remedy, Timestamp};
use crate::shell::cli::commands::data_contract::DataStatusRow;
use crate::shell::cli::commands::db_contract::DbStatusRow;
use crate::shell::cli::commands::s3_status::S3StatusRow;

/// What a row is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Aws,
    Auth,
    Api,
    Db,
    Data,
    S3,
    /// A program that can use kurama. It has no tab: there is a row only until
    /// it does.
    App,
}

impl Kind {
    /// The kinds with a tab, in the order of the digits that show one alone.
    pub const TABS: [Self; 6] = [
        Self::Aws,
        Self::Auth,
        Self::Api,
        Self::Db,
        Self::Data,
        Self::S3,
    ];

    /// Its tab.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Aws => "AWS",
            Self::Auth => "Auth",
            Self::Api => "API",
            Self::Db => "DB",
            Self::Data => "Data",
            Self::S3 => "S3",
            Self::App => "Apps",
        }
    }

    /// The KIND column.
    pub const fn column(self) -> &'static str {
        match self {
            Self::Aws => "aws",
            Self::Auth => "auth",
            Self::Api => "api",
            Self::Db => "db",
            Self::Data => "data",
            Self::S3 => "s3",
            Self::App => "app",
        }
    }

    /// What Enter does to one that is ready, in one word.
    pub const fn verb(self) -> &'static str {
        match self {
            Self::Aws => "assume",
            Self::Auth => "login",
            Self::Api => "explore",
            Self::Db | Self::Data | Self::S3 => "open",
            Self::App => "let it read",
        }
    }
}

/// Which row it is: no two of a kind have one name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RowId {
    pub kind: Kind,
    pub name: String,
}

impl RowId {
    pub fn new(kind: Kind, name: &str) -> Self {
        let name = name.to_owned();
        Self { kind, name }
    }
}

/// What Enter does on a row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Enter {
    /// Get the credentials of the AWS profile for the shell.
    Assume(AwsProfile),
    /// Leave the screen for these `kurama` commands, each once the one before
    /// it worked, then come back.
    Run(Vec<Vec<String>>),
    /// Log in to the source, then say what to do.
    LogIn { source: String, then: String },
    /// Nothing to run: say why, or what to do.
    Explain(String),
    /// Say how to connect AWS.
    ConnectAws,
    /// Connect the provider in its dialog.
    Connect(&'static Preset),
    /// Give Claude Code kurama's Skill, then say what it can do.
    AddSkill,
}

/// What `o`, `s`, the header and the palette need of an AWS profile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AwsProfile {
    pub auth: ProfileAuth,
    /// When the cached MFA session or the SSO login ends, for a usable one.
    pub session_expires_at: Option<Timestamp>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HomeRow {
    pub id: RowId,
    /// The STATE column, see `row_state`; what a row that can be connected
    /// connects.
    pub state: String,
    /// The shell holds its credential.
    pub active: bool,
    /// A source that an API uses: the API's row has its login, so only the
    /// list of the sources shows it.
    pub is_login_of_an_api: bool,
    /// Label and value rows of the detail pane.
    pub details: Vec<(&'static str, String)>,
    pub enter: Enter,
    /// What Enter does, for the key hints.
    pub verb: &'static str,
    /// The same in a sentence, for the detail pane.
    pub next: String,
    /// Enter leads nowhere before a person did something.
    pub needs_person: bool,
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

/// The explorers that both a section and a file found here open in.
const DATABASE: &str = "database explorer";
const DATA: &str = "data explorer";

fn or_none(value: Option<&str>) -> String {
    value.unwrap_or("-").to_string()
}

/// `kurama login <SOURCE>`
pub fn login(source: &str) -> Vec<String> {
    vec!["login".into(), source.into()]
}

fn holds(active: bool, what: &str) -> String {
    if active { what } else { "not active" }.into()
}

impl AwsProfile {
    /// The console opens for a role alone.
    pub fn opens_the_console(&self) -> bool {
        self.auth != ProfileAuth::IamUser
    }
}

impl HomeRow {
    pub fn new(kind: Kind, name: &str, state: &str, enter: Enter, next: &str) -> Self {
        Self {
            id: RowId::new(kind, name),
            state: state.to_owned(),
            active: false,
            is_login_of_an_api: false,
            details: Vec::new(),
            enter,
            verb: kind.verb(),
            next: next.to_owned(),
            needs_person: false,
        }
    }

    /// A row that `kurama <args>` opens, in the explorer of `opens`.
    fn opened_by(kind: Kind, name: &str, state: &str, args: &[&str], opens: &str) -> Self {
        let args = args.iter().map(|arg| arg.to_string()).collect();
        let next = format!("Enter opens the {opens}");
        Self::new(kind, name, state, Enter::Run(vec![args]), &next)
    }

    /// Nothing is there yet: Enter connects it.
    pub fn connects(&self) -> bool {
        matches!(
            self.enter,
            Enter::ConnectAws | Enter::Connect(_) | Enter::AddSkill
        )
    }

    pub fn aws_profile(&self) -> Option<&AwsProfile> {
        match &self.enter {
            Enter::Assume(profile) => Some(profile),
            _ => None,
        }
    }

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

    pub fn from_profile(status: &ProfileStatus, now: Timestamp) -> Self {
        let region = ("Region", or_none(status.region.as_deref()));
        let mut details = vec![("Profile", status.name.clone())];
        details.extend(match status.auth.sso() {
            Some(sso) => [
                ("Kind", "aws sso".to_owned()),
                ("Account", or_none(sso.account_id.as_deref())),
                ("Role", or_none(sso.role_name.as_deref())),
                region,
            ],
            None => [
                ("Kind", "aws".to_owned()),
                ("Role", or_none(status.auth.role_arn())),
                region,
                ("MFA", or_none(status.mfa_serial.as_deref())),
            ],
        });
        // Few roles ask for one, so its line is there only when it is set.
        details.extend(status.external_id.clone().map(|id| ("External ID", id)));
        details.extend([
            ("Session", describe_session(&status.session, now)),
            (
                "Shell",
                holds(status.active, "this shell holds its credentials"),
            ),
        ]);
        let assume = Enter::Assume(AwsProfile {
            auth: status.auth.clone(),
            session_expires_at: status.session.expires_at(),
        });
        let state = state_of_profile(status, now);
        let next = next_of_profile(status);
        Self {
            active: status.active,
            details,
            verb: match (status.lack().and_then(|lack| lack.remedy), &status.auth) {
                (Some(Remedy::SignIn { .. }), _) => "log in and assume",
                (_, ProfileAuth::IamUser) => "use its keys",
                (_, ProfileAuth::Role(_) | ProfileAuth::SdkRole(_) | ProfileAuth::Sso(_)) => {
                    Kind::Aws.verb()
                }
            },
            needs_person: status.needs_human(),
            ..Self::new(Kind::Aws, &status.name, &state, assume, &next)
        }
    }

    pub fn from_auth(status: &AuthStatus, is_login_of_an_api: bool, now: Timestamp) -> Self {
        let name = &status.name;
        let explain = |why: String| (Enter::Explain(why.clone()), "why no login", why);
        let read_each_time =
            |what: &str| explain(format!("{name} uses {what}; there is nothing to log in to"));
        let say_how = |how: String| (Enter::Explain(how.clone()), "how to replace the key", how);
        let run_login = |next| (Enter::Run(vec![login(name)]), Kind::Auth.verb(), next);
        let (grant_or_header, (enter, verb, next)) = match &status.detail {
            AuthDetail::OAuth { grant_type } => (
                ("Grant", grant_type.as_str().to_string()),
                match (&status.token, &status.pasted) {
                    // No run after the login would find what it got.
                    (TokenState::NotKept(reason), _) => explain(format!(
                        "No token is kept ({reason}); {}",
                        reason.next_step(&shell_quote(name))
                    )),
                    (_, Some(PastedKey::NoStore(why))) => explain(why.clone()),
                    (TokenState::StoredUnreadable, _) => {
                        run_login(format!("Enter {}", reads_stored("login")))
                    }
                    _ => run_login(format!("Enter runs kurama login {name}")),
                },
            ),
            AuthDetail::Token { header } => (
                ("Header", or_none(header.as_deref())),
                match &status.pasted {
                    None => read_each_time("a credential issued elsewhere"),
                    Some(PastedKey::Kept) => say_how(format!(
                        "{name} uses the key you pasted; kurama login {} --force replaces it",
                        shell_quote(name)
                    )),
                    Some(PastedKey::NoStore(why)) => explain(why.clone()),
                    Some(PastedKey::Missing) => {
                        run_login("Enter asks for the key and keeps it".to_owned())
                    }
                    Some(PastedKey::StoredUnreadable) => {
                        run_login(format!("Enter {}", reads_stored("key")))
                    }
                    Some(PastedKey::Unreadable(_)) => {
                        run_login("Enter tries to read the key again".to_owned())
                    }
                },
            ),
            AuthDetail::Secrets => (
                ("Secrets", status.env_vars.len().to_string()),
                read_each_time("secrets read on each use"),
            ),
        };
        let state = state_of_source(status, now);
        let expires = match status.token {
            TokenState::Valid {
                expires_at: Some(at),
            } => at.utc_seconds(),
            _ => "-".to_string(),
        };
        Self {
            active: status.active,
            is_login_of_an_api,
            details: vec![
                ("Source", name.clone()),
                ("Kind", status.detail.kind().as_str().to_string()),
                grant_or_header,
                ("Env var", status.env_vars.join(" ")),
                ("Token", describe_token(&status.token, now)),
                ("Expires", expires),
                ("Shell", holds(status.active, "holds its token")),
            ],
            verb,
            ..Self::new(Kind::Auth, name, &state, enter, &next)
        }
    }

    /// `auth` is the source it signs in with. While a login is missing that a
    /// later run would find, Enter starts with it.
    pub fn from_api(profile: &ApiProfile, auth: Option<&AuthStatus>, now: Timestamp) -> Self {
        let name = &profile.name;
        let description = profile.spec.as_ref().map(|spec| match &spec.source {
            SpecSource::Url(source) | SpecSource::File(source) => source.as_str(),
        });
        let login_first = auth.filter(|auth| auth.needs_human && keeps_a_login(auth));
        let key = login_first.and_then(|auth| auth.pasted.as_ref());
        let lacks_key = matches!(key, Some(PastedKey::Missing));
        let stored = login_first.and_then(|auth| match (&auth.token, key) {
            (_, Some(PastedKey::StoredUnreadable)) => Some("key"),
            (TokenState::StoredUnreadable, _) => Some("login"),
            _ => None,
        });
        let first = match (key, stored) {
            (Some(PastedKey::Missing), _) => "asks for the key".to_owned(),
            (_, Some(what)) => reads_stored(what),
            // The keychain may be unlocked by now.
            (Some(PastedKey::Unreadable(_)), None) => "tries to read the key again".to_owned(),
            (_, None) => "logs in".to_owned(),
        };
        let login_first = login_first.map(|auth| auth.name.clone());
        let explore = vec!["api".to_owned(), name.clone()];
        let call = format!(
            "Call it: kurama api {} /<path> (it has no description to explore)",
            shell_quote(name)
        );
        let (enter, verb, next) = match (login_first, description) {
            (None, Some(_)) => (
                Enter::Run(vec![explore]),
                Kind::Api.verb(),
                "Enter opens the explorer".to_owned(),
            ),
            (Some(source), Some(_)) => (
                Enter::Run(vec![login(&source), explore]),
                match stored {
                    _ if lacks_key => "paste the key and explore",
                    // The login finds it there, as a rule.
                    Some(_) => Kind::Api.verb(),
                    None => "log in and explore",
                },
                format!("Enter {first}, then explores it"),
            ),
            (Some(source), None) => (
                Enter::LogIn { source, then: call },
                if lacks_key { "paste the key" } else { "log in" },
                format!("Enter {first}, then shows the call"),
            ),
            (None, None) => (Enter::Explain(call.clone()), "how to call it", call),
        };
        let state = auth.map(|auth| state_of_source(auth, now));
        let token = auth.map(|auth| describe_token(&auth.token, now));
        let active = auth.is_some_and(|auth| auth.active);
        let mut details = vec![
            ("API", name.clone()),
            ("Base URL", profile.base_url.to_string()),
            ("About", or_none(profile.description.as_deref())),
            ("Auth", or_none(profile.auth.as_deref())),
            ("Token", or_none(token.as_deref())),
            ("AWS profile", or_none(profile.aws_profile.as_deref())),
            ("OpenAPI", or_none(description)),
        ];
        if auth.is_some() {
            details.push(("Shell", holds(active, "holds its token")));
        }
        Self {
            active,
            details,
            verb,
            ..Self::new(Kind::Api, name, &state.unwrap_or_default(), enter, &next)
        }
    }

    pub fn from_db(status: &DbStatusRow) -> Self {
        let name = &status.name;
        Self {
            details: vec![
                ("Database", name.clone()),
                ("Engine", status.engine.as_str().to_string()),
                ("Name", status.database.clone()),
                ("Host", or_none(status.host.as_deref())),
                ("Allow write", status.allow_write.to_string()),
            ],
            ..Self::opened_by(Kind::Db, name, "", &["db", name], DATABASE)
        }
    }

    pub fn from_data(status: &DataStatusRow) -> Self {
        let name = &status.name;
        Self {
            details: vec![
                ("Workspace", name.clone()),
                ("Engine", "duckdb".into()),
                ("Sources", status.sources.len().to_string()),
                ("AWS profile", or_none(status.aws_profile.as_deref())),
                ("Region", or_none(status.region.as_deref())),
            ],
            ..Self::opened_by(Kind::Data, name, "", &["data", name], DATA)
        }
    }

    /// `profile` is the connection's `aws_profile`, whose state it has, or
    /// `None` when no AWS file has such a profile.
    pub fn from_s3(status: &S3StatusRow, profile: Option<&ProfileStatus>, now: Timestamp) -> Self {
        let name = &status.name;
        let state = profile.map(|profile| state_of_profile(profile, now));
        let session = profile.map(|profile| describe_session(&profile.session, now));
        let start = status.start();
        Self {
            details: vec![
                ("Connection", name.clone()),
                ("AWS profile", status.aws_profile.clone()),
                ("Session", or_none(session.as_deref())),
                ("Region", or_none(status.region.as_deref())),
                ("Start", start.unwrap_or_else(|| "the bucket list".into())),
            ],
            ..Self::opened_by(
                Kind::S3,
                name,
                state.as_deref().unwrap_or("unknown profile"),
                &["s3", name],
                "S3 explorer",
            )
        }
    }

    /// A file of the current directory that no section names, opened by its
    /// path.
    pub fn from_found(file: &FoundFile) -> Self {
        const READ_ONLY: &str = "read only, no section needed";
        // `./` keeps a name that starts with `-` from reading as an option,
        // and tells the file from a section, which can have its name.
        let path = format!("./{}", file.name);
        let (kind, format, access, args, opens): (_, _, _, &[&str], _) = match file.kind {
            FoundKind::Description => (
                Kind::Api,
                if file.name.to_ascii_lowercase().ends_with(".json") {
                    "json"
                } else {
                    "yaml"
                },
                "no configured credential is sent, no section needed",
                &["api", &path],
                "explorer",
            ),
            FoundKind::Sqlite => (Kind::Db, "sqlite", READ_ONLY, &["db", &path], DATABASE),
            FoundKind::Data(format) => (
                Kind::Data,
                match format {
                    DataFormat::Csv => "csv",
                    DataFormat::Jsonl => "jsonl",
                    DataFormat::Parquet => "parquet",
                    DataFormat::Sqlite => "sqlite",
                },
                READ_ONLY,
                &["data", &path, "--explore"],
                DATA,
            ),
        };
        Self {
            details: vec![
                ("File", file.path.display().to_string()),
                ("Format", format.into()),
                ("Size", format!("{} bytes", file.size)),
                ("Access", access.into()),
            ],
            ..Self::opened_by(kind, &path, "found here", args, opens)
        }
    }
}

/// Whether a run after a login finds what the login got.
fn keeps_a_login(status: &AuthStatus) -> bool {
    !matches!(status.token, TokenState::NotKept(_))
        && !matches!(status.pasted, Some(PastedKey::NoStore(_)))
}

/// What Enter does with an entry this build may not read before macOS asked.
/// Allowed for this time only, the next run is asked about again.
fn reads_stored(what: &str) -> String {
    format!("reads the stored {what} (macOS asks first: choose Always Allow)")
}

fn next_of_profile(status: &ProfileStatus) -> String {
    match (status.lack(), &status.auth) {
        (Some(KeysLack { reason, remedy }), _) => match remedy {
            Some(Remedy::SignIn { .. }) => "Enter logs in, then assumes the role".into(),
            Some(configure) => format!("Run `{}`", configure.command()),
            None => format!("Correct ~/.aws: {reason}"),
        },
        (None, _) if status.session == SessionState::StoredUnreadable => {
            format!("Enter {}", reads_stored("MFA session"))
        }
        (None, _) if status.needs_code => "Enter asks for the MFA code (not in 1Password)".into(),
        (None, ProfileAuth::Sso(_)) => "Enter gets its credentials".into(),
        (None, ProfileAuth::IamUser) => "Enter gives this shell its access keys".into(),
        (None, ProfileAuth::Role(_) | ProfileAuth::SdkRole(_)) => "Enter assumes the role".into(),
    }
}

#[cfg(test)]
#[path = "rows_tests.rs"]
mod tests;
