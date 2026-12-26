//! What the dialog asks a person before an agent's call goes through: the action in kurama's words first, then what the agent chose, each on a line of its own.
//!
//! The agent writes most of what is shown, so nothing in it can start a line or
//! hide: a character that prints nothing or steers the text is written out, and
//! what does not fit is counted.

use crate::domain::functions::agent_policy::method_headers;
use crate::domain::functions::api_request::diagnostic_origin;
use crate::domain::functions::operation_command::shell_quote;
use crate::domain::types::database::DbStatement;
use crate::domain::types::{HttpRequest, Profile, ProfileAuth};

/// How much of one thing the agent chose is shown.
const SHOWN_CHARS: usize = 300;

/// What a call of `kurama api` says besides the method and the URL, as the
/// command line has it.
#[derive(Debug, Clone, Default)]
pub struct CallWords {
    /// TARGET, where the API's description has the operation.
    pub operation: Option<String>,
    /// `-P`, each `name=value`.
    pub params: Vec<String>,
    /// `-H`, each `Name: value`.
    pub headers: Vec<String>,
    pub select: Option<String>,
    /// `-d`, read.
    pub body: Option<Vec<u8>>,
    /// `--pages`.
    pub pages: Option<u32>,
}

/// `kurama api`: `request` is not signed yet, so it has no credential.
pub fn ask_to_send(request: &HttpRequest, words: &CallWords) -> String {
    let renamed: String = method_headers(request)
        .map(|(name, method)| format!(", which its {name} header makes {},", shown(method)))
        .collect();
    let mut question = Question::new(format!(
        "let an agent send {}{renamed} to {}",
        shown(&request.method),
        diagnostic_origin(&request.url)
    ));
    question.add("Path", Some(path_and_query(&request.url)));
    let pages = words.pages.filter(|pages| *pages > 1);
    question.add(
        "Pages",
        pages.map(|pages| format!("up to {pages} from this path")),
    );
    question.add("Operation", words.operation.clone());
    question.add("Parameters", joined(&words.params));
    question.add("Headers", joined(&words.headers));
    question.add("Fields", words.select.clone());
    let body = words.body.as_deref();
    question.add(
        "Body",
        body.map(|body| String::from_utf8_lossy(body).into()),
    );
    question.0
}

/// `kurama db --commit` on `[db.<name>]`; `place` is its server and database, or
/// its file.
pub fn ask_to_commit(name: &str, place: &str, statements: &[DbStatement]) -> String {
    let mut question = Question::new(format!(
        "let an agent keep a change in the database {}",
        shown(name)
    ));
    question.add("Database", Some(place.to_owned()));
    let texts: Vec<String> = statements.iter().map(statement_text).collect();
    let label = match texts.len() {
        1 => "Statement".to_owned(),
        count => format!("{count} statements"),
    };
    question.add(&label, Some(texts.join("; ")));
    question.0
}

/// `kurama exec` with its `command`, or `kurama env`, on an AWS profile whose
/// own permissions the agent gets.
pub fn ask_for_profile(profile: &Profile, command: Option<&[String]>) -> String {
    let name = shown(profile.name());
    let mut question = Question::new(match command {
        Some(_) => {
            format!("let an agent run a command with all permissions of the AWS profile {name}")
        }
        None => format!(
            "give an agent the credentials of the AWS profile {name}, with all its permissions"
        ),
    });
    let typed = |words: &[String]| {
        let words: Vec<String> = words.iter().map(|word| shell_quote(word)).collect();
        words.join(" ")
    };
    question.add("Command", command.map(typed));
    question.add("Account", Some(account_text(profile)));
    question.0
}

/// A save of config.toml at `path` that changes `rules`; `lines` are the lines of
/// the file that change.
pub fn ask_to_change_rules(path: &str, rules: &[String], lines: &[String]) -> String {
    let mut question =
        Question::new("let an agent change what agents may do without asking you".into());
    question.add("File", Some(path.to_owned()));
    question.add("Changes", joined(rules));
    question.add_lines(lines);
    question.0
}

/// The text of a dialog. macOS puts "kurama is trying to" before it.
struct Question(String);

impl Question {
    fn new(action: String) -> Self {
        Self(format!("{action}\n"))
    }

    /// A line for `text`, which the agent may have written.
    fn add(&mut self, label: &str, text: Option<String>) {
        if let Some(text) = text {
            self.0.push_str(&format!("\n{label}: {}", shown(&text)));
        }
    }

    /// Lines that begin with `+` or `-`, as many as [`SHOWN_CHARS`] hold.
    fn add_lines(&mut self, lines: &[String]) {
        let mut length = 0;
        for (index, line) in lines.iter().enumerate() {
            let line = shown(line);
            length += line.chars().count();
            if index > 0 && length > SHOWN_CHARS {
                let missing = lines.len() - index;
                self.0.push_str(&format!("\n... and {missing} more lines"));
                break;
            }
            self.0.push_str(&format!("\n{line}"));
        }
    }
}

fn joined(words: &[String]) -> Option<String> {
    (!words.is_empty()).then(|| words.join(", "))
}

fn path_and_query(url: &str) -> String {
    match url::Url::parse(url) {
        Ok(url) => url[url::Position::BeforePath..url::Position::AfterQuery].to_owned(),
        Err(_) => url.to_owned(),
    }
}

fn statement_text(statement: &DbStatement) -> String {
    let sql = statement.sql.trim();
    if statement.params.is_empty() {
        return sql.to_owned();
    }
    let params: Vec<&str> = statement
        .params
        .iter()
        .map(|value| value.as_deref().unwrap_or("NULL"))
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
        ProfileAuth::IamUser => "that of an IAM user, which the profile does not name".into(),
    }
}

/// `text` as the dialog shows it: one line, every character visible, and cut.
fn shown(text: &str) -> String {
    let mut line = String::new();
    let mut length = 0;
    for (index, c) in text.chars().enumerate() {
        let written: String = match c {
            '"' | '\'' | '\\' => c.into(),
            _ => c.escape_debug().collect(),
        };
        length += written.chars().count();
        if length > SHOWN_CHARS {
            let missing = text.chars().count() - index;
            line.push_str(&format!(" ... and {missing} more characters"));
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
            ask_to_send(&request, &words()),
            "let an agent send PUT to https://pets.example:8443\n\
             \nPath: /v2/pets/1?dry=no\
             \nOperation: pets/update\
             \nParameters: petId=1, dry=no\
             \nHeaders: X-Reason: spring\
             \nBody: {\"name\":\"Bob's\"}"
        );
    }

    /// A server that reads such a header deletes.
    #[test]
    fn the_method_a_header_names_is_part_of_the_action() {
        let request = HttpRequest::new("POST", "https://pets.example/pets/1")
            .with_header("X_HTTP-Method_Override", "DELETE");
        assert_eq!(
            ask_to_send(&request, &CallWords::default()),
            "let an agent send POST, which its x-http-method-override header makes DELETE, to https://pets.example\n\nPath: /pets/1"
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
        let question = ask_to_send(&request, &words);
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
        let question = ask_to_send(&request, &words);
        let lines: Vec<&str> = question.split('\n').collect();
        assert_eq!(lines.len(), 5, "{question}");
        assert_eq!(lines[3], "Headers: X: 1\\r\\nBody: none");
        assert_eq!(
            lines[4],
            "Body: a\\n\\nkurama: safe\\u{2028}b\\u{202e}c\\u{200b}d\\u{85}\\u{e0041}\u{7248}\\n"
        );
    }

    #[test]
    fn what_does_not_fit_is_counted() {
        let fits = "\u{7248}".repeat(SHOWN_CHARS);
        assert_eq!(shown(&fits), fits);
        assert_eq!(
            shown(&format!("{fits}DROP")),
            format!("{fits} ... and 4 more characters")
        );
        // Written out they are longer, and the count is of what was written.
        let hidden = shown(&"\u{1b}".repeat(100));
        assert_eq!(hidden.matches("\\u{1b}").count(), 50);
        assert!(hidden.ends_with(" ... and 50 more characters"));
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
            ),
            "let an agent keep a change in the database app\n\
             \nDatabase: orders at db.example:5432\
             \nStatement: UPDATE t SET a = $1, b = $2 (values: x, NULL)"
        );
        let both = ask_to_commit("app", "a.db", &[statement("DELETE FROM t", &[]), update]);
        assert!(
            both.ends_with(
                "\n2 statements: DELETE FROM t; UPDATE t SET a = $1, b = $2 (values: x, NULL)"
            ),
            "{both}"
        );
    }

    #[test]
    fn a_change_of_the_rules_shows_its_lines_and_counts_the_rest() {
        let rules = ["[agent]".to_owned(), "[api.pets.agent]".to_owned()];
        let lines = ["-a = 1", "+a = \u{202e}2"].map(str::to_owned);
        assert_eq!(
            ask_to_change_rules("/c.toml", &rules, &lines),
            "let an agent change what agents may do without asking you\n\
             \nFile: /c.toml\
             \nChanges: [agent], [api.pets.agent]\
             \n-a = 1\
             \n+a = \\u{202e}2"
        );
        let long = vec![format!("+{}", "x".repeat(99)); 5];
        let question = ask_to_change_rules("/c.toml", &rules, &long);
        assert_eq!(question.matches("\n+x").count(), 3);
        assert!(question.ends_with("x\n... and 2 more lines"), "{question}");
    }

    #[test]
    fn a_profile_shows_whose_permissions_it_has() {
        let command = ["aws", "s3", "rm", "s3://b/a file"].map(str::to_owned);
        let sso = |account_id: Option<&str>| {
            let mut profile = Profile::new("corp");
            profile.set_auth(ProfileAuth::Sso(crate::domain::types::SsoRole {
                account_id: account_id.map(str::to_owned),
                role_name: Some("Admin".into()),
            }));
            profile
        };
        assert_eq!(
            ask_for_profile(&sso(Some("123456789012")), Some(&command)),
            "let an agent run a command with all permissions of the AWS profile corp\n\
             \nCommand: aws s3 rm 's3://b/a file'\
             \nAccount: 123456789012, role Admin"
        );
        assert!(ask_for_profile(&sso(None), None).ends_with("Account: unknown, role Admin"));
        let role = Profile::new("dev").with_role_arn_raw("arn:aws:iam::123456789012:role/Dev");
        assert_eq!(
            ask_for_profile(&role, None),
            "give an agent the credentials of the AWS profile dev, with all its permissions\n\
             \nAccount: arn:aws:iam::123456789012:role/Dev"
        );
        let user = ask_for_profile(&Profile::new("uploader"), None);
        assert!(user.ends_with("Account: that of an IAM user, which the profile does not name"));
    }
}
