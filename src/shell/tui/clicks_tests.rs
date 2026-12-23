//! Every click a screen offers selects what is drawn under it, and does
//! nothing else.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseEvent, MouseEventKind};
use ratatui::Frame;
use ratatui::buffer::Buffer;

use super::*;
use crate::shell::tui::testing::{SIZES, buffer_lines, column_of, has_style, render_frame};
use crate::shell::tui::theme;
use crate::shell::tui::{activity, database, explorer, s3, tea, testing as home};

#[test]
fn a_click_selects_the_row_on_its_line_and_nothing_beside_the_list() {
    let mut clicks = ClickMap::default();
    for (area, rows) in [
        (Rect::new(2, 5, 10, 3), 7..100),
        (Rect::new(20, 0, 10, 5), 0..2),
    ] {
        clicks.add_list(area, ListRows { area, rows });
    }
    clicks.add(Rect::new(1, 1, 4, 1), ClickTarget::Tab(2));
    let at = |x, y| clicks.at(Position::new(x, y));
    assert_eq!(at(2, 5), Some(ClickTarget::Row { row: 7, first: 7 }));
    assert_eq!(at(11, 7), Some(ClickTarget::Row { row: 9, first: 7 }));
    assert_eq!(at(2, 8), None, "below the area");
    assert_eq!(at(12, 5), None, "right of it");
    assert_eq!(at(20, 1), Some(ClickTarget::Row { row: 1, first: 0 }));
    assert_eq!(at(20, 2), None, "under the last row");
    assert_eq!(at(4, 1), Some(ClickTarget::Tab(2)));
    assert_eq!(at(5, 1), None);
}

type Render<M> = fn(&mut Frame, &M) -> ClickMap;

fn draw<M>(model: &M, (width, height): (u16, u16), render: Render<M>) -> (Buffer, ClickMap) {
    let mut clicks = ClickMap::default();
    let buffer = render_frame(width, height, |frame| clicks = render(frame, model));
    (buffer, clicks)
}

/// Narrower than any text of a modal.
const NARROW: [(u16, u16); 2] = [(56, 24), (30, 24)];

/// Click everything each fixture offers at every size, each time on a fresh
/// model. What was clicked is then drawn as selected, and still under the
/// pointer, but for a cell cut at the edge, which is then shown whole.
fn check_clicks<M>(fixtures: &[fn() -> M], render: Render<M>, click: fn(M, ClickTarget) -> M) {
    for (index, fixture) in fixtures.iter().enumerate() {
        for size in SIZES.into_iter().chain(NARROW) {
            let (_, clicks) = draw(&fixture(), size, render);
            let offered: Vec<_> = clicks
                .targets
                .iter()
                .filter(|(a, _)| !a.is_empty())
                .collect();
            assert!(
                !offered.is_empty(),
                "fixture {index} {size:?} offers no click"
            );
            for (area, target) in offered {
                let (buffer, clicks) = draw(&click(fixture(), *target), size, render);
                let context = format!(
                    "fixture {index} {size:?} {target:?}\n{}",
                    buffer_lines(&buffer).join("\n")
                );
                let now = if clicks.at(area.as_position()) == Some(*target) {
                    *area
                } else {
                    let ClickTarget::Cell { row, column, .. } = *target else {
                        panic!("moved: {context}");
                    };
                    let is_it = |at: &ClickTarget| matches!(at, ClickTarget::Cell { row: r, column: c, .. } if (*r, *c) == (row, column));
                    clicks
                        .targets
                        .iter()
                        .find(|(_, at)| is_it(at))
                        .expect(&context)
                        .0
                };
                let selected = now
                    .positions()
                    .any(|at| has_style(&buffer[at], theme::selection()));
                assert!(selected, "{context}");
            }
        }
    }
}

#[test]
fn a_click_on_the_home_screen_selects_the_tab_or_the_row_under_it() {
    use home::fixtures;
    check_clicks(
        &[
            fixtures::loaded,
            fixtures::searching,
            fixtures::scrolled,
            fixtures::auth_tab,
            fixtures::found_here,
            fixtures::found_description,
            fixtures::provider_offers,
            fixtures::provider_palette,
            fixtures::palette,
            fixtures::palette_recent,
            fixtures::palette_scrolled,
        ],
        tea::view::render,
        |model, target| {
            let result = tea::update::tea_update(model, tea::messages::TuiMessage::Clicked(target));
            assert!(result.effects.is_empty() && !result.model.searching);
            result.model
        },
    );
}

#[test]
fn a_click_in_the_api_explorer_selects_the_row_under_it() {
    use explorer::testing::fixtures;
    check_clicks(
        &[
            fixtures::loaded,
            fixtures::searching,
            fixtures::form_body,
            fixtures::form_error,
            fixtures::result_tree,
            fixtures::result_tree_large,
            fixtures::jq_input_completing,
            fixtures::jq_input_examples,
            fixtures::jq_input_scrolled,
            fixtures::history,
            fixtures::history_scrolled,
            fixtures::file_history,
        ],
        explorer::view::render,
        |model, target| {
            let message = explorer::messages::ExplorerMessage::Clicked(target);
            let (model, effects) = explorer::update::update(model, message);
            assert!(effects.is_empty());
            model
        },
    );
}

#[test]
fn a_click_in_the_database_explorer_selects_the_table_or_the_cell_under_it() {
    use database::testing::fixtures;
    fn click(mut model: database::model::DbModel, target: ClickTarget) -> database::model::DbModel {
        let effects =
            database::update::update(&mut model, database::messages::DbMessage::Clicked(target));
        assert!(effects.is_empty() && !model.searching && !model.finding);
        model
    }
    // The tabs are drawn in the title of a panel, without a selection style.
    fn render(frame: &mut Frame, model: &database::model::DbModel) -> ClickMap {
        let mut clicks = database::view::render(frame, model);
        clicks
            .targets
            .retain(|(_, target)| !matches!(target, ClickTarget::Tab(_)));
        clicks
    }
    check_clicks(
        &[
            fixtures::loaded,
            fixtures::searching,
            fixtures::preview,
            fixtures::finding,
            fixtures::result,
            fixtures::files,
        ],
        render,
        click,
    );

    let wide = (160, 50);
    for (index, title) in ["Columns", "Preview", "SQL", "Result"].iter().enumerate() {
        let (buffer, clicks) = draw(&fixtures::preview(), wide, database::view::render);
        let lines = buffer_lines(&buffer);
        let (y, x) = lines
            .iter()
            .enumerate()
            .find_map(|(y, line)| Some((y as u16, column_of(line, title)? as u16)))
            .unwrap();
        let target = clicks.at(Position::new(x, y)).unwrap();
        assert_eq!(target, ClickTarget::Tab(index));
        let (buffer, _) = draw(
            &click(fixtures::preview(), target),
            wide,
            database::view::render,
        );
        let frame = buffer_lines(&buffer).join("\n");
        assert!(frame.contains(&format!("[{title}]")), "{frame}");
    }

    let mut chart = fixtures::preview();
    for view in ["chart", "summary"] {
        let key = database::messages::DbMessage::Key(KeyEvent::from(KeyCode::Char('v')));
        database::update::update(&mut chart, key);
        let (_, clicks) = draw(&chart, wide, database::view::render);
        let is_cell = |(_, target): &(_, _)| matches!(target, ClickTarget::Cell { .. });
        assert!(!clicks.targets.iter().any(is_cell), "a {view} has no cells");
    }
}

#[test]
fn a_click_in_the_s3_explorer_selects_the_row_under_it() {
    use s3::testing::fixtures;
    check_clicks(
        &[
            fixtures::loaded,
            fixtures::selected,
            fixtures::buckets,
            fixtures::filtering,
            fixtures::content_search,
        ],
        s3::view::render,
        |mut model, target| {
            let effects = s3::update::update(&mut model, s3::messages::S3Message::Clicked(target));
            assert!(effects.is_empty() && !model.filtering);
            model
        },
    );
}

#[test]
fn a_click_on_the_audit_log_selects_the_call_under_it() {
    use activity::testing::fixtures;
    check_clicks(
        &[fixtures::loaded, fixtures::long_text],
        activity::view::render,
        |mut model, target| {
            let message = activity::update::ActivityMessage::Clicked(target);
            assert!(activity::update::update(&mut model, message).is_empty());
            model
        },
    );
}

/// Turn the wheel down over the first `text` of the frame.
fn turn<M>(mut model: M, text: &str, render: Render<M>, update: fn(&mut M, ClickTarget)) -> M {
    let (buffer, clicks) = draw(&model, (160, 50), render);
    let lines = buffer_lines(&buffer);
    let row = lines.iter().position(|line| line.contains(text));
    let row = row.expect(text);
    let turned = MouseEvent {
        kind: MouseEventKind::ScrollDown,
        column: column_of(&lines[row], text).unwrap() as u16,
        row: row as u16,
        modifiers: KeyModifiers::NONE,
    };
    if let Some(target) = clicks.target_of(turned) {
        update(&mut model, target);
    }
    model
}

/// Whatever has the keys; a pane that does not scroll leaves them where they
/// are.
#[test]
fn the_wheel_moves_the_pane_under_it() {
    use database::model::{DbModel, Focus};
    use database::testing::fixtures;
    let over = |model, text| {
        turn(model, text, database::view::render, |model, target| {
            database::update::update(model, database::messages::DbMessage::Clicked(target));
        })
    };
    let state = |model: &DbModel| {
        let row = model.preview.as_ref().unwrap().row;
        (model.focus == Focus::Detail, model.selected, row)
    };
    let model = fixtures::preview();
    assert_eq!(state(&model), (true, 0, 1));
    let model = over(model, "Tables");
    assert_eq!(state(&model), (false, 1, 1));
    let model = over(model, "Preview");
    assert_eq!(state(&model), (true, 1, 2));
    let mut model = over(model, "Tables");
    model.tab = database::model::Tab::Sql;
    let model = over(model, "read-only transaction");
    assert_eq!(state(&model), (false, 2, 2), "the SQL does not scroll");

    let model = over(fixtures::finding(), "Preview");
    assert_eq!((state(&model), model.finding), ((true, 0, 2), false));
    let model = over(fixtures::searching(), "Tables");
    assert_eq!((model.selected, model.searching), (1, true));

    use s3::{model::Focus as S3Focus, testing::fixtures as s3_fixtures};
    let over = |model, text| {
        turn(model, text, s3::view::render, |model, target| {
            s3::update::update(model, s3::messages::S3Message::Clicked(target));
        })
    };
    let state = |model: &s3::model::S3Model| {
        let scroll = model.preview.as_ref().map(|preview| preview.scroll);
        (model.focus == S3Focus::Preview, model.selected, scroll)
    };
    let model = s3_fixtures::preview();
    let (_, row, _) = state(&model);
    let model = over(model, "List");
    assert_eq!(state(&model), (false, row + 1, Some(0)));
    let model = over(model, "Preview");
    assert_eq!(state(&model), (true, row + 1, Some(1)));
    let model = over(s3_fixtures::filtering(), "Details");
    assert_eq!((state(&model), model.filtering), ((false, 0, None), true));
}

/// Click in the list scrolled to its end, go up to its first row and down
/// again: the rows the selection passed are on screen, whatever was clicked.
fn check_top_comes_back<M>(
    fixture: fn() -> M,
    size: (u16, u16),
    render: Render<M>,
    click: fn(M, ClickTarget) -> M,
    press: fn(M, KeyEvent) -> M,
) {
    let press_all =
        |model, code, count| (0..count).fold(model, |model, _| press(model, KeyEvent::from(code)));
    let first_row = |model: &M| {
        let (buffer, clicks) = draw(model, size, render);
        let row = clicks
            .targets
            .iter()
            .find(|(_, target)| matches!(target, ClickTarget::Row { .. }));
        (row.expect("a list").1, buffer_lines(&buffer).join("\n"))
    };
    let model = press_all(fixture(), KeyCode::Down, 60);
    let (top, frame) = first_row(&model);
    assert!(
        !matches!(top, ClickTarget::Row { row: 0, .. }),
        "the list is not scrolled\n{frame}"
    );
    let model = press_all(click(model, top), KeyCode::Up, 60);
    let model = press_all(model, KeyCode::Down, 1);
    let (top, frame) = first_row(&model);
    assert_eq!(top, ClickTarget::Row { row: 0, first: 0 }, "{frame}");
}

#[test]
fn a_clicked_list_shows_its_first_rows_again_once_the_selection_was_there() {
    let small = (80, 7);
    let click = |model, target| {
        tea::update::tea_update(model, tea::messages::TuiMessage::Clicked(target)).model
    };
    let press =
        |model, key| tea::update::tea_update(model, tea::messages::TuiMessage::Key(key)).model;
    let long_auth = || {
        let mut model = home::fixtures::auth_tab();
        let rows = &mut model.sources.auth.rows;
        *rows = rows.iter().cycle().take(8).cloned().collect();
        model
    };
    for (fixture, size) in [
        (home::fixtures::scrolled as fn() -> _, (80, 24)),
        (long_auth, (80, 9)),
        (home::fixtures::palette_recent, (80, 24)),
    ] {
        check_top_comes_back(fixture, size, tea::view::render, click, press);
    }

    let click = |model, target| {
        explorer::update::update(model, explorer::messages::ExplorerMessage::Clicked(target)).0
    };
    let press = |model, key| {
        explorer::update::update(model, explorer::messages::ExplorerMessage::Key(key)).0
    };
    for (fixture, size) in [
        (explorer::testing::fixtures::loaded as fn() -> _, small),
        (explorer::testing::fixtures::result_tree, small),
        (explorer::testing::fixtures::history_scrolled, (80, 24)),
        (explorer::testing::fixtures::jq_input_scrolled, (80, 24)),
    ] {
        check_top_comes_back(fixture, size, explorer::view::render, click, press);
    }

    check_top_comes_back(
        database::testing::fixtures::loaded,
        small,
        database::view::render,
        |mut model, target| {
            database::update::update(&mut model, database::messages::DbMessage::Clicked(target));
            model
        },
        |mut model, key| {
            database::update::update(&mut model, database::messages::DbMessage::Key(key));
            model
        },
    );
    check_top_comes_back(
        s3::testing::fixtures::loaded,
        small,
        s3::view::render,
        |mut model, target| {
            s3::update::update(&mut model, s3::messages::S3Message::Clicked(target));
            model
        },
        |mut model, key| {
            s3::update::update(&mut model, s3::messages::S3Message::Key(key));
            model
        },
    );
    check_top_comes_back(
        activity::testing::fixtures::loaded,
        small,
        activity::view::render,
        |mut model, target| {
            activity::update::update(
                &mut model,
                activity::update::ActivityMessage::Clicked(target),
            );
            model
        },
        |mut model, key| {
            activity::update::update(&mut model, activity::update::ActivityMessage::Key(key));
            model
        },
    );
}
