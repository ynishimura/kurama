use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use serde_json::json;

use super::*;
use crate::domain::types::dataset::{SqlFault, SqlPosition};
use crate::shell::tui::database::messages::{Answer, Answered, Failure};
use crate::shell::tui::database::model::DbModel;
use crate::shell::tui::database::testing::fixtures;

fn key(model: &mut DbModel, code: KeyCode) -> Vec<DbEffect> {
    update(
        model,
        DbMessage::Key(KeyEvent::new(code, KeyModifiers::NONE)),
    )
}

fn asked(effects: &[DbEffect]) -> Option<&DbAsk> {
    effects.iter().find_map(|effect| match effect {
        DbEffect::Ask(ask) => Some(ask),
        _ => None,
    })
}

fn answer(model: &mut DbModel, ask: DbAsk, outcome: Result<Answered, Failure>) -> Vec<DbEffect> {
    update(
        model,
        DbMessage::Answered(Answer {
            ask,
            outcome,
            elapsed_ms: 7,
        }),
    )
}

/// The first page arrives with a key to continue from; reaching the last
/// row asks for exactly the page after it, and the last page ends it.
#[test]
fn db_tui_the_table_list_continues_from_its_cursor_as_the_selection_reaches_the_end() {
    let mut model = fixtures::loading();
    let first = &model.running.as_ref().unwrap().ask;
    assert!(matches!(first, DbAsk::Tables { after: None }));
    let next = Some(("main".to_owned(), "b".to_owned()));
    let effects = answer(
        &mut model,
        DbAsk::Tables { after: None },
        Ok(Answered::Listing {
            result: fixtures::listing(&["a", "b"]),
            next: next.clone(),
        }),
    );
    assert!(effects.is_empty(), "the selection is on the first row");
    assert_eq!(model.tables.len(), 2);
    let effects = key(&mut model, KeyCode::Down);
    assert!(
        matches!(asked(&effects), Some(DbAsk::Tables { after }) if *after == next),
        "the last row asks for the page after it"
    );
    answer(
        &mut model,
        DbAsk::Tables { after: next },
        Ok(Answered::Listing {
            result: fixtures::listing(&["c"]),
            next: None,
        }),
    );
    assert_eq!(model.tables.len(), 3);
    assert!(model.more_tables.is_none());
    let effects = key(&mut model, KeyCode::End);
    assert!(effects.is_empty(), "the whole list is here");
}

/// Nothing else asks for the list, and a statement can run without it.
#[test]
fn db_tui_a_list_that_did_not_arrive_is_asked_for_with_enter() {
    let mut model = fixtures::unlisted();
    model.sql = "SELECT 1".into();
    let effects = key(&mut model, KeyCode::F(5));
    let ask = asked(&effects).cloned().unwrap();
    let rows = fixtures::rows(&["1"], vec![vec![json!(1)]]);
    answer(&mut model, ask, Ok(Answered::Rows(rows, None)));
    key(&mut model, KeyCode::Esc);
    let effects = key(&mut model, KeyCode::Enter);
    let ask = asked(&effects).cloned().expect("a request");
    assert!(matches!(ask, DbAsk::Tables { after: None }));
    let listing = Answered::Listing {
        result: fixtures::listing(&["a"]),
        next: None,
    };
    answer(&mut model, ask, Ok(listing));
    let effects = key(&mut model, KeyCode::Enter);
    assert!(matches!(asked(&effects), Some(DbAsk::Describe { table, .. }) if table == "a"));
}

#[test]
fn db_tui_the_filter_reads_only_what_was_fetched_and_esc_clears_it() {
    let mut model = fixtures::loaded();
    key(&mut model, KeyCode::Char('/'));
    for ch in "PROJ".chars() {
        let effects = key(&mut model, KeyCode::Char(ch));
        assert!(effects.is_empty(), "the filter asks the server nothing");
    }
    let names: Vec<&str> = model
        .filtered
        .iter()
        .map(|index| model.tables[*index].name.as_str())
        .collect();
    assert_eq!(names, ["projects", "open_projects"]);
    key(&mut model, KeyCode::Enter);
    assert!(!model.searching);
    assert_eq!(model.filtered.len(), 2, "Enter keeps the filter");
    // A filtered list is not a reason to fetch the next page.
    assert!(key(&mut model, KeyCode::End).is_empty());
    key(&mut model, KeyCode::Char('/'));
    key(&mut model, KeyCode::Esc);
    assert_eq!(model.filtered.len(), 4);
}

/// One request at a time: a key that would start another says so and asks
/// nothing, and the one running is not disturbed.
#[test]
fn db_tui_a_request_while_one_runs_is_refused_and_says_why() {
    let mut model = fixtures::loaded();
    let effects = key(&mut model, KeyCode::Enter);
    assert!(
        matches!(asked(&effects), Some(DbAsk::Describe { table, .. }) if table == "aws_accounts")
    );
    for code in [KeyCode::Char('p'), KeyCode::F(5)] {
        model.sql = "SELECT 1".into();
        let effects = key(&mut model, code);
        assert!(asked(&effects).is_none());
        assert_eq!(model.notice.as_deref(), Some(BUSY));
    }
    assert!(matches!(
        model.running.as_ref().map(|running| &running.ask),
        Some(DbAsk::Describe { .. })
    ));
}

/// Esc stops what runs, once; the SQL and the last result stay, and the
/// stop is a line under them rather than an error box. The next run goes.
#[test]
fn db_tui_esc_stops_the_running_statement_and_keeps_the_sql_and_the_last_result() {
    let mut model = fixtures::result();
    model.sql =
        "WITH RECURSIVE r(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM r) SELECT count(*) FROM r"
            .into();
    let sql = model.sql.as_str().to_owned();
    let effects = key(&mut model, KeyCode::F(5));
    assert!(matches!(asked(&effects), Some(DbAsk::Query { sql: asked }) if *asked == sql));
    update(&mut model, DbMessage::Elapsed(2));
    assert_eq!(model.running.as_ref().unwrap().elapsed_secs, 2);
    let effects = key(&mut model, KeyCode::Esc);
    assert!(matches!(effects.as_slice(), [DbEffect::Stop]));
    assert!(
        key(&mut model, KeyCode::Esc).is_empty(),
        "one stop is enough"
    );
    answer(
        &mut model,
        DbAsk::Query { sql: sql.clone() },
        Err(Failure {
            message: "DB_FAILED: the statement was interrupted".into(),
            stopped: true,
            sql_fault: None,
            statement_error: None,
        }),
    );
    assert!(model.running.is_none());
    assert!(model.modal.is_none());
    assert_eq!(model.sql.as_str(), sql);
    assert_eq!(model.result.as_ref().unwrap().result.row_count, 2);
    assert!(model.last_stop.is_some());
    let effects = key(&mut model, KeyCode::F(5));
    assert!(matches!(asked(&effects), Some(DbAsk::Query { .. })));
    assert!(model.last_stop.is_none());
}

/// Also when it is reported while the columns of another tab are searched.
#[test]
fn data_tui_a_wrong_statement_is_marked_under_a_search() {
    let sql = "SELECT amout FROM orders";
    let mut model = fixtures::files_sql();
    update(&mut model, DbMessage::SqlEdited(Ok(sql.into())));
    let effects = key(&mut model, KeyCode::Enter);
    let query = asked(&effects).unwrap().clone();
    (model.focus, model.searching) = (Focus::Tables, true);
    let failure = Failure {
        message: "DATA_FAILED: no column amout".into(),
        stopped: false,
        sql_fault: Some(SqlFault::unexplained()),
        statement_error: None,
    };
    answer(&mut model, query, Err(failure));
    assert!(model.sql_fault.is_some());
    assert!(matches!(model.modal, Some(DbModal::Error(_))));
    key(&mut model, KeyCode::Esc);
    assert!(model.searching);
}

/// A statement over files that does not run stays as typed, with the cursor
/// where it is wrong and no box over it; one changed since keeps its cursor.
#[test]
fn data_tui_a_wrong_statement_gets_the_cursor_where_it_is_wrong() {
    let sql = "SELECT '日本語',\n  amout FROM orders";
    let offset = sql.find("amout").unwrap();
    for edited in [false, true] {
        let mut model = fixtures::files_sql();
        update(&mut model, DbMessage::SqlEdited(Ok(sql.into())));
        let effects = key(&mut model, KeyCode::Enter);
        let query = asked(&effects).unwrap().clone();
        if edited {
            key(&mut model, KeyCode::Char('x'));
        }
        let fault = SqlFault {
            at: SqlPosition::of(sql, offset),
            ..SqlFault::unexplained()
        };
        let failure = Failure {
            message: "DATA_INVALID: the message".into(),
            stopped: false,
            sql_fault: Some(fault.clone()),
            statement_error: None,
        };
        answer(&mut model, query, Err(failure));
        assert!(model.modal.is_none());
        if edited {
            assert_eq!(model.sql.cursor(), model.sql.as_str().len());
            assert_eq!(model.sql_fault, None);
            assert!(model.last_stop.is_some());
        } else {
            assert_eq!(model.sql.as_str(), sql);
            assert_eq!(model.sql.cursor(), offset);
            assert_eq!(model.sql_fault, Some(fault));
            assert_eq!((model.tab, model.focus), (Tab::Sql, Focus::Detail));
            key(&mut model, KeyCode::Enter);
            assert_eq!(model.sql_fault, None, "the next run starts clean");
        }
    }
}

/// A failure nobody asked for is an error box; the connection is the
/// runtime's to open again, and the next request is sent as usual.
#[test]
fn db_tui_a_failed_request_shows_the_error_and_the_next_one_still_goes() {
    let mut model = fixtures::loaded();
    let effects = key(&mut model, KeyCode::Char('p'));
    let ask = asked(&effects).cloned().unwrap();
    answer(
        &mut model,
        ask,
        Err(Failure {
            message: "DB_UNREACHABLE: the connection to the database was lost".into(),
            stopped: false,
            sql_fault: None,
            statement_error: None,
        }),
    );
    assert!(matches!(model.modal, Some(DbModal::Error(_))));
    key(&mut model, KeyCode::Enter);
    assert!(model.modal.is_none());
    let effects = key(&mut model, KeyCode::Char('p'));
    assert!(matches!(asked(&effects), Some(DbAsk::Preview { .. })));
}

#[test]
fn db_tui_a_result_moves_by_cell_opens_its_detail_and_copies_a_cell_and_a_row() {
    let mut model = fixtures::loaded();
    let effects = key(&mut model, KeyCode::Char('p'));
    let ask = asked(&effects).cloned().unwrap();
    answer(
        &mut model,
        ask,
        Ok(Answered::Rows(
            fixtures::rows(
                &["id", "id", "note"],
                vec![
                    vec![json!("1"), json!("10"), serde_json::Value::Null],
                    vec![json!("2"), json!("20"), json!("tab\there")],
                ],
            ),
            None,
        )),
    );
    assert_eq!(model.tab, Tab::Preview);
    assert_eq!(model.focus, Focus::Detail);
    key(&mut model, KeyCode::Down);
    key(&mut model, KeyCode::Right);
    key(&mut model, KeyCode::Right);
    key(&mut model, KeyCode::Right);
    let grid = model.grid().unwrap();
    assert_eq!((grid.row, grid.column), (1, 2), "the last column stops it");
    let copied = |effects: Vec<DbEffect>| match effects.as_slice() {
        [DbEffect::CopyToClipboard { text }] => text.clone(),
        _ => panic!("no copy"),
    };
    assert_eq!(copied(key(&mut model, KeyCode::Char('y'))), "tab\there");
    assert_eq!(
        copied(key(&mut model, KeyCode::Char('Y'))),
        "2\t20\ttab\\there"
    );
    key(&mut model, KeyCode::Enter);
    assert!(matches!(
        &model.modal,
        Some(DbModal::Cell(cell)) if cell.column == "note" && cell.value.as_deref() == Some("tab\there")
    ));
    assert_eq!(copied(key(&mut model, KeyCode::Char('y'))), "tab\there");
    assert!(model.modal.is_some(), "it is read on");
    key(&mut model, KeyCode::Esc);
    key(&mut model, KeyCode::Up);
    key(&mut model, KeyCode::Enter);
    assert!(matches!(&model.modal, Some(DbModal::Cell(cell)) if cell.value.is_none()));
}

/// The SQL tab takes letters as text: `q` is typed, not quit; Enter runs.
#[test]
fn db_tui_the_sql_tab_types_letters_and_enter_runs_them() {
    let mut model = fixtures::loaded();
    key(&mut model, KeyCode::Char('s'));
    assert_eq!((model.tab, model.focus), (Tab::Sql, Focus::Detail));
    for ch in "select q".chars() {
        key(&mut model, KeyCode::Char(ch));
    }
    assert!(!model.should_exit);
    assert_eq!(model.sql.as_str(), "select q");
    let edit = update(
        &mut model,
        DbMessage::Key(KeyEvent::new(KeyCode::Char('e'), KeyModifiers::CONTROL)),
    );
    assert!(matches!(edit.as_slice(), [DbEffect::EditSql { text }] if text == "select q"));
    update(
        &mut model,
        DbMessage::SqlEdited(Ok("SELECT 1\nFROM t\n".into())),
    );
    assert_eq!(model.sql.as_str(), "SELECT 1\nFROM t");
    let effects = key(&mut model, KeyCode::Enter);
    assert!(matches!(asked(&effects), Some(DbAsk::Query { sql }) if sql == "SELECT 1\nFROM t"));
    // Nothing to run is said, not sent.
    let mut empty = fixtures::loaded();
    assert!(key(&mut empty, KeyCode::F(5)).is_empty());
    assert!(empty.notice.is_some());
}

/// A statement can be typed while a request runs (a file previews itself when
/// it opens): no letter acts as a key, and the rows do not take the tab away.
#[test]
fn db_tui_a_statement_is_typed_while_a_preview_runs() {
    let mut model = fixtures::loaded();
    let effects = key(&mut model, KeyCode::Char('p'));
    let preview = asked(&effects).unwrap().clone();
    key(&mut model, KeyCode::Char('s'));
    for ch in "select 1 q".chars() {
        assert!(key(&mut model, KeyCode::Char(ch)).is_empty(), "{ch}");
    }
    // Also under the help, which leads back to the statement.
    key(&mut model, KeyCode::F(1));
    let rows = fixtures::preview().preview.unwrap().result;
    answer(&mut model, preview, Ok(Answered::Rows(rows, None)));
    assert!(matches!(model.modal, Some(DbModal::Help)));
    let notice = model.notice.clone();
    key(&mut model, KeyCode::Esc);
    assert_eq!((model.tab, model.focus), (Tab::Sql, Focus::Detail));
    assert!(model.preview.is_some());
    assert!(notice.unwrap().starts_with("Preview"));
    assert!(!model.should_exit);
    assert_eq!(model.sql.as_str(), "select 1 q");

    // A failure is a line under the tabs, so the next letter is not lost.
    let mut failed = fixtures::loaded();
    let effects = key(&mut failed, KeyCode::Char('p'));
    let preview = asked(&effects).unwrap().clone();
    key(&mut failed, KeyCode::Char('s'));
    let failure = Failure {
        message: "DATA_TIMEOUT: the read took over 1 s\nhint: raise --timeout".into(),
        stopped: false,
        sql_fault: None,
        statement_error: None,
    };
    answer(&mut failed, preview, Err(failure));
    assert!(failed.modal.is_none());
    let line = failed.last_stop.as_deref().unwrap();
    assert_eq!(line, "DATA_TIMEOUT: the read took over 1 s");

    // The statement on the tab is waited for; one changed since is not.
    for (edit, tab) in [(false, Tab::Result), (true, Tab::Sql)] {
        let mut model = fixtures::sql();
        let effects = key(&mut model, KeyCode::Enter);
        let query = asked(&effects).unwrap().clone();
        if edit {
            key(&mut model, KeyCode::Backspace);
        }
        let rows = fixtures::result().result.unwrap().result;
        answer(&mut model, query, Ok(Answered::Rows(rows, None)));
        assert_eq!(model.tab, tab);
        assert!(model.result.is_some());
    }
}

/// The filter of the tables, and the one of the columns, keep the keys and the
/// pane they are over; the answer waits on its tab.
#[test]
fn db_tui_an_answer_leaves_the_filter_that_is_typed_alone() {
    for pane in [Focus::Tables, Focus::Detail] {
        let mut model = fixtures::columns();
        model.focus = pane;
        let effects = key(&mut model, KeyCode::Char('p'));
        let preview = asked(&effects).unwrap().clone();
        key(&mut model, KeyCode::Char('/'));
        assert!(model.searching || model.finding);
        let rows = fixtures::preview().preview.unwrap().result;
        answer(&mut model, preview, Ok(Answered::Rows(rows, None)));
        assert_eq!((model.tab, model.focus), (Tab::Columns, pane));
        assert!(model.notice.as_deref().unwrap().starts_with("Preview"));
        assert!(key(&mut model, KeyCode::Char('q')).is_empty() && !model.should_exit);

        // A failure has no tab to wait on, and a narrow screen no row for it.
        let ask = DbAsk::Tables { after: None };
        model.running = Some(Running {
            ask: ask.clone(),
            elapsed_secs: 0,
            stopping: false,
        });
        let failure = Failure {
            message: "DB_TIMEOUT: the read took over 1 s".into(),
            stopped: false,
            sql_fault: None,
            statement_error: None,
        };
        answer(&mut model, ask, Err(failure));
        assert!(matches!(model.modal, Some(DbModal::Error(_))));
        key(&mut model, KeyCode::Esc);
        assert!(model.searching || model.finding, "the filter goes on");
    }
}

/// `c` on a tab without an answer copies nothing: there is no command that
/// prints what is shown.
#[test]
fn db_tui_c_on_an_empty_tab_says_there_is_nothing_to_copy() {
    let mut model = fixtures::loaded();
    key(&mut model, KeyCode::Tab);
    assert!(model.grid().is_none());
    assert!(key(&mut model, KeyCode::Char('c')).is_empty());
    assert!(model.notice.as_deref().unwrap().contains("nothing"));
}

#[test]
fn db_tui_quit_works_from_the_list_and_ctrl_c_from_the_sql_tab() {
    let mut model = fixtures::loaded();
    key(&mut model, KeyCode::Char('q'));
    assert!(model.should_exit);
    let mut model = fixtures::sql();
    update(
        &mut model,
        DbMessage::Key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL)),
    );
    assert!(model.should_exit);
}

#[test]
fn db_tui_the_filter_and_the_column_search_take_the_editing_keys() {
    let ctrl_u = || DbMessage::Key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL));
    let mut model = fixtures::searching();
    assert!(model.filtered.len() < model.tables.len());
    update(&mut model, ctrl_u());
    assert_eq!(model.search.as_str(), "");
    assert_eq!(model.filtered.len(), model.tables.len());

    let mut model = fixtures::finding();
    update(&mut model, ctrl_u());
    assert!(model.finding && model.find.is_empty());
}

/// Every key the footer names does something, on every screen; what,
/// `key_rules_tests` asks.
#[test]
fn db_tui_every_hinted_key_acts() {
    use crate::shell::tui::database::view::hints;
    use crate::shell::tui::key_rules_tests::named_key;
    for (state, model) in fixtures::all() {
        let state_hints = hints(&model);
        for (key_name, action) in state_hints {
            if let Some(code) = named_key(key_name) {
                let mut after = fixtures::all()
                    .into_iter()
                    .find(|(name, _)| *name == state)
                    .unwrap()
                    .1;
                let before = fingerprint(&after);
                let effects = update(&mut after, DbMessage::Key(code));
                assert!(
                    !effects.is_empty() || fingerprint(&after) != before,
                    "{state}: {key_name} {action} did nothing"
                );
            }
        }
    }
}

/// What a key can change, enough to tell that it changed something.
fn fingerprint(model: &DbModel) -> String {
    format!(
        "{:?} {:?} {} {} {} {} {} {} {} {:?} {:?} {:?} {:?}",
        model.focus,
        model.tab,
        model.searching,
        model.search.as_str(),
        model.finding,
        model.find.as_str(),
        model.selected,
        model.should_exit,
        model.modal.is_some(),
        model.notice,
        model.grid().map(|grid| (grid.row, grid.column)),
        model.grid().map(|grid| std::mem::discriminant(&grid.view)),
        model.ask,
    )
}

/// The keys the explorer reads besides the footer's: `e` from the list,
/// Backspace in the filter, Shift-Tab in the SQL tab, and a binary cell.
#[test]
fn db_tui_editor_filter_backspace_backtab_and_a_binary_cell() {
    let mut model = fixtures::loaded();
    model.sql = "SELECT 1".into();
    let effects = key(&mut model, KeyCode::Char('e'));
    assert!(matches!(effects.as_slice(), [DbEffect::EditSql { text }] if text == "SELECT 1"));

    key(&mut model, KeyCode::Char('/'));
    for ch in "projz".chars() {
        key(&mut model, KeyCode::Char(ch));
    }
    assert!(model.filtered.is_empty());
    key(&mut model, KeyCode::Backspace);
    assert_eq!(model.search.as_str(), "proj");
    assert_eq!(model.filtered.len(), 2);
    key(&mut model, KeyCode::Esc);

    key(&mut model, KeyCode::Char('s'));
    key(&mut model, KeyCode::BackTab);
    assert_eq!(model.tab, Tab::Preview);

    let mut model = fixtures::preview();
    if let Some(grid) = &mut model.preview {
        grid.row = 0;
        grid.column = 5;
    }
    key(&mut model, KeyCode::Enter);
    assert!(
        matches!(&model.modal, Some(DbModal::Cell(cell)) if cell.base64 && cell.column == "payload")
    );
    key(&mut model, KeyCode::Esc);
    if let Some(grid) = &mut model.preview {
        grid.column = 3;
    }
    key(&mut model, KeyCode::Enter);
    assert!(matches!(&model.modal, Some(DbModal::Cell(cell)) if !cell.base64));
}

/// `/` in a result finds a column by a part of its name, `n` goes to the next
/// one and around, and letters typed there run nothing.
#[test]
fn db_tui_a_column_of_a_result_is_found_by_a_part_of_its_name() {
    let mut model = fixtures::preview();
    let names: Vec<_> = fixtures::rows(&["id", "customer_id", "note", "ID_old"], vec![])
        .columns
        .into_iter()
        .collect();
    model.preview.as_mut().unwrap().result.columns = names;
    let column = |model: &DbModel| model.grid().unwrap().column;
    model.grid_mut().unwrap().column = 2;

    key(&mut model, KeyCode::Char('n'));
    assert_eq!(column(&model), 2, "nothing is searched yet");
    key(&mut model, KeyCode::Char('/'));
    for ch in "id".chars() {
        assert!(key(&mut model, KeyCode::Char(ch)).is_empty());
    }
    assert_eq!(model.found_columns(), [0, 1, 3]);
    assert_eq!(column(&model), 0);
    key(&mut model, KeyCode::Enter);
    let next: Vec<_> = (0..3)
        .map(|_| {
            key(&mut model, KeyCode::Char('n'));
            column(&model)
        })
        .collect();
    assert_eq!(next, [1, 3, 0]);

    key(&mut model, KeyCode::Char('/'));
    key(&mut model, KeyCode::Char('q'));
    assert!(!model.should_exit, "q is a letter of the name");
    assert!(model.found_columns().is_empty());
    assert_eq!(column(&model), 0, "no match moves nothing");
    key(&mut model, KeyCode::Esc);
    assert!(!model.finding && model.find.as_str().is_empty());
    assert_eq!(model.focus, Focus::Detail, "Esc closed the search only");
}

/// The Columns tab lists one column per row, so the row is what moves.
#[test]
fn db_tui_a_column_is_found_in_the_columns_tab_too() {
    let mut model = fixtures::columns();
    model.focus = Focus::Detail;
    let last = model.grid().unwrap().result.rows.len() - 1;
    let name = model.grid().unwrap().result.rows[last][0].clone();
    key(&mut model, KeyCode::Char('/'));
    for ch in name.as_str().unwrap().chars() {
        key(&mut model, KeyCode::Char(ch));
    }
    assert_eq!(model.grid().unwrap().row, last);
}

/// `c` copies the command that prints what is shown, quoted for the shell.
#[test]
fn db_tui_the_command_of_what_is_shown_is_copied() {
    let copied = |model: &mut DbModel| match key(model, KeyCode::Char('c')).as_slice() {
        [DbEffect::CopyToClipboard { text }] => text.clone(),
        _ => panic!("no copy"),
    };
    let mut model = fixtures::files();
    model.summary.command = ["kurama", "data", "./q4 orders.csv"]
        .map(str::to_owned)
        .into();
    assert_eq!(copied(&mut model), "kurama data './q4 orders.csv' --tables");

    model.sql = "SELECT 'a' FROM data".into();
    let effects = key(&mut model, KeyCode::F(5));
    let ask = asked(&effects).cloned().unwrap();
    let rows = fixtures::rows(&["x"], vec![vec![json!("a")]]);
    answer(&mut model, ask, Ok(Answered::Rows(rows, None)));
    let sql = "'SELECT '\\''a'\\'' FROM data'";
    assert_eq!(
        copied(&mut model),
        format!("kurama data './q4 orders.csv' --query {sql}")
    );
    key(&mut model, KeyCode::Esc);
    assert!(copied(&mut model).ends_with("--tables"), "back on the list");
}

#[test]
fn db_tui_a_new_result_is_shown_from_its_first_cell() {
    let mut model = fixtures::result();
    let target = ClickTarget::Cell {
        row: 0,
        column: 1,
        first: (0, 1),
    };
    update(&mut model, DbMessage::Clicked(target));
    assert_eq!(model.grid().unwrap().first, (0, 1));
    key(&mut model, KeyCode::Left);
    assert_eq!(model.grid().unwrap().first, (0, 0), "it follows the cell");

    update(&mut model, DbMessage::Clicked(target));
    answer(
        &mut model,
        DbAsk::Query { sql: "x".into() },
        Ok(Answered::Rows(
            fixtures::rows(&["a", "b", "c"], Vec::new()),
            None,
        )),
    );
    key(&mut model, KeyCode::Right);
    assert_eq!(model.grid().unwrap().first, (0, 0));
}
