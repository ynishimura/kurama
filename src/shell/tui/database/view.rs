//! Pure rendering of the table explorer.
//!
//! The table list on the left and the tabs on the right (on terminals at
//! least 100 columns wide; a compact one shows the side that has the keys).
//! A result is a [`ResultTable`] with one status line under it. Modals are
//! drawn on top. Regions come from `layout`, widgets from `components`,
//! colors from `theme`.

use strum::VariantArray;

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Margin, Rect};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Paragraph, Wrap};
use unicode_width::UnicodeWidthStr;

use super::ask::asked_with;
use super::effects::DbAsk;
use super::grid_render::render_grid;
use super::grid_view::GridView;
use super::model::{DbModal, DbModel, Focus, KeyReader, Reads, Tab, result_status};
use super::statement::statement_lines;
use crate::domain::functions::terminal_text::safe_text;
use crate::domain::types::TableName;
use crate::shell::tui::clicks::{ClickMap, ClickTarget, ListRows, Pane};
use crate::shell::tui::components::{
    Badge, Header, KeyHints, Modal, fit, help, panel, title_area, wrap,
};
use crate::shell::tui::failure;
use crate::shell::tui::layout::{db_layout, first_shown};
use crate::shell::tui::theme::{self, Tone};

pub const READ_ONLY_BADGE: &str = "READ ONLY";
const TABLES_TITLE: &str = "Tables";
const TAB_GAP: &str = "  ";

// Priority order: a narrow terminal drops the last hints first.
const TABLES_HINTS: [(&str, &str); 9] = [
    ("↑↓", "move"),
    ("Enter", "columns"),
    ("p", "preview"),
    ("a", "ask AI"),
    ("s", "SQL"),
    ("q", "quit"),
    ("/", "filter"),
    ("Tab", "tabs"),
    ("?", "help"),
];
const COLUMNS_HINTS: [(&str, &str); 11] = [
    ("↑↓←→", "cell"),
    ("Enter", "detail"),
    ("Esc", "tables"),
    ("a", "ask AI"),
    ("Tab", "next"),
    ("/", "find"),
    ("y", "copy"),
    ("s", "SQL"),
    ("c", "command"),
    ("q", "quit"),
    ("?", "help"),
];
const ROWS_HINTS: [(&str, &str); 12] = [
    ("↑↓←→", "cell"),
    ("Enter", "detail"),
    ("v", "chart"),
    ("Esc", "tables"),
    ("a", "ask AI"),
    ("Tab", "next"),
    ("/", "find"),
    ("y", "copy"),
    ("s", "SQL"),
    ("q", "quit"),
    ("?", "help"),
    ("c", "command"),
];
const CHART_HINTS: [(&str, &str); 9] = [
    ("←→", "column"),
    ("↑↓", "value"),
    ("v", "summary"),
    ("Esc", "rows"),
    ("Enter", "cell"),
    ("Tab", "next"),
    ("q", "quit"),
    ("?", "help"),
    ("c", "command"),
];
const NO_CHART_HINTS: [(&str, &str); 5] = [
    ("v", "summary"),
    ("Esc", "rows"),
    ("Tab", "next"),
    ("q", "quit"),
    ("?", "help"),
];
const SUMMARY_HINTS: [(&str, &str); 7] = [
    ("↑↓", "column"),
    ("Enter", "chart"),
    ("v", "rows"),
    ("Tab", "next"),
    ("c", "command"),
    ("q", "quit"),
    ("?", "help"),
];
// Letters are typed into the statement, so its own keys carry no letter.
const SQL_HINTS: [(&str, &str); 6] = [
    ("Enter", "run"),
    ("^G", "ask AI"),
    ("^E", "$EDITOR"),
    ("Tab", "result"),
    ("Esc", "tables"),
    ("F1", "help"),
];
const REPLACED_SQL_HINTS: [(&str, &str); 7] = [
    ("Enter", "run"),
    ("^Z", "last one"),
    ("^G", "ask AI"),
    ("^E", "$EDITOR"),
    ("Tab", "result"),
    ("Esc", "tables"),
    ("F1", "help"),
];
const UNLISTED_HINTS: [(&str, &str); 4] = [
    ("Enter", "list tables"),
    ("s", "SQL"),
    ("q", "quit"),
    ("?", "help"),
];
// Nothing is selected: the keys that act on a table are left out.
const NO_TABLE_HINTS: [(&str, &str); 5] = [
    ("s", "SQL"),
    ("a", "ask AI"),
    ("/", "filter"),
    ("q", "quit"),
    ("?", "help"),
];
const FIND_HINTS: [(&str, &str); 3] = [
    ("type", "find a column"),
    ("Enter", "keep"),
    ("Esc", "clear"),
];
const SEARCH_HINTS: [(&str, &str); 3] = [("type", "filter"), ("Enter", "keep"), ("Esc", "clear")];
// A tab with nothing to select in it.
const EMPTY_TAB_HINTS: [(&str, &str); 5] = [
    ("Tab", "next tab"),
    ("Esc", "tables"),
    ("a", "ask AI"),
    ("q", "quit"),
    ("?", "help"),
];
const RUNNING_HINTS: [(&str, &str); 3] = [("Esc", "stop"), ("q", "quit"), ("?", "help")];
// The next statement can be typed meanwhile, q included.
const RUNNING_SQL_HINTS: [(&str, &str); 4] = [
    ("Esc", "stop"),
    ("Tab", "result"),
    ("^C", "quit"),
    ("F1", "help"),
];
const MODAL_HINTS: [(&str, &str); 1] = [("Esc", "close")];
const STATEMENT_ERROR_HINTS: [(&str, &str); 2] = [("a", "ask AI to correct it"), ("Esc", "close")];
const CELL_HINTS: [(&str, &str); 2] = [("Esc", "close"), ("y", "copy")];
/// The last line of a cell's box that has no room for all of its value.
const CELL_CUT: &str = "cut; y copies all of it";

/// Draw the model; says what a click on the frame selects.
pub fn render(frame: &mut Frame, model: &DbModel) -> ClickMap {
    let mut clicks = ClickMap::default();
    let layout = db_layout(frame.area());
    frame.render_widget(header(model), layout.header);
    match layout.detail {
        Some(detail) => {
            render_tables(frame, layout.list, model, &mut clicks);
            render_detail(frame, detail, model, &mut clicks);
        }
        None => match model.focus {
            Focus::Tables => render_tables(frame, layout.list, model, &mut clicks),
            Focus::Detail => render_detail(frame, layout.list, model, &mut clicks),
        },
    }
    frame.render_widget(KeyHints::new(hints(model)), layout.footer);
    let width = Modal::content_width(frame.area());
    if let Some(modal) = modal(model, width) {
        match model.modal {
            // The header, which says that it was copied, stays in sight, and so
            // does the row of the keys.
            Some(DbModal::Cell(_)) => {
                let between = frame.area().inner(Margin::new(0, 2));
                modal.render_text(frame, between, CELL_CUT);
            }
            _ => {
                modal.render(frame, frame.area());
            }
        }
        return ClickMap::default();
    }
    clicks
}

/// Key hints for the current state, most important first.
pub fn hints(model: &DbModel) -> &'static [(&'static str, &'static str)] {
    match model.key_reader() {
        KeyReader::Question => return model.ask.hints(),
        KeyReader::Modal => {
            return match model.modal {
                Some(DbModal::Ask) => model.ask.hints(),
                Some(DbModal::StatementError(_)) => &STATEMENT_ERROR_HINTS,
                Some(DbModal::Cell(_)) => &CELL_HINTS,
                _ => &MODAL_HINTS,
            };
        }
        KeyReader::Filter => return &SEARCH_HINTS,
        KeyReader::Find => return &FIND_HINTS,
        KeyReader::Sql if model.running.is_some() => return &RUNNING_SQL_HINTS,
        KeyReader::Sql if model.sql.has_replaced() => return &REPLACED_SQL_HINTS,
        KeyReader::Sql => return &SQL_HINTS,
        KeyReader::Pane if model.running.is_some() => return &RUNNING_HINTS,
        KeyReader::Pane => {}
    }
    match model.focus {
        Focus::Tables if !model.tables_loaded => &UNLISTED_HINTS,
        Focus::Tables if model.selected_table().is_none() => &NO_TABLE_HINTS,
        Focus::Tables => &TABLES_HINTS,
        Focus::Detail => match model.grid() {
            Some(grid) if grid.result.rows.is_empty() => &EMPTY_TAB_HINTS,
            None => &EMPTY_TAB_HINTS,
            Some(_) if model.tab == Tab::Columns => &COLUMNS_HINTS,
            Some(grid) => match &grid.view {
                GridView::Table => &ROWS_HINTS,
                GridView::Chart(view) if view.chart().is_none() => &NO_CHART_HINTS,
                GridView::Chart(_) => &CHART_HINTS,
                GridView::Summary(_) => &SUMMARY_HINTS,
            },
        },
    }
}

pub fn app_title(reads: Reads) -> &'static str {
    match reads {
        Reads::Database => "鞍馬 kurama db",
        Reads::Files => "鞍馬 kurama data",
    }
}

fn header(model: &DbModel) -> Header<'_> {
    let summary = &model.summary;
    let subtitle = model.notice.clone().unwrap_or_else(|| {
        // A file opened by its path is its own name.
        let database = Some(&summary.database).filter(|database| **database != summary.name);
        [Some(&summary.name), Some(&summary.engine), database]
            .into_iter()
            .chain([summary.access.as_ref()])
            .flatten()
            .map(String::as_str)
            .collect::<Vec<_>>()
            .join("  ")
    });
    Header::new(app_title(summary.reads), subtitle).badges([Badge {
        label: READ_ONLY_BADGE,
        on: true,
    }])
}

fn tables_title(model: &DbModel, width: usize) -> String {
    let more = if model.more_tables.is_some() { "+" } else { "" };
    let total = model.tables.len();
    if model.searching || !model.search.is_empty() {
        let found = format!("{TABLES_TITLE} {}/{total}{more}  /", model.filtered.len());
        model.search.title(&found, model.searching, width)
    } else {
        format!("{TABLES_TITLE} ({total}{more})")
    }
}

fn render_tables(frame: &mut Frame, area: Rect, model: &DbModel, clicks: &mut ClickMap) {
    let title = tables_title(model, area.width as usize);
    let block = panel(&title);
    let inner = block.inner(area);
    frame.render_widget(block, area);
    if !model.tables_loaded {
        let message = match &model.running {
            Some(running) if matches!(running.ask, DbAsk::Tables { .. }) => "Listing the tables…",
            _ => "The tables were not listed. Enter lists them.",
        };
        frame.render_widget(
            Paragraph::new(Span::styled(message, theme::hint())).wrap(Wrap { trim: true }),
            inner,
        );
        return;
    }
    if model.filtered.is_empty() {
        let message = if model.search.is_empty() {
            "The database has no table or view this user can read.".to_owned()
        } else {
            format!(
                "No table matches \"{}\". Esc clears the filter.",
                safe_text(model.search.as_str())
            )
        };
        frame.render_widget(
            Paragraph::new(Span::styled(message, theme::hint())).wrap(Wrap { trim: true }),
            inner,
        );
        return;
    }
    let height = inner.height as usize;
    let first = first_shown(model.first, model.selected, model.filtered.len(), height);
    let rows = first..model.filtered.len();
    clicks.add_list(area, ListRows { area: inner, rows });
    let marker = theme::SELECTION_MARKER.width();
    let width = (inner.width as usize).saturating_sub(marker);
    let lines: Vec<Line> = model
        .filtered
        .iter()
        .enumerate()
        .skip(first)
        .take(height)
        .filter_map(|(position, index)| {
            let table = model.tables.get(*index)?;
            let selected = position == model.selected;
            // A table of a SQLite file is asked for behind the name of the file.
            let name = match model.summary.reads {
                Reads::Database => table.name.clone(),
                Reads::Files => TableName::listed(&table.schema, &table.name).to_string(),
            };
            let name = match table.kind.as_str() {
                "table" => name,
                kind => format!("{name} ({kind})"),
            };
            let text = fit(&safe_text(&name), width);
            Some(if selected {
                Line::from(vec![
                    Span::styled(theme::SELECTION_MARKER, theme::selection()),
                    Span::styled(
                        format!("{text}{}", " ".repeat(width.saturating_sub(text.width()))),
                        theme::selection(),
                    ),
                ])
            } else {
                Line::from(vec![Span::raw(" ".repeat(marker)), Span::raw(text)])
            })
        })
        .collect();
    frame.render_widget(Paragraph::new(lines), inner);
}

/// The tab bar, the current tab written in brackets.
fn tab_bar(area: Rect, model: &DbModel, clicks: &mut ClickMap) -> String {
    let labels: Vec<String> = Tab::VARIANTS
        .iter()
        .map(|tab| {
            if *tab == model.tab {
                format!("[{}]", tab.title())
            } else {
                tab.title().to_owned()
            }
        })
        .collect();
    let bar = title_area(area);
    let mut x = bar.x;
    for (index, label) in labels.iter().enumerate() {
        let width = label.width() as u16;
        let tab = Rect::new(x, bar.y, width, 1).intersection(bar);
        clicks.add(tab, ClickTarget::Tab(index));
        x += width + TAB_GAP.len() as u16;
    }
    labels.join(TAB_GAP)
}

fn render_detail(frame: &mut Frame, area: Rect, model: &DbModel, clicks: &mut ClickMap) {
    let mut title = tab_bar(area, model, clicks);
    if let Some(grid) = model.grid() {
        title.push_str(&format!("  {}", safe_text(grid.ask.source())));
        title.push_str(match grid.view {
            GridView::Table => "",
            GridView::Chart(_) => "  chart",
            GridView::Summary(_) => "  summary",
        });
    }
    let title = fit(&title, (area.width as usize).saturating_sub(4));
    let block = panel(&title);
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let note = model.grid().and_then(|grid| grid.note.as_deref());
    let note = note.map(|note| wrap(&safe_text(note), inner.width as usize));
    let note = note.unwrap_or_default();
    let [body, note_area, status_area] = Layout::vertical([
        Constraint::Min(0),
        Constraint::Length(note.len() as u16),
        Constraint::Length(1),
    ])
    .areas(inner);
    let note = Paragraph::new(note.join("\n")).style(Tone::Warning.style());
    frame.render_widget(note, note_area);
    let mut cut = false;
    match (model.tab, model.grid()) {
        (Tab::Sql, _) => render_sql(frame, body, model),
        (_, Some(grid)) if grid.result.columns.is_empty() => {}
        (_, Some(grid)) => {
            clicks.add_pane(area, Pane::Detail);
            cut = render_grid(frame, body, grid, model.focus == Focus::Detail, clicks);
        }
        (tab, None) => {
            let message = match tab {
                Tab::Columns => "Enter on a table shows its columns.",
                Tab::Preview => "p shows the first rows of the selected table.",
                _ => "s opens the SQL tab; Enter there runs the statement.",
            };
            frame.render_widget(
                Paragraph::new(Span::styled(message, theme::hint())).wrap(Wrap { trim: true }),
                body,
            );
        }
    }
    frame.render_widget(
        Paragraph::new(status_line(model, cut, status_area.width as usize)),
        status_area,
    );
}

fn render_sql(frame: &mut Frame, area: Rect, model: &DbModel) {
    let width = area.width as usize;
    let mut lines = statement_lines(model, width, area.height as usize);
    let guard = match model.summary.reads {
        Reads::Database => "Enter or F5 runs it in a read-only transaction; one statement a run.",
        Reads::Files => "Enter or F5 runs one read-only SELECT over the tables.",
    };
    let example = model.selected_table().map(|table| {
        // Quoted, any name a file or a workspace gives works; `data` is a path's.
        let name = TableName::listed(&table.schema, &table.name);
        let name = match model.summary.reads {
            Reads::Files if name != "data".into() => name.sql(),
            _ => name.name,
        };
        format!("For example: SELECT * FROM {} LIMIT 10", safe_text(&name))
    });
    let notes = [
        Some(guard.to_owned()),
        Some("^G (or a from the list) asks an AI for it; an answer can be pasted here.".to_owned()),
        example.filter(|_| model.sql.is_empty()),
    ];
    for note in notes.iter().flatten() {
        for piece in wrap(note, width) {
            lines.push(Line::from(Span::styled(piece, theme::hint())));
        }
    }
    frame.render_widget(Paragraph::new(lines), area);
}

/// The line under the tabs: the column being typed, the running request, the
/// stop that ended the last one, or what the result on this tab is.
fn status_line(model: &DbModel, cut: bool, width: usize) -> Line<'static> {
    if model.finding {
        let found = model.found_columns().len();
        let count = match found {
            0 if model.find.is_empty() => String::new(),
            0 => "  no column matches".to_owned(),
            1 => "  1 column matches".to_owned(),
            _ => format!("  {found} columns match, n goes to the next"),
        };
        let (before, after) = model
            .find
            .visible_parts(width.saturating_sub(count.width() + 2));
        return Line::from(Span::styled(
            format!("/{before}_{after}{count}"),
            Tone::Info.style(),
        ));
    }
    if let Some(running) = &model.running {
        let text = if running.stopping {
            format!("stopping… {} s", running.elapsed_secs)
        } else {
            let esc = match model.key_reader() {
                KeyReader::Pane | KeyReader::Sql => "  Esc stops it",
                _ => "",
            };
            format!("{}… {} s{esc}", running.ask.label(), running.elapsed_secs)
        };
        return Line::from(Span::styled(fit(&text, width), Tone::Info.style()));
    }
    if let Some(stop) = &model.last_stop {
        return Line::from(Span::styled(fit(stop, width), Tone::Warning.style()));
    }
    let Some(grid) = model.grid() else {
        return Line::from("");
    };
    let mut text = result_status(grid);
    if cut {
        text.push_str("  … cell cut to fit (Enter)");
    }
    let style = if grid.result.truncated() {
        Tone::Warning.style()
    } else {
        theme::hint()
    };
    Line::from(Span::styled(fit(&text, width), style))
}

fn modal(model: &DbModel, width: usize) -> Option<Modal<'static>> {
    let modal = match model.modal.as_ref()? {
        DbModal::Help => help(&[
            ("arrows, j/k", "move through tables, rows, columns, lines"),
            ("/ then n", "filter the tables; find a column, next"),
            ("Enter", "list the tables; columns of one; a cell"),
            ("p", "first rows of the table"),
            ("a or Ctrl-G", "ask an AI for SQL, or paste its answer"),
            ("Ctrl-Z", "the statement that a paste replaced"),
            ("s", "type one statement; Enter or F5 runs it"),
            ("e or Ctrl-E", "edit the statement in $EDITOR"),
            ("Tab", "the result side, then the next tab"),
            ("v", "chart the rows, then a summary, then back"),
            ("y / Y", "copy the cell (box too) / the row as TSV"),
            ("c", "copy the kurama command of what is shown"),
            ("Esc", "stop what runs; close a chart; the tables"),
            ("? or F1", "this help (F1 while typing SQL)"),
        ]),
        DbModal::Cell(cell) => {
            let mut body = vec![
                Line::from(vec![
                    Span::styled("column    ", theme::label()),
                    Span::raw(safe_text(&cell.column)),
                ]),
                Line::from(vec![
                    Span::styled("type      ", theme::label()),
                    Span::raw(
                        cell.data_type
                            .as_deref()
                            .map(safe_text)
                            .unwrap_or_else(|| theme::NONE_TEXT.to_owned()),
                    ),
                ]),
                Line::from(vec![
                    Span::styled("encoding  ", theme::label()),
                    Span::raw(if cell.base64 {
                        "base64: the bytes are not text, so they are shown encoded"
                    } else {
                        "text"
                    }),
                ]),
                Line::from(""),
            ];
            match &cell.value {
                None => body.push(Line::from(Span::styled("NULL", theme::absent()))),
                Some(value) if value.is_empty() => {
                    body.push(Line::from(Span::styled("(empty string)", theme::absent())));
                }
                Some(value) => {
                    body.extend(value.lines().map(|line| Line::from(safe_text(line))));
                }
            }
            Modal {
                title: "Cell",
                tone: Tone::Info,
                body,
            }
        }
        DbModal::Ask => model.ask.modal(&asked_with(model), width),
        DbModal::Error(message) | DbModal::StatementError(message) => Modal {
            title: "Error",
            tone: Tone::Danger,
            body: failure::body(message),
        },
    };
    Some(modal)
}

#[cfg(test)]
#[path = "view_snapshot_tests.rs"]
mod snapshot_tests;
