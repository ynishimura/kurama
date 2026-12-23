use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use serde_json::json;

use super::*;
use crate::shell::tui::database::effects::DbEffect;
use crate::shell::tui::database::messages::DbMessage;
use crate::shell::tui::database::model::{DbModal, DbModel, Focus, Tab};
use crate::shell::tui::database::testing::fixtures;
use crate::shell::tui::database::update::update;

fn press(model: &mut DbModel, code: KeyCode) -> Vec<DbEffect> {
    let key = KeyEvent::new(code, KeyModifiers::NONE);
    update(model, DbMessage::Key(key))
}

/// The orders of a table: an id, a status that repeats, an amount.
fn orders() -> DbModel {
    let mut model = fixtures::result();
    let row = |id: &str, status: &str, amount: &str| vec![json!(id), json!(status), json!(amount)];
    let grid = model.result.as_mut().unwrap();
    grid.result = fixtures::rows(
        &["id", "status", "amount"],
        vec![
            row("1", "open", "4"),
            row("2", "paid", "9"),
            row("3", "paid", "1"),
        ],
    );
    // Undeclared, as an expression of a statement is.
    for column in &mut grid.result.columns {
        column.data_type = None;
    }
    (grid.row, grid.column) = (1, 2);
    model
}

fn plan(model: &DbModel) -> &ChartPlan {
    match &model.grid().unwrap().view {
        GridView::Chart(view) => &view.shown.as_ref().unwrap().0,
        _ => panic!("no chart is open"),
    }
}

fn cell(model: &DbModel) -> (usize, usize) {
    let grid = model.grid().unwrap();
    (grid.row, grid.column)
}

/// `v` goes through the three views and back to the same cell, and none of
/// it asks for anything.
#[test]
fn db_tui_v_goes_from_the_rows_to_a_chart_to_a_summary_and_back_without_a_request() {
    let mut model = orders();
    let mut seen = Vec::new();
    for _ in 0..3 {
        assert!(press(&mut model, KeyCode::Char('v')).is_empty());
        assert!(model.running.is_none());
        seen.push(match &model.grid().unwrap().view {
            GridView::Table => "table",
            GridView::Chart(_) => "chart",
            GridView::Summary(_) => "summary",
        });
        assert_eq!(cell(&model), (1, 2));
    }
    assert_eq!(seen, ["chart", "summary", "table"]);
    assert_eq!((model.tab, model.focus), (Tab::Result, Focus::Detail));
}

/// The columns of a table and a result without rows have nothing to chart.
#[test]
fn db_tui_v_does_nothing_on_the_columns_tab_and_without_rows() {
    let mut columns = fixtures::columns();
    columns.focus = Focus::Detail;
    for mut model in [columns, fixtures::no_rows()] {
        press(&mut model, KeyCode::Char('v'));
        assert!(matches!(model.grid().unwrap().view, GridView::Table));
    }
}

/// The selected column decides, and left and right go to the next column
/// with another chart.
#[test]
fn db_tui_the_selected_column_is_charted_and_the_arrows_change_it() {
    let amounts = ChartPlan::Bars {
        names: vec![0],
        number: 2,
    };
    let statuses = ChartPlan::Counts { name: 1 };
    let mut model = orders();
    press(&mut model, KeyCode::Char('v'));
    assert_eq!(plan(&model), &amounts);
    press(&mut model, KeyCode::Left);
    assert_eq!((plan(&model), cell(&model)), (&statuses, (1, 1)));
    press(&mut model, KeyCode::Char('h'));
    assert_eq!((plan(&model), cell(&model)), (&amounts, (1, 0)));
    press(&mut model, KeyCode::Left);
    assert_eq!(cell(&model), (1, 0), "nothing is further left");
    press(&mut model, KeyCode::Right);
    assert_eq!(plan(&model), &statuses);
    // The table has the column the chart was left on.
    press(&mut model, KeyCode::Esc);
    assert!(matches!(model.grid().unwrap().view, GridView::Table));
    assert_eq!((cell(&model), model.focus), ((1, 1), Focus::Detail));
    press(&mut model, KeyCode::Esc);
    assert_eq!(model.focus, Focus::Tables);
}

/// Up and down go from bar to bar, which is from row to row, or from value
/// to value when the rows of a value are counted.
#[test]
fn db_tui_up_and_down_in_a_chart_select_the_row_of_a_bar() {
    let mut model = orders();
    press(&mut model, KeyCode::Char('v'));
    press(&mut model, KeyCode::Down);
    assert_eq!(cell(&model), (2, 2));
    press(&mut model, KeyCode::Down);
    assert_eq!(cell(&model), (2, 2), "the last bar");
    // paid, twice, is drawn above open.
    press(&mut model, KeyCode::Left);
    press(&mut model, KeyCode::Down);
    assert_eq!(cell(&model), (0, 1), "the first open row");
    press(&mut model, KeyCode::Up);
    assert_eq!(cell(&model), (1, 1), "the first paid row");
    press(&mut model, KeyCode::Enter);
    assert!(
        matches!(&model.modal, Some(DbModal::Cell(cell)) if cell.value.as_deref() == Some("paid"))
    );
}

/// The lines of a summary are the columns; Enter charts the selected one.
#[test]
fn db_tui_the_summary_moves_by_column_and_enter_charts_it() {
    let mut model = orders();
    press(&mut model, KeyCode::Char('v'));
    press(&mut model, KeyCode::Char('v'));
    press(&mut model, KeyCode::Up);
    assert_eq!(cell(&model), (1, 1));
    assert!(
        press(&mut model, KeyCode::Char('y')).is_empty(),
        "no cell is on screen to copy"
    );
    press(&mut model, KeyCode::Enter);
    assert!(model.modal.is_none());
    assert_eq!(plan(&model), &ChartPlan::Counts { name: 1 });
}

/// A column no chart shows still opens the first one there is.
#[test]
fn db_tui_a_column_without_a_chart_shows_the_first_there_is() {
    let mut model = fixtures::preview();
    model.grid_mut().unwrap().column = 5;
    press(&mut model, KeyCode::Char('v'));
    assert_eq!(
        plan(&model),
        &ChartPlan::Bars {
            names: vec![0],
            number: 4
        }
    );
    assert_eq!(cell(&model), (1, 5), "the selected cell stays");
}

/// The selected row is on no point: down goes to the first one, and there is
/// no cell to open before that.
#[test]
fn db_tui_a_row_without_a_point_leads_to_the_first_one() {
    let row = |day: &str, orders: Option<&str>| vec![json!(day), json!(orders)];
    let open = || {
        let mut model = fixtures::result();
        let grid = model.result.as_mut().unwrap();
        grid.result = fixtures::rows(
            &["day", "orders"],
            vec![
                row("2024-03-01", Some("4")),
                row("2024-03-02", None),
                row("2024-03-03", Some("6")),
            ],
        );
        grid.result.columns[1].data_type = None;
        (grid.row, grid.column) = (1, 1);
        press(&mut model, KeyCode::Char('v'));
        model
    };
    for (code, row) in [
        (KeyCode::Down, 0),
        (KeyCode::PageDown, 0),
        (KeyCode::End, 2),
        (KeyCode::Enter, 1),
        (KeyCode::Char('y'), 1),
    ] {
        let mut model = open();
        assert!(press(&mut model, code).is_empty(), "{code:?}");
        assert!(model.modal.is_none(), "{code:?}");
        assert_eq!(cell(&model), (row, 1), "{code:?}");
    }
}

/// Nothing is drawn, so nothing moves and no cell opens: `v` comes back to
/// the cell it left.
#[test]
fn db_tui_nothing_to_chart_leaves_the_cell_alone() {
    let mut model = fixtures::result();
    let grid = model.result.as_mut().unwrap();
    grid.result = fixtures::rows(&["n"], vec![vec![json!("4")], vec![json!("2")]]);
    grid.result.columns[0].data_type = None;
    (grid.row, grid.column) = (0, 0);
    press(&mut model, KeyCode::Char('v'));
    for code in [
        KeyCode::Down,
        KeyCode::Right,
        KeyCode::Enter,
        KeyCode::Char('y'),
        KeyCode::Char('Y'),
    ] {
        assert!(press(&mut model, code).is_empty(), "{code:?}");
        assert!(model.modal.is_none(), "{code:?}");
        assert_eq!(cell(&model), (0, 0), "{code:?}");
    }
}

/// No row has both a date and a number: the chart is the first there is,
/// and the arrows never select a column that draws nothing.
#[test]
fn db_tui_a_line_without_a_point_is_no_chart_to_go_to() {
    let mut model = fixtures::result();
    let grid = model.result.as_mut().unwrap();
    grid.result = fixtures::rows(
        &["day", "orders", "name"],
        vec![
            vec![json!("2024-03-01"), json!(null), json!("a")],
            vec![json!(null), json!("5"), json!("b")],
        ],
    );
    grid.result.columns[1].data_type = Some("INT8".into());
    (grid.row, grid.column) = (0, 0);
    let names = ChartPlan::Counts { name: 2 };
    press(&mut model, KeyCode::Char('v'));
    assert_eq!((plan(&model), cell(&model)), (&names, (0, 0)));
    press(&mut model, KeyCode::Right);
    assert_eq!((plan(&model), cell(&model)), (&names, (0, 0)));
}

/// A column found by its name is charted at once.
#[test]
fn db_tui_a_column_found_in_a_chart_is_drawn() {
    let mut model = orders();
    press(&mut model, KeyCode::Char('v'));
    for code in "/sta".chars() {
        press(&mut model, KeyCode::Char(code));
    }
    assert_eq!(plan(&model), &ChartPlan::Counts { name: 1 });
}
