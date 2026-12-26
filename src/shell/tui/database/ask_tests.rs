use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::super::ask_fixtures::{
    ask_copied, asked, column, columns_read, press, statement_refused,
};
use super::super::messages::{Answer, Answered, DbMessage, Failure};
use super::super::testing::fixtures;
use super::super::update::update;
use super::*;

const CTRL_G: KeyEvent = KeyEvent::new(KeyCode::Char('g'), KeyModifiers::CONTROL);
const CTRL_Z: KeyEvent = KeyEvent::new(KeyCode::Char('z'), KeyModifiers::CONTROL);

fn key(model: &mut DbModel, key: impl Into<KeyEvent>) -> Vec<DbEffect> {
    update(model, DbMessage::Key(key.into()))
}

fn paste(model: &mut DbModel, text: &str) {
    let effects = update(model, DbMessage::Pasted(text.into()));
    assert!(effects.is_empty(), "a paste runs nothing");
}

fn answer(model: &mut DbModel, outcome: Result<Answered, Failure>) -> Vec<DbEffect> {
    let ask = model.running.as_ref().expect("a request runs").ask.clone();
    let elapsed_ms = 5;
    let answer = Answer {
        ask,
        outcome,
        elapsed_ms,
    };
    update(model, DbMessage::Answered(answer))
}

fn failure(statement_error: Option<&str>) -> Failure {
    Failure {
        message: "DB_FAILED: gone".into(),
        stopped: false,
        sql_fault: None,
        statement_error: statement_error.map(Into::into),
    }
}

/// The tables whose columns the effects ask for.
fn asked_for(effects: &[DbEffect]) -> Vec<&str> {
    match effects {
        [DbEffect::Ask(DbAsk::Columns { tables })] => {
            tables.iter().map(|(_, name)| name.as_str()).collect()
        }
        _ => Vec::new(),
    }
}

fn copied(effects: &[DbEffect]) -> &str {
    match effects {
        [DbEffect::CopyToClipboard { text }] => text,
        _ => panic!("nothing is copied"),
    }
}

#[test]
fn db_tui_a_question_is_copied_with_the_columns_of_the_tables() {
    let mut model = fixtures::loaded();
    let effects = key(&mut model, KeyCode::Char('a'));
    let all = [
        "aws_accounts",
        "aws_account_addresses",
        "projects",
        "open_projects",
    ];
    assert_eq!(asked_for(&effects), all);
    for ch in "how many?".chars() {
        assert!(key(&mut model, KeyCode::Char(ch)).is_empty());
    }
    // `Enter` comes before the columns, and nothing is asked twice.
    assert!(key(&mut model, KeyCode::Enter).is_empty());
    let columns = vec![vec![column("id", "bigint", None)], vec![], vec![], vec![]];
    let effects = answer(&mut model, Ok(Answered::Columns(columns)));
    let text = copied(&effects);
    for part in [
        "The question: how many?\n",
        "MySQL 8.4.3",
        "at most 1000 rows",
        "\naws_accounts(id bigint)\n",
        "aws_account_addresses, projects, open_projects\n",
        "There are more tables",
    ] {
        assert!(text.contains(part), "{part:?} is not in {text}");
    }
    // The columns are known the next time.
    key(&mut model, KeyCode::Esc);
    assert!(key(&mut model, KeyCode::Char('a')).is_empty());
    assert_eq!(model.ask.question.as_str(), "how many?");
}

/// The host, the profile, the file and the name of the connection are of the
/// person, and the rows on the tabs are not read.
#[test]
fn db_tui_a_question_holds_nothing_but_names_and_types() {
    let mut model = fixtures::preview();
    model.sql = "SELECT * FROM projects".into();
    model.summary.name = "secret-connection".into();
    model.summary.engine = "mysql 8.4.3-host-9".into();
    model.summary.database = "/Users/hana/secret.sqlite3".into();
    model.summary.access = Some("via ssm i-0abc as hana".into());
    model.ask.question = "x".into();
    key(&mut model, KeyCode::Char('a'));
    columns_read(&mut model);
    let effects = key(&mut model, KeyCode::Enter);
    let text = copied(&effects);
    let cells = model.preview.as_ref().unwrap().result.rows.iter().flatten();
    let cells = cells
        .filter_map(|cell| cell.as_str())
        .filter(|cell| cell.len() > 3);
    for absent in cells.chain([
        "secret", "hana", "/Users", "ssm", "i-0abc", "host-9", "SELECT *",
    ]) {
        assert!(!text.contains(absent), "{absent:?} is in {text}");
    }
}

/// Of more than forty, the ones that the filter shows, the selected one first.
#[test]
fn db_tui_a_question_about_many_tables_has_the_columns_of_the_shown_ones() {
    let mut model = fixtures::loaded();
    let names = (0..41).map(|n| fixtures::table("portnoy", &format!("t{n:02}"), "table"));
    model.tables = names.collect();
    model.more_tables = None;
    model.apply_search();
    model.selected = 5;
    let effects = key(&mut model, KeyCode::Char('a'));
    let asked = asked_for(&effects);
    assert_eq!(
        (asked.len(), &asked[..3]),
        (ASK.tables, &["t05", "t00", "t01"][..])
    );
    model.running = None;
    model.modal = None;
    model.search = "t3".into();
    model.apply_search();
    model.selected = 2;
    let effects = key(&mut model, KeyCode::Char('a'));
    assert_eq!(asked_for(&effects).len(), 10);
    assert_eq!(asked_for(&effects)[..2], ["t32", "t30"]);
    let columns = vec![vec![column("id", "int", None)]; 10];
    answer(&mut model, Ok(Answered::Columns(columns)));
    model.ask.question = "x".into();
    let text = prompt(&model);
    assert_eq!(
        text.contents,
        "10 tables, 10 columns, 31 more by name, no rows"
    );
    // One table less, and all of them have theirs.
    model.modal = None;
    model.tables.pop();
    model.apply_search();
    assert_eq!(asked_for(&key(&mut model, KeyCode::Char('a'))).len(), 30);
}

/// A failed statement goes back with its error by two keys, from its box and
/// from the statement.
#[test]
fn db_tui_a_failed_statement_is_asked_again_by_two_keys() {
    let from_the_box: KeyEvent = KeyCode::Char('a').into();
    for opens in [from_the_box, CTRL_G] {
        let mut model = statement_refused();
        if opens == CTRL_G {
            key(&mut model, KeyCode::Esc);
        }
        assert!(!asked_for(&key(&mut model, opens)).is_empty());
        key(&mut model, KeyCode::Enter);
        let effects = answer(&mut model, Err(failure(None)));
        let text = copied(&effects);
        let failed = format!(
            "```sql\n{}\n```\n\nThe error: SQLSTATE 42S22",
            model.sql.as_str()
        );
        assert!(text.contains(&failed), "{text}");
        assert!(!text.contains("The question"), "{text}");
    }
    // Of another statement than the one there it is not the error.
    let mut model = statement_refused();
    model.sql.replace("SELECT 1".into());
    key(&mut model, KeyCode::Char('a'));
    assert!(copy_is_refused(&mut model));
    // And of a connection that ended it is no error of the statement.
    let mut model = fixtures::sql();
    key(&mut model, KeyCode::Enter);
    answer(&mut model, Err(failure(None)));
    assert!(matches!(model.modal, Some(DbModal::Error(_))));
    key(&mut model, KeyCode::Char('a'));
    assert!(!model.asks());
}

fn copy_is_refused(model: &mut DbModel) -> bool {
    key(model, KeyCode::Enter).is_empty() && model.notice.as_deref() == Some(NO_QUESTION)
}

/// A paste is the answer, over a list, a result and any box, and `Ctrl-Z`
/// brings back what it replaced.
#[test]
fn db_tui_a_paste_replaces_the_statement_and_it_comes_back() {
    let answer = "Sure:\n```sql\n-- all\nSELECT 2;\n```\nThat is it.";
    let mut help = fixtures::help();
    help.sql = "SELECT 1".into();
    let mut found = fixtures::finding();
    press(&mut found, KeyCode::Enter);
    found.sql = "SELECT 1".into();
    let mut there = fixtures::sql();
    there.sql = "SELECT 1".into();
    let mut copied = ask_copied();
    copied.sql = "SELECT 1".into();
    for mut model in [help, found, there, copied] {
        paste(&mut model, answer);
        assert!(model.types_sql() && model.modal.is_none() && model.running.is_none());
        assert_eq!(model.sql.as_str(), "-- all\nSELECT 2");
        assert!(
            model
                .notice
                .as_deref()
                .is_some_and(|notice| notice.contains("Enter"))
        );
        key(&mut model, CTRL_Z);
        assert_eq!(model.sql.as_str(), "SELECT 1");
        key(&mut model, CTRL_Z);
        assert_eq!(model.sql.as_str(), "-- all\nSELECT 2");
    }
}

#[test]
fn db_tui_a_paste_into_a_statement_goes_where_the_cursor_is() {
    let mut model = fixtures::sql();
    model.sql = "SELECT  FROM orders".into();
    (0..12).for_each(|_| press(&mut model, KeyCode::Left));
    paste(&mut model, " id,\r\n  total ");
    assert_eq!(model.sql.as_str(), "SELECT id,\n  total FROM orders");
    // The box says that the next paste is the answer.
    press(&mut model, KeyCode::Esc);
    let mut asked = asked();
    asked.sql = "SELECT 1".into();
    asked.ask.step = AskStep::Copied;
    paste(&mut asked, "SELECT 2");
    assert_eq!(asked.sql.as_str(), "SELECT 2");
}

/// The clipboard still has the question, or a picture.
#[test]
fn db_tui_a_paste_that_is_no_answer_changes_nothing() {
    let mut model = ask_copied();
    model.sql = "SELECT 1".into();
    let question = prompt(&model).text;
    for (pasted, notice) in [(question.as_str(), Some(PASTED_PROMPT)), (" \r\n", None)] {
        paste(&mut model, pasted);
        assert!(model.asks());
        assert_eq!(model.sql.as_str(), "SELECT 1");
        assert_eq!(model.notice.as_deref(), notice);
    }
}

/// A result that arrives, or its error, leaves the question that is typed.
#[test]
fn db_tui_an_answer_does_not_close_the_question() {
    for is_answered in [true, false] {
        let mut model = fixtures::sql();
        key(&mut model, KeyCode::Enter);
        assert!(key(&mut model, CTRL_G).is_empty(), "one request at a time");
        key(&mut model, KeyCode::Char('x'));
        let effects = match is_answered {
            true => answer(
                &mut model,
                Ok(Answered::Rows(fixtures::rows(&["n"], vec![]), None)),
            ),
            false => answer(&mut model, Err(failure(Some("no such column")))),
        };
        assert_eq!(asked_for(&effects).len(), 4, "the columns come next");
        assert!(model.asks() && model.ask.question.as_str() == "x");
        assert_eq!(asked_with(&model).has_failed, !is_answered);
    }
    // Without one that is open, the question is answered with the statement.
    let mut model = fixtures::sql();
    model.ask.question = "x".into();
    key(&mut model, KeyCode::Enter);
    answer(
        &mut model,
        Ok(Answered::Rows(fixtures::rows(&["n"], vec![]), None)),
    );
    assert!(model.ask.question.is_empty());
}

/// The list comes first, and a failure of it is shown.
#[test]
fn db_tui_a_question_needs_the_list_of_the_tables() {
    let mut model = fixtures::unlisted();
    let effects = key(&mut model, KeyCode::Char('a'));
    assert!(matches!(
        effects.as_slice(),
        [DbEffect::Ask(DbAsk::Tables { .. })]
    ));
    answer(&mut model, Err(failure(None)));
    assert!(matches!(model.modal, Some(DbModal::Error(_))));
    press(&mut model, KeyCode::Esc);
    key(&mut model, KeyCode::Char('a'));
    let listing = Answered::Listing {
        result: fixtures::listing(&["orders"]),
        next: None,
    };
    assert_eq!(asked_for(&answer(&mut model, Ok(listing))), ["orders"]);
}
