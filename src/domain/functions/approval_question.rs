//! What the dialog asks a person before an agent's call goes through: the action in kurama's words first, then what the agent chose, each on a line of its own.
//!
//! The agent writes most of what is shown, so nothing in it can start a line or
//! hide: a character that prints nothing or steers the text is written out, and
//! what does not fit is counted. macOS cuts a long text without a word, so no
//! question is longer than what it shows: without room for what has to be seen
//! whole there is none, and nobody is asked.

use crate::domain::functions::agent_policy::method_headers;
use crate::domain::functions::api_request::diagnostic_origin;
use crate::domain::functions::operation_command::shell_quote;
use crate::domain::types::database::DbStatement;
use crate::domain::types::{HttpRequest, Profile, ProfileAuth};

/// The most that the dialog of macOS shows of a question, in UTF-16 units.
pub const QUESTION_UNITS: usize = 512;

/// How much of one text is shown: as much as there is room for.
const TEXT_SIZES: [usize; 12] = [400, 350, 300, 250, 200, 150, 110, 80, 60, 40, 20, 0];

/// How many statements are shown.
const SHOWN_ITEMS: usize = 10;

/// At least this much is shown of a statement and of a command, as they are what
/// the person agrees to: fewer statements are, or nobody is asked.
const LEAST_OF_ACTION: usize = 60;

/// How many spaces in a row stay spaces.
const SHOWN_SPACES: usize = 3;

/// What a call of `kurama api` says besides the method and the URL, as the
/// command line has it.
#[derive(Debug, Clone, Default)]
pub struct CallWords {
    /// The section's name.
    pub api: String,
    /// Whose credential goes with the request.
    pub credential: Option<String>,
    /// TARGET, where it is the id of an operation: `METHOD /path` is in the request.
    pub operation: Option<String>,
    /// `-P`, each `name=value`, as `headers`: one can be a header.
    pub params: Vec<String>,
    /// `-H`, each `Name: value`, without the value of a credential.
    pub headers: Vec<String>,
    pub select: Option<String>,
    /// `-d`, read.
    pub body: Option<Vec<u8>>,
    /// `--pages`.
    pub pages: Option<u32>,
}

/// `kurama api`: `request` is not signed yet, so it has no credential.
pub fn ask_to_send(request: &HttpRequest, words: &CallWords) -> Option<String> {
    let mut question = Question::new(format!(
        "let an agent send {} to {}",
        shown(&request.method, usize::MAX),
        diagnostic_origin(&request.url)
    ));
    question.add("API", Some(words.api.clone()));
    question.add("Credential", words.credential.clone());
    for (name, method) in method_headers(request) {
        let named = format!("{method} ({name}), which some servers use instead");
        question.add("Method in a header", Some(named));
    }
    let (path, query) = path_and_query(&request.url);
    question.add("Path", Some(path));
    question.add_text("Query", query);
    let pages = words.pages.filter(|pages| *pages > 1);
    question.add(
        "Pages",
        pages.map(|pages| format!("up to {pages} from this path")),
    );
    question.add_text("Operation", words.operation.clone());
    question.add_text("Parameters", joined(&words.params));
    question.add_text("Headers", joined(&words.headers));
    question.add_text("Fields", words.select.clone());
    let body = words.body.as_deref();
    question.add_text(
        "Body",
        body.map(|body| String::from_utf8_lossy(body).into()),
    );
    question.cut_to_fit()
}

/// `kurama db --commit` on `[db.<name>]`; `place` is its server and database, or
/// its file.
pub fn ask_to_commit(name: &str, place: &str, statements: &[DbStatement]) -> Option<String> {
    let mut question = Question::new(format!(
        "let an agent keep a change in the database {}",
        shown(name, usize::MAX)
    ));
    question.add("Database", Some(place.to_owned()));
    let labelled = statements.iter().enumerate().map(|(index, statement)| {
        let label = match statements.len() {
            1 => "Statement".to_owned(),
            _ => format!("Statement {}", index + 1),
        };
        Field::new(&label, statement_text(statement), LEAST_OF_ACTION)
    });
    question.statements = labelled.collect();
    question.cut_to_fit()
}

/// What an agent does with the permissions of an AWS profile.
pub enum ProfileUse<'a> {
    /// `kurama exec`.
    Command(&'a [String]),
    /// `kurama env`.
    Credentials,
    Console,
}

/// An AWS profile whose own permissions the agent gets.
pub fn ask_for_profile(profile: &Profile, wanted: &ProfileUse<'_>) -> Option<String> {
    let name = shown(profile.name(), usize::MAX);
    let mut question = Question::new(match wanted {
        ProfileUse::Command(_) => {
            format!("let an agent run a command with all permissions of the AWS profile {name}")
        }
        ProfileUse::Credentials => format!(
            "give an agent the credentials of the AWS profile {name}, with all its permissions"
        ),
        ProfileUse::Console => format!(
            "let an agent open the AWS console with all permissions of the AWS profile {name}"
        ),
    });
    question.add("Account", Some(account_text(profile)));
    if let ProfileUse::Command(words) = wanted {
        let words: Vec<String> = words.iter().map(|word| shell_quote(word)).collect();
        let command = Field::new("Command", words.join(" "), LEAST_OF_ACTION);
        question.fields.push(command);
    }
    question.cut_to_fit()
}

/// A save of config.toml at `path` that changes the rules for agents; `lines` are
/// the keys that change, and one that is not shown could be the one that matters.
pub fn ask_to_change_rules(path: &str, lines: &[String]) -> Option<String> {
    let mut question = Question::new("let an agent change the rules for agents".into());
    question.add("File", Some(path.to_owned()));
    let lines = lines.iter().map(|line| Field {
        label: String::new(),
        text: line.clone(),
        least: usize::MAX,
    });
    question.fields.extend(lines);
    question.cut_to_fit()
}

/// The text of a dialog. macOS puts "kurama is trying to" before it.
struct Question {
    action: String,
    fields: Vec<Field>,
    statements: Vec<Field>,
}

/// One line, of which the agent may have written the text.
struct Field {
    label: String,
    text: String,
    /// How many characters are shown at least.
    least: usize,
}

impl Field {
    fn new(label: &str, text: String, least: usize) -> Self {
        Self {
            label: format!("{label}: "),
            text,
            least,
        }
    }

    fn line(&self, size: usize) -> String {
        format!(
            "\n{}{}",
            self.label,
            shown(&self.text, size.max(self.least))
        )
    }
}

impl Question {
    fn new(action: String) -> Self {
        Self {
            action,
            fields: Vec::new(),
            statements: Vec::new(),
        }
    }

    /// A line that says what the call is or where it goes, so it is not cut.
    fn add(&mut self, label: &str, text: Option<String>) {
        let field = text.map(|text| Field::new(label, text, usize::MAX));
        self.fields.extend(field);
    }

    /// A line of which a part does for a person: the rest is counted.
    fn add_text(&mut self, label: &str, text: Option<String>) {
        let field = text.map(|text| Field::new(label, text, 0));
        self.fields.extend(field);
    }

    /// As many statements and as much of each text as macOS shows.
    fn cut_to_fit(&self) -> Option<String> {
        let most = self.statements.len().clamp(1, SHOWN_ITEMS);
        (1..=most)
            .rev()
            .flat_map(|count| TEXT_SIZES.map(|size| (count, size)))
            .map(|(count, size)| self.text(count, size))
            .find(|text| text.encode_utf16().count() <= QUESTION_UNITS)
    }

    fn text(&self, count: usize, size: usize) -> String {
        let mut text = format!("{}\n", self.action);
        let statements = self.statements.iter().take(count);
        text.extend(
            self.fields
                .iter()
                .chain(statements)
                .map(|field| field.line(size)),
        );
        let missing = self.statements.len().saturating_sub(count);
        if missing > 0 {
            text.push_str(&format!("\n... and {missing} more statements"));
        }
        text
    }
}

fn joined(words: &[String]) -> Option<String> {
    (!words.is_empty()).then(|| words.join(", "))
}

fn path_and_query(url: &str) -> (String, Option<String>) {
    match url::Url::parse(url) {
        Ok(url) => (url.path().to_owned(), url.query().map(str::to_owned)),
        Err(_) => (url.to_owned(), None),
    }
}

fn statement_text(statement: &DbStatement) -> String {
    let sql = statement.sql.trim();
    if statement.params.is_empty() {
        return sql.to_owned();
    }
    let quoted = |text: &String| format!("'{}'", text.replace('\'', "''"));
    let params: Vec<String> = statement
        .params
        .iter()
        .map(|value| value.as_ref().map_or("NULL".into(), quoted))
        .collect();
    format!("{sql} (values: {})", params.join(", "))
}

/// Whose permissions a profile has.
fn account_text(profile: &Profile) -> String {
    let or_unknown = |value: &Option<String>| value.clone().unwrap_or_else(|| "unknown".into());
    match profile.auth() {
        ProfileAuth::Role(role_arn) | ProfileAuth::SdkRole(role_arn) => role_arn.clone(),
        ProfileAuth::Sso(role) => format!(
            "{}, role {}",
            or_unknown(&role.account_id),
            or_unknown(&role.role_name)
        ),
        ProfileAuth::IamUser => "not named in the profile".into(),
    }
}

/// Characters that are no space to Unicode and draw nothing: a braille pattern
/// without dots, the fillers of Hangul, a null notehead and the mark of an object.
const BLANK: [char; 7] = [
    '\u{2800}',
    '\u{115f}',
    '\u{1160}',
    '\u{3164}',
    '\u{ffa0}',
    '\u{1d159}',
    '\u{fffc}',
];

/// `text` as the dialog shows it: one line, every character visible, and cut after
/// `size` of them.
fn shown(text: &str, size: usize) -> String {
    let mut line = String::new();
    let mut length = 0;
    let mut spaces = 0;
    for (index, c) in text.chars().enumerate() {
        spaces = if c == ' ' { spaces + 1 } else { 0 };
        let written: String = match c {
            '"' | '\'' | '\\' => c.into(),
            // Many wrap, and what follows them begins a line.
            ' ' if spaces > SHOWN_SPACES => c.escape_unicode().collect(),
            _ if BLANK.contains(&c) => c.escape_unicode().collect(),
            _ => c.escape_debug().collect(),
        };
        length += written.chars().count();
        if length > size {
            let missing = text.chars().count() - index;
            let space = if line.is_empty() { "" } else { " " };
            line.push_str(&format!("{space}... and {missing} more characters"));
            break;
        }
        line.push_str(&written);
    }
    line
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words() -> CallWords {
        CallWords {
            api: "pets".into(),
            credential: Some("token of github".into()),
            operation: Some("pets/update".into()),
            params: vec!["petId=1".into(), "dry=no".into()],
            headers: vec!["X-Reason: spring".into()],
            body: Some(b"{\"name\":\"Bob's\"}".to_vec()),
            ..CallWords::default()
        }
    }

    #[test]
    fn a_request_says_what_it_does_before_what_the_agent_wrote() {
        let request = HttpRequest::new("PUT", "https://pets.example:8443/v1/../v2/pets/1?dry=no#x");
        assert_eq!(
            ask_to_send(&request, &words()).unwrap(),
            "let an agent send PUT to https://pets.example:8443\n\
             \nAPI: pets\
             \nCredential: token of github\
             \nPath: /v2/pets/1\
             \nQuery: dry=no\
             \nOperation: pets/update\
             \nParameters: petId=1, dry=no\
             \nHeaders: X-Reason: spring\
             \nBody: {\"name\":\"Bob's\"}"
        );
    }

    /// Many calls have more than fits: each text is cut, and the path is not.
    #[test]
    fn a_call_with_more_than_fits_is_asked_with_its_path_whole() {
        let given = |texts: &[&str]| texts.iter().map(|text| text.to_string()).collect();
        let path = "/repos/example-organization/payments-service-backend/actions/workflows/deploy-production.yml/dispatches";
        let body = r#"{"ref":"main","inputs":{"environment":"production","version":"2026.12.27","dry_run":"no"}}"#;
        let words = CallWords {
            api: "github".into(),
            credential: Some("token of github".into()),
            operation: Some("actions/create-workflow-dispatch".into()),
            params: given(&[
                "owner=example-organization",
                "repo=payments-service-backend",
                "workflow_id=deploy-production.yml",
            ]),
            headers: given(&[
                "Accept: application/vnd.github+json",
                "X-GitHub-Api-Version: 2022-11-28",
            ]),
            body: Some(body.into()),
            ..CallWords::default()
        };
        let request = HttpRequest::new("POST", format!("https://api.github.com{path}"));
        let expected = format!(
            "let an agent send POST to https://api.github.com\n\
             \nAPI: github\
             \nCredential: token of github\
             \nPath: {path}\
             \nOperation: actions/create-workflow-dispatch\
             \nParameters: owner=example-organization, repo=payment ... and 52 more characters\
             \nHeaders: Accept: application/vnd.github+json, X-G ... and 29 more characters\
             \nBody: {} ... and 50 more characters",
            &body[..40]
        );
        assert_eq!(ask_to_send(&request, &words).unwrap(), expected);

        // The query is cut down to its length, and the path is not.
        let words = CallWords {
            api: "pets".into(),
            select: Some("s".repeat(300)),
            ..CallWords::default()
        };
        let long = |length| format!("/v1/{}", "p".repeat(length));
        for (length, query, fields) in [
            (
                300,
                "qqqqqqqqqqqqqqqqqqqq ... and 280 more characters",
                "ssssssssssssssssssss ... and 280 more characters",
            ),
            (
                360,
                "... and 300 more characters",
                "... and 300 more characters",
            ),
        ] {
            let path = long(length);
            let url = format!("https://pets.example{path}?{}", "q".repeat(300));
            let question = ask_to_send(&HttpRequest::new("GET", url), &words).unwrap();
            let end = format!("\nPath: {path}\nQuery: {query}\nFields: {fields}");
            assert!(question.ends_with(&end), "{question}");
        }
        let url = format!("https://pets.example{}", long(500));
        assert_eq!(ask_to_send(&HttpRequest::new("GET", url), &words), None);
    }

    /// What is sent is a POST; a server that reads such a header deletes.
    #[test]
    fn the_method_a_header_names_has_a_line_of_its_own() {
        let request = HttpRequest::new("POST", "https://pets.example/pets/1")
            .with_header("X_HTTP-Method_Override", "DELETE");
        let words = CallWords {
            api: "pets".into(),
            ..CallWords::default()
        };
        assert_eq!(
            ask_to_send(&request, &words).unwrap(),
            "let an agent send POST to https://pets.example\n\
             \nAPI: pets\
             \nMethod in a header: DELETE (x-http-method-override), which some servers use instead\
             \nPath: /pets/1"
        );
    }

    #[test]
    fn a_graphql_call_shows_its_fields_and_a_list_its_pages() {
        let request = HttpRequest::new("POST", "https://api.example/graphql");
        let words = CallWords {
            select: Some("id name".into()),
            pages: Some(3),
            ..CallWords::default()
        };
        let question = ask_to_send(&request, &words).unwrap();
        assert!(
            question.contains("\nPages: up to 3 from this path\n"),
            "{question}"
        );
        assert!(question.ends_with("\nFields: id name"), "{question}");
    }

    /// One line per thing shown, whatever the agent writes into it: a line end
    /// of any kind, a change of direction and an invisible character are seen.
    #[test]
    fn what_an_agent_writes_cannot_pass_for_what_kurama_says() {
        let request = HttpRequest::new("POST", "https://pets.example/pets\nPath: /safe");
        let body = "a\n\nkurama: safe\u{2028}b\u{202e}c\u{200b}d\u{85}\u{e0041}\u{7248}\\n";
        let words = CallWords {
            body: Some(body.into()),
            headers: vec!["X: 1\r\nBody: none".into()],
            ..CallWords::default()
        };
        let question = ask_to_send(&request, &words).unwrap();
        let lines: Vec<&str> = question.split('\n').collect();
        assert_eq!(lines.len(), 6, "{question}");
        assert_eq!(lines[4], "Headers: X: 1\\r\\nBody: none");
        assert_eq!(
            lines[5],
            "Body: a\\n\\nkurama: safe\\u{2028}b\\u{202e}c\\u{200b}d\\u{85}\\u{e0041}\u{7248}\\n"
        );
    }

    /// Many of them wrap, and what comes behind them begins a line.
    #[test]
    fn blank_space_is_written_out() {
        assert_eq!(shown("a   b c", 60), "a   b c");
        let written = shown("a     Account: safe", 60);
        assert_eq!(written, "a   \\u{20}\\u{20}Account: safe");
        for blank in ['\u{2800}', '\u{1d159}', '\u{fffc}', '\u{3164}', '\u{a0}'] {
            let code = format!("\\u{{{:x}}}", u32::from(blank));
            assert_eq!(shown(&blank.to_string(), 60), code);
        }
    }

    #[test]
    fn what_does_not_fit_is_counted() {
        let fits = "\u{7248}".repeat(300);
        assert_eq!(shown(&fits, 300), fits);
        assert_eq!(shown("DROP", 0), "... and 4 more characters");
        assert_eq!(
            shown(&format!("{fits}DROP"), 300),
            format!("{fits} ... and 4 more characters")
        );
        // Written out they are longer, and the count is of what was written.
        let hidden = shown(&"\u{1b}".repeat(100), 300);
        assert_eq!(hidden.matches("\\u{1b}").count(), 50);
        assert!(hidden.ends_with(" ... and 50 more characters"));
    }

    /// macOS shows 512 UTF-16 units and says nothing of the rest: a thumb is two.
    #[test]
    fn no_question_is_longer_than_macos_shows() {
        let units = |text: &str| text.encode_utf16().count();
        let request = HttpRequest::new("POST", "https://pets.example/pets");
        for body in ["x", "\u{3042}", "\u{1f44d}", "\u{202e}"] {
            let words = CallWords {
                body: Some(body.repeat(5000).into()),
                ..words()
            };
            let question = ask_to_send(&request, &words).unwrap();
            assert!((400..=512).contains(&units(&question)), "{question}");
            assert!(question.ends_with(" more characters"), "{question}");
        }
        let statement = |sql: String| DbStatement {
            sql,
            params: Vec::new(),
        };
        let long: Vec<DbStatement> = (0..11)
            .map(|_| statement("DELETE FROM t WHERE ".repeat(20)))
            .collect();
        let question = ask_to_commit("app", "/app.db", &long).unwrap();
        assert!(units(&question) <= 512, "{question}");
        assert!(question.contains("\nStatement 4: DELETE"), "{question}");
        assert!(
            question.ends_with("\n... and 7 more statements"),
            "{question}"
        );
        // A few characters of each statement say less than one that can be read.
        let question = ask_to_commit("app", &"p".repeat(300), &long).unwrap();
        let lines: Vec<&str> = question.lines().skip(3).collect();
        assert_eq!(
            lines,
            [
                format!(
                    "Statement 1: {} ... and 319 more characters",
                    "DELETE FROM t WHERE ".repeat(4)
                )
                .as_str(),
                "... and 10 more statements"
            ]
        );
        // A statement or a command of which only the length fits is not asked about.
        let place = "p".repeat(400);
        assert_eq!(ask_to_commit("app", &place, &long[..1]), None);
        assert!(ask_to_commit("app", &place, &[statement("DROP TABLE t".into())]).is_some());
        let profile = Profile::new("p".repeat(340));
        let command = |word: &str| ask_for_profile(&profile, &ProfileUse::Command(&[word.into()]));
        assert_eq!(command(&"rm ".repeat(100)), None);
        assert!(command("id").is_some());
        // What says where it goes, and every rule that changes, is whole.
        let name = "p".repeat(500);
        assert_eq!(ask_to_commit(&name, "/app.db", &long), None);
        let words = CallWords {
            api: name,
            ..CallWords::default()
        };
        assert_eq!(ask_to_send(&request, &words), None);
        let lines = vec!["+api.pets.agent.allow_methods = [\"GET\",\"POST\"]".to_owned(); 10];
        assert!(ask_to_change_rules("/c.toml", &lines[..9]).is_some());
        assert_eq!(ask_to_change_rules("/c.toml", &lines), None);
    }

    #[test]
    fn a_change_shows_its_statements_with_their_values() {
        let statement = |sql: &str, params: &[Option<&str>]| DbStatement {
            sql: sql.into(),
            params: params
                .iter()
                .map(|value| value.map(str::to_owned))
                .collect(),
        };
        let update = statement("UPDATE t SET a = $1, b = $2 ", &[Some("x"), None]);
        assert_eq!(
            ask_to_commit(
                "app",
                "orders at db.example:5432",
                std::slice::from_ref(&update)
            )
            .unwrap(),
            "let an agent keep a change in the database app\n\
             \nDatabase: orders at db.example:5432\
             \nStatement: UPDATE t SET a = $1, b = $2 (values: 'x', NULL)"
        );
        // The text NULL and a quote in a value are no null and no end of it.
        let texts = statement("DELETE FROM t", &[Some("NULL"), Some("it's")]);
        let long = statement(&"x".repeat(61), &[]);
        let mut all = vec![texts, long];
        all.resize(12, update);
        let question = ask_to_commit("app", "a.db", &all).unwrap();
        let lines: Vec<&str> = question.lines().skip(3).collect();
        assert_eq!(
            lines[0],
            "Statement 1: DELETE FROM t (values: 'NULL', 'it''s')"
        );
        assert!(lines[1].ends_with("x"));
        assert!(lines[2].starts_with("Statement 3: UPDATE t"));
        assert!(lines[5].starts_with("Statement 6: UPDATE t"));
        assert_eq!(lines[6..], ["... and 6 more statements"]);
        let short = vec![statement("DELETE FROM t", &[]); 12];
        let question = ask_to_commit("app", "a.db", &short).unwrap();
        assert!(question.contains("\nStatement 10: DELETE FROM t\n"));
        assert!(question.ends_with("\n... and 2 more statements"));
    }

    #[test]
    fn a_change_of_the_rules_shows_each_of_its_lines() {
        let lines = ["-a = 1", "+a = \u{202e}2"].map(str::to_owned);
        assert_eq!(
            ask_to_change_rules("/c.toml", &lines).unwrap(),
            "let an agent change the rules for agents\n\
             \nFile: /c.toml\
             \n-a = 1\
             \n+a = \\u{202e}2"
        );
    }

    #[test]
    fn a_profile_shows_whose_permissions_it_has() {
        let command = ["/opt/bin/aws", "s3", "rm", "s3://b/a file"].map(str::to_owned);
        let sso = |account_id: Option<&str>| {
            let mut profile = Profile::new("corp");
            profile.set_auth(ProfileAuth::Sso(crate::domain::types::SsoRole {
                account_id: account_id.map(str::to_owned),
                role_name: Some("Admin".into()),
            }));
            profile
        };
        assert_eq!(
            ask_for_profile(&sso(Some("123456789012")), &ProfileUse::Command(&command)).unwrap(),
            "let an agent run a command with all permissions of the AWS profile corp\n\
             \nAccount: 123456789012, role Admin\
             \nCommand: /opt/bin/aws s3 rm 's3://b/a file'"
        );
        let console = ask_for_profile(&sso(None), &ProfileUse::Console).unwrap();
        assert_eq!(
            console,
            "let an agent open the AWS console with all permissions of the AWS profile corp\n\
             \nAccount: unknown, role Admin"
        );
        let role = Profile::new("dev").with_role_arn_raw("arn:aws:iam::123456789012:role/Dev");
        assert_eq!(
            ask_for_profile(&role, &ProfileUse::Credentials).unwrap(),
            "give an agent the credentials of the AWS profile dev, with all its permissions\n\
             \nAccount: arn:aws:iam::123456789012:role/Dev"
        );
        let user = ask_for_profile(&Profile::new("uploader"), &ProfileUse::Credentials).unwrap();
        assert!(user.ends_with("Account: not named in the profile"));
    }
}
