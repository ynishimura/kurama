use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::super::ask_fixtures::{
    ask_copied, asked, column, columns_read, press, statement_refused,
};
use super::super::messages::{Answer, Answered, DbMessage, Failure};
use super::super::testing::fixtures;
use super::super::update::update;
use super::*;
use crate::shell::tui::ask_box::{NO_STATEMENT, PASTED_PROMPT};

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
    let mut columns = vec![Ok(vec![column("id", "bigint", None)])];
    columns.resize(4, Err("(42000): denied".to_owned()));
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
    // The next time only what could not be read is read.
    key(&mut model, KeyCode::Esc);
    let effects = key(&mut model, KeyCode::Char('a'));
    assert_eq!(asked_for(&effects), all[1..]);
    assert_eq!(model.ask.question.as_str(), "how many?");
}

/// Some tables, or all of them where the request itself fails: they are named in
/// the question, and the box says why there is no more of them.
#[test]
fn db_tui_a_question_says_which_columns_cannot_be_read() {
    let locked = Failure {
        message: "DB_FAILED: the file stayed locked\nhint: try again".into(),
        ..failure(None)
    };
    let mut one = vec![Ok(vec![column("id", "bigint", None)]); 4];
    one[2] = Err("denied to hana".to_owned());
    for (outcome, contents, note) in [
        (
            Ok(Answered::Columns(one)),
            "3 tables, 3 columns, 1 more by name, no rows",
            "Without the columns of projects: denied to hana",
        ),
        (
            Err(locked),
            "0 tables, 0 columns, 4 more by name, no rows",
            "Without the columns of 4 tables. aws_accounts: DB_FAILED: the file stayed locked",
        ),
    ] {
        let mut model = fixtures::loaded();
        model.more_tables = None;
        key(&mut model, KeyCode::Char('a'));
        key(&mut model, KeyCode::Char('x'));
        assert!(answer(&mut model, outcome).is_empty(), "it is asked once");
        let with = asked_with(&model);
        assert_eq!(with.contents.as_deref(), Ok(contents));
        assert_eq!(with.notes, [note]);
        let effects = key(&mut model, KeyCode::Enter);
        assert!(!copied(&effects).contains("hana"));
    }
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
    let columns = vec![Ok(vec![column("id", "int", None)]); 10];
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
    model.sql.replace("SELECT 1".into(), 0);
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
        assert_eq!(model.sql.cursor(), 0, "it is read from its first line");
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
    model.sql.clear();
    "SELECT  FROM orders".chars().for_each(|ch| {
        key(&mut model, KeyCode::Char(ch));
    });
    (0..12).for_each(|_| press(&mut model, KeyCode::Left));
    paste(&mut model, "id,\r\n  total\r\n");
    assert_eq!(model.sql.as_str(), "SELECT id,\n  total FROM orders");
    // Whatever is pasted there is typed, but for what has code blocks.
    paste(&mut model, "+ 1");
    assert_eq!(model.sql.as_str(), "SELECT id,\n  total+ 1 FROM orders");
    // `Ctrl-Z` takes it out again, and puts it back.
    key(&mut model, CTRL_Z);
    assert_eq!(model.sql.as_str(), "SELECT id,\n  total FROM orders");
    key(&mut model, CTRL_Z);
    paste(&mut model, "It is:\n```\nnothing\n```");
    assert_eq!(model.sql.as_str(), "SELECT id,\n  total+ 1 FROM orders");
    assert_eq!(model.notice.as_deref(), Some(NO_STATEMENT));
    model.sql.clear();
    paste(&mut model, "orders");
    assert_eq!(model.sql.as_str(), "orders");
    // The box says that the next paste is the answer.
    press(&mut model, KeyCode::Esc);
    let mut asked = asked();
    asked.sql = "SELECT 1".into();
    asked.ask.step = AskStep::Copied;
    paste(&mut asked, "SELECT 2");
    assert_eq!(asked.sql.as_str(), "SELECT 2");
}

/// Wherever the cursor is, once the statement was read, run or asked about.
#[test]
fn db_tui_the_next_answer_replaces_a_statement_that_nobody_is_typing() {
    let read = |model: &mut DbModel| {
        paste(model, "SELECT 1\nFROM a\nWHERE b");
        press(model, KeyCode::Down);
        press(model, KeyCode::Right);
    };
    let typed = |model: &mut DbModel| {
        read(model);
        key(model, KeyCode::Char('x'));
    };
    let run = |model: &mut DbModel| {
        typed(model);
        assert!(!key(model, KeyCode::Enter).is_empty());
        answer(model, Err(failure(Some("no such column: b"))));
        press(model, KeyCode::Esc);
    };
    let asked_about = |model: &mut DbModel| {
        typed(model);
        key(model, CTRL_G);
        key(model, KeyCode::Char('q'));
        model.running = None;
        copied(&key(model, KeyCode::Enter));
        press(model, KeyCode::Esc);
    };
    let steps: [&dyn Fn(&mut DbModel); 3] = [&read, &run, &asked_about];
    for (at, step) in steps.into_iter().enumerate() {
        let mut model = fixtures::sql();
        model.sql.clear();
        step(&mut model);
        assert!(model.sql.cursor() > 0 && model.types_sql(), "{at}");
        let before = model.sql.as_str().to_owned();
        // A piece of one goes where the cursor is, until Ctrl-Z.
        let (start, end) = before.split_at(model.sql.cursor());
        paste(&mut model, ", c");
        assert_eq!(model.sql.as_str(), format!("{start}, c{end}"), "{at}");
        key(&mut model, CTRL_Z);
        assert_eq!(model.sql.as_str(), before, "{at}");
        paste(&mut model, " LIMIT 5");
        assert_eq!(model.sql.as_str(), format!("{before} LIMIT 5"), "{at}");
        key(&mut model, CTRL_Z);
        paste(&mut model, "SELECT 2");
        assert_eq!((model.sql.as_str(), model.sql.cursor()), ("SELECT 2", 0));
        // At its start a sentence is no part of it.
        paste(&mut model, "Which orders?");
        assert_eq!(model.sql.as_str(), "SELECT 2");
        assert_eq!(model.notice.as_deref(), Some(NO_STATEMENT));
        key(&mut model, CTRL_Z);
        assert_eq!(model.sql.as_str(), before, "{at}");
    }
}

/// The clipboard still has the question, or a picture, or an answer that is a
/// question itself.
#[test]
fn db_tui_a_paste_that_is_no_answer_changes_nothing() {
    let mut model = ask_copied();
    model.sql = "SELECT 1".into();
    let question = prompt(&model).text;
    for (pasted, notice) in [
        (question.as_str(), PASTED_PROMPT),
        (" \r\n", NO_STATEMENT),
        ("Which table do you mean?", NO_STATEMENT),
        ("```sql\n```\nThere is no such table.", NO_STATEMENT),
    ] {
        paste(&mut model, pasted);
        assert!(model.asks());
        assert_eq!(model.sql.as_str(), "SELECT 1");
        assert_eq!(model.notice.as_deref(), Some(notice));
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
    // The statement answers a question that was copied, and not one that waits.
    for step in [AskStep::Question, AskStep::Copied] {
        let mut model = fixtures::sql();
        model.ask.question = "x".into();
        model.ask.step = step;
        key(&mut model, KeyCode::Enter);
        answer(
            &mut model,
            Ok(Answered::Rows(fixtures::rows(&["n"], vec![]), None)),
        );
        assert_eq!(model.ask.question.is_empty(), step == AskStep::Copied);
    }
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
